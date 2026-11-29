//! Rebindable keyboard shortcuts (ROADMAP S1; calls plan, Keybinds).
//!
//! Every shortcut Ctrl+/ lists that isn't a fixed key (Enter, Escape, the
//! arrows in the media viewer…) can be recorded again on User Settings'
//! Keybinds page, reset to its default or cleared; a combination another
//! shortcut already has is refused, naming that shortcut. The choices are
//! kept on this device, as Discord keeps keybinds per install:
//! `keybinds.json` beside the profile (localStorage on the web), holding
//! only the changes from the defaults, so a later default reaches everyone
//! who kept theirs. Push to talk's key stays in `voice.json` (call_settings.rs)
//! but takes part in the same clash checks.
//!
//! Combinations are written in the XDG shortcuts trigger format the
//! push-to-talk key already uses (`CTRL+k`, `SHIFT+ALT+Down`, `F9`), so the
//! toggles that work in any app go to the GlobalShortcuts portal and the
//! X11 listener as they are (hotkeys.rs). Those start unset, as on Discord.
use std::collections::BTreeMap;

/// Keys a combination may name besides characters and F1 to F24, by their
/// X keysym name (the XDG trigger format), with their keysym and how the
/// app names them.
pub(crate) const NAMED: &[(&str, u32, &str)] = &[
    ("Control_R", 0xffe4, "Right Ctrl"),
    ("Control_L", 0xffe3, "Left Ctrl"),
    ("Shift_R", 0xffe2, "Right Shift"),
    ("Shift_L", 0xffe1, "Left Shift"),
    ("Alt_R", 0xffea, "Right Alt"),
    ("Alt_L", 0xffe9, "Left Alt"),
    ("ISO_Level3_Shift", 0xfe03, "AltGr"),
    ("Super_R", 0xffec, "Right Super"),
    ("Super_L", 0xffeb, "Left Super"),
    ("Caps_Lock", 0xffe5, "Caps Lock"),
    ("Pause", 0xff13, "Pause"),
    ("Scroll_Lock", 0xff14, "Scroll Lock"),
    ("Print", 0xff61, "Print"),
    ("Insert", 0xff63, "Insert"),
    ("Menu", 0xff67, "Menu"),
    ("Home", 0xff50, "Home"),
    ("End", 0xff57, "End"),
    ("Prior", 0xff55, "Page Up"),
    ("Next", 0xff56, "Page Down"),
    ("Up", 0xff52, "↑"),
    ("Down", 0xff54, "↓"),
    ("Left", 0xff51, "←"),
    ("Right", 0xff53, "→"),
    ("Return", 0xff0d, "Enter"),
    ("Tab", 0xff09, "Tab"),
    ("BackSpace", 0xff08, "Backspace"),
    ("Delete", 0xffff, "Delete"),
    ("Escape", 0xff1b, "Esc"),
    ("space", 0x20, "Space"),
    ("grave", 0x60, "`"),
];

/// The keys pressed alone that a binding takes as modifiers.
const MODIFIERS: &[&str] = &[
    "Control_R",
    "Control_L",
    "Shift_R",
    "Shift_L",
    "Alt_R",
    "Alt_L",
    "ISO_Level3_Shift",
    "Super_R",
    "Super_L",
];

pub fn is_modifier(name: &str) -> bool {
    MODIFIERS.contains(&name)
}

/// A key as a trigger names it: its X keysym name ("Control_R", "F9",
/// "Down", "t"), or None for a key a shortcut can't use. Escape is None
/// too: it cancels the binding dialogs. Keys that differ by side or have
/// no character go by where they are; the rest by their character, or on
/// a non-Latin layout by the Latin letter in that place.
pub fn name(key: &iced::keyboard::Key, physical: iced::keyboard::key::Physical) -> Option<String> {
    use iced::keyboard::key::{Code, Named, Physical};
    if *key == iced::keyboard::Key::Named(Named::AltGraph) {
        return Some("ISO_Level3_Shift".into());
    }
    if let Physical::Code(code) = physical {
        let named = match code {
            Code::ControlRight => Some("Control_R"),
            Code::ControlLeft => Some("Control_L"),
            Code::ShiftRight => Some("Shift_R"),
            Code::ShiftLeft => Some("Shift_L"),
            Code::AltRight => Some("Alt_R"),
            Code::AltLeft => Some("Alt_L"),
            Code::SuperRight => Some("Super_R"),
            Code::SuperLeft => Some("Super_L"),
            Code::CapsLock => Some("Caps_Lock"),
            Code::Pause => Some("Pause"),
            Code::ScrollLock => Some("Scroll_Lock"),
            Code::PrintScreen => Some("Print"),
            Code::Insert => Some("Insert"),
            Code::ContextMenu => Some("Menu"),
            Code::Home => Some("Home"),
            Code::End => Some("End"),
            Code::PageUp => Some("Prior"),
            Code::PageDown => Some("Next"),
            Code::ArrowUp => Some("Up"),
            Code::ArrowDown => Some("Down"),
            Code::ArrowLeft => Some("Left"),
            Code::ArrowRight => Some("Right"),
            Code::Enter | Code::NumpadEnter => Some("Return"),
            Code::Tab => Some("Tab"),
            Code::Backspace => Some("BackSpace"),
            Code::Delete => Some("Delete"),
            Code::Space => Some("space"),
            Code::Backquote => Some("grave"),
            _ => None,
        };
        if let Some(named) = named {
            return Some(named.into());
        }
        const F: [Code; 24] = [
            Code::F1,
            Code::F2,
            Code::F3,
            Code::F4,
            Code::F5,
            Code::F6,
            Code::F7,
            Code::F8,
            Code::F9,
            Code::F10,
            Code::F11,
            Code::F12,
            Code::F13,
            Code::F14,
            Code::F15,
            Code::F16,
            Code::F17,
            Code::F18,
            Code::F19,
            Code::F20,
            Code::F21,
            Code::F22,
            Code::F23,
            Code::F24,
        ];
        if let Some(n) = F.iter().position(|&f| f == code) {
            return Some(format!("F{}", n + 1));
        }
    }
    // A key without a code (some remote desktops) still has its name.
    if let iced::keyboard::Key::Named(named) = key {
        let named = match named {
            Named::ArrowUp => "Up",
            Named::ArrowDown => "Down",
            Named::ArrowLeft => "Left",
            Named::ArrowRight => "Right",
            Named::Enter => "Return",
            Named::Tab => "Tab",
            _ => return None,
        };
        return Some(named.into());
    }
    let c = key.to_latin(physical)?;
    c.is_ascii_graphic()
        .then(|| c.to_ascii_lowercase().to_string())
}

/// An ordinary key with the modifiers held, as a trigger: "CTRL+SHIFT+t".
/// Push to talk's recorder (call_settings.rs) writes its key with it.
#[cfg(target_os = "linux")]
pub fn combine(name: &str, modifiers: iced::keyboard::Modifiers) -> String {
    Combo::new(name, modifiers).trigger()
}

/// How the call controls name a trigger, part by part: "Right Ctrl",
/// "Ctrl+Shift+M".
#[cfg(target_os = "linux")]
pub fn label(trigger: &str) -> String {
    trigger
        .split('+')
        .map(|part| match part.to_ascii_uppercase().as_str() {
            "CTRL" => "Ctrl".into(),
            "SHIFT" => "Shift".into(),
            "ALT" => "Alt".into(),
            "NUM" => "Num".into(),
            "LOGO" => "Super".into(),
            _ => key_label(part),
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// How the app names one key: "↓", "Page Up", "M", "F9".
fn key_label(key: &str) -> String {
    NAMED
        .iter()
        .find(|(n, ..)| *n == key)
        .map(|(.., label)| (*label).to_owned())
        .unwrap_or_else(|| key.to_uppercase())
}

/// A key and the modifiers held with it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Combo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
    /// The key as [`name`] names it, or "Escape".
    pub key: String,
}

impl Combo {
    pub fn new(key: &str, modifiers: iced::keyboard::Modifiers) -> Self {
        Self {
            ctrl: modifiers.control(),
            shift: modifiers.shift(),
            alt: modifiers.alt(),
            logo: modifiers.logo(),
            key: key.to_owned(),
        }
    }

    /// A key press as a combination: [`name`]'s key, or Escape.
    pub fn press(
        key: &iced::keyboard::Key,
        physical: iced::keyboard::key::Physical,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<Self> {
        let name = if *key == iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape) {
            "Escape".to_owned()
        } else {
            name(key, physical)?
        };
        Some(Self::new(&name, modifiers))
    }

    /// A trigger in the XDG format, its modifiers in any order and case
    /// ("CTRL+SHIFT+m", "Alt+Down"); None for one this can't read.
    pub fn parse(trigger: &str) -> Option<Self> {
        let mut parts: Vec<&str> = trigger.split('+').map(str::trim).collect();
        let key = parts.pop().filter(|k| !k.is_empty())?;
        let mut combo = Self {
            ctrl: false,
            shift: false,
            alt: false,
            logo: false,
            key: if key.chars().count() == 1 {
                key.to_ascii_lowercase()
            } else {
                key.to_owned()
            },
        };
        for part in parts {
            match part.to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => combo.ctrl = true,
                "SHIFT" => combo.shift = true,
                "ALT" => combo.alt = true,
                "LOGO" | "SUPER" | "META" => combo.logo = true,
                _ => return None,
            }
        }
        Some(combo)
    }

    /// The XDG trigger: "CTRL+SHIFT+m".
    pub fn trigger(&self) -> String {
        let mut parts = Vec::new();
        for (held, part) in [
            (self.ctrl, "CTRL"),
            (self.shift, "SHIFT"),
            (self.alt, "ALT"),
            (self.logo, "LOGO"),
        ] {
            if held {
                parts.push(part);
            }
        }
        parts.push(&self.key);
        parts.join("+")
    }

    /// Its keycaps, as Discord orders them: "Ctrl", "Alt", "Shift", "↓".
    pub fn caps(&self) -> Vec<String> {
        let mut caps = Vec::new();
        for (held, cap) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.logo, "Super"),
        ] {
            if held {
                caps.push(cap.to_owned());
            }
        }
        caps.push(key_label(&self.key));
        caps
    }

    pub fn label(&self) -> String {
        self.caps().join("+")
    }

    /// Without Shift, for a symbol some layouts type with it ("/" on a
    /// German keyboard is Shift+7).
    pub fn unshifted(&self) -> Option<Self> {
        let symbol =
            self.key.chars().count() == 1 && !self.key.chars().all(|c| c.is_ascii_alphanumeric());
        (self.shift && symbol).then(|| Self {
            shift: false,
            ..self.clone()
        })
    }

    /// Whether this is a modifier on its own (Right Ctrl), which only push
    /// to talk takes.
    pub fn modifier_only(&self) -> bool {
        is_modifier(&self.key)
    }

    /// Whether it could be a shortcut: a key that types nothing (F1 to
    /// F24, Pause…), or any key with Ctrl, Alt or Super held, or Shift+Esc
    /// (Mark server read's).
    pub fn may_bind(&self) -> bool {
        if self.modifier_only() {
            return false;
        }
        self.ctrl || self.alt || self.logo || types_nothing(&self.key) || self.is_shift_escape()
    }

    fn is_shift_escape(&self) -> bool {
        self.key == "Escape" && self.shift && !self.ctrl && !self.alt && !self.logo
    }
}

/// Keys that type nothing in a text field and move nothing, so they can
/// stand alone.
fn types_nothing(key: &str) -> bool {
    matches!(key, "Pause" | "Scroll_Lock" | "Print" | "Insert")
        || key
            .strip_prefix('F')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=24).contains(&n))
}

/// Combinations the app keeps for itself.
const FIXED: &[(&str, &str)] = &[
    ("CTRL+c", "Copy"),
    ("CTRL+x", "Cut"),
    ("CTRL+v", "Paste"),
    ("CTRL+a", "Select all"),
    ("SHIFT+F10", "Open a context menu"),
];

fn fixed_holder(combo: &Combo) -> Option<Holder> {
    FIXED
        .iter()
        .find(|(t, _)| Combo::parse(t).as_ref() == Some(combo))
        .map(|(_, title)| Holder::Fixed(title))
}

/// Where a group of shortcuts is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Calls,
    Navigation,
    Messages,
}

/// Something a shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    ToggleMute,
    ToggleDeafen,
    /// Toggle mute while another application has focus too (hotkeys.rs).
    GlobalMute,
    GlobalDeafen,
    QuickSwitcher,
    NextChannel,
    PreviousChannel,
    NextServer,
    PreviousServer,
    NextUnread,
    PreviousUnread,
    NextMention,
    PreviousMention,
    MarkServerRead,
    MentionsInbox,
    PinnedMessages,
    MemberList,
    Search,
    ShowShortcuts,
    EmojiPicker,
    Upload,
}

impl Action {
    pub const ALL: [Self; 21] = [
        Self::ToggleMute,
        Self::ToggleDeafen,
        Self::GlobalMute,
        Self::GlobalDeafen,
        Self::QuickSwitcher,
        Self::NextChannel,
        Self::PreviousChannel,
        Self::NextServer,
        Self::PreviousServer,
        Self::NextUnread,
        Self::PreviousUnread,
        Self::NextMention,
        Self::PreviousMention,
        Self::MarkServerRead,
        Self::MentionsInbox,
        Self::PinnedMessages,
        Self::MemberList,
        Self::Search,
        Self::ShowShortcuts,
        Self::EmojiPicker,
        Self::Upload,
    ];

    /// Its name in `keybinds.json` and the QA control map.
    pub fn id(self) -> &'static str {
        match self {
            Self::ToggleMute => "toggle-mute",
            Self::ToggleDeafen => "toggle-deafen",
            Self::GlobalMute => "global-mute",
            Self::GlobalDeafen => "global-deafen",
            Self::QuickSwitcher => "quick-switcher",
            Self::NextChannel => "next-channel",
            Self::PreviousChannel => "previous-channel",
            Self::NextServer => "next-server",
            Self::PreviousServer => "previous-server",
            Self::NextUnread => "next-unread",
            Self::PreviousUnread => "previous-unread",
            Self::NextMention => "next-mention",
            Self::PreviousMention => "previous-mention",
            Self::MarkServerRead => "mark-server-read",
            Self::MentionsInbox => "mentions-inbox",
            Self::PinnedMessages => "pinned-messages",
            Self::MemberList => "member-list",
            Self::Search => "search",
            Self::ShowShortcuts => "show-shortcuts",
            Self::EmojiPicker => "emoji-picker",
            Self::Upload => "upload",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::ToggleMute => "Toggle mute",
            Self::ToggleDeafen => "Toggle deafen",
            Self::GlobalMute => "Toggle mute, in any app",
            Self::GlobalDeafen => "Toggle deafen, in any app",
            Self::QuickSwitcher => "Find or start a conversation",
            Self::NextChannel => "Next channel",
            Self::PreviousChannel => "Previous channel",
            Self::NextServer => "Next server",
            Self::PreviousServer => "Previous server",
            Self::NextUnread => "Next unread channel",
            Self::PreviousUnread => "Previous unread channel",
            Self::NextMention => "Next channel with mentions",
            Self::PreviousMention => "Previous channel with mentions",
            Self::MarkServerRead => "Mark server read",
            Self::MentionsInbox => "Mentions inbox",
            Self::PinnedMessages => "Pinned messages",
            Self::MemberList => "Member list",
            Self::Search => "Search messages",
            Self::ShowShortcuts => "Show keyboard shortcuts",
            Self::EmojiPicker => "Emoji picker",
            Self::Upload => "Upload a file",
        }
    }

    pub fn group(self) -> Group {
        match self {
            Self::ToggleMute | Self::ToggleDeafen | Self::GlobalMute | Self::GlobalDeafen => {
                Group::Calls
            }
            Self::EmojiPicker | Self::Upload => Group::Messages,
            _ => Group::Navigation,
        }
    }

    /// Discord's default, if it has one. The toggles that work in any app
    /// start unset, since a desktop-wide key takes it from every app.
    pub fn default_trigger(self) -> Option<&'static str> {
        Some(match self {
            Self::ToggleMute => "CTRL+SHIFT+m",
            Self::ToggleDeafen => "CTRL+SHIFT+d",
            Self::GlobalMute | Self::GlobalDeafen => return None,
            Self::QuickSwitcher => "CTRL+k",
            Self::NextChannel => "ALT+Down",
            Self::PreviousChannel => "ALT+Up",
            Self::NextServer => "CTRL+ALT+Down",
            Self::PreviousServer => "CTRL+ALT+Up",
            Self::NextUnread => "SHIFT+ALT+Down",
            Self::PreviousUnread => "SHIFT+ALT+Up",
            Self::NextMention => "CTRL+SHIFT+ALT+Down",
            Self::PreviousMention => "CTRL+SHIFT+ALT+Up",
            Self::MarkServerRead => "SHIFT+Escape",
            Self::MentionsInbox => "CTRL+i",
            Self::PinnedMessages => "CTRL+p",
            Self::MemberList => "CTRL+u",
            Self::Search => "CTRL+f",
            Self::ShowShortcuts => "CTRL+/",
            Self::EmojiPicker => "CTRL+e",
            Self::Upload => "CTRL+SHIFT+u",
        })
    }

    pub fn default_combo(self) -> Option<Combo> {
        self.default_trigger().and_then(Combo::parse)
    }

    /// Held down, the key repeats it: moving through channels and servers.
    /// A toggle happens once per press.
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Self::NextChannel
                | Self::PreviousChannel
                | Self::NextServer
                | Self::PreviousServer
                | Self::NextUnread
                | Self::PreviousUnread
                | Self::NextMention
                | Self::PreviousMention
        )
    }

    /// It works while another application has focus (hotkeys.rs).
    pub fn global(self) -> bool {
        matches!(self, Self::GlobalMute | Self::GlobalDeafen)
    }

    /// This build has it: calls exist on Linux only.
    pub fn available(self) -> bool {
        self.group() != Group::Calls || cfg!(target_os = "linux")
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }
}

/// What already has a combination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    Action(Action),
    PushToTalk,
    /// A key the app keeps for itself, such as Copy.
    Fixed(&'static str),
}

impl Holder {
    pub fn title(self) -> &'static str {
        match self {
            Self::Action(action) => action.title(),
            Self::PushToTalk => "Push to talk",
            Self::Fixed(title) => title,
        }
    }
}

/// Why a recorded combination wasn't taken, as the dialog says it.
pub fn refusal(combo: &Combo, holder: Option<Holder>) -> Option<String> {
    if let Some(holder) = holder {
        return Some(format!(
            "{} is already used for “{}”. Choose another, or change that one first.",
            combo.label(),
            holder.title()
        ));
    }
    (!combo.may_bind())
        .then(|| "Hold Ctrl, Alt or Super with it, so typing doesn’t set it off.".to_owned())
}

/// The shortcuts' combinations as changed on the Keybinds page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keybinds {
    /// Changes from the defaults: a combination, or None where cleared.
    changed: BTreeMap<Action, Option<Combo>>,
}

impl Keybinds {
    /// Every shortcut's combination, with push to talk's key `talk` taken
    /// first. Your own choices come before defaults; a default someone
    /// else's choice already has is left out, as is anything this build
    /// lacks.
    pub fn effective(&self, talk: Option<&Combo>) -> BTreeMap<Action, Combo> {
        let mut taken: Vec<Combo> = talk.into_iter().cloned().collect();
        taken.extend(FIXED.iter().filter_map(|(t, _)| Combo::parse(t)));
        let mut out = BTreeMap::new();
        let available = Action::ALL.into_iter().filter(|a| a.available());
        for action in available.clone() {
            if let Some(Some(combo)) = self.changed.get(&action)
                && !taken.contains(combo)
            {
                taken.push(combo.clone());
                out.insert(action, combo.clone());
            }
        }
        for action in available {
            if !self.changed.contains_key(&action)
                && let Some(combo) = action.default_combo()
                && !taken.contains(&combo)
            {
                taken.push(combo.clone());
                out.insert(action, combo);
            }
        }
        out
    }

    pub fn combo(&self, action: Action, talk: Option<&Combo>) -> Option<Combo> {
        self.effective(talk).remove(&action)
    }

    /// The shortcut a combination does here, if any.
    pub fn action(&self, combo: &Combo, talk: Option<&Combo>) -> Option<Action> {
        self.effective(talk)
            .into_iter()
            .find(|(_, c)| c == combo)
            .map(|(a, _)| a)
    }

    /// What already has `combo`, other than `except`.
    pub fn holder(&self, combo: &Combo, except: Action, talk: Option<&Combo>) -> Option<Holder> {
        if talk == Some(combo) {
            return Some(Holder::PushToTalk);
        }
        fixed_holder(combo).or_else(|| {
            self.effective(talk)
                .into_iter()
                .find(|(a, c)| *a != except && c == combo)
                .map(|(a, _)| Holder::Action(a))
        })
    }

    /// What already has `combo`, for push to talk's own recorder.
    #[cfg(target_os = "linux")]
    pub fn talk_holder(&self, combo: &Combo) -> Option<Holder> {
        fixed_holder(combo).or_else(|| self.action(combo, None).map(Holder::Action))
    }

    /// Bind `action` to `combo`, or clear it.
    pub fn set(&mut self, action: Action, combo: Option<Combo>) {
        if combo == action.default_combo() {
            self.changed.remove(&action);
        } else {
            self.changed.insert(action, combo);
        }
    }

    pub fn reset(&mut self, action: Action) {
        self.changed.remove(&action);
    }

    /// Whether `action` differs from its default.
    pub fn changed(&self, action: Action) -> bool {
        self.changed.contains_key(&action)
    }

    /// The file's shape: each changed shortcut's id with its trigger, or
    /// null where cleared.
    fn to_file(&self) -> BTreeMap<&'static str, Option<String>> {
        self.changed
            .iter()
            .map(|(a, c)| (a.id(), c.as_ref().map(Combo::trigger)))
            .collect()
    }

    /// From the file: ids and triggers this build doesn't know are
    /// skipped, so those shortcuts keep their defaults.
    fn from_file(file: BTreeMap<String, Option<String>>) -> Self {
        let changed = file
            .into_iter()
            .filter_map(|(id, trigger)| {
                let action = Action::from_id(&id)?;
                let combo = match trigger {
                    Some(t) => Some(Combo::parse(&t).filter(|c| !c.modifier_only())?),
                    None => None,
                };
                Some((action, combo))
            })
            .collect();
        Self { changed }
    }

    pub fn load() -> Self {
        store::load().map(Self::from_file).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), &'static str> {
        store::save(&self.to_file())
    }
}

mod store {
    use std::collections::BTreeMap;
    const FAILED: &str = "Couldn’t save the shortcuts on this device.";

    #[cfg(not(target_arch = "wasm32"))]
    fn path() -> Option<std::path::PathBuf> {
        Some(crate::engine::profile_root().ok()?.join("keybinds.json"))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load() -> Option<BTreeMap<String, Option<String>>> {
        serde_json::from_slice(&std::fs::read(path()?).ok()?).ok()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn save(file: &BTreeMap<&str, Option<String>>) -> Result<(), &'static str> {
        // Tests never write the user's profile.
        if cfg!(test) {
            return Ok(());
        }
        let path = path().ok_or(FAILED)?;
        let dir = path.parent().ok_or(FAILED)?;
        std::fs::create_dir_all(dir).map_err(|_| FAILED)?;
        // Replace the file whole, so a crash never leaves half a file.
        let next = path.with_extension("json.new");
        let bytes = serde_json::to_vec_pretty(file).map_err(|_| FAILED)?;
        std::fs::write(&next, bytes).map_err(|_| FAILED)?;
        std::fs::rename(&next, &path).map_err(|_| FAILED)
    }

    #[cfg(target_arch = "wasm32")]
    const KEY: &str = "untethered:keybinds:v1";

    #[cfg(target_arch = "wasm32")]
    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load() -> Option<BTreeMap<String, Option<String>>> {
        serde_json::from_str(&storage()?.get_item(KEY).ok()??).ok()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn save(file: &BTreeMap<&str, Option<String>>) -> Result<(), &'static str> {
        let value = serde_json::to_string(file).map_err(|_| FAILED)?;
        storage()
            .ok_or(FAILED)?
            .set_item(KEY, &value)
            .map_err(|_| FAILED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::{
        Key, Modifiers,
        key::{Code, Named, Physical},
    };

    fn combo(trigger: &str) -> Combo {
        Combo::parse(trigger).unwrap()
    }

    #[test]
    fn triggers_parse_in_any_order_and_print_in_one() {
        let c = combo("Alt+shift+Down");
        assert!(c.alt && c.shift && !c.ctrl && c.key == "Down");
        assert_eq!(c.trigger(), "SHIFT+ALT+Down");
        assert_eq!(c.label(), "Alt+Shift+↓");
        assert_eq!(combo("CTRL+SHIFT+M").trigger(), "CTRL+SHIFT+m");
        assert_eq!(combo("CTRL+SHIFT+m").label(), "Ctrl+Shift+M");
        assert_eq!(combo("ctrl+alt+shift+Up").label(), "Ctrl+Alt+Shift+↑");
        assert_eq!(combo("SHIFT+Escape").label(), "Shift+Esc");
        assert_eq!(combo("LOGO+F9").caps(), ["Super", "F9"]);
        assert_eq!(combo("Control_R").label(), "Right Ctrl");
        assert!(Combo::parse("HYPER+a").is_none());
        assert!(Combo::parse("CTRL+").is_none());
        assert!(Combo::parse("").is_none());
        // combine() and label() keep push to talk's format.
        #[cfg(target_os = "linux")]
        {
            assert_eq!(
                combine("t", Modifiers::CTRL | Modifiers::SHIFT),
                "CTRL+SHIFT+t"
            );
            assert_eq!(label("CTRL+SHIFT+t"), "Ctrl+Shift+T");
        }
    }

    #[test]
    fn key_presses_become_combinations() {
        let code = Physical::Code;
        let press = |key: Key, c: Code, m: Modifiers| Combo::press(&key, code(c), m);
        assert_eq!(
            press(
                Key::Named(Named::ArrowDown),
                Code::ArrowDown,
                Modifiers::ALT
            )
            .unwrap(),
            combo("ALT+Down")
        );
        assert_eq!(
            press(Key::Character("K".into()), Code::KeyK, Modifiers::CTRL).unwrap(),
            combo("CTRL+k")
        );
        // A Cyrillic layout's К is still Ctrl+K.
        assert_eq!(
            press(Key::Character("л".into()), Code::KeyK, Modifiers::CTRL).unwrap(),
            combo("CTRL+k")
        );
        assert_eq!(
            press(Key::Named(Named::Escape), Code::Escape, Modifiers::SHIFT).unwrap(),
            combo("SHIFT+Escape")
        );
        // Escape cancels the dialogs, so name() doesn't take it.
        assert_eq!(name(&Key::Named(Named::Escape), code(Code::Escape)), None);
        assert_eq!(
            press(Key::Named(Named::F7), Code::F7, Modifiers::empty())
                .unwrap()
                .trigger(),
            "F7"
        );
        // A symbol typed with Shift falls back to the plain key.
        let slash = press(
            Key::Character("/".into()),
            Code::Digit7,
            Modifiers::CTRL | Modifiers::SHIFT,
        )
        .unwrap();
        assert_eq!(slash.unshifted(), Some(combo("CTRL+/")));
        assert_eq!(combo("CTRL+SHIFT+m").unshifted(), None);
    }

    #[test]
    fn only_keys_that_type_nothing_stand_alone() {
        assert!(combo("F7").may_bind());
        assert!(combo("SHIFT+F7").may_bind());
        assert!(combo("Pause").may_bind());
        assert!(combo("CTRL+k").may_bind());
        assert!(combo("ALT+Down").may_bind());
        assert!(combo("SHIFT+Escape").may_bind());
        assert!(!combo("k").may_bind());
        assert!(!combo("SHIFT+k").may_bind());
        assert!(!combo("Down").may_bind());
        assert!(!combo("Escape").may_bind());
        assert!(!combo("Control_R").may_bind());
        assert!(refusal(&combo("SHIFT+k"), None).is_some());
        assert_eq!(refusal(&combo("CTRL+j"), None), None);
    }

    #[test]
    fn defaults_are_discords_and_none_clash() {
        let keys = Keybinds::default();
        let talk = combo("Control_R");
        let all = keys.effective(Some(&talk));
        let listed = Action::ALL.iter().filter(|a| a.available()).count();
        let unset = Action::ALL
            .iter()
            .filter(|a| a.available() && a.default_trigger().is_none())
            .count();
        assert_eq!(all.len(), listed - unset, "every default is in effect");
        let mut combos: Vec<_> = all.values().collect();
        combos.dedup();
        assert_eq!(combos.len(), all.len());
        assert_eq!(
            keys.action(&combo("CTRL+k"), None),
            Some(Action::QuickSwitcher)
        );
        assert_eq!(
            keys.action(&combo("ALT+Down"), None),
            Some(Action::NextChannel)
        );
        assert_eq!(
            keys.action(&combo("CTRL+ALT+Up"), None),
            Some(Action::PreviousServer)
        );
        assert_eq!(
            keys.action(&combo("CTRL+i"), None),
            Some(Action::MentionsInbox)
        );
        assert_eq!(
            keys.action(&combo("CTRL+e"), None),
            Some(Action::EmojiPicker)
        );
        assert_eq!(
            keys.action(&combo("CTRL+SHIFT+u"), None),
            Some(Action::Upload)
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            keys.action(&combo("CTRL+SHIFT+m"), None),
            Some(Action::ToggleMute)
        );
        // Off by default, as on Discord.
        assert_eq!(keys.combo(Action::GlobalMute, None), None);
        assert_eq!(keys.combo(Action::GlobalDeafen, None), None);
        for action in Action::ALL {
            assert_eq!(Action::from_id(action.id()), Some(action));
            assert!(
                action.default_combo().is_none_or(|c| c.may_bind()),
                "{action:?}"
            );
        }
    }

    #[test]
    fn a_combination_in_use_names_who_has_it() {
        let mut keys = Keybinds::default();
        let talk = combo("F9");
        assert_eq!(
            keys.holder(&combo("CTRL+k"), Action::EmojiPicker, Some(&talk)),
            Some(Holder::Action(Action::QuickSwitcher))
        );
        assert_eq!(
            keys.holder(&combo("CTRL+k"), Action::QuickSwitcher, Some(&talk)),
            None,
            "its own combination is no clash"
        );
        assert_eq!(
            keys.holder(&combo("F9"), Action::GlobalMute, Some(&talk)),
            Some(Holder::PushToTalk)
        );
        assert_eq!(
            keys.holder(&combo("CTRL+c"), Action::EmojiPicker, None),
            Some(Holder::Fixed("Copy"))
        );
        let note = refusal(
            &combo("CTRL+k"),
            keys.holder(&combo("CTRL+k"), Action::EmojiPicker, None),
        )
        .unwrap();
        assert!(note.contains("Ctrl+K") && note.contains("Find or start a conversation"));
        // Moved away, the combination is free.
        keys.set(Action::QuickSwitcher, Some(combo("CTRL+j")));
        assert_eq!(
            keys.holder(&combo("CTRL+k"), Action::EmojiPicker, None),
            None
        );
        assert_eq!(
            keys.holder(&combo("CTRL+j"), Action::EmojiPicker, None),
            Some(Holder::Action(Action::QuickSwitcher))
        );
    }

    #[test]
    fn changes_reset_clear_and_round_trip_through_the_file() {
        let mut keys = Keybinds::default();
        keys.set(Action::QuickSwitcher, Some(combo("CTRL+j")));
        keys.set(Action::Search, None);
        keys.set(Action::GlobalMute, Some(combo("F7")));
        // Set back to its default, a shortcut is no longer a change.
        keys.set(Action::EmojiPicker, Some(combo("CTRL+e")));
        assert!(!keys.changed(Action::EmojiPicker));
        assert_eq!(keys.combo(Action::Search, None), None);
        assert_eq!(keys.action(&combo("CTRL+k"), None), None);
        let file = keys.to_file();
        let json = serde_json::to_value(&file).unwrap();
        assert_eq!(json["quick-switcher"], "CTRL+j");
        assert_eq!(json["search"], serde_json::Value::Null);
        assert_eq!(json["global-mute"], "F7");
        assert!(
            json.get("emoji-picker").is_none(),
            "only changes are written"
        );
        let back: BTreeMap<String, Option<String>> = serde_json::from_value(json).unwrap();
        assert_eq!(Keybinds::from_file(back), keys);
        keys.reset(Action::QuickSwitcher);
        assert_eq!(
            keys.action(&combo("CTRL+k"), None),
            Some(Action::QuickSwitcher)
        );
    }

    #[test]
    fn a_file_from_elsewhere_loads_what_it_can() {
        let file: BTreeMap<String, Option<String>> = serde_json::from_str(
            r#"{"quick-switcher":"CTRL+e","beam-me-up":"CTRL+b","search":"HYPER+q","upload":"Control_R"}"#,
        )
        .unwrap();
        let keys = Keybinds::from_file(file);
        // Unknown names and unreadable or modifier-only triggers keep defaults.
        assert_eq!(keys.combo(Action::Search, None), Some(combo("CTRL+f")));
        assert_eq!(
            keys.combo(Action::Upload, None),
            Some(combo("CTRL+SHIFT+u"))
        );
        // Your choice wins over a default that has the same combination.
        assert_eq!(
            keys.combo(Action::QuickSwitcher, None),
            Some(combo("CTRL+e"))
        );
        assert_eq!(keys.combo(Action::EmojiPicker, None), None);
        // So does push to talk's key.
        let talk = combo("CTRL+i");
        assert_eq!(keys.combo(Action::MentionsInbox, Some(&talk)), None);
    }
}
