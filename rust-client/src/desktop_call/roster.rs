//! What a voice room's call knows about each participant, for their row in
//! the sidebar and their tiles on the stage (calls plan U3): speaking, their
//! microphone muted, their camera on, their screen shared, and deafened.
//!
//! Mute, camera and screen come from the SFU's view of their publications,
//! so they're known only while we're in the call ourselves. Neither
//! MatrixRTC nor Element signals deafen. Untethered peers tell one another
//! in a LiveKit data packet on the topic [`STATE_TOPIC`]; see
//! `docs/calls-parity-plan.md` §U3.
use livekit::prelude::*;
use std::collections::{BTreeMap, HashMap};

/// The data packet topic Untethered uses for call state that MatrixRTC
/// doesn't carry. Its payload is a JSON object: `{"deafened": bool}`.
///
/// Not a participant attribute: those need the `canUpdateOwnMetadata`
/// grant, which lk-jwt-service leaves off by default. LiveKit encrypts data
/// packets with the call's keys, as it does the media (`seal_with_ours` in
/// channel.rs), so the SFU doesn't read it.
pub(crate) const STATE_TOPIC: &str = "io.untethered.call.state";
/// A state packet is a few bytes; ignore anything much larger.
const STATE_LIMIT: usize = 256;

/// One participant, as the call sees all their devices together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Participant {
    pub speaking: bool,
    /// No device of theirs sends an unmuted microphone (muted, or none).
    pub muted: bool,
    /// Every device of theirs says it's deafened. Only Untethered says.
    pub deafened: bool,
    pub camera: bool,
    /// Their screen share's track, which their LIVE pill focuses.
    pub screen: Option<String>,
}

/// The participants by Matrix user. Your own entry has only `speaking`:
/// the rest of your state is the window's own (mute, deafen, video).
pub type Roster = BTreeMap<String, Participant>;

/// The newest deafen state each peer device sent, by LiveKit identity.
#[derive(Default)]
pub(super) struct Deafened(HashMap<String, bool>);
impl Deafened {
    /// A state packet from `identity`, an admitted member's device.
    pub(super) fn receive(&mut self, identity: &str, payload: &[u8]) {
        if payload.len() > STATE_LIMIT {
            return;
        }
        let Ok(state) = serde_json::from_slice::<serde_json::Value>(payload) else {
            return;
        };
        if let Some(deafened) = state["deafened"].as_bool() {
            self.0.insert(identity.to_owned(), deafened);
        }
    }
    /// Forget devices that left.
    pub(super) fn retain(&mut self, present: impl Fn(&str) -> bool) {
        self.0.retain(|id, _| present(id));
    }
    fn get(&self, identity: &str) -> bool {
        self.0.get(identity).copied().unwrap_or(false)
    }
}

/// Our own state packet.
pub(super) fn state_packet(deafened: bool, to: Vec<ParticipantIdentity>) -> DataPacket {
    DataPacket {
        payload: serde_json::json!({ "deafened": deafened })
            .to_string()
            .into_bytes(),
        topic: Some(STATE_TOPIC.into()),
        reliable: true,
        destination_identities: to,
    }
}

/// What one device publishes, before merging a user's devices.
#[derive(Clone, Default)]
pub(super) struct Device {
    pub speaking: bool,
    pub mic_open: bool,
    pub deafened: bool,
    pub camera: bool,
    pub screen: Option<String>,
}

/// Merge each user's devices: speaking, camera and screen if any device
/// has them; muted and deafened only if every device is.
pub(super) fn merge(devices: impl IntoIterator<Item = (String, Device)>) -> Roster {
    let mut roster = Roster::new();
    let mut deaf: BTreeMap<String, bool> = BTreeMap::new();
    for (user, d) in devices {
        let p = roster.entry(user.clone()).or_insert(Participant {
            muted: true,
            ..Participant::default()
        });
        p.speaking |= d.speaking;
        p.muted &= !d.mic_open;
        p.camera |= d.camera;
        if p.screen.is_none() {
            p.screen = d.screen;
        }
        *deaf.entry(user).or_insert(true) &= d.deafened;
    }
    for (user, deafened) in deaf {
        if let Some(p) = roster.get_mut(&user) {
            p.deafened = deafened;
        }
    }
    roster
}

/// One remote device as the SFU shows it. `speaking` is the call's own
/// verdict (admitted, encrypted, unmuted microphone).
pub(super) fn device(p: &RemoteParticipant, speaking: bool, deafened: &Deafened) -> Device {
    let mut d = Device {
        speaking,
        deafened: deafened.get(p.identity().as_str()),
        ..Device::default()
    };
    for publication in p.track_publications().into_values() {
        let live = !publication.is_muted();
        match publication.source() {
            TrackSource::Microphone => d.mic_open |= live,
            TrackSource::Camera => d.camera |= live,
            TrackSource::Screenshare if live && d.screen.is_none() => {
                d.screen = Some(publication.sid().to_string());
            }
            _ => (),
        }
    }
    d
}

/// What a participant's menu or row asks of the call, besides their volume.
#[derive(Clone, Debug)]
pub enum Peer {
    Voice(crate::call_settings::PeerVoiceChange),
    /// Mute them for yourself only: their volume goes to 0, and unmuting
    /// gives back the one they had.
    Mute(bool),
    /// Receive their camera, or stop receiving it (Disable Video).
    Video(bool),
    /// Watch their screen share and open the stage on it: its track (their
    /// LIVE pill, Watch Stream on its tile; calls plan U4).
    Watch(String),
    /// Stop receiving their screen share and its sound.
    StopWatching,
}

impl crate::App {
    /// The running call, if `user` is someone else in it.
    fn call_with(&mut self, id: uuid::Uuid, user: &str) -> Option<&mut super::ActiveCall> {
        let me = user == self.matrix_id;
        let room = self.call.as_ref().map(|c| c.room.clone())?;
        let in_room = self
            .live
            .list
            .get(&room)
            .is_some_and(|r| r.voice_users().contains(user));
        self.call.as_mut().filter(|c| {
            c.id == id
                && !c.cancel.is_closed()
                && !me
                && if c.group {
                    in_room || c.roster.borrow().contains_key(user)
                } else {
                    c.peer.as_deref() == Some(user)
                }
        })
    }
    /// User Volume, 0–200 %, from their menu's slider.
    pub(crate) fn peer_volume(&mut self, id: uuid::Uuid, user: String, percent: u8) {
        if let Some(call) = self.call_with(id, &user) {
            // A volume set by hand is the one unmuting gives back next.
            call.unmute_to.remove(&user);
            call.audio.send_if_modified(|s| s.set_volume(user, percent));
        }
    }
    pub(crate) fn participant(
        &mut self,
        id: uuid::Uuid,
        user: String,
        action: Peer,
    ) -> iced::Task<crate::Msg> {
        let Some(call) = self.call_with(id, &user) else {
            return iced::Task::none();
        };
        match action {
            Peer::Voice(change) => {
                use crate::call_settings::PeerVoiceChange;
                call.audio.send_modify(|mode| {
                    let settings = mode.peer_voices.entry(user.clone()).or_default();
                    match change {
                        PeerVoiceChange::Noise(noise) => settings.noise = noise,
                        PeerVoiceChange::AutomaticGain(on) => settings.automatic_gain = on,
                    }
                    if *settings == Default::default() {
                        mode.peer_voices.remove(&user);
                    }
                });
                let updated = call.audio.borrow().peer_voices.clone();
                self.voice.peer_voices = updated;
                return self.save_voice();
            }
            Peer::Mute(mute) => {
                let now = call.audio.borrow().volume(&user);
                let next = if mute {
                    if now > 0 {
                        call.unmute_to.insert(user.clone(), now);
                    }
                    0
                } else {
                    call.unmute_to.remove(&user).unwrap_or(100)
                };
                call.audio.send_if_modified(|s| s.set_volume(user, next));
            }
            Peer::Video(on) => {
                call.audio.send_if_modified(|s| s.set_camera(user, on));
            }
            Peer::Watch(sid) => {
                call.audio.send_if_modified(|s| s.watching.set(user, true));
                call.previews.focus_soon(sid);
                return self.update(crate::Msg::ReturnToCall(id));
            }
            Peer::StopWatching => {
                call.audio.send_if_modified(|s| s.watching.set(user, false));
            }
        }
        iced::Task::none()
    }
    /// The call's participants changed: forget Watch Stream choices about
    /// shares that ended, so the next share someone starts asks again (a
    /// DM's starts watched again). An empty roster (the call reconnecting,
    /// or nobody else in it) says nothing about anyone's share.
    pub(crate) fn roster_changed(&mut self) {
        let Some(call) = self.call.as_ref().filter(|c| !c.cancel.is_closed()) else {
            return;
        };
        let roster = call.roster.borrow().clone();
        if roster.is_empty() {
            return;
        }
        call.audio.send_if_modified(|s| {
            s.watching
                .retain(|user| roster.get(user).is_some_and(|p| p.screen.is_some()))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_users_devices_merge_into_one_row() {
        let roster = merge([
            (
                "@a:x".to_owned(),
                Device {
                    mic_open: false,
                    deafened: true,
                    ..Device::default()
                },
            ),
            (
                "@a:x".to_owned(),
                Device {
                    speaking: true,
                    mic_open: true,
                    deafened: false,
                    screen: Some("TR_s".into()),
                    ..Device::default()
                },
            ),
            (
                "@b:x".to_owned(),
                Device {
                    deafened: true,
                    camera: true,
                    ..Device::default()
                },
            ),
        ]);
        let a = &roster["@a:x"];
        assert!(a.speaking && !a.muted && !a.deafened && !a.camera);
        assert_eq!(a.screen.as_deref(), Some("TR_s"));
        let b = &roster["@b:x"];
        assert!(!b.speaking && b.muted && b.deafened && b.camera);
        assert_eq!(b.screen, None);
    }

    #[test]
    fn a_participants_menu_sets_their_volume_mutes_them_and_hides_their_camera() {
        use crate::context_menu::Entry;
        let (commands, backend) = async_channel::bounded(8);
        let mut app = crate::App::new(commands);
        app.logged_in = true;
        app.verified = true;
        app.connected = true;
        app.matrix_id = "@me:x".into();
        app.live.list.insert(
            "!lounge".into(),
            crate::rooms::Room {
                name: "lounge".into(),
                has_metadata: true,
                voice: true,
                encrypted: true,
                ..Default::default()
            },
        );
        let _ = app.update(crate::Msg::OpenVoice("!lounge".into()));
        let Ok(crate::backend::Command::Voice { controls, .. }) = backend.try_recv() else {
            panic!("the call didn't start");
        };
        controls.views.roster.send_replace(Roster::from([(
            "@bo:x".to_owned(),
            Participant {
                muted: true,
                ..Participant::default()
            },
        )]));
        let id = app.call.as_ref().unwrap().id;
        let bo = || "@bo:x".to_owned();
        let entries = |app: &crate::App, user: &str| -> Vec<Entry> {
            app.user_items("!lounge", user)
                .into_iter()
                .map(|i| i.entry)
                .collect()
        };
        let item = |app: &crate::App, entry| {
            app.user_items("!lounge", "@bo:x")
                .into_iter()
                .find(|i| i.entry == entry)
                .unwrap()
        };
        let mode = |app: &crate::App| app.call.as_ref().unwrap().audio.borrow().clone();
        let volume = |app: &crate::App| mode(app).volume("@bo:x");
        // In the call, their menu has the call's entries; nobody else's
        // does, and nor does your own.
        for entry in [Entry::UserVolume, Entry::LocalMute, Entry::DisableVideo] {
            assert!(entries(&app, "@bo:x").contains(&entry));
            assert!(!entries(&app, "@zed:x").contains(&entry));
            assert!(!entries(&app, "@me:x").contains(&entry));
        }
        // The slider sets their volume, without closing the menu.
        let slider = item(&app, Entry::UserVolume).slider.unwrap();
        assert_eq!(slider.value, 100);
        let _ = app.update((slider.change)(40));
        assert_eq!(volume(&app), 40);
        // Mute takes them to 0; unmuting gives back the 40.
        let mute = item(&app, Entry::LocalMute);
        assert_eq!(mute.check, Some(false));
        let _ = app.update(mute.msg.unwrap());
        assert_eq!(volume(&app), 0);
        let unmute = item(&app, Entry::LocalMute);
        assert_eq!(unmute.check, Some(true));
        let _ = app.update(unmute.msg.unwrap());
        assert_eq!(volume(&app), 40);
        // Muted, then set by hand: unmuting from 0 later gives back 100.
        let _ = app.update(crate::Msg::Participant(id, bo(), Peer::Mute(true)));
        let _ = app.update(crate::Msg::PeerVolume(id, bo(), 0));
        let _ = app.update(crate::Msg::Participant(id, bo(), Peer::Mute(false)));
        assert_eq!(volume(&app), 100);
        // Disable Video stops receiving their camera; again gives it back.
        let video = item(&app, Entry::DisableVideo);
        assert_eq!(video.check, Some(false));
        let _ = app.update(video.msg.unwrap());
        assert!(mode(&app).camera_off("@bo:x"));
        let _ = app.update(item(&app, Entry::DisableVideo).msg.unwrap());
        assert!(!mode(&app).camera_off("@bo:x"));
        // Someone outside the call can't be changed.
        let _ = app.update(crate::Msg::PeerVolume(id, "@zed:x".into(), 10));
        assert_eq!(mode(&app).volume("@zed:x"), 100);
    }

    #[test]
    fn state_packets_round_trip_and_ignore_junk() {
        let mut deaf = Deafened::default();
        let packet = state_packet(true, vec![]);
        assert_eq!(packet.topic.as_deref(), Some(STATE_TOPIC));
        assert!(packet.reliable);
        deaf.receive("@a:x:D", &packet.payload);
        assert!(deaf.get("@a:x:D"));
        deaf.receive("@a:x:D", b"not json");
        deaf.receive("@a:x:D", br#"{"deafened":"yes"}"#);
        deaf.receive("@a:x:D", &[b' '; 300]);
        assert!(deaf.get("@a:x:D"));
        deaf.receive("@a:x:D", &state_packet(false, vec![]).payload);
        assert!(!deaf.get("@a:x:D"));
        deaf.receive("@b:x:E", &state_packet(true, vec![]).payload);
        deaf.retain(|id| id != "@b:x:E");
        assert!(!deaf.get("@b:x:E"));
    }
}
