//! Group camera and screen/window video use distinct portal grants and tracks.
use super::*;
use ashpd::desktop::{
    PersistMode, Session as PortalSession,
    camera::Camera,
    screencast::{CursorMode, Screencast, SourceType},
};
use ashpd::{zbus, zvariant};
use iced::advanced::image::{self, Allocation};
use iced::widget::image::Handle;
use livekit::options::{VideoEncoding, VideoPreset};
use livekit::webrtc::{
    prelude::{
        I420Buffer, RtcVideoSource, VideoBuffer, VideoFormatType, VideoFrame, VideoResolution,
        VideoRotation,
    },
    video_source::native::NativeVideoSource,
    video_stream::native::NativeVideoStream,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    os::fd::OwnedFd,
    sync::{Arc, Mutex},
};
use tokio::process::{Child, ChildStdout};
use uuid::Uuid;

/// Upper bounds for one published video track. A capture never upscales its
/// source past `width`×`height`; Go Live chooses these per share
/// ([`ShareSettings`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Quality {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub max_bitrate: u64,
}
impl Quality {
    pub(crate) const CAMERA: Self = Self {
        width: 1280,
        height: 720,
        fps: 30,
        max_bitrate: 1_700_000,
    };
    fn encoding(self) -> VideoEncoding {
        VideoEncoding {
            max_bitrate: self.max_bitrate,
            max_framerate: f64::from(self.fps),
        }
    }
    /// Fit a source into these bounds, keeping its aspect ratio. I420 needs
    /// even sides. An unknown source size uses the full bounds (letterboxed).
    fn fit(self, source: Option<(i32, i32)>) -> (u32, u32) {
        let (w, h) = source
            .filter(|&(w, h)| w > 0 && h > 0)
            .map_or((self.width, self.height), |(w, h)| (w as u32, h as u32));
        let scale = (f64::from(self.width) / f64::from(w))
            .min(f64::from(self.height) / f64::from(h))
            .min(1.);
        let even = |v: u32| ((f64::from(v) * scale) as u32 & !1).max(2);
        (even(w), even(h))
    }
}
/// Go Live's picture size (calls plan U4): the largest a share goes out at,
/// never more than its source. Source keeps the screen's own size, up to
/// 1440p.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Resolution {
    P720,
    #[default]
    P1080,
    Source,
}
impl Resolution {
    pub(crate) const ALL: [Self; 3] = [Self::P720, Self::P1080, Self::Source];
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::Source => "Source",
        }
    }
    fn bounds(self) -> (u32, u32) {
        match self {
            Self::P720 => (1280, 720),
            Self::P1080 => (1920, 1080),
            Self::Source => (2560, 1440),
        }
    }
}
/// What Go Live sends: a size, a frame rate and a codec. Each size and rate
/// has its own bitrate cap, so a smaller stream also costs its viewers less.
/// Quality is free: there are no tiers. The codec (calls plan C1) decides
/// whether a hardware encoder can take it (`encoding.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShareSettings {
    pub resolution: Resolution,
    pub fps: u32,
    pub codec: Codec,
}
impl Default for ShareSettings {
    fn default() -> Self {
        Self {
            resolution: Resolution::P1080,
            fps: 30,
            codec: Codec::Auto,
        }
    }
}
impl ShareSettings {
    pub(crate) const RATES: [u32; 3] = [15, 30, 60];
    pub(crate) fn quality(self) -> Quality {
        let (width, height) = self.resolution.bounds();
        let fps = if Self::RATES.contains(&self.fps) {
            self.fps
        } else {
            30
        };
        let max_bitrate = match (self.resolution, fps) {
            (Resolution::P720, 15) => 1_000_000,
            (Resolution::P720, 30) => 1_500_000,
            (Resolution::P720, _) => 2_500_000,
            (Resolution::P1080, 15) => 1_500_000,
            (Resolution::P1080, 30) => 2_500_000,
            (Resolution::P1080, _) => 4_000_000,
            (Resolution::Source, 15) => 2_500_000,
            (Resolution::Source, 30) => 4_000_000,
            (Resolution::Source, _) => 6_000_000,
        };
        Quality {
            width,
            height,
            fps,
            max_bitrate,
        }
    }
    /// "1080p, 30 fps", for the panel's status line.
    pub(crate) fn describe(self) -> String {
        format!("{}, {} fps", self.resolution.label(), self.fps)
    }
}

/// Whose screen shares a call receives (calls plan U4). A voice room
/// watches nobody's until you ask (Watch Stream); a DM watches the other
/// person's, as Discord does. A choice lasts while that person's share
/// does: a new share starts out at the call's default again. Screen-share
/// audio follows the same choice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Watching {
    auto: bool,
    /// Choices that differ from `auto`, by Matrix user.
    choices: BTreeMap<String, bool>,
}
impl Watching {
    pub(crate) fn new(auto: bool) -> Self {
        Self {
            auto,
            choices: BTreeMap::new(),
        }
    }
    pub(crate) fn watches(&self, user: &str) -> bool {
        self.choices.get(user).copied().unwrap_or(self.auto)
    }
    /// Watch `user`'s share, or stop. True if that changed anything.
    pub(crate) fn set(&mut self, user: String, on: bool) -> bool {
        if self.watches(&user) == on {
            return false;
        }
        if on == self.auto {
            self.choices.remove(&user);
        } else {
            self.choices.insert(user, on);
        }
        true
    }
    /// Forget the choices about shares that ended. True if any went.
    pub(crate) fn retain(&mut self, sharing: impl Fn(&str) -> bool) -> bool {
        let before = self.choices.len();
        self.choices.retain(|user, _| sharing(user));
        self.choices.len() != before
    }
}

/// The camera's lower simulcast layers; the top one is `Quality::CAMERA`
/// itself (1280×720). Every layer keeps the full frame rate.
const CAMERA_LAYERS: [VideoPreset; 2] = [
    VideoPreset::new(320, 180, 200_000, 30.),
    VideoPreset::new(640, 360, 600_000, 30.),
];
/// Largest frame a receiver converts for display, and its fastest redraw:
/// cameras send 30 fps, a share up to 60 (Go Live).
const SHOW_W: u32 = 1920;
const SHOW_H: u32 = 1080;
const SHOW_EVERY: Duration = Duration::from_millis(33);
const SHOW_SHARE: Duration = Duration::from_millis(16);

/// How much picture a tile needs: thumbnails and the dock preview are small,
/// the focused tile large, a grid tile in between. A camera's simulcast
/// layer follows it; screen shares have one layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Layer {
    Low,
    Medium,
    High,
}
impl Layer {
    /// The short side of this layer's picture: the camera's layers are
    /// 180, 360 and 720 lines.
    fn lines(self) -> u32 {
        match self {
            Self::Low => 180,
            Self::Medium => 360,
            Self::High => 720,
        }
    }
    /// The size to ask the SFU for, in the track's own aspect ratio. It
    /// picks the smallest layer that covers it.
    fn dimension(self, track: TrackDimension) -> TrackDimension {
        let TrackDimension(w, h) = track;
        let (w, h) = if w == 0 || h == 0 { (16, 9) } else { (w, h) };
        let scale = f64::from(self.lines()) / f64::from(w.min(h));
        let side = |v: u32| (f64::from(v) * scale).round() as u32;
        TrackDimension(side(w), side(h))
    }
    /// The largest picture of a local feed's own tile at this layer.
    fn preview(self) -> (u32, u32) {
        let h = self.lines();
        (h * 16 / 9, h)
    }
}
/// What the window shows of each feed it knows: `Some(layer)` on screen,
/// `None` hidden (scrolled away, the stage collapsed, the window closed).
/// A feed missing here is new and nothing has decided about it yet.
pub(crate) type Sight = BTreeMap<String, Option<Layer>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VideoInput {
    Window,
    Camera,
}
impl VideoInput {
    pub(crate) const ALL: [Self; 2] = [Self::Window, Self::Camera];
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Window => "Shared window",
            Self::Camera => "Camera",
        }
    }
    pub(crate) fn from_name(name: Option<&str>) -> Option<Self> {
        Self::ALL.into_iter().find(|i| Some(i.name()) == name)
    }
    pub(crate) fn starting(self) -> &'static str {
        match self {
            Self::Window => "Choose a screen or window in the desktop picker…",
            Self::Camera => "Opening camera…",
        }
    }
    pub(crate) fn control(self, requested: bool, live: bool) -> &'static str {
        match (self, requested, live) {
            (Self::Window, false, _) => "Share screen",
            (Self::Window, true, true) => "Stop sharing",
            (Self::Window, true, false) => "Cancel share",
            (Self::Camera, false, _) => "Start camera",
            (Self::Camera, true, true) => "Stop camera",
            (Self::Camera, true, false) => "Cancel camera",
        }
    }
    fn source(self) -> TrackSource {
        match self {
            Self::Window => TrackSource::Screenshare,
            Self::Camera => TrackSource::Camera,
        }
    }
    fn request(self, mode: &AudioMode) -> Option<Uuid> {
        mode.video[self as usize]
    }
}
#[derive(Default)]
pub(crate) struct Status {
    pub label: String,
    pub live: bool,
}

/// How long an upload may stay unanswered before the frame is asked again
/// (the renderer drops the request while the window is closed).
const UPLOAD_PATIENCE: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub(crate) struct Feed {
    pub sid: String,
    pub user: String,
    pub source: VideoInput,
    pub sheet: Option<super::annotations::Sheet>,
    /// The newest frame decoded or captured.
    frame: Handle,
    /// The newest frame already on the GPU: the one tiles draw. iced uploads
    /// images of 2 MiB or more on a worker and draws nothing until they're
    /// there, so a tile drawing each new frame at once flashes empty.
    shown: Option<Allocation>,
    /// The frame being uploaded, and since when; one at a time, so a slow
    /// upload skips frames instead of queueing them.
    uploading: Option<(image::Id, Instant)>,
}
impl Feed {
    /// What the tile draws: the newest uploaded frame, if any is yet.
    pub(crate) fn picture(&self) -> Option<&Handle> {
        self.shown.as_ref().map(Allocation::handle)
    }
    fn waiting(&self) -> bool {
        self.picture().is_none_or(|h| h.id() != self.frame.id())
    }
}
#[derive(Default)]
struct Wall {
    feeds: BTreeMap<String, Feed>,
    annotation_mode: super::annotations::Mode,
    /// Local tiles keep their UI identity across LiveKit reconnects, but
    /// annotations on the wire always identify a specific publication.
    local_screen: Option<String>,
    focus: Option<String>,
    /// The tiles the view being built draws, and the layer each needs.
    drawing: Option<BTreeMap<String, Layer>>,
    /// What the window's last view drew: none while it's closed or covered.
    drawn: BTreeMap<String, Layer>,
    /// The window closed: no view is built until it opens again, and a feed
    /// that starts meanwhile is hidden too.
    closed: bool,
    /// Feeds popped out into windows of their own (calls plan C5,
    /// popout.rs): on screen and large whatever the window shows. Those
    /// windows upload their frames themselves, so the call's uploads and
    /// redraws skip them.
    popped: BTreeSet<String>,
}
impl Wall {
    fn annotation_sheet(&self, track: &str) -> Option<(&str, &annotations::Sheet)> {
        self.feeds
            .values()
            .filter_map(|f| Some((f.user.as_str(), f.sheet.as_ref()?)))
            .find(|(_, s)| s.track == track)
    }
    /// What's on screen: the last view's tiles and the popped-out feeds.
    fn sight(&self) -> Sight {
        self.feeds
            .keys()
            .map(|sid| {
                let shown = if self.popped.contains(sid) {
                    Some(Layer::High)
                } else {
                    self.drawn.get(sid).copied()
                };
                (sid.clone(), shown)
            })
            .collect()
    }
}
#[derive(Clone)]
pub(crate) struct Previews {
    wall: Arc<Mutex<Wall>>,
    /// What the window shows: the call loop pauses the rest and asks for
    /// each tile's layer; capture and display skip pictures nobody sees.
    sight: Arc<watch::Sender<Sight>>,
}
impl Default for Previews {
    fn default() -> Self {
        Self {
            wall: Arc::default(),
            sight: Arc::new(watch::channel(Sight::new()).0),
        }
    }
}
impl Previews {
    pub(crate) fn annotation_mode(&self) -> super::annotations::Mode {
        self.wall.lock().unwrap().annotation_mode
    }
    pub(crate) fn set_annotation_mode(&self, mode: super::annotations::Mode) {
        let mut wall = self.wall.lock().unwrap();
        wall.annotation_mode = mode;
        if mode == super::annotations::Mode::Off {
            for sheet in wall.feeds.values().filter_map(|f| f.sheet.as_ref()) {
                *sheet.marks.lock().unwrap() = Default::default();
            }
        }
    }
    pub(crate) fn record(
        &self,
        packet: &super::annotations::Packet,
        user: &str,
        local: bool,
    ) -> bool {
        let wall = self.wall.lock().unwrap();
        if wall.annotation_mode == super::annotations::Mode::Off
            || local && !wall.annotation_mode.accepts(packet.mark)
        {
            return false;
        }
        let Some((publisher, sheet)) = wall.annotation_sheet(&packet.track) else {
            return false;
        };
        // Only the publisher can clear other people's marks. A local feed's
        // user is empty; remote senders come from authenticated call membership.
        let from_publisher = if local {
            publisher.is_empty()
        } else {
            !publisher.is_empty() && publisher == user
        };
        if packet.mark == annotations::Mark::ClearAll && !from_publisher {
            return false;
        }
        sheet.record(packet, user, local);
        true
    }
    pub(crate) fn clear_view(&self, track: &str) {
        let wall = self.wall.lock().unwrap();
        if let Some((_, sheet)) = wall.annotation_sheet(track) {
            *sheet.marks.lock().unwrap() = Default::default();
        }
    }
    pub(super) fn can_send(&self, packet: &super::annotations::Packet) -> bool {
        let wall = self.wall.lock().unwrap();
        (packet.mark.is_clear() || wall.annotation_mode.accepts(packet.mark))
            && wall
                .annotation_sheet(&packet.track)
                .is_some_and(|(publisher, _)| {
                    packet.mark != annotations::Mark::ClearAll || publisher.is_empty()
                })
    }
    fn local_publication(&self, sid: String) {
        let mut wall = self.wall.lock().unwrap();
        if let Some(feed) = wall
            .feeds
            .values_mut()
            .find(|f| f.source == VideoInput::Window && f.user.is_empty())
        {
            feed.sheet = Some(super::annotations::Sheet::new(sid.clone()));
        }
        wall.local_screen = Some(sid);
    }
    pub(crate) fn sheet(&self, feed: &str) -> Option<super::annotations::Sheet> {
        self.wall.lock().unwrap().feeds.get(feed)?.sheet.clone()
    }
    pub fn remote_share(&self) -> bool {
        self.wall
            .lock()
            .unwrap()
            .feeds
            .values()
            .any(|f| f.source == VideoInput::Window && !f.user.is_empty())
    }
    pub(crate) fn snapshot(&self) -> (Option<String>, Vec<Feed>) {
        let wall = self.wall.lock().unwrap();
        (wall.focus.clone(), wall.feeds.values().cloned().collect())
    }
    /// A view of the window is being built; its tiles say what they draw.
    pub(crate) fn start_view(&self) {
        let mut wall = self.wall.lock().unwrap();
        wall.drawing = Some(BTreeMap::new());
        wall.closed = false;
    }
    /// A tile of the view being built draws `sid`, needing `layer`.
    pub(crate) fn draws(&self, sid: &str, layer: Layer) {
        if let Some(drawn) = &mut self.wall.lock().unwrap().drawing {
            let wanted = drawn.entry(sid.into()).or_insert(layer);
            *wanted = layer.max(*wanted);
        }
    }
    /// The view is built: what it draws is on screen, every other feed is
    /// hidden; all of them when something `covered` the view.
    pub(crate) fn finish_view(&self, covered: bool) {
        let mut wall = self.wall.lock().unwrap();
        let drawn = wall.drawing.take().unwrap_or_default();
        wall.drawn = if covered { BTreeMap::new() } else { drawn };
        let sight = wall.sight();
        drop(wall);
        self.show(sight);
    }
    /// Nothing is on screen: the window closed to the tray. Popped-out
    /// feeds play on in their windows.
    pub(crate) fn hide_all(&self) {
        let mut wall = self.wall.lock().unwrap();
        wall.closed = true;
        wall.drawn.clear();
        let sight = wall.sight();
        drop(wall);
        self.show(sight);
    }
    /// The feeds popped out into windows of their own now (popout.rs).
    pub(crate) fn pop_out(&self, sids: BTreeSet<String>) {
        let mut wall = self.wall.lock().unwrap();
        if wall.popped == sids {
            return;
        }
        wall.popped = sids;
        let sight = wall.sight();
        drop(wall);
        self.show(sight);
    }
    /// The track and newest frame of `user`'s feed from `source` (your own
    /// with an empty `user`), as a popout window draws it at each redraw.
    pub(crate) fn newest(&self, user: &str, source: VideoInput) -> Option<(String, Handle)> {
        let wall = self.wall.lock().unwrap();
        wall.feeds
            .values()
            .find(|f| f.user == user && f.source == source)
            .map(|f| (f.sid.clone(), f.frame.clone()))
    }
    fn show(&self, sight: Sight) {
        self.sight.send_if_modified(|shown| {
            let changed = *shown != sight;
            *shown = sight;
            changed
        });
    }
    /// What the window shows, as it changes.
    pub(super) fn watch(&self) -> watch::Receiver<Sight> {
        self.sight.subscribe()
    }
    /// Whether and how large a feed is on screen; `None` for a new feed.
    fn shown(&self, sid: &str) -> Option<Option<Layer>> {
        self.sight.borrow().get(sid).copied()
    }
    /// The feed the call dock previews while the stage is closed: the
    /// focused one, else a screen share, else a remote camera.
    /// A popped-out feed plays in its own window instead.
    pub(crate) fn docked(&self) -> Option<Feed> {
        let (focus, feeds) = self.snapshot();
        let popped = self.wall.lock().unwrap().popped.clone();
        feeds
            .into_iter()
            .filter(|f| !popped.contains(&f.sid))
            .filter(|f| !f.user.is_empty() || f.source == VideoInput::Window)
            .min_by(|a, b| {
                let priority = |f: &Feed| {
                    (
                        Some(&f.sid) != focus.as_ref(),
                        f.source != VideoInput::Window,
                    )
                };
                priority(a)
                    .cmp(&priority(b))
                    .then_with(|| a.user.cmp(&b.user))
                    .then_with(|| a.sid.cmp(&b.sid))
            })
    }
    pub(crate) fn focus(&self, sid: Option<String>) {
        let mut wall = self.wall.lock().unwrap();
        if sid.as_ref().is_none_or(|s| wall.feeds.contains_key(s)) {
            wall.focus = sid;
        }
    }
    /// Focus `sid` now, or once its first frame arrives: a LIVE pill
    /// clicked before the share's video has (calls plan U3).
    pub(crate) fn focus_soon(&self, sid: String) {
        self.wall.lock().unwrap().focus = Some(sid);
    }
    /// Newest frames to upload for the feeds on screen, each feed's next
    /// once its last upload has answered. Popout windows upload their own.
    pub(crate) fn uploads(&self) -> Vec<(String, Handle)> {
        let sight = self.sight.borrow().clone();
        let mut wall = self.wall.lock().unwrap();
        let wall = &mut *wall;
        let now = Instant::now();
        wall.feeds
            .values_mut()
            .filter(|f| !wall.popped.contains(&f.sid))
            .filter(|f| sight.get(&f.sid).is_some_and(Option::is_some))
            .filter(|f| f.waiting())
            .filter(|f| {
                f.uploading
                    .is_none_or(|(_, since)| now.duration_since(since) >= UPLOAD_PATIENCE)
            })
            .map(|f| {
                f.uploading = Some((f.frame.id(), now));
                (f.sid.clone(), f.frame.clone())
            })
            .collect()
    }
    /// A frame is on the GPU: tiles draw it from now on.
    pub(crate) fn uploaded(&self, sid: &str, frame: std::result::Result<Allocation, image::Error>) {
        let mut wall = self.wall.lock().unwrap();
        let Some(feed) = wall.feeds.get_mut(sid) else {
            return;
        };
        let Ok(frame) = frame else {
            feed.uploading = None;
            return;
        };
        // An answer to a request given up on is older than what's asked now.
        let current = feed
            .uploading
            .is_some_and(|(id, _)| id == frame.handle().id());
        if current {
            feed.uploading = None;
        }
        if current || feed.shown.is_none() {
            feed.shown = Some(frame);
        }
    }
    /// Keep a feed's newest frame. True when the UI should look at it now:
    /// while an upload is out, its answer picks up the newest frame instead,
    /// so a steady stream costs the UI one update per frame, not two. A
    /// popout reads frames itself; only its annotation layout needs to know
    /// when the dimensions of the shared image change.
    fn frame(&self, sid: &str, user: &str, source: VideoInput, frame: Handle) -> bool {
        let mut wall = self.wall.lock().unwrap();
        let popped = wall.popped.contains(sid);
        if let Some(feed) = wall.feeds.get_mut(sid) {
            let resized = popped
                && source == VideoInput::Window
                && matches!((&feed.frame, &frame),
                (Handle::Rgba { width: w, height: h, .. }, Handle::Rgba { width, height, .. }) if w != width || h != height);
            feed.frame = frame;
            resized
                || !popped
                    && feed
                        .uploading
                        .is_none_or(|(_, since)| since.elapsed() >= UPLOAD_PATIENCE)
        } else {
            if source == VideoInput::Window {
                wall.focus = Some(sid.into());
            }
            let sheet = if source != VideoInput::Window {
                None
            } else if user.is_empty() {
                wall.local_screen
                    .clone()
                    .map(super::annotations::Sheet::new)
            } else {
                Some(super::annotations::Sheet::new(sid.to_owned()))
            };
            wall.feeds.insert(
                sid.into(),
                Feed {
                    sid: sid.into(),
                    user: user.into(),
                    source,
                    sheet,
                    frame,
                    shown: None,
                    uploading: None,
                },
            );
            if wall.closed {
                drop(wall);
                self.sight.send_modify(|sight| {
                    sight.insert(sid.into(), None);
                });
            }
            true
        }
    }
}
struct Tile {
    sid: String,
    views: Previews,
    events: Sender<Value>,
}
impl Drop for Tile {
    fn drop(&mut self) {
        let mut wall = self.views.wall.lock().unwrap();
        wall.feeds.remove(&self.sid);
        if wall.focus.as_ref() == Some(&self.sid) {
            wall.focus = None;
        }
        drop(wall);
        let _ = self.events.try_send(json!({"command":"video_redraw"}));
    }
}
pub(super) async fn display(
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
    let mut stream = NativeVideoStream::new(track.rtc_track());
    // The stream holds only the newest decoded frame. Waking at most every
    // SHOW_EVERY (SHOW_SHARE) and then waiting for that frame follows the
    // publisher's own rate up to 30 (60) fps without queueing stale frames.
    let mut tick = time::interval(match source {
        VideoInput::Window => SHOW_SHARE,
        VideoInput::Camera => SHOW_EVERY,
    });
    tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    #[cfg(debug_assertions)]
    let mut probe = trace_video_enabled().then(|| RenderProbe::new(&tile.sid));
    loop {
        tick.tick().await;
        let Some(frame) = stream.next().await else {
            return Ok(());
        };
        let (w, h) = (frame.buffer.width(), frame.buffer.height());
        // A hidden tile keeps its last picture: the call loop pauses this
        // track, and what still arrives meanwhile is black (a disabled track).
        if w == 0
            || h == 0
            || u64::from(w) * u64::from(h) > 8_294_400
            || tile.views.shown(&tile.sid) == Some(None)
        {
            continue;
        }
        #[cfg(debug_assertions)]
        let started = Instant::now();
        let frame = rgba(&mut frame.buffer.to_i420(), SHOW_W, SHOW_H);
        #[cfg(debug_assertions)]
        if let Some(probe) = &mut probe {
            probe.frame(started.elapsed(), w, h);
        }
        if tile.views.frame(&tile.sid, &user, source, frame) {
            let _ = tile.events.try_send(json!({"command":"video_redraw"}));
        }
    }
}

/// How long changes to what's on screen settle before the call loop sends
/// its asks to the SFU once more (`Viewer::repeat`).
const SETTLE: Duration = Duration::from_millis(300);

/// What a call asked the SFU for each remote video track: whether it flows,
/// and the layer it needs. Dimensions pick the layer, not
/// `set_video_quality`: each ask replaces the track's subscriber settings at
/// the SFU, and only a dimension ask carries the paused flag along. The SDK
/// sends every ask from a task of its own, so two made together can arrive
/// in either order; one complete ask once they settle has the last word.
#[derive(Default)]
pub(super) struct Viewer {
    asked: BTreeMap<TrackSid, Ask>,
    repeat_at: Option<Instant>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Ask {
    flowing: bool,
    layer: Layer,
}
impl Viewer {
    /// Ask for what the window shows of a subscribed video track. One it
    /// hasn't seen yet keeps flowing, at the SFU's default (the top layer).
    pub(super) fn ask(&mut self, publication: &RemoteTrackPublication, sight: &Sight) {
        let sid = publication.sid();
        let Some(&shown) = sight.get(sid.as_str()) else {
            return;
        };
        if publication.track().is_none() {
            return;
        }
        let before = self.asked.get(&sid).copied();
        let ask = Ask {
            flowing: shown.is_some(),
            // A hidden track keeps its layer, ready to resume.
            layer: shown.or(before.map(|a| a.layer)).unwrap_or(Layer::High),
        };
        // A resubscribed track is enabled again, whatever was asked before.
        if before == Some(ask) && publication.is_enabled() == ask.flowing {
            return;
        }
        if publication.is_enabled() != ask.flowing {
            publication.set_enabled(ask.flowing);
        }
        if ask.flowing && before.is_none_or(|b| b.layer != ask.layer) && publication.simulcasted() {
            publication.update_video_dimensions(ask.layer.dimension(publication.dimension()));
        }
        self.asked.insert(sid, ask);
        self.repeat_at = Some(Instant::now() + SETTLE);
    }
    /// Resolves when the asks should be sent once more.
    pub(super) async fn settled(&self) {
        match self.repeat_at {
            Some(at) => time::sleep_until(at).await,
            None => std::future::pending().await,
        }
    }
    /// Send each asked track's settings again, flag and layer in one ask.
    pub(super) fn repeat(&mut self, lk: &Room) {
        self.repeat_at = None;
        for peer in lk.remote_participants().into_values() {
            for (sid, publication) in peer.track_publications() {
                let Some(ask) = self.asked.get(&sid) else {
                    continue;
                };
                if publication.track().is_none() {
                    continue;
                }
                if publication.is_enabled() != ask.flowing {
                    publication.set_enabled(ask.flowing);
                }
                publication.update_video_dimensions(if publication.simulcasted() {
                    ask.layer.dimension(publication.dimension())
                } else {
                    publication.dimension()
                });
            }
        }
    }
    /// The track was subscribed anew: it starts at the SFU's defaults.
    pub(super) fn forget(&mut self, sid: &TrackSid) {
        self.asked.remove(sid);
    }
    pub(super) fn clear(&mut self) {
        self.asked.clear();
        self.repeat_at = None;
    }
    pub(super) fn retain(&mut self, live: impl Fn(&TrackSid) -> bool) {
        self.asked.retain(|sid, _| live(sid));
    }
}

/// Frames handed to the UI per remote track, and the CPU conversion cost of
/// each (I420 copy, scale, RGBA and the new `image::Handle`).
#[cfg(debug_assertions)]
struct RenderProbe {
    sid: String,
    since: Instant,
    frames: u32,
    busy: Duration,
}
#[cfg(debug_assertions)]
impl RenderProbe {
    fn new(sid: &str) -> Self {
        Self {
            sid: sid.into(),
            since: Instant::now(),
            frames: 0,
            busy: Duration::ZERO,
        }
    }
    /// Frames read from the capture pipe, after GStreamer's rate limit.
    fn capture(&mut self, w: u32, h: u32) {
        self.frames += 1;
        let elapsed = self.since.elapsed();
        if elapsed >= SECOND * 4 {
            eprintln!(
                "RTC video capture source={:?} width={w} height={h} fps={:.1}",
                self.sid,
                f64::from(self.frames) / elapsed.as_secs_f64(),
            );
            *self = Self::new(&self.sid);
        }
    }
    fn frame(&mut self, busy: Duration, w: u32, h: u32) {
        self.frames += 1;
        self.busy += busy;
        let elapsed = self.since.elapsed();
        if elapsed >= SECOND * 4 {
            eprintln!(
                "RTC video render sid={} width={w} height={h} fps={:.1} convert_ms={:.2}",
                self.sid,
                f64::from(self.frames) / elapsed.as_secs_f64(),
                self.busy.as_secs_f64() * 1000. / f64::from(self.frames),
            );
            *self = Self::new(&self.sid);
        }
    }
}

/// Convert to an RGBA image no larger than `max_w`×`max_h`, never upscaling.
fn rgba(buf: &mut I420Buffer, max_w: u32, max_h: u32) -> Handle {
    use livekit::webrtc::video_frame::native::VideoFrameBufferExt;
    let (w, h) = (buf.width(), buf.height());
    let scale = (f64::from(max_w) / f64::from(w))
        .min(f64::from(max_h) / f64::from(h))
        .min(1.);
    let (ow, oh) = (
        (f64::from(w) * scale).round().max(1.) as u32,
        (f64::from(h) * scale).round().max(1.) as u32,
    );
    let mut pixels = vec![0; (ow * oh * 4) as usize];
    // libyuv's ABGR is R, G, B, A in memory.
    if (ow, oh) == (w, h) {
        buf.to_argb(
            VideoFormatType::ABGR,
            &mut pixels,
            ow * 4,
            ow as i32,
            oh as i32,
        );
    } else {
        buf.scale(ow as i32, oh as i32).to_argb(
            VideoFormatType::ABGR,
            &mut pixels,
            ow * 4,
            ow as i32,
            oh as i32,
        );
    }
    Handle::from_rgba(ow, oh, pixels)
}

type Session = PortalSession<'static, Screencast<'static>>;
struct Lease(Option<Session>);
impl Lease {
    async fn close(&mut self) {
        if let Some(session) = &self.0 {
            let _ = session.close().await;
            self.0 = None;
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(session) = self.0.take() {
            tokio::spawn(async move {
                let _ = session.close().await;
            });
        }
    }
}

// Camera.AccessCamera has a Request but no Session. Keep its handle so cancelling
// from the call bar (or leaving voice) also dismisses the desktop prompt.
struct PermissionPrompt(Option<zbus::Proxy<'static>>);
impl Drop for PermissionPrompt {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            tokio::spawn(async move {
                let _: zbus::Result<()> = p.call("Close", &()).await;
            });
        }
    }
}
async fn authorize_camera(portal: &Camera<'_>) -> Result<()> {
    let conn = portal.connection();
    let sender = conn
        .unique_name()
        .ok_or("Camera portal disconnected.")?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let token = format!("untethered_{}", Uuid::new_v4().simple());
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let proxy = zbus::Proxy::new_owned(
        conn.clone(),
        "org.freedesktop.portal.Desktop",
        path.clone(),
        "org.freedesktop.portal.Request",
    )
    .await
    .map_err(|_| "Camera permission request unavailable.")?;
    let mut response = proxy
        .receive_signal("Response")
        .await
        .map_err(|_| "Cannot receive camera permission.")?;
    let mut prompt = PermissionPrompt(Some(proxy));
    let options =
        std::collections::HashMap::from([("handle_token", zvariant::Value::from(token.as_str()))]);
    let handle: zvariant::OwnedObjectPath = portal
        .call("AccessCamera", &(options,))
        .await
        .map_err(|_| "Camera permission request failed.")?;
    if handle.as_str() != path {
        return Err("Unexpected camera permission handle.");
    }
    let msg = response
        .next()
        .await
        .ok_or("Camera permission request closed.")?;
    let (code, _): (u32, std::collections::HashMap<String, zvariant::OwnedValue>) = msg
        .body()
        .deserialize()
        .map_err(|_| "Invalid camera permission response.")?;
    prompt.0 = None;
    if code != 0 {
        return Err("Camera access cancelled or denied.");
    }
    Ok(())
}
/// One I420 frame as GStreamer writes it to `fdsink`. Its default video
/// layout pads every row to 4 bytes, so a width that isn't a multiple of 8
/// has wider luma or chroma rows than pixels. Read as packed planes, such a
/// frame shears and runs into the next one: colour errors and tearing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    width: u32,
    height: u32,
    stride_y: u32,
    stride_uv: u32,
}
impl Layout {
    /// Sides are even, as `Quality::fit` and the camera size make them.
    fn i420(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            stride_y: width.next_multiple_of(4),
            stride_uv: (width / 2).next_multiple_of(4),
        }
    }
    fn luma(self) -> usize {
        (self.stride_y * self.height) as usize
    }
    fn chroma(self) -> usize {
        (self.stride_uv * self.height / 2) as usize
    }
    fn size(self) -> usize {
        self.luma() + 2 * self.chroma()
    }
    /// A WebRTC buffer with GStreamer's strides, so each plane copies whole.
    fn buffer(self, frame: &[u8]) -> I420Buffer {
        let (luma, chroma) = (self.luma(), self.chroma());
        let mut buf = I420Buffer::with_strides(
            self.width,
            self.height,
            self.stride_y,
            self.stride_uv,
            self.stride_uv,
        );
        let (y, u, v) = buf.data_mut();
        y.copy_from_slice(&frame[..luma]);
        u.copy_from_slice(&frame[luma..luma + chroma]);
        v.copy_from_slice(&frame[luma + chroma..]);
        buf
    }
}
/// What a new capture opens: the camera to use, Go Live's settings and the
/// portal's token for sharing the last screen or window again.
#[derive(Clone, Default)]
pub(super) struct Source {
    pub route: CameraChoice,
    pub share: ShareSettings,
    pub restore: Option<String>,
}
impl Source {
    pub(super) fn of(mode: &AudioMode) -> Self {
        Self {
            route: mode.camera.clone(),
            share: mode.share,
            restore: mode.restore.clone(),
        }
    }
}
/// A screen or window share's portal session: the PipeWire node it gave,
/// the source's size and the settings it's read at. Stream settings read
/// the same node again at another size or rate, without asking the desktop.
struct Screen {
    lease: Lease,
    node: u32,
    size: Option<(i32, i32)>,
    settings: ShareSettings,
}
#[derive(Clone, Copy)]
enum ReaderTarget {
    Screen(u32),
    Camera,
    NativeCamera,
}
pub(super) struct Capture {
    route: CameraChoice,
    screen: Option<Screen>,
    child: Child,
    pipe: ChildStdout,
    /// Even I420 frame size chosen when the source opened. A source that
    /// later resizes is letterboxed into it by `videoscale add-borders`.
    layout: Layout,
    pixels: Vec<u8>,
    /// Lives as long as the source (a share's portal session, across Stream
    /// settings): the share's application audio stops with it.
    alive: watch::Sender<()>,
    /// The portal's token for sharing this screen or window again without
    /// the picker, when the desktop gave one.
    restore: Option<String>,
}
impl Capture {
    async fn open(input: VideoInput, source: Source) -> Result<Self> {
        match input {
            VideoInput::Window => {
                let (fd, node, lease, size, restore) = Self::screen(source.restore).await?;
                let quality = source.share.quality();
                let mut capture = Self::reader(
                    fd,
                    ReaderTarget::Screen(node),
                    source.route,
                    quality,
                    quality.fit(size),
                )?
                .first_frame()
                .await?;
                capture.screen = Some(Screen {
                    lease,
                    node,
                    size,
                    settings: source.share,
                });
                capture.restore = restore;
                Ok(capture)
            }
            VideoInput::Camera => Self::camera(source.route, Quality::CAMERA).await,
        }
    }
    /// The same screen or window at other settings (Stream settings): a new
    /// reader on the portal session that's open, so the desktop doesn't ask
    /// again and its PipeWire node stays.
    async fn reopen(mut self, settings: ShareSettings) -> Result<Self> {
        let _ = self.child.kill().await;
        let screen = self.screen.take().ok_or("Screen sharing ended.")?;
        let session = screen.lease.0.as_ref().ok_or("Screen sharing ended.")?;
        let proxy = Screencast::new()
            .await
            .map_err(|_| "Screen capture portal unavailable.")?;
        // A window may have changed size since it was chosen.
        let mut size = screen.size;
        if let Ok(fd) = proxy.open_pipe_wire_remote(session).await
            && let Some(now) = probe_size(fd, screen.node).await
        {
            size = Some(now);
        }
        let fd = proxy
            .open_pipe_wire_remote(session)
            .await
            .map_err(|_| "Could not open the selected PipeWire stream.")?;
        let quality = settings.quality();
        let mut capture = Self::reader(
            fd,
            ReaderTarget::Screen(screen.node),
            self.route.clone(),
            quality,
            quality.fit(size),
        )?
        .first_frame()
        .await?;
        capture.screen = Some(Screen {
            size,
            settings,
            ..screen
        });
        capture.alive = self.alive;
        Ok(capture)
    }
    async fn screen(
        restore: Option<String>,
    ) -> Result<(OwnedFd, u32, Lease, Option<(i32, i32)>, Option<String>)> {
        crate::app_id::portal_ready().await;
        let proxy = Screencast::new()
            .await
            .map_err(|_| "Screen capture portal unavailable.")?;
        let wanted = SourceType::Window | SourceType::Monitor;
        let types = match proxy.available_source_types().await {
            Ok(offered) if offered.intersects(wanted) => offered & wanted,
            _ => wanted,
        };
        let cursor = match proxy.available_cursor_modes().await {
            Ok(modes) if modes.contains(CursorMode::Embedded) => CursorMode::Embedded,
            _ => CursorMode::Hidden,
        };
        let lease = Lease(Some(
            proxy
                .create_session()
                .await
                .map_err(|_| "Could not open the screen picker.")?,
        ));
        let session = lease.0.as_ref().unwrap();
        // Ask to keep the choice, so Go Live can offer "Share last
        // selection": with a valid token the desktop shares that source
        // again without its picker; with a stale one it shows the picker.
        proxy
            .select_sources(
                session,
                cursor,
                types,
                false,
                restore.as_deref(),
                PersistMode::ExplicitlyRevoked,
            )
            .await
            .and_then(|r| r.response())
            .map_err(|_| "The desktop could not select a screen or window.")?;
        let selection = proxy
            .start(session, None)
            .await
            .and_then(|r| r.response())
            .map_err(|_| "Screen sharing was cancelled or denied.")?;
        let [stream] = selection.streams() else {
            return Err("Select exactly one screen or window.");
        };
        if stream.source_type().is_some_and(|t| !wanted.contains(t)) {
            return Err("The selection was not a screen or window.");
        }
        let node = stream.pipe_wire_node_id();
        let mut size = stream.size();
        if size.is_none()
            && let Ok(fd) = proxy.open_pipe_wire_remote(session).await
        {
            size = probe_size(fd, node).await;
        }
        #[cfg(debug_assertions)]
        if trace_video_enabled() {
            eprintln!(
                "RTC video portal source={:?} size={:?} measured={size:?}",
                stream.source_type(),
                stream.size(),
            );
        }
        let fd = proxy
            .open_pipe_wire_remote(session)
            .await
            .map_err(|_| "Could not open the selected PipeWire stream.")?;
        let restore = selection.restore_token().map(str::to_owned);
        Ok((fd, node, lease, size, restore))
    }
    async fn camera(route: CameraChoice, quality: Quality) -> Result<Self> {
        let portal = authorized_camera().await?;
        let open = async |target| {
            let fd = open_camera_fd(&portal).await?;
            Self::reader(
                fd,
                target,
                route.clone(),
                quality,
                (quality.width, quality.height),
            )
        };
        // Prefer a mode close to the output on adjustable cameras. If the
        // device refuses it, retry on a fresh connection to the same grant.
        let preferred = open(ReaderTarget::Camera).await?;
        match preferred.first_frame().await {
            Ok(capture) => Ok(capture),
            Err(_) => open(ReaderTarget::NativeCamera).await?.first_frame().await,
        }
    }
    fn reader(
        fd: OwnedFd,
        target: ReaderTarget,
        route: CameraChoice,
        quality: Quality,
        (width, height): (u32, u32),
    ) -> Result<Self> {
        // Stdio maps the already-authorized FD to descriptor 0 in the child;
        // no inheritance of arbitrary FDs, temporary recording or shell needed.
        let mut pipeline = Command::new("gst-launch-1.0");
        pipeline.args(["-q", "pipewiresrc", "fd=0", "do-timestamp=true"]);
        if let ReaderTarget::Screen(node) = target {
            // A window resize renegotiates the PipeWire buffers and can reset
            // its stream clock. Pace against GStreamer's monotonic system
            // clock so new frames don't wait for the old clock time.
            pipeline
                .arg(format!("path={node}"))
                .args(["provide-clock=false", "keepalive-time=300"]);
            // Fix the pixel aspect, not the source dimensions: videoscale's
            // input range can otherwise fixate to 1/INT_MAX after a resize.
            pipeline.args(["!", "video/x-raw,pixel-aspect-ratio=1/1"]);
        } else if let CameraChoice::Source { target, .. } = &route {
            pipeline.args([format!("target-object={target}"),"stream-properties=props,media.role=Camera,node.dont-fallback=true,node.dont-reconnect=true,node.name=untethered-camera-capture".into()]);
        } else {
            // Autoconnect on the camera-only portal remote; the media session
            // manager chooses the camera. Never fall back to a host device.
            pipeline.arg(
                "stream-properties=props,media.role=Camera,node.name=untethered-camera-capture",
            );
        }
        let fps = quality.fps.max(1);
        if matches!(target, ReaderTarget::NativeCamera) {
            // Let the camera choose a raw mode before negotiating the size
            // downstream. Otherwise pipewiresrc can ask a fixed-size V4L2
            // source for the preview/call size and fail before videoscale.
            pipeline.args(["!", "video/x-raw", "!", "typefind"]);
        }
        let mut child = pipeline
            .args([
                "!",
                "queue",
                "max-size-buffers=2",
                "leaky=downstream",
                "!",
                // PipeWire screen streams are variable-rate (0/1), and
                // videorate only enforces max-rate against a fixed output
                // rate. Prefer exactly fps; a slower fixed-rate camera falls
                // through to the range (drop-only cannot raise its rate).
                "videorate",
                "drop-only=true",
                &format!("max-rate={fps}"),
                "!",
                &format!("video/x-raw,framerate={fps}/1;video/x-raw,framerate=[1/1,{fps}/1]"),
                "!",
                "videoconvert",
                "n-threads=2",
                "!",
                "videoscale",
                "add-borders=true",
                "n-threads=2",
                "!",
                &format!(
                    "video/x-raw,format=I420,width={width},height={height},pixel-aspect-ratio=1/1"
                ),
                "!",
                "fdsink",
                "fd=1",
                "sync=false",
            ])
            .stdin(Stdio::from(fd))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "Install GStreamer and its PipeWire plugin to capture video.")?;
        let pipe = child.stdout.take().unwrap();
        let layout = Layout::i420(width, height);
        Ok(Self {
            route,
            screen: None,
            child,
            pipe,
            layout,
            pixels: vec![0; layout.size()],
            alive: watch::channel(()).0,
            restore: None,
        })
    }
    async fn first_frame(mut self) -> Result<Self> {
        let error = match time::timeout(SECOND * 12, self.pipe.read_exact(&mut self.pixels)).await {
            Ok(Ok(_)) => return Ok(self),
            Ok(Err(_)) => "Could not read video from the selected source.",
            Err(_) => "Video capture timed out.",
        };
        // Release the device before another reader tries a different mode.
        let _ = self.child.kill().await;
        Err(error)
    }
    /// Send frames until the request ends. A share whose Go Live settings
    /// change comes back to be reopened ([`Capture::reopen`]).
    async fn feed(
        mut self,
        src: NativeVideoSource,
        mut mode: watch::Receiver<AudioMode>,
        id: Uuid,
        input: VideoInput,
        preview: Option<Tile>,
    ) -> Result<Option<Box<Self>>> {
        // Stop capture independently of room-state and key-distribution RPCs.
        loop {
            let route = self.route.clone();
            let settings = self.screen.as_ref().map(|s| s.settings);
            let result = tokio::select! {
                biased;
                _=mode.wait_for(|m|input.request(m)!=Some(id) || input==VideoInput::Camera && m.camera!=route
                    || settings.is_some_and(|s|s!=m.share))=>None,
                f=self.pump(src.clone(),input,preview.as_ref())=>Some(f),
            };
            let _ = self.child.kill().await;
            if result.is_none()
                && input == VideoInput::Window
                && input.request(&mode.borrow()) == Some(id)
            {
                return Ok(Some(Box::new(self)));
            }
            if let Some(screen) = &mut self.screen {
                screen.lease.close().await;
            }
            if let Some(result) = result {
                return if matches!(route, CameraChoice::Source { .. }) && result.is_err() {
                    Err(
                        "Selected camera stopped. Choose a camera in Voice & Video settings and start it again.",
                    )
                } else {
                    result.map(|()| None)
                };
            }
            // Keep the publication and cryptor. Close the old camera before
            // opening the new source; cancellation wins even inside the picker.
            loop {
                if input != VideoInput::Camera
                    || input.request(&mode.borrow()) != Some(id)
                    || mode.has_changed().is_err()
                {
                    return Ok(None);
                }
                let next = mode.borrow_and_update().camera.clone();
                let source = Source {
                    route: next.clone(),
                    ..Source::default()
                };
                tokio::select! {biased;
                    r=mode.wait_for(|m|input.request(m)!=Some(id) || m.camera!=next)=>{if r.is_err(){return Ok(None)}}
                    cap=Self::open(input,source)=>{let alive=std::mem::replace(&mut self.alive,watch::channel(()).0);self=cap?;self.alive=alive;break;}
                }
            }
        }
    }
    async fn pump(
        &mut self,
        src: NativeVideoSource,
        input: VideoInput,
        preview: Option<&Tile>,
    ) -> Result<()> {
        let lease = self.screen.as_ref().map(|s| &s.lease);
        let closed = async {
            if let Some(lease) = lease
                && let Some(session) = &lease.0
            {
                if let Ok(closed) = session.receive_closed().await {
                    tokio::pin!(closed);
                    closed.next().await;
                }
            } else {
                std::future::pending::<()>().await
            }
        };
        tokio::pin!(closed);
        let layout = self.layout;
        // Before the window has seen the tile: the stage focuses a new share.
        let unseen = if input == VideoInput::Window {
            Layer::High
        } else {
            Layer::Low
        };
        #[cfg(debug_assertions)]
        let mut probe = trace_video_enabled().then(|| RenderProbe::new(input.name()));
        // The sharer's own tile, logged like a remote track's render rate.
        #[cfg(debug_assertions)]
        let mut shown = (trace_video_enabled() && preview.is_some()).then(|| {
            RenderProbe::new(match input {
                VideoInput::Window => "local-window",
                VideoInput::Camera => "local-camera",
            })
        });
        loop {
            #[cfg(debug_assertions)]
            if let Some(probe) = &mut probe {
                probe.capture(layout.width, layout.height);
            }
            let mut frame =
                VideoFrame::new(VideoRotation::VideoRotation0, layout.buffer(&self.pixels));
            src.capture_frame(&frame);
            // The encoder has the frame; the sharer's own tile follows the
            // capture rate (at most `quality.fps`), as remote viewers' do,
            // at its tile's size, and not at all while it's hidden.
            if let Some(tile) = preview
                && let Some(layer) = tile.views.shown(&tile.sid).unwrap_or(Some(unseen))
            {
                let (pw, ph) = layer.preview();
                #[cfg(debug_assertions)]
                let started = Instant::now();
                let shown_frame = rgba(&mut frame.buffer, pw, ph);
                #[cfg(debug_assertions)]
                if let Some(probe) = &mut shown {
                    probe.frame(started.elapsed(), layout.width, layout.height);
                }
                if tile.views.frame(&tile.sid, "", input, shown_frame) {
                    let _ = tile.events.try_send(json!({"command":"video_redraw"}));
                }
            }
            tokio::select! {
                _=&mut closed=>return Ok(()),
                f=time::timeout(SECOND*12,self.pipe.read_exact(&mut self.pixels))=>{f.map_err(|_|"Video capture timed out.")?.map_err(|_|"Video capture ended.")?;}
            }
        }
    }
}
/// What the Voice & Video page's camera preview reports (calls plan U2).
#[derive(Clone, Debug)]
pub(crate) enum Preview {
    Frame(Handle),
    /// The preview stopped: the camera ended, or couldn't be opened.
    Ended(Result<()>),
}
/// The size and rate of the page's camera preview.
const PREVIEW: Quality = Quality {
    width: 640,
    height: 360,
    fps: 15,
    max_bitrate: 0,
};
/// The camera `target` (a PipeWire node name or serial; None for the
/// system default) for the Voice & Video page, through the same portal and
/// reader as a call's camera but without LiveKit: nothing is published.
/// The reader stops when the stream is dropped.
pub(crate) fn preview(target: Option<String>) -> impl futures_util::Stream<Item = Preview> {
    iced::stream::channel(1, async move |mut out| {
        use iced::futures::SinkExt;
        let route = target.map_or(CameraChoice::Default, |target| CameraChoice::Source {
            target,
            label: String::new(),
        });
        let run = async {
            let mut capture = Capture::camera(route, PREVIEW).await?;
            loop {
                let frame = rgba(
                    &mut capture.layout.buffer(&capture.pixels),
                    PREVIEW.width,
                    PREVIEW.height,
                );
                // One frame waits for the window at most; the reader's
                // leaky queue drops the rest.
                if out.send(Preview::Frame(frame)).await.is_err() {
                    return Ok(());
                }
                time::timeout(SECOND * 12, capture.pipe.read_exact(&mut capture.pixels))
                    .await
                    .map_err(|_| "The camera stopped sending pictures.")?
                    .map_err(|_| "The camera stopped.")?;
            }
        };
        let result = run.await;
        let _ = out.send(Preview::Ended(result)).await;
    })
}
/// KDE's portal reports no size for window streams. Read the negotiated
/// buffer size from one frame on a separate PipeWire connection instead.
async fn probe_size(fd: OwnedFd, node: u32) -> Option<(i32, i32)> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut child = Command::new("gst-launch-1.0")
        .args(["-v", "pipewiresrc", "fd=0"])
        .arg(format!("path={node}"))
        .args(["num-buffers=1", "!", "video/x-raw", "!", "fakesink"])
        .stdin(Stdio::from(fd))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut lines = BufReader::new(child.stdout.take()?).lines();
    let size = time::timeout(SECOND * 5, async {
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(size) = negotiated_size(&line) {
                return Some(size);
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    let _ = child.kill().await;
    size
}
/// `width=(int)W, height=(int)H` from a `gst-launch-1.0 -v` source caps line.
fn negotiated_size(line: &str) -> Option<(i32, i32)> {
    if !line.contains("GstPipeWireSrc") || !line.contains("caps = video/x-raw") {
        return None;
    }
    let field = |name: &str| -> Option<i32> {
        let rest = &line[line.find(&format!("{name}=(int)"))? + name.len() + 6..];
        rest[..rest.find(|c: char| !c.is_ascii_digit())?]
            .parse()
            .ok()
    };
    Some((field("width")?, field("height")?))
}
pub(super) async fn camera_remote() -> Result<OwnedFd> {
    open_camera_fd(&authorized_camera().await?).await
}
async fn authorized_camera() -> Result<Camera<'static>> {
    crate::app_id::portal_ready().await;
    let portal = Camera::new()
        .await
        .map_err(|_| "Camera portal unavailable.")?;
    if !portal
        .is_present()
        .await
        .map_err(|_| "Could not check for a camera.")?
    {
        return Err("No camera available.");
    }
    authorize_camera(&portal).await?;
    Ok(portal)
}
async fn open_camera_fd(portal: &Camera<'_>) -> Result<OwnedFd> {
    portal
        .open_pipe_wire_remote()
        .await
        .map_err(|_| "Could not open the camera connection.")
}

pub(super) struct Publisher {
    pub(super) local_preview: Option<Previews>,
    input: VideoInput,
    request: Option<Uuid>,
    picker: JoinSet<Result<Capture>>,
    frames: JoinSet<Result<Option<Box<Capture>>>>,
    published: Option<TrackSid>,
    capture_lifetime: Option<watch::Receiver<()>>,
}
pub(super) enum Update {
    Chosen(Result<Box<Capture>>),
    /// Go Live's settings changed: read the same source again.
    Reopen(Box<Capture>),
    Ended(&'static str),
}
impl Publisher {
    pub(super) fn live_capture(&self) -> Option<(Uuid, watch::Receiver<()>)> {
        let alive = self.capture_lifetime.as_ref()?;
        (alive.has_changed().is_ok()).then_some((self.request?, alive.clone()))
    }
    pub(super) fn new(input: VideoInput) -> Self {
        // Which hardware encoders there are, before anything is published.
        encoding::warm();
        Self {
            local_preview: None,
            input,
            request: None,
            picker: JoinSet::new(),
            frames: JoinSet::new(),
            published: None,
            capture_lifetime: None,
        }
    }
    pub(super) async fn select(
        &mut self,
        request: Option<Uuid>,
        lk: &Room,
        source: Source,
    ) -> Result<()> {
        if self.request == request {
            return Ok(());
        }
        self.stop(lk).await?;
        self.request = request;
        if request.is_some() {
            self.picker.spawn(Capture::open(self.input, source));
        }
        Ok(())
    }
    async fn stop(&mut self, lk: &Room) -> Result<()> {
        self.capture_lifetime = None;
        self.picker.shutdown().await;
        // On an explicit stop the worker observes the same watch change and
        // closes the portal session itself. Abort on timeout or call teardown;
        // Lease::drop and Child::kill_on_drop cover those paths.
        if !self.frames.is_empty() {
            let _ = time::timeout(SECOND, self.frames.join_next()).await;
        }
        self.frames.shutdown().await;
        if let Some(sid) = self.published.take() {
            lk.local_participant()
                .unpublish_track(&sid)
                .await
                .map_err(|_| "Could not unpublish video track.")?;
        }
        Ok(())
    }
    /// A LiveKit restart republished our track under a new SID.
    pub(super) fn rebind(&mut self, previous: &TrackSid, now: &LocalTrackPublication) {
        if self.published.as_ref() == Some(previous) {
            self.published = Some(now.sid());
            if self.input == VideoInput::Window
                && let Some(views) = &self.local_preview
            {
                views.local_publication(now.sid().to_string());
            }
        }
    }
    pub(super) async fn next(&mut self) -> Update {
        tokio::select! {
            p=self.picker.join_next(),if !self.picker.is_empty()=>Update::Chosen(p.and_then(|r|r.ok()).unwrap_or(Err("Video start interrupted.")).map(Box::new)),
            f=self.frames.join_next(),if !self.frames.is_empty()=>match f.and_then(|r|r.ok()) {
                Some(Ok(Some(capture)))=>Update::Reopen(capture),
                Some(Err(e))=>Update::Ended(e),
                _=>Update::Ended("Video stopped."),
            },
            else=>std::future::pending().await,
        }
    }
    pub(super) async fn update(
        &mut self,
        update: Update,
        lk: &Room,
        index: u8,
        events: &Sender<Value>,
        room: &str,
        mode: &watch::Receiver<AudioMode>,
    ) -> Result<()> {
        let Some(id) = self.request else {
            return Ok(());
        };
        if self.input.request(&mode.borrow()) != Some(id) {
            return Ok(());
        }
        let mut restore = None;
        let outcome = match update {
            Update::Reopen(capture) => {
                // The track being sent stays until the new one is out, so
                // its viewers keep watching (Watching is by person).
                let settings = mode.borrow().share;
                self.picker.spawn(capture.reopen(settings));
                return Ok(());
            }
            Update::Chosen(Ok(mut cap)) => {
                restore = cap.restore.take();
                let settings = cap.screen.as_ref().map(|s| s.settings);
                let quality = settings.map_or(Quality::CAMERA, ShareSettings::quality);
                // The probe started with the call; this waits only if it
                // hasn't finished (calls plan C1).
                let input = self.input;
                let codec = settings.map_or(Codec::Auto, |s| s.codec);
                let choice = tokio::task::spawn_blocking(move || encoding::choose(input, codec))
                    .await
                    .unwrap_or_else(|_| encoding::plan(input, codec, None));
                let src = NativeVideoSource::new(
                    VideoResolution {
                        width: cap.layout.width,
                        height: cap.layout.height,
                    },
                    self.input == VideoInput::Window,
                );
                let video = LocalVideoTrack::create_video_track(
                    self.input.name(),
                    RtcVideoSource::Native(src.clone()),
                );
                match lk
                    .local_participant()
                    .publish_track(
                        LocalTrack::Video(video),
                        // Degradation stays at the SDK default per source:
                        // screens keep resolution, cameras keep frame rate.
                        // Cameras send three layers (180p, 360p, 720p) so a
                        // thumbnail costs its viewer a thumbnail's worth;
                        // with dynacast the SFU pauses layers nobody watches.
                        // Shares send one, at the source's resolution.
                        // H.264 where a hardware encoder takes it, else
                        // VP8, or the share's own codec (`encoding.rs`).
                        TrackPublishOptions {
                            source: self.input.source(),
                            simulcast: self.input == VideoInput::Camera,
                            simulcast_layers: Some(CAMERA_LAYERS.to_vec()),
                            video_encoding: Some(quality.encoding()),
                            video_codec: choice.codec,
                            video_encoder: choice.backend,
                            ..Default::default()
                        },
                    )
                    .await
                {
                    Ok(p) => {
                        // Stream settings: the new track is out, the old one goes.
                        if let Some(old) = self.published.replace(p.sid()) {
                            let _ = lk.local_participant().unpublish_track(&old).await;
                        }
                        let cryptor = lk
                            .e2ee_manager()
                            .frame_cryptors()
                            .remove(&(lk.local_participant().identity(), p.sid()));
                        if p.encryption_type() == EncryptionType::Gcm
                            && let Some(fc) = cryptor
                            && fc.enabled()
                        {
                            fc.set_key_index(i32::from(index));
                            if fc.key_index() != i32::from(index) {
                                return Err("Could not encrypt video.");
                            }
                            let preview = self.local_preview.clone().map(|views| {
                                if self.input == VideoInput::Window {
                                    views.local_publication(p.sid().to_string());
                                }
                                Tile {
                                    sid: format!("local-{}", self.input.name()),
                                    views,
                                    events: events.clone(),
                                }
                            });
                            self.capture_lifetime = Some(cap.alive.subscribe());
                            let mode = mode.clone();
                            let input = self.input;
                            self.frames.spawn(async move {
                                cap.feed(src, mode, id, input, preview).await
                            });
                            Ok(match settings {
                                Some(settings) => {
                                    format!("Sharing your screen · {}", settings.describe())
                                }
                                None => "Camera is on".to_owned(),
                            })
                        } else {
                            Err("Video encryption unavailable.")
                        }
                    }
                    Err(_) => Err("Could not publish video."),
                }
            }
            Update::Chosen(Err(e)) | Update::Ended(e) => Err(e),
        };
        if outcome.is_err() {
            self.stop(lk).await?;
        }
        // The token goes to the window, which offers "Share last selection".
        let _ = events
            .send(
                json!({"command":"room_video","data":{"room":room,"source":self.input.name(),"request":id.to_string(),
            "live":outcome.is_ok(),"label":outcome.unwrap_or_else(str::to_owned),"restore":restore}}),
            )
            .await;
        Ok(())
    }
}

/// Whether `UNTETHERED_QA_VIDEO_STATS=1` asked for [`trace_video_stats`]
/// (debug builds only).
pub(super) fn trace_video_enabled() -> bool {
    cfg!(debug_assertions) && std::env::var("UNTETHERED_QA_VIDEO_STATS").as_deref() == Ok("1")
}
/// Opt-in acceptance diagnostics, one line per sent or received video track:
/// direction, source, frame size, frame rate and byte count. Never log the
/// stats report itself: it carries candidate addresses, ICE and certificates.
#[cfg(debug_assertions)]
pub(super) async fn trace_video_stats(lk: &Room) {
    use livekit::webrtc::stats::RtcStats;
    let Ok(Ok(stats)) = time::timeout(SECOND * 3, lk.get_stats()).await else {
        eprintln!("RTC video stats unavailable");
        return;
    };
    let source = |s: TrackSource| match s {
        TrackSource::Camera => "camera",
        TrackSource::Screenshare => "screenshare",
        _ => "other",
    };
    let mut tracks = BTreeMap::new();
    for p in lk.local_participant().track_publications().into_values() {
        if let Some(LocalTrack::Video(t)) = p.track() {
            tracks.insert(
                t.rtc_track().id(),
                (p.sid().to_string(), source(p.source())),
            );
        }
    }
    for peer in lk.remote_participants().into_values() {
        for p in peer.track_publications().into_values() {
            if let Some(RemoteTrack::Video(t)) = p.track() {
                tracks.insert(
                    t.rtc_track().id(),
                    (p.sid().to_string(), source(p.source())),
                );
            }
        }
    }
    let codec = |report: &[RtcStats], id: &str| {
        report
            .iter()
            .find_map(|c| match c {
                RtcStats::Codec(c) if c.rtc.id == id => {
                    Some(c.codec.mime_type.trim_start_matches("video/").to_owned())
                }
                _ => None,
            })
            .unwrap_or_else(|| "-".into())
    };
    let word = |name: &str| {
        if name.is_empty() {
            "-".to_owned()
        } else {
            name.replace(' ', "_")
        }
    };
    // With LiveKit's single peer connection both directions are in one report.
    for report in [&stats.publisher_stats, &stats.subscriber_stats] {
        for r in report {
            match r {
                RtcStats::OutboundRtp(o) if o.stream.kind == "video" => {
                    let track = report.iter().find_map(|m| match m {
                        RtcStats::MediaSource(m) if m.rtc.id == o.outbound.media_source_id => {
                            tracks.get(&m.source.track_identifier)
                        }
                        _ => None,
                    });
                    let (sid, kind) = track.map_or(("?", "unknown"), |(s, k)| (s.as_str(), *k));
                    let x = &o.outbound;
                    // The encoder's name has spaces ("NVIDIA H264 Encoder"):
                    // fixtures split these lines on them.
                    eprintln!(
                        "RTC video outbound sid={sid} source={kind} rid={} width={} height={} fps={:.1} bytes={} limit={:?} codec={} hw={} encoder={}",
                        if x.rid.is_empty() { "-" } else { &x.rid },
                        x.frame_width,
                        x.frame_height,
                        x.frames_per_second,
                        o.sent.bytes_sent,
                        x.quality_limitation_reason,
                        codec(report, &o.stream.codec_id),
                        u8::from(x.power_efficient_encoder),
                        word(&x.encoder_implementation),
                    );
                }
                RtcStats::InboundRtp(i) if i.stream.kind == "video" => {
                    let x = &i.inbound;
                    let (sid, kind) = tracks
                        .get(&x.track_identifier)
                        .map_or(("?", "unknown"), |(s, k)| (s.as_str(), *k));
                    eprintln!(
                        "RTC video inbound sid={sid} source={kind} width={} height={} fps={:.1} bytes={} decoded={} dropped={} codec={} decoder={}",
                        x.frame_width,
                        x.frame_height,
                        x.frames_per_second,
                        x.bytes_received,
                        x.frames_decoded,
                        x.frames_dropped,
                        codec(report, &i.stream.codec_id),
                        word(&x.decoder_implementation),
                    );
                }
                _ => (),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotations_follow_publications_and_respect_local_opt_out() {
        use annotations::{Mark, Mode, Packet, receive};
        let views = Previews::default();
        let frame = || Handle::from_rgba(1, 1, vec![0; 4]);
        views.local_publication("TR_ours".into());
        let local = format!("local-{}", VideoInput::Window.name());
        views.frame(&local, "", VideoInput::Window, frame());
        views.frame("TR_theirs", "@them:x", VideoInput::Window, frame());
        views.frame("TR_cam", "@them:x", VideoInput::Camera, frame());
        let mut packet = Packet {
            track: "TR_ours".into(),
            mark: Mark::Click([65535, 0]),
            stroke: None,
        };
        let payload = serde_json::to_vec(&packet).unwrap();
        assert!(receive(&views, "@first:x", &payload));
        assert!(receive(&views, "@second:x", &payload));
        let own = views.sheet(&local).unwrap();
        assert_eq!(own.marks.lock().unwrap().clicks.len(), 2);
        assert!(
            views
                .sheet("TR_theirs")
                .unwrap()
                .marks
                .lock()
                .unwrap()
                .clicks
                .is_empty()
        );
        assert!(!views.can_send(&packet)); // view only
        views.set_annotation_mode(Mode::Click);
        assert!(views.can_send(&packet));
        views.set_annotation_mode(Mode::Off);
        assert!(!receive(&views, "@first:x", &payload));
        assert!(!views.record(&packet, "@me:x", true));
        assert!(own.marks.lock().unwrap().clicks.is_empty());
        views.set_annotation_mode(Mode::Click);
        views.local_publication("TR_republished".into());
        assert!(!receive(&views, "@first:x", &payload));
        for track in ["TR_cam", &local, "unknown"] {
            packet.track = track.into();
            assert!(!views.record(&packet, "@me:x", true));
        }
        packet.track = "TR_republished".into();
        assert!(views.record(&packet, "@me:x", true));
        assert!(!receive(
            &views,
            "@first:x",
            br#"{"track":"TR_republished","mark":{"click":[65536,-1]}}"#
        ));
    }

    #[test]
    fn cleanup_is_scoped_to_the_publication_and_authenticated_sender() {
        use annotations::{Mark, Mode, Packet, receive};
        let views = Previews::default();
        let frame = || Handle::from_rgba(1, 1, vec![0; 4]);
        views.frame("TR_a", "@alice:x", VideoInput::Window, frame());
        views.frame("TR_b", "@bruno:x", VideoInput::Window, frame());
        views.set_annotation_mode(Mode::Pen);
        let a = views.sheet("TR_a").unwrap();
        let deliver = |track: &str, user, mark, stroke| {
            let packet = Packet {
                track: track.into(),
                mark,
                stroke,
            };
            receive(&views, user, &serde_json::to_vec(&packet).unwrap())
        };
        let pen = Mark::Pen([0, 0], [100, 100]);
        for user in ["@bruno:x", "@clara:x"] {
            assert!(deliver("TR_a", user, Mark::Click([500, 500]), None));
            for stroke in [1, 2, 2] {
                assert!(deliver("TR_a", user, pen, Some(stroke)));
            }
        }
        assert!(deliver("TR_b", "@bruno:x", Mark::Click([500, 500]), None));
        assert!(deliver("TR_a", "@bruno:x", Mark::UndoStroke(2), None));
        assert_eq!(a.marks.lock().unwrap().recent.len(), 6);
        assert!(deliver("TR_a", "@bruno:x", Mark::ClearMine, None));
        assert_eq!(a.marks.lock().unwrap().clicks.len(), 1);
        assert!(!deliver("TR_a", "@bruno:x", Mark::ClearAll, None));
        assert!(!views.record(
            &Packet {
                track: "TR_a".into(),
                mark: Mark::ClearAll,
                stroke: None
            },
            "@me:x",
            true
        ));
        assert!(deliver("TR_a", "@alice:x", Mark::ClearAll, None));
        assert!(a.marks.lock().unwrap().recent.is_empty());
        assert!(a.marks.lock().unwrap().clicks.is_empty());
        assert_eq!(
            views
                .sheet("TR_b")
                .unwrap()
                .marks
                .lock()
                .unwrap()
                .clicks
                .len(),
            1
        );
    }

    #[test]
    fn tiles_swap_only_to_uploaded_frames() {
        let views = Previews::default();
        let frame = |v: u8| Handle::from_rgba(1, 1, vec![v; 4]);
        let on_gpu = |h: &Handle| -> std::result::Result<Allocation, image::Error> {
            // SAFETY: no renderer reads this one; it only marks the frame uploaded.
            #[allow(unsafe_code)]
            Ok(unsafe { image::allocate(h, iced::Size::new(1, 1)) })
        };
        let shown = || views.snapshot().1[0].picture().map(Handle::id);
        let (a, b, c) = (frame(1), frame(2), frame(3));
        assert!(views.frame("cam", "@b:h", VideoInput::Camera, a.clone()));
        // A feed the window hasn't drawn yet isn't uploaded.
        assert!(views.uploads().is_empty());
        let draw = |sids: &[&str]| {
            views.start_view();
            for sid in sids {
                views.draws(sid, Layer::Low);
            }
            views.finish_view(false);
        };
        draw(&["cam"]);
        let asked = views.uploads();
        assert_eq!((asked.len(), asked[0].1.id()), (1, a.id()));
        // Nothing to draw until it's uploaded; one upload at a time.
        assert_eq!(shown(), None);
        // The upload's answer looks for newer frames; no need to wake the UI.
        assert!(!views.frame("cam", "@b:h", VideoInput::Camera, b.clone()));
        assert!(views.uploads().is_empty());
        views.uploaded("cam", on_gpu(&a));
        assert_eq!(shown(), Some(a.id()));
        // Then the newest frame, while the tile keeps drawing the last one.
        views.frame("cam", "@b:h", VideoInput::Camera, c.clone());
        assert_eq!(views.uploads()[0].1.id(), c.id());
        assert_eq!(shown(), Some(a.id()));
        // A failed upload keeps the picture and asks again.
        views.uploaded("cam", Err(image::Error::OutOfMemory));
        assert_eq!(shown(), Some(a.id()));
        assert_eq!(views.uploads()[0].1.id(), c.id());
        // An answer to a request given up on doesn't replace a newer picture.
        views.uploaded("cam", on_gpu(&c));
        views.uploaded("cam", on_gpu(&b));
        assert_eq!(shown(), Some(c.id()));
        assert!(views.uploads().is_empty());
        // Only feeds on screen are asked for.
        views.frame("share", "", VideoInput::Window, frame(4));
        views.frame("cam", "@b:h", VideoInput::Camera, frame(5));
        draw(&["share"]);
        let asked = views.uploads();
        assert_eq!((asked.len(), asked[0].0.as_str()), (1, "share"));
    }

    #[test]
    fn the_window_decides_what_plays_and_at_which_layer() {
        let views = Previews::default();
        let sight = views.watch();
        let frame = || Handle::from_rgba(1, 1, vec![0; 4]);
        views.frame("cam", "@b:h", VideoInput::Camera, frame());
        views.frame("share", "@c:h", VideoInput::Window, frame());
        // New feeds are undecided: they keep flowing until a view saw them.
        assert_eq!(views.shown("cam"), None);
        // A feed drawn twice (stage and dock) needs the larger layer; one
        // not drawn is hidden.
        views.start_view();
        views.draws("cam", Layer::Low);
        views.draws("cam", Layer::High);
        views.draws("gone", Layer::Low);
        views.finish_view(false);
        let expect = |cam, share| Sight::from([("cam".into(), cam), ("share".into(), share)]);
        assert_eq!(*sight.borrow(), expect(Some(Layer::High), None));
        assert_eq!(views.shown("share"), Some(None));
        // The media viewer covers the window; closing to the tray hides it.
        views.start_view();
        views.draws("cam", Layer::Medium);
        views.finish_view(true);
        assert_eq!(*sight.borrow(), expect(None, None));
        views.start_view();
        views.draws("share", Layer::High);
        views.finish_view(false);
        assert_eq!(*sight.borrow(), expect(None, Some(Layer::High)));
        views.hide_all();
        assert_eq!(*sight.borrow(), expect(None, None));
        // Tiles outside a view being built don't count.
        views.draws("cam", Layer::High);
        assert_eq!(views.shown("cam"), Some(None));
        // A feed that starts while the window is closed is hidden at once,
        // until the window's next view.
        views.frame("late", "@d:h", VideoInput::Camera, frame());
        assert_eq!(views.shown("late"), Some(None));
        views.start_view();
        views.draws("late", Layer::Low);
        views.finish_view(false);
        assert_eq!(views.shown("late"), Some(Some(Layer::Low)));
        views.frame("later", "@e:h", VideoInput::Camera, frame());
        assert_eq!(views.shown("later"), None);
    }

    #[test]
    fn a_popped_out_feed_plays_large_whatever_the_window_shows() {
        let views = Previews::default();
        let sight = views.watch();
        let frame = |v: u8| Handle::from_rgba(1, 1, vec![v; 4]);
        views.frame("cam", "@b:h", VideoInput::Camera, frame(1));
        views.frame("share", "@c:h", VideoInput::Window, frame(2));
        let expect = |cam, share| Sight::from([("cam".into(), cam), ("share".into(), share)]);
        views.start_view();
        views.draws("cam", Layer::Low);
        views.draws("share", Layer::Low);
        views.finish_view(false);
        // Popped out (calls plan C5): large at once, and its window reads
        // the newest frame itself.
        views.pop_out(BTreeSet::from(["share".into()]));
        assert_eq!(*sight.borrow(), expect(Some(Layer::Low), Some(Layer::High)));
        assert_eq!(
            views.newest("@c:h", VideoInput::Window).map(|(sid, _)| sid),
            Some("share".into())
        );
        assert_eq!(views.newest("@c:h", VideoInput::Camera), None);
        // Its frames neither wake the UI nor go to the call's uploads, and
        // the dock previews another feed.
        assert!(!views.frame("share", "@c:h", VideoInput::Window, frame(3)));
        assert_eq!(
            views
                .uploads()
                .iter()
                .map(|(sid, _)| sid.as_str())
                .collect::<Vec<_>>(),
            ["cam"]
        );
        assert_eq!(views.docked().map(|f| f.sid), Some("cam".into()));
        // The main window covered, on another channel, or in the tray.
        views.start_view();
        views.finish_view(true);
        assert_eq!(*sight.borrow(), expect(None, Some(Layer::High)));
        views.hide_all();
        assert_eq!(*sight.borrow(), expect(None, Some(Layer::High)));
        // Back on the stage, it's hidden like any feed the window doesn't draw.
        views.pop_out(BTreeSet::new());
        assert_eq!(*sight.borrow(), expect(None, None));
    }

    #[test]
    fn layers_ask_for_their_size_in_the_tracks_shape() {
        let wide = TrackDimension(1280, 720);
        let ask = |l: Layer, t| {
            let TrackDimension(w, h) = l.dimension(t);
            (w, h)
        };
        assert_eq!(ask(Layer::Low, wide), (320, 180));
        assert_eq!(ask(Layer::Medium, wide), (640, 360));
        assert_eq!(ask(Layer::High, wide), (1280, 720));
        // Portrait and 4:3 cameras keep their shape; an unknown size is 16:9.
        assert_eq!(ask(Layer::Low, TrackDimension(720, 1280)), (180, 320));
        assert_eq!(ask(Layer::Medium, TrackDimension(640, 480)), (480, 360));
        assert_eq!(ask(Layer::High, TrackDimension(0, 0)), (1280, 720));
        assert_eq!(Layer::Low.preview(), (320, 180));
        assert_eq!(Layer::High.preview(), (1280, 720));
        // The camera's layers are the ones the SFU picks between.
        let heights: Vec<u32> = CAMERA_LAYERS.iter().map(|p| p.height).collect();
        assert_eq!(heights, [Layer::Low.lines(), Layer::Medium.lines()]);
        assert_eq!(Quality::CAMERA.height, Layer::High.lines());
    }

    #[test]
    fn reads_gstreamer_padded_i420_rows() {
        // Bytes per 900-row frame that `videoconvert ! videoscale !
        // video/x-raw,format=I420,width=W ! fdsink` wrote on GStreamer 1.28.
        for (width, written) in [(1600, 2_160_000), (1604, 2_167_200), (1598, 2_160_000)] {
            assert_eq!(Layout::i420(width, 900).size(), written, "{width}");
        }
        let odd = Layout::i420(1598, 900);
        assert_eq!((odd.stride_y, odd.stride_uv), (1600, 800));
        // Each plane lands whole, padding included, in a buffer with the same strides.
        let frame: Vec<u8> = (0..odd.size()).map(|i| (i % 251) as u8).collect();
        let buf = odd.buffer(&frame);
        assert_eq!(buf.strides(), (1600, 800, 800));
        let (y, u, v) = buf.data();
        assert_eq!([y, u, v].concat(), frame);
    }

    /// Run with a fixed-mode camera (e.g. a 4K V4L2 loopback) as the
    /// desktop default. Read locally through the portal, without publishing.
    #[tokio::test]
    #[ignore = "requires a live camera and a desktop portal grant"]
    async fn fixed_mode_camera_feeds_preview_and_call() {
        let mut frames = Box::pin(preview(None));
        for _ in 0..2 {
            match frames.next().await {
                Some(Preview::Frame(_)) => (),
                other => panic!("expected a local preview frame, got {other:?}"),
            }
        }
        drop(frames);

        let mut capture = Capture::open(VideoInput::Camera, Source::default())
            .await
            .unwrap();
        assert_eq!((capture.layout.width, capture.layout.height), (1280, 720));
        time::timeout(SECOND * 12, capture.pipe.read_exact(&mut capture.pixels))
            .await
            .expect("second call frame timed out")
            .unwrap();
    }

    #[test]
    fn screen_capture_keeps_source_size_up_to_1080p() {
        let q = ShareSettings::default().quality();
        assert_eq!(q.fit(Some((1600, 900))), (1600, 900));
        assert_eq!(q.fit(Some((2560, 1440))), (1920, 1080));
        assert_eq!(q.fit(Some((3840, 1600))), (1920, 800));
        assert_eq!(q.fit(Some((1080, 1920))), (606, 1080));
        assert_eq!(q.fit(Some((1001, 777))), (1000, 776));
        assert_eq!(q.fit(Some((1, 1))), (2, 2));
        assert_eq!(q.fit(None), (1920, 1080));
        assert_eq!(q.fit(Some((0, 720))), (1920, 1080));
    }

    #[test]
    fn reads_the_negotiated_window_size() {
        let line = "/GstPipeline:pipeline0/GstPipeWireSrc:pipewiresrc0.GstPad:src: caps = video/x-raw, format=(string)BGRx, width=(int)1600, height=(int)930, framerate=(fraction)0/1";
        assert_eq!(negotiated_size(line), Some((1600, 930)));
        let filter = "/GstPipeline:pipeline0/GstCapsFilter:capsfilter0.GstPad:src: caps = video/x-raw, width=(int)8, height=(int)8";
        assert_eq!(negotiated_size(filter), None);
        assert_eq!(
            negotiated_size("GstPipeWireSrc caps = video/x-raw, width=(int)1600"),
            None
        );
    }

    #[test]
    fn default_encodings_match_the_go_live_targets() {
        let screen = ShareSettings::default().quality();
        assert_eq!((screen.width, screen.height), (1920, 1080));
        let screen = screen.encoding();
        assert_eq!((screen.max_bitrate, screen.max_framerate), (2_500_000, 30.));
        let camera = Quality::CAMERA;
        assert_eq!((camera.width, camera.height, camera.fps), (1280, 720, 30));
        assert_eq!(camera.encoding().max_bitrate, 1_700_000);
    }

    #[test]
    fn go_live_settings_cap_size_rate_and_bitrate() {
        let at = |resolution, fps| {
            ShareSettings {
                resolution,
                fps,
                codec: Codec::Auto,
            }
            .quality()
        };
        // 720p fits a 1598×928 window into 1280×720; Source keeps it.
        let window = Some((1598, 928));
        assert_eq!(at(Resolution::P720, 15).fit(window), (1238, 720));
        assert_eq!(at(Resolution::Source, 30).fit(window), (1598, 928));
        // Source stops at 1440p; a 4K screen goes out at 2560×1440.
        assert_eq!(
            at(Resolution::Source, 60).fit(Some((3840, 2160))),
            (2560, 1440)
        );
        assert_eq!(
            at(Resolution::P1080, 60).fit(Some((3840, 2160))),
            (1920, 1080)
        );
        // More pixels or frames never get a smaller bitrate.
        let mut last = 0;
        for resolution in Resolution::ALL {
            let mut row = 0;
            for fps in ShareSettings::RATES {
                let q = at(resolution, fps);
                assert_eq!(q.fps, fps);
                assert!(q.max_bitrate > row, "{resolution:?} {fps}");
                row = q.max_bitrate;
            }
            assert!(at(resolution, 30).max_bitrate > last);
            last = at(resolution, 30).max_bitrate;
        }
        // An unknown rate is sent at 30 fps.
        assert_eq!(at(Resolution::P1080, 24).fps, 30);
        assert_eq!(
            ShareSettings::default().describe(),
            "1080p, 30 fps".to_owned()
        );
    }

    #[test]
    fn watching_is_a_choice_per_person_until_their_share_ends() {
        // A voice room watches nobody until asked.
        let mut room = Watching::new(false);
        assert!(!room.watches("@a:x"));
        assert!(room.set("@a:x".into(), true));
        assert!(!room.set("@a:x".into(), true));
        assert!(room.watches("@a:x") && !room.watches("@b:x"));
        // Their share ended: the next one starts unwatched again.
        assert!(room.retain(|u| u != "@a:x"));
        assert!(!room.watches("@a:x"));
        assert!(!room.retain(|_| false));
        // A DM watches until you stop; stopping lasts while the share does.
        let mut dm = Watching::new(true);
        assert!(dm.watches("@b:x"));
        assert!(dm.set("@b:x".into(), false));
        assert!(!dm.watches("@b:x"));
        assert!(!dm.retain(|_| true));
        assert!(!dm.watches("@b:x"));
        assert!(dm.set("@b:x".into(), true));
        assert_eq!(dm, Watching::new(true));
    }
}
