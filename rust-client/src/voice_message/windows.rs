//! The chosen or default Windows recording endpoint in shared mode (WASAPI). One
//! thread owns COM, the microphone and the encoder. Dropping the sender
//! discards the take; only an explicit finish produces a clip.
use super::{Clip, recorder::LONGEST, waveform};
use crate::player::convert::{self, Resampler};
use opus_pure::{Application, MAX_PACKET_BYTES, OggOpusWriter, OpusEncoder, OpusHead};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};
use windows::Win32::{Media::Audio::*, System::Com::*};

const RATE: u32 = 48_000;
const FRAME: usize = 960; // 20 ms
const LIMIT: usize = LONGEST.as_secs() as usize * RATE as usize;
type Result<T> = std::result::Result<T, String>;

#[derive(Default)]
struct Progress {
    samples: usize,
    peaks: Vec<f32>,
    error: Option<String>,
}

pub struct Capture {
    finish: mpsc::Sender<()>,
    worker: thread::JoinHandle<Result<Clip>>,
    progress: Arc<Mutex<Progress>>,
}

impl Capture {
    pub fn start(device: Option<&str>) -> Result<Self> {
        let (finish, stop) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let progress = Arc::new(Mutex::new(Progress::default()));
        let state = progress.clone();
        let device = device.map(str::to_owned);
        let worker = thread::Builder::new()
            .name("voice-message".into())
            .stack_size(8 << 20)
            .spawn(move || {
                unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }
                    .map_err(|e| e.to_string())?;
                let result = record(device.as_deref(), ready, stop, &state);
                unsafe { CoUninitialize() };
                if let Err(error) = &result {
                    state.lock().unwrap().error = Some(error.clone());
                }
                result
            })
            .map_err(|e| e.to_string())?;
        if started.recv().is_err() {
            return Err(worker
                .join()
                .ok()
                .and_then(|r| r.err())
                .unwrap_or_else(|| "Couldn't open the microphone.".into()));
        }
        Ok(Self {
            finish,
            worker,
            progress,
        })
    }

    pub fn progress(&self, n: usize) -> (Duration, Vec<f32>) {
        let p = self.progress.lock().unwrap();
        (
            Duration::from_millis(p.samples as u64 / 48),
            p.peaks[p.peaks.len().saturating_sub(n)..].to_vec(),
        )
    }
    pub fn failure(&self) -> Option<String> {
        self.progress.lock().unwrap().error.clone()
    }
    pub fn finish(self) -> Result<Clip> {
        let _ = self.finish.send(());
        self.worker
            .join()
            .map_err(|_| "Recording failed.".to_string())?
    }
}

fn microphone(id: Option<&str>) -> windows::core::Result<(IAudioClient, convert::Output)> {
    // COM interfaces and their buffers never leave the capture thread.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = match id {
            Some(id) => enumerator.GetDevice(&windows::core::HSTRING::from(id))?,
            None => enumerator.GetDefaultAudioEndpoint(eCapture, eConsole)?,
        };
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let mono = convert::float_format(RATE, 1);
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                1_000_000,
                0,
                mono.as_ptr().cast(),
                None,
            )
            .is_ok()
        {
            return Ok((
                client,
                convert::Output {
                    rate: RATE,
                    channels: 1,
                    float: true,
                },
            ));
        }
        // Drivers without automatic conversion: ask for the endpoint's own
        // format; downmix and resample the same way as the Windows player.
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let mix = client.GetMixFormat()?;
        let size = 18 + usize::from((*mix).cbSize);
        let format = convert::wave_format(std::slice::from_raw_parts(mix.cast::<u8>(), size));
        let result = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, mix, None);
        CoTaskMemFree(Some(mix.cast()));
        result?;
        Ok((client, format.ok_or(AUDCLNT_E_UNSUPPORTED_FORMAT)?))
    }
}

fn record(
    device: Option<&str>,
    ready: mpsc::Sender<()>,
    stop: mpsc::Receiver<()>,
    progress: &Mutex<Progress>,
) -> Result<Clip> {
    let (client, format) =
        microphone(device).map_err(|e| format!("Can't open the Windows microphone: {e}"))?;
    let capture: IAudioCaptureClient = unsafe { client.GetService() }.map_err(|e| e.to_string())?;
    let mut resampler = Resampler::new(format.rate, RATE, 1);
    let mut encoder =
        OpusEncoder::new(RATE as i32, 1, Application::Voip).map_err(|e| e.to_string())?;
    encoder.bitrate_bps = 24_000;
    let head = OpusHead::for_encoder(&encoder, RATE);
    let delay = usize::from(head.pre_skip);
    let mut writer = OggOpusWriter::new(Vec::new(), head).map_err(|e| e.to_string())?;
    let mut packet = vec![0; MAX_PACKET_BYTES];
    let mut pending = Vec::new();
    let mut total = 0;
    unsafe { client.Start() }.map_err(|e| format!("Can't start the Windows microphone: {e}"))?;
    ready.send(()).map_err(|_| "Recording cancelled.")?;
    loop {
        match stop.try_recv() {
            Ok(()) => break,
            Err(mpsc::TryRecvError::Disconnected) => return Err("Recording cancelled.".into()),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if unsafe { capture.GetNextPacketSize() }.map_err(|e| e.to_string())? == 0 {
            thread::sleep(Duration::from_millis(5));
            continue;
        }
        let mono = read_packet(&capture, format).map_err(|e| format!("Recording stopped: {e}"))?;
        let samples = resampler.process(&mono);
        let take = samples.len().min(LIMIT - total);
        total += take;
        pending.extend_from_slice(&samples[..take]);
        let (frames, tail) = pending.as_chunks::<FRAME>();
        for frame in frames {
            let n = encoder
                .encode(frame, FRAME, &mut packet)
                .map_err(|e| e.to_string())?;
            writer
                .write_packet(&packet[..n])
                .map_err(|e| e.to_string())?;
        }
        {
            let mut p = progress.lock().unwrap();
            p.samples = total;
            p.peaks.extend(
                frames
                    .iter()
                    .map(|f| f.iter().fold(0f32, |p, s| p.max(s.abs()))),
            );
        }
        let used = pending.len() - tail.len();
        pending.drain(..used);
        if total == LIMIT {
            break;
        }
    }
    unsafe { client.Stop() }.map_err(|e| e.to_string())?;
    drop(capture);
    drop(client);
    if total == 0 {
        return Err("Nothing was recorded. Check the microphone.".into());
    }
    if !pending.is_empty() {
        progress
            .lock()
            .unwrap()
            .peaks
            .push(pending.iter().fold(0f32, |p, s| p.max(s.abs())));
    }
    // Flush the codec lookahead and trim only the padding on the final
    // page. The decoder then returns exactly the samples the mic captured.
    let end = (total + delay) as i64;
    pending.resize((pending.len() + delay).div_ceil(FRAME) * FRAME, 0.);
    for frame in pending.chunks_exact(FRAME) {
        let n = encoder
            .encode(frame, FRAME, &mut packet)
            .map_err(|e| e.to_string())?;
        let duration = (end - writer.granule()).min(FRAME as i64) as u32;
        writer
            .write_packet_with_duration(&packet[..n], duration)
            .map_err(|e| e.to_string())?;
    }
    Ok(Clip {
        duration_ms: total as u64 / 48,
        waveform: waveform(&progress.lock().unwrap().peaks),
        ogg: writer.finish().map_err(|e| e.to_string())?,
    })
}

/// The next packet of a WASAPI recording, mixed down to one channel.
pub(crate) fn read_packet(
    input: &IAudioCaptureClient,
    format: convert::Output,
) -> windows::core::Result<Vec<f32>> {
    let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
    unsafe { input.GetBuffer(&mut data, &mut frames, &mut flags, None, None)? };
    // SILENT packets can come with a null data pointer. Otherwise WASAPI
    // owns exactly `frames` interleaved frames until ReleaseBuffer.
    let mut mono = vec![0.; frames as usize];
    if frames != 0 && flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
        let width = if format.float { 4 } else { 2 };
        let stride = width * format.channels;
        let bytes = unsafe { std::slice::from_raw_parts(data, mono.len() * stride) };
        for (out, frame) in mono.iter_mut().zip(bytes.chunks_exact(stride)) {
            let sum: f32 = if format.float {
                frame
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|s| f32::from_le_bytes(*s))
                    .sum()
            } else {
                frame
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.)
                    .sum()
            };
            *out = (sum / format.channels as f32).clamp(-1., 1.);
        }
    }
    unsafe { input.ReleaseBuffer(frames)? };
    Ok(mono)
}
