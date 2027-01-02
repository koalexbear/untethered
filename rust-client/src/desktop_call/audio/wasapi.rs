//! Call audio on Windows: WASAPI in shared mode, which converts to and from
//! the call's 48 kHz mono. Each stream has a thread of its own, since COM
//! and the device's buffers stay on the thread that opened them; 10 ms
//! frames cross to the call over a short channel. Dropping the stream ends
//! its thread.
//!
//! A stream on the system default follows it, as PulseAudio does on Linux:
//! when Windows picks another default, or the device goes away, the thread
//! opens the new one. A stream on a chosen device ends with that device.
//!
//! A screen share's sound comes from the same code: what one process plays,
//! or everything except what we play (process loopback, Windows 10 version
//! 2004 and later).
use super::{AudioIo, BoxFuture, Catalog, Frame, Input, Output, RATE, Result, SAMPLES, clip};
use crate::{
    player::convert::{self, Resampler},
    voice_message::capture::read_packet,
};
use std::{
    sync::{Arc, mpsc as std_mpsc},
    thread,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{self, Receiver, Sender, error::TryRecvError};
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_FAIL, HANDLE},
        Media::{Audio::*, timeBeginPeriod, timeEndPeriod},
        System::{
            Com::*,
            Threading::{
                AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
                WaitForSingleObject,
            },
        },
    },
    core::{HRESULT, HSTRING, IUnknown, Interface, PROPVARIANT, implement, w},
};
use windows_core as _;

type Win<T> = windows::core::Result<T>;

/// The stream's buffer, in Media Foundation's 100 ns units: 50 ms, of which
/// playback keeps [`AHEAD`] filled.
const BUFFER: i64 = 500_000;
/// How much sound waits in the speaker's buffer: two device periods and a
/// little, so a late wakeup doesn't cut it.
const AHEAD: u32 = 25;
/// Recorded frames waiting for the call; newer ones are dropped past this.
const QUEUE: usize = 10;
/// How often a stream on the default device checks for a new default.
const FOLLOW: Duration = Duration::from_secs(1);

pub(in crate::desktop_call) fn platform() -> Arc<dyn AudioIo> {
    Arc::new(Wasapi)
}

struct Wasapi;
impl AudioIo for Wasapi {
    fn open_input(&self, device: Option<&str>) -> Result<Box<dyn Input>> {
        record(Tap::Microphone(device.map(str::to_owned))).map(|r| Box::new(r) as Box<dyn Input>)
    }
    fn open_output(&self, device: Option<&str>) -> Result<Box<dyn Output>> {
        play(device.map(str::to_owned)).map(|p| Box::new(p) as Box<dyn Output>)
    }
    fn list_devices(&self) -> BoxFuture<'static, Result<Catalog>> {
        Box::pin(Catalog::read())
    }
}

/// What to record.
#[derive(Clone, Debug)]
pub(in crate::desktop_call) enum Tap {
    /// A recording device, or the system default.
    Microphone(Option<String>),
    /// What a process and its children play.
    Process(u32),
    /// What everything else plays.
    AllBut(u32),
}

/// A recording's frames; ends when its device does.
pub(in crate::desktop_call) struct Recording(Receiver<Frame>);
impl Input for Recording {
    fn read<'a>(&'a mut self, frame: &'a mut Frame) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let Some(next) = self.0.recv().await else {
                return false;
            };
            *frame = next;
            true
        })
    }
}
pub(in crate::desktop_call) fn record(tap: Tap) -> Result<Recording> {
    let (frames, recording) = mpsc::channel(QUEUE);
    spawn("call-recording", move || {
        let follow = matches!(tap, Tap::Microphone(None));
        keep_open(follow, || capture(&tap, &frames));
    })?;
    Ok(Recording(recording))
}

/// Sound on its way to a speaker. What was written still plays after it's
/// dropped.
pub(crate) struct Playback(Sender<Frame>);
impl Output for Playback {
    fn write<'a>(&'a mut self, frame: &'a Frame) -> BoxFuture<'a, bool> {
        Box::pin(async move { self.0.send(*frame).await.is_ok() })
    }
}
fn play(device: Option<String>) -> Result<Playback> {
    // The mixer waits for room here, so the speaker paces it.
    let (playback, mut frames) = mpsc::channel(2);
    spawn("call-playback", move || {
        keep_open(device.is_none(), || render(device.as_deref(), &mut frames));
    })?;
    Ok(Playback(playback))
}

/// Play 48 kHz mono sound to its end: the app's own sounds (sounds.rs).
pub(crate) async fn play_sound(device: Option<String>, samples: &[i16]) {
    if let Ok(mut out) = play(device) {
        write_all(&mut out, samples).await;
    }
}
/// Play it over and over until this is dropped or the speaker fails: the
/// ringtone (incoming.rs).
pub(crate) async fn loop_sound(samples: &[i16]) {
    if let Ok(mut out) = play(None) {
        while write_all(&mut out, samples).await {}
    }
}
async fn write_all(out: &mut Playback, samples: &[i16]) -> bool {
    for part in samples.chunks(SAMPLES) {
        let mut frame = [0; SAMPLES];
        frame[..part.len()].copy_from_slice(part);
        if !out.write(&frame).await {
            return false;
        }
    }
    true
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> Result<()> {
    thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let Ok(_com) = Com::start() else {
                return;
            };
            let _priority = Priority::start();
            run();
        })
        .map(drop)
        .map_err(|_| "Cannot open audio.")
}

/// COM on this thread.
pub(crate) struct Com;
impl Com {
    pub(crate) fn start() -> Win<Self> {
        // SAFETY: balanced by the drop, on the same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `start` succeeded on this thread.
        unsafe { CoUninitialize() };
    }
}

/// Wake in time for 10 ms periods: a 1 ms timer for the process (the mixer
/// ticks on one) and Windows' audio scheduling class for the thread.
struct Priority(Option<HANDLE>);
impl Priority {
    fn start() -> Self {
        let mut task = 0;
        // SAFETY: plain calls; both are undone on drop.
        unsafe {
            timeBeginPeriod(1);
            Self(AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task).ok())
        }
    }
}
impl Drop for Priority {
    fn drop(&mut self) {
        // SAFETY: undoes `start`, on the same thread.
        unsafe {
            if let Some(task) = self.0 {
                let _ = AvRevertMmThreadCharacteristics(task);
            }
            timeEndPeriod(1);
        }
    }
}

enum Ended {
    /// The call let go of the stream.
    Closed,
    /// Windows has a new default device.
    Moved,
}

/// Run a stream, and open it again when a followed default device changes
/// or stops. The first attempt's failure is final: the call says so.
fn keep_open(follow: bool, mut run: impl FnMut() -> Win<Ended>) {
    let mut failures = 0;
    let mut started = Instant::now();
    loop {
        match run() {
            Ok(Ended::Closed) => return,
            Ok(Ended::Moved) => failures = 0,
            Err(e) => {
                if started.elapsed() > FOLLOW {
                    failures = 1;
                } else if failures != 0 {
                    failures += 1;
                }
                if !follow || failures == 0 || failures > 10 {
                    eprintln!("Call audio stopped: {e}");
                    return;
                }
                thread::sleep(Duration::from_millis(200));
            }
        }
        started = Instant::now();
    }
}

/// An endpoint by its id, or the default one.
fn endpoint(flow: EDataFlow, id: Option<&str>) -> Win<IMMDevice> {
    // SAFETY: COM runs on this thread for as long as the result.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        match id {
            Some(id) => all.GetDevice(&HSTRING::from(id)),
            None => all.GetDefaultAudioEndpoint(flow, eConsole),
        }
    }
}
/// An endpoint's id, which stays the same across restarts.
pub(crate) fn endpoint_id(device: &IMMDevice) -> Win<String> {
    // SAFETY: the string is ours to free once copied.
    unsafe {
        let id = device.GetId()?;
        let text = id.to_string();
        CoTaskMemFree(Some(id.0.cast()));
        text.map_err(|_| E_FAIL.into())
    }
}

/// An open client, its format, and the event it signals each period.
struct Stream {
    client: IAudioClient,
    format: convert::Output,
    ready: Signal,
}
struct Signal(HANDLE);
impl Signal {
    fn new() -> Win<Self> {
        // SAFETY: closed on drop.
        Ok(Self(unsafe { CreateEventW(None, false, false, None) }?))
    }
    fn wait(&self, ms: u32) {
        // SAFETY: the handle lives as long as `self`.
        let _ = unsafe { WaitForSingleObject(self.0, ms) };
    }
}
impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY: made by `new`.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
impl Stream {
    /// 48 kHz mono float, converted by Windows; or for drivers that can't,
    /// the endpoint's own format, converted here as the player does.
    fn open(device: &IMMDevice) -> Win<Self> {
        // SAFETY: format pointers are valid for the calls that read them.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let mono = convert::float_format(RATE, 1);
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            if client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    BUFFER,
                    0,
                    mono.as_ptr().cast(),
                    None,
                )
                .is_ok()
            {
                return Self::signalled(
                    client,
                    convert::Output {
                        rate: RATE,
                        channels: 1,
                        float: true,
                    },
                );
            }
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let mix = client.GetMixFormat()?;
            let size = 18 + usize::from((*mix).cbSize);
            let format = convert::wave_format(std::slice::from_raw_parts(mix.cast::<u8>(), size));
            let opened = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                BUFFER,
                0,
                mix,
                None,
            );
            CoTaskMemFree(Some(mix.cast()));
            opened?;
            Self::signalled(client, format.ok_or(AUDCLNT_E_UNSUPPORTED_FORMAT)?)
        }
    }
    /// What a process (and its children) plays, or what all others do.
    fn process(id: u32, include: bool) -> Win<Self> {
        let mut parameters = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: id,
                    ProcessLoopbackMode: if include {
                        PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
                    } else {
                        PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
                    },
                },
            },
        };
        let blob = Blob {
            kind: 65, // VT_BLOB
            reserved: [0; 3],
            size: size_of_val(&parameters) as u32,
            data: (&raw mut parameters).cast(),
        };
        let (done, activated) = std_mpsc::channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Activated(done).into();
        // SAFETY: `blob` has a PROPVARIANT's layout for VT_BLOB, and it and
        // what it points to outlive the activation, which is waited for.
        unsafe {
            let operation = ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some((&raw const blob).cast::<PROPVARIANT>()),
                &handler,
            )?;
            activated
                .recv_timeout(Duration::from_secs(5))
                .map_err(|_| windows::core::Error::from(E_FAIL))?;
            let (mut result, mut client) = (HRESULT(0), None::<IUnknown>);
            operation.GetActivateResult(&mut result, &mut client)?;
            result.ok()?;
            let client: IAudioClient = client.ok_or(E_FAIL)?.cast()?;
            // The loopback device has no format of its own; this is what
            // Microsoft's sample records, and Windows converts to it.
            let stereo = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 2,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 4,
                nBlockAlign: 4,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK
                    | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                BUFFER,
                0,
                &stereo,
                None,
            )?;
            Self::signalled(
                client,
                convert::Output {
                    rate: RATE,
                    channels: 2,
                    float: false,
                },
            )
        }
    }
    fn signalled(client: IAudioClient, format: convert::Output) -> Win<Self> {
        let ready = Signal::new()?;
        // SAFETY: the event outlives the client: fields drop in order.
        unsafe { client.SetEventHandle(ready.0) }?;
        Ok(Self {
            client,
            format,
            ready,
        })
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: a plain call on a live client.
        let _ = unsafe { self.client.Stop() };
    }
}

/// A PROPVARIANT holding a blob (x64 layout).
#[repr(C)]
struct Blob {
    kind: u16,
    reserved: [u16; 3],
    size: u32,
    data: *mut u8,
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(std_mpsc::Sender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _: Option<&IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// Whether the default device is another than the one a stream opened.
struct Follow {
    flow: EDataFlow,
    opened: Option<String>,
    checked: Instant,
}
impl Follow {
    fn new(flow: EDataFlow, default: Option<&IMMDevice>) -> Self {
        Self {
            flow,
            opened: default.and_then(|d| endpoint_id(d).ok()),
            checked: Instant::now(),
        }
    }
    fn moved(&mut self) -> bool {
        if self.opened.is_none() || self.checked.elapsed() < FOLLOW {
            return false;
        }
        self.checked = Instant::now();
        endpoint(self.flow, None)
            .and_then(|d| endpoint_id(&d))
            .is_ok_and(|now| self.opened.as_ref() != Some(&now))
    }
}

fn capture(tap: &Tap, out: &Sender<Frame>) -> Win<Ended> {
    let mut follow = Follow::new(eCapture, None);
    let stream = match tap {
        Tap::Microphone(id) => {
            let device = endpoint(eCapture, id.as_deref())?;
            follow = Follow::new(eCapture, id.is_none().then_some(&device));
            Stream::open(&device)?
        }
        Tap::Process(id) => Stream::process(*id, true)?,
        Tap::AllBut(id) => Stream::process(*id, false)?,
    };
    // SAFETY: the client is initialized for recording.
    let packets: IAudioCaptureClient = unsafe { stream.client.GetService() }?;
    let mut resampler = Resampler::new(stream.format.rate, RATE, 1);
    let mut pending = Vec::new();
    // SAFETY: a plain call on a live client.
    unsafe { stream.client.Start() }?;
    loop {
        stream.ready.wait(100);
        if out.is_closed() {
            return Ok(Ended::Closed);
        }
        if follow.moved() {
            return Ok(Ended::Moved);
        }
        // SAFETY: as above.
        while unsafe { packets.GetNextPacketSize() }? != 0 {
            pending.extend(resampler.process(&read_packet(&packets, stream.format)?));
        }
        let (frames, tail) = pending.as_chunks::<SAMPLES>();
        for frame in frames {
            // A call that fell this far behind misses the newest sound.
            let _ = out.try_send(frame.map(|s| clip((s * 32768.) as i32)));
        }
        let used = pending.len() - tail.len();
        pending.drain(..used);
    }
}

fn render(device: Option<&str>, frames: &mut Receiver<Frame>) -> Win<Ended> {
    let endpoint = endpoint(eRender, device)?;
    let mut follow = Follow::new(eRender, device.is_none().then_some(&endpoint));
    let stream = Stream::open(&endpoint)?;
    let format = stream.format;
    // SAFETY: the client is initialized for playback; `write` fills what
    // GetBuffer returned before releasing it.
    unsafe {
        let render: IAudioRenderClient = stream.client.GetService()?;
        let ahead = (format.rate * AHEAD / 1000).min(stream.client.GetBufferSize()?);
        let mut resampler = Resampler::new(RATE, format.rate, 1);
        let mut queue: Vec<f32> = Vec::new();
        let mut open = true;
        stream.client.Start()?;
        loop {
            stream.ready.wait(50);
            if follow.moved() {
                return Ok(Ended::Moved);
            }
            let waiting = stream.client.GetCurrentPadding()?;
            let room = ahead.saturating_sub(waiting) as usize;
            while open && queue.len() < room {
                match frames.try_recv() {
                    Ok(frame) => {
                        let samples = frame.map(|s| f32::from(s) / 32768.);
                        queue.extend(resampler.process(&samples));
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => open = false,
                }
            }
            if !open && queue.is_empty() && waiting == 0 {
                return Ok(Ended::Closed);
            }
            let count = room.min(queue.len());
            if count == 0 {
                continue;
            }
            let data = render.GetBuffer(count as u32)?;
            let width = if format.float { 4 } else { 2 };
            let out = std::slice::from_raw_parts_mut(data, count * format.channels * width);
            let samples = convert::remix(&queue[..count], 1, format.channels);
            convert::write_samples(&samples, format.float, out);
            render.ReleaseBuffer(count as u32, 0)?;
            queue.drain(..count);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{f32::consts::TAU, time::Instant};

    const PITCH: f32 = 660.;
    fn names(list: &[impl ToString]) -> String {
        let names: Vec<_> = list.iter().map(ToString::to_string).collect();
        names.join(" | ")
    }
    /// How much of `samples` is the test tone, 0 to 1.
    fn purity(samples: &[i16]) -> f32 {
        let (mut sin, mut cos, mut all) = (0f32, 0f32, 0f32);
        for (i, &s) in samples.iter().enumerate() {
            let (s, turn) = (f32::from(s), TAU * PITCH * i as f32 / RATE as f32);
            sin += s * turn.sin();
            cos += s * turn.cos();
            all += s * s;
        }
        2. * (sin * sin + cos * cos) / (samples.len() as f32 * all.max(1.))
    }

    /// A tone played on the default output comes back on the default input,
    /// which the script wires to it: whole, and soon.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a looped-back sound device: run scripts/qa_windows_calls.py --devices"]
    async fn a_tone_goes_out_and_comes_back() {
        let io = platform();
        let devices = io.list_devices().await.unwrap();
        println!("QA inputs {}", names(&devices.mics));
        println!("QA outputs {}", names(&devices.speakers));
        println!("QA apps {}", names(&devices.streams));
        let mut input = io.open_input(None).unwrap();
        let began = Instant::now();
        // The tone waits for the microphone, which may take longer to open.
        let mut frame = [0; SAMPLES];
        let read = tokio::time::timeout(Duration::from_secs(5), input.read(&mut frame));
        assert!(
            read.await.expect("the microphone gives sound"),
            "it stopped"
        );
        let opened = Instant::now();
        let mut output = io.open_output(None).unwrap();
        let started = Arc::new(std::sync::OnceLock::new());
        let mark = started.clone();
        let player = tokio::spawn(async move {
            // Half a second of silence, then the tone.
            for n in 0..350usize {
                let frame: Frame = std::array::from_fn(|i| {
                    let t = (n * SAMPLES + i) as f32 / RATE as f32;
                    ((TAU * PITCH * t).sin() * 8000.) as i16
                });
                if n == 50 {
                    mark.set(Instant::now()).unwrap();
                }
                assert!(
                    output
                        .write(if n < 50 { &[0; SAMPLES] } else { &frame })
                        .await
                );
            }
        });
        let mut heard: Vec<i16> = vec![];
        let mut first = None;
        while opened.elapsed() < Duration::from_secs(3) {
            let read = tokio::time::timeout(Duration::from_secs(2), input.read(&mut frame));
            assert!(
                read.await.expect("the microphone gives sound"),
                "it stopped"
            );
            if first.is_none() && frame.iter().any(|s| s.unsigned_abs() > 2000) {
                first = Some((Instant::now(), heard.len()));
            }
            heard.extend(frame);
        }
        player.await.unwrap();
        let (at, from) = first.expect("the tone was heard");
        let delay = at - *started.get().unwrap();
        // A second of it, past its start: gaps or wrong rates spoil it.
        let tone = &heard[from + SAMPLES * 10..from + SAMPLES * 110];
        println!(
            "QA round trip {} ms, opened in {} ms, then {} ms of sound in 3000 ms, tone purity {:.3}",
            delay.as_millis(),
            opened.duration_since(began).as_millis(),
            heard.len() * 1000 / RATE as usize,
            purity(tone)
        );
        assert!(purity(tone) > 0.95, "the tone is whole");
        assert!(delay < Duration::from_millis(500));
        assert!((2_900..3_200).contains(&(heard.len() * 1000 / RATE as usize)));
    }

    /// Whether this Windows can record what other apps play. Wine can't.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a sound device: run scripts/qa_windows_calls.py --devices"]
    async fn shared_sound_works_or_says_why() {
        let mut recording = record(Tap::AllBut(std::process::id())).unwrap();
        let mut frame = [0; SAMPLES];
        let read = tokio::time::timeout(Duration::from_secs(5), recording.read(&mut frame)).await;
        println!("QA shared sound: {read:?}");
        assert!(read.is_ok(), "it neither gave sound nor ended");
    }
}
