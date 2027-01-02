//! The settings User Settings' Appearance, Notifications, Keybinds and
//! Privacy pages add (ROADMAP S1), kept by who needs them (ROADMAP's
//! "Matrix support" rule 2):
//!
//! - This device only, in `settings.json` beside the profile (localStorage
//!   on the web): the theme and the chat font size, which suit one screen
//!   and room and not another (and the theme draws before you sign in), how
//!   read receipts show (as the theme, a matter of taste and room), and
//!   whether this device shows desktop notifications.
//! - All your devices, as account data under our own name: compact
//!   message display ([`APPEARANCE`]); read receipts and typing notices
//!   (`engine/settings.rs`, which moves the values saved under their old
//!   names over).
//! - Where the spec or Element keeps them, so other clients agree: the
//!   default for group rooms (`.m.rule.message` and `.m.rule.encrypted`)
//!   and keywords (content rules) in the push rules, Do Not Disturb in the
//!   master rule (presence.rs), the link preview default in
//!   `org.matrix.preview_urls`.
//!
//! Settings already kept on the device stay where they are: sounds
//! (`sounds.json`), the push-to-talk key (`voice.json`), the other
//! shortcuts (`keybinds.json`, keybinds.rs) and background indexing
//! (`search_index.json`).
use crate::{App, Msg, Request, palette};
use iced::Task;
use serde_json::{Value, json};

/// Account data holding the synced appearance settings.
pub const APPEARANCE: &str = "io.github.koalexbear.untethered.appearance";

/// The chat font sizes offered, in pixels; 16 is the default, as on
/// Discord.
pub const FONT_SIZES: std::ops::RangeInclusive<u8> = 12..=24;
pub const FONT_SIZE: u8 = 16;

/// How the timeline shows who has read up to a message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Receipts {
    /// "Seen by Alice, Bob +2" under the message, as Untethered always has.
    #[default]
    Text,
    /// Element's: each reader's small picture at the right of the newest
    /// message they've read, a few overlapping and "+N" for the rest
    /// (view/receipts.rs).
    Pictures,
}
impl Receipts {
    /// Its name in settings.json and the QA control map.
    pub fn key(self) -> &'static str {
        match self {
            Receipts::Text => "text",
            Receipts::Pictures => "pictures",
        }
    }
}
impl serde::Serialize for Receipts {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}
impl<'de> serde::Deserialize<'de> for Receipts {
    /// A name this version doesn't know is the text, rather than losing the
    /// device's other settings.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let key = String::deserialize(d)?;
        Ok(if key == Receipts::Pictures.key() {
            Receipts::Pictures
        } else {
            Receipts::Text
        })
    }
}

/// Settings kept on this device.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Local {
    /// Dark, Light, Ash or Onyx (palette.rs).
    pub theme: palette::Theme,
    /// The timeline's text size in pixels.
    pub font_size: u8,
    /// Read receipts as "Seen by" text or as pictures.
    pub receipts: Receipts,
    /// Show desktop notifications for messages and calls on this device.
    pub desktop_notifications: bool,
}
impl Default for Local {
    fn default() -> Self {
        Self {
            theme: palette::Theme::default(),
            font_size: FONT_SIZE,
            receipts: Receipts::default(),
            desktop_notifications: true,
        }
    }
}

/// Appearance that follows the account to every device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Appearance {
    /// Discord's Compact message display, over Cozy.
    pub compact: bool,
}
impl Appearance {
    /// The account data content: `{"message_display": "compact"}`, Cozy
    /// when missing or unknown.
    pub fn from_content(content: &Value) -> Self {
        Self {
            compact: content["message_display"] == "compact",
        }
    }
    pub fn content(self) -> Value {
        json!({ "message_display": if self.compact { "compact" } else { "cozy" } })
    }
}

/// A synced setting the engine saves or reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Synced {
    Appearance(Appearance),
    /// Link previews in unencrypted rooms unless a room says otherwise
    /// (Element's `org.matrix.preview_urls`).
    PreviewDefault(bool),
}

#[derive(Clone, Debug)]
pub enum Input {
    Theme(palette::Theme),
    FontSize(u8),
    Receipts(Receipts),
    Compact(bool),
    PreviewDefault(bool),
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    Desktop(bool),
    /// The group room default: all messages, or mentions and keywords only.
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    AllMessages(bool),
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    KeywordField(String),
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    AddKeyword,
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    RemoveKeyword(String),
    /// Do Not Disturb lives in the status menu: close User Settings and
    /// open it.
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    OpenStatus,
}

/// A change on its way to the homeserver.
#[derive(Clone, Debug, PartialEq)]
pub enum Saving {
    Synced(Synced, u64),
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    AllMessages(bool),
    /// A keyword added (true) or removed.
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    Keyword(String, bool),
}

#[derive(Debug, Default)]
pub struct Settings {
    pub local: Local,
    /// As last synced.
    pub appearance: Appearance,
    /// None until the account data has been read.
    pub preview_default: Option<bool>,
    /// Bumped whenever a synced value arrives, so a late answer to an
    /// older save doesn't undo it.
    revision: u64,
    /// The keyword field.
    #[cfg_attr(
        not(any(target_os = "linux", target_arch = "wasm32")),
        allow(dead_code)
    )]
    pub keyword: String,
    pub note: Option<&'static str>,
}

/// Keywords' push rule actions: notify with a sound and highlight, as a
/// mention does.
#[cfg(any(target_os = "linux", target_arch = "wasm32"))]
pub fn keyword_actions() -> Value {
    json!(["notify", {"set_tweak": "sound", "value": "default"}, {"set_tweak": "highlight"}])
}

/// Why a keyword can't be added, if it can't. `existing` are the account's.
#[cfg(any(target_os = "linux", target_arch = "wasm32"))]
pub fn keyword_problem(keyword: &str, existing: &[String]) -> Option<&'static str> {
    if keyword.is_empty() {
        Some("Type a word to be notified about.")
    } else if keyword.chars().count() > 64 {
        Some("Keep a keyword under 64 characters.")
    } else if keyword.starts_with('.') || keyword.contains('/') || keyword.contains('\\') {
        Some("A keyword can’t start with a dot or contain slashes.")
    } else if existing.iter().any(|k| k.eq_ignore_ascii_case(keyword)) {
        Some("That keyword is already there.")
    } else {
        None
    }
}

impl Settings {
    /// This device's settings, its theme applied (palette.rs).
    pub fn load() -> Self {
        // Tests never read the user's own profile.
        #[cfg(test)]
        let local = Local::default();
        #[cfg(not(test))]
        let local = store::load().unwrap_or_default();
        palette::set(local.theme);
        Self {
            local,
            ..Default::default()
        }
    }
    /// Signed out or another account: its synced settings go, this
    /// device's stay.
    pub fn forget_account(&mut self) {
        *self = Self {
            local: self.local,
            revision: self.revision + 1,
            ..Default::default()
        };
    }
    /// A synced value from the account data, now or as it changes.
    pub fn synced(&mut self, value: Synced) {
        self.revision += 1;
        match value {
            Synced::Appearance(a) => self.appearance = a,
            Synced::PreviewDefault(on) => self.preview_default = Some(on),
        }
    }
    fn saved(&mut self, value: Synced, revision: u64) {
        if revision == self.revision {
            self.synced(value);
        }
    }
}

impl App {
    /// Saves of synced settings in flight.
    fn saving(&self) -> impl Iterator<Item = &Saving> {
        self.pending.values().filter_map(|r| match r {
            Request::Setting(s) => Some(s),
            _ => None,
        })
    }
    /// The appearance as shown: a save in flight over the synced value.
    pub fn appearance(&self) -> Appearance {
        self.saving()
            .filter_map(|s| match s {
                Saving::Synced(Synced::Appearance(a), _) => Some(*a),
                _ => None,
            })
            .last()
            .unwrap_or(self.settings.appearance)
    }
    pub fn compact(&self) -> bool {
        self.appearance().compact
    }
    /// The timeline's text size, and a size of the cozy layout at that
    /// scale.
    pub fn font_size(&self) -> f32 {
        f32::from(
            self.settings
                .local
                .font_size
                .clamp(*FONT_SIZES.start(), *FONT_SIZES.end()),
        )
    }
    pub fn scaled(&self, size: f32) -> f32 {
        (size * self.font_size() / f32::from(FONT_SIZE)).round()
    }
    /// Read receipts show as pictures at the right of the timeline.
    pub fn receipt_pictures(&self) -> bool {
        self.settings.local.receipts == Receipts::Pictures
    }
    /// The link preview default as shown, None until known.
    pub fn preview_default(&self) -> Option<bool> {
        self.saving()
            .filter_map(|s| match s {
                Saving::Synced(Synced::PreviewDefault(on), _) => Some(*on),
                _ => None,
            })
            .last()
            .or(self.settings.preview_default)
    }
    pub fn saving_preview_default(&self) -> bool {
        self.saving()
            .any(|s| matches!(s, Saving::Synced(Synced::PreviewDefault(_), _)))
    }
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    pub fn desktop_notifications(&self) -> bool {
        self.settings.local.desktop_notifications
    }
    /// The group room default as shown: true for all messages. None
    /// while the push rules haven't come or lack the rule.
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    pub fn all_messages(&self) -> Option<bool> {
        self.saving()
            .filter_map(|s| match s {
                Saving::AllMessages(all) => Some(*all),
                _ => None,
            })
            .last()
            .or(self.alerts.all_messages)
    }
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    pub fn saving_all_messages(&self) -> bool {
        self.saving().any(|s| matches!(s, Saving::AllMessages(_)))
    }
    /// The account's keywords as shown: those being added, without those
    /// being removed.
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    pub fn keywords(&self) -> Vec<(String, bool)> {
        let mut list: Vec<(String, bool)> = self
            .alerts
            .keywords
            .iter()
            .map(|k| (k.clone(), false))
            .collect();
        for s in self.saving() {
            if let Saving::Keyword(k, add) = s {
                list.retain(|(old, _)| old != k);
                if *add {
                    list.push((k.clone(), true));
                }
            }
        }
        list
    }

    fn save_local(&mut self, local: Local) {
        self.settings.local = local;
        self.settings.note = store::save(local).err();
    }

    fn save_synced(&mut self, value: Synced) {
        if !self.logged_in || !self.verified || !self.connected {
            return;
        }
        let revision = self.settings.revision;
        self.command(
            |id| crate::engine::Command::SaveSetting { id, setting: value },
            Request::Setting(Saving::Synced(value, revision)),
        );
    }

    pub fn settings_input(&mut self, input: Input) -> Task<Msg> {
        match input {
            // Drawn from the next frame on, and kept on this device.
            Input::Theme(theme) => {
                palette::set(theme);
                if theme != self.settings.local.theme {
                    self.save_local(Local {
                        theme,
                        ..self.settings.local
                    });
                }
            }
            Input::FontSize(px) => {
                let px = px.clamp(*FONT_SIZES.start(), *FONT_SIZES.end());
                if px != self.settings.local.font_size {
                    self.save_local(Local {
                        font_size: px,
                        ..self.settings.local
                    });
                }
            }
            Input::Receipts(receipts) => {
                if receipts != self.settings.local.receipts {
                    self.save_local(Local {
                        receipts,
                        ..self.settings.local
                    });
                }
                // The readers' list belongs to the pictures.
                if receipts == Receipts::Text {
                    self.readers = None;
                }
            }
            Input::Compact(compact) => {
                if compact != self.compact() {
                    self.save_synced(Synced::Appearance(Appearance { compact }));
                }
            }
            Input::PreviewDefault(on) => {
                if self.preview_default().is_some_and(|now| now != on)
                    && !self.saving_preview_default()
                {
                    self.save_synced(Synced::PreviewDefault(on));
                }
            }
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Input::Desktop(on) => {
                self.save_local(Local {
                    desktop_notifications: on,
                    ..self.settings.local
                });
                if !on {
                    self.drop_alerts();
                    #[cfg(target_arch = "wasm32")]
                    if crate::notifications::browser::push_enabled(&self.matrix_id)
                        || self.alerts.push_busy
                    {
                        return self.configure_web_push(false);
                    }
                }
            }
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Input::AllMessages(all) => self.set_all_messages(all),
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Input::KeywordField(text) => {
                self.settings.keyword = text.chars().take(80).collect();
                self.settings.note = None;
            }
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Input::AddKeyword => self.add_keyword(),
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Input::RemoveKeyword(keyword) => self.remove_keyword(keyword),
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Input::OpenStatus => {
                self.account = false;
                return self.update(Msg::Presence(crate::presence::Input::Menu(true)));
            }
        }
        Task::none()
    }

    /// The default for group rooms: `.m.rule.message` and
    /// `.m.rule.encrypted` notify, or not (mentions and keywords still do,
    /// by their own rules). Direct messages keep their own rules.
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    fn set_all_messages(&mut self, all: bool) {
        use crate::notifications::{RuleChange, RuleKind};
        if !self.logged_in
            || !self.verified
            || !self.connected
            || self.saving_all_messages()
            || self.all_messages().is_none_or(|now| now == all)
        {
            return;
        }
        let actions = if all { json!(["notify"]) } else { json!([]) };
        for rule in crate::notifications::GROUP_RULES {
            self.send_push_rule(
                RuleKind::Underride,
                rule,
                RuleChange::Actions(actions.clone()),
                Request::Setting(Saving::AllMessages(all)),
            );
        }
    }

    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    fn add_keyword(&mut self) {
        use crate::notifications::{RuleChange, RuleKind};
        if !self.logged_in || !self.verified || !self.connected || !self.alerts.ready {
            return;
        }
        let keyword = self.settings.keyword.trim().to_owned();
        let existing: Vec<String> = self.keywords().into_iter().map(|(k, _)| k).collect();
        if let Some(why) = keyword_problem(&keyword, &existing) {
            self.settings.note = Some(why);
            return;
        }
        self.settings.keyword.clear();
        self.settings.note = None;
        self.send_push_rule(
            RuleKind::Content,
            &keyword,
            RuleChange::Keyword {
                pattern: keyword.clone(),
                actions: keyword_actions(),
            },
            Request::Setting(Saving::Keyword(keyword.clone(), true)),
        );
    }

    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    fn remove_keyword(&mut self, keyword: String) {
        use crate::notifications::{RuleChange, RuleKind};
        if !self.logged_in
            || !self.verified
            || !self.connected
            || self
                .saving()
                .any(|s| matches!(s, Saving::Keyword(k, _) if *k == keyword))
        {
            return;
        }
        self.send_push_rule(
            RuleKind::Content,
            &keyword,
            RuleChange::Delete,
            Request::Setting(Saving::Keyword(keyword.clone(), false)),
        );
    }

    /// The homeserver's answer to a save.
    pub fn setting_saved(&mut self, saving: Saving, ok: bool) {
        match saving {
            Saving::Synced(value, revision) => {
                if ok {
                    self.settings.saved(value, revision);
                } else {
                    self.status = "Couldn’t save the setting. Try again.".into();
                }
            }
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Saving::AllMessages(all) => {
                // The push rules sync back; until then, show what was saved.
                if ok {
                    self.alerts.all_messages = Some(all);
                } else {
                    self.status = "Couldn’t change the notification default. Try again.".into();
                }
            }
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Saving::Keyword(keyword, add) => {
                if ok {
                    self.alerts.keywords.retain(|k| *k != keyword);
                    if add {
                        self.alerts.keywords.push(keyword);
                    }
                } else {
                    self.status = if add {
                        "Couldn’t add the keyword. Try again."
                    } else {
                        "Couldn’t remove the keyword. Try again."
                    }
                    .into();
                }
            }
        }
    }
}

mod store {
    // Tests never read the user's profile (Settings::load).
    #![cfg_attr(test, allow(dead_code))]
    use super::Local;
    const FAILED: &str = "Couldn’t save the setting on this device.";

    #[cfg(not(target_arch = "wasm32"))]
    fn path() -> Option<std::path::PathBuf> {
        Some(crate::engine::profile_root().ok()?.join("settings.json"))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn load() -> Option<Local> {
        serde_json::from_slice(&std::fs::read(path()?).ok()?).ok()
    }

    /// Tests never write the user's profile either.
    #[cfg(test)]
    pub fn save(_: Local) -> Result<(), &'static str> {
        Ok(())
    }

    #[cfg(all(not(target_arch = "wasm32"), not(test)))]
    pub fn save(local: Local) -> Result<(), &'static str> {
        let path = path().ok_or(FAILED)?;
        let dir = path.parent().ok_or(FAILED)?;
        std::fs::create_dir_all(dir).map_err(|_| FAILED)?;
        // Replace the file whole, so a crash never leaves half a file.
        let next = path.with_extension("json.new");
        let bytes = serde_json::to_vec_pretty(&local).map_err(|_| FAILED)?;
        std::fs::write(&next, bytes).map_err(|_| FAILED)?;
        std::fs::rename(&next, &path).map_err(|_| FAILED)
    }

    #[cfg(target_arch = "wasm32")]
    const KEY: &str = "untethered:settings:v1";

    #[cfg(target_arch = "wasm32")]
    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load() -> Option<Local> {
        serde_json::from_str(&storage()?.get_item(KEY).ok()??).ok()
    }

    #[cfg(all(target_arch = "wasm32", not(test)))]
    pub fn save(local: Local) -> Result<(), &'static str> {
        let value = serde_json::to_string(&local).map_err(|_| FAILED)?;
        storage()
            .ok_or(FAILED)?
            .set_item(KEY, &value)
            .map_err(|_| FAILED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Account, Command, Event, Recovery};

    fn signed_in() -> (App, async_channel::Receiver<Command>) {
        let (transfers, _) = async_channel::bounded(1);
        let (tx, rx) = async_channel::bounded(64);
        let mut app = App::new(transfers);
        app.sdk = Some(tx);
        app.connected = true;
        app.engine_event(Event::Account(Account {
            logged_in: true,
            user_id: "@me:x".into(),
            display_name: Some("Me".into()),
            avatar: None,
            verified: true,
            identity: true,
            recovery: Recovery::Enabled,
        }));
        while rx.try_recv().is_ok() {}
        (app, rx)
    }

    fn sent(rx: &async_channel::Receiver<Command>) -> Vec<Command> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[test]
    fn compact_display_saves_to_the_account_and_a_later_sync_wins() {
        let (mut app, rx) = signed_in();
        assert!(!app.compact());
        let _ = app.update(Msg::Settings(Input::Compact(true)));
        let id = match sent(&rx).as_slice() {
            [
                Command::SaveSetting {
                    id,
                    setting: Synced::Appearance(Appearance { compact: true }),
                },
            ] => *id,
            other => panic!("expected one save, got {}", other.len()),
        };
        assert!(app.compact(), "shown at once");
        app.engine_event(Event::Done { id, result: Ok(()) });
        assert!(app.settings.appearance.compact);
        // Another device turns it back to cozy while a save is in flight:
        // the late answer doesn't undo that.
        let _ = app.update(Msg::Settings(Input::Compact(false)));
        let saves = sent(&rx);
        let [Command::SaveSetting { id, .. }] = saves.as_slice() else {
            panic!("expected one save");
        };
        let id = *id;
        app.engine_event(Event::Setting(Synced::Appearance(Appearance {
            compact: true,
        })));
        app.engine_event(Event::Done { id, result: Ok(()) });
        assert!(app.compact());
    }

    #[test]
    fn signing_out_forgets_the_synced_settings_but_not_this_devices() {
        let (mut app, _rx) = signed_in();
        app.engine_event(Event::Setting(Synced::Appearance(Appearance {
            compact: true,
        })));
        app.engine_event(Event::Setting(Synced::PreviewDefault(false)));
        app.settings.local.font_size = 20;
        app.settings.forget_account();
        assert!(!app.compact());
        assert_eq!(app.preview_default(), None);
        assert_eq!(app.font_size(), 20.);
        assert_eq!(app.scaled(16.), 20.);
    }

    #[test]
    fn receipt_pictures_stay_on_this_device_and_old_files_show_text() {
        let (mut app, rx) = signed_in();
        assert!(!app.receipt_pictures(), "Seen by text unless chosen");
        let _ = app.update(Msg::Settings(Input::Receipts(Receipts::Pictures)));
        assert!(app.receipt_pictures());
        assert!(sent(&rx).is_empty(), "nothing goes to the account");
        let saved = serde_json::to_value(app.settings.local).unwrap();
        assert_eq!(saved["receipts"], "pictures");
        app.readers = Some(("!r:x".into(), "$e".into()));
        let _ = app.update(Msg::Settings(Input::Receipts(Receipts::Text)));
        assert!(!app.receipt_pictures());
        assert_eq!(app.readers, None, "the readers' list closes with them");
        // A settings.json from before the choice, or from a later version
        // with a style this one lacks, keeps its other settings.
        let old: Local =
            serde_json::from_value(json!({"theme": "light", "font_size": 20})).unwrap();
        assert_eq!((old.receipts, old.font_size), (Receipts::Text, 20));
        let later: Local =
            serde_json::from_value(json!({"theme": "ash", "receipts": "bubbles"})).unwrap();
        assert_eq!(later.receipts, Receipts::Text);
        assert_eq!(later.theme, palette::Theme::Ash);
    }

    #[test]
    fn the_link_preview_default_saves_once_known() {
        let (mut app, rx) = signed_in();
        let _ = app.update(Msg::Settings(Input::PreviewDefault(false)));
        assert!(
            sent(&rx).is_empty(),
            "nothing before the account data is read"
        );
        app.engine_event(Event::Setting(Synced::PreviewDefault(true)));
        let _ = app.update(Msg::Settings(Input::PreviewDefault(false)));
        assert!(matches!(
            sent(&rx).as_slice(),
            [Command::SaveSetting {
                setting: Synced::PreviewDefault(false),
                ..
            }]
        ));
        assert_eq!(app.preview_default(), Some(false));
    }

    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    fn rules(all: bool, keywords: &[&str]) -> Value {
        let content: Vec<Value> = keywords
            .iter()
            .map(|k| json!({"rule_id": k, "pattern": k, "enabled": true, "default": false, "actions": keyword_actions()}))
            .chain([json!({"rule_id": ".m.rule.contains_user_name", "pattern": "me", "enabled": true, "default": true, "actions": ["notify"]})])
            .collect();
        json!({"global": {
            "override": [],
            "content": content,
            "room": [],
            "underride": [
                {"rule_id": ".m.rule.message", "default": true, "enabled": true, "conditions": [],
                 "actions": if all { json!(["notify"]) } else { json!([]) }},
                {"rule_id": ".m.rule.encrypted", "default": true, "enabled": true, "conditions": [],
                 "actions": if all { json!(["notify"]) } else { json!([]) }},
            ],
        }})
    }

    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    #[test]
    fn the_group_default_changes_both_message_rules_actions() {
        use crate::notifications::{RuleChange, RuleKind};
        let (mut app, rx) = signed_in();
        let _ = app.update(Msg::Settings(Input::AllMessages(false)));
        assert!(sent(&rx).is_empty(), "nothing before the push rules come");
        app.engine_push_rules(&rules(true, &[]));
        assert_eq!(app.all_messages(), Some(true));
        let _ = app.update(Msg::Settings(Input::AllMessages(false)));
        let changes: Vec<(i64, String)> = sent(&rx)
            .into_iter()
            .filter_map(|c| match c {
                Command::PushRule {
                    id,
                    kind: RuleKind::Underride,
                    rule_id,
                    change: RuleChange::Actions(actions),
                } if actions == json!([]) => Some((id, rule_id)),
                _ => None,
            })
            .collect();
        let ids: Vec<&str> = changes.iter().map(|(_, r)| r.as_str()).collect();
        assert_eq!(ids, crate::notifications::GROUP_RULES);
        assert_eq!(app.all_messages(), Some(false), "shown while saving");
        let _ = app.update(Msg::Settings(Input::AllMessages(true)));
        assert!(sent(&rx).is_empty(), "one change at a time");
        for (id, _) in changes {
            app.engine_event(Event::Done { id, result: Ok(()) });
        }
        assert_eq!(app.alerts.all_messages, Some(false));
        // The rules sync back as saved.
        app.engine_push_rules(&rules(false, &[]));
        assert_eq!(app.all_messages(), Some(false));
    }

    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    #[test]
    fn keywords_are_content_rules_added_and_removed() {
        use crate::notifications::{RuleChange, RuleKind};
        let (mut app, rx) = signed_in();
        app.engine_push_rules(&rules(true, &["deploy"]));
        assert_eq!(
            app.keywords(),
            [("deploy".to_owned(), false)],
            "server's own rules aren't keywords"
        );
        let _ = app.update(Msg::Settings(Input::KeywordField(" Deploy ".into())));
        let _ = app.update(Msg::Settings(Input::AddKeyword));
        assert!(sent(&rx).is_empty());
        assert!(app.settings.note.is_some(), "already there");
        let _ = app.update(Msg::Settings(Input::KeywordField(" pizza ".into())));
        let _ = app.update(Msg::Settings(Input::AddKeyword));
        let id = match sent(&rx).as_slice() {
            [
                Command::PushRule {
                    id,
                    kind: RuleKind::Content,
                    rule_id,
                    change: RuleChange::Keyword { pattern, actions },
                },
            ] if rule_id == "pizza" && pattern == "pizza" && *actions == keyword_actions() => *id,
            _ => panic!("expected a content rule for pizza"),
        };
        assert!(app.settings.keyword.is_empty());
        assert_eq!(
            app.keywords(),
            [("deploy".to_owned(), false), ("pizza".to_owned(), true)]
        );
        app.engine_event(Event::Done { id, result: Ok(()) });
        assert_eq!(app.alerts.keywords, ["deploy", "pizza"]);
        let _ = app.update(Msg::Settings(Input::RemoveKeyword("deploy".into())));
        assert!(matches!(
            sent(&rx).as_slice(),
            [Command::PushRule {
                kind: RuleKind::Content,
                rule_id,
                change: RuleChange::Delete,
                ..
            }] if rule_id == "deploy"
        ));
        assert_eq!(app.keywords(), [("pizza".to_owned(), false)]);
    }

    #[test]
    fn every_settings_page_draws() {
        use crate::view::user_settings::Page;
        let (mut app, _rx) = signed_in();
        let mut pages = vec![
            Page::Account,
            Page::Privacy,
            Page::Appearance,
            Page::Keybinds,
            Page::Emoji,
        ];
        #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
        pages.push(Page::Notifications);
        #[cfg(calls)]
        pages.push(Page::Voice);
        for page in pages {
            let _ = app.update(Msg::SettingsPage(page));
            assert!(app.account);
            assert_eq!(app.settings_page, page);
            drop(app.view());
        }
        // Compact display and a larger font draw the timeline too.
        app.settings.local.font_size = 24;
        app.settings.appearance.compact = true;
        let _ = app.update(Msg::Back);
        drop(app.view());
    }

    #[test]
    fn appearance_reads_and_writes_its_account_data() {
        assert!(!Appearance::from_content(&Value::Null).compact);
        assert!(!Appearance::from_content(&json!({"message_display": "cozy"})).compact);
        assert!(Appearance::from_content(&json!({"message_display": "compact"})).compact);
        let compact = Appearance { compact: true };
        assert_eq!(Appearance::from_content(&compact.content()), compact);
    }

    #[test]
    fn local_settings_fill_in_what_an_older_file_lacks() {
        let local: Local = serde_json::from_str("{}").unwrap();
        assert_eq!(local, Local::default());
        let local: Local = serde_json::from_str(r#"{"font_size": 20}"#).unwrap();
        assert_eq!(local.font_size, 20);
        assert!(local.desktop_notifications);
        assert_eq!(local.theme, palette::Theme::Dark);
    }

    #[test]
    fn the_theme_is_kept_on_this_device_by_name() {
        use palette::Theme;
        for theme in Theme::ALL {
            let local = Local {
                theme,
                ..Local::default()
            };
            let saved = serde_json::to_value(local).unwrap();
            assert_eq!(saved["theme"], theme.key());
            assert_eq!(serde_json::from_value::<Local>(saved).unwrap(), local);
        }
        // A later version's theme, or junk, is Dark; the rest stays.
        let local: Local =
            serde_json::from_str(r#"{"theme": "midnight", "font_size": 20}"#).unwrap();
        assert_eq!((local.theme, local.font_size), (Theme::Dark, 20));
    }

    #[test]
    fn a_theme_applies_at_once() {
        use palette::Theme;
        let (mut app, rx) = signed_in();
        assert_eq!(palette::current(), Theme::Dark);
        let _ = app.update(Msg::Settings(Input::Theme(Theme::Light)));
        assert_eq!(
            palette::current(),
            Theme::Light,
            "drawn from the next frame"
        );
        assert_eq!(palette::pal(), &palette::LIGHT);
        assert_eq!(
            app.settings.local.theme,
            Theme::Light,
            "kept on this device"
        );
        assert!(sent(&rx).is_empty(), "nothing goes to the account");
        assert_eq!(app.theme(), Theme::Light.iced());
        drop(app.view());
        let _ = app.update(Msg::Settings(Input::Theme(Theme::Onyx)));
        assert_eq!(palette::current(), Theme::Onyx);
        let _ = app.update(Msg::Settings(Input::Theme(Theme::Dark)));
        assert_eq!(palette::current(), Theme::Dark);
        assert_eq!(
            app.theme(),
            iced::Theme::Dark,
            "Iced's own dark theme, as before"
        );
    }

    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    #[test]
    fn keywords_must_be_new_short_and_plain() {
        let have = vec!["Deploy".to_owned()];
        assert!(keyword_problem("", &have).is_some());
        assert!(
            keyword_problem("deploy", &have).is_some(),
            "case-insensitive"
        );
        assert!(keyword_problem(".m.rule", &have).is_some());
        assert!(keyword_problem("a/b", &have).is_some());
        assert!(keyword_problem(&"x".repeat(65), &have).is_some());
        assert_eq!(keyword_problem("pizza", &have), None);
    }
}
