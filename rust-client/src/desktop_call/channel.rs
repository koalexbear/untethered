//! The room-wide voice slot is entered explicitly, even by its first member.
//! Its lifetime is local: a remote unpublish/leave stops only that peer's audio.
//!
//! A group DM's call (calls plan C3) runs here too. Starting one rings the
//! DM's other members with a MatrixRTC ring notification that mentions the
//! room, as Element Web's does: until the first of them joins, the call says
//! "Ringing", and it ends when the ring runs out or everyone it rang
//! declined. After that it's a voice room's call.
use super::roster::{self, Deafened, Roster};
use super::rt::AbortHandle;
use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, PartialEq)]
struct Recipient {
    focus: Url,
    user: String,
    device: String,
    member: String,
    created: u64,
}
type Recipients = BTreeMap<String, Recipient>;

/// A group DM's call: whom starting it rings (nobody when it joins a
/// running call), and whether it's a video call.
pub(super) struct GroupDm {
    pub ring: Vec<String>,
    pub video: bool,
}

/// The ring a group DM's call sent, while nobody has answered it.
struct Ringing {
    event: String,
    targets: BTreeSet<String>,
    until: Instant,
}
impl Ringing {
    /// Ring `targets` for the call `m` joined.
    async fn send<S: CallSignal>(
        w: &mut Wire<'_, S>,
        m: &Membership,
        dm: &GroupDm,
        events: &Sender<Value>,
    ) -> Result<Self> {
        let until = Instant::now() + RING_LIFETIME;
        // Element Web's ring for a call in a DM, whatever its size: the room
        // mentioned (a power-level check on the receiving end, as for any
        // room mention), and no user IDs.
        let content = json!({
            "slot_id":SLOT_ID,"notification_type":"ring","m.mentions":{"user_ids":[],"room":true},
            "m.relates_to":{"rel_type":"m.reference","event_id":m.event_id},
            "m.call.intent":if dm.video {"video"} else {"audio"},"sender_ts":now(),
            "lifetime":RING_LIFETIME.as_millis() as u64,"msc4354_sticky_key":SLOT_ID});
        let event = w.signal.send_event(w.room, RING, content).await?;
        status(events, w.room, "Ringing").await;
        Ok(Self {
            event,
            targets: dm.ring.iter().cloned().collect(),
            until,
        })
    }
    /// Everyone it rang declined it.
    fn declined<S>(&self, w: &Wire<'_, S>) -> bool {
        self.targets.iter().all(|t| {
            w.declines
                .iter()
                .any(|(who, ring)| who == t && *ring == self.event)
        })
    }
}

/// The room check a call runs on each roster change and rejoin.
type Check = fn(&[Value], &str) -> Result<()>;

pub(super) fn check_room(state: &[Value], user: &str) -> Result<()> {
    let has = |kind: &str| {
        state
            .iter()
            .find(|e| e["type"] == kind && e["state_key"] == "")
    };
    if !has("m.room.create").is_some_and(|e| {
        e["content"].is_object()
            && (e["content"].get("type").is_none()
                || e["content"]["type"] == crate::rooms::VOICE_ROOM)
    }) || !has("m.room.encryption")
        .is_some_and(|e| e["content"]["algorithm"] == "m.megolm.v1.aes-sha2")
        || !state.iter().any(|e| {
            e["type"] == "m.room.member"
                && e["state_key"] == user
                && e["content"]["membership"] == "join"
        })
    {
        return Err("Join an encrypted text or voice channel before connecting.");
    }
    Ok(())
}

fn roster(state: &[Value], local: &str, allow_loopback: bool) -> Recipients {
    let joined: BTreeSet<_> = state
        .iter()
        .filter(|e| e["type"] == "m.room.member" && e["content"]["membership"] == "join")
        .filter_map(|e| e["state_key"].as_str())
        .collect();
    state
        .iter()
        .filter(|e| active_member(e))
        .filter_map(|e| {
            let user = e["sender"].as_str()?;
            let c = &e["content"];
            let device = c["device_id"].as_str()?;
            let identity = format!("{user}:{device}");
            // A room member can write state with arbitrary content. Do not use
            // another user's claimed identity or expand a to-device wildcard.
            if identity == local
                || !joined.contains(user)
                || device.is_empty()
                || device == "*"
                || e["state_key"] != format!("_{user}_{device}_m.call")
            {
                return None;
            }
            let member = c["membershipID"].as_str().unwrap_or(&identity).to_owned();
            Some((
                identity,
                Recipient {
                    focus: remote_focus::service(e)
                        .filter(|url| allowed(url, "https", "http", allow_loopback))?,
                    user: user.into(),
                    device: device.into(),
                    member,
                    created: created(e)?,
                },
            ))
        })
        .collect()
}

struct GroupKeys {
    provider: KeyProvider,
    local: String,
    outbound: SenderKey,
    members: Recipients,
    ready: BTreeSet<String>,
    /// The members may not have the current outbound key yet.
    unsent: bool,
}
impl GroupKeys {
    /// A fresh provider with a fresh key at `index`. A rejoin starts past the
    /// previous index, so a key never reuses one the peers may still hold.
    fn new(session: &Session, index: u8) -> Result<Self> {
        let local = session.identity();
        let outbound = SenderKey::fresh(index)?;
        let provider = rtc_keys::provider();
        if !provider.set_key(&local.clone().into(), index.into(), outbound.bytes.to_vec()) {
            return Err("Cannot install voice room key.");
        }
        recovery::trace_key(index);
        Ok(Self {
            provider,
            local,
            outbound,
            members: Recipients::new(),
            ready: BTreeSet::new(),
            unsent: false,
        })
    }
    /// The other members' users, by LiveKit identity.
    fn users(&self) -> BTreeMap<String, String> {
        let user = |(id, m): (&String, &Recipient)| (id.clone(), m.user.clone());
        self.members.iter().map(user).collect()
    }
    fn next_index(&self) -> u8 {
        (self.outbound.index + 1) % 255
    }
    /// LiveKit encrypts data packets under the key index the provider was
    /// last given, which may be a peer's index. Give it ours again, so a
    /// packet goes out under our current key, which every member holds.
    fn seal_with_ours(&self) {
        self.provider.set_key(
            &self.local.clone().into(),
            self.outbound.index.into(),
            self.outbound.bytes.to_vec(),
        );
    }
    async fn reconcile<S: CallSignal>(
        &mut self,
        w: &mut Wire<'_, S>,
        s: &Session,
        next: Recipients,
        lk: &Room,
        mic: &LocalTrackPublication,
    ) -> Result<()> {
        if next == self.members {
            return Ok(());
        }
        self.ready
            .retain(|id| next.contains_key(id) && next.get(id) == self.members.get(id));
        // Fresh, independent key for each roster change, including departures.
        // Select it on the existing publication *before* distributing it: do
        // not publish new frames for a departed device with the old key.
        let key = SenderKey::fresh(self.next_index())?;
        let local = lk.local_participant().identity();
        let cryptors = lk.e2ee_manager().frame_cryptors();
        if !cryptors.contains_key(&(local.clone(), mic.sid()))
            || !self
                .provider
                .set_key(&local, key.index.into(), key.bytes.to_vec())
        {
            return Err("Cannot rotate voice room key.");
        }
        select_key(lk, key.index)?;
        recovery::trace_key(key.index);
        self.outbound = key;
        self.members = next;
        self.unsent = true;
        self.flush(w, s).await;
        Ok(())
    }
    /// Send the current key to every member. A failure (offline, or a device
    /// whose keys are unknown yet) is retried on the next heartbeat.
    async fn flush<S: CallSignal>(&mut self, w: &mut Wire<'_, S>, s: &Session) {
        if !self.unsent {
            return;
        }
        let targets: Vec<(String, String)> = self
            .members
            .values()
            .filter(|p| !p.device.is_empty() && p.device != "*")
            .map(|p| (p.user.clone(), p.device.clone()))
            .collect();
        if targets.is_empty() {
            self.unsent = false;
            return;
        }
        let content = self.outbound.content(w.room, &self.local, &s.device);
        self.unsent = !matches!(
            time::timeout(SECOND * 5, w.signal.send_to_device(KEY, content, &targets)).await,
            Ok(Ok(()))
        );
    }
    fn receive<S>(&mut self, w: &mut Wire<'_, S>) -> Result<()> {
        let mut early = Vec::new();
        for (received, e) in w.keys.drain(..) {
            let c = &e.content;
            let user = e.sender.as_str();
            let Some(device) = c["member"]["claimed_device_id"].as_str() else {
                continue;
            };
            let id = format!("{user}:{device}");
            let member = c.get("member_id").unwrap_or(&c["member"]["id"]).as_str();
            let Some(peer) = self
                .members
                .get(&id)
                .filter(|p| Some(p.member.as_str()) == member)
            else {
                // Olm can deliver the new session's key while room state still
                // describes the device's previous session. Wire bounds this
                // queue; keep the key through a call recovery interval.
                if member.is_some() && received.elapsed() < RECOVERY_LIMIT {
                    early.push((received, e))
                }
                continue;
            };
            if peer.user != user || peer.device != device {
                continue;
            }
            if let Some((index, bytes)) = rtc_keys::receive(c, device, &peer.member)? {
                if !self.provider.set_key(&id.clone().into(), index, bytes) {
                    return Err("Cannot install participant key.");
                }
                self.ready.insert(id);
            }
        }
        w.keys = early;
        Ok(())
    }
}

#[derive(Default)]
struct Subscriptions {
    jobs: JoinSet<Result<()>>,
    tracks: HashMap<TrackSid, AbortHandle>,
    /// Which video flows, and at which layer.
    viewer: room_video::Viewer,
}
impl Subscriptions {
    /// Stop all playback, as the SFU connection drops.
    fn stop(&mut self) {
        self.jobs.abort_all();
        self.tracks.clear();
        self.viewer.clear();
    }
    /// The track behind `sid` was (re)subscribed: play the current one.
    fn forget(&mut self, sid: &TrackSid) {
        if let Some(job) = self.tracks.remove(sid) {
            job.abort();
        }
        self.viewer.forget(sid);
    }
    /// Subscribe to what each admitted device publishes, and say what each
    /// participant is doing. `hidden` are the users whose camera we turned
    /// off (Disable Video in their menu); a screen share and its sound come
    /// only from those we watch (Watch Stream).
    #[allow(clippy::too_many_arguments)]
    fn sync<'a>(
        &mut self,
        rooms: impl Iterator<Item = (&'a Url, &'a Room)>,
        keys: &GroupKeys,
        mixer: &Mixer,
        notices: &DeviceNotices,
        previews: &Previews,
        sight: &room_video::Sight,
        hidden: &BTreeSet<String>,
        watching: &Watching,
        deafened: &Deafened,
    ) -> Result<(Roster, IncomingAudio)> {
        let mut live = BTreeSet::new();
        let mut devices = Vec::new();
        let mut incoming = IncomingAudio::new();
        for (focus, id, p) in rooms.flat_map(|(focus, lk)| {
            lk.remote_participants()
                .into_iter()
                .map(move |(id, p)| (focus, id, p))
        }) {
            // Speaker notifications may be deltas. Use each device's current
            // flag, and attribute only admitted, encrypted microphone tracks.
            let active = p.is_speaking();
            let member = keys
                .members
                .get(&id.0)
                .filter(|m| remote_focus::same(&m.focus, focus));
            let mut speaking = false;
            let mut microphone = "No microphone published";
            for (sid, publication) in p.track_publications() {
                let shown = match publication.source() {
                    TrackSource::Camera => member.is_none_or(|m| !hidden.contains(&m.user)),
                    TrackSource::Screenshare | TrackSource::ScreenshareAudio => {
                        member.is_some_and(|m| watching.watches(&m.user))
                    }
                    _ => true,
                };
                let wanted = member.is_some()
                    && shown
                    && keys.ready.contains(&id.0)
                    && matches!(
                        (publication.kind(), publication.source()),
                        (
                            TrackKind::Audio,
                            TrackSource::Microphone | TrackSource::ScreenshareAudio
                        ) | (
                            TrackKind::Video,
                            TrackSource::Screenshare | TrackSource::Camera
                        )
                    );
                if wanted && publication.encryption_type() != EncryptionType::Gcm {
                    return Err("Unencrypted voice room track.");
                }
                if publication.is_desired() != wanted {
                    publication.set_subscribed(wanted);
                }
                if publication.source() == TrackSource::Microphone
                    && publication.kind() == TrackKind::Audio
                {
                    microphone = if publication.is_muted() {
                        "Microphone muted"
                    } else if !keys.ready.contains(&id.0) {
                        "Waiting for encryption key"
                    } else if publication.track().is_none() {
                        "Waiting for microphone subscription"
                    } else {
                        "Microphone track subscribed"
                    };
                }
                if wanted && let Some(track) = publication.track() {
                    if active
                        && publication.source() == TrackSource::Microphone
                        && !publication.is_muted()
                    {
                        speaking = true;
                    }
                    if publication.kind() == TrackKind::Video {
                        self.viewer.ask(&publication, sight);
                    }
                    live.insert(sid.clone());
                    self.tracks.entry(sid).or_insert_with(|| match track {
                        RemoteTrack::Audio(track) => self.jobs.spawn(mixer.play(
                            track,
                            publication.source().into(),
                            Some(keys.members[&id.0].user.clone()),
                        )),
                        RemoteTrack::Video(track) => self.jobs.spawn(room_video::display(
                            track,
                            keys.members[&id.0].user.clone(),
                            if publication.source() == TrackSource::Camera {
                                VideoInput::Camera
                            } else {
                                VideoInput::Window
                            },
                            previews.clone(),
                            notices.events.clone(),
                        )),
                    });
                }
            }
            // Mute, camera and screen are known for every member's device,
            // admitted or not yet: the SFU says, not the media.
            if let Some(m) = member {
                incoming.insert((m.user.clone(), m.device.clone()), microphone);
                devices.push((m.user.clone(), roster::device(&p, speaking, deafened)));
            }
        }
        self.tracks.retain(|sid, job| {
            if live.contains(sid) {
                true
            } else {
                job.abort();
                false
            }
        });
        self.viewer.retain(|sid| live.contains(sid));
        for m in keys.members.values() {
            incoming
                .entry((m.user.clone(), m.device.clone()))
                .or_insert("Waiting for device on its call server");
        }
        Ok((roster::merge(devices), incoming))
    }
}

/// The voice room's lifetime: one LiveKit session after another, rejoining
/// whenever one is lost, until the user leaves.
/// `dm` is a group DM's call (calls plan C3); otherwise it's a voice
/// room's.
#[allow(clippy::too_many_arguments)]
pub(super) async fn joined<S: CallSignal>(
    w: &mut Wire<'_, S>,
    s: &mut Session,
    m: &mut Membership,
    events: &Sender<Value>,
    media: &mut Media,
    mode: watch::Receiver<AudioMode>,
    views: GroupViews,
    dm: Option<GroupDm>,
) -> Result<&'static str> {
    let check: Check = if dm.is_some() {
        check_group_dm
    } else {
        check_room
    };
    let video = dm.as_ref().is_some_and(|d| d.video);
    let mut ringing = match &dm {
        Some(d) if !d.ring.is_empty() => Some(Ringing::send(w, m, d, events).await?),
        _ => None,
    };
    let mut keys = GroupKeys::new(s, 0)?;
    let mut lease = LeaseWatch::new();
    let mut rejoin: Option<Rejoin> = None;
    loop {
        if let Some(r) = &mut rejoin {
            r.wait(w)
                .await
                .map_err(|_| "Could not reconnect to the voice room.")?;
            let user = s.user.clone();
            let step = r
                .attempt(w, s, m, &mut lease, video, |state| check(state, &user))
                .await?;
            if let Step::Ready { fresh } = step {
                recovery::trace(format_args!("RTC call rejoined fresh={fresh}"));
            }
            match step {
                Step::Retry => continue,
                // Peers see a new member, rotate, and send us their keys.
                // Our ring was for the membership we lost: it rings no more.
                Step::Ready { fresh: true } => {
                    keys = GroupKeys::new(s, keys.next_index())?;
                    ringing = None;
                }
                Step::Ready { fresh: false } => (),
            }
        }
        let muted = mode.borrow().mic_off();
        let link = match publish_mic(s, &keys.provider, &mut media.live, false, muted).await {
            Ok(link) => link,
            Err(why) if rejoin.is_none() => return Err(why),
            Err(_) => {
                close(&mut media.live).await;
                continue;
            }
        };
        let rejoined = rejoin.take().is_some();
        let round = Round {
            check,
            ringing: &mut ringing,
            rejoined,
        };
        let lost = live(
            w, s, m, events, link, &mut keys, &mut lease, &mode, &views, round,
        )
        .await?;
        recovery::trace(format_args!("RTC call lost={lost:?}"));
        views.incoming_audio.send_replace(IncomingAudio::new());
        close(&mut media.live).await;
        if views.roster.send_if_modified(|shown| {
            let changed = !shown.is_empty();
            shown.clear();
            changed
        }) {
            let _ = events.send(json!({"command":"voice_redraw"})).await;
        }
        status(events, w.room, "Reconnecting…").await;
        rejoin = Some(Rejoin::new(lost));
    }
}

/// What one LiveKit session of a call runs with besides its media.
struct Round<'a> {
    check: Check,
    /// A group DM call's ring, until someone answers it.
    ringing: &'a mut Option<Ringing>,
    rejoined: bool,
}

/// One LiveKit session of a voice room. It rides out the SDK's own
/// reconnects and ends when the room or our membership is lost.
#[allow(clippy::too_many_arguments)]
async fn live<S: CallSignal>(
    w: &mut Wire<'_, S>,
    s: &Session,
    m: &mut Membership,
    events: &Sender<Value>,
    link: (
        &Room,
        tokio::sync::mpsc::UnboundedReceiver<RoomEvent>,
        MicSource,
        LocalTrackPublication,
    ),
    keys: &mut GroupKeys,
    lease: &mut LeaseWatch,
    mode: &watch::Receiver<AudioMode>,
    views: &GroupViews,
    round: Round<'_>,
) -> Result<Lost> {
    let Round {
        check,
        ringing,
        rejoined,
    } = round;
    let (lk, mut rtc, src, mut mic) = link;
    let mut mode = mode.clone();
    // A rejoin's key is not at the cryptor's default index.
    select_key(lk, keys.outbound.index)?;
    // The members may have rotated while we were away; they need ours too.
    keys.unsent |= rejoined;
    let notices = DeviceNotices {
        events: events.clone(),
        room: w.room.to_owned(),
    };
    let devices = mode.clone();
    // Keep capture paced by the audio device while membership and key RPCs
    // are in flight. Dropping the task set releases its pacat child; every
    // peer plays through the one mixer output.
    let io = audio::platform();
    let mixer = Mixer::start(io.clone(), mode.clone(), notices.clone());
    // Your own Speaking state comes from the gate, not the SFU's levels.
    let voice = Voice::new(views.level.clone());
    mixer.far_end(voice.reference());
    let mut talking = voice.talking();
    let capture = |mic: &LocalTrackPublication| {
        controlled_capture(
            io.clone(),
            src.clone(),
            mic.clone(),
            devices.clone(),
            notices.clone(),
            voice.clone(),
        )
    };
    let mut input = JoinSet::new();
    input.spawn(capture(&mic));
    let mut subscriptions = Subscriptions::default();
    let mut subscribers = remote_focus::Subscribers::default();
    let mut share = room_video::Publisher::new(VideoInput::Window);
    let mut sound = share_audio::Publisher::default();
    let mut camera = room_video::Publisher::new(VideoInput::Camera);
    share.local_preview = Some(views.previews.clone());
    camera.local_preview = Some(views.previews.clone());
    let mut heartbeat = time::interval(SECOND * 4);
    heartbeat.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
    // What the window shows: hidden video pauses, each tile gets its layer.
    let mut sight = views.previews.watch();
    let trace_video = room_video::trace_video_enabled();
    let mut video_stats = time::interval(SECOND);
    // Ping and packet loss for the panel (calls plan C4).
    let mut stats = super::connection::Sampler::new(&views.connection, &s.sfu);
    let mut label = String::new();
    // Between the SDK's Reconnecting and Reconnected.
    let mut online = true;
    // Deafen, which only Untethered peers tell one another (roster.rs):
    // theirs as they last said, and ours as we last said it. Peers start
    // out taking nobody for deafened. A packet can miss a peer (one that
    // hasn't seen our membership or our newest key yet), so we say it
    // again with every heartbeat while deafened, and with the next two
    // after a change.
    let mut deafened = Deafened::default();
    let (mut told, mut repeats, mut due) = (false, 0u8, false);
    w.roster_dirty = true;
    loop {
        if lease.lost() {
            return Ok(Lost::Lease);
        }
        // Roster changes and keys can arrive alongside request answers.
        w.absorb();
        if online && std::mem::take(&mut w.roster_dirty) {
            // Offline, the next heartbeat asks again.
            if let Ok(Ok(state)) = time::timeout(SECOND * 5, w.state(false)).await {
                check(&state, &s.user)?;
                if !recovery::ours(&state, &s.user, &m.event_id) {
                    return Ok(Lost::Lease);
                }
                keys.reconcile(w, s, roster(&state, &keys.local, s.local), lk, &mic)
                    .await?;
                let wanted = keys
                    .members
                    .values()
                    .map(|m| (m.focus.clone(), m.user.clone()))
                    .collect();
                subscribers.reconcile(w, s, &keys.provider, wanted).await;
                // Someone joined: the ring is answered.
                if !keys.members.is_empty() {
                    *ringing = None;
                }
                let next = match ringing {
                    Some(_) => "Ringing".to_owned(),
                    None if let Some(why) = subscribers.failure() => {
                        format!("In voice · {why}; retrying…")
                    }
                    None if keys.members.values().any(|m| {
                        !remote_focus::same(&m.focus, &s.focus)
                            && subscribers.room(&m.focus).is_none()
                    }) =>
                    {
                        "In voice · Connecting to another call server…".into()
                    }
                    None => format!("In voice · {} connected", keys.members.len() + 1),
                };
                if label != next {
                    status(events, w.room, &next).await;
                    label = next;
                }
            }
        }
        if let Some(r) = ringing.as_ref() {
            if r.declined(w) {
                return Err("Call declined.");
            }
            if Instant::now() >= r.until {
                status(events, w.room, "No answer.").await;
                return Err("No answer.");
            }
        }
        let ring_ends = ringing.as_ref().map(|r| r.until);
        keys.receive(w)?;
        let mut people = Roster::new();
        let mut incoming = IncomingAudio::new();
        if online {
            let shown = sight.borrow_and_update().clone();
            let (hidden, watching) = {
                let m = mode.borrow();
                (m.cameras_off().clone(), m.watching.clone())
            };
            deafened.retain(|id| keys.members.contains_key(id));
            (people, incoming) = subscriptions.sync(
                std::iter::once((&s.focus, lk)).chain(subscribers.rooms()),
                keys,
                &mixer,
                &notices,
                &views.previews,
                &shown,
                &hidden,
                &watching,
                &deafened,
            )?;
            if *talking.borrow_and_update() && !mic.is_muted() && !mode.borrow().mic_off() {
                people.entry(s.user.clone()).or_default().speaking = true;
            }
            let deaf = mode.borrow().deafened;
            if deaf != told {
                (told, repeats, due) = (deaf, 2, true);
            }
            if due {
                keys.seal_with_ours();
                let packet = roster::state_packet(told, vec![]);
                let sent = time::timeout(SECOND, lk.local_participant().publish_data(packet)).await;
                due = !matches!(sent, Ok(Ok(())));
            }
        }
        let audio_changed = views.incoming_audio.send_if_modified(|shown| {
            if *shown == incoming {
                return false;
            }
            *shown = incoming;
            true
        });
        if views.roster.send_if_modified(|shown| {
            if *shown == people {
                return false;
            }
            *shown = people;
            true
        }) || audio_changed
        {
            let _ = events.send(json!({"command":"voice_redraw"})).await;
        }
        if online {
            // Publishing waits for the SDK's reconnect; do it once it is back.
            let (requests, source) = {
                let m = mode.borrow_and_update();
                (m.video, room_video::Source::of(&m))
            };
            share
                .select(requests[VideoInput::Window as usize], lk, source.clone())
                .await?;
            camera
                .select(requests[VideoInput::Camera as usize], lk, source)
                .await?;
            sound
                .sync(
                    share.live_capture(),
                    lk,
                    keys.outbound.index,
                    &mode,
                    events,
                    w.room,
                )
                .await?;
        }
        tokio::select! {
            changed=mode.changed()=>{changed.map_err(|_|ENDED)?;}
            Ok(mark)=views.annotation_rx.recv()=>if online {
                let recipients = keys.members.keys().cloned().map(Into::into).collect();
                annotations::publish(&views.previews, lk, &keys.outbound, mark, recipients).await;
            },
            _=views.game.woken(),if online=>{
                data::play(&views.game, lk, &keys.outbound, &keys.users()).await;
            }
            update=share.next()=>share.update(update,lk,keys.outbound.index,events,w.room,&mode).await?,
            ended=sound.ended()=>sound.finish(ended,lk,events,w.room).await?,
            update=camera.next()=>camera.update(update,lk,keys.outbound.index,events,w.room,&mode).await?,
            r=input.join_next()=>return Err(r.and_then(|j|j.ok()).and_then(|v|v.err()).unwrap_or("Microphone stream ended.")),
            job=subscriptions.jobs.join_next(),if !subscriptions.jobs.is_empty()=>match job {
                Some(Ok(result))=>result?,
                Some(Err(e)) if e.is_cancelled()=>(),
                _=>return Err("Voice room playback failed."),
            },
            frame=w.pump()=>{frame?;}
            changed=sight.changed()=>{changed.map_err(|_|ENDED)?;}
            _=talking.changed()=>(),
            _=subscriptions.viewer.settled()=>if online {
                subscriptions.viewer.repeat(lk);
                for (_, room) in subscribers.rooms() { subscriptions.viewer.repeat(room); }
            } else {subscriptions.viewer.clear()},
            // Notice the end of our lease as it happens, not at the next tick.
            _=time::sleep_until(lease.deadline())=>(),
            _=time::sleep_until(ring_ends.unwrap_or_else(Instant::now)),if ring_ends.is_some()=>(),
            _=stats.due()=>stats.sample(lk,online,events).await,
            _=video_stats.tick(),if trace_video && online=>{
                #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
                room_video::trace_video_stats(lk).await;
            }
            _=heartbeat.tick()=>{
                lease.keep(w, m).await;
                if online {
                    keys.flush(w, s).await;
                    if views.game.tick(lk.local_participant().identity().as_str(), &keys.users()) {
                        let _ = events.send(json!({"command":"voice_redraw"})).await;
                    }
                }
                w.roster_dirty=true;
                if told || repeats>0 {
                    repeats=repeats.saturating_sub(1);
                    due=true;
                }
            }
            (origin,e)=async {
                tokio::select! {
                    event=rtc.recv()=>(s.focus.clone(),event),
                    remote=subscribers.next()=>remote,
                }
            }=>match e {
                Some(RoomEvent::TrackSubscribed{publication,..})=>subscriptions.forget(&publication.sid()),
                Some(RoomEvent::DataReceived{payload,topic,participant:Some(p),..})=>{
                    if let Some(member) = keys.members.get(p.identity().as_str())
                        .filter(|m| remote_focus::same(&m.focus,&origin)) {
                        if topic.as_deref()==Some(roster::STATE_TOPIC) {
                            deafened.receive(p.identity().as_str(),&payload);
                        } else if online && topic.as_deref()==Some(annotations::TOPIC)
                            && annotations::receive(&views.previews, &member.user, &payload) {
                            let _ = events.try_send(json!({"command":"voice_redraw"}));
                        } else if online && topic.as_deref()==Some(colour_game::TOPIC)
                            && views.game.receive(p.identity().as_str(), &member.user, &payload) {
                            let _ = events.send(json!({"command":"voice_redraw"})).await;
                        }
                    }
                }
                // A receive connection reconnects independently of our microphone.
                _ if origin != s.focus => (),
                Some(RoomEvent::Reconnecting)=>{
                    // Keep the room, keys, membership and microphone; only
                    // playback stops until the SDK is back.
                    online=false;
                    subscriptions.stop();
                    label.clear();
                    due=true;
                    status(events,w.room,"Reconnecting…").await;
                }
                Some(RoomEvent::Reconnected)=>{
                    online=true;
                    if let Some(current)=recovery::local_mic(lk) && current.sid()!=mic.sid() {
                        mic=current;
                        input.shutdown().await;
                        input.spawn(capture(&mic));
                    }
                    // A restart republished our tracks with cryptors at index 0.
                    if select_key(lk,keys.outbound.index).is_err() {return Ok(Lost::Media);}
                    keys.unsent=true;
                    w.roster_dirty=true;
                    heartbeat.reset_immediately();
                }
                Some(RoomEvent::LocalTrackRepublished{previous_sid,publication,..})=>{
                    if previous_sid==mic.sid() {
                        mic=publication.clone();
                        input.shutdown().await;
                        input.spawn(capture(&mic));
                    }
                    share.rebind(&previous_sid,&publication);
                    camera.rebind(&previous_sid,&publication);
                    sound.rebind(&previous_sid,&publication);
                    if select_one(lk,&publication,keys.outbound.index).is_err() {return Ok(Lost::Media);}
                }
                // A newcomer hears that we're deafened from us, not from the SFU.
                Some(RoomEvent::ParticipantConnected(p))=>if online && told {
                    keys.seal_with_ours();
                    let packet=roster::state_packet(true,vec![p.identity()]);
                    let _=time::timeout(SECOND,lk.local_participant().publish_data(packet)).await;
                }
                Some(RoomEvent::Disconnected{..})|None=>return Ok(Lost::Media),
                // Remote joins, subscriptions and leaves are reconciled independently.
                _=>(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_rejoined_devices_key_can_arrive_before_its_new_membership() {
        let user = "@speaker:remote.example";
        let identity = format!("{user}:D");
        let key = SenderKey::fresh(1).unwrap();
        let mut keys = GroupKeys {
            provider: rtc_keys::provider(),
            local: "@listener:x:L".into(),
            outbound: SenderKey::fresh(0).unwrap(),
            ready: BTreeSet::new(),
            unsent: false,
            members: BTreeMap::from([(
                identity.clone(),
                Recipient {
                    user: user.into(),
                    device: "D".into(),
                    member: "old".into(),
                    created: 1,
                    focus: Url::parse("https://rtc.example").unwrap(),
                },
            )]),
        };
        let mut w = Wire {
            signal: (),
            room: "!room",
            dm_peer: None,
            roster_dirty: false,
            declines: VecDeque::new(),
            keys: vec![(
                Instant::now() - SECOND * 12,
                CallKey {
                    sender: user.into(),
                    content: key.content("!room", "new", "D"),
                },
            )],
        };
        keys.receive(&mut w).unwrap();
        assert!(keys.ready.is_empty());
        assert_eq!(w.keys.len(), 1);
        keys.members.get_mut(&identity).unwrap().member = "new".into();
        keys.receive(&mut w).unwrap();
        assert!(keys.ready.contains(&identity));
        assert!(w.keys.is_empty());
    }
    #[test]
    fn a_group_ring_counts_as_declined_once_everyone_it_rang_declined_it() {
        let ring = Ringing {
            event: "$ring".into(),
            targets: ["@b:x", "@c:x"].map(String::from).into(),
            until: Instant::now(),
        };
        let mut w = Wire {
            signal: (),
            room: "!group",
            dm_peer: None,
            keys: vec![],
            roster_dirty: false,
            declines: VecDeque::new(),
        };
        assert!(!ring.declined(&w));
        w.declines.push_back(("@b:x".into(), "$ring".into()));
        // Bruno declined, and Clara declined an older ring: still ringing.
        w.declines.push_back(("@c:x".into(), "$older".into()));
        assert!(!ring.declined(&w));
        w.declines.push_back(("@c:x".into(), "$ring".into()));
        assert!(ring.declined(&w));
    }
    #[test]
    fn keys_only_go_to_joined_users_active_devices_in_this_slot() {
        let focus = Url::parse("https://rtc.example/").unwrap();
        let user = "@other:example";
        let joined =
            json!({"type":"m.room.member","state_key":user,"content":{"membership":"join"}});
        let device = |d: &str| {
            json!({"type":EVENT_TYPE,"sender":user,"origin_server_ts":now(),
            "state_key":format!("_{user}_{d}_m.call"),"content":{"application":"m.call","scope":"m.room",
            "call_id":"","device_id":d,"expires":60000,"foci_preferred":[{"type":"livekit","livekit_service_url":focus.as_str()}]}})
        };
        let mut expired = device("E");
        expired["origin_server_ts"] = 1.into();
        let mut wrong_slot = device("W");
        wrong_slot["content"]["call_id"] = "another".into();
        let mut spoofed = device("S");
        spoofed["state_key"] = "_@someone:example_S_m.call".into();
        let mut unjoined = device("X");
        unjoined["sender"] = "@left:example".into();
        unjoined["state_key"] = "_@left:example_X_m.call".into();
        let mut other_sfu = device("F");
        other_sfu["content"]["foci_preferred"][0]["livekit_service_url"] =
            "https://elsewhere.example/".into();
        let state = vec![
            joined,
            device("A"),
            device("B"),
            device("*"),
            expired,
            wrong_slot,
            spoofed,
            unjoined,
            other_sfu,
        ];
        let recipients = roster(&state, "@me:example:D", false);
        assert_eq!(recipients.len(), 3);
        let key = SenderKey::fresh(0).unwrap();
        let cmd = key.to_devices(
            "!room",
            "@me:example:D",
            "D",
            recipients
                .values()
                .map(|p| (p.user.as_str(), p.device.as_str())),
        );
        assert_eq!(cmd["encrypted"], true);
        assert_eq!(cmd["messages"].as_object().unwrap().len(), 1);
        assert_eq!(
            cmd["messages"][user]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(["A", "B", "F"])
        );
    }
}
