//! Desktop-wide call shortcuts: push-to-talk, toggle mute and toggle deafen
//! while another application has focus.
//!
//! Every backend turns key presses into the same [`Event`]s: the XDG
//! GlobalShortcuts portal on Wayland ([`portal`]) and XInput2 raw key events on
//! X11 ([`x11`]), and the bound keys' state on Windows (`windows.rs`).
//! The in-window key ([`window`]) stays as the fallback. Both sources feed one
//! talk key here, so a focus change only ends an in-window hold.
//!
//! The push-to-talk key is the one chosen on the Voice & Video page (U2),
//! saved in call_settings.rs; the page's binding dialog names keys with
//! [`name`] and [`combine`] (keybinds.rs). Toggle mute and Toggle deafen in
//! any app are bound on the Keybinds page (keybinds.rs); they start unset,
//! as on Discord, and are listened for only once bound.
#[cfg(target_os = "linux")]
mod portal;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

pub(crate) use crate::keybinds::{combine, is_modifier, label, name};
use crate::{Msg, keybinds::Action};
use iced::{Subscription, Task, futures::Stream};

/// Shortcut ids. The portal stores the user's bindings under them.
const TALK: &str = "push-to-talk";
const MUTE: &str = "toggle-mute";
const DEAFEN: &str = "toggle-deafen";

/// A shortcut and its triggers in the XDG shortcuts format ("CTRL+SHIFT+m",
/// "Control_R").
// A browser tab has none of its own.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct Shortcut {
    id: &'static str,
    #[cfg(target_os = "linux")]
    description: &'static str,
    /// Suggested to the portal; the compositor's dialog has the final say.
    #[cfg(target_os = "linux")]
    portal: String,
    /// Listened for on X11 and Windows, without taking the key from other
    /// applications.
    trigger: String,
}

/// KWin's kglobalaccel fires a modifier-only shortcut (Right Ctrl alone) when
/// the modifier is released, which can't hold a microphone open, so the
/// portal is offered a plain key.
#[cfg(target_os = "linux")]
const PORTAL_TALK: &str = "Pause";

/// The push-to-talk key in the window when none is chosen: Right Ctrl, as
/// on X11.
const WINDOW_TALK: &str = "Control_R";

/// The push-to-talk key chosen on the Voice & Video page, else
/// UNTETHERED_PTT_KEY (a fixture's), in the same format.
fn chosen(saved: Option<&str>) -> Option<String> {
    saved
        .map(str::to_owned)
        .or_else(|| std::env::var("UNTETHERED_PTT_KEY").ok())
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
}

/// The key that holds push-to-talk while Untethered has focus.
pub fn window_key(saved: Option<&str>) -> String {
    chosen(saved).unwrap_or_else(|| WINDOW_TALK.into())
}

/// What to listen for desktop-wide: push to talk while it's the input
/// mode, and the toggles bound on the Keybinds page. Any change starts the
/// listener again with the new set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Global {
    /// Push to talk is the input mode.
    pub talk: bool,
    /// Its saved key while it is (None: the default).
    pub talk_key: Option<String>,
    /// Toggle mute and Toggle deafen in any app, as triggers.
    pub mute: Option<String>,
    pub deafen: Option<String>,
}

impl Global {
    fn any(&self) -> bool {
        self.talk || self.mute.is_some() || self.deafen.is_some()
    }
}

fn shortcuts(global: &Global) -> Vec<Shortcut> {
    let mut list = Vec::new();
    if global.talk {
        let talk = chosen(global.talk_key.as_deref());
        list.push(Shortcut {
            id: TALK,
            #[cfg(target_os = "linux")]
            description: "Push to talk",
            #[cfg(target_os = "linux")]
            portal: talk.clone().unwrap_or_else(|| PORTAL_TALK.into()),
            trigger: talk.unwrap_or_else(|| WINDOW_TALK.into()),
        });
    }
    for (id, _description, trigger) in [
        (MUTE, "Toggle mute", &global.mute),
        (DEAFEN, "Toggle deafen", &global.deafen),
    ] {
        if let Some(trigger) = trigger {
            list.push(Shortcut {
                id,
                #[cfg(target_os = "linux")]
                description: _description,
                #[cfg(target_os = "linux")]
                portal: trigger.clone(),
                trigger: trigger.clone(),
            });
        }
    }
    list
}

/// What the desktop bound, as it names each trigger; None where nothing is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bound {
    pub talk: Option<String>,
    pub mute: Option<String>,
    pub deafen: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum Event {
    /// Desktop-wide shortcuts are live, on these triggers.
    Ready(Bound),
    /// No desktop-wide shortcuts; the in-window keys still work.
    Unavailable(String),
    Talk(bool),
    ToggleMute,
    ToggleDeafen,
}

/// Desktop-wide shortcuts for `global`: push to talk while it's armed, the
/// toggles once bound. On Wayland, starting them can show the compositor's
/// binding dialog, so nothing runs for people who use none of them.
/// Setting `UNTETHERED_GLOBAL_SHORTCUTS=0` keeps only the in-window keys.
pub fn subscription(global: Global) -> Subscription<Event> {
    let off = std::env::var("UNTETHERED_GLOBAL_SHORTCUTS").is_ok_and(|v| v == "0");
    if global.any() && !off {
        Subscription::run_with(global, |global| listen(global.clone()))
    } else {
        Subscription::none()
    }
}

/// The push-to-talk key while Untethered has focus, while `enabled`: the
/// fallback for desktops without global shortcuts, and on Wayland, where
/// the compositor's key is separate.
pub fn window(enabled: bool, key: String) -> Subscription<Msg> {
    if !enabled {
        return Subscription::none();
    }
    // A modifier doesn't repeat; an ordinary key's repeats are ignored, so
    // the first repeat after refocus can't look like a fresh press. Release
    // and blur are always handled, even in an editor.
    iced::event::listen_with(|event, _, _| match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            repeat: false,
            ..
        }) => Some((true, name(&key, physical_key)?, modifiers)),
        iced::Event::Keyboard(iced::keyboard::Event::KeyReleased {
            key,
            physical_key,
            modifiers,
            ..
        }) => Some((false, name(&key, physical_key)?, modifiers)),
        _ => None,
    })
    .with(key)
    .filter_map(|(trigger, (down, name, modifiers))| {
        hits(&trigger, &name, modifiers, down).then_some(Msg::TalkKey(down))
    })
}

fn listen(global: Global) -> impl Stream<Item = Event> {
    iced::stream::channel(8, async move |mut out| {
        use iced::futures::SinkExt;
        let shortcuts = shortcuts(&global);
        #[cfg(windows)]
        let result = windows::run(&shortcuts, &mut out).await;
        // On Wayland, X11 clients (XWayland) see no keys while a Wayland
        // window has focus, so only the portal can listen desktop-wide.
        #[cfg(target_os = "linux")]
        let result = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            portal::run(&shortcuts, &mut out).await
        } else if std::env::var_os("DISPLAY").is_some() {
            x11::run(&shortcuts, &mut out).await
        } else {
            Err("no Wayland or X11 display".into())
        };
        #[cfg(target_arch = "wasm32")]
        let result: Result<(), String> = {
            drop(shortcuts);
            Err("a browser tab hears keys only while it’s in front".into())
        };
        if let Err(reason) = result {
            eprintln!("Desktop-wide call shortcuts are off: {reason}");
            let _ = out.send(Event::Unavailable(reason)).await;
        }
    })
}

/// Whether a key event in the window is `trigger`'s: its key, and on a
/// press, its modifiers held too. A release of the key ends a hold whatever
/// is held.
fn hits(trigger: &str, name: &str, modifiers: iced::keyboard::Modifiers, down: bool) -> bool {
    let mut parts: Vec<&str> = trigger.split('+').map(str::trim).collect();
    let Some(key) = parts.pop() else {
        return false;
    };
    if !key.eq_ignore_ascii_case(name) {
        return false;
    }
    !down
        || is_modifier(key)
        || parts.iter().all(|m| match m.to_ascii_uppercase().as_str() {
            "CTRL" => modifiers.control(),
            "SHIFT" => modifiers.shift(),
            "ALT" => modifiers.alt(),
            "LOGO" => modifiers.logo(),
            _ => false,
        })
}

#[derive(Clone, Copy)]
pub enum Source {
    /// The push-to-talk key while Untethered has focus.
    Window,
    /// A desktop-wide backend.
    Global,
}

/// The talk key as both sources see it, for the call's talk gate, and
/// what the desktop-wide backend bound.
#[derive(Default)]
pub struct State {
    /// The desktop-wide push-to-talk trigger, while a backend has one bound.
    pub talk: Option<String>,
    /// The desktop's names for the toggles in any app, while bound.
    pub mute: Option<String>,
    pub deafen: Option<String>,
    /// A desktop-wide backend is listening. Until then (or without one),
    /// the toggles in any app work while Untethered has focus.
    pub live: bool,
    window_down: bool,
    global_down: bool,
}
impl State {
    fn down(&self) -> bool {
        self.window_down || self.global_down
    }
    /// What's listened for changed: the subscription restarts and reports
    /// again. Forget a hold neither source will now end.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// The call panel's note, `window` being the in-window key's label.
    pub fn hint(&self, held: bool, window: &str) -> String {
        match (&self.talk, held) {
            (Some(key), true) if self.global_down => {
                format!("{key} held · release to stop talking.")
            }
            (_, true) => format!("{window} held · release to stop talking."),
            (Some(key), false) => format!("Hold {key} to talk."),
            (None, false) => format!("Hold {window} to talk while Untethered is focused."),
        }
    }
}

impl crate::App {
    /// What to listen for desktop-wide (main.rs's subscription).
    pub(crate) fn global_shortcuts(&self) -> Global {
        let talk = self.push_to_talk();
        let trigger = |action| self.shortcut_combo(action).map(|combo| combo.trigger());
        Global {
            talk,
            talk_key: self.voice.talk_key.clone().filter(|_| talk),
            mute: trigger(Action::GlobalMute),
            deafen: trigger(Action::GlobalDeafen),
        }
    }

    /// A toggle in any app was bound, changed or cleared: the listener
    /// starts again, so a hold it was keeping ends here.
    pub(crate) fn restart_hotkeys(&mut self) {
        let _ = self.talk_key(Source::Window, false);
        let _ = self.talk_key(Source::Global, false);
        self.hotkeys.reset();
    }

    pub(crate) fn hotkey(&mut self, event: Event) -> Task<Msg> {
        match event {
            Event::Ready(bound) => {
                self.hotkeys.talk = bound.talk;
                self.hotkeys.mute = bound.mute;
                self.hotkeys.deafen = bound.deafen;
                self.hotkeys.live = true;
                Task::none()
            }
            Event::Unavailable(_) => {
                self.hotkeys.talk = None;
                self.hotkeys.mute = None;
                self.hotkeys.deafen = None;
                self.hotkeys.live = false;
                self.talk_key(Source::Global, false)
            }
            Event::Talk(down) => self.talk_key(Source::Global, down),
            // Not while a binding dialog listens: the key may be the one
            // being recorded.
            Event::ToggleMute | Event::ToggleDeafen if self.recording_shortcut() => Task::none(),
            // Before joining, they mute or deafen the call to come, as the
            // user panel's buttons do (calls plan U1).
            Event::ToggleMute => self.update(Msg::ToggleMic),
            Event::ToggleDeafen => self.update(Msg::ToggleDeafen),
        }
    }

    /// One source pressed or released the talk key. The gate only sees edges
    /// of both sources together, so a key both report (Right Ctrl on X11
    /// while focused) counts once, and a repeat can't reopen a gate that a
    /// manual mute closed during the hold.
    pub(crate) fn talk_key(&mut self, source: Source, down: bool) -> Task<Msg> {
        let keys = &mut self.hotkeys;
        let before = keys.down();
        match source {
            Source::Window => keys.window_down = down,
            Source::Global => keys.global_down = down,
        }
        let down = keys.down();
        let Some(call) = &self.call else {
            return Task::none();
        };
        if down == before || call.cancel.is_closed() {
            return Task::none();
        }
        call.audio.send_if_modified(|s| s.hold(down));
        match call.audio.borrow().release_due() {
            // The timer starts on the executor, not in `update`.
            Some(until) => Task::perform(
                async move { crate::desktop_call::time::sleep_until(until).await },
                move |()| Msg::TalkRelease(until),
            ),
            None => Task::none(),
        }
    }

    pub(crate) fn talk_release(&mut self, until: crate::desktop_call::time::Instant) {
        if let Some(call) = &self.call {
            call.audio.send_if_modified(|s| s.finish_release(until));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_call::TalkGate;

    fn voice_room_with_ptt() -> crate::App {
        let (commands, _backend) = async_channel::bounded(8);
        let mut app = crate::App::new(commands);
        app.voice.push_to_talk = true;
        app.start_voice("!room".into(), crate::desktop_call::Target::Channel);
        app
    }
    fn gate(app: &crate::App) -> TalkGate {
        app.call.as_ref().unwrap().audio.borrow().talk
    }
    fn release(app: &mut crate::App) {
        let until = app.call.as_ref().unwrap().audio.borrow().release_due();
        app.talk_release(until.expect("a pending release"));
    }

    #[test]
    fn a_global_hold_survives_focus_changes_and_releases_after_the_delay() {
        let mut app = voice_room_with_ptt();
        assert!(gate(&app) == TalkGate::Waiting);
        // X11 while focused: the window and XInput2 both see Right Ctrl.
        let _ = app.talk_key(Source::Global, true);
        let _ = app.talk_key(Source::Window, true);
        assert!(gate(&app) == TalkGate::Held);
        let _ = app.update(crate::Msg::WindowFocus(false));
        assert!(gate(&app) == TalkGate::Held);
        let _ = app.update(crate::Msg::WindowFocus(true));
        let _ = app.talk_key(Source::Global, false);
        // Capture stays open for the release delay, then closes.
        assert!(matches!(gate(&app), TalkGate::Releasing(_)));
        release(&mut app);
        assert!(gate(&app) == TalkGate::Waiting);
    }

    #[test]
    fn a_press_during_the_release_delay_keeps_talking() {
        let mut app = voice_room_with_ptt();
        let _ = app.talk_key(Source::Global, true);
        let _ = app.talk_key(Source::Global, false);
        let until = app
            .call
            .as_ref()
            .unwrap()
            .audio
            .borrow()
            .release_due()
            .unwrap();
        let _ = app.talk_key(Source::Global, true);
        app.talk_release(until);
        assert!(gate(&app) == TalkGate::Held);
    }

    #[test]
    fn focus_loss_ends_an_in_window_hold_even_with_a_global_backend() {
        // Wayland: the portal key is separate, so Right Ctrl's release in
        // another window would never arrive.
        let mut app = voice_room_with_ptt();
        let _ = app.hotkey(Event::Ready(Bound {
            talk: Some("Pause".into()),
            ..Bound::default()
        }));
        let _ = app.talk_key(Source::Window, true);
        let _ = app.update(crate::Msg::WindowFocus(false));
        release(&mut app);
        assert!(gate(&app) == TalkGate::Waiting);
        // Refocusing never reopens capture.
        let _ = app.update(crate::Msg::WindowFocus(true));
        assert!(gate(&app) == TalkGate::Waiting);
    }

    #[test]
    fn manual_mute_and_deafen_override_the_key_until_a_fresh_press() {
        let mut app = voice_room_with_ptt();
        let _ = app.hotkey(Event::Talk(true));
        let _ = app.hotkey(Event::ToggleMute);
        assert!(gate(&app) == TalkGate::Waiting);
        let _ = app.hotkey(Event::ToggleMute);
        // Still held, but unmuting needs a fresh press, even if the window
        // reports the same key now.
        let _ = app.talk_key(Source::Window, true);
        assert!(gate(&app) == TalkGate::Waiting);
        let _ = app.talk_key(Source::Window, false);
        let _ = app.hotkey(Event::Talk(false));
        let _ = app.hotkey(Event::Talk(true));
        assert!(gate(&app) == TalkGate::Held);
        // Deafen closes capture at once, without the release delay.
        let _ = app.hotkey(Event::ToggleDeafen);
        assert!(gate(&app) == TalkGate::Waiting);
    }

    #[test]
    fn hints_name_the_key_that_works() {
        let mut keys = State::default();
        let window = "Right Ctrl";
        assert_eq!(
            keys.hint(false, window),
            "Hold Right Ctrl to talk while Untethered is focused."
        );
        keys.talk = Some("Pause".into());
        assert_eq!(keys.hint(false, window), "Hold Pause to talk.");
        keys.window_down = true;
        assert_eq!(
            keys.hint(true, window),
            "Right Ctrl held · release to stop talking."
        );
        keys.global_down = true;
        assert_eq!(
            keys.hint(true, window),
            "Pause held · release to stop talking."
        );
    }

    #[test]
    fn keys_are_named_as_triggers_and_matched_in_the_window() {
        use iced::keyboard::{
            Key, Modifiers,
            key::{Code, Named, Physical},
        };
        let code = Physical::Code;
        assert_eq!(
            name(&Key::Named(Named::Control), code(Code::ControlRight)).as_deref(),
            Some("Control_R")
        );
        assert_eq!(
            name(&Key::Named(Named::F9), code(Code::F9)).as_deref(),
            Some("F9")
        );
        assert_eq!(
            name(&Key::Character("T".into()), code(Code::KeyT)).as_deref(),
            Some("t")
        );
        assert_eq!(
            name(&Key::Named(Named::Escape), code(Code::Escape)),
            None,
            "Escape cancels the dialog instead"
        );
        assert_eq!(
            combine("t", Modifiers::CTRL | Modifiers::SHIFT),
            "CTRL+SHIFT+t"
        );
        assert_eq!(label("CTRL+SHIFT+t"), "Ctrl+Shift+T");
        // A combination presses with its modifiers and releases with its key.
        assert!(hits("CTRL+t", "t", Modifiers::CTRL, true));
        assert!(!hits("CTRL+t", "t", Modifiers::empty(), true));
        assert!(hits("CTRL+t", "t", Modifiers::empty(), false));
        assert!(!hits("CTRL+t", "u", Modifiers::CTRL, true));
        // A modifier alone: holding it sets its own modifier.
        assert!(hits("Control_R", "Control_R", Modifiers::CTRL, true));
        assert!(!hits("Control_R", "Control_L", Modifiers::CTRL, true));
        assert_eq!(window_key(Some("F9")), "F9");
    }

    #[test]
    fn toggles_in_any_app_are_listened_for_only_once_bound() {
        let ids = |g: &Global| shortcuts(g).iter().map(|s| s.id).collect::<Vec<_>>();
        let off = Global::default();
        assert!(!off.any() && ids(&off).is_empty());
        let talk = Global {
            talk: true,
            ..Global::default()
        };
        assert_eq!(ids(&talk), [TALK]);
        let toggles = Global {
            mute: Some("F7".into()),
            deafen: Some("CTRL+ALT+d".into()),
            ..Global::default()
        };
        assert!(toggles.any());
        assert_eq!(ids(&toggles), [MUTE, DEAFEN]);
        let list = shortcuts(&toggles);
        assert_eq!(list[0].trigger, "F7");
        #[cfg(target_os = "linux")]
        assert_eq!(list[0].portal, "F7");
        assert_eq!(list[1].trigger, "CTRL+ALT+d");
        // The App asks for what the Keybinds page bound, and push to talk's
        // key only while it's the input mode.
        let (commands, _backend) = async_channel::bounded(8);
        let mut app = crate::App::new(commands);
        app.voice.talk_key = Some("F9".into());
        assert_eq!(app.global_shortcuts(), Global::default());
        app.shortcuts.keys.set(
            Action::GlobalMute,
            crate::keybinds::Combo::parse("CTRL+ALT+m"),
        );
        app.voice.push_to_talk = true;
        assert_eq!(
            app.global_shortcuts(),
            Global {
                talk: true,
                talk_key: Some("F9".into()),
                mute: Some("CTRL+ALT+m".into()),
                deafen: None,
            }
        );
    }

    #[test]
    fn a_toggle_from_another_app_mutes_before_joining_and_during_the_call() {
        let (commands, _backend) = async_channel::bounded(8);
        let mut app = crate::App::new(commands);
        let _ = app.hotkey(Event::ToggleMute);
        assert!(app.local_audio.muted, "pre-muted, as the user panel does");
        app.start_voice("!room".into(), crate::desktop_call::Target::Channel);
        let mode = || app.call.as_ref().unwrap().audio.borrow().clone();
        assert!(mode().muted, "the call starts muted");
        let _ = app.hotkey(Event::ToggleMute);
        assert!(!app.call.as_ref().unwrap().audio.borrow().muted);
        let _ = app.hotkey(Event::ToggleDeafen);
        let mode = app.call.as_ref().unwrap().audio.borrow().clone();
        assert!(mode.deafened && app.local_audio.deafened);
        // Not while a binding dialog listens for that very key.
        (app.account, app.logged_in, app.verified) = (true, true, true);
        app.settings_page = crate::view::user_settings::Page::Keybinds;
        app.shortcuts.recording = Some(crate::shortcuts::Recording::new(Action::GlobalDeafen));
        let _ = app.hotkey(Event::ToggleDeafen);
        assert!(app.local_audio.deafened);
    }
}
