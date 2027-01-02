//! Foreground encrypted DM invitations. An incoming notification never starts capture.
//!
//! A ring shows the incoming call card (view/incoming.rs) and, while the
//! window is unfocused, a desktop notification with the same answers
//! (calls plan U5). Both close when the ring ends: answered or declined here
//! or on another device, cancelled by the caller, or expired.
//!
//! A group DM rings too (calls plan C3), from whichever member starts its
//! call. Declining stops only your own ring; the call carries on for the
//! others, and you can join it later from the DM's header.
use crate::{
    App, Msg, Request,
    desktop_call::{active_member, check_dm, check_group_dm, now},
    rooms::items,
};
use async_channel::{Receiver, Sender};
use iced::Task;
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};
use tokio::time;
use untethered_iced::rtc_membership::EVENT_TYPE;

const RING: &str = "org.matrix.msc4075.rtc.notification";
const DECLINE: &str = "org.matrix.msc4310.rtc.decline";
/// How a ring is answered: from the card, the desktop notification or the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Decline,
    /// Join with the camera off, as every answer did before U5.
    Accept,
    /// Join with the camera on (video invites).
    AcceptVideo,
}
#[derive(Clone)]
pub struct Offer {
    pub video: bool,
    pub room: String,
    pub peer: String,
    /// The caller's display name in the DM's state when the ring was
    /// checked, or their name in the room list.
    pub name: String,
    pub event: String,
    member: String,
    // Bind prompt to the device and original join, including across lease renewal.
    caller_session: Option<(String, u64)>,
    pub expires: u64,
    room_mention: bool,
    /// A group DM's ring (calls plan C3): answering joins its call on the
    /// voice-room path, and `peer` is whoever started it.
    pub group: bool,
}
fn redacted(e: &Value) -> bool {
    e["unsigned"]["redacted_because"].is_object()
}
impl Offer {
    /// A ring in `room` from a Matrix event (decrypted).
    fn parse(e: &Value, room: &str, peer: &str, user: &str, at: u64) -> Option<Self> {
        let (ty, c) = (&e["type"], &e["content"]);
        if ty != RING
            || e.get("room_id").is_some_and(|r| r != room)
            || e["sender"] != peer
            || redacted(e)
            || c["notification_type"] != "ring"
            || !matches!(c["m.call.intent"].as_str(), Some("audio" | "video"))
            || c["slot_id"].as_str().is_some_and(|s| s != "m.call#ROOM")
            || c["m.relates_to"]["rel_type"] != "m.reference"
        {
            return None;
        }
        let direct = items(&c["m.mentions"]["user_ids"]).any(|u| u == user);
        if !direct && c["m.mentions"]["room"] != true {
            return None;
        }
        let server = e["origin_server_ts"].as_u64()?;
        let sent = c["sender_ts"].as_u64()?;
        let sent = if sent > server.saturating_add(20_000) {
            server
        } else {
            sent
        };
        let expires = sent.saturating_add(c["lifetime"].as_u64()?.min(90_000));
        if expires <= at || server > at.saturating_add(20_000) {
            return None;
        }
        let event_id = |v: &Value| {
            v.as_str()
                .filter(|id| id.starts_with('$') && id.len() > 1)
                .map(str::to_owned)
        };
        Some(Self {
            video: c["m.call.intent"] == "video",
            room: room.into(),
            peer: peer.into(),
            name: String::new(),
            event: event_id(&e["event_id"])?,
            member: event_id(&c["m.relates_to"]["event_id"])?,
            caller_session: None,
            expires,
            room_mention: !direct,
            group: false,
        })
    }
    pub fn matches_member(&self, e: &Value) -> bool {
        e["sender"] == self.peer
            && active_member(e)
            && (e["event_id"] == self.member
                || self.caller_session.as_ref().is_some_and(|(key, ts)| {
                    e["state_key"] == *key && e["content"]["created_ts"] == *ts
                }))
    }
    pub fn valid_state(&self, state: &[Value], user: &str) -> bool {
        let shape = if self.group {
            check_group_dm(state, user).is_ok()
                && self.peer != user
                && state.iter().any(|e| {
                    e["type"] == "m.room.member"
                        && e["state_key"] == self.peer
                        && e["content"]["membership"] == "join"
                })
        } else {
            check_dm(state, user, &self.peer).is_ok()
        };
        if self.expires <= now()
            || !shape
            || !state.iter().any(|e| self.matches_member(e))
            || state
                .iter()
                .any(|e| e["sender"] == user && active_member(e))
        {
            return false;
        }
        if !self.room_mention {
            return true;
        }
        // In room v12 and later creator power is implicit, not a `users` entry.
        if let Some(create) = state.iter().find(|e| e["type"] == "m.room.create")
            && create["content"]["room_version"]
                .as_str()
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|v| v >= 12)
            && (create["sender"] == self.peer
                || items(&create["content"]["additional_creators"]).any(|u| *u == self.peer))
        {
            return true;
        }
        let power = state
            .iter()
            .find(|e| e["type"] == "m.room.power_levels")
            .map(|e| &e["content"])
            .unwrap_or(&Value::Null);
        power["users"][&self.peer]
            .as_i64()
            .or(power["users_default"].as_i64())
            .unwrap_or(0)
            >= power["notifications"]["room"].as_i64().unwrap_or(50)
    }
}
#[derive(Default)]
pub struct Inbox {
    pub ringing: Option<(Offer, Sender<()>)>,
    pub handled: Option<(String, &'static str)>,
    playback: Option<Receiver<()>>,
    mute: Option<Sender<()>>,
    seen: BTreeMap<(String, String), u64>,
    checking: Option<Offer>,
    /// The ring a desktop notification went out for (one per ring), and
    /// what closes it while it's up.
    noticed: Option<String>,
    notice: Option<Sender<()>>,
}
impl Inbox {
    /// Quiet the ring for Do Not Disturb, or because it ended: its chime and
    /// its desktop notification. The card stays until the ring ends.
    pub(super) fn silence_chime(&mut self) {
        if let Some(mute) = self.mute.take() {
            mute.close();
        }
        self.close_notice();
    }
    fn close_notice(&mut self) {
        if let Some(notice) = self.notice.take() {
            notice.close();
        }
    }
}
/// The caller's display name in the room's state events, if it has one.
fn state_name<'a>(state: &'a Value, peer: &str) -> Option<&'a str> {
    items(state)
        .find(|e| e["type"] == "m.room.member" && e["state_key"] == peer)
        .and_then(|e| e["content"]["displayname"].as_str())
        .map(str::trim)
        .filter(|n| !n.is_empty())
}
impl App {
    pub(super) fn clear_ring(&mut self) {
        if let Some((_, stop)) = self.inbox.ringing.take() {
            stop.close();
        }
        self.inbox.playback = None;
        self.inbox.silence_chime();
        self.inbox.checking = None;
        self.inbox.handled = None;
        self.inbox.noticed = None;
    }
    /// Check a new ring against the room's current call state before
    /// presenting it.
    fn check_ring(&mut self, i: Offer) {
        let room = i.room.clone();
        self.inbox.checking = Some(i.clone());
        self.command(
            |id| crate::engine::Command::CallState { id, room },
            Request::RingState(i),
        );
        if !matches!(self.pending.get(&self.seq), Some(Request::RingState(_))) {
            self.inbox.checking = None;
        }
    }
    /// A call-related room event from the engine, as a Matrix event: a ring,
    /// a decline, a redaction, or a DM's call membership or member change.
    pub(super) fn call_activity(&mut self, room: &str, e: &Value) {
        let at = now();
        self.inbox.seen.retain(|_, t| *t > at);
        let Some(r) = self.live.list.get(room).filter(|r| r.encrypted) else {
            return;
        };
        let group = r.group_dm();
        if r.dm_peer.is_none() && !group {
            return;
        }
        // A 1:1 DM's peer, or in a group DM whoever sent this (calls plan
        // C3): only they can ring. None for our own events in a group DM.
        let peer = r.dm_peer.clone().or_else(|| {
            e["sender"]
                .as_str()
                .filter(|s| *s != self.matrix_id)
                .map(str::to_owned)
        });
        let pending = self
            .inbox
            .ringing
            .as_ref()
            .map(|(i, _)| i)
            .or(self.inbox.checking.as_ref())
            .filter(|i| i.room == room)
            .cloned();
        let ty = &e["type"];
        let c = &e["content"];
        if e["sender"] == self.matrix_id && !redacted(e) {
            let mut outcome = None;
            if ty == DECLINE
                && c["m.relates_to"]["rel_type"] == "m.reference"
                && let Some(id) = c["m.relates_to"]["event_id"]
                    .as_str()
                    .filter(|s| s.starts_with('$'))
                && let Some(ts) = e["origin_server_ts"].as_u64()
                && ts.saturating_add(90_000) > at
            {
                // A second device may decrypt the decline *before* the ring.
                self.inbox
                    .seen
                    .insert((room.into(), id.into()), at + 90_000);
                if pending.as_ref().is_some_and(|i| i.event == id) {
                    outcome = Some("Call declined on another device.");
                }
            } else if pending.is_some() && active_member(e) {
                outcome = Some("Call answered on another device.");
            }
            if let Some(outcome) = outcome {
                self.clear_ring();
                self.inbox.handled = Some((room.into(), outcome));
                return;
            }
        }
        if let Some(i) = &pending
            && ((ty == EVENT_TYPE
                && e["sender"] == i.peer
                && i.caller_session
                    .as_ref()
                    .map_or(!active_member(e), |(key, _)| e["state_key"] == *key)
                && !i.matches_member(e))
                || (ty == "m.room.member" && e["state_key"] == i.peer && c["membership"] != "join")
                || (ty == "m.room.redaction"
                    && [c.get("redacts"), e.get("redacts")]
                        .into_iter()
                        .flatten()
                        .any(|id| *id == i.event || *id == i.member)))
        {
            self.clear_ring();
        }
        let Some(peer) = peer else {
            return;
        };
        if self.call.is_some()
            || !self.verified
            || self.closing
            || e["sender"] != peer
            || self.blocked.contains(&peer)
        {
            return;
        }
        let Some(id) = e["event_id"].as_str() else {
            return;
        };
        let key = (room.to_owned(), id.to_owned());
        if self.inbox.seen.contains_key(&key)
            || self.inbox.ringing.is_some()
            || self.inbox.checking.is_some()
        {
            return;
        }
        if let Some(mut i) = Offer::parse(e, room, &peer, &self.matrix_id, at) {
            i.group = group;
            self.inbox.seen.insert(key, i.expires);
            self.check_ring(i);
        }
    }
    pub(super) fn present_ring(&mut self, mut i: Offer, state: &Value) {
        if self.inbox.checking.as_ref().map(|p| &p.event) != Some(&i.event) {
            return;
        }
        self.inbox.checking = None;
        if !self.verified
            || self.closing
            || self.call.is_some()
            || !self.live.list.get(&i.room).is_some_and(|r| {
                r.encrypted
                    && if i.group {
                        r.group_dm()
                    } else {
                        r.dm_peer.as_ref() == Some(&i.peer)
                    }
            })
            || !state
                .as_array()
                .is_some_and(|s| i.valid_state(s, &self.matrix_id))
        {
            return;
        }
        let listed = self.live.list.get(&i.room).map(|r| r.display(&i.peer));
        let name = state_name(state, &i.peer).or(listed).unwrap_or(&i.peer);
        i.name = name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(64)
            .collect::<String>()
            .trim()
            .into();
        if let Some(e) = items(state).find(|e| i.matches_member(e)) {
            i.caller_session = e["state_key"]
                .as_str()
                .zip(
                    e["content"]["created_ts"]
                        .as_u64()
                        .or(e["origin_server_ts"].as_u64()),
                )
                .map(|(k, t)| (k.to_owned(), t));
        }
        let (stop, recv) = async_channel::bounded::<()>(1);
        self.inbox.playback = Some(recv);
        self.inbox.handled = None;
        self.inbox.ringing = Some((i, stop));
    }
    /// What a ring needs after any update: its ringtone once it's
    /// presented, and its desktop notification once the window is unfocused.
    pub(super) fn ring_tasks(&mut self) -> Task<Msg> {
        Task::batch([self.start_ringtone(), self.ring_notice()])
    }
    /// Whether a ring stays silent: Do Not Disturb, on the platforms whose
    /// client has notifications (Windows doesn't yet).
    fn ring_quietly(&self) -> bool {
        #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
        return self.quiet_alerts();
        #[cfg(not(any(target_os = "linux", target_arch = "wasm32")))]
        false
    }
    /// Once per ring while the window is unfocused: flash it in the taskbar,
    /// or open it when it's closed to the tray.
    #[cfg(windows)]
    fn ring_notice(&mut self) -> Task<Msg> {
        let Some((i, _)) = &self.inbox.ringing else {
            return Task::none();
        };
        if self.focused
            || self.ring_quietly()
            || self.closing
            || self.inbox.noticed.as_ref() == Some(&i.event)
        {
            return Task::none();
        }
        self.inbox.noticed = Some(i.event.clone());
        match self.main_window_id() {
            Some(window) => iced::window::request_user_attention(
                window,
                Some(iced::window::UserAttention::Critical),
            ),
            None => self.show_window(None),
        }
    }
    /// One notification per ring while the tab is in the background, if this
    /// browser may show them.
    #[cfg(target_arch = "wasm32")]
    fn ring_notice(&mut self) -> Task<Msg> {
        let Some((offer, _)) = &self.inbox.ringing else {
            return Task::none();
        };
        if self.reading_focused()
            || self.quiet_alerts()
            || !self.desktop_notifications()
            || self.closing
            || self.inbox.noticed.as_ref() == Some(&offer.event)
        {
            return Task::none();
        }
        let group = self.live.list.get(&offer.room).filter(|_| offer.group);
        let caller = match group {
            Some(group) => format!("{} · {}", offer.name, group.name),
            None => offer.name.clone(),
        };
        let (close, closed) = async_channel::bounded(1);
        crate::notifications::browser::call_notice(&self.matrix_id, offer, &caller, closed);
        let event = offer.event.clone();
        self.inbox.close_notice();
        self.inbox.noticed = Some(event);
        self.inbox.notice = Some(close);
        Task::none()
    }
    /// One desktop notification per ring, sent when the window is
    /// unfocused (or closed to the tray), never under Do Not Disturb or
    /// with this device's desktop notifications off (settings.rs).
    #[cfg(target_os = "linux")]
    fn ring_notice(&mut self) -> Task<Msg> {
        let Some((i, _)) = &self.inbox.ringing else {
            return Task::none();
        };
        if self.focused
            || self.quiet_alerts()
            || !self.desktop_notifications()
            || self.closing
            || self.inbox.noticed.as_ref() == Some(&i.event)
        {
            return Task::none();
        }
        // A group DM's ring names the group after its caller (calls plan C3).
        let group = self
            .live
            .list
            .get(&i.room)
            .filter(|_| i.group)
            .map(|r| r.name.as_str());
        let (id, notice) = (
            i.event.clone(),
            crate::notifications::CallNotice {
                caller: match group {
                    Some(group) => format!("{} · {group}", i.name),
                    None => i.name.clone(),
                },
                video: i.video,
            },
        );
        let (close, closed) = async_channel::bounded(1);
        self.inbox.close_notice();
        self.inbox.noticed = Some(id.clone());
        self.inbox.notice = Some(close);
        Task::perform(
            crate::notifications::call_notice(notice, closed),
            move |(a, token)| Msg::RingNotice(id.clone(), a, token),
        )
    }
    /// What happened to a ring's desktop notification.
    #[cfg(target_os = "linux")]
    pub(super) fn ring_notice_action(
        &mut self,
        id: &str,
        action: crate::notifications::CallAction,
        token: Option<String>,
    ) -> Task<Msg> {
        use crate::notifications::CallAction;
        match action {
            CallAction::Answer(answer) => {
                let room = self
                    .inbox
                    .ringing
                    .as_ref()
                    .filter(|(i, _)| i.event == id)
                    .map(|(i, _)| i.room.clone());
                if let Some(room) = room
                    && answer != Answer::Decline
                {
                    let open = self.open_notice_room(room);
                    self.decide_ring(id, answer);
                    return Task::batch([open, self.raise_from_notice(token)]);
                }
                self.decide_ring(id, answer);
            }
            CallAction::Open => {
                if let Some((offer, _)) = &self.inbox.ringing
                    && offer.event == id
                {
                    let open = self.open_notice_room(offer.room.clone());
                    return Task::batch([open, self.raise_from_notice(token)]);
                }
            }
            CallAction::Failed => self.alerts.delivery_failed = true,
            CallAction::Closed => {}
        }
        Task::none()
    }
    pub(super) fn start_ringtone(&mut self) -> Task<Msg> {
        let quiet = self.ring_quietly();
        let (Some((i, _)), Some(recv)) = (&self.inbox.ringing, self.inbox.playback.take()) else {
            return Task::none();
        };
        let id = i.event.clone();
        let duration = Duration::from_millis(i.expires.saturating_sub(now()));
        let (mute, muted) = async_channel::bounded(1);
        if quiet {
            mute.close();
        } else {
            self.inbox.mute = Some(mute);
        }
        Task::perform(ringtone(duration, recv, muted), move |()| {
            Msg::RingExpired(id.clone())
        })
    }
    pub(super) fn decide_ring(&mut self, id: &str, answer: Answer) {
        if !self
            .inbox
            .ringing
            .as_ref()
            .is_some_and(|(i, _)| i.event == id)
        {
            return;
        }
        let (i, stop) = self.inbox.ringing.take().unwrap();
        stop.close();
        self.inbox.close_notice();
        if i.expires <= now() || self.call.is_some() || !self.verified || self.closing {
            return;
        }
        if answer != Answer::Decline {
            let room = i.room.clone();
            let target = if i.group {
                crate::desktop_call::Target::Group {
                    video: i.video,
                    incoming: Some(i),
                }
            } else {
                crate::desktop_call::Target::Dm {
                    video: i.video,
                    peer: i.peer.clone(),
                    incoming: Some(i),
                }
            };
            self.start_voice(room, target);
            if answer == Answer::AcceptVideo {
                self.accept_video();
            }
        } else {
            let (room, ring) = (i.room.clone(), i.event.clone());
            self.command(
                |id| crate::engine::Command::DeclineRing { id, room, ring },
                Request::DeclineSent,
            );
        }
    }
}
impl App {
    /// Accept with video: the answered call publishes the camera from the
    /// start, as the call panel's Camera button would.
    fn accept_video(&mut self) {
        use crate::desktop_call::VideoInput::Camera;
        let Some(call) = self.call.as_mut().filter(|c| !c.cancel.is_closed()) else {
            return;
        };
        let slot = Camera as usize;
        call.audio
            .send_modify(|m| m.video[slot] = Some(uuid::Uuid::new_v4()));
        call.video_status[slot].label = Camera.starting().into();
    }
}
async fn ringtone(duration: Duration, stop: Receiver<()>, muted: Receiver<()>) {
    // Soft two-tone chime, followed by silence.
    static CHIME: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
        (0..32000)
            .flat_map(|n| {
                let i = n % 6400;
                let t = i as f32 / 16000.;
                let envelope = if n < 12800 && i < 4500 {
                    (i.min(4500 - i) as f32 / 250.).min(1.)
                } else {
                    0.
                };
                (((t * std::f32::consts::TAU * 620.)
                    .sin()
                    .mul_add(2400., (t * std::f32::consts::TAU * 440.).sin() * 1600.)
                    * envelope) as i16)
                    .to_le_bytes()
            })
            .collect()
    });
    // Pick once per incoming call, then loop the same 16 kHz mono PCM.
    let cycle: &[u8] = if std::env::var_os("UNTETHERED_QA_STANDARD_RINGTONE").is_none()
        && getrandom::u64().is_ok_and(|roll| roll < u64::MAX / 10)
    {
        include_bytes!("../assets/german-ringtone.s16le")
    } else {
        &CHIME
    };
    let sound = loop_sound(cycle);
    let timeout = time::sleep(duration);
    tokio::pin!(timeout);
    // Drop the sound future (and its pacat process) as soon as DND starts,
    // independently of the invite's accept/decline controls and expiry timer.
    let playback = async {
        tokio::select! {biased;_=muted.recv()=>(),_=sound=>()}
    };
    tokio::select! {biased;_=stop.recv()=>(),_= &mut timeout=>(),_=playback=>{
        tokio::select!{_=stop.recv()=>(),_=timeout=>()}
    }}
}
/// Play 16 kHz mono sound over and over, until this is dropped or the
/// speaker fails.
#[cfg(target_os = "linux")]
async fn loop_sound(cycle: &[u8]) {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;
    let Ok(mut player) = tokio::process::Command::new("pacat")
        .args([
            "--playback",
            "--raw",
            "--format=s16le",
            "--rate=16000",
            "--channels=1",
            "--latency-msec=50",
            "--client-name=Untethered",
            "--stream-name=Incoming call",
        ])
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    let Some(mut input) = player.stdin.take() else {
        return;
    };
    while input.write_all(cycle).await.is_ok() {}
}
#[cfg(target_arch = "wasm32")]
use crate::desktop_call::loop_sound;
#[cfg(windows)]
async fn loop_sound(cycle: &[u8]) {
    use crate::player::convert::{Resampler, pcm16};
    let samples: Vec<i16> = Resampler::new(16_000, crate::sounds::RATE, 1)
        .process(&pcm16(cycle))
        .into_iter()
        .map(|s| (s * 32767.) as i16)
        .collect();
    crate::desktop_call::wasapi::loop_sound(&samples).await;
}
