//! Ephemeral marks on one published screen track. Coordinates span the video
//! image, independently of either participant's window size or letterboxing.
use super::Previews;
use livekit::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use web_time::Instant;

pub(super) const TOPIC: &str = "io.untethered.screen.annotations.v1";
const MAX_MARKS: usize = 1024;
const MAX_CLICKS: usize = 2048;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub(crate) enum History {
    Short,
    #[default]
    Normal,
    Long,
}
impl History {
    pub(crate) fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::Short => 10,
            Self::Normal => 30,
            Self::Long => 60,
        })
    }
}

/// Personal display preferences; never transmitted to other participants.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Appearance {
    pub heatmap: bool,
    pub history: History,
    pub opacity: u8,
    pub rings: bool,
    pub reduced_motion: bool,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            heatmap: false,
            history: History::Normal,
            opacity: 85,
            rings: true,
            reduced_motion: false,
        }
    }
}
impl Appearance {
    pub(crate) fn opacity(self) -> u8 {
        self.opacity.clamp(20, 100)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    #[default]
    Watch,
    Click,
    Laser,
    Pen,
}
impl Mode {
    pub(crate) fn accepts(self, mark: Mark) -> bool {
        matches!(
            (self, mark),
            (Self::Click, Mark::Click(_))
                | (Self::Laser, Mark::Laser(..))
                | (Self::Pen, Mark::Pen(..))
        ) || (self != Self::Off && mark.is_clear())
    }
}

pub(crate) type Position = [u16; 2];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mark {
    Click(Position),
    Laser(Position, Position),
    Pen(Position, Position),
    UndoStroke(u64),
    ClearMine,
    ClearAll,
}
impl Mark {
    pub(crate) fn is_clear(self) -> bool {
        matches!(self, Self::ClearAll | Self::ClearMine | Self::UndoStroke(_))
    }
    pub(crate) fn lifetime(self) -> Duration {
        Duration::from_millis(match self {
            Self::Click(_) => 1400,
            Self::Laser(..) => 1800,
            Self::Pen(..) => 30_000,
            Self::ClearAll | Self::ClearMine | Self::UndoStroke(_) => 0,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Packet {
    pub track: String,
    pub mark: Mark,
    /// One drag of the pen. Older clients draw these segments normally.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<u64>,
}

#[derive(Clone)]
pub(crate) struct Timed {
    pub at: Instant,
    pub mark: Mark,
    pub color: u8,
    author: Arc<str>,
    stroke: Option<u64>,
    local: bool,
}

#[derive(Clone)]
pub(crate) struct Click {
    pub at: Instant,
    pub point: Position,
    author: Arc<str>,
}

#[derive(Default)]
pub(crate) struct Marks {
    pub recent: VecDeque<Timed>,
    pub clicks: VecDeque<Click>,
}
impl Marks {
    pub(crate) fn expire(&mut self, now: Instant) {
        self.recent
            .retain(|m| now.saturating_duration_since(m.at) < m.mark.lifetime());
        while self
            .clicks
            .front()
            .is_some_and(|c| now.saturating_duration_since(c.at) >= History::Long.duration())
        {
            self.clicks.pop_front();
        }
    }
    pub(crate) fn last_local_stroke(&self) -> Option<u64> {
        self.recent
            .iter()
            .rev()
            .filter(|m| m.local && matches!(m.mark, Mark::Pen(..)))
            .find_map(|m| m.stroke)
    }
    fn add(&mut self, packet: &Packet, user: &str, local: bool, now: Instant) {
        let mark = packet.mark;
        match mark {
            Mark::UndoStroke(id) => {
                self.recent.retain(|m| {
                    !(m.author.as_ref() == user
                        && m.stroke == Some(id)
                        && matches!(m.mark, Mark::Pen(..)))
                });
                return;
            }
            Mark::ClearMine => {
                self.recent.retain(|m| &*m.author != user);
                self.clicks.retain(|c| &*c.author != user);
                return;
            }
            Mark::ClearAll => {
                *self = Self::default();
                return;
            }
            _ => {}
        }
        self.expire(now);
        let author: Arc<str> = user.into();
        if let Mark::Click(point) = mark {
            if self.clicks.len() == MAX_CLICKS {
                self.clicks.pop_front();
            }
            self.clicks.push_back(Click {
                at: now,
                point,
                author: author.clone(),
            });
        }
        if self.recent.len() == MAX_MARKS {
            self.recent.pop_front();
        }
        let color = user
            .bytes()
            .fold(0u8, |h, b| h.wrapping_mul(31).wrapping_add(b));
        self.recent.push_back(Timed {
            at: now,
            mark,
            color,
            author,
            local,
            stroke: packet.stroke,
        });
    }
}

#[derive(Clone)]
pub(crate) struct Sheet {
    pub track: String,
    pub marks: Arc<Mutex<Marks>>,
}
impl Sheet {
    pub(super) fn new(track: String) -> Self {
        Self {
            track,
            marks: Default::default(),
        }
    }
    pub(super) fn record(&self, packet: &Packet, user: &str, local: bool) {
        self.marks
            .lock()
            .unwrap()
            .add(packet, user, local, Instant::now());
    }
}

pub(super) fn receive(previews: &Previews, user: &str, payload: &[u8]) -> bool {
    if payload.len() > 256 {
        return false;
    }
    serde_json::from_slice::<Packet>(payload)
        .is_ok_and(|packet| previews.record(&packet, user, false))
}

pub(super) async fn publish(
    previews: &Previews,
    room: &Room,
    key: &super::SenderKey,
    (at, packet): (Instant, Packet),
    to: Vec<ParticipantIdentity>,
) {
    if to.is_empty()
        || (!packet.mark.is_clear() && at.elapsed() > Duration::from_millis(400))
        || !previews.can_send(&packet)
    {
        return;
    }
    // The SDK uses the index of the last key installed, possibly a peer's.
    // Select our index before sending, without reinstalling a key per point.
    let manager = room.e2ee_manager();
    let Some(provider) = manager.key_provider() else {
        return;
    };
    let local = room.local_participant();
    let index = i32::from(key.index);
    #[cfg(not(target_arch = "wasm32"))]
    let current = provider.get_latest_key_index() == index;
    // The browser's library keeps one per participant.
    #[cfg(target_arch = "wasm32")]
    let current = provider.selected(&local.identity()) == index;
    if !manager.is_dc_encryption_enabled()
        || (!current && !provider.set_key(&local.identity(), index, key.bytes.to_vec()))
    {
        return;
    }
    let data = DataPacket {
        reliable: !matches!(packet.mark, Mark::Laser(..)),
        payload: serde_json::to_vec(&packet).expect("serializable mark"),
        topic: Some(TOPIC.into()),
        destination_identities: to,
    };
    let _ = super::time::timeout(super::SECOND, local.publish_data(data)).await;
}
