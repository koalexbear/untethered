//! Ephemeral marks on one published screen track. Coordinates span the video
//! image, independently of either participant's window size or letterboxing.
use super::Previews;
use livekit::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(super) const TOPIC: &str = "io.untethered.screen.annotations.v1";
const MAX_MARKS: usize = 1024;
pub(crate) const GRID: u32 = 48;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    #[default]
    Watch,
    Click,
    Heatmap,
    Laser,
    Pen,
}
impl Mode {
    pub(crate) fn accepts(self, mark: Mark) -> bool {
        matches!(
            (self, mark),
            (Self::Click | Self::Heatmap, Mark::Click(_))
                | (Self::Laser, Mark::Laser(..))
                | (Self::Pen, Mark::Pen(..))
        )
    }
}

pub(crate) type Position = [u16; 2];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mark {
    Click(Position),
    Laser(Position, Position),
    Pen(Position, Position),
}
impl Mark {
    pub(crate) fn lifetime(self) -> Duration {
        Duration::from_millis(match self {
            Self::Click(_) => 1400,
            Self::Laser(..) => 1800,
            Self::Pen(..) => 30_000,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Packet {
    pub track: String,
    pub mark: Mark,
}

#[derive(Clone, Copy)]
pub(crate) struct Timed {
    pub at: Instant,
    pub mark: Mark,
    pub color: u8,
}

#[derive(Default)]
pub(crate) struct Marks {
    pub recent: VecDeque<Timed>,
    /// Click counts since we started watching, across all contributing peers.
    pub heat: BTreeMap<(u16, u16), u32>,
}
impl Marks {
    pub(crate) fn expire(&mut self, now: Instant) {
        self.recent
            .retain(|m| now.saturating_duration_since(m.at) < m.mark.lifetime());
    }
    fn add(&mut self, mark: Mark, user: &str, now: Instant) {
        if let Mark::Click([x, y]) = mark {
            let cell = |v| (u32::from(v) * GRID / 65536) as u16;
            let count = self.heat.entry((cell(x), cell(y))).or_default();
            *count = count.saturating_add(1);
        }
        self.expire(now);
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
    pub(super) fn record(&self, mark: Mark, user: &str) {
        self.marks.lock().unwrap().add(mark, user, Instant::now());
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
    if to.is_empty() || at.elapsed() > Duration::from_millis(400) || !previews.can_send(&packet) {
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
    if !manager.is_dc_encryption_enabled()
        || (provider.get_latest_key_index() != index
            && !provider.set_key(&local.identity(), index, key.bytes.to_vec()))
    {
        return;
    }
    let data = DataPacket {
        reliable: !matches!(packet.mark, Mark::Laser(..)),
        payload: serde_json::to_vec(&packet).expect("serializable mark"),
        topic: Some(TOPIC.into()),
        destination_identities: to,
    };
    let _ = tokio::time::timeout(super::SECOND, local.publish_data(data)).await;
}
