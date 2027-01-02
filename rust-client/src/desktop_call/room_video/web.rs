//! Cameras, screens and pictures in the browser (`web/call-video.js`). The
//! browser captures, encodes and decodes; only the pictures the window draws
//! come here, each at the size its tile needs.
use super::*;
use livekit::track::VideoSource as Sent;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::MediaStreamTrack;

mod js {
    use wasm_bindgen::prelude::*;
    use web_sys::MediaStreamTrack;

    #[wasm_bindgen(module = "/web/call-video.js")]
    extern "C" {
        #[derive(Clone)]
        pub type Capture;
        #[wasm_bindgen(catch)]
        pub async fn camera(
            device: Option<String>,
            width: u32,
            height: u32,
            fps: u32,
        ) -> Result<JsValue, JsValue>;
        pub fn can_share() -> bool;
        #[wasm_bindgen(catch)]
        pub async fn screen(
            width: u32,
            height: u32,
            fps: u32,
            sound: bool,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(method)]
        pub fn track(this: &Capture) -> MediaStreamTrack;
        #[wasm_bindgen(method)]
        pub fn sound(this: &Capture) -> Option<MediaStreamTrack>;
        #[wasm_bindgen(method, catch)]
        pub async fn resize(
            this: &Capture,
            width: u32,
            height: u32,
            fps: u32,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(method)]
        pub async fn finished(this: &Capture);
        #[wasm_bindgen(method)]
        pub fn close(this: &Capture);

        pub type Pictures;
        #[wasm_bindgen(constructor)]
        pub fn new(track: &MediaStreamTrack) -> Pictures;
        #[wasm_bindgen(method)]
        pub async fn next(this: &Pictures, width: u32, height: u32) -> JsValue;
        #[wasm_bindgen(method)]
        pub fn stop(this: &Pictures);
    }
}
/// Whether this browser can share a screen; phones' mostly can't.
pub(crate) use js::can_share;

pub(crate) async fn list_cameras() -> Result<Vec<CameraChoice>> {
    Ok(crate::desktop_call::audio::devices()
        .await
        .into_iter()
        .filter(|(kind, ..)| kind == "videoinput")
        .map(|(_, target, label)| CameraChoice::Source { target, label })
        .collect())
}

/// An open camera or screen. Dropping it lets go of it.
pub(super) struct Reader(js::Capture);
impl Drop for Reader {
    fn drop(&mut self) {
        self.0.close();
    }
}
impl Reader {
    /// What `request` opens, closed at once if the call has moved on: you can
    /// still answer the browser's picker then.
    async fn opened(
        request: impl Future<Output = std::result::Result<JsValue, JsValue>> + 'static,
    ) -> std::result::Result<Self, JsValue> {
        rt::finish(async { request.await.map(|capture| Self(capture.unchecked_into())) }).await
    }
    /// What you choose in the browser's picker. It never shares the same
    /// thing again without asking, so there's no token.
    pub(super) async fn screen(
        settings: ShareSettings,
        sound: bool,
    ) -> Result<(Self, Option<String>)> {
        let Quality {
            width, height, fps, ..
        } = settings.quality();
        match Self::opened(js::screen(width, height, fps, sound)).await {
            Ok(reader) => Ok((reader, None)),
            Err(why) if why == "denied" => Err("Nothing was chosen to share."),
            Err(_) => Err("Your browser couldn’t share the screen."),
        }
    }
    /// The same screen or window at other settings (Stream settings).
    pub(super) async fn reopen(self, settings: ShareSettings) -> Result<Self> {
        let Quality {
            width, height, fps, ..
        } = settings.quality();
        // A browser that can't keeps sending what it did.
        let _ = self.0.resize(width, height, fps).await;
        Ok(self)
    }
    pub(super) async fn camera(route: &CameraChoice, quality: Quality) -> Result<Self> {
        let device = route.target().map(str::to_owned);
        let request = js::camera(device, quality.width, quality.height, quality.fps);
        match Self::opened(request).await {
            Ok(reader) => Ok(reader),
            Err(why) if why == "denied" => Err("Your browser didn’t allow the camera."),
            Err(why) if why == "missing" => {
                Err("No such camera. Choose another in Voice & Video settings.")
            }
            Err(_) => Err("Could not open the camera. Another app may be using it."),
        }
    }
    pub(super) fn track(&self) -> MediaStreamTrack {
        self.0.track()
    }
    /// The sound that came with a share.
    pub(super) fn sound(&self) -> Option<MediaStreamTrack> {
        self.0.sound()
    }
    /// The source stays open for [`Self::reopen`]: opening it again would ask
    /// again.
    pub(super) async fn stop(&mut self) {}
    pub(super) async fn close(&mut self) {
        self.0.close();
    }
    /// Resolves when the browser or its user ends the capture.
    async fn finished(&self) {
        self.0.finished().await;
    }
}

/// A track's pictures, for as long as something draws them.
struct Pictures(js::Pictures);
impl Drop for Pictures {
    fn drop(&mut self) {
        self.0.stop();
    }
}
impl Pictures {
    fn of(track: &MediaStreamTrack) -> Self {
        Self(js::Pictures::new(track))
    }
    /// The next new picture, no larger than `width`×`height`.
    async fn next(&self, (width, height): (u32, u32)) -> Option<Handle> {
        let picture = js_sys::Array::from(&self.0.next(width, height).await);
        let side = |v: JsValue| v.as_f64().map(|v| v as u32);
        let pixels = picture.get(2).dyn_into::<js_sys::Uint8Array>().ok()?;
        Some(Handle::from_rgba(
            side(picture.get(0))?,
            side(picture.get(1))?,
            pixels.to_vec(),
        ))
    }
}

/// The largest picture a tile at `layer` draws. The window is drawn without
/// a graphics card, so the big tile gets a camera's top layer, not more.
fn room(layer: Layer) -> (u32, u32) {
    layer.preview()
}

/// Hand `tile` the track's newest pictures while it's on screen, until
/// dropped. `unseen` is its layer before the window has drawn it.
async fn show(
    track: &MediaStreamTrack,
    tile: &Tile,
    user: &str,
    source: VideoInput,
    unseen: Layer,
) {
    let pictures = Pictures::of(track);
    let mut tick = time::interval(match source {
        VideoInput::Window => SHOW_SHARE,
        VideoInput::Camera => SHOW_EVERY,
    });
    tick.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        // A hidden tile keeps its last picture.
        let Some(layer) = tile.views.shown(&tile.sid).unwrap_or(Some(unseen)) else {
            time::sleep(SETTLE).await;
            continue;
        };
        let Some(picture) = pictures.next(room(layer)).await else {
            continue;
        };
        if tile.views.frame(&tile.sid, user, source, picture) {
            let _ = tile.events.try_send(json!({"command":"video_redraw"}));
        }
    }
}

pub(in crate::desktop_call) async fn display(
    track: RemoteVideoTrack,
    user: String,
    source: VideoInput,
    views: Previews,
    events: Sender<Value>,
) -> Result<()> {
    let tile = Tile {
        sid: track.sid().to_string(),
        views,
        events,
    };
    show(&track.rtc_track(), &tile, &user, source, Layer::High).await;
    Ok(())
}

impl Capture {
    /// Send this source and draw your own tile of it, until it ends.
    pub(super) async fn pump(
        &mut self,
        sent: Sent,
        input: VideoInput,
        preview: Option<&Tile>,
    ) -> Result<()> {
        let track = self.reader.track();
        if !sent.replace(track.clone()).await {
            return Err("Your browser couldn’t switch the video.");
        }
        let unseen = if input == VideoInput::Window {
            Layer::High
        } else {
            Layer::Low
        };
        tokio::select! {
            () = self.reader.finished() => Ok(()),
            () = async {
                match preview {
                    Some(tile) => show(&track, tile, "", input, unseen).await,
                    None => std::future::pending().await,
                }
            } => Ok(()),
        }
    }
}

/// The chosen camera for the Voice & Video page; the browser lets go of it
/// when the stream is dropped.
pub(crate) fn preview(target: Option<String>) -> impl futures_util::Stream<Item = Preview> {
    iced::stream::channel(1, async move |mut out| {
        use iced::futures::SinkExt;
        let route = target.map_or(CameraChoice::Default, |target| CameraChoice::Source {
            target,
            label: String::new(),
        });
        let run = async {
            let reader = Reader::camera(&route, PREVIEW).await?;
            let pictures = Pictures::of(&reader.track());
            let draw = async {
                let mut tick = time::interval(SECOND / PREVIEW.fps);
                tick.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
                loop {
                    tick.tick().await;
                    if let Some(picture) = pictures.next((PREVIEW.width, PREVIEW.height)).await {
                        let _ = out.try_send(Preview::Frame(picture));
                    }
                }
            };
            tokio::select! {
                () = reader.finished() => Err("The camera stopped."),
                () = draw => Ok(()),
            }
        };
        let result = run.await;
        let _ = out.send(Preview::Ended(result)).await;
    })
}
