//! Playback on Windows (player.rs) through Media Foundation, which Windows
//! has built in (N editions need the Media Feature Pack). The file is read
//! into memory and removed, a source reader decodes it to RGB32 or NV12
//! pictures and float sound, and a thread paces them on a clock: pictures
//! go to the window as RGBA (convert.rs), sound to the default output
//! through WASAPI. While sound plays, the output's own clock is the clock,
//! as GStreamer's sink is on Linux, so the picture follows what's heard.
use super::{
    Event, Poster,
    convert::{self, Area, Layout, Matrix, Pixels, Resampler, Yuv},
};
use iced::widget::image::Handle;
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        Media::{Audio::*, MediaFoundation::*},
        System::Com::*,
        UI::Shell::SHCreateMemStream,
    },
    core::{GUID, HSTRING, Interface, PROPVARIANT},
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
/// How much sound the output holds ahead: enough to ride over decoding a
/// picture or two.
const AHEAD: Duration = Duration::from_millis(200);
/// The output's own buffer, in 100 ns units.
const OUTPUT_BUFFER: i64 = 3_000_000;
/// How long the pictures may spend catching up (skipping late ones) before
/// one is shown anyway and the sound gets its turn.
const CATCH_UP: Duration = Duration::from_millis(40);
/// How long the sound output may hold sound without playing any before
/// the file plays on silent.
const STALL: Duration = Duration::from_secs(2);
/// How much later the sound may start than the picture before silence
/// fills the difference.
const LATE_SOUND: Duration = Duration::from_millis(40);
/// Nothing known yet.
const UNKNOWN: u64 = u64::MAX;

/// The decoding thread, playing.
pub struct Pipeline {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
}

/// What the thread reports to the player.
struct Shared {
    /// Nanoseconds.
    position: AtomicU64,
    duration: AtomicU64,
    /// The formats chosen, for the QA report (player/qa.rs).
    formats: Mutex<String>,
}

enum Command {
    Play(bool),
    Seek(Duration),
    Mute(bool),
}

/// Media Foundation starts quickly; nothing to warm up.
pub fn warm_up() {}

impl Pipeline {
    pub fn open(path: &Path, events: async_channel::Sender<Event>) -> Result<Self, String> {
        let (commands, inbox) = mpsc::channel();
        let shared = Arc::new(Shared {
            position: AtomicU64::new(0),
            duration: AtomicU64::new(UNKNOWN),
            formats: Mutex::new(String::new()),
        });
        let path = path.to_owned();
        let state = shared.clone();
        std::thread::Builder::new()
            .name("media-player".into())
            .spawn(move || {
                let played = (|| {
                    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                    // The copy is decrypted: it lives in memory only.
                    let _ = std::fs::remove_file(&path);
                    let _com = Com::start()?;
                    let mut playback = Playback::new(&bytes, &events, &state)?;
                    drop(bytes);
                    playback.run(&inbox)
                })();
                if let Err(reason) = played {
                    let _ = events.send_blocking(Event::Failed(reason));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { commands, shared })
    }

    pub fn position(&self) -> Option<Duration> {
        Some(Duration::from_nanos(
            self.shared.position.load(Ordering::Relaxed),
        ))
    }

    pub fn duration(&self) -> Option<Duration> {
        match self.shared.duration.load(Ordering::Relaxed) {
            UNKNOWN => None,
            nanos => Some(Duration::from_nanos(nanos)),
        }
    }

    pub fn set_playing(&self, playing: bool) -> bool {
        self.commands.send(Command::Play(playing)).is_ok()
    }

    pub fn seek(&self, at: Duration) -> bool {
        self.commands.send(Command::Seek(at)).is_ok()
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.commands.send(Command::Mute(muted));
    }

    /// The decoded and output formats, once the file is open.
    #[cfg(debug_assertions)]
    pub fn formats(&self) -> String {
        self.shared
            .formats
            .lock()
            .map(|f| f.clone())
            .unwrap_or_default()
    }
}

/// COM and Media Foundation for this thread, until dropped (after every
/// COM object it made).
struct Com {
    initialized: bool,
}

impl Com {
    fn start() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // A thread already in a single-threaded apartment stays in it.
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err(format!("COM didn't start: {hr}"));
        }
        let com = Self {
            initialized: hr.is_ok(),
        };
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }
            .map_err(|e| format!("Media Foundation isn't available: {e}"))?;
        Ok(com)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            if self.initialized {
                CoUninitialize();
            }
        }
    }
}

fn failed(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// A source reader over a copy of the file in memory, with no stream
/// chosen yet.
fn open_reader(bytes: &[u8]) -> Result<IMFSourceReader, String> {
    let (mime, extension) = convert::sniff(bytes);
    u32::try_from(bytes.len()).map_err(|_| "This file is too large to play.".to_owned())?;
    let stream =
        unsafe { SHCreateMemStream(Some(bytes)) }.ok_or("Not enough memory to play this file.")?;
    let bytes = unsafe { MFCreateMFByteStreamOnStream(&stream) }.map_err(failed("Byte stream"))?;
    if let Ok(attributes) = bytes.cast::<IMFAttributes>() {
        let _ = unsafe { attributes.SetString(&MF_BYTESTREAM_CONTENT_TYPE, &HSTRING::from(mime)) };
    }
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 1) }.map_err(failed("Attributes"))?;
    let attributes = attributes.ok_or("No attributes")?;
    // Colour conversion to RGB32 where Windows offers it.
    unsafe { attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1) }
        .map_err(failed("Attributes"))?;
    // The handler for the container the bytes start with, or any that
    // takes them.
    let resolved = (|| -> windows::core::Result<IMFSourceReader> {
        let resolver = unsafe { MFCreateSourceResolver() }?;
        let mut kind = MF_OBJECT_INVALID;
        let mut object = None;
        let flags = MF_RESOLUTION_MEDIASOURCE.0
            | MF_RESOLUTION_CONTENT_DOES_NOT_HAVE_TO_MATCH_EXTENSION_OR_MIME_TYPE.0
            | MF_RESOLUTION_READ.0;
        unsafe {
            resolver.CreateObjectFromByteStream(
                &bytes,
                &HSTRING::from(format!("untethered{extension}")),
                flags as u32,
                None,
                &mut kind,
                &mut object,
            )
        }?;
        let source: IMFMediaSource = object.ok_or(windows::core::Error::empty())?.cast()?;
        unsafe { MFCreateSourceReaderFromMediaSource(&source, &attributes) }
    })();
    let reader = match resolved {
        Ok(reader) => reader,
        Err(_) => {
            let _ = unsafe { bytes.SetCurrentPosition(0) };
            unsafe { MFCreateSourceReaderFromByteStream(&bytes, &attributes) }
                .map_err(failed("This file can't be played here"))?
        }
    };
    unsafe { reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false) }
        .map_err(failed("Streams"))?;
    Ok(reader)
}

fn duration(reader: &IMFSourceReader) -> Option<Duration> {
    let value = unsafe {
        reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
    }
    .ok()?;
    let hns = u64::try_from(&value).ok()?;
    Some(convert::from_hns(i64::try_from(hns).ok()?))
}

/// The next sample of a stream: its flags, time and sample (none at the
/// end, or for a gap).
fn read_sample(
    reader: &IMFSourceReader,
    stream: u32,
) -> Result<(u32, i64, Option<IMFSample>), String> {
    let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
    unsafe {
        reader.ReadSample(
            stream,
            0,
            None,
            Some(&mut flags),
            Some(&mut time),
            Some(&mut sample),
        )
    }
    .map_err(failed("Decoding failed"))?;
    if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
        return Err("Decoding failed.".into());
    }
    Ok((flags, time, sample))
}

fn has(flags: u32, flag: MF_SOURCE_READER_FLAG) -> bool {
    flags & flag.0 as u32 != 0
}

/// A partial media type: a major type and subtype.
fn media_type(major: &GUID, subtype: &GUID) -> windows::core::Result<IMFMediaType> {
    let t = unsafe { MFCreateMediaType() }?;
    unsafe {
        t.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
    }
    Ok(t)
}

/// Picture formats in the order asked for: RGB32 where Windows converts,
/// then what decoders give.
fn picture_formats() -> Vec<(GUID, Pixels)> {
    let mut formats = vec![
        (MFVideoFormat_RGB32, Pixels::Rgb32),
        (MFVideoFormat_NV12, Pixels::Nv12),
        (MFVideoFormat_IYUV, Pixels::I420),
        (MFVideoFormat_I420, Pixels::I420),
        (MFVideoFormat_YV12, Pixels::Yv12),
        (MFVideoFormat_YUY2, Pixels::Yuy2),
    ];
    // QA (debug builds): try one format first, to cover each conversion.
    if cfg!(debug_assertions)
        && let Ok(first) = std::env::var("UNTETHERED_QA_PIXELS")
        && let Some(at) = formats
            .iter()
            .position(|(_, p)| format!("{p:?}").eq_ignore_ascii_case(&first))
    {
        let chosen = formats.remove(at);
        formats.insert(0, chosen);
    }
    formats
}

fn pixels_of(subtype: &GUID) -> Option<Pixels> {
    picture_formats()
        .into_iter()
        .find(|(g, _)| g == subtype)
        .map(|(_, p)| p)
}

/// A decoded picture, not shown yet.
struct Frame {
    time: Duration,
    length: Duration,
    sample: IMFSample,
}

struct Video {
    layout: Layout,
    /// MF_MT_DEFAULT_STRIDE (negative for bottom-up), for buffers without
    /// a pitch of their own.
    stride: Option<i32>,
    pending: Option<Frame>,
    done: bool,
    /// Whether pictures come in 2D buffers (with a pitch of their own),
    /// once one has; for the QA report.
    two_d: std::cell::Cell<Option<bool>>,
}

impl Video {
    fn open(reader: &IMFSourceReader) -> Result<Option<Self>, String> {
        if unsafe { reader.GetNativeMediaType(VIDEO, 0) }.is_err() {
            return Ok(None);
        }
        unsafe { reader.SetStreamSelection(VIDEO, true) }.map_err(failed("Video stream"))?;
        let chosen = picture_formats().into_iter().find(|(subtype, _)| {
            media_type(&MFMediaType_Video, subtype)
                .and_then(|t| unsafe { reader.SetCurrentMediaType(VIDEO, None, &t) })
                .is_ok()
        });
        if chosen.is_none() {
            unsafe { reader.SetStreamSelection(VIDEO, false) }.map_err(failed("Video stream"))?;
            return Ok(None);
        }
        let mut video = Self {
            layout: Layout::new(Pixels::Nv12, 0, 0, None, Yuv::new(Matrix::Bt709, false)),
            stride: None,
            pending: None,
            done: false,
            two_d: Default::default(),
        };
        video.refresh(reader)?;
        Ok(Some(video))
    }

    /// Read the picture format, at the start and when it changes.
    fn refresh(&mut self, reader: &IMFSourceReader) -> Result<(), String> {
        let t = unsafe { reader.GetCurrentMediaType(VIDEO) }.map_err(failed("Video format"))?;
        let subtype = unsafe { t.GetGUID(&MF_MT_SUBTYPE) }.map_err(failed("Video format"))?;
        let pixels = pixels_of(&subtype).ok_or("This video's pictures can't be shown.")?;
        let size = unsafe { t.GetUINT64(&MF_MT_FRAME_SIZE) }.map_err(failed("Video size"))?;
        let (width, height) = ((size >> 32) as u32, size as u32);
        let visible = aperture(&t, &MF_MT_MINIMUM_DISPLAY_APERTURE)
            .or_else(|| aperture(&t, &MF_MT_GEOMETRIC_APERTURE));
        let matrix = Matrix::from_mf(unsafe { t.GetUINT32(&MF_MT_YUV_MATRIX) }.ok(), height);
        let full = unsafe { t.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE) }.ok() == Some(1);
        self.layout = Layout::new(pixels, width, height, visible, Yuv::new(matrix, full));
        // Without a stride of its own, Media Foundation's default: RGB is
        // bottom-up (a negative stride) like a bitmap, YUV top-down. Wine's
        // video processor gives RGB32 that way.
        self.stride = unsafe { t.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
            .map(|s| s as i32)
            .or_else(|_| unsafe { MFGetStrideForBitmapInfoHeader(subtype.data1, width) })
            .ok();
        Ok(())
    }

    /// The next picture, or none at the end.
    fn read(&mut self, reader: &IMFSourceReader) -> Result<Option<Frame>, String> {
        while !self.done {
            let (flags, time, sample) = read_sample(reader, VIDEO)?;
            if has(flags, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
                self.refresh(reader)?;
            }
            if has(flags, MF_SOURCE_READERF_ENDOFSTREAM) {
                self.done = true;
            }
            if let Some(sample) = sample {
                let length = unsafe { sample.GetSampleDuration() }.unwrap_or(0);
                return Ok(Some(Frame {
                    time: convert::from_hns(time),
                    length: convert::from_hns(length),
                    sample,
                }));
            }
        }
        Ok(None)
    }

    /// Show the picture that's due, skipping late ones while that's quick;
    /// how long until the next is due (none at the end).
    fn advance(
        &mut self,
        reader: &IMFSourceReader,
        now: Duration,
        events: &async_channel::Sender<Event>,
    ) -> Result<Option<Duration>, String> {
        let started = Instant::now();
        loop {
            if self.pending.is_none() {
                self.pending = self.read(reader)?;
            }
            let Some(frame) = self.pending.take() else {
                return Ok(None);
            };
            if frame.time > now {
                let wait = frame.time - now;
                self.pending = Some(frame);
                return Ok(Some(wait));
            }
            if started.elapsed() < CATCH_UP {
                self.pending = self.read(reader)?;
                if self.pending.as_ref().is_some_and(|next| next.time <= now) {
                    continue;
                }
            }
            self.show(&frame, events);
            return Ok(Some(
                self.pending
                    .as_ref()
                    .map_or(Duration::ZERO, |next| next.time.saturating_sub(now)),
            ));
        }
    }

    /// Show the first picture that's still on screen at `at`: after a
    /// seek, and before playing, as GStreamer prerolls.
    fn preroll(
        &mut self,
        reader: &IMFSourceReader,
        at: Duration,
        events: &async_channel::Sender<Event>,
    ) -> Result<(), String> {
        while let Some(frame) = self.read(reader)? {
            if frame.time + frame.length > at || frame.time >= at || self.done {
                self.show(&frame, events);
                return Ok(());
            }
        }
        Ok(())
    }

    fn show(&self, frame: &Frame, events: &async_channel::Sender<Event>) {
        if let Some((width, height, pixels)) = self.rgba(&frame.sample) {
            // A picture the window hasn't drawn yet is dropped.
            let _ = events.try_send(Event::Frame(Handle::from_rgba(width, height, pixels)));
        }
    }

    /// A decoded picture as RGBA, at its visible size.
    fn rgba(&self, sample: &IMFSample) -> Option<(u32, u32, Vec<u8>)> {
        let layout = self.layout;
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }.ok()?;
        let two_d = buffer.cast::<IMF2DBuffer>();
        self.two_d.set(Some(two_d.is_ok()));
        let pixels = if let Ok(planes) = two_d {
            let (mut first, mut pitch) = (std::ptr::null_mut(), 0i32);
            unsafe { planes.Lock2D(&mut first, &mut pitch) }.ok()?;
            let stride = pitch.unsigned_abs() as usize;
            let rows = layout.height as usize;
            // Bottom-up rows start at the top row and step back.
            let lowest = if pitch < 0 {
                first.wrapping_offset(pitch as isize * (rows as isize - 1))
            } else {
                first
            };
            let pixels = (!first.is_null() && rows > 0).then(|| {
                let data = unsafe { std::slice::from_raw_parts(lowest, layout.span(stride)) };
                layout.rgba(data, stride, pitch < 0)
            });
            let _ = unsafe { planes.Unlock2D() };
            pixels.flatten()
        } else {
            let (mut data, mut length) = (std::ptr::null_mut(), 0u32);
            unsafe { buffer.Lock(&mut data, None, Some(&mut length)) }.ok()?;
            let stride = self
                .stride
                .unwrap_or(layout.default_stride() as i32)
                .unsigned_abs() as usize;
            let bottom_up = self.stride.is_some_and(|s| s < 0);
            let pixels = (!data.is_null()).then(|| {
                let data = unsafe { std::slice::from_raw_parts(data, length as usize) };
                layout.rgba(data, stride, bottom_up)
            });
            let _ = unsafe { buffer.Unlock() };
            pixels.flatten()
        }?;
        Some((layout.visible.width, layout.visible.height, pixels))
    }
}

/// An aperture attribute (an MFVideoArea) as the part to show.
fn aperture(t: &IMFMediaType, key: &GUID) -> Option<Area> {
    let mut area = MFVideoArea::default();
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(
            (&mut area as *mut MFVideoArea).cast::<u8>(),
            std::mem::size_of::<MFVideoArea>(),
        )
    };
    unsafe { t.GetBlob(key, bytes, None) }.ok()?;
    Some(Area {
        x: u32::try_from(area.OffsetX.value).ok()?,
        y: u32::try_from(area.OffsetY.value).ok()?,
        width: u32::try_from(area.Area.cx).ok()?,
        height: u32::try_from(area.Area.cy).ok()?,
    })
}

/// The default sound output, through WASAPI in shared mode.
struct Output {
    client: IAudioClient,
    render: IAudioRenderClient,
    volume: Option<IAudioStreamVolume>,
    /// How far the output has really played (on Wine the padding drops as
    /// sound moves on to PulseAudio, before it's heard), in `frequency`
    /// units a second.
    clock: IAudioClock,
    frequency: u64,
    /// Frames.
    buffer: u32,
    format: convert::Output,
    /// Whether Windows converts the file's format (else we resample).
    converted: bool,
}

impl Output {
    fn open(rate: u32, channels: usize) -> Result<Self, String> {
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(failed("Sound devices"))?;
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(failed("No sound output"))?;
        let activate = || -> Result<IAudioClient, String> {
            unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(failed("Sound output"))
        };
        // The file's own format, which Windows converts to the output's
        // (QA, debug builds: UNTETHERED_QA_MIX skips it to cover converting
        // here)...
        let own = convert::float_format(rate, channels);
        let client = activate()?;
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        let skip = cfg!(debug_assertions) && std::env::var_os("UNTETHERED_QA_MIX").is_some();
        let converts = !skip
            && unsafe {
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    OUTPUT_BUFFER,
                    0,
                    own.as_ptr().cast(),
                    None,
                )
            }
            .is_ok();
        let (client, format) = if converts {
            let format = convert::Output {
                rate,
                channels,
                float: true,
            };
            (client, format)
        } else {
            // ...or the output's own, which we convert to.
            let client = activate()?;
            let mix = unsafe { client.GetMixFormat() }.map_err(failed("Sound format"))?;
            let format = unsafe {
                let size = 18 + usize::from(std::ptr::addr_of!((*mix).cbSize).read_unaligned());
                convert::wave_format(std::slice::from_raw_parts(mix.cast::<u8>(), size))
            };
            let initialized = format.is_some().then(|| unsafe {
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, OUTPUT_BUFFER, 0, mix, None)
            });
            unsafe { CoTaskMemFree(Some(mix.cast_const().cast())) };
            let format = format.ok_or("The sound output's format isn't supported.")?;
            initialized.transpose().map_err(failed("Sound output"))?;
            (client, format)
        };
        let buffer = unsafe { client.GetBufferSize() }.map_err(failed("Sound output"))?;
        let render =
            unsafe { client.GetService::<IAudioRenderClient>() }.map_err(failed("Sound output"))?;
        let volume = unsafe { client.GetService::<IAudioStreamVolume>() }.ok();
        let clock =
            unsafe { client.GetService::<IAudioClock>() }.map_err(failed("Sound output"))?;
        let frequency = unsafe { clock.GetFrequency() }
            .map_err(failed("Sound output"))?
            .max(1);
        Ok(Self {
            client,
            render,
            volume,
            clock,
            frequency,
            buffer,
            format,
            converted: converts,
        })
    }

    /// Frames waiting to be played.
    fn queued(&self) -> Result<u32, String> {
        unsafe { self.client.GetCurrentPadding() }.map_err(failed("Sound output"))
    }

    /// The output clock's position (since it was last reset).
    fn heard(&self) -> Option<u64> {
        let mut position = 0;
        unsafe { self.clock.GetPosition(&mut position, None) }.ok()?;
        Some(position)
    }

    fn heard_time(&self) -> Option<Duration> {
        let position = self.heard()?;
        Some(Duration::from_secs_f64(
            position as f64 / self.frequency as f64,
        ))
    }

    /// Write interleaved samples in the output's channels.
    fn write(&self, samples: &[f32]) -> Result<(), String> {
        let frames = samples.len() / self.format.channels;
        if frames == 0 {
            return Ok(());
        }
        let width = if self.format.float { 4 } else { 2 };
        unsafe {
            let data = self
                .render
                .GetBuffer(frames as u32)
                .map_err(failed("Sound output"))?;
            let out = std::slice::from_raw_parts_mut(data, frames * self.format.channels * width);
            convert::write_samples(samples, self.format.float, out);
            self.render
                .ReleaseBuffer(frames as u32, 0)
                .map_err(failed("Sound output"))
        }
    }

    fn silence(&self, frames: u32) -> Result<(), String> {
        if frames == 0 {
            return Ok(());
        }
        unsafe {
            self.render
                .GetBuffer(frames)
                .map_err(failed("Sound output"))?;
            self.render
                .ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                .map_err(failed("Sound output"))
        }
    }

    fn running(&self, running: bool) {
        let _ = unsafe {
            if running {
                self.client.Start()
            } else {
                self.client.Stop()
            }
        };
    }

    /// Drop what's waiting (after a seek).
    fn flush(&self) {
        unsafe {
            let _ = self.client.Stop();
            let _ = self.client.Reset();
        }
    }

    fn mute(&self, muted: bool) {
        if let Some(volume) = &self.volume {
            let level = if muted { 0. } else { 1. };
            let _ = unsafe { volume.SetAllVolumes(&vec![level; self.format.channels]) };
        }
    }
}

struct Audio {
    output: Output,
    /// The decoded sound: rate, channels, and float rather than 16-bit.
    rate: u32,
    channels: usize,
    float: bool,
    resampler: Resampler,
    /// Sound in the output's format, decoded and not yet written.
    queue: VecDeque<f32>,
    /// The time of the queue's first frame (of the next frame decoded when
    /// it's empty); none until the first after opening or a seek.
    next: Option<Duration>,
    /// Sound before this (a seek's target) is dropped.
    from: Option<Duration>,
    done: bool,
    /// Frames written to the output (sound and silence) since it was last
    /// flushed.
    written: u64,
    /// The file's time of the first frame written since then.
    origin: Option<Duration>,
    /// What the output played beyond what was written (running dry, where
    /// it counts that), which doesn't move the sound on.
    gap: Duration,
    /// The output clock's position when it last moved, and when that was.
    moved: (u64, Instant),
}

impl Audio {
    fn open(reader: &IMFSourceReader) -> Result<Option<Self>, String> {
        if unsafe { reader.GetNativeMediaType(AUDIO, 0) }.is_err() {
            return Ok(None);
        }
        unsafe { reader.SetStreamSelection(AUDIO, true) }.map_err(failed("Audio stream"))?;
        let set = |subtype: &GUID, bits: u32| {
            media_type(&MFMediaType_Audio, subtype)
                .and_then(|t| {
                    unsafe { t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, bits) }?;
                    Ok(t)
                })
                .and_then(|t| unsafe { reader.SetCurrentMediaType(AUDIO, None, &t) })
                .is_ok()
        };
        let float = if set(&MFAudioFormat_Float, 32) {
            true
        } else if set(&MFAudioFormat_PCM, 16) {
            false
        } else {
            // Sound Windows can't decode: the picture plays silent.
            unsafe { reader.SetStreamSelection(AUDIO, false) }.map_err(failed("Audio stream"))?;
            return Ok(None);
        };
        let t = unsafe { reader.GetCurrentMediaType(AUDIO) }.map_err(failed("Audio format"))?;
        let rate = unsafe { t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND) }
            .map_err(failed("Audio format"))?;
        let channels = unsafe { t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS) }
            .map_err(failed("Audio format"))? as usize;
        let output = match Output::open(rate, channels) {
            Ok(output) => output,
            Err(reason) => {
                // No sound output: the picture plays silent.
                eprintln!("Player: {reason}");
                unsafe { reader.SetStreamSelection(AUDIO, false) }
                    .map_err(failed("Audio stream"))?;
                return Ok(None);
            }
        };
        let resampler = Resampler::new(rate, output.format.rate, output.format.channels);
        Ok(Some(Self {
            output,
            rate,
            channels,
            float,
            resampler,
            queue: VecDeque::new(),
            next: None,
            from: None,
            done: false,
            written: 0,
            origin: None,
            gap: Duration::ZERO,
            moved: (0, Instant::now()),
        }))
    }

    fn queued_frames(&self) -> usize {
        self.queue.len() / self.output.format.channels
    }

    /// Where the sound being heard is in the file, while it plays: the
    /// clock (Playback::step).
    fn position(&mut self) -> Option<Duration> {
        let origin = self.origin?;
        if self.drained() {
            return None;
        }
        let heard = self.output.heard_time()?;
        let written = convert::frames_time(self.written as usize, self.output.format.rate);
        let (at, gap) = convert::sound_position(origin, heard, written, self.gap);
        self.gap = gap;
        Some(at)
    }

    /// Whether the output has held sound for a while without playing any.
    fn stalled(&mut self) -> bool {
        let heard = self.output.heard().unwrap_or(0);
        let waiting = self.output.queued().is_ok_and(|q| q > 0);
        if heard != self.moved.0 || !waiting {
            self.moved = (heard, Instant::now());
            return false;
        }
        self.moved.1.elapsed() > STALL
    }

    /// Playing (again): the output clock starts moving from here.
    fn start(&mut self) {
        self.moved = (self.output.heard().unwrap_or(0), Instant::now());
        self.output.running(true);
    }

    /// Decode the next sound into the queue; false at the end.
    fn decode(&mut self, reader: &IMFSourceReader) -> Result<bool, String> {
        while !self.done {
            let (flags, time, sample) = read_sample(reader, AUDIO)?;
            if has(flags, MF_SOURCE_READERF_ENDOFSTREAM) {
                self.done = true;
            }
            let Some(sample) = sample else {
                continue;
            };
            let Some(mut samples) = self.samples(&sample) else {
                continue;
            };
            let mut start = convert::from_hns(time);
            // After a seek, what's before the target is dropped.
            if let Some(from) = self.from {
                let frames = samples.len() / self.channels.max(1);
                let skip = convert::frames(from.saturating_sub(start), self.rate).min(frames);
                samples.drain(..skip * self.channels);
                if samples.is_empty() {
                    continue;
                }
                start = start.max(from);
                self.from = None;
            }
            let out = self.output.format;
            let remixed = convert::remix(&samples, self.channels, out.channels);
            let resampled = self.resampler.process(&remixed);
            if self.next.is_none() {
                self.next = Some(start);
            }
            self.queue.extend(resampled);
            return Ok(true);
        }
        Ok(false)
    }

    /// A decoded sample's sound as floats.
    fn samples(&self, sample: &IMFSample) -> Option<Vec<f32>> {
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }.ok()?;
        let (mut data, mut length) = (std::ptr::null_mut(), 0u32);
        unsafe { buffer.Lock(&mut data, None, Some(&mut length)) }.ok()?;
        let samples = (!data.is_null()).then(|| {
            let bytes = unsafe { std::slice::from_raw_parts(data, length as usize) };
            if self.float {
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|s| f32::from_le_bytes(*s))
                    .collect()
            } else {
                convert::pcm16(bytes)
            }
        });
        let _ = unsafe { buffer.Unlock() };
        samples
    }

    /// Keep the output holding `AHEAD` of sound. The first after a flush
    /// starts at the clock, after silence if the sound starts later.
    fn fill(&mut self, reader: &IMFSourceReader, now: Duration) -> Result<(), String> {
        let out = self.output.format;
        let mut queued = self.output.queued()?;
        loop {
            let held = convert::frames_time(queued as usize, out.rate);
            let free = self.output.buffer.saturating_sub(queued) as usize;
            let room = convert::frames(AHEAD.saturating_sub(held), out.rate).min(free);
            if room == 0 {
                return Ok(());
            }
            if self.queue.is_empty() && !self.decode(reader)? {
                return Ok(());
            }
            let Some(next) = self.next else {
                return Ok(());
            };
            let origin =
                *self
                    .origin
                    .get_or_insert(if next > now + LATE_SOUND { now } else { next });
            let end = origin + convert::frames_time(self.written as usize, out.rate);
            let n = if next > end + LATE_SOUND {
                let n = convert::frames(next - end, out.rate).clamp(1, room);
                self.output.silence(n as u32)?;
                n
            } else {
                let n = room.min(self.queued_frames());
                let samples: Vec<f32> = self.queue.drain(..n * out.channels).collect();
                self.output.write(&samples)?;
                self.next = Some(next + convert::frames_time(n, out.rate));
                n
            };
            queued += n as u32;
            self.written += n as u64;
        }
    }

    fn seek(&mut self, at: Duration, playing: bool) {
        self.output.flush();
        self.written = 0;
        self.origin = None;
        self.gap = Duration::ZERO;
        self.queue.clear();
        self.next = None;
        self.from = Some(at);
        self.done = false;
        self.resampler = Resampler::new(
            self.rate,
            self.output.format.rate,
            self.output.format.channels,
        );
        if playing {
            self.start();
        }
    }

    /// Whether everything decoded has been heard.
    fn drained(&self) -> bool {
        self.done && self.queue.is_empty() && self.output.queued().is_ok_and(|q| q == 0)
    }
}

/// Where playback is, in the file's time.
struct Clock {
    base: Duration,
    since: Option<Instant>,
}

impl Clock {
    fn now(&self) -> Duration {
        self.base + self.since.map_or(Duration::ZERO, |s| s.elapsed())
    }
    fn run(&mut self, running: bool) {
        match (running, self.since) {
            (true, None) => self.since = Some(Instant::now()),
            (false, Some(_)) => {
                self.base = self.now();
                self.since = None;
            }
            _ => {}
        }
    }
    fn set(&mut self, at: Duration) {
        self.base = at;
        if self.since.is_some() {
            self.since = Some(Instant::now());
        }
    }
}

struct Playback<'a> {
    reader: IMFSourceReader,
    events: &'a async_channel::Sender<Event>,
    shared: &'a Shared,
    video: Option<Video>,
    audio: Option<Audio>,
    duration: Option<Duration>,
    clock: Clock,
    playing: bool,
    /// The end was reported.
    ended: bool,
}

impl<'a> Playback<'a> {
    fn new(
        bytes: &[u8],
        events: &'a async_channel::Sender<Event>,
        shared: &'a Shared,
    ) -> Result<Self, String> {
        let reader = open_reader(bytes)?;
        let video = Video::open(&reader)?;
        let audio = Audio::open(&reader)?;
        if video.is_none() && audio.is_none() {
            return Err("Windows can't play this file's picture or sound.".into());
        }
        let duration = duration(&reader);
        if let Some(d) = duration {
            shared
                .duration
                .store(d.as_nanos() as u64, Ordering::Relaxed);
        }
        Ok(Self {
            reader,
            events,
            shared,
            video,
            audio,
            duration,
            clock: Clock {
                base: Duration::ZERO,
                since: None,
            },
            playing: false,
            ended: false,
        })
    }

    fn run(&mut self, inbox: &mpsc::Receiver<Command>) -> Result<(), String> {
        if let Some(video) = &mut self.video {
            video.preroll(&self.reader, Duration::ZERO, self.events)?;
        }
        if let Ok(mut formats) = self.shared.formats.lock() {
            *formats = describe(self.video.as_ref(), self.audio.as_ref());
        }
        self.set_playing(true);
        loop {
            let wait = if self.playing && !self.ended {
                Some(self.step()?)
            } else {
                None
            };
            let command = match wait {
                Some(wait) => match inbox.recv_timeout(wait) {
                    Ok(command) => Some(command),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                },
                None => match inbox.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return Ok(()),
                },
            };
            if let Some(command) = command {
                self.command(command)?;
                while let Ok(command) = inbox.try_recv() {
                    self.command(command)?;
                }
            }
            if self.events.is_closed() {
                return Ok(());
            }
        }
    }

    /// Play on: sound up to the output's reserve, the picture that's due;
    /// how long to wait before the next step.
    fn step(&mut self) -> Result<Duration, String> {
        // While the sound plays, it's the clock: the picture follows what's
        // heard, however late the output starts or plays.
        if let Some(at) = self.audio.as_mut().and_then(Audio::position) {
            self.clock.set(at);
        }
        let now = self.clock.now();
        self.publish(now);
        let mut wait = Duration::from_millis(10);
        if let Some(audio) = &mut self.audio {
            let lost = match audio.fill(&self.reader, now) {
                Err(reason) => Some(reason),
                Ok(()) if audio.stalled() => Some("the sound output stopped playing".into()),
                Ok(()) => None,
            };
            // A sound output that went away (or sound that stopped
            // decoding) leaves the picture playing.
            if let Some(reason) = lost {
                eprintln!("Player: {reason}; playing on silent.");
                self.audio = None;
                let _ = unsafe { self.reader.SetStreamSelection(AUDIO, false) };
            }
        }
        if let Some(video) = &mut self.video
            && let Some(due) = video.advance(&self.reader, now, self.events)?
        {
            wait = wait.min(due);
        }
        let pictures_done = self
            .video
            .as_ref()
            .is_none_or(|v| v.done && v.pending.is_none());
        let sound_done = self.audio.as_ref().is_none_or(Audio::drained);
        // Past the end by a second, whatever the output says.
        let late = self
            .duration
            .is_some_and(|d| now > d + Duration::from_secs(1));
        if pictures_done && (sound_done || late) {
            self.ended = true;
            if let Some(d) = self.duration {
                self.publish(d);
            }
            let _ = self.events.send_blocking(Event::Ended);
        }
        Ok(wait)
    }

    fn publish(&self, now: Duration) {
        let at = self.duration.map_or(now, |d| now.min(d));
        self.shared
            .position
            .store(at.as_nanos() as u64, Ordering::Relaxed);
    }

    fn command(&mut self, command: Command) -> Result<(), String> {
        match command {
            Command::Play(playing) => self.set_playing(playing),
            Command::Seek(at) => self.seek(at)?,
            Command::Mute(muted) => {
                if let Some(audio) = &self.audio {
                    audio.output.mute(muted);
                }
            }
        }
        Ok(())
    }

    fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
        self.clock.run(playing);
        if let Some(audio) = &mut self.audio {
            if playing {
                audio.start();
            } else {
                audio.output.running(false);
            }
        }
    }

    fn seek(&mut self, at: Duration) -> Result<(), String> {
        let at = self.duration.map_or(at, |d| at.min(d));
        let position = PROPVARIANT::from(convert::to_hns(at));
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &position) }
            .map_err(failed("Seeking failed"))?;
        self.clock.set(at);
        self.ended = false;
        self.publish(at);
        if let Some(audio) = &mut self.audio {
            audio.seek(at, self.playing);
        }
        if let Some(video) = &mut self.video {
            video.pending = None;
            video.done = false;
            video.preroll(&self.reader, at, self.events)?;
        }
        Ok(())
    }
}

/// The formats chosen, for the QA report.
fn describe(video: Option<&Video>, audio: Option<&Audio>) -> String {
    let picture = video.map_or("no picture".to_owned(), |v| {
        let l = v.layout;
        format!(
            "picture {:?} {}x{} (showing {}x{} at {},{}), stride {:?}, {} buffers, {:?}",
            l.pixels,
            l.width,
            l.height,
            l.visible.width,
            l.visible.height,
            l.visible.x,
            l.visible.y,
            v.stride,
            match v.two_d.get() {
                Some(true) => "2D",
                Some(false) => "plain",
                None => "no",
            },
            l.yuv,
        )
    });
    let sound = audio.map_or("no sound".to_owned(), |a| {
        let o = a.output.format;
        format!(
            "sound {} {} Hz x{} -> output {} Hz x{} {} ({})",
            if a.float { "float" } else { "16-bit" },
            a.rate,
            a.channels,
            o.rate,
            o.channels,
            if o.float { "float" } else { "16-bit" },
            if a.output.converted {
                "Windows converts"
            } else {
                "resampled here"
            },
        )
    });
    format!("{picture}; {sound}")
}

/// Read a video's first frame and duration without playing it.
pub fn poster(path: &Path) -> Result<Poster, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let _com = Com::start()?;
    let reader = open_reader(&bytes)?;
    let mut video = Video::open(&reader)?.ok_or("This video has no picture.")?;
    let frame = video.read(&reader)?.ok_or("This video has no picture.")?;
    let (width, height, pixels) = video
        .rgba(&frame.sample)
        .ok_or("This video has no picture.")?;
    Ok(Poster {
        width,
        height,
        pixels,
        duration: duration(&reader),
    })
}
