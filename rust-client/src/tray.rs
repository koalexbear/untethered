//! The system tray (ROADMAP N6), as on Discord: an icon with an unread and
//! mention badge and the call's state, a menu with Open, Mute, Deafen, Do Not
//! Disturb and Quit, and closing the window to the tray so sync,
//! notifications, ringing and calls carry on. A StatusNotifierItem on Linux
//! (`tray/linux.rs`), the notification area on Windows (`tray/windows.rs`).
//! Browsers have no tray, so none of this is built for the web.
//!
//! Wayland can't hide a window, so "closing to the tray" really closes it and
//! the tray opens a new one: on the desktop the app is an iced daemon that may
//! have no window (main.rs). Everything the window shows lives in `App`, so
//! only widget state such as scroll offsets and focus starts over. The new
//! window gets the old one's size, and its place where the desktop lets an app
//! choose (X11, Windows).
//!
//! A tray click while the window is open brings that window forward where it
//! is. Wayland allows that only with the xdg-activation token of the click,
//! which Plasma's tray hands over; without one the window opens anew in front
//! instead. On X11 the window manager decides whether it comes forward.
#[cfg(target_os = "linux")]
mod activation;
mod autostart;
mod icon;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    //! No tray on other systems yet: closing the window quits.
    #[derive(Clone)]
    pub struct Link;
    impl Link {
        pub fn show(&self, _: super::Snapshot) -> iced::Task<crate::Msg> {
            iced::Task::none()
        }
    }
    impl Link {
        pub fn shutdown(&self) {}
    }
    pub async fn start(_: async_channel::Sender<super::Event>, _: bool) -> Option<Link> {
        None
    }
}
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(windows)]
use windows as platform;

use crate::{App, Msg, rooms::Room};
use iced::{Point, Size, Task, window};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::Duration};

pub use autostart::HIDDEN_FLAG;

/// Settings kept on this computer, in the profile directory: unlike read
/// receipts they describe this desktop, not the Matrix account.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Closing the window keeps Untethered running in the tray.
    pub close_to_tray: bool,
}
impl Default for Settings {
    fn default() -> Self {
        // On by default, as on Discord.
        Self {
            close_to_tray: true,
        }
    }
}
impl Settings {
    fn path() -> Option<PathBuf> {
        let root = crate::engine::profile_root().ok();
        #[cfg(windows)]
        let root = root
            .or_else(|| std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("Untethered")));
        Some(root?.join("desktop.json"))
    }
    fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
    fn save(self) -> Result<(), &'static str> {
        const FAILED: &str = "Couldn’t save the setting in the profile directory.";
        let path = Self::path().ok_or(FAILED)?;
        let dir = path.parent().ok_or(FAILED)?;
        std::fs::create_dir_all(dir).map_err(|_| FAILED)?;
        // Replace the file whole, so a crash never leaves half a file.
        let next = path.with_extension("json.new");
        std::fs::write(&next, serde_json::to_vec_pretty(&self).map_err(|_| FAILED)?)
            .map_err(|_| FAILED)?;
        std::fs::rename(&next, &path).map_err(|_| FAILED)
    }
}

/// Where the main window was when it last closed, to open it there again.
/// Wayland tells an app neither where its window is nor lets it choose, so
/// there only the size and whether it was maximised come back.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    size: Size,
    position: Option<Point>,
    maximized: bool,
}
impl Place {
    /// The place to keep now that the window was `now`: a maximised window
    /// comes back maximised, over the size and place it had before.
    fn remember(before: Option<Place>, now: Place) -> Place {
        match before {
            _ if !now.maximized => now,
            Some(before) => Place {
                maximized: true,
                ..before
            },
            None => Place {
                size: crate::main_window().size,
                position: None,
                maximized: true,
            },
        }
    }
}
/// The main window's settings, at its remembered place.
fn settings(place: Option<Place>) -> window::Settings {
    let mut settings = crate::main_window();
    if let Some(place) = place {
        settings.size = place.size;
        settings.maximized = place.maximized;
        if let Some(at) = place.position {
            settings.position = window::Position::Specific(at);
        }
    }
    settings
}
/// Ask where the window is, then send what `then` makes of it.
fn place_of(id: window::Id, then: impl Fn(Place) -> Event + Copy + Send + 'static) -> Task<Msg> {
    window::is_maximized(id).then(move |maximized| {
        window::size(id).then(move |size| {
            window::position(id).map(move |position| {
                Msg::Tray(then(Place {
                    size,
                    position,
                    maximized,
                }))
            })
        })
    })
}
/// Ask the desktop to bring the open window forward, restored if minimised.
/// With `reopen`, a window Wayland can't raise (no token came with the
/// click) opens anew in front instead.
fn raise(id: window::Id, token: Option<String>, reopen: bool) -> Task<Msg> {
    let restore = window::minimize(id, false);
    #[cfg(target_os = "linux")]
    {
        use activation::Raised;
        let raised = window::run(id, move |w| activation::raise(w, token));
        restore.chain(raised.then(move |raised| match raised {
            // The compositor raises it.
            Raised::Sent => Task::none(),
            // winit asks the X11 window manager, which decides.
            Raised::NotWayland => window::gain_focus(id),
            Raised::Stuck if reopen => place_of(id, move |place| Event::Reopen(id, place)),
            Raised::Stuck => Task::none(),
        }))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (token, reopen);
        restore.chain(window::gain_focus(id))
    }
}

/// Whether a tray is showing the icon.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Host {
    /// Still asking the desktop.
    #[default]
    Starting,
    Ready,
    /// The desktop has no tray (no StatusNotifierItem host), or it went away.
    Missing,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OnClose {
    Hide,
    Quit,
}
/// What closing the window does. Only hide it while a tray shows the icon,
/// so Untethered never keeps running where nobody can see it, and quit once
/// the engine has stopped: a tray icon for a dead client helps nobody.
pub fn on_close(settings: Settings, host: Host, running: bool) -> OnClose {
    if settings.close_to_tray && host == Host::Ready && running {
        OnClose::Hide
    } else {
        OnClose::Quit
    }
}
/// Whether the window must come back on its own: the tray went away (or never
/// came up for a start at sign-in), or the engine stopped and its error needs
/// reading. Not while quitting.
pub fn must_show(window_open: bool, quitting: bool, host: Host, running: bool) -> bool {
    !window_open && !quitting && (host == Host::Missing || !running)
}

/// The unread state the icon shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Badge {
    #[default]
    None,
    Unread,
    Mentions(u64),
}
impl Badge {
    /// Unread rooms and their mentions, by the server rail's rules (view.rs,
    /// `Mark`): spaces don't count, and every unread direct message counts as
    /// a mention, as on Discord.
    pub fn of<'a>(rooms: impl IntoIterator<Item = &'a Room>) -> Self {
        let mut unread = false;
        let mut mentions = 0;
        for r in rooms.into_iter().filter(|r| !r.space && r.unread) {
            unread = true;
            mentions += if r.dm {
                r.read.messages.max(r.read.highlights)
            } else {
                r.read.highlights
            };
        }
        match (mentions, unread) {
            (0, false) => Self::None,
            (0, true) => Self::Unread,
            (n, _) => Self::Mentions(n),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Call {
    /// The room or person, as the call dock names it.
    pub place: String,
    pub muted: bool,
    pub deafened: bool,
}

/// Everything the tray shows. The platform side redraws when it changes.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Snapshot {
    pub badge: Badge,
    pub call: Option<Call>,
    /// Who is calling, while an incoming call rings.
    pub ringing: Option<String>,
    /// None while Do Not Disturb can't be changed: signed out, or the
    /// homeserver's rule isn't one Untethered can switch.
    pub dnd: Option<bool>,
}
impl Snapshot {
    /// The tooltip's lines under the app's name.
    pub fn summary(&self) -> String {
        let mut lines = Vec::new();
        if let Some(caller) = &self.ringing {
            lines.push(format!("Incoming call from {caller}"));
        }
        if let Some(c) = &self.call {
            let state = if c.deafened {
                " (deafened)"
            } else if c.muted {
                " (muted)"
            } else {
                ""
            };
            lines.push(format!("In a call: {}{state}", c.place));
        }
        match self.badge {
            Badge::Mentions(1) => lines.push("1 mention".into()),
            Badge::Mentions(n) => lines.push(format!("{n} mentions")),
            Badge::Unread => lines.push("Unread messages".into()),
            Badge::None => {}
        }
        if self.dnd == Some(true) {
            lines.push("Do Not Disturb".into());
        }
        lines.join("\n")
    }
}

/// What the tray and the settings page send the app.
#[derive(Clone)]
pub enum Event {
    /// The tray came up, or the desktop has none.
    Started(Option<platform::Link>),
    /// The desktop's tray went away (false) or came back. Windows puts the
    /// icon back itself when Explorer restarts.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Host(bool),
    /// Show the window. The xdg-activation token of the click, where the
    /// tray sent one, lets it come forward on Wayland.
    Open(Option<String>),
    /// Untethered was launched again (instance.rs).
    Launched(crate::instance::Launch),
    Mute,
    Deafen,
    Dnd,
    /// Answer the ringing call, with the click's token as for `Open`.
    /// Windows has no calls yet.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Answer(Option<String>),
    Decline,
    Quit,
    /// Quitting took too long: exit anyway.
    Exit,
    CloseToTray(bool),
    StartAtLogin(bool),
    Saved(Change, Result<(), &'static str>),
    /// The window closing to the tray was here.
    Placed(Place),
    /// Close the window to the tray, now that its place is known.
    Hide(window::Id),
    /// Open this window anew in front, at the place it was: Wayland can't
    /// raise it.
    #[cfg(target_os = "linux")]
    Reopen(window::Id, Place),
}
#[derive(Clone, Copy)]
pub enum Change {
    CloseToTray(bool),
    StartAtLogin(bool),
}

#[derive(Default)]
pub struct Tray {
    pub settings: Settings,
    /// This computer starts Untethered at sign-in: the autostart entry or the
    /// Run key is the record, so removing it in the desktop's own settings
    /// shows here too.
    pub start_at_login: bool,
    /// A setting is being written.
    pub saving: bool,
    /// Why the last change to a setting didn't save.
    pub note: Option<&'static str>,
    pub host: Host,
    link: Option<platform::Link>,
    shown: Option<Snapshot>,
    /// The main window, None while Untethered is in the tray.
    window: Option<window::Id>,
    /// Where it was when it last closed.
    place: Option<Place>,
    /// Started at sign-in: stay in the tray once it shows the icon.
    hidden_start: bool,
}

impl App {
    /// Load the settings, open the window unless this is a start at sign-in,
    /// and put the icon in the tray.
    pub fn boot_tray(
        &mut self,
        launches: Option<async_channel::Receiver<crate::instance::Launch>>,
    ) -> Task<Msg> {
        self.tray.settings = Settings::load();
        self.tray.start_at_login = autostart::enabled();
        self.tray.hidden_start = std::env::args().any(|a| a == HIDDEN_FLAG);
        let (tx, rx) = async_channel::unbounded();
        let start = Task::perform(platform::start(tx, self.tray.hidden_start), |link| {
            Msg::Tray(Event::Started(link))
        });
        let window = if self.tray.hidden_start {
            Task::none()
        } else {
            self.open_window()
        };
        let launched = launches.map_or_else(Task::none, |launches| {
            Task::run(launches, |launch| Msg::Tray(Event::Launched(launch)))
        });
        Task::batch([window, start, Task::run(rx, Msg::Tray), launched])
    }
    pub fn tray_event(&mut self, event: Event) -> Task<Msg> {
        match event {
            Event::Started(link) => {
                self.tray.host = if link.is_some() {
                    Host::Ready
                } else {
                    Host::Missing
                };
                self.tray.link = link;
                self.tray.shown = None;
            }
            Event::Host(up) => {
                self.tray.host = if up { Host::Ready } else { Host::Missing };
                // A panel that comes back starts with a blank item.
                self.tray.shown = None;
            }
            Event::Open(token) => return self.show_window(token),
            // Launching Untethered again shows this one, as Open does. While
            // it quits, the new launch waits and then starts afresh.
            Event::Launched(launch) => {
                launch.answer(!self.closing);
                if !self.closing {
                    return self.open_window();
                }
            }
            #[cfg(target_os = "linux")]
            Event::Mute => return self.update(Msg::ToggleMic),
            #[cfg(target_os = "linux")]
            Event::Deafen => return self.update(Msg::ToggleDeafen),
            #[cfg(target_os = "linux")]
            Event::Dnd => {
                if let Some(on) = self.alerts.dnd {
                    return self.update(Msg::SetDnd(!on));
                }
            }
            #[cfg(target_os = "linux")]
            Event::Answer(_) | Event::Decline => {
                let accept = matches!(event, Event::Answer(_));
                if let Some((offer, _)) = &self.inbox.ringing {
                    let id = offer.event.clone();
                    let answer = if accept {
                        crate::incoming::Answer::Accept
                    } else {
                        crate::incoming::Answer::Decline
                    };
                    let decided = self.update(Msg::DecideRing(id, answer));
                    // The call opens in the window, as answering on Discord does.
                    return match event {
                        Event::Answer(token) => Task::batch([decided, self.show_window(token)]),
                        _ => decided,
                    };
                }
            }
            #[cfg(not(target_os = "linux"))]
            Event::Mute | Event::Deafen | Event::Dnd | Event::Answer(_) | Event::Decline => {}
            Event::Quit => return self.leave(),
            Event::Exit => return iced::exit(),
            Event::CloseToTray(on) => return self.save_tray_setting(Change::CloseToTray(on)),
            Event::StartAtLogin(on) => return self.save_tray_setting(Change::StartAtLogin(on)),
            Event::Saved(change, result) => {
                self.tray.saving = false;
                self.tray.note = result.err();
                if result.is_ok() {
                    match change {
                        Change::CloseToTray(on) => self.tray.settings.close_to_tray = on,
                        Change::StartAtLogin(on) => self.tray.start_at_login = on,
                    }
                }
            }
            Event::Placed(place) => self.tray.place = Some(Place::remember(self.tray.place, place)),
            Event::Hide(id) => {
                if self.tray.window == Some(id) {
                    return self.close_to_tray(id);
                }
            }
            #[cfg(target_os = "linux")]
            Event::Reopen(id, place) => {
                if self.tray.window == Some(id) && !self.closing {
                    self.tray.place = Some(Place::remember(self.tray.place, place));
                    self.tray.window = None;
                    return Task::batch([self.open_window(), window::close(id)]);
                }
            }
        }
        Task::none()
    }
    fn save_tray_setting(&mut self, change: Change) -> Task<Msg> {
        if self.tray.saving {
            return Task::none();
        }
        self.tray.saving = true;
        let mut settings = self.tray.settings;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || match change {
                    Change::CloseToTray(on) => {
                        settings.close_to_tray = on;
                        settings.save()
                    }
                    Change::StartAtLogin(on) => autostart::set(on),
                })
                .await
                .unwrap_or(Err("Couldn’t save the setting."))
            },
            move |result| Msg::Tray(Event::Saved(change, result)),
        )
    }
    /// The window's close button: to the tray, or quit.
    pub fn close_requested(&mut self) -> Task<Msg> {
        match on_close(self.tray.settings, self.tray.host, !self.stopped) {
            OnClose::Hide if !self.closing => self.hide_window(),
            _ => self.leave(),
        }
    }
    /// Quit from the tray or the window. The icon goes at once, and a call
    /// that won't end can't keep an unseen Untethered running for long.
    fn leave(&mut self) -> Task<Msg> {
        self.stop_playback();
        if let Some(link) = self.tray.link.take() {
            link.shutdown();
        }
        let deadline = Task::perform(tokio::time::sleep(Duration::from_secs(10)), |_| {
            Msg::Tray(Event::Exit)
        });
        Task::batch([self.quit(), deadline])
    }
    fn hide_window(&mut self) -> Task<Msg> {
        let Some(id) = self.tray.window else {
            return Task::none();
        };
        // Note where it is first, to open it there again. It shows as it is
        // until then.
        place_of(id, Event::Placed).chain(Task::done(Msg::Tray(Event::Hide(id))))
    }
    fn close_to_tray(&mut self, id: window::Id) -> Task<Msg> {
        self.tray.window = None;
        // Playback would go on with nothing on screen; call video pauses.
        self.stop_playback();
        #[cfg(target_os = "linux")]
        self.hide_video();
        self.context_menu.open = None;
        // Nobody is reading now: alerts for the open room come back, and
        // push-to-talk held in the window lets go.
        let unfocused = self.update(Msg::WindowFocus(false));
        Task::batch([unfocused, window::close(id)])
    }
    /// Stop what plays in the timeline or the viewer, or is loading to play,
    /// and remove its decrypted copy.
    fn stop_playback(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        self.stop_inline();
        self.close_viewer();
    }
    /// Show the window: open it from the tray, or bring the open one forward
    /// where it is (restored if minimised).
    pub fn open_window(&mut self) -> Task<Msg> {
        self.show_window(None)
    }
    /// `open_window` for a click that came with an xdg-activation token: a
    /// tray click on Plasma, or a desktop notification's.
    pub fn show_window(&mut self, token: Option<String>) -> Task<Msg> {
        let Some(id) = self.tray.window else {
            let opened = self.open_new_window();
            return match (token, self.tray.window) {
                // The token makes sure the new window gets the focus too.
                (Some(token), Some(id)) => opened.chain(raise(id, Some(token), false)),
                _ => opened,
            };
        };
        raise(id, token, !self.focused)
    }
    fn open_new_window(&mut self) -> Task<Msg> {
        let (id, opened) = window::open(settings(self.tray.place));
        self.tray.window = Some(id);
        // The new window's timeline starts at the newest messages, so the
        // reading position follows; a message jumped to is scrolled to again.
        let anchor = self.reveal_jump().unwrap_or_else(|| {
            self.timeline_end = None;
            self.scrolled_away = false;
            self.scrolled_far = false;
            Task::none()
        });
        opened.discard().chain(anchor)
    }
    /// The window is open (not only in the tray).
    #[cfg_attr(test, allow(dead_code))]
    pub fn window_open(&self) -> bool {
        self.tray.window.is_some()
    }
    /// The main window, while it's open: not a popped-out stream's
    /// (popout.rs).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn main_window_id(&self) -> Option<window::Id> {
        self.tray.window
    }
    /// Bring the window back if it must, and send the tray what changed.
    /// Runs after every update.
    pub fn sync_tray(&mut self) -> Task<Msg> {
        let show = if must_show(
            self.tray.window.is_some(),
            self.closing,
            self.tray.host,
            !self.stopped,
        ) {
            self.open_window()
        } else {
            Task::none()
        };
        let now = self.tray_snapshot();
        #[cfg(target_os = "linux")]
        if let Some(tx) = &self.control_state {
            self.publish_control(tx, &now);
        }
        let Some(link) = &self.tray.link else {
            return show;
        };
        if self.tray.shown.as_ref() == Some(&now) {
            return show;
        }
        self.tray.shown = Some(now.clone());
        Task::batch([show, link.show(now)])
    }
    pub(super) fn tray_snapshot(&self) -> Snapshot {
        #[cfg(target_os = "linux")]
        let (call, ringing, dnd) = {
            let name = |room: &str| {
                self.live
                    .list
                    .get(room)
                    .map_or_else(|| "a room".to_owned(), |r| r.name.clone())
            };
            let call = self.call.as_ref().map(|c| {
                let mode = c.audio.borrow();
                Call {
                    place: name(&c.room),
                    muted: mode.muted,
                    deafened: mode.deafened,
                }
            });
            let ringing = self
                .inbox
                .ringing
                .as_ref()
                .map(|(offer, _)| offer.name.clone());
            let dnd = self
                .alerts
                .dnd
                .filter(|_| self.connected && self.logged_in && self.verified);
            (call, ringing, dnd)
        };
        // Calls and notifications are Linux-only so far.
        #[cfg(not(target_os = "linux"))]
        let (call, ringing, dnd) = (None, None, None);
        Snapshot {
            badge: if self.logged_in {
                Badge::of(self.live.list.values())
            } else {
                Badge::None
            },
            call,
            ringing,
            dnd,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(dm: bool, unread: bool, messages: u64, highlights: u64) -> Room {
        let mut r = Room {
            dm,
            unread,
            ..Default::default()
        };
        r.read.messages = messages;
        r.read.highlights = highlights;
        r
    }

    #[test]
    fn closing_hides_only_while_a_tray_shows_the_icon() {
        let on = Settings::default();
        assert!(on.close_to_tray, "on by default, as on Discord");
        assert_eq!(on_close(on, Host::Ready, true), OnClose::Hide);
        let off = Settings {
            close_to_tray: false,
        };
        assert_eq!(on_close(off, Host::Ready, true), OnClose::Quit);
        // No tray host, or not yet known: quitting beats an invisible app.
        assert_eq!(on_close(on, Host::Missing, true), OnClose::Quit);
        assert_eq!(on_close(on, Host::Starting, true), OnClose::Quit);
        // The engine stopped: nothing left to keep running.
        assert_eq!(on_close(on, Host::Ready, false), OnClose::Quit);
    }

    #[test]
    fn the_window_comes_back_when_nothing_else_shows_untethered() {
        // Hidden in a working tray: stay there.
        assert!(!must_show(false, false, Host::Ready, true));
        // A start at sign-in waits for the tray's answer.
        assert!(!must_show(false, false, Host::Starting, true));
        // The tray went away or never came: show the window.
        assert!(must_show(false, false, Host::Missing, true));
        // The engine stopped while hidden: show its error.
        assert!(must_show(false, false, Host::Ready, false));
        // Already open, or on the way out: nothing to do.
        assert!(!must_show(true, false, Host::Missing, false));
        assert!(!must_show(false, true, Host::Missing, false));
    }

    #[test]
    fn badge_follows_unread_rooms_and_counts_direct_messages_as_mentions() {
        assert_eq!(Badge::of([]), Badge::None);
        // Counts on a read room don't show.
        assert_eq!(Badge::of([&room(false, false, 4, 2)]), Badge::None);
        assert_eq!(Badge::of([&room(false, true, 4, 0)]), Badge::Unread);
        let rooms = [
            room(false, true, 9, 2),
            // Every unread direct message is a mention.
            room(true, true, 3, 1),
            room(false, true, 1, 0),
        ];
        assert_eq!(Badge::of(&rooms), Badge::Mentions(5));
        // Spaces carry their children's state; they don't count again.
        let space = Room {
            space: true,
            ..room(false, true, 7, 7)
        };
        assert_eq!(Badge::of([&space]), Badge::None);
    }

    #[test]
    fn signed_out_shows_no_badge_and_a_live_room_does() {
        let (tx, _) = async_channel::bounded(1);
        let mut app = App::new(tx);
        // The signed-out preview's demo rooms have unread ones.
        assert_eq!(app.tray_snapshot().badge, Badge::None);
        app.logged_in = true;
        app.live.list.insert("!r".into(), room(false, true, 2, 1));
        assert_eq!(app.tray_snapshot().badge, Badge::Mentions(1));
    }

    #[cfg(any(target_os = "linux", windows))]
    #[tokio::test]
    async fn closing_to_the_tray_and_quitting_stop_both_players() {
        use crate::{inline_player::Source, media::Media, viewer::tests};
        let clip = serde_json::json!({
            "msgtype": "m.video", "url": "mxc://h/1", "body": "clip.mp4",
            "info": {"w": 320, "h": 180, "mimetype": "video/mp4", "size": 20}
        });
        for quit in [false, true] {
            for viewer in [false, true] {
                let mut video = tests::picture(1, "@mira:h", 1000);
                video.media = Some(clip.clone());
                let (mut app, _commands) = tests::room_with(vec![video]);
                let _ = app.open_window();
                let _task = if viewer {
                    app.open_viewer("$1".into())
                } else {
                    let media = Media::parse(&clip).unwrap();
                    app.play_inline("$1".into(), Source::Attachment(media))
                };
                assert_eq!(app.viewer.is_some(), viewer);
                assert_eq!(app.inline_player.is_some(), !viewer);
                let _ = app.tray_event(if quit {
                    Event::Quit
                } else {
                    Event::Hide(app.main_window_id().unwrap())
                });
                assert!(
                    app.viewer.is_none() && app.inline_player.is_none(),
                    "played on: quit {quit}, viewer {viewer}"
                );
            }
        }
    }

    #[test]
    fn summary_names_the_ring_the_call_and_the_badge() {
        let s = Snapshot {
            badge: Badge::Mentions(3),
            call: Some(Call {
                place: "general".into(),
                muted: true,
                deafened: false,
            }),
            ringing: Some("Mira".into()),
            dnd: Some(true),
        };
        assert_eq!(
            s.summary(),
            "Incoming call from Mira\nIn a call: general (muted)\n3 mentions\nDo Not Disturb"
        );
        assert_eq!(Snapshot::default().summary(), "");
        let one = Snapshot {
            badge: Badge::Mentions(1),
            ..Default::default()
        };
        assert_eq!(one.summary(), "1 mention");
    }

    #[test]
    fn the_window_opens_again_where_it_closed() {
        let first = settings(None);
        assert_eq!(first.size, crate::main_window().size);
        assert!(matches!(first.position, window::Position::Default));
        assert!(!first.maximized);
        // X11 and Windows say where it was; Wayland doesn't.
        let x11 = Place {
            size: Size::new(900., 640.),
            position: Some(Point::new(300., 40.)),
            maximized: false,
        };
        let wayland = Place {
            position: None,
            ..x11
        };
        let s = settings(Some(x11));
        assert_eq!(s.size, x11.size);
        assert!(matches!(s.position, window::Position::Specific(p) if p == Point::new(300., 40.)));
        assert!(matches!(
            settings(Some(wayland)).position,
            window::Position::Default
        ));
        // Maximised, it comes back maximised over the size and place it had.
        let full = Place {
            size: Size::new(1920., 1050.),
            position: Some(Point::new(0., 0.)),
            maximized: true,
        };
        let kept = Place::remember(Some(x11), full);
        assert_eq!(
            kept,
            Place {
                maximized: true,
                ..x11
            }
        );
        let s = settings(Some(kept));
        assert!(s.maximized);
        assert_eq!(s.size, x11.size);
        // Maximised from the start: the default size beneath.
        let first = Place::remember(None, full);
        assert!(first.maximized && first.position.is_none());
        assert_eq!(first.size, crate::main_window().size);
        // Restored again, it keeps where it is now.
        let moved = Place {
            position: Some(Point::new(10., 20.)),
            ..x11
        };
        assert_eq!(Place::remember(Some(kept), moved), moved);
    }

    #[test]
    fn settings_read_missing_fields_as_defaults() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings::default());
        let s: Settings = serde_json::from_str(r#"{"close_to_tray":false}"#).unwrap();
        assert!(!s.close_to_tray);
    }
}
