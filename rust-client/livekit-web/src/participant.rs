use crate::{
    js,
    options::TrackPublishOptions,
    room::{RoomError, RoomResult},
    track::{LocalTrack, LocalTrackPublication, RemoteTrackPublication, TrackSid},
};
use std::{collections::HashMap, fmt};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParticipantIdentity(pub String);
impl ParticipantIdentity {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl From<String> for ParticipantIdentity {
    fn from(identity: String) -> Self {
        Self(identity)
    }
}
impl fmt::Display for ParticipantIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a participant left; what calls don't tell apart is `Other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisconnectReason {
    Unknown,
    /// They hung up.
    ClientInitiated,
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct DataPacket {
    pub payload: Vec<u8>,
    pub topic: Option<String>,
    pub reliable: bool,
    /// Everyone, if empty.
    pub destination_identities: Vec<ParticipantIdentity>,
}

#[derive(Clone)]
pub struct RemoteParticipant {
    pub(crate) js: js::Participant,
}
impl RemoteParticipant {
    pub fn identity(&self) -> ParticipantIdentity {
        ParticipantIdentity(self.js.identity())
    }
    pub fn is_speaking(&self) -> bool {
        self.js.speaking()
    }
    pub fn disconnect_reason(&self) -> DisconnectReason {
        match js::why_left(&self.js) {
            0 => DisconnectReason::Unknown,
            1 => DisconnectReason::ClientInitiated,
            _ => DisconnectReason::Other,
        }
    }
    pub fn track_publications(&self) -> HashMap<TrackSid, RemoteTrackPublication> {
        js::publications(&self.js)
            .into_iter()
            .map(|js| RemoteTrackPublication { js })
            .map(|p| (p.sid(), p))
            .collect()
    }
}

pub struct LocalParticipant {
    pub(crate) link: js::Link,
}
impl LocalParticipant {
    pub fn identity(&self) -> ParticipantIdentity {
        ParticipantIdentity(self.link.room().local().identity())
    }
    pub fn track_publications(&self) -> HashMap<TrackSid, LocalTrackPublication> {
        js::publications(&self.link.room().local())
            .into_iter()
            .map(|js| LocalTrackPublication { js })
            .map(|p| (p.sid(), p))
            .collect()
    }
    pub async fn publish_track(
        &self,
        track: LocalTrack,
        options: TrackPublishOptions,
    ) -> RoomResult<LocalTrackPublication> {
        let (kind, name, media, muted) = match &track {
            LocalTrack::Audio(t) => ("audio", &t.name, t.source.media(), t.muted.get()),
            LocalTrack::Video(t) => ("video", &t.name, t.source.media(), false),
        };
        let publication = self
            .link
            .publish(&media, kind, muted, &options.js(name))
            .await
            .map_err(|_| RoomError)?;
        let publication = LocalTrackPublication {
            js: wasm_bindgen::JsCast::unchecked_into(publication),
        };
        if let LocalTrack::Video(t) = &track {
            t.source.published(publication.clone());
        }
        Ok(publication)
    }
    pub async fn unpublish_track(&self, sid: &TrackSid) -> RoomResult<()> {
        self.link
            .unpublish(sid.as_str())
            .await
            .map(drop)
            .map_err(|_| RoomError)
    }
    pub async fn publish_data(&self, data: DataPacket) -> RoomResult<()> {
        let to = data
            .destination_identities
            .into_iter()
            .map(|i| i.0)
            .collect();
        let payload = js_sys::Uint8Array::from(data.payload.as_slice());
        self.link
            .send(payload, data.reliable, data.topic, to)
            .await
            .map(drop)
            .map_err(|_| RoomError)
    }
}
