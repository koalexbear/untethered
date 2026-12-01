//! Video and audio playback: the media viewer's video (viewer.rs) and the
//! timeline's players (inline_player.rs). A platform pipeline decodes the
//! file, plays its sound and hands each frame over as RGBA, which the view
//! draws as an image: GStreamer on Linux (player/gstreamer.rs), Media
//! Foundation on Windows (player/media_foundation.rs). The controls, the
//! position and the end are the same on both. Dropping the player stops it.
#[cfg(any(windows, test))]
pub(crate) mod convert;
#[cfg(target_os = "linux")]
mod gstreamer;
#[cfg(windows)]
mod media_foundation;
#[cfg(debug_assertions)]
mod qa;

#[cfg(target_os = "linux")]
use gstreamer as platform;
#[cfg(windows)]
use media_foundation as platform;

pub use platform::{poster, warm_up};
#[cfg(debug_assertions)]
pub use qa::play as qa_play;

use iced::widget::image::Handle;
use std::{
    hash::{Hash, Hasher},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

#[derive(Clone, Debug)]
pub enum Event {
    Frame(Handle),
    Ended,
    Failed(String),
}

#[derive(Clone, Copy, Debug)]
pub enum Control {
    Toggle,
    /// To this fraction of the duration.
    Seek(f32),
    Mute,
}

/// The player's events, as a subscription identified by its player.
#[derive(Clone)]
struct Feed {
    id: u64,
    events: async_channel::Receiver<Event>,
}
impl Hash for Feed {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

pub struct Player {
    pipeline: platform::Pipeline,
    feed: Feed,
    pub frame: Option<Handle>,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub playing: bool,
    pub ended: bool,
    pub muted: bool,
    /// Where a drag on the seek bar is, until it's released.
    pub scrub: Option<f32>,
}

static NEXT: AtomicU64 = AtomicU64::new(1);

impl Player {
    /// Start playing the file. Windows reads it into memory and removes it
    /// at once, so a decrypted copy doesn't stay on disk while it plays.
    pub fn open(path: &Path) -> Result<Self, String> {
        // Frames the window hasn't drawn yet are dropped (try_send).
        let (tx, events) = async_channel::bounded(4);
        let pipeline = platform::Pipeline::open(path, tx)?;
        Ok(Self {
            pipeline,
            feed: Feed {
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                events,
            },
            frame: None,
            position: Duration::ZERO,
            duration: None,
            playing: true,
            ended: false,
            muted: false,
            scrub: None,
        })
    }

    pub fn subscription(&self) -> iced::Subscription<Event> {
        iced::Subscription::run_with(self.feed.clone(), |feed| feed.events.clone())
    }

    /// Also identifies this playback's retained picture in the window.
    pub fn id(&self) -> u64 {
        self.feed.id
    }

    /// Read the position and duration, as frames arrive.
    pub fn poll(&mut self) {
        if let Some(t) = self.pipeline.position() {
            self.position = t;
        }
        if self.duration.is_none() {
            self.duration = self.pipeline.duration();
        }
    }

    pub fn control(&mut self, control: Control) {
        match control {
            Control::Toggle if self.ended => {
                self.ended = false;
                self.seek_to(Duration::ZERO);
                self.set_playing(true);
            }
            Control::Toggle => self.set_playing(!self.playing),
            Control::Seek(fraction) => {
                self.scrub = None;
                if let Some(total) = self.duration {
                    self.ended = false;
                    self.seek_to(total.mul_f32(fraction.clamp(0., 1.)));
                }
            }
            Control::Mute => {
                self.muted = !self.muted;
                self.pipeline.set_muted(self.muted);
            }
        }
    }

    pub fn finished(&mut self) {
        self.ended = true;
        self.playing = false;
        self.pipeline.set_playing(false);
        if let Some(total) = self.duration {
            self.position = total;
        }
    }

    fn set_playing(&mut self, playing: bool) {
        if self.pipeline.set_playing(playing) {
            self.playing = playing;
        }
    }

    fn seek_to(&mut self, at: Duration) {
        if self.pipeline.seek(at) {
            self.position = at;
        }
    }
}

/// "1:05", or "1:02:05" past an hour.
pub fn clock(t: Duration) -> String {
    let s = t.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A video's first frame (RGBA, its own size) and duration, for the poster
/// and `info` of a video being sent (ROADMAP P5).
pub struct Poster {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub duration: Option<Duration>,
}
