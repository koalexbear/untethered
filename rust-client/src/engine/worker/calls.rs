//! A call's signaling across the worker boundary. WebRTC exists only on the
//! page, so the call runs there; its Matrix requests go to the engine in the
//! worker ([`serve`]) and call keys, roster changes and declines come back
//! ([`PageSignal`], the page's [`CallSignal`]).
use super::super::{calls::SdkSignal, rt};
use async_channel::{Receiver, Sender};
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{cell::RefCell, collections::BTreeSet};
use untethered_iced::rtc_membership::{CallSignal, CallUpdate, Delayed, Identity, StateSignal};

type Result<T> = std::result::Result<T, &'static str>;
const GONE: &str = "Lost the Matrix call connection.";

/// The page to the worker, about one call.
#[derive(Serialize, Deserialize)]
pub enum Ask {
    /// The call's first message.
    Open {
        room: String,
    },
    Request {
        id: u64,
        request: Request,
    },
    /// Nobody waits for the request in progress any more.
    Cancel,
    Close,
}
#[derive(Serialize, Deserialize)]
pub enum Request {
    SetState {
        room: String,
        kind: String,
        key: String,
        content: Value,
        delay_ms: Option<u32>,
    },
    UpdateDelayed {
        delay_id: String,
        action: Delayed,
    },
    Identity,
    RoomState {
        room: String,
        refetch: bool,
    },
    SendEvent {
        room: String,
        kind: String,
        content: Value,
    },
    SendToDevice {
        kind: String,
        content: Value,
        targets: Vec<(String, String)>,
    },
    OpenidToken,
    RtcTransports,
    Start,
    Stop,
}
/// The worker to the page.
#[derive(Serialize, Deserialize)]
pub enum Tell {
    Answer {
        id: u64,
        answer: std::result::Result<Value, String>,
    },
    Updates(Vec<CallUpdate>),
    /// The call's signaling can't go on.
    Ended(String),
}

/// The worker's side: answer one call's requests until it closes.
pub(in crate::engine) async fn serve(
    client: Option<Client>,
    asks: Receiver<Ask>,
    tell: impl Fn(Tell),
) {
    let Ok(Ask::Open { room }) = asks.recv().await else {
        return;
    };
    let signal = client
        .ok_or("Sign in before calling.")
        .and_then(|client| SdkSignal::new(client, &room));
    let mut signal = match signal {
        Ok(signal) => signal,
        Err(why) => return tell(Tell::Ended(why.into())),
    };
    let mut next = None;
    loop {
        let ask = match next.take() {
            Some(ask) => ask,
            None => tokio::select! {
                ask = asks.recv() => match ask {
                    Ok(ask) => ask,
                    Err(_) => return,
                },
                updates = signal.next(&room) => {
                    match updates {
                        Ok(updates) if updates.is_empty() => {}
                        Ok(updates) => tell(Tell::Updates(updates)),
                        Err(why) => return tell(Tell::Ended(why.into())),
                    }
                    continue;
                }
            },
        };
        match ask {
            Ask::Request { id, request } => {
                // The page asks one thing at a time: word from it meanwhile
                // means it gave up on this.
                let answer = tokio::select! {
                    answer = answer(&mut signal, request) => answer,
                    ask = asks.recv() => match ask {
                        Ok(ask) => {
                            next = Some(ask);
                            continue;
                        }
                        Err(_) => return,
                    },
                };
                // What arrived alongside is there by the time it's answered.
                let updates = signal.ready();
                if !updates.is_empty() {
                    tell(Tell::Updates(updates));
                }
                tell(Tell::Answer { id, answer });
            }
            Ask::Close => return,
            Ask::Cancel | Ask::Open { .. } => {}
        }
    }
}

async fn answer(signal: &mut SdkSignal, request: Request) -> std::result::Result<Value, String> {
    fn value(v: impl Serialize) -> std::result::Result<Value, String> {
        serde_json::to_value(v).map_err(|_| GONE.to_owned())
    }
    match request {
        Request::SetState {
            room,
            kind,
            key,
            content,
            delay_ms: None,
        } => value(signal.set_state(&room, &kind, &key, content).await?),
        Request::SetState {
            room,
            kind,
            key,
            content,
            delay_ms: Some(delay),
        } => value(
            signal
                .set_delayed_state(&room, &kind, &key, content, delay)
                .await?,
        ),
        Request::UpdateDelayed { delay_id, action } => {
            value(signal.update_delayed(&delay_id, action).await?)
        }
        Request::Identity => value(signal.identity().await?),
        Request::RoomState { room, refetch } => value(signal.room_state(&room, refetch).await?),
        Request::SendEvent {
            room,
            kind,
            content,
        } => value(signal.send_event(&room, &kind, content).await?),
        Request::SendToDevice {
            kind,
            content,
            targets,
        } => value(signal.send_to_device(&kind, content, &targets).await?),
        Request::OpenidToken => value(signal.openid_token().await?),
        Request::RtcTransports => value(signal.rtc_transports().await?),
        Request::Start => value(signal.start().await?),
        Request::Stop => {
            signal.stop().await;
            Ok(Value::Null)
        }
    }
}

/// The engine's sentences are fixed ones, which the page's copy of the code
/// can't see are: each is kept once.
fn fixed(why: String) -> &'static str {
    thread_local!(static SAID: RefCell<BTreeSet<&'static str>> = RefCell::default());
    SAID.with_borrow_mut(|said| match said.get(why.as_str()) {
        Some(kept) => kept,
        None => {
            let kept: &'static str = Box::leak(why.into_boxed_str());
            said.insert(kept);
            kept
        }
    })
}

/// The page's side of a call's signaling.
pub(super) struct PageSignal {
    ask: Box<dyn Fn(Ask)>,
    told: Receiver<Tell>,
    updates: Vec<CallUpdate>,
    ended: Option<&'static str>,
    next: u64,
}
impl Drop for PageSignal {
    fn drop(&mut self) {
        (self.ask)(Ask::Close);
    }
}
/// Tells the worker when the call stops waiting for an answer.
struct Waiting<'a>(Option<&'a dyn Fn(Ask)>);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if let Some(ask) = self.0 {
            ask(Ask::Cancel);
        }
    }
}
impl PageSignal {
    /// `ask` posts to the worker; what it says about this call arrives in
    /// the returned channel.
    pub(super) fn open(room: &str, ask: impl Fn(Ask) + 'static) -> (Self, Sender<Tell>) {
        let (tell, told) = async_channel::unbounded();
        ask(Ask::Open { room: room.into() });
        let signal = Self {
            ask: Box::new(ask),
            told,
            updates: Vec::new(),
            ended: None,
            next: 0,
        };
        (signal, tell)
    }
    fn take(&mut self, told: Tell) -> Option<(u64, std::result::Result<Value, String>)> {
        match told {
            Tell::Answer { id, answer } => return Some((id, answer)),
            Tell::Updates(updates) => self.updates.extend(updates),
            Tell::Ended(why) => self.ended = Some(fixed(why)),
        }
        None
    }
    async fn request(&mut self, request: Request) -> std::result::Result<Value, String> {
        self.next += 1;
        let id = self.next;
        (self.ask)(Ask::Request { id, request });
        let told = self.told.clone();
        loop {
            if let Some(why) = self.ended {
                return Err(why.into());
            }
            let received = {
                let mut waiting = Waiting(Some(&*self.ask));
                let received = told.recv().await;
                waiting.0 = None;
                received
            };
            // An answer that crossed with our giving up isn't this one's.
            match received.map(|told| self.take(told)) {
                Ok(Some((answered, answer))) if answered == id => return answer,
                Ok(_) => {}
                Err(_) => return Err(GONE.into()),
            }
        }
    }
    async fn ask<T: for<'de> Deserialize<'de>>(&mut self, request: Request) -> Result<T> {
        let answer = self.request(request).await.map_err(fixed)?;
        serde_json::from_value(answer).map_err(|_| GONE)
    }
    async fn say<T: for<'de> Deserialize<'de>>(
        &mut self,
        request: Request,
    ) -> std::result::Result<T, String> {
        serde_json::from_value(self.request(request).await?).map_err(|_| GONE.into())
    }
}
impl StateSignal for PageSignal {
    async fn set_state(
        &mut self,
        room: &str,
        kind: &str,
        key: &str,
        content: Value,
    ) -> std::result::Result<String, String> {
        self.say(Request::SetState {
            room: room.into(),
            kind: kind.into(),
            key: key.into(),
            content,
            delay_ms: None,
        })
        .await
    }
    async fn set_delayed_state(
        &mut self,
        room: &str,
        kind: &str,
        key: &str,
        content: Value,
        delay_ms: u32,
    ) -> std::result::Result<String, String> {
        self.say(Request::SetState {
            room: room.into(),
            kind: kind.into(),
            key: key.into(),
            content,
            delay_ms: Some(delay_ms),
        })
        .await
    }
    async fn update_delayed(
        &mut self,
        delay_id: &str,
        action: Delayed,
    ) -> std::result::Result<(), String> {
        self.say(Request::UpdateDelayed {
            delay_id: delay_id.into(),
            action,
        })
        .await
    }
}
impl CallSignal for PageSignal {
    async fn identity(&mut self) -> Result<Identity> {
        self.ask(Request::Identity).await
    }
    async fn room_state(&mut self, room: &str, refetch: bool) -> Result<Vec<Value>> {
        let room = room.into();
        self.ask(Request::RoomState { room, refetch }).await
    }
    async fn send_event(&mut self, room: &str, kind: &str, content: Value) -> Result<String> {
        self.ask(Request::SendEvent {
            room: room.into(),
            kind: kind.into(),
            content,
        })
        .await
    }
    async fn send_to_device(
        &mut self,
        kind: &str,
        content: Value,
        targets: &[(String, String)],
    ) -> Result<()> {
        self.ask(Request::SendToDevice {
            kind: kind.into(),
            content,
            targets: targets.to_vec(),
        })
        .await
    }
    async fn openid_token(&mut self) -> Result<Value> {
        self.ask(Request::OpenidToken).await
    }
    async fn rtc_transports(&mut self) -> Result<Vec<Value>> {
        self.ask(Request::RtcTransports).await
    }
    async fn next(&mut self, _room: &str) -> Result<Vec<CallUpdate>> {
        let ready = self.ready();
        if !ready.is_empty() {
            return Ok(ready);
        }
        if let Some(why) = self.ended {
            return Err(why);
        }
        let told = self.told.recv().await.map_err(|_| GONE)?;
        self.take(told);
        Ok(std::mem::take(&mut self.updates))
    }
    fn ready(&mut self) -> Vec<CallUpdate> {
        while let Ok(told) = self.told.try_recv() {
            self.take(told);
        }
        std::mem::take(&mut self.updates)
    }
    async fn start(&mut self) -> Result<()> {
        self.ask(Request::Start).await
    }
    async fn stop(&mut self) {
        // The page may be going away with the worker already gone.
        let _ = rt::timeout(
            std::time::Duration::from_secs(4),
            self.request(Request::Stop),
        )
        .await;
    }
}
