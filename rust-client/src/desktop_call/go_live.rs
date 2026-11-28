//! Go Live (calls plan U4): the sheet's choices and what they do. The sheet
//! itself is `view/go_live.rs`.
//!
//! The Screen button opens the sheet: where the share comes from (the
//! desktop's picker, or the screen or window shared last, through the
//! portal's restore token), its resolution and frame rate, and which
//! application's sound goes with it. Go Live starts the share with them.
//! While sharing, the same sheet is Stream settings: a new size or rate
//! reads the same portal session again (no new prompt), and a new sound
//! source swaps only the sound.
use super::{Resolution, ShareSettings, VideoInput, VoiceMenu};
use crate::call_devices::AppStream;
use uuid::Uuid;

/// Where the next share comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pick {
    /// The desktop's picker: any screen or window.
    #[default]
    Picker,
    /// The screen or window shared last, without the picker.
    Last,
}

/// The sheet's choices while it's open.
#[derive(Clone, Default)]
pub struct Draft {
    pub pick: Pick,
    pub settings: ShareSettings,
    pub audio: Option<AppStream>,
}

/// The sheet, and what it remembers between shares while the app runs.
#[derive(Clone, Default)]
pub struct GoLive {
    pub draft: Draft,
    /// The settings last streamed with: the sheet opens on them.
    pub last: ShareSettings,
    /// The desktop's token for sharing the last screen or window again.
    pub token: Option<String>,
}

#[derive(Clone)]
pub enum GoLiveMsg {
    /// Open the sheet: Go Live, or Stream settings while sharing.
    Open,
    Pick(Pick),
    Resolution(Resolution),
    Fps(u32),
    Audio(Option<AppStream>),
    /// Go Live with the sheet's choices, or apply them to the share.
    Confirm,
    /// Stop streaming.
    Stop,
}

impl crate::App {
    /// Whether this call shares a screen or window, or is starting to.
    pub(crate) fn sharing(&self) -> bool {
        self.live_call()
            .is_some_and(|c| c.audio.borrow().video[VideoInput::Window as usize].is_some())
    }

    pub(crate) fn go_live(&mut self, msg: GoLiveMsg) -> iced::Task<crate::Msg> {
        let screen = VideoInput::Window as usize;
        let streams = &self.local_audio.devices.streams;
        let state = &mut self.local_audio.go_live;
        match msg {
            GoLiveMsg::Open => {
                let Some(call) = self.live_call() else {
                    return iced::Task::none();
                };
                let mode = call.audio.borrow();
                let draft = if mode.video[screen].is_some() {
                    Draft {
                        pick: Pick::Picker,
                        settings: mode.share,
                        audio: mode.send_app.as_ref().map(|(_, app)| app.clone()),
                    }
                } else {
                    Draft {
                        settings: self.local_audio.go_live.last,
                        ..Draft::default()
                    }
                };
                drop(mode);
                self.local_audio.go_live.draft = draft;
                // Opening it reads the apps playing again.
                return self.voice_menu(Some(VoiceMenu::GoLive));
            }
            GoLiveMsg::Pick(pick) => {
                if pick == Pick::Picker || state.token.is_some() {
                    state.draft.pick = pick;
                }
            }
            GoLiveMsg::Resolution(resolution) => state.draft.settings.resolution = resolution,
            GoLiveMsg::Fps(fps) => {
                if ShareSettings::RATES.contains(&fps) {
                    state.draft.settings.fps = fps;
                }
            }
            GoLiveMsg::Audio(app) => {
                if app.as_ref().is_none_or(|app| streams.contains(app)) {
                    state.draft.audio = app;
                }
            }
            GoLiveMsg::Confirm => self.confirm_go_live(),
            GoLiveMsg::Stop => {
                if self.sharing() {
                    if self.voice_popup == Some(VoiceMenu::GoLive) {
                        self.voice_popup = None;
                    }
                    return self.update(crate::Msg::ToggleVideo(VideoInput::Window));
                }
            }
        }
        iced::Task::none()
    }

    /// Go Live, or apply Stream settings to the share.
    fn confirm_go_live(&mut self) {
        let screen = VideoInput::Window as usize;
        let state = &self.local_audio.go_live;
        let draft = state.draft.clone();
        let token = state.token.clone().filter(|_| draft.pick == Pick::Last);
        // An app that stopped playing since the list was read isn't sent.
        let audio = draft
            .audio
            .filter(|app| self.local_audio.devices.streams.contains(app));
        let Some(call) = self.call.as_mut().filter(|c| !c.cancel.is_closed()) else {
            return;
        };
        let mode = call.audio.borrow();
        let sharing = mode.video[screen].is_some();
        let new_audio = mode.send_app.as_ref().map(|(_, app)| app) != audio.as_ref();
        drop(mode);
        let starting = |audio: &Option<AppStream>| {
            if audio.is_some() {
                "Starting application audio…".to_owned()
            } else {
                String::new()
            }
        };
        if sharing {
            call.audio.send_if_modified(|m| {
                let resize = m.share != draft.settings;
                m.share = draft.settings;
                if new_audio {
                    m.send_app = audio.clone().map(|app| (Uuid::new_v4(), app));
                }
                resize || new_audio
            });
            if new_audio {
                call.app_note = starting(&audio);
            }
        } else {
            call.audio.send_modify(|m| {
                m.share = draft.settings;
                m.restore = token.clone();
                // The sound starts once the share is live.
                m.send_app = audio.clone().map(|app| (Uuid::new_v4(), app));
                m.video[screen] = Some(Uuid::new_v4());
            });
            call.video_status[screen].live = false;
            call.video_status[screen].label = if token.is_some() {
                "Sharing your last selection…".into()
            } else {
                VideoInput::Window.starting().into()
            };
            call.app_note = starting(&audio);
        }
        self.local_audio.go_live.last = draft.settings;
        self.voice_popup = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Msg;
    use crate::desktop_call::{Participant, Peer, Roster};

    /// A running voice room call, and the controls the backend got.
    fn call() -> (crate::App, super::super::Controls) {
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
        let _ = app.update(Msg::OpenVoice("!lounge".into()));
        let Ok(crate::backend::Command::Voice { controls, .. }) = backend.try_recv() else {
            panic!("the call didn't start");
        };
        (app, controls)
    }

    fn mode(app: &crate::App) -> crate::desktop_call::AudioMode {
        app.call.as_ref().unwrap().audio.borrow().clone()
    }

    #[test]
    fn go_live_starts_with_the_sheets_choices_and_stream_settings_change_them() {
        let (mut app, _controls) = call();
        let screen = VideoInput::Window as usize;
        let prism = AppStream::for_test(7, "Prism (#7)");
        let gone = AppStream::for_test(9, "Gone (#9)");
        app.local_audio.devices.streams = vec![prism.clone()];
        let go = |app: &mut crate::App, msg| {
            let _ = app.update(Msg::GoLive(msg));
        };
        go(&mut app, GoLiveMsg::Open);
        assert_eq!(app.voice_popup, Some(VoiceMenu::GoLive));
        // It reads the apps playing as it opens.
        assert!(app.local_audio.loading);
        let draft = |app: &crate::App| app.local_audio.go_live.draft.clone();
        assert_eq!(draft(&app).settings, ShareSettings::default());
        // No token yet: there's no last selection to share.
        go(&mut app, GoLiveMsg::Pick(Pick::Last));
        assert_eq!(draft(&app).pick, Pick::Picker);
        go(&mut app, GoLiveMsg::Resolution(Resolution::P720));
        go(&mut app, GoLiveMsg::Fps(60));
        go(&mut app, GoLiveMsg::Fps(24));
        go(&mut app, GoLiveMsg::Audio(Some(gone.clone())));
        assert!(draft(&app).audio.is_none());
        go(&mut app, GoLiveMsg::Audio(Some(prism.clone())));
        let chosen = ShareSettings {
            resolution: Resolution::P720,
            fps: 60,
        };
        assert_eq!(draft(&app).settings, chosen);
        go(&mut app, GoLiveMsg::Confirm);
        let started = mode(&app);
        let request = started.video[screen].expect("a share request");
        assert_eq!(started.share, chosen);
        assert_eq!(started.restore, None);
        assert!(started.send_app.as_ref().is_some_and(|(_, a)| *a == prism));
        assert_eq!(app.voice_popup, None);
        assert!(app.sharing());
        let call = app.call.as_ref().unwrap();
        assert_eq!(
            call.video_status[screen].label,
            VideoInput::Window.starting()
        );
        assert_eq!(app.local_audio.go_live.last, chosen);

        // Stream settings open on the share's own settings and sound.
        go(&mut app, GoLiveMsg::Open);
        assert_eq!(draft(&app).settings, chosen);
        assert!(draft(&app).audio.as_ref() == Some(&prism));
        // Applying the same sound keeps its request (it doesn't restart).
        let sound = started.send_app.as_ref().unwrap().0;
        go(&mut app, GoLiveMsg::Resolution(Resolution::P1080));
        go(&mut app, GoLiveMsg::Confirm);
        let applied = mode(&app);
        assert_eq!(applied.video[screen], Some(request));
        assert_eq!(applied.share.resolution, Resolution::P1080);
        assert_eq!(applied.send_app.as_ref().unwrap().0, sound);
        // No sound: only the sound stops.
        go(&mut app, GoLiveMsg::Open);
        go(&mut app, GoLiveMsg::Fps(15));
        go(&mut app, GoLiveMsg::Audio(None));
        go(&mut app, GoLiveMsg::Confirm);
        let quiet = mode(&app);
        assert_eq!(quiet.video[screen], Some(request));
        assert_eq!(quiet.share.fps, 15);
        assert!(quiet.send_app.is_none());

        // The desktop gave a token with the share; Stop streaming.
        app.frame(
            serde_json::json!({"command":"room_video","data":{"room":"!lounge",
            "source":"Shared window","request":request.to_string(),"live":true,
            "label":"Sharing your screen · 1080p, 15 fps","restore":"token-1"}}),
        );
        assert!(app.call.as_ref().unwrap().video_status[screen].live);
        assert_eq!(app.local_audio.go_live.token.as_deref(), Some("token-1"));
        go(&mut app, GoLiveMsg::Stop);
        assert_eq!(mode(&app).video[screen], None);
        assert!(!app.sharing());
        // Stop does nothing more once stopped.
        go(&mut app, GoLiveMsg::Stop);
        assert_eq!(mode(&app).video[screen], None);

        // Go Live again: the last settings, and Share last selection.
        go(&mut app, GoLiveMsg::Open);
        assert_eq!(draft(&app).settings.fps, 15);
        assert_eq!(draft(&app).pick, Pick::Picker);
        assert!(draft(&app).audio.is_none());
        go(&mut app, GoLiveMsg::Pick(Pick::Last));
        go(&mut app, GoLiveMsg::Confirm);
        let again = mode(&app);
        assert!(again.video[screen].is_some_and(|id| id != request));
        assert_eq!(again.restore.as_deref(), Some("token-1"));
        assert_eq!(
            app.call.as_ref().unwrap().video_status[screen].label,
            "Sharing your last selection…"
        );
    }

    #[test]
    fn watch_stream_lasts_while_their_share_does() {
        let (mut app, controls) = call();
        let id = app.call.as_ref().unwrap().id;
        let sharing = |screen: Option<&str>| {
            Roster::from([(
                "@bo:x".to_owned(),
                Participant {
                    screen: screen.map(str::to_owned),
                    ..Participant::default()
                },
            )])
        };
        controls.views.roster.send_replace(sharing(Some("TR_a")));
        app.roster_changed();
        // Voice rooms don't watch until asked.
        assert!(!mode(&app).watching.watches("@bo:x"));
        let _ = app.update(Msg::Participant(
            id,
            "@bo:x".into(),
            Peer::Watch("TR_a".into()),
        ));
        assert!(mode(&app).watching.watches("@bo:x"));
        assert!(app.call.as_ref().unwrap().stage_open);
        // Their new track after Stream settings: still watched.
        controls.views.roster.send_replace(sharing(Some("TR_b")));
        app.roster_changed();
        assert!(mode(&app).watching.watches("@bo:x"));
        // A reconnect empties the roster for a moment: no change.
        controls.views.roster.send_replace(Roster::new());
        app.roster_changed();
        assert!(mode(&app).watching.watches("@bo:x"));
        controls.views.roster.send_replace(sharing(Some("TR_b")));
        // Stop watching, then watch again.
        let _ = app.update(Msg::Participant(id, "@bo:x".into(), Peer::StopWatching));
        assert!(!mode(&app).watching.watches("@bo:x"));
        let _ = app.update(Msg::Participant(
            id,
            "@bo:x".into(),
            Peer::Watch("TR_b".into()),
        ));
        assert!(mode(&app).watching.watches("@bo:x"));
        // Their share ended: the next one asks again.
        controls.views.roster.send_replace(sharing(None));
        app.roster_changed();
        assert!(!mode(&app).watching.watches("@bo:x"));
        controls.views.roster.send_replace(sharing(Some("TR_c")));
        app.roster_changed();
        assert!(!mode(&app).watching.watches("@bo:x"));
    }
}
