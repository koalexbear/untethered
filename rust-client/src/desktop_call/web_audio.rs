//! A call's local audio in the browser: what `audio.rs` and `voice.rs` are on
//! the desktop, under the same names, so the call itself doesn't tell them
//! apart. The sound stays in the browser's audio graph (`web/call-audio.js`),
//! off the page's thread, which also draws the window. The browser cancels
//! echo, suppresses noise and controls gain; the voice-activity gate is the
//! desktop's (`web/call-gate.js`).
use super::{
    AudioMode, DeviceNotices, InputLevel, Port, Result, Route, TalkGate,
    rt::{self, AbortHandle},
};
use crate::{
    call_devices::Catalog,
    call_settings::{Noise, Sensitivity, Voice as Settings},
};
use livekit::{prelude::*, track::AudioSource};
use std::{
    cell::{Cell, RefCell},
    future::Future,
    rc::Rc,
};
use tokio::sync::watch;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::MediaStreamTrack;

mod js {
    use wasm_bindgen::prelude::*;
    use web_sys::MediaStreamTrack;

    #[wasm_bindgen(module = "/web/call-audio.js")]
    extern "C" {
        pub fn supported() -> bool;

        pub type Microphone;
        #[wasm_bindgen(catch)]
        pub async fn microphone(level: &js_sys::Function) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(method)]
        pub fn track(this: &Microphone) -> MediaStreamTrack;
        #[wasm_bindgen(method, catch)]
        pub async fn open(
            this: &Microphone,
            device: Option<String>,
            processing: &JsValue,
            ended: &js_sys::Function,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(method)]
        pub fn set(
            this: &Microphone,
            open: bool,
            volume: f32,
            threshold: Option<f32>,
            push_to_talk: bool,
        );
        #[wasm_bindgen(method)]
        pub fn shut(this: &Microphone);
        #[wasm_bindgen(method)]
        pub fn monitor(this: &Microphone, speakers: &Speakers);
        #[wasm_bindgen(method)]
        pub fn close(this: &Microphone);

        pub type Speakers;
        #[wasm_bindgen(catch)]
        pub async fn speakers() -> Result<JsValue, JsValue>;
        #[wasm_bindgen(method, catch)]
        pub async fn route(this: &Speakers, device: Option<String>) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(method)]
        pub fn set(this: &Speakers, volume: f32);
        #[wasm_bindgen(method)]
        pub fn play(this: &Speakers, track: &MediaStreamTrack) -> Voice;
        #[wasm_bindgen(method)]
        pub fn close(this: &Speakers);

        pub type Voice;
        #[wasm_bindgen(method)]
        pub fn set(this: &Voice, volume: f32);
        #[wasm_bindgen(method)]
        pub fn stop(this: &Voice);

        pub type Sound;
        #[wasm_bindgen(constructor)]
        pub fn new(
            samples: &js_sys::Int16Array,
            rate: u32,
            device: Option<String>,
            looped: bool,
        ) -> Sound;
        #[wasm_bindgen(method)]
        pub async fn finished(this: &Sound);
        #[wasm_bindgen(method)]
        pub fn stop(this: &Sound);

        pub async fn ended(track: &MediaStreamTrack);
        #[wasm_bindgen(catch)]
        pub async fn devices() -> Result<JsValue, JsValue>;
    }
}
pub(super) use js::ended;
pub(crate) use js::supported;

/// Every device the browser names: its kind (`audioinput`, `audiooutput` or
/// `videoinput`), its ID and a label.
pub(super) async fn devices() -> Vec<(String, String, String)> {
    let Ok(found) = js::devices().await else {
        return Vec::new();
    };
    js_sys::Array::from(&found)
        .iter()
        .filter_map(|d| {
            let d = js_sys::Array::from(&d);
            Some((
                d.get(0).as_string()?,
                d.get(1).as_string()?,
                d.get(2).as_string()?,
            ))
        })
        .collect()
}

/// A playing sound of the client's own. Dropping it stops it.
struct Sound(js::Sound);
impl Drop for Sound {
    fn drop(&mut self) {
        self.0.stop();
    }
}
/// Play 48 kHz mono samples to the end.
pub(crate) async fn play_sound(device: Option<String>, samples: &[i16]) {
    let sound = Sound(js::Sound::new(
        &samples.into(),
        crate::sounds::RATE,
        device,
        false,
    ));
    sound.0.finished().await;
}
/// Play 16 kHz mono sound over and over, until this is dropped.
pub(crate) async fn loop_sound(cycle: &[u8]) {
    let samples: Vec<i16> = cycle
        .chunks_exact(2)
        .map(|s| i16::from_le_bytes([s[0], s[1]]))
        .collect();
    let sound = Sound(js::Sound::new(
        &samples.as_slice().into(),
        16_000,
        None,
        true,
    ));
    sound.0.finished().await;
}

/// The browser's audio devices.
#[derive(Clone)]
pub(super) struct Io;
pub(super) fn platform() -> Io {
    Io
}
impl Io {
    pub(super) fn list_devices(&self) -> rt::BoxFuture<'static, Result<Catalog>> {
        Box::pin(async { Ok(Catalog::named(devices().await)) })
    }
}

/// What a remote track carries, for the listener's settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Voice,
    /// Muted by unchecking Play shared audio.
    Share,
}
impl From<TrackSource> for Kind {
    fn from(source: TrackSource) -> Self {
        if source == TrackSource::ScreenshareAudio {
            Self::Share
        } else {
            Self::Voice
        }
    }
}
fn gain(mode: &AudioMode, kind: Kind, user: Option<&str>) -> f32 {
    if mode.deafened || kind == Kind::Share && mode.share_silent {
        0.
    } else {
        f32::from(user.map_or(100, |u| mode.volume(u))) / 100.
    }
}

/// A remote track playing. Dropping it stops it.
struct Entry {
    id: u64,
    kind: Kind,
    // Volume follows the Matrix user, so a replaced track keeps it.
    user: Option<String>,
    js: js::Voice,
}
impl Drop for Entry {
    fn drop(&mut self) {
        self.js.stop();
    }
}
/// The open speakers and what plays through them.
struct Output {
    js: js::Speakers,
    next: Cell<u64>,
    playing: RefCell<Vec<Entry>>,
}
impl Output {
    fn apply(&self, mode: &AudioMode) {
        self.js.set(f32::from(mode.voice.output_volume) / 100.);
        for entry in &*self.playing.borrow() {
            entry.js.set(gain(mode, entry.kind, entry.user.as_deref()));
        }
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.playing.borrow_mut().clear();
        self.js.close();
    }
}
/// Takes its track out of the speakers with it.
struct Playing(Rc<Output>, u64);
impl Drop for Playing {
    fn drop(&mut self) {
        self.0.playing.borrow_mut().retain(|e| e.id != self.1);
    }
}

/// One call's playback. Dropping it closes the speakers.
pub(super) struct Mixer {
    /// None until the browser has opened them.
    output: watch::Receiver<Option<Rc<Output>>>,
    mode: watch::Receiver<AudioMode>,
    task: AbortHandle,
}
impl Drop for Mixer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Mixer {
    pub(super) fn start(_: Io, mode: watch::Receiver<AudioMode>, notices: DeviceNotices) -> Self {
        let (opened, output) = watch::channel(None);
        let task = rt::spawn(run(opened, mode.clone(), notices));
        Self { output, mode, task }
    }
    async fn output(mut output: watch::Receiver<Option<Rc<Output>>>) -> Option<Rc<Output>> {
        let output = output.wait_for(Option::is_some).await.ok()?;
        output.clone()
    }
    /// Play a remote track until it ends or the returned future is dropped.
    pub(super) fn play(
        &self,
        track: RemoteAudioTrack,
        kind: Kind,
        user: Option<String>,
    ) -> impl Future<Output = Result<()>> + 'static {
        let (output, mode) = (self.output.clone(), self.mode.clone());
        async move {
            let Some(output) = Self::output(output).await else {
                return Ok(());
            };
            let track = track.rtc_track();
            let js = output.js.play(&track);
            js.set(gain(&mode.borrow(), kind, user.as_deref()));
            let id = output.next.replace(output.next.get() + 1);
            output
                .playing
                .borrow_mut()
                .push(Entry { id, kind, user, js });
            let _playing = Playing(output, id);
            js::ended(&track).await;
            Ok(())
        }
    }
    /// The browser cancels echo from what the page plays by itself.
    pub(super) fn far_end(&self, (): ()) {}
}
/// Open the speakers, then follow the listener's volumes and device.
async fn run(
    opened: watch::Sender<Option<Rc<Output>>>,
    mut mode: watch::Receiver<AudioMode>,
    notices: DeviceNotices,
) {
    let output = rt::finish(async {
        js::speakers().await.map(|js| {
            Rc::new(Output {
                js: js.unchecked_into(),
                next: Cell::new(0),
                playing: RefCell::default(),
            })
        })
    });
    let Ok(output) = output.await else {
        let revision = mode.borrow().speaker.revision;
        return notices.report(Port::Speaker, revision, true).await;
    };
    opened.send_replace(Some(output.clone()));
    let mut routed = None;
    loop {
        let route = {
            let mode = mode.borrow_and_update();
            output.apply(&mode);
            mode.speaker.clone()
        };
        if routed.as_ref() != Some(&route) {
            let played = output.js.route(route.name.clone()).await;
            let failed = !played.is_ok_and(|ok| ok.is_truthy());
            notices.report(Port::Speaker, route.revision, failed).await;
            routed = Some(route);
        }
        if mode.changed().await.is_err() {
            return;
        }
    }
}

/// What the browser itself does to the microphone's sound. Changing it opens
/// the microphone anew: not every browser can change it while it's open.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Processing {
    echo: bool,
    noise: bool,
    gain: bool,
}
impl Processing {
    fn of(settings: &Settings) -> Self {
        Self {
            echo: settings.echo_cancellation,
            // Strong is RNNoise on the desktop; a browser has its own only.
            noise: settings.noise() != Noise::Off,
            gain: settings.gain_control,
        }
    }
    fn js(self) -> JsValue {
        let constraints = js_sys::Object::new();
        for (name, on) in [
            ("echoCancellation", self.echo),
            ("noiseSuppression", self.noise),
            ("autoGainControl", self.gain),
        ] {
            let _ = js_sys::Reflect::set(&constraints, &name.into(), &on.into());
        }
        constraints.into()
    }
}

/// The call's microphone: one outgoing track, whichever device feeds it.
#[derive(Clone)]
pub(super) struct MicSource(Rc<Mic>);
struct Mic {
    js: js::Microphone,
    levels: watch::Receiver<InputLevel>,
    // The audio graph calls it while the microphone exists.
    _level: Closure<dyn FnMut(f32, bool)>,
}
impl Drop for Mic {
    fn drop(&mut self) {
        self.js.close();
    }
}
pub(super) async fn mic_source() -> Result<MicSource> {
    rt::finish(microphone()).await
}
async fn microphone() -> Result<MicSource> {
    let (level, levels) = watch::channel(InputLevel::default());
    let level = Closure::new(move |db, voice| {
        level.send_replace(InputLevel { db, voice });
    });
    let js = js::microphone(level.as_ref().unchecked_ref())
        .await
        .map_err(|_| "This browser couldn’t start audio for the call.")?;
    Ok(MicSource(Rc::new(Mic {
        js: js.unchecked_into(),
        levels,
        _level: level,
    })))
}
impl MicSource {
    pub(super) fn rtc(&self) -> AudioSource {
        AudioSource::new(self.0.js.track())
    }
    /// Nothing waits in the browser's graph.
    pub(super) fn clear_buffer(&self) {}
    /// Send `route` until its device stops (returning) or this is dropped.
    /// `opened` runs each time the device has opened.
    async fn listen(
        &self,
        route: &Route,
        settings: &watch::Receiver<AudioMode>,
        voice: &Voice,
        mut opened: impl AsyncFnMut(),
    ) {
        /// Lets go of the device, also when the call stops listening.
        struct Open<'a>(&'a js::Microphone);
        impl Drop for Open<'_> {
            fn drop(&mut self) {
                self.0.set(false, 1., None, false);
                self.0.shut();
            }
        }
        let mic = &self.0;
        let (mut settings, mut levels) = (settings.clone(), mic.levels.clone());
        loop {
            let processing = Processing::of(&settings.borrow_and_update().voice);
            let _open = Open(&mic.js);
            let (stopped, ended) = async_channel::bounded::<()>(1);
            let stopped = Closure::<dyn FnMut()>::new(move || {
                let _ = stopped.try_send(());
            });
            let wanted = processing.js();
            let device = mic.js.open(
                route.name.clone(),
                &wanted,
                stopped.as_ref().unchecked_ref(),
            );
            if !device.await.is_ok_and(|open| open.is_truthy()) {
                return;
            }
            opened().await;
            loop {
                {
                    let mode = settings.borrow_and_update();
                    if Processing::of(&mode.voice) != processing {
                        break;
                    }
                    let threshold = match mode.voice.sensitivity() {
                        Sensitivity::Auto => None,
                        Sensitivity::Threshold(db) => Some(db),
                    };
                    mic.js.set(
                        true,
                        f32::from(mode.voice.input_volume) / 100.,
                        threshold,
                        mode.talk != TalkGate::Open,
                    );
                }
                loop {
                    tokio::select! {
                        biased;
                        _ = ended.recv() => return,
                        changed = settings.changed() => match changed {
                            Ok(()) => break,
                            Err(_) => return,
                        },
                        _ = levels.changed() => voice.heard(*levels.borrow_and_update()),
                    }
                }
            }
        }
    }
}

/// The microphone's level and whether you're speaking, for one call.
#[derive(Clone)]
pub(super) struct Voice {
    level: watch::Sender<InputLevel>,
    talking: watch::Sender<bool>,
}
impl Voice {
    /// `level` is the call's meter, kept across sessions of the call.
    pub(super) fn new(level: watch::Sender<InputLevel>) -> Self {
        Self {
            level,
            talking: watch::Sender::new(false),
        }
    }
    pub(super) fn reference(&self) {}
    fn heard(&self, level: InputLevel) {
        self.level.send_if_modified(|shown| {
            let changed = *shown != level;
            *shown = level;
            changed
        });
        self.talking
            .send_if_modified(|t| std::mem::replace(t, level.voice) != level.voice);
    }
    /// The microphone is closed (muted, deafened, waiting for the talk key or
    /// failed): no level and no speaking.
    pub(super) fn closed(&self) {
        self.heard(InputLevel::default());
    }
    pub(super) fn talking(&self) -> watch::Receiver<bool> {
        self.talking.subscribe()
    }
}

/// Send the microphone at `route` until it stops. A device that fails isn't
/// the end of the call: you can choose another.
pub(super) async fn capture(
    _: &Io,
    src: &MicSource,
    publication: &LocalTrackPublication,
    route: &Route,
    notices: &DeviceNotices,
    settings: &watch::Receiver<AudioMode>,
    voice: &Voice,
) -> Result<()> {
    src.listen(route, settings, voice, async || {
        if publication.is_muted() {
            publication.unmute();
        }
        notices.report(Port::Mic, route.revision, false).await;
    })
    .await;
    Ok(())
}

/// The Voice & Video page's mic test: the microphone as a call would send
/// it, played back. `device_test.rs` is the desktop's.
pub(crate) async fn mic_test(
    mut mode: watch::Receiver<AudioMode>,
    level: watch::Sender<InputLevel>,
) -> Result<()> {
    const SPEAKER: &str = "Speaker unavailable. Choose another output.";
    // The mixer reports a speaker that fails; nothing else uses the channel.
    let (events, failures) = async_channel::unbounded();
    let notices = DeviceNotices {
        events,
        room: String::new(),
    };
    let mixer = Mixer::start(Io, mode.clone(), notices);
    let src = mic_source().await?;
    let voice = Voice::new(level);
    let test = async {
        let output = Mixer::output(mixer.output.clone()).await.ok_or(SPEAKER)?;
        src.0.js.monitor(&output.js);
        let settings = mode.clone();
        loop {
            let route = mode.borrow_and_update().mic.clone();
            tokio::select! {
                biased;
                changed = mode.wait_for(|s| s.mic.revision != route.revision) => {
                    changed.map_err(|_| "The mic test ended.")?;
                }
                () = src.listen(&route, &settings, &voice, async || ()) => {
                    return Err("Microphone unavailable. Choose another input.");
                }
            }
        }
    };
    let speaker = async {
        loop {
            match failures.recv().await {
                Ok(notice) if notice["data"]["failed"] == true => return Err(SPEAKER),
                Ok(_) => {}
                Err(_) => std::future::pending::<()>().await,
            }
        }
    };
    let result = tokio::select! {
        result = test => result,
        result = speaker => result,
    };
    voice.closed();
    result
}

/// The browser's track of something it captures besides the microphone.
pub(super) fn source(track: MediaStreamTrack) -> AudioSource {
    AudioSource::new(track)
}
