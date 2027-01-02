//! Go Live (calls plan U4): the sheet's choices and what they do. The sheet
//! itself is `view/go_live.rs`.
//!
//! The Screen button opens the sheet: where the share comes from (the
//! desktop's picker, or the screen or window shared last, through the
//! portal's restore token; on Windows, one from the sheet's list), its
//! resolution, frame rate and codec (calls
//! plan C1, `encoding.rs`), and the sound that goes with it: one
//! application's, or the entire system's except Untethered's (calls plan
//! C2). Go Live starts the share with them. While sharing, the same sheet
//! is Stream settings: a new size, rate or codec reads the same portal
//! session again (no new prompt), and a new sound source swaps only the
//! sound.
use super::{Codec, Resolution, ShareSettings, ShareSound, VideoInput, VoiceMenu};
use uuid::Uuid;

/// Where the next share comes from.
#[cfg(target_os = "linux")]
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
    #[cfg(target_os = "linux")]
    pub pick: Pick,
    /// The screen or window chosen in the sheet, where the desktop has no
    /// picker (Windows).
    #[cfg(windows)]
    pub source: Option<String>,
    pub settings: ShareSettings,
    pub audio: Option<ShareSound>,
}

/// The sheet, and what it remembers between shares while the app runs.
#[derive(Clone, Default)]
pub struct GoLive {
    pub draft: Draft,
    /// The settings last streamed with: the sheet opens on them.
    pub last: ShareSettings,
    /// Whether the last stream had the entire system's sound, which the
    /// next one starts with too (an app's stream is gone by then).
    pub system: bool,
    /// The desktop's token for sharing the last screen or window again.
    pub token: Option<String>,
}

#[derive(Clone)]
pub enum GoLiveMsg {
    /// Open the sheet: Go Live, or Stream settings while sharing.
    Open,
    #[cfg(target_os = "linux")]
    Pick(Pick),
    /// A screen or window from the sheet's list.
    #[cfg(windows)]
    Source(String),
    Resolution(Resolution),
    Fps(u32),
    Codec(Codec),
    Audio(Option<ShareSound>),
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
                        settings: mode.share,
                        audio: mode.send_app.as_ref().map(|(_, sound)| sound.clone()),
                        ..Draft::default()
                    }
                } else {
                    let state = &self.local_audio.go_live;
                    Draft {
                        settings: state.last,
                        audio: state.system.then_some(ShareSound::System),
                        ..Draft::default()
                    }
                };
                drop(mode);
                self.local_audio.go_live.draft = draft;
                #[cfg(windows)]
                self.choose_source();
                // Opening it reads the apps playing again.
                return self.voice_menu(Some(VoiceMenu::GoLive));
            }
            #[cfg(target_os = "linux")]
            GoLiveMsg::Pick(pick) => {
                if pick == Pick::Picker || state.token.is_some() {
                    state.draft.pick = pick;
                }
            }
            #[cfg(windows)]
            GoLiveMsg::Source(id) => state.draft.source = Some(id),
            GoLiveMsg::Resolution(resolution) => state.draft.settings.resolution = resolution,
            GoLiveMsg::Fps(fps) => {
                if ShareSettings::RATES.contains(&fps) {
                    state.draft.settings.fps = fps;
                }
            }
            GoLiveMsg::Codec(codec) => state.draft.settings.codec = codec,
            GoLiveMsg::Audio(sound) => {
                if sound.as_ref().is_none_or(|s| available(s, streams)) {
                    state.draft.audio = sound;
                }
            }
            GoLiveMsg::Confirm if self.can_go_live() => self.confirm_go_live(),
            GoLiveMsg::Confirm => {}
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

    /// The list was read: with nothing chosen yet, take the one shared last,
    /// else the first screen. A window that has closed stays chosen, and
    /// can't go live: the screen in its place could show far more than meant.
    #[cfg(windows)]
    pub(super) fn choose_source(&mut self) {
        let sources = &self.local_audio.devices.sources;
        let state = &mut self.local_audio.go_live;
        state.draft.source = state
            .draft
            .source
            .take()
            .or_else(|| state.token.clone())
            .or_else(|| sources.first().map(|s| s.id.clone()));
    }

    /// Whether the sheet has something to share, or changes to apply.
    pub(crate) fn can_go_live(&self) -> bool {
        #[cfg(windows)]
        return self.sharing()
            || self
                .local_audio
                .devices
                .sources
                .iter()
                .any(|s| self.local_audio.go_live.draft.source.as_ref() == Some(&s.id));
        #[cfg(not(windows))]
        true
    }

    /// Go Live, or apply Stream settings to the share.
    fn confirm_go_live(&mut self) {
        let screen = VideoInput::Window as usize;
        let state = &self.local_audio.go_live;
        let draft = state.draft.clone();
        #[cfg(target_os = "linux")]
        let token = state.token.clone().filter(|_| draft.pick == Pick::Last);
        #[cfg(windows)]
        let token = draft.source.clone();
        // The browser asks each time.
        #[cfg(target_arch = "wasm32")]
        let token = None::<String>;
        // An app that stopped playing since the list was read isn't sent.
        let audio = draft
            .audio
            .filter(|s| available(s, &self.local_audio.devices.streams));
        let Some(call) = self.call.as_mut().filter(|c| !c.cancel.is_closed()) else {
            return;
        };
        let mode = call.audio.borrow();
        let sharing = mode.video[screen].is_some();
        let new_audio = mode.send_app.as_ref().map(|(_, sound)| sound) != audio.as_ref();
        drop(mode);
        let starting =
            |audio: &Option<ShareSound>| audio.as_ref().map_or("", |s| s.starting()).to_owned();
        if sharing {
            call.audio.send_if_modified(|m| {
                let resize = m.share != draft.settings;
                m.share = draft.settings;
                if new_audio {
                    m.send_app = audio.clone().map(|sound| (Uuid::new_v4(), sound));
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
                m.send_app = audio.clone().map(|sound| (Uuid::new_v4(), sound));
                m.video[screen] = Some(Uuid::new_v4());
            });
            call.video_status[screen].live = false;
            call.video_status[screen].label = if cfg!(target_os = "linux") && token.is_some() {
                "Sharing your last selection…".into()
            } else {
                VideoInput::Window.starting().into()
            };
            call.app_note = starting(&audio);
        }
        self.local_audio.go_live.last = draft.settings;
        self.local_audio.go_live.system = audio == Some(ShareSound::System);
        self.voice_popup = None;
    }
}

/// Whether a sound can be shared now: an app only while it plays (the list
/// read when the sheet opened); the entire system always.
fn available(sound: &ShareSound, streams: &[crate::call_devices::AppStream]) -> bool {
    match sound {
        ShareSound::App(app) => streams.contains(app),
        ShareSound::System => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Msg;
    use crate::call_devices::AppStream;
    use crate::desktop_call::{Participant, Peer, Roster};

    /// A running voice room call, and the controls the backend got.
    fn call() -> (crate::App, super::super::Controls) {
        let (commands, backend) = async_channel::bounded(8);
        let mut app = crate::App::new(commands);
        app.logged_in = true;
        app.verified = true;
        app.connected = true;
        app.matrix_id = "@me:x".into();
        #[cfg(windows)]
        app.local_audio
            .devices
            .sources
            .push(crate::desktop_call::ShareSource::for_test(
                "screen:0",
                "Entire screen",
            ));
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
        let stream = AppStream::for_test(7, "Prism (#7)");
        let prism = ShareSound::App(stream.clone());
        let gone = ShareSound::App(AppStream::for_test(9, "Gone (#9)"));
        app.local_audio.devices.streams = vec![stream];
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
        #[cfg(target_os = "linux")]
        {
            go(&mut app, GoLiveMsg::Pick(Pick::Last));
            assert_eq!(draft(&app).pick, Pick::Picker);
        }
        go(&mut app, GoLiveMsg::Resolution(Resolution::P720));
        go(&mut app, GoLiveMsg::Fps(60));
        go(&mut app, GoLiveMsg::Fps(24));
        go(&mut app, GoLiveMsg::Codec(Codec::Vp9));
        go(&mut app, GoLiveMsg::Audio(Some(gone.clone())));
        assert!(draft(&app).audio.is_none());
        go(&mut app, GoLiveMsg::Audio(Some(prism.clone())));
        let chosen = ShareSettings {
            resolution: Resolution::P720,
            fps: 60,
            codec: Codec::Vp9,
        };
        assert_eq!(draft(&app).settings, chosen);
        go(&mut app, GoLiveMsg::Confirm);
        let started = mode(&app);
        let request = started.video[screen].expect("a share request");
        assert_eq!(started.share, chosen);
        // Windows has no picker to ask, so the sheet names the screen itself.
        assert_eq!(
            started.restore.as_deref(),
            cfg!(windows).then_some("screen:0")
        );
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
        go(&mut app, GoLiveMsg::Codec(Codec::H264));
        go(&mut app, GoLiveMsg::Confirm);
        let applied = mode(&app);
        assert_eq!(applied.video[screen], Some(request));
        assert_eq!(applied.share.resolution, Resolution::P1080);
        // A new codec, like a new size, republishes on the same portal
        // session: the share's request stays.
        assert_eq!(applied.share.codec, Codec::H264);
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
        assert!(draft(&app).audio.is_none());
        #[cfg(target_os = "linux")]
        {
            assert_eq!(draft(&app).pick, Pick::Picker);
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
    }

    #[cfg(windows)]
    #[test]
    fn the_sheet_lists_screens_and_windows_and_keeps_the_choice_while_its_there() {
        use crate::desktop_call::ShareSource;
        let (mut app, _controls) = call();
        let screen = VideoInput::Window as usize;
        let source = |id: &str| ShareSource::for_test(id, id);
        let listed = |app: &mut crate::App, ids: &[&str]| {
            app.local_audio.devices.sources = ids.iter().map(|id| source(id)).collect();
            app.choose_source();
            app.local_audio.go_live.draft.source.clone()
        };
        let _ = app.update(Msg::GoLive(GoLiveMsg::Open));
        let (one, two) = ("screen:0", "window:7");
        // The first screen until something else is chosen.
        assert_eq!(listed(&mut app, &[one, two]).as_deref(), Some(one));
        let _ = app.update(Msg::GoLive(GoLiveMsg::Source(two.into())));
        assert_eq!(listed(&mut app, &[one, two]).as_deref(), Some(two));
        let _ = app.update(Msg::GoLive(GoLiveMsg::Confirm));
        let started = mode(&app);
        assert!(started.video[screen].is_some());
        assert_eq!(started.restore.as_deref(), Some(two));
        // The next share starts on the last one.
        let _ = app.update(Msg::GoLive(GoLiveMsg::Stop));
        app.local_audio.go_live.token = Some(two.into());
        let _ = app.update(Msg::GoLive(GoLiveMsg::Open));
        assert_eq!(listed(&mut app, &[one, two]).as_deref(), Some(two));
        assert!(app.can_go_live());
        // Its window closed: the whole screen never takes its place, however
        // often the list is read.
        for _ in 0..2 {
            assert_ne!(listed(&mut app, &[one]).as_deref(), Some(one));
            assert!(!app.can_go_live());
        }
        let _ = app.update(Msg::GoLive(GoLiveMsg::Confirm));
        assert!(mode(&app).video[screen].is_none());
        let _ = app.update(Msg::GoLive(GoLiveMsg::Source(one.into())));
        let _ = app.update(Msg::GoLive(GoLiveMsg::Confirm));
        assert_eq!(mode(&app).restore.as_deref(), Some(one));
    }

    #[test]
    fn entire_system_switches_with_apps_while_live_and_is_remembered() {
        let (mut app, _controls) = call();
        let screen = VideoInput::Window as usize;
        let stream = AppStream::for_test(7, "Prism (#7)");
        app.local_audio.devices.streams = vec![stream.clone()];
        let go = |app: &mut crate::App, msg| {
            let _ = app.update(Msg::GoLive(msg));
        };
        let sound = |app: &crate::App| mode(app).send_app;
        // Entire system needs no app playing.
        app.local_audio.devices.streams.clear();
        go(&mut app, GoLiveMsg::Open);
        go(&mut app, GoLiveMsg::Audio(Some(ShareSound::System)));
        assert_eq!(
            app.local_audio.go_live.draft.audio,
            Some(ShareSound::System)
        );
        go(&mut app, GoLiveMsg::Confirm);
        let request = mode(&app).video[screen].expect("a share request");
        let (system, chosen) = sound(&app).expect("the system's sound");
        assert_eq!(chosen, ShareSound::System);
        assert_eq!(
            app.call.as_ref().unwrap().app_note,
            "Starting system audio…"
        );

        // Stream settings: an app, back to the system, then none, all on
        // the same share (no new portal request).
        app.local_audio.devices.streams = vec![stream.clone()];
        go(&mut app, GoLiveMsg::Open);
        assert_eq!(
            app.local_audio.go_live.draft.audio,
            Some(ShareSound::System)
        );
        go(
            &mut app,
            GoLiveMsg::Audio(Some(ShareSound::App(stream.clone()))),
        );
        go(&mut app, GoLiveMsg::Confirm);
        let (to_app, chosen) = sound(&app).unwrap();
        assert_eq!(chosen, ShareSound::App(stream.clone()));
        assert_ne!(to_app, system);
        go(&mut app, GoLiveMsg::Open);
        go(&mut app, GoLiveMsg::Audio(Some(ShareSound::System)));
        go(&mut app, GoLiveMsg::Confirm);
        let (back, chosen) = sound(&app).unwrap();
        assert_eq!(chosen, ShareSound::System);
        assert_ne!(back, to_app);
        // Applying the same sound again keeps its request.
        go(&mut app, GoLiveMsg::Open);
        go(&mut app, GoLiveMsg::Fps(15));
        go(&mut app, GoLiveMsg::Confirm);
        assert_eq!(sound(&app).unwrap().0, back);
        assert_eq!(mode(&app).video[screen], Some(request));

        // The next Go Live starts with the entire system again.
        go(&mut app, GoLiveMsg::Stop);
        assert!(sound(&app).is_none());
        go(&mut app, GoLiveMsg::Open);
        assert_eq!(
            app.local_audio.go_live.draft.audio,
            Some(ShareSound::System)
        );
        // Until a share goes without it.
        go(&mut app, GoLiveMsg::Audio(None));
        go(&mut app, GoLiveMsg::Confirm);
        go(&mut app, GoLiveMsg::Stop);
        go(&mut app, GoLiveMsg::Open);
        assert_eq!(app.local_audio.go_live.draft.audio, None);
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
