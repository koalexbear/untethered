use crate::{
    e2ee::{E2eeManager, E2eeOptions, key_provider::KeyProvider},
    js,
    participant::{LocalParticipant, ParticipantIdentity, RemoteParticipant},
    stats::{self, RtcStats},
    track::{LocalTrackPublication, RemoteTrack, RemoteTrackPublication, TrackSid},
};
use std::{collections::HashMap, fmt, sync::Arc};
use tokio::sync::mpsc;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};

/// Something LiveKit couldn't do. The browser's own words stay out: they can
/// carry addresses.
#[derive(Clone, Copy, Debug)]
pub struct RoomError;
impl fmt::Display for RoomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LiveKit request failed")
    }
}
impl std::error::Error for RoomError {}
pub type RoomResult<T> = Result<T, RoomError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connected,
    Reconnecting,
}

#[derive(Clone, Default)]
#[non_exhaustive]
pub struct RoomOptions {
    pub auto_subscribe: bool,
    pub dynacast: bool,
    pub encryption: Option<E2eeOptions>,
}

pub enum RoomEvent {
    TrackSubscribed {
        track: RemoteTrack,
        publication: RemoteTrackPublication,
        participant: RemoteParticipant,
    },
    ParticipantConnected(RemoteParticipant),
    ParticipantDisconnected(RemoteParticipant),
    DataReceived {
        payload: Arc<Vec<u8>>,
        topic: Option<String>,
        participant: Option<RemoteParticipant>,
    },
    Reconnecting,
    Reconnected,
    /// A full reconnect published one of our tracks again.
    LocalTrackRepublished {
        publication: LocalTrackPublication,
        previous_sid: TrackSid,
    },
    Disconnected {},
    /// Anything else that changes what the room says about itself.
    Changed,
}
impl RoomEvent {
    fn read(what: &str, a: JsValue, b: JsValue, c: JsValue) -> Option<Self> {
        let participant = |js: JsValue| RemoteParticipant {
            js: js.unchecked_into(),
        };
        Some(match what {
            "subscribed" => {
                let publication = RemoteTrackPublication {
                    js: a.unchecked_into(),
                };
                Self::TrackSubscribed {
                    track: publication.track()?,
                    publication,
                    participant: participant(b),
                }
            }
            "joined" => Self::ParticipantConnected(participant(a)),
            "left" => Self::ParticipantDisconnected(participant(a)),
            "data" => Self::DataReceived {
                payload: Arc::new(a.dyn_into::<js_sys::Uint8Array>().ok()?.to_vec()),
                topic: c.as_string(),
                participant: (!b.is_undefined()).then(|| participant(b)),
            },
            "reconnecting" => Self::Reconnecting,
            "reconnected" => Self::Reconnected,
            "republished" => Self::LocalTrackRepublished {
                publication: LocalTrackPublication {
                    js: a.unchecked_into(),
                },
                previous_sid: TrackSid(b.as_string()?),
            },
            "disconnected" => Self::Disconnected {},
            _ => Self::Changed,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct SessionStats {
    pub publisher_stats: Vec<RtcStats>,
    pub subscriber_stats: Vec<RtcStats>,
}

type Tell = Closure<dyn FnMut(String, JsValue, JsValue, JsValue)>;

/// A connection to an SFU. Dropping it leaves.
pub struct Room {
    link: js::Link,
    e2ee: E2eeManager,
    // The library calls it for as long as the room lives.
    _tell: Tell,
}
impl Drop for Room {
    fn drop(&mut self) {
        let link = self.link.clone();
        link.hush();
        wasm_bindgen_futures::spawn_local(async move {
            let _ = link.close().await;
        });
    }
}

/// Stops a connection nobody waits for any more.
struct Pending(Option<js_sys::Object>);
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(pending) = &self.0 {
            js::give_up(pending);
        }
    }
}

impl Room {
    pub async fn connect(
        url: &str,
        token: &str,
        options: RoomOptions,
    ) -> RoomResult<(Self, mpsc::UnboundedReceiver<RoomEvent>)> {
        // A room without encryption isn't something a call makes.
        let keys: KeyProvider = options.encryption.ok_or(RoomError)?.key_provider;
        let (events, received) = mpsc::unbounded_channel();
        let tell = Tell::new(move |what: String, a, b, c| {
            if let Some(event) = RoomEvent::read(&what, a, b, c) {
                let _ = events.send(event);
            }
        });
        let pending = js_sys::Object::new();
        let mut guard = Pending(Some(pending.clone()));
        let link = js::connect(
            url,
            token,
            &keys.js,
            options.auto_subscribe,
            options.dynacast,
            &pending,
            tell.as_ref().unchecked_ref(),
        )
        .await;
        guard.0 = None;
        let link: js::Link = link.map_err(|_| RoomError)?.unchecked_into();
        let room = Self {
            e2ee: E2eeManager {
                link: link.clone(),
                keys: Some(keys),
            },
            link,
            _tell: tell,
        };
        Ok((room, received))
    }
    pub async fn close(&self) -> RoomResult<()> {
        self.link.close().await.map(drop).map_err(|_| RoomError)
    }
    pub fn connection_state(&self) -> ConnectionState {
        match self.link.room().state().as_str() {
            "connected" => ConnectionState::Connected,
            "disconnected" => ConnectionState::Disconnected,
            _ => ConnectionState::Reconnecting,
        }
    }
    pub fn local_participant(&self) -> LocalParticipant {
        LocalParticipant {
            link: self.link.clone(),
        }
    }
    pub fn remote_participants(&self) -> HashMap<ParticipantIdentity, RemoteParticipant> {
        js::others(&self.link)
            .into_iter()
            .map(|js| RemoteParticipant { js })
            .map(|p| (p.identity(), p))
            .collect()
    }
    pub fn e2ee_manager(&self) -> &E2eeManager {
        &self.e2ee
    }
    pub async fn get_stats(&self) -> RoomResult<SessionStats> {
        let json = self.link.stats().await.map_err(|_| RoomError)?;
        let [publisher_stats, subscriber_stats] = json
            .as_string()
            .and_then(|json| stats::read(&json))
            .ok_or(RoomError)?;
        Ok(SessionStats {
            publisher_stats,
            subscriber_stats,
        })
    }
}
