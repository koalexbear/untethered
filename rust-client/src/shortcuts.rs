//! Discord's keyboard shortcuts (ROADMAP N9 and S1), each one rebindable on
//! User Settings' Keybinds page; keybinds.rs has the combinations, their
//! defaults and where they're kept. They work while typing too.
//!
//! Alt+↓ and ↑ open the next and previous channel, Ctrl+Alt+↓ and ↑ the next
//! and previous server; Alt+Shift+↓ and ↑ the next and previous unread
//! channel, and with Ctrl the next and previous one with mentions;
//! Shift+Escape marks the open server read; Ctrl+I opens the mentions inbox,
//! Ctrl+P the pinned messages, Ctrl+U the member list, Ctrl+F search; Ctrl+E
//! the emoji picker, Ctrl+Shift+U the file chooser; Ctrl+Shift+M and D toggle
//! mute and deafen; Ctrl+K finds a conversation; Ctrl+/ lists every shortcut.
//!
//! "Next" follows what's on screen: down the open server's channel list (text
//! channels, then direct messages), then, for unread ones, on through the
//! servers below it in the rail, around to the top and back. Voice channels
//! are skipped, because opening one joins its call.
use crate::{
    App, Msg, Section, context_menu,
    keybinds::{Action, Combo, Group, refusal},
    switcher,
};
use iced::{
    Subscription, Task,
    keyboard::{self, Key, key::Named},
};

#[derive(Default)]
pub struct Shortcuts {
    /// Ctrl+/'s list is on screen.
    pub open: bool,
    /// The combinations, as changed on the Keybinds page.
    pub keys: crate::keybinds::Keybinds,
    /// The Keybinds page's binding dialog, while it listens.
    pub recording: Option<Recording>,
    /// Why the last change didn't happen or wasn't saved.
    pub note: Option<String>,
}

/// The binding dialog, listening for a shortcut's new combination.
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub action: Action,
    /// Why the last combination pressed wasn't taken.
    pub note: Option<String>,
}

impl Recording {
    pub fn new(action: Action) -> Self {
        Self { action, note: None }
    }
}

/// A key press a shortcut could have.
#[derive(Clone, Debug, PartialEq)]
pub struct Press {
    pub combo: Combo,
    /// The key is where / is on a US keyboard, whatever it types here.
    pub slash: bool,
    pub repeat: bool,
}

#[derive(Clone, Debug)]
pub enum Input {
    /// A key went down that a shortcut may have.
    Press(Press),
    /// Close Ctrl+/'s list.
    Close,
    /// Open the binding dialog for a shortcut, or close it.
    Record(Option<Action>),
    /// The binding dialog heard a key: its name (None for one a shortcut
    /// can't use) and the modifiers held.
    Recorded(Option<String>, keyboard::Modifiers),
    /// Back to the default combination.
    Reset(Action),
    /// No combination at all.
    Clear(Action),
}

/// The keys a shortcut can have, also while a text field has focus. Only
/// those reach `update`: keys that type nothing, or any key with Ctrl, Alt
/// or Super, or Shift+Escape.
fn presses() -> Subscription<Msg> {
    iced::event::listen_with(|event, _, _| {
        let iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            physical_key,
            repeat,
            ..
        }) = event
        else {
            return None;
        };
        let combo = Combo::press(&key, physical_key, modifiers)?;
        let slash = physical_key == keyboard::key::Physical::Code(keyboard::key::Code::Slash);
        // Some layouts type / with Shift: the key in /'s place counts too.
        let slashed = slash && modifiers.command();
        (combo.may_bind() || slashed).then(|| {
            Msg::Shortcut(Input::Press(Press {
                combo,
                slash,
                repeat,
            }))
        })
    })
}

/// Every key while the binding dialog listens, Escape aside: it cancels.
fn recorder() -> Subscription<Msg> {
    iced::event::listen_with(|event, _, _| match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            repeat: false,
            ..
        }) if key != Key::Named(Named::Escape) => Some(Msg::Shortcut(Input::Recorded(
            crate::keybinds::name(&key, physical_key),
            modifiers,
        ))),
        _ => None,
    })
}

/// Push to talk's row, which the views show with the key it's set to.
#[cfg(target_os = "linux")]
pub const PUSH_TO_TALK: &str = "Push to talk, in this window";

/// What a row of the list is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A shortcut the Keybinds page can change.
    Action(Action),
    /// Push to talk, which has its own recorder.
    #[cfg(target_os = "linux")]
    Talk,
    /// A key the app keeps.
    Fixed,
}

/// One row of Ctrl+/'s list and the Keybinds page.
#[derive(Clone, Debug)]
pub struct Row {
    pub title: &'static str,
    /// Each way of doing it, as keycaps; none while it isn't set.
    pub ways: Vec<Vec<String>>,
    pub kind: Kind,
}

/// Keys that aren't rebound, by group.
fn fixed(group: &str) -> Vec<(&'static str, &'static [&'static str])> {
    match group {
        "NAVIGATION" => vec![
            ("Scroll the messages", &["PgUp", "PgDn"][..]),
            ("Close a menu or dialog", &["Esc"]),
            ("Open a context menu", &["Shift+F10", "Menu"]),
            ("Move between controls", &["Tab", "Shift+Tab"]),
        ],
        "MESSAGES" => vec![
            ("Send the message", &["Enter"][..]),
            ("New line", &["Shift+Enter"]),
            ("Edit your last message", &["↑"]),
        ],
        "MEDIA VIEWER" => vec![
            ("Previous or next picture", &["←", "→"][..]),
            #[cfg(target_os = "linux")]
            ("Play or pause a video", &["Space"]),
        ],
        _ => Vec::new(),
    }
}

/// The groups the list shows, with each one's shortcuts. The Keybinds page
/// puts Calls first, under push to talk.
pub const GROUPS: &[(&str, Option<Group>)] = &[
    ("NAVIGATION", Some(Group::Navigation)),
    ("MESSAGES", Some(Group::Messages)),
    ("MEDIA VIEWER", None),
    #[cfg(target_os = "linux")]
    ("CALLS", Some(Group::Calls)),
];

impl App {
    /// Push to talk's key, which no other shortcut may have.
    pub fn talk_combo(&self) -> Option<Combo> {
        #[cfg(target_os = "linux")]
        return Combo::parse(&crate::hotkeys::window_key(self.voice.talk_key.as_deref()));
        #[cfg(not(target_os = "linux"))]
        None
    }

    /// Why push to talk can't have `trigger`: another shortcut has it.
    #[cfg(target_os = "linux")]
    pub fn talk_clash(&self, trigger: &str) -> Option<String> {
        let combo = Combo::parse(trigger)?;
        if self.talk_combo().as_ref() == Some(&combo) {
            return None;
        }
        let holder = self.shortcuts.keys.talk_holder(&combo)?;
        refusal(&combo, Some(holder))
    }

    /// A shortcut's combination here, if it has one.
    pub fn shortcut_combo(&self, action: Action) -> Option<Combo> {
        self.shortcuts
            .keys
            .combo(action, self.talk_combo().as_ref())
    }

    /// The Keybinds page is on screen.
    pub fn keybinds_open(&self) -> bool {
        self.account
            && self.logged_in
            && self.verified
            && self.settings_page == crate::view::user_settings::Page::Keybinds
    }

    /// The binding dialog, while the page that has it is on screen.
    pub fn shortcut_recording(&self) -> Option<&Recording> {
        self.shortcuts
            .recording
            .as_ref()
            .filter(|_| self.keybinds_open())
    }

    /// A binding dialog listens: shortcuts wait.
    pub fn recording_shortcut(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.voice.recording && self.key_binding_open() {
            return true;
        }
        self.shortcut_recording().is_some()
    }

    /// Every shortcut by group, with its keys as they are now.
    pub fn shortcut_list(&self) -> Vec<(&'static str, Vec<Row>)> {
        let talk = self.talk_combo();
        let keys = self.shortcuts.keys.effective(talk.as_ref());
        GROUPS
            .iter()
            .map(|(heading, group)| {
                let mut rows = Vec::new();
                #[cfg(target_os = "linux")]
                if *group == Some(Group::Calls) {
                    rows.push(Row {
                        title: PUSH_TO_TALK,
                        ways: talk.iter().map(Combo::caps).collect(),
                        kind: Kind::Talk,
                    });
                }
                for action in Action::ALL
                    .into_iter()
                    .filter(|a| a.available() && Some(a.group()) == *group)
                {
                    rows.push(Row {
                        title: action.title(),
                        ways: keys.get(&action).map(Combo::caps).into_iter().collect(),
                        kind: Kind::Action(action),
                    });
                }
                for (title, ways) in fixed(heading) {
                    rows.push(Row {
                        title,
                        ways: ways
                            .iter()
                            .map(|w| w.split('+').map(str::to_owned).collect())
                            .collect(),
                        kind: Kind::Fixed,
                    });
                }
                (*heading, rows)
            })
            .collect()
    }

    /// The shortcut keys, or while a binding dialog listens, its keys
    /// instead. Never both: two subscriptions hear a key in no fixed order,
    /// and a press handled after the dialog bound it would run the
    /// shortcut it just got.
    pub fn shortcut_subscription(&self) -> Subscription<Msg> {
        if self.shortcut_recording().is_some() {
            recorder()
        } else if self.recording_shortcut() {
            // Push to talk's dialog listens (call_settings.rs).
            Subscription::none()
        } else {
            presses()
        }
    }

    pub fn shortcut(&mut self, input: Input) -> Task<Msg> {
        match input {
            Input::Press(press) => return self.pressed(press),
            Input::Close => self.shortcuts.open = false,
            Input::Record(action) => {
                self.shortcuts.note = None;
                self.shortcuts.recording = action.filter(|a| a.available()).map(Recording::new);
                // One binding dialog at a time.
                #[cfg(target_os = "linux")]
                if self.shortcuts.recording.is_some() {
                    self.voice.recording = false;
                }
            }
            Input::Recorded(name, modifiers) => self.recorded(name, modifiers),
            Input::Reset(action) => {
                self.shortcuts.note = None;
                let talk = self.talk_combo();
                let holder = action.default_combo().and_then(|combo| {
                    let holder = self.shortcuts.keys.holder(&combo, action, talk.as_ref())?;
                    refusal(&combo, Some(holder))
                });
                match holder {
                    Some(why) => self.shortcuts.note = Some(why),
                    None => self.change_shortcut(action, |keys| keys.reset(action)),
                }
            }
            Input::Clear(action) => {
                self.shortcuts.note = None;
                self.change_shortcut(action, |keys| keys.set(action, None));
            }
        }
        Task::none()
    }

    /// A key press: the shortcut that has it, unless a binding dialog
    /// listens or it's a held key's repeat for a toggle.
    fn pressed(&mut self, press: Press) -> Task<Msg> {
        if self.recording_shortcut() {
            return Task::none();
        }
        let Some(action) = self.press_action(&press) else {
            return Task::none();
        };
        if press.repeat && !action.repeats() {
            return Task::none();
        }
        // While the desktop-wide backend listens, the toggles in any app
        // are its own (X11 hears them here too); without one, they still
        // work while Untethered has focus.
        #[cfg(target_os = "linux")]
        if action.global() && self.hotkeys.live {
            return Task::none();
        }
        self.run_shortcut(action)
    }

    /// The shortcut a press is, trying it without Shift for a symbol some
    /// layouts type with it, and as / for the key in /'s place.
    fn press_action(&self, press: &Press) -> Option<Action> {
        let talk = self.talk_combo();
        let keys = &self.shortcuts.keys;
        let find = |combo: &Combo| {
            keys.action(combo, talk.as_ref()).or_else(|| {
                combo
                    .unshifted()
                    .and_then(|c| keys.action(&c, talk.as_ref()))
            })
        };
        find(&press.combo).or_else(|| {
            press.slash.then_some(())?;
            find(&Combo {
                key: "/".into(),
                ..press.combo.clone()
            })
        })
    }

    pub fn run_shortcut(&mut self, action: Action) -> Task<Msg> {
        if action != Action::ShowShortcuts {
            self.shortcuts.open = false;
        }
        let room_open = self.logged_in && self.verified && !self.selected.is_empty();
        match action {
            Action::ShowShortcuts => {
                self.shortcuts.open = !self.shortcuts.open;
                if self.shortcuts.open {
                    self.context_menu.dismiss();
                    self.server_menu = false;
                    if self.switcher.is_some() {
                        self.switcher = None;
                    }
                }
            }
            Action::QuickSwitcher => return self.switcher(switcher::Input::Toggle),
            Action::NextChannel | Action::PreviousChannel => {
                if let Some(id) = self.next_channel(action == Action::NextChannel) {
                    return self.switcher(switcher::Input::Go(Some(id)));
                }
            }
            Action::NextServer | Action::PreviousServer => {
                if let Some(section) = self.next_server(action == Action::NextServer) {
                    return self.update(Msg::Section(section));
                }
            }
            Action::NextUnread
            | Action::PreviousUnread
            | Action::NextMention
            | Action::PreviousMention => {
                let forward = matches!(action, Action::NextUnread | Action::NextMention);
                let mentions = matches!(action, Action::NextMention | Action::PreviousMention);
                if let Some(id) = self.next_unread(forward, mentions) {
                    // Opens it where the sidebar shows it, as Ctrl+K does.
                    return self.switcher(switcher::Input::Go(Some(id)));
                }
            }
            Action::MarkServerRead => return self.mark_section_read(),
            Action::MentionsInbox if self.mentions.is_some() => self.close_mentions(),
            Action::MentionsInbox => return self.update(Msg::OpenMentions),
            Action::PinnedMessages if room_open && !self.account => {
                use crate::view::discussions::{Action as Discussion, Panel};
                let open = !self.people && self.discussions.panel.as_ref() == Some(&Panel::Pins);
                return self.update(Msg::Discussion(if open {
                    Discussion::Close
                } else {
                    Discussion::Open(Panel::Pins)
                }));
            }
            Action::MemberList if room_open && !self.account => {
                return self.update(Msg::TogglePeople);
            }
            Action::Search if !self.account => return self.update(Msg::OpenSearch),
            Action::EmojiPicker if self.can_stage() => {
                return self.update(Msg::Autocomplete(crate::autocomplete::Input::TogglePicker));
            }
            Action::Upload => return self.update(Msg::PickFiles),
            #[cfg(target_os = "linux")]
            Action::ToggleMute | Action::GlobalMute => return self.update(Msg::ToggleMic),
            #[cfg(target_os = "linux")]
            Action::ToggleDeafen | Action::GlobalDeafen => {
                return self.update(Msg::ToggleDeafen);
            }
            _ => {}
        }
        Task::none()
    }

    /// The binding dialog heard a key. A modifier waits for the key it
    /// goes with; a combination another shortcut has, or one that would
    /// fire while typing, is refused with a note, and the dialog listens on.
    fn recorded(&mut self, name: Option<String>, modifiers: keyboard::Modifiers) {
        let talk = self.talk_combo();
        let Some(recording) = self
            .shortcuts
            .recording
            .as_mut()
            .filter(|_| self.account && self.logged_in && self.verified)
        else {
            return;
        };
        let action = recording.action;
        let Some(name) = name else {
            recording.note = Some("That key can’t be part of a shortcut.".into());
            return;
        };
        if crate::keybinds::is_modifier(&name) {
            return;
        }
        let combo = Combo::new(&name, modifiers);
        let holder = self.shortcuts.keys.holder(&combo, action, talk.as_ref());
        if let Some(why) = refusal(&combo, holder) {
            recording.note = Some(why);
            return;
        }
        self.shortcuts.recording = None;
        self.change_shortcut(action, |keys| keys.set(action, Some(combo)));
    }

    /// Change a shortcut, save the change on this device, and start the
    /// desktop-wide listener again if a toggle in any app changed.
    fn change_shortcut(
        &mut self,
        action: Action,
        change: impl FnOnce(&mut crate::keybinds::Keybinds),
    ) {
        #[cfg(target_os = "linux")]
        let before = self.global_shortcuts();
        change(&mut self.shortcuts.keys);
        if let Err(why) = self.shortcuts.keys.save() {
            self.shortcuts.note = Some(why.into());
        }
        #[cfg(target_os = "linux")]
        if action.global() && self.global_shortcuts() != before {
            self.restart_hotkeys();
        }
        #[cfg(not(target_os = "linux"))]
        let _ = action;
    }

    /// The rail's sections, top to bottom, folders' servers included
    /// (rail_order.rs).
    fn rail(&self) -> Vec<Section> {
        [Section::Direct, Section::All]
            .into_iter()
            .chain(
                crate::rail_order::flat(&self.rail_entries())
                    .into_iter()
                    .map(Section::Space),
            )
            .collect()
    }

    /// A section's rooms as its channel list shows them: text channels,
    /// then direct messages. Voice channels are left out.
    fn sidebar_rooms(&self, section: &Section) -> Vec<&str> {
        let rooms = self.rooms();
        let ids: &[String] = match section {
            Section::All => &rooms.ordered_rooms,
            Section::Direct => &rooms.ordered_direct,
            Section::Space(space) => rooms.ordered_spaces.get(space).map_or(&[], Vec::as_slice),
        };
        let listed = || {
            ids.iter()
                .filter_map(|id| Some((id.as_str(), rooms.list.get(id)?)))
                .filter(|(_, r)| !r.space && !r.voice)
        };
        listed()
            .filter(|(_, r)| !r.dm)
            .chain(listed().filter(|(_, r)| r.dm))
            .map(|(id, _)| id)
            .collect()
    }

    /// The channel below (or above) the open one in its server's list,
    /// around at the ends, as Discord's Alt+↓ does.
    fn next_channel(&self, forward: bool) -> Option<String> {
        if !self.logged_in || !self.verified {
            return None;
        }
        let here = vec![self.sidebar_rooms(&self.section)];
        next_room(&here, 0, &self.selected, forward, |_| true).map(str::to_owned)
    }

    /// The server below (or above) the open one in the rail, around at
    /// the ends; direct messages count as the first.
    fn next_server(&self, forward: bool) -> Option<Section> {
        if !self.logged_in || !self.verified {
            return None;
        }
        let rail = self.rail();
        let n = rail.len();
        let next = match rail.iter().position(|s| *s == self.section) {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => 0,
        };
        rail.into_iter().nth(next)
    }

    fn next_unread(&self, forward: bool, mentions: bool) -> Option<String> {
        if !self.logged_in || !self.verified {
            return None;
        }
        let rail = self.rail();
        let current = rail.iter().position(|s| *s == self.section)?;
        let sections: Vec<Vec<&str>> = rail.iter().map(|s| self.sidebar_rooms(s)).collect();
        let list = &self.rooms().list;
        next_room(&sections, current, &self.selected, forward, |id| {
            list.get(id).is_some_and(|r| {
                // Discord counts every unread direct message as a mention.
                r.unread && (!mentions || r.dm || r.read.highlights > 0)
            })
        })
        .map(str::to_owned)
    }

    /// Mark every room the open server's icon counts read, through the same
    /// paths as each room's Mark as Read. Only the open room's timeline is
    /// live: another room's newest event the App saw may be old by now (its
    /// timeline closed when you left it), so the engine marks those at the
    /// newest event it has.
    fn mark_section_read(&mut self) -> Task<Msg> {
        if !self.logged_in || !self.verified || !self.connected {
            return Task::none();
        }
        let rooms = &self.live;
        let ids: Vec<&String> = match &self.section {
            Section::Direct => rooms.ordered_direct.iter().collect(),
            Section::All => rooms
                .list
                .iter()
                .filter(|(_, r)| !r.space && !r.dm)
                .map(|(id, _)| id)
                .collect(),
            Section::Space(space) => rooms
                .channels(space)
                .into_keys()
                .filter_map(|id| rooms.list.get_key_value(id).map(|(id, _)| id))
                .collect(),
        };
        let live = |id: &str| id == self.selected && !self.released.contains(id);
        let unread: Vec<(String, Option<String>)> = ids
            .into_iter()
            .filter_map(|id| {
                let r = rooms.list.get(id)?;
                let target = r.read.target().filter(|_| live(id)).map(str::to_owned);
                (r.unread && !r.space).then(|| (id.clone(), target))
            })
            .collect();
        let mut tasks = Vec::new();
        for (room, target) in unread {
            if self.writing_read(&room) {
                continue;
            }
            match target {
                Some(target) => self.mark_room(room, Some(target)),
                None => tasks
                    .push(self.update(Msg::ContextMenu(context_menu::Event::MarkLatestRead(room)))),
            }
        }
        Task::batch(tasks)
    }
}

/// The next room `wanted` picks, going through `sections` (the rail's, each
/// with its rooms in sidebar order) from `selected` in the section at
/// `current`: down the rest of it, on through the sections after it,
/// around, and back down to `selected`. Backward, the same upward.
pub fn next_room<'a>(
    sections: &[Vec<&'a str>],
    current: usize,
    selected: &str,
    forward: bool,
    wanted: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    let here = sections.get(current)?;
    let at = here.iter().position(|id| *id == selected);
    let n = sections.len();
    let (after, before) = match at {
        Some(at) => (&here[at + 1..], &here[..at]),
        None if forward => (&here[..], &here[..0]),
        None => (&here[..0], &here[..]),
    };
    let others = (1..n).map(|k| {
        if forward {
            (current + k) % n
        } else {
            (current + n - k) % n
        }
    });
    let mut order: Vec<&'a str> = Vec::new();
    if forward {
        order.extend(after);
        for i in others {
            order.extend(&sections[i]);
        }
        order.extend(before);
    } else {
        order.extend(before.iter().rev());
        for i in others {
            order.extend(sections[i].iter().rev());
        }
        order.extend(after.iter().rev());
    }
    order.into_iter().find(|id| *id != selected && wanted(id))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Event, RoomList, RoomSummary};

    #[test]
    fn next_goes_down_the_list_then_through_later_sections_and_around() {
        let sections = vec![vec!["dm1", "dm2"], vec!["a", "b", "c"], vec!["x", "y"]];
        let unread = |set: &'static [&'static str]| move |id: &str| set.contains(&id);
        // Down the open section first.
        assert_eq!(
            next_room(&sections, 1, "a", true, unread(&["c", "x"])),
            Some("c")
        );
        // Then the sections below it, and around to the top.
        assert_eq!(
            next_room(&sections, 1, "c", true, unread(&["x"])),
            Some("x")
        );
        assert_eq!(
            next_room(&sections, 1, "c", true, unread(&["dm2"])),
            Some("dm2")
        );
        // And finally back above the open room in its own section.
        assert_eq!(
            next_room(&sections, 1, "b", true, unread(&["a"])),
            Some("a")
        );
        // Upward, the same in reverse.
        assert_eq!(
            next_room(&sections, 1, "c", false, unread(&["a", "b"])),
            Some("b")
        );
        assert_eq!(
            next_room(&sections, 1, "a", false, unread(&["dm1", "dm2"])),
            Some("dm2")
        );
        assert_eq!(
            next_room(&sections, 1, "a", false, unread(&["y", "dm1"])),
            Some("dm1")
        );
        assert_eq!(
            next_room(&sections, 1, "a", false, unread(&["y"])),
            Some("y")
        );
        // The open room never counts, and nothing unread means nowhere to go.
        assert_eq!(next_room(&sections, 1, "b", true, unread(&["b"])), None);
        assert_eq!(next_room(&sections, 1, "b", true, unread(&[])), None);
        // With the open room elsewhere, start at the section's top (or bottom).
        assert_eq!(
            next_room(&sections, 2, "a", true, unread(&["y", "c"])),
            Some("y")
        );
        assert_eq!(
            next_room(&sections, 2, "a", false, unread(&["x", "c"])),
            Some("x")
        );
    }

    fn app() -> App {
        let (gomuks, _) = async_channel::bounded(1);
        let (tx, _rx) = async_channel::bounded(64);
        let mut app = App::new(gomuks);
        app.sdk = Some(tx);
        app.logged_in = true;
        app.verified = true;
        app.connected = true;
        let room = |id: &str, name: &str| RoomSummary {
            id: id.into(),
            name: name.into(),
            ..Default::default()
        };
        let unread = |id: &str, name: &str| RoomSummary {
            unread_messages: 1,
            ..room(id, name)
        };
        let mut children = std::collections::BTreeMap::new();
        children.insert(
            "!s1:h".to_owned(),
            ["!alpha:h", "!beta:h", "!lounge:h", "!gamma:h"]
                .map(String::from)
                .into(),
        );
        children.insert("!s2:h".to_owned(), ["!delta:h"].map(String::from).into());
        app.engine_event(Event::Rooms(RoomList {
            invites: Vec::new(),
            rooms: vec![
                room("!alpha:h", "alpha"),
                unread("!beta:h", "beta"),
                RoomSummary {
                    voice: true,
                    ..unread("!lounge:h", "lounge")
                },
                RoomSummary {
                    unread_mentions: 1,
                    ..unread("!gamma:h", "gamma")
                },
                unread("!delta:h", "delta"),
                RoomSummary {
                    space: true,
                    ..room("!s1:h", "First")
                },
                RoomSummary {
                    space: true,
                    ..room("!s2:h", "Second")
                },
                RoomSummary {
                    dm: true,
                    dm_peer: Some("@mira:h".into()),
                    ..unread("!dm:h", "Mira")
                },
            ],
            children,
        }));
        app
    }

    #[test]
    fn alt_shift_down_opens_unread_channels_in_sidebar_order_skipping_voice() {
        let mut app = app();
        app.section = Section::Space("!s1:h".into());
        let _ = app.update(Msg::Open("!alpha:h".into()));
        let down = key("SHIFT+ALT+Down");
        let _ = app.update(down.clone());
        assert_eq!(app.selected, "!beta:h");
        // The unread voice channel is skipped: opening it would join it.
        let _ = app.update(down.clone());
        assert_eq!(app.selected, "!gamma:h");
        // On to the next server in the rail.
        let _ = app.update(down.clone());
        assert_eq!(app.selected, "!delta:h");
        assert!(app.section == Section::Space("!s2:h".into()));
        // Around to the top of the rail: direct messages.
        let _ = app.update(down);
        assert_eq!(app.selected, "!dm:h");
        assert!(app.section == Section::Direct);
        // With Ctrl, only mentions (a DM counts as one).
        let mention_up = key("CTRL+SHIFT+ALT+Up");
        let _ = app.update(mention_up.clone());
        assert_eq!(app.selected, "!gamma:h");
        let _ = app.update(mention_up);
        assert_eq!(app.selected, "!dm:h");
        // Held down, the key goes on.
        let _ = app.update(press("SHIFT+ALT+Down", true));
        assert_ne!(app.selected, "!dm:h");
    }

    #[test]
    fn ctrl_slash_toggles_the_list_and_escape_closes_it() {
        let mut app = app();
        let _ = app.update(key("CTRL+/"));
        assert!(app.shortcuts.open);
        // A held key's repeat doesn't toggle it again.
        let _ = app.update(press("CTRL+/", true));
        assert!(app.shortcuts.open);
        let _ = app.update(key("CTRL+/"));
        assert!(!app.shortcuts.open);
        // A German keyboard types / with Shift; another puts - in its place.
        let _ = app.update(key("CTRL+SHIFT+/"));
        assert!(app.shortcuts.open);
        let _ = app.update(Msg::Shortcut(Input::Press(Press {
            combo: Combo::parse("CTRL+-").unwrap(),
            slash: true,
            repeat: false,
        })));
        assert!(!app.shortcuts.open);
        let _ = app.update(key("CTRL+/"));
        app.account = true;
        let _ = app.update(Msg::Escape);
        assert!(!app.shortcuts.open);
        assert!(app.account, "Escape closed only the list");
        assert!(app.shortcut_list().iter().all(|(_, rows)| !rows.is_empty()));
    }

    /// A key press, as the subscription sends it.
    fn press(trigger: &str, repeat: bool) -> Msg {
        Msg::Shortcut(Input::Press(Press {
            combo: Combo::parse(trigger).unwrap(),
            slash: false,
            repeat,
        }))
    }
    fn key(trigger: &str) -> Msg {
        press(trigger, false)
    }

    #[test]
    fn alt_arrows_move_through_the_channels_and_ctrl_alt_through_servers() {
        let mut app = app();
        app.section = Section::Space("!s1:h".into());
        let _ = app.update(Msg::Open("!alpha:h".into()));
        let _ = app.update(key("ALT+Down"));
        assert_eq!(app.selected, "!beta:h");
        // Voice channels are skipped; at the end it goes around.
        let _ = app.update(key("ALT+Down"));
        assert_eq!(app.selected, "!gamma:h");
        let _ = app.update(press("ALT+Down", true));
        assert_eq!(app.selected, "!alpha:h");
        let _ = app.update(key("ALT+Up"));
        assert_eq!(app.selected, "!gamma:h");
        assert!(app.section == Section::Space("!s1:h".into()), "same server");
        // Servers: direct messages, every room, then the rail's spaces.
        let _ = app.update(key("CTRL+ALT+Down"));
        assert!(app.section == Section::Space("!s2:h".into()));
        let _ = app.update(key("CTRL+ALT+Down"));
        assert!(app.section == Section::Direct, "around to the top");
        let _ = app.update(key("CTRL+ALT+Down"));
        assert!(app.section == Section::All);
        let _ = app.update(key("CTRL+ALT+Up"));
        assert!(app.section == Section::Direct);
    }

    #[test]
    fn discords_other_defaults_open_their_panels() {
        let mut app = app();
        app.section = Section::Space("!s1:h".into());
        let _ = app.update(Msg::Open("!alpha:h".into()));
        let _ = app.update(key("CTRL+e"));
        assert!(app.completion.picker.is_some(), "Ctrl+E: the emoji picker");
        let _ = app.update(key("CTRL+e"));
        assert!(app.completion.picker.is_none());
        let people = app.people;
        let _ = app.update(key("CTRL+u"));
        assert_ne!(app.people, people, "Ctrl+U: the member list");
        let _ = app.update(key("CTRL+p"));
        assert!(
            app.discussions.panel == Some(crate::view::discussions::Panel::Pins),
            "Ctrl+P: pinned messages"
        );
        let _ = app.update(key("CTRL+p"));
        assert!(app.discussions.panel.is_none());
        let _ = app.update(key("CTRL+i"));
        assert!(app.mentions.is_some(), "Ctrl+I: the mentions inbox");
        let _ = app.update(key("CTRL+i"));
        assert!(app.mentions.is_none());
        assert_eq!(app.selected, "!alpha:h");
        // Ctrl+Shift+U asks for files (the chooser runs as a task).
        let _ = app.update(key("CTRL+SHIFT+u"));
        let _ = app.update(key("CTRL+k"));
        assert!(app.switcher.is_some(), "Ctrl+K: the quick switcher");
        // A key no shortcut has does nothing.
        let _ = app.update(key("CTRL+ALT+q"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn ctrl_shift_m_and_d_toggle_mute_and_deafen_before_and_in_a_call() {
        let mut app = app();
        let _ = app.update(key("CTRL+SHIFT+m"));
        assert!(app.local_audio.muted);
        // A held key's repeat doesn't toggle it back.
        let _ = app.update(press("CTRL+SHIFT+m", true));
        assert!(app.local_audio.muted);
        let _ = app.update(key("CTRL+SHIFT+m"));
        assert!(!app.local_audio.muted);
        let _ = app.update(key("CTRL+SHIFT+d"));
        assert!(app.local_audio.deafened);
        let _ = app.update(key("CTRL+SHIFT+d"));
        assert!(!app.local_audio.deafened);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_toggle_in_any_app_works_in_the_window_only_without_a_desktop_backend() {
        let mut app = app();
        app.shortcuts
            .keys
            .set(Action::GlobalMute, Combo::parse("F7"));
        // No backend (or none yet): the window takes it.
        let _ = app.update(key("F7"));
        assert!(app.local_audio.muted);
        // With one, X11 hears it while focused too: only once.
        let _ = app.hotkey(crate::hotkeys::Event::Ready(Default::default()));
        let _ = app.update(key("F7"));
        assert!(app.local_audio.muted);
        let _ = app.hotkey(crate::hotkeys::Event::ToggleMute);
        assert!(!app.local_audio.muted);
    }

    /// The app on User Settings' Keybinds page.
    fn on_keybinds() -> App {
        let mut app = app();
        let _ = app.update(Msg::SettingsPage(
            crate::view::user_settings::Page::Keybinds,
        ));
        assert!(app.keybinds_open());
        app
    }
    fn record(app: &mut App, action: Action) {
        let _ = app.update(Msg::Shortcut(Input::Record(Some(action))));
        assert!(app.shortcut_recording().is_some());
    }
    fn heard(app: &mut App, name: &str, modifiers: keyboard::Modifiers) {
        let _ = app.update(Msg::Shortcut(Input::Recorded(Some(name.into()), modifiers)));
    }
    fn note(app: &App) -> String {
        app.shortcut_recording()
            .and_then(|r| r.note.clone())
            .unwrap_or_default()
    }

    #[test]
    fn a_shortcut_is_rebound_and_its_old_combination_does_nothing() {
        use keyboard::Modifiers;
        let mut app = on_keybinds();
        record(&mut app, Action::QuickSwitcher);
        // Shortcuts wait while the dialog listens.
        let _ = app.update(key("CTRL+/"));
        assert!(!app.shortcuts.open);
        // Ctrl held alone waits for its key; then Ctrl+J binds.
        heard(&mut app, "Control_L", Modifiers::CTRL);
        assert!(app.shortcut_recording().is_some());
        heard(&mut app, "j", Modifiers::CTRL);
        assert!(app.shortcut_recording().is_none());
        assert_eq!(
            app.shortcut_combo(Action::QuickSwitcher),
            Combo::parse("CTRL+j")
        );
        let _ = app.update(Msg::Back);
        let _ = app.update(key("CTRL+k"));
        assert!(app.switcher.is_none(), "the old combination does nothing");
        let _ = app.update(key("CTRL+j"));
        assert!(app.switcher.is_some());
        // The list shows it.
        let row = app
            .shortcut_list()
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .find(|r| r.kind == Kind::Action(Action::QuickSwitcher))
            .unwrap();
        assert_eq!(row.ways, [["Ctrl", "J"]]);
        // Reset brings Ctrl+K back.
        let _ = app.update(Msg::Shortcut(Input::Reset(Action::QuickSwitcher)));
        assert_eq!(
            app.shortcut_combo(Action::QuickSwitcher),
            Combo::parse("CTRL+k")
        );
    }

    #[test]
    fn a_combination_in_use_is_refused_naming_its_shortcut() {
        use keyboard::Modifiers;
        let mut app = on_keybinds();
        record(&mut app, Action::EmojiPicker);
        heard(&mut app, "k", Modifiers::CTRL);
        assert!(
            note(&app).contains("Find or start a conversation"),
            "{}",
            note(&app)
        );
        assert_eq!(
            app.shortcut_combo(Action::EmojiPicker),
            Combo::parse("CTRL+e")
        );
        // A plain letter would fire while typing.
        heard(&mut app, "e", Modifiers::SHIFT);
        assert!(note(&app).contains("Ctrl, Alt or Super"), "{}", note(&app));
        heard(&mut app, "Tab", Modifiers::empty());
        assert!(app.shortcut_recording().is_some());
        #[cfg(target_os = "linux")]
        {
            // Push to talk's key (Right Ctrl here: F9 once recorded).
            app.voice.talk_key = Some("F9".into());
            heard(&mut app, "F9", Modifiers::empty());
            assert!(note(&app).contains("Push to talk"), "{}", note(&app));
        }
        // Escape closes the dialog, not User Settings.
        let _ = app.update(Msg::Escape);
        assert!(app.shortcut_recording().is_none() && app.account);
        // Clearing Emoji picker frees Ctrl+E for another shortcut, and then
        // resetting Emoji picker is refused: Ctrl+E is taken.
        let _ = app.update(Msg::Shortcut(Input::Clear(Action::EmojiPicker)));
        assert_eq!(app.shortcut_combo(Action::EmojiPicker), None);
        record(&mut app, Action::Search);
        heard(&mut app, "e", Modifiers::CTRL);
        assert_eq!(app.shortcut_combo(Action::Search), Combo::parse("CTRL+e"));
        let _ = app.update(Msg::Shortcut(Input::Reset(Action::EmojiPicker)));
        assert!(
            app.shortcuts
                .note
                .as_deref()
                .is_some_and(|n| n.contains("Search messages")),
            "{:?}",
            app.shortcuts.note
        );
        assert_eq!(app.shortcut_combo(Action::EmojiPicker), None);
        // Leaving the page ends a dialog left open.
        record(&mut app, Action::Upload);
        let _ = app.update(Msg::Back);
        assert!(!app.recording_shortcut());
        let _ = app.update(key("CTRL+/"));
        assert!(app.shortcuts.open);
    }

    #[test]
    fn shift_escape_marks_every_unread_room_of_the_open_server() {
        let (tx, commands) = async_channel::bounded(64);
        let mut app = app();
        app.sdk = Some(tx);
        app.section = Section::Space("!s1:h".into());
        let _ = app.update(Msg::Open("!gamma:h".into()));
        // gamma's timeline is open; beta's closed when it was left, so the
        // newest event the App saw there may be old.
        app.live
            .list
            .get_mut("!gamma:h")
            .unwrap()
            .read
            .set_latest(Some("$g".into()));
        app.live
            .list
            .get_mut("!beta:h")
            .unwrap()
            .read
            .set_latest(Some("$old".into()));
        app.released.insert("!beta:h".into());
        while commands.try_recv().is_ok() {}
        let _ = app.update(key("SHIFT+Escape"));
        let (mut latest, mut at) = (std::collections::BTreeSet::new(), Vec::new());
        while let Ok(command) = commands.try_recv() {
            match command {
                crate::engine::Command::MarkRoomRead { room, .. } => {
                    latest.insert(room);
                }
                crate::engine::Command::MarkRead { room, event, .. } => at.push((room, event)),
                _ => {}
            }
        }
        // beta and the voice channel at the engine's newest event, gamma at
        // its open timeline's; not delta in the other server or the DM.
        assert_eq!(latest, ["!beta:h", "!lounge:h"].map(String::from).into());
        assert_eq!(at, [("!gamma:h".to_owned(), "$g".to_owned())]);
    }
}
