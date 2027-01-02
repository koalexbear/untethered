use crate::{e2ee::EncryptionType, js};
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};
use wasm_bindgen::JsCast;
use web_sys::MediaStreamTrack;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrackSid(pub(crate) String);
impl TrackSid {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl fmt::Display for TrackSid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
    Audio,
    Video,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackSource {
    Unknown,
    Camera,
    Microphone,
    Screenshare,
    ScreenshareAudio,
}
impl TrackSource {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Screenshare => "screen_share",
            Self::ScreenshareAudio => "screen_share_audio",
        }
    }
    fn read(source: &str) -> Self {
        [
            Self::Camera,
            Self::Microphone,
            Self::Screenshare,
            Self::ScreenshareAudio,
        ]
        .into_iter()
        .find(|s| s.as_str() == source)
        .unwrap_or(Self::Unknown)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackDimension(pub u32, pub u32);

/// What our microphone or a share's sound sends: the same track for as long
/// as it's published, whatever feeds it.
#[derive(Clone)]
pub struct AudioSource(MediaStreamTrack);
impl AudioSource {
    pub fn new(media: MediaStreamTrack) -> Self {
        Self(media)
    }
    pub(crate) fn media(&self) -> MediaStreamTrack {
        self.0.clone()
    }
}
/// What our camera or screen sends. Another camera can take its place
/// without publishing anew.
#[derive(Clone)]
pub struct VideoSource(Rc<VideoSourceState>);
struct VideoSourceState {
    media: RefCell<MediaStreamTrack>,
    publication: RefCell<Option<LocalTrackPublication>>,
}
impl VideoSource {
    pub fn new(media: MediaStreamTrack) -> Self {
        Self(Rc::new(VideoSourceState {
            media: RefCell::new(media),
            publication: RefCell::default(),
        }))
    }
    pub(crate) fn media(&self) -> MediaStreamTrack {
        self.0.media.borrow().clone()
    }
    pub(crate) fn published(&self, publication: LocalTrackPublication) {
        *self.0.publication.borrow_mut() = Some(publication);
    }
    /// Send `media` from now on. False if the browser refused.
    pub async fn replace(&self, media: MediaStreamTrack) -> bool {
        if self.media() == media {
            return true;
        }
        *self.0.media.borrow_mut() = media.clone();
        let publication = self.0.publication.borrow().clone();
        match publication {
            Some(p) => js::replace(&p.js, &media).await.is_ok(),
            None => true,
        }
    }
}

#[derive(Clone)]
pub struct LocalAudioTrack {
    pub(crate) name: String,
    pub(crate) source: AudioSource,
    pub(crate) muted: Rc<Cell<bool>>,
}
impl LocalAudioTrack {
    pub fn create_audio_track(name: &str, source: AudioSource) -> Self {
        Self {
            name: name.into(),
            source,
            muted: Rc::default(),
        }
    }
    /// Start out muted once published.
    pub fn mute(&self) {
        self.muted.set(true);
    }
}
#[derive(Clone)]
pub struct LocalVideoTrack {
    pub(crate) name: String,
    pub(crate) source: VideoSource,
}
impl LocalVideoTrack {
    pub fn create_video_track(name: &str, source: VideoSource) -> Self {
        Self {
            name: name.into(),
            source,
        }
    }
    pub fn rtc_track(&self) -> MediaStreamTrack {
        self.source.media()
    }
}
#[derive(Clone)]
pub enum LocalTrack {
    Audio(LocalAudioTrack),
    Video(LocalVideoTrack),
}

/// One of our published tracks.
#[derive(Clone)]
pub struct LocalTrackPublication {
    pub(crate) js: js::Publication,
}
impl LocalTrackPublication {
    pub fn sid(&self) -> TrackSid {
        TrackSid(self.js.sid())
    }
    pub fn source(&self) -> TrackSource {
        TrackSource::read(&self.js.source())
    }
    pub fn encryption_type(&self) -> EncryptionType {
        encryption(&self.js)
    }
    pub fn is_muted(&self) -> bool {
        self.js.muted()
    }
    pub fn mute(&self) {
        js::mute(&self.js, true);
    }
    pub fn unmute(&self) {
        js::mute(&self.js, false);
    }
    /// The track, while it's published.
    pub fn track(&self) -> Option<LocalTrack> {
        let (name, media) = (String::new(), self.js.track()?.media());
        Some(if self.js.kind() == "video" {
            LocalTrack::Video(LocalVideoTrack {
                name,
                source: VideoSource::new(media),
            })
        } else {
            LocalTrack::Audio(LocalAudioTrack {
                name,
                source: AudioSource::new(media),
                muted: Rc::default(),
            })
        })
    }
}

fn encryption(publication: &js::Publication) -> EncryptionType {
    if publication.encrypted() {
        EncryptionType::Gcm
    } else {
        EncryptionType::None
    }
}

macro_rules! remote_track {
    ($name:ident) => {
        #[derive(Clone)]
        pub struct $name {
            sid: TrackSid,
            media: MediaStreamTrack,
        }
        impl $name {
            pub fn sid(&self) -> TrackSid {
                self.sid.clone()
            }
            pub fn rtc_track(&self) -> MediaStreamTrack {
                self.media.clone()
            }
        }
    };
}
remote_track!(RemoteAudioTrack);
remote_track!(RemoteVideoTrack);
#[derive(Clone)]
pub enum RemoteTrack {
    Audio(RemoteAudioTrack),
    Video(RemoteVideoTrack),
}

/// A track someone else published.
#[derive(Clone)]
pub struct RemoteTrackPublication {
    pub(crate) js: js::Publication,
}
impl RemoteTrackPublication {
    pub fn sid(&self) -> TrackSid {
        TrackSid(self.js.sid())
    }
    pub fn source(&self) -> TrackSource {
        TrackSource::read(&self.js.source())
    }
    pub fn kind(&self) -> TrackKind {
        if self.js.kind() == "video" {
            TrackKind::Video
        } else {
            TrackKind::Audio
        }
    }
    pub fn encryption_type(&self) -> EncryptionType {
        encryption(&self.js)
    }
    pub fn is_muted(&self) -> bool {
        self.js.muted()
    }
    pub fn is_desired(&self) -> bool {
        self.js.desired()
    }
    pub fn is_subscribed(&self) -> bool {
        self.js.subscribed()
    }
    pub fn is_enabled(&self) -> bool {
        self.js.enabled()
    }
    pub fn set_subscribed(&self, on: bool) {
        self.js.set_subscribed(on);
    }
    pub fn set_enabled(&self, on: bool) {
        self.js.set_enabled(on);
    }
    pub fn simulcasted(&self) -> bool {
        self.js.simulcasted().unwrap_or(false)
    }
    pub fn dimension(&self) -> TrackDimension {
        self.js.dimensions().map_or(TrackDimension(0, 0), |d| {
            TrackDimension(d.width(), d.height())
        })
    }
    pub fn update_video_dimensions(&self, TrackDimension(w, h): TrackDimension) {
        let size = js::object(&[("width", w.into()), ("height", h.into())]);
        self.js.set_dimensions(size.unchecked_ref());
    }
    /// The track while we're subscribed to it.
    pub fn track(&self) -> Option<RemoteTrack> {
        let (sid, media) = (self.sid(), self.js.track()?.media());
        Some(match self.kind() {
            TrackKind::Audio => RemoteTrack::Audio(RemoteAudioTrack { sid, media }),
            TrackKind::Video => RemoteTrack::Video(RemoteVideoTrack { sid, media }),
        })
    }
}
