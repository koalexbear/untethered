//! Receive connections for members who publish on a different LiveKit service.
//! Only the primary room publishes. Each distinct service gets one subscriber,
//! shared by its members, and goes away with its last membership.
use super::*;
use futures_util::{future, stream, stream::BoxStream};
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
        tokio::spawn(async move {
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
    Ended,
}

#[derive(Default)]
pub(super) struct Subscribers {
    streams: StreamMap<Url, BoxStream<'static, Update>>,
    rooms: BTreeMap<Url, Subscriber>,
    retry: BTreeMap<Url, Instant>,
}

impl Subscribers {
    pub(super) fn rooms(&self) -> impl Iterator<Item = (&Url, &Room)> {
        self.rooms.iter().map(|(url, sub)| (url, sub.0.as_ref()))
    }

    pub(super) fn room(&self, url: &Url) -> Option<&Room> {
        self.rooms.get(url).map(|sub| sub.0.as_ref())
    }

    pub(super) fn failed(&self) -> bool {
        !self.retry.is_empty()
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
                && self.retry.get(url).is_none_or(|t| *t <= Instant::now())
        }) else {
            return;
        };
        let Some(discovery) = discovery(&user, s) else {
            return;
        };
        let Ok(Ok(openid)) = time::timeout(SECOND * 3, w.signal.openid_token()).await else {
            self.retry.insert(url, Instant::now() + SECOND * 8);
            return;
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
                .ok()?
                .error_for_status()
                .ok()?
                .json()
                .await
                .ok()?;
            if !crate::rooms::items(&well_known["org.matrix.msc4143.rtc_foci"]).any(|f| {
                f["type"] == "livekit"
                    && f["livekit_service_url"]
                        .as_str()
                        .and_then(|v| Url::parse(v).ok())
                        .is_some_and(|v| same(&v, &service))
            }) {
                return None;
            }
            let (sfu, token) = credentials(&http, &service, "get_token", body, local)
                .await
                .ok()?;
            time::timeout(SECOND * 12, Room::connect(&sfu, &token, options))
                .await
                .ok()?
                .ok()
        };
        let events = stream::once(connect)
            .flat_map(|connected| -> BoxStream<'static, Update> {
                match connected {
                    Some((room, rx)) => stream::iter([Update::Ready(Subscriber(Arc::new(room)))])
                        .chain(UnboundedReceiverStream::new(rx).map(Update::Event))
                        .boxed(),
                    None => stream::empty().boxed(),
                }
            })
            .chain(stream::iter([Update::Ended]));
        self.streams.insert(url, events.boxed());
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
            Update::Ended | Update::Event(RoomEvent::Disconnected { .. }) => {
                self.streams.remove(&url);
                self.rooms.remove(&url);
                self.retry.insert(url.clone(), Instant::now() + SECOND * 8);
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
