//! gomuks evaluates Matrix push rules on decrypted content. A room rule can
//! mute ordinary chat without overriding the higher-priority mention rule.
use crate::{App, Msg, Request, rooms::items};
#[cfg(target_arch = "wasm32")]
pub mod browser;
#[cfg(target_os = "linux")]
mod desktop;
pub mod spaces;
use iced::Task;
use iced::time::Instant;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Default,
    All,
    Quiet,
}
impl Mode {
    pub const CHOICES: [Self; 3] = [Self::Default, Self::All, Self::Quiet];
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Account default",
            Self::All => "All messages",
            Self::Quiet => "Mute ordinary",
        }
    }
}
#[derive(Clone)]
pub struct Change {
    room: String,
    mode: Mode,
    enable_next: bool,
}
/// The Matrix push rule kinds the App writes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum RuleKind {
    Override,
    /// Keywords (settings.rs): a pattern matched against message bodies.
    Content,
    Room,
    Underride,
}
impl RuleKind {}
/// A change to one push rule, as the Matrix push rules API makes it.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum RuleChange {
    Enabled(bool),
    Delete,
    /// Create or replace the rule with these Matrix actions, and conditions
    /// for override and underride rules.
    Put {
        actions: Value,
        conditions: Option<Value>,
    },
    /// Create or replace a content rule matching `pattern`.
    Keyword {
        pattern: String,
        actions: Value,
    },
    /// Change only a rule's actions: the only change the server's own
    /// rules (`.m.rule.*`) take besides enabling them.
    Actions(Value),
}
/// The server's default rules for messages in group rooms, which the
/// Notifications page's default changes (settings.rs).
pub const GROUP_RULES: [&str; 2] = [".m.rule.message", ".m.rule.encrypted"];
#[derive(Default)]
pub struct Alerts {
    pub spaces: spaces::Spaces,
    pub panel: bool,
    #[cfg(target_arch = "wasm32")]
    pub asking: bool,
    #[cfg(target_arch = "wasm32")]
    pub push_busy: bool,
    #[cfg(target_arch = "wasm32")]
    pub push_error: bool,
    pub ready: bool,
    // None if the homeserver hasn't supplied an unmodified suppress-all master rule.
    pub dnd: Option<bool>,
    dnd_revision: u64,
    /// The group room default: whether `.m.rule.message` notifies. None
    /// until the rules come, or when the homeserver has no such rule.
    pub all_messages: Option<bool>,
    /// The account's keywords: its own enabled content rules' patterns.
    pub keywords: Vec<String>,
    rules: BTreeMap<String, (Mode, bool)>,
    recent: VecDeque<String>,
    waiting: VecDeque<(String, String, Instant)>,
    outgoing: Vec<Notice>,
    #[cfg(target_os = "linux")]
    desktop: Option<async_channel::Sender<Vec<Notice>>>,
    pub delivery_failed: bool,
}
struct Notice {
    title: String,
    body: String,
    sound: bool,
    room: String,
    event: String,
}
impl Alerts {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// The account's push rules: the `m.push_rules` account data content.
    pub fn ruleset(&mut self, content: &Value) {
        let Some(rules) = content["global"].as_object() else {
            return;
        };
        self.ready = true;
        self.spaces.rules(rules.get("underride"));
        self.set_dnd(
            rules
                .get("override")
                .and_then(Value::as_array)
                .and_then(|rs| {
                    rs.iter().find(|r| {
                        r["rule_id"] == MASTER
                            && r["default"] == true
                            && r["conditions"].as_array().is_some_and(Vec::is_empty)
                            && r["actions"]
                                .as_array()
                                .is_some_and(|a| a.is_empty() || a.as_slice() == ["dont_notify"])
                    })
                })
                .and_then(|r| r["enabled"].as_bool()),
        );
        let underride = rules.get("underride").and_then(Value::as_array);
        self.all_messages = underride
            .and_then(|rs| rs.iter().find(|r| r["rule_id"] == GROUP_RULES[0]))
            .map(|r| r["enabled"] != false && items(&r["actions"]).any(|a| a == "notify"));
        self.keywords = rules
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|r| r["enabled"] != false && r["default"] != true)
            .filter_map(|r| r["pattern"].as_str())
            .map(str::to_owned)
            .collect();
        self.rules.clear();
        for r in rules
            .get("room")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(id) = r["rule_id"].as_str() {
                self.rules.insert(
                    id.into(),
                    (
                        if items(&r["actions"]).any(|a| a == "notify") {
                            Mode::All
                        } else {
                            Mode::Quiet
                        },
                        r["enabled"] == true,
                    ),
                );
            }
        }
    }
    pub fn mode(&self, room: &str) -> Mode {
        self.rules
            .get(room)
            .filter(|(_, on)| *on)
            .map_or(Mode::Default, |(mode, _)| *mode)
    }
    fn set_dnd(&mut self, value: Option<bool>) {
        if self.dnd != value {
            self.dnd_revision += 1;
            self.dnd = value;
        }
        if value == Some(true) {
            self.waiting.clear();
            self.outgoing.clear();
        }
    }
}
/// An incoming call's desktop notification (calls plan U5): the caller and
/// the kind of call, with Decline and Accept (and Accept with video) as its
/// actions.
#[cfg(target_os = "linux")]
pub struct CallNotice {
    pub caller: String,
    pub video: bool,
}
/// What became of a call notification.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallAction {
    Answer(crate::incoming::Answer),
    /// Its body was clicked: show the window.
    Open,
    /// Dismissed, or closed because the ring ended.
    Closed,
    /// No notification service took it.
    Failed,
}
/// Show `notice` until the user acts on it or `close` closes (the ring
/// ended), then take it down.
#[cfg(target_os = "linux")]
pub async fn call_notice(
    notice: CallNotice,
    close: async_channel::Receiver<()>,
) -> (CallAction, Option<String>) {
    desktop::call(notice, close)
        .await
        .unwrap_or((CallAction::Failed, None))
}
fn single_line(s: &str, limit: usize) -> String {
    s.chars()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
const MASTER: &str = ".m.rule.master";
impl App {
    pub fn changing_dnd(&self) -> bool {
        self.pending.values().any(|r| matches!(r, Request::Dnd(..)))
    }
    pub fn quiet_alerts(&self) -> bool {
        self.alerts.dnd == Some(true)
            || self
                .pending
                .values()
                .any(|r| matches!(r, Request::Dnd(true, _)))
    }
    pub fn change_dnd(&mut self, on: bool) {
        if !self.connected
            || !self.logged_in
            || !self.verified
            || self.alerts.dnd != Some(!on)
            || self.changing_dnd()
        {
            return;
        }
        let request = Request::Dnd(on, self.alerts.dnd_revision);
        self.send_push_rule(RuleKind::Override, MASTER, RuleChange::Enabled(on), request);
        if on && self.pending.contains_key(&self.seq) {
            self.apply_quiet();
        }
    }
    /// Notifications waiting to be shown go: this device stopped showing
    /// them (settings.rs).
    pub fn drop_alerts(&mut self) {
        self.alerts.outgoing.clear();
        self.alerts.waiting.clear();
    }
    fn apply_quiet(&mut self) {
        self.alerts.outgoing.clear();
        self.alerts.waiting.clear();
        #[cfg(target_os = "linux")]
        self.inbox.silence_chime();
    }
    pub fn saved_dnd(&mut self, on: bool, revision: u64) {
        // A later change synchronized from another device wins over a late RPC response.
        if revision == self.alerts.dnd_revision {
            self.alerts.set_dnd(Some(on));
        }
        if self.quiet_alerts() {
            self.apply_quiet();
        }
    }
    pub fn notifications_pending(&self, room: &str) -> bool {
        self.pending
            .values()
            .any(|req| matches!(req,Request::NotifyRule(c) if c.room==room))
    }
    pub fn set_notifications(&mut self, room: String, mode: Mode) {
        if self.selected != room
            || !self.logged_in
            || !self.verified
            || !self.connected
            || !self.alerts.ready
            || !self.live.list.contains_key(&room)
            || self.notifications_pending(&room)
            || self.alerts.mode(&room) == mode
        {
            return;
        }
        let change = match mode {
            Mode::Default => RuleChange::Delete,
            Mode::All => RuleChange::Put {
                actions: json!(["notify"]),
                conditions: None,
            },
            Mode::Quiet => RuleChange::Put {
                actions: json!([]),
                conditions: None,
            },
        };
        let enable_next =
            mode != Mode::Default && self.alerts.rules.get(&room).is_some_and(|(_, on)| !*on);
        let id = room.clone();
        self.send_push_rule(
            RuleKind::Room,
            &id,
            change,
            Request::NotifyRule(Change {
                room,
                mode,
                enable_next,
            }),
        );
    }
    pub fn saved_notifications(&mut self, change: Change) {
        if change.enable_next {
            let room = change.room.clone();
            self.send_push_rule(
                RuleKind::Room,
                &room,
                RuleChange::Enabled(true),
                Request::NotifyRule(Change {
                    enable_next: false,
                    ..change
                }),
            );
        } else if change.mode == Mode::Default {
            self.alerts.rules.remove(&change.room);
        } else {
            self.alerts.rules.insert(change.room, (change.mode, true));
        }
    }
    fn reading_notice(&self, notice: &crate::engine::Alert) -> bool {
        self.reading_focused()
            && self.selected == notice.room
            && self.conversation_visible()
            && (!notice.thread_reply
                || self
                    .shown_thread_messages()
                    .any(|message| message.event_id.as_ref() == Some(&notice.event_id)))
    }
    /// A message the matrix-sdk engine's push rule evaluation says to
    /// notify about.
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    pub fn engine_notice(&mut self, notice: crate::engine::Alert) {
        if !self.logged_in
            || !self.verified
            || self.closing
            || notice.sender == self.matrix_id
            || self.blocked.contains(&notice.sender)
            || self.alerts.recent.iter().any(|old| *old == notice.event_id)
        {
            return;
        }
        if !self.live.list.contains_key(&notice.room) {
            return;
        }
        self.alerts.recent.push_back(notice.event_id.clone());
        if self.alerts.recent.len() > 512 {
            self.alerts.recent.pop_front();
        }
        if self.quiet_alerts() || self.reading_notice(&notice) {
            return;
        }
        // Untethered plays its own sound (sounds.rs), with its own switches;
        // the desktop's would come on top of it.
        #[cfg(target_os = "linux")]
        let sound = {
            self.notice_sound(notice.highlight, notice.sound);
            false
        };
        #[cfg(target_arch = "wasm32")]
        let sound = notice.sound;
        let Some(room) = self.live.list.get(&notice.room) else {
            return;
        };
        let title = format!(
            "{} · {}",
            single_line(room.display(&notice.sender), 64),
            single_line(&room.name, 80)
        );
        self.alerts.outgoing.push(Notice {
            title,
            body: single_line(&notice.body, 240),
            sound,
            room: notice.room,
            event: notice.event_id,
        });
    }
    /// Alerts waiting to be shown, as (title, body).
    #[cfg(test)]
    pub fn queued_alerts(&self) -> Vec<(String, String)> {
        self.alerts
            .outgoing
            .iter()
            .map(|n| (n.title.clone(), n.body.clone()))
            .collect()
    }
    /// The account's push rules arrived or changed (matrix-sdk engine).
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    pub fn engine_push_rules(&mut self, content: &Value) {
        self.alerts.ruleset(content);
        // The engine reports the rules after its first sync, with the room
        // list in place.
        self.alerts.spaces.initialized = true;
        if self.alerts.dnd == Some(true) {
            self.apply_quiet();
        }
        self.sync_space_rules();
    }
    pub fn send_push_rule(
        &mut self,
        kind: RuleKind,
        rule_id: &str,
        change: RuleChange,
        request: Request,
    ) {
        let rule_id = rule_id.to_owned();
        self.command(
            |id| crate::engine::Command::PushRule {
                id,
                kind,
                rule_id,
                change,
            },
            request,
        );
    }
    pub fn send_room_account_data(
        &mut self,
        room: &str,
        kind: &str,
        content: Value,
        request: Request,
    ) {
        let (room, kind) = (room.to_owned(), kind.to_owned());
        self.command(
            |id| crate::engine::Command::RoomAccountData {
                id,
                room,
                kind,
                content,
            },
            request,
        );
    }
    pub fn send_alerts(&mut self) -> Task<Msg> {
        let notices = std::mem::take(&mut self.alerts.outgoing);
        if notices.is_empty() || self.quiet_alerts() || !self.desktop_notifications() {
            return Task::none();
        }
        #[cfg(target_arch = "wasm32")]
        {
            if browser::permission() != "granted" {
                return Task::none();
            }
            self.alerts.delivery_failed = false;
            for n in notices {
                if browser::show(
                    &self.matrix_id,
                    &n.room,
                    &n.event,
                    &n.title,
                    &n.body,
                    !n.sound,
                )
                .is_err()
                {
                    self.alerts.delivery_failed = true;
                }
            }
            Task::none()
        }
        #[cfg(target_os = "linux")]
        {
            let notices = match &self.alerts.desktop {
                Some(tx) => match tx.try_send(notices) {
                    Ok(()) => return Task::none(),
                    Err(e) => e.into_inner(),
                },
                None => notices,
            };
            let (tx, rx) = async_channel::unbounded();
            let _ = tx.try_send(notices);
            self.alerts.desktop = Some(tx);
            let user = self.matrix_id.clone();
            Task::stream(iced::stream::channel(8, async move |mut out| {
                use futures_util::SinkExt;
                if desktop::deliver(rx, &user, &mut out).await.is_err() {
                    let _ = out.send(Msg::DesktopDelivery(false)).await;
                }
            }))
        }
    }

    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    pub(super) fn open_message_notice(&mut self, room: String, event: Option<String>) -> Task<Msg> {
        if self.selected != room && self.discussions.has_pending_work() {
            self.status = "Finish your thread reply before switching rooms.".into();
            return Task::none();
        }
        self.end_jump();
        let open = self.open_notice_room(room);
        let jump = match event {
            Some(id) => self.jump(id),
            None => self.anchor_history(),
        };
        Task::batch([open, jump])
    }

    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    pub(super) fn open_notice_room(&mut self, room: String) -> Task<Msg> {
        self.account = false;
        self.section = crate::Section::All;
        self.clear_search();
        self.close_viewer();
        self.update(Msg::Open(room))
    }

    /// Show the window for a notification's click, raised with the click's
    /// activation token where the desktop gave one (tray.rs).
    #[cfg(target_os = "linux")]
    pub(super) fn raise_from_notice(&mut self, token: Option<String>) -> Task<Msg> {
        self.show_window(token.filter(|s| !s.is_empty()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rooms;
    #[cfg(target_os = "linux")]
    #[test]
    fn engine_alerts_skip_own_repeated_and_quiet_messages_and_read_typed_rules() {
        let (tx, _) = async_channel::bounded(4);
        let mut app = App::new(tx);
        app.logged_in = true;
        app.verified = true;
        app.matrix_id = "@me:h".into();
        app.live.list.insert(
            "!r".into(),
            rooms::Room {
                name: "general".into(),
                ..Default::default()
            },
        );
        let alert = |event: &str, sender: &str| crate::engine::Alert {
            room: "!r".into(),
            event_id: event.into(),
            sender: sender.into(),
            body: "hello\nthere".into(),
            thread_reply: false,
            sound: true,
            highlight: false,
        };
        app.engine_notice(alert("$1", "@bob:h"));
        app.engine_notice(alert("$1", "@bob:h"));
        app.engine_notice(alert("$2", "@me:h"));
        assert_eq!(app.alerts.outgoing.len(), 1, "once, and never our own");
        let n = &app.alerts.outgoing[0];
        assert_eq!(n.title, "bob · general");
        assert_eq!(n.body, "hello there");
        // The App chimes itself (sounds.rs), so the popup stays silent.
        assert!(!n.sound);
        assert_eq!(app.sounds.queued(), [crate::sounds::Sound::Message]);
        app.focused = true;
        app.selected = "!r".into();
        app.engine_notice(alert("$main", "@bob:h"));
        assert_eq!(app.alerts.outgoing.len(), 1);
        app.engine_notice(crate::engine::Alert {
            thread_reply: true,
            ..alert("$thread", "@bob:h")
        });
        assert_eq!(
            app.alerts.outgoing.len(),
            2,
            "the reply isn't in the main timeline"
        );
        // The account's rules as Matrix defines them, with DND on.
        app.engine_push_rules(
            &json!({"global":{"override":[{"rule_id":MASTER,"default":true,
            "conditions":[],"actions":[],"enabled":true}],
            "room":[{"rule_id":"!r","actions":[],"enabled":true}]}}),
        );
        assert_eq!(app.alerts.dnd, Some(true));
        assert!(app.alerts.outgoing.is_empty(), "DND drops what was waiting");
        assert!(app.alerts.mode("!r") == Mode::Quiet);
        app.engine_notice(alert("$3", "@bob:h"));
        assert!(app.alerts.outgoing.is_empty(), "nothing while DND is on");
    }
}
