//! Receive connections for members who publish on a different LiveKit service.
//! Only the primary room publishes. Each distinct service gets one subscriber,
//! shared by its members, and goes away with its last membership.
use super::{
    rt::{BoxStream, boxed},
    *,
};
use futures_util::{future, stream};
use std::collections::BTreeMap;
use tokio_stream::{StreamMap, wrappers::UnboundedReceiverStream};

pub(super) fn service(member: &Value) -> Option<Url> {
    let mut url = focus(&member["content"]["foci_preferred"])?;
    if url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Some(url)
}

pub(super) fn same(a: &Url, b: &Url) -> bool {
    a.as_str().trim_end_matches('/') == b.as_str().trim_end_matches('/')
}

/// A connected room must close even if the outer call future is cancelled.
struct Subscriber(Arc<Room>);
impl Drop for Subscriber {
    fn drop(&mut self) {
        let room = self.0.clone();
        rt::spawn(async move {
            let _ = room.close().await;
        });
    }
}

// This adapter yields one event on the stack, never a queue of Updates.
// Boxing every track/speaker notification would only introduce allocations.
#[allow(clippy::large_enum_variant)]
enum Update {
    Ready(Subscriber),
    Event(RoomEvent),
    Ended(String),
}

#[derive(Default)]
pub(super) struct Subscribers {
    streams: StreamMap<Url, BoxStream<'static, Update>>,
    rooms: BTreeMap<Url, Subscriber>,
    retry: BTreeMap<Url, (Instant, String)>,
}

impl Subscribers {
    pub(super) fn rooms(&self) -> impl Iterator<Item = (&Url, &Room)> {
        self.rooms.iter().map(|(url, sub)| (url, sub.0.as_ref()))
    }

    pub(super) fn room(&self, url: &Url) -> Option<&Room> {
        self.rooms.get(url).map(|sub| sub.0.as_ref())
    }

    pub(super) fn failure(&self) -> Option<&str> {
        self.retry.values().next().map(|(_, why)| why.as_str())
    }

    fn retry(&mut self, url: Url, why: String) {
        self.retry.insert(url, (Instant::now() + SECOND * 8, why));
    }

    /// Drop obsolete rooms immediately and start at most one new authorization
    /// per roster refresh so a room full of new foci can't starve our lease.
    pub(super) async fn reconcile<S: CallSignal>(
        &mut self,
        w: &mut Wire<'_, S>,
        s: &Session,
        provider: &KeyProvider,
        wanted: BTreeMap<Url, String>,
    ) {
        self.rooms.retain(|url, _| wanted.contains_key(url));
        self.retry.retain(|url, _| wanted.contains_key(url));
        let stale: Vec<_> = self
            .streams
            .keys()
            .filter(|url| !wanted.contains_key(*url))
            .cloned()
            .collect();
        for url in stale {
            self.streams.remove(&url);
        }
        let Some((url, user)) = wanted.into_iter().find(|(url, _)| {
            !same(url, &s.focus)
                && !self.streams.contains_key(url)
                && self
                    .retry
                    .get(url)
                    .is_none_or(|(t, _)| *t <= Instant::now())
        }) else {
            return;
        };
        let Some(discovery) = discovery(&user, s) else {
            self.retry(url, "Invalid participant homeserver".into());
            return;
        };
        let openid = match time::timeout(SECOND * 5, w.signal.openid_token()).await {
            Ok(Ok(token)) => token,
            error => {
                self.retry(
                    url,
                    if error.is_err() {
                        "Our homeserver timed out issuing an OpenID token"
                    } else {
                        "Our homeserver did not issue an OpenID token"
                    }
                    .into(),
                );
                return;
            }
        };
        let body = json!({"room_id":w.room,"slot_id":SLOT_ID,"openid_token":openid,
            "member":{"id":s.identity(),"claimed_user_id":s.user,"claimed_device_id":s.device}});
        let service = url.clone();
        let http = s.http.clone();
        // Plain HTTP/WS is only for a wholly loopback deployment.
        let local = s.local
            && matches!(
                discovery.host_str(),
                Some("127.0.0.1" | "localhost" | "[::1]")
            );
        let options = room_options(provider, false);
        let connect = async move {
            // Room state alone must never nominate the recipient of an OpenID
            // token. Check the publishing user's homeserver advertisement first.
            let well_known: Value = http
                .get(discovery)
                .send()
                .await
                .map_err(|_| "Could not reach participant’s homeserver for call discovery")?
                .error_for_status()
                .map_err(|e| {
                    format!(
                        "Call discovery failed (HTTP {})",
                        e.status().unwrap().as_u16()
                    )
                })?
                .json()
                .await
                .map_err(|_| "Invalid call discovery response")?;
            if !crate::rooms::items(&well_known["org.matrix.msc4143.rtc_foci"]).any(|f| {
                f["type"] == "livekit"
                    && f["livekit_service_url"]
                        .as_str()
                        .and_then(|v| Url::parse(v).ok())
                        .is_some_and(|v| same(&v, &service))
            }) {
                return Err("Participant’s homeserver does not advertise this call service".into());
            }
            let (sfu, token) = credentials(&http, &service, "get_token", body, local)
                .await
                .map_err(|why| why.to_string())?;
            time::timeout(SECOND * 30, Room::connect(&sfu, &token, options))
                .await
                .map_err(|_| "Media connection to participant’s server timed out")?
                .map_err(|_| "Could not establish media connection to participant’s server".into())
        };
        let events = stream::once(connect).flat_map(|connected| -> BoxStream<'static, Update> {
            match connected {
                Ok((room, rx)) => boxed(
                    stream::iter([Update::Ready(Subscriber(Arc::new(room)))])
                        .chain(UnboundedReceiverStream::new(rx).map(Update::Event))
                        .chain(stream::iter([Update::Ended(
                            "Participant’s media connection closed".into(),
                        )])),
                ),
                Err(why) => boxed(stream::iter([Update::Ended(why)])),
            }
        });
        self.streams.insert(url, boxed(events));
    }

    /// Wake the call loop on room and track changes, including failed joins.
    pub(super) async fn next(&mut self) -> (Url, Option<RoomEvent>) {
        let Some((url, update)) = self.streams.next().await else {
            return future::pending().await;
        };
        let event = match update {
            Update::Ready(room) => {
                self.retry.remove(&url);
                self.rooms.insert(url.clone(), room);
                None
            }
            Update::Event(RoomEvent::Disconnected { .. }) | Update::Ended(_) => {
                self.streams.remove(&url);
                self.rooms.remove(&url);
                let why = match update {
                    Update::Ended(why) => why,
                    _ => "Participant’s media connection closed".into(),
                };
                self.retry(url.clone(), why);
                None
            }
            Update::Event(e) => Some(e),
        };
        (url, event)
    }
}

fn discovery(user: &str, s: &Session) -> Option<Url> {
    use matrix_sdk::ruma::UserId;
    let peer = UserId::parse(user).ok()?;
    let server = peer.server_name();
    let base = if s.user.split_once(':')?.1 == server.as_str() {
        s.homeserver.clone()
    } else {
        Url::parse(&format!("https://{server}")).ok()?
    };
    base.join("/.well-known/matrix/client").ok()
}
