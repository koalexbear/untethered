//! Use gomuks timeline order (not sender timestamps, DB event IDs, or context
//! rows) for read markers. Private unless the account opts into public receipts.
use crate::{
    App, Msg, Request,
    rooms::{self},
};
use iced::Task;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct State {
    pub marked: bool,
    pub messages: u64,
    pub highlights: u64,
    pub fully_read: Option<String>,
    timeline: BTreeMap<i64, String>,
    /// The engine's latest remote event, which may be an edit or reaction
    /// that has no message of its own.
    latest: Option<String>,
    preview: Option<String>,
    attempted: Option<String>,
    // One current main-timeline receipt per reader, even across re-pagination.
    readers: BTreeMap<String, (String, i64)>,
}
impl State {
    /// Timeline order and receipts from the matrix-sdk engine's snapshot:
    /// `events` are sent events in timeline order, `receipts` are
    /// (event, reader, timestamp).
    pub fn apply_engine<'a>(
        &mut self,
        events: impl Iterator<Item = &'a str>,
        receipts: impl Iterator<Item = (&'a str, &'a str, i64)>,
    ) {
        self.timeline = events.zip(1..).map(|(id, n)| (n, id.to_owned())).collect();
        self.preview = None;
        for (event, user, ts) in receipts {
            if self.readers.get(user).is_none_or(|(_, old)| ts >= *old) {
                self.readers.insert(user.to_owned(), (event.to_owned(), ts));
            }
        }
    }
    pub fn set_latest(&mut self, latest: Option<String>) {
        self.latest = latest;
    }
    /// What reading the room marks read: its latest event, also when that is
    /// an edit of the last message (which has no row of its own).
    pub fn target(&self) -> Option<&str> {
        self.latest
            .as_deref()
            .or_else(|| self.timeline.last_key_value().map(|(_, e)| e.as_str()))
            .or(self.preview.as_deref())
    }
    /// Who has read up to each event, and when (0 if the receipt has no
    /// time): each reader once, at the newest event they've read, never
    /// `me`; in user ID order.
    pub fn seen(&self, me: &str) -> BTreeMap<&str, Vec<(&str, i64)>> {
        let mut by_event = BTreeMap::new();
        for (user, (id, ts)) in &self.readers {
            if user != me {
                by_event
                    .entry(id.as_str())
                    .or_insert_with(Vec::new)
                    .push((user.as_str(), *ts));
            }
        }
        by_event
    }
    /// Count unread messages across the whole room. Add a time only when
    /// the read marker has a loaded message row with a known timestamp.
    pub(crate) fn unread_summary<'a>(
        &self,
        room: &'a rooms::Room,
    ) -> Option<(u64, Option<&'a str>)> {
        if self.messages == 0 {
            return None;
        }
        let since = self
            .fully_read
            .as_deref()
            .and_then(|event| room.by_id(event))
            .filter(|post| post.time > 0)
            .map(|post| post.clock.as_str());
        Some((self.messages, since))
    }

    pub fn divider<'a>(&'a self, room: &rooms::Room) -> Option<&'a str> {
        let marker = self.fully_read.as_ref()?;
        // A fully-read marker may be on an edit, reaction or room state,
        // none of which has its own row in the rendered message list.
        let mut later = self
            .timeline
            .values()
            .skip_while(|id| *id != marker)
            .skip(1);
        later
            .find(|id| room.by_id(id).is_some())
            .map(String::as_str)
    }
}
/// How many readers' pictures a row shows: Element's three.
pub const PICTURES: usize = 3;

/// A row's readers as its receipt pictures show them (view/receipts.rs):
/// those `seen` has at the row's messages, given as (event, author), but
/// never a message's author, who read it by sending it ("Seen by" leaves
/// them out too); the latest reader first. A gallery row gathers several
/// messages; a reader is at one event only, so each comes once.
pub fn row_readers<'a, 'b>(
    seen: &BTreeMap<&str, Vec<(&'a str, i64)>>,
    posts: impl IntoIterator<Item = (&'b str, &'b str)>,
) -> Vec<(&'a str, i64)> {
    let mut readers: Vec<(&'a str, i64)> = posts
        .into_iter()
        .filter_map(|(event, author)| Some((seen.get(event)?, author)))
        .flat_map(|(list, author)| list.iter().copied().filter(move |(u, _)| *u != author))
        .collect();
    readers.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    readers
}

/// Of `readers` on a row, how many pictures show and the "+N" after them:
/// all of up to [`PICTURES`]; past that, one fewer and the count of the
/// rest, so "+N" takes the last picture's place and never says "+1".
pub fn pictures_shown(readers: usize) -> (usize, usize) {
    if readers <= PICTURES {
        (readers, 0)
    } else {
        (PICTURES - 1, readers - (PICTURES - 1))
    }
}

#[derive(Default)]
pub struct Sharing {
    pub public: bool,
    revision: u64,
}
impl Sharing {
    /// The preference as synced by the matrix-sdk engine.
    pub fn set_from_engine(&mut self, public: bool) {
        self.update(public)
    }
    fn update(&mut self, value: bool) {
        self.revision += 1;
        self.public = value;
    }
    pub fn saved(&mut self, value: bool, revision: u64) {
        if revision == self.revision {
            self.update(value);
        }
    }
}
impl App {
    pub fn changing_read_sharing(&self) -> bool {
        self.pending
            .values()
            .any(|p| matches!(p, Request::ShareReads(..)))
    }
    pub fn set_read_sharing(&mut self, value: bool) {
        if !self.verified
            || !self.connected
            || !self.logged_in
            || self.changing_read_sharing()
            || self.read_sharing.public == value
        {
            return;
        }
        // Account data, synced to every device (engine/settings.rs).
        self.command(
            |id| crate::engine::Command::ShareReads { id, public: value },
            Request::ShareReads(value, self.read_sharing.revision),
        );
    }
    /// Opens who has read up to `event` in the open room, or closes the
    /// list (None, or the same event again).
    pub fn show_readers(&mut self, event: Option<String>) {
        let next = event.map(|e| (self.selected.clone(), e));
        self.readers = if next.is_some() && next != self.readers {
            next
        } else {
            None
        };
    }
    /// The event whose readers' list is open in the open room.
    pub fn readers_open(&self) -> Option<&str> {
        self.readers
            .as_ref()
            .filter(|(room, _)| *room == self.selected)
            .map(|(_, event)| event.as_str())
    }
    pub fn reading_focused(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            if crate::web_accessibility::active() {
                return false;
            }
            web_sys::window()
                .and_then(|w| w.document())
                .is_some_and(|d| !d.hidden() && d.has_focus().unwrap_or(false))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.focused
        }
    }
    pub fn writing_read(&self, room: &str) -> bool {
        self.pending
            .values()
            .any(|p| matches!(p,Request::ReadState(r,_) if r==room))
    }
    /// The timeline stays mounted beneath Iced's modal layers. A row inside
    /// the scroll viewport can still be completely hidden by one of them.
    pub(crate) fn conversation_visible(&self) -> bool {
        self.room_editor_visible() && self.chat_uncovered()
    }

    pub(crate) fn chat_uncovered(&self) -> bool {
        // The incoming call card may lie over the newest messages.
        #[cfg(target_os = "linux")]
        if self.inbox.ringing.is_some() {
            return false;
        }
        self.search.is_none() && self.chat_reachable()
    }

    /// Whether you can write in the chat: nothing modal is over it. You can
    /// still click and type around an incoming call's card, and in a thread
    /// beside the search results.
    pub(crate) fn chat_reachable(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.stage_shown() && !self.call.as_ref().is_some_and(|c| c.chat_docked) {
            return false;
        }
        // The browser's reader shows the verification prompt beside its chat
        // (web_accessibility.rs).
        #[cfg(target_arch = "wasm32")]
        let reader = crate::web_accessibility::active();
        #[cfg(not(target_arch = "wasm32"))]
        let reader = false;
        !self.closing
            && !self.show_rooms
            && !self.account
            && self.setup.is_none()
            && self.mentions.is_none()
            && self.reporting.is_none()
            && self.invite_open.is_none()
            && self.room_preview.is_none()
            && self.explore.page.is_none()
            && self.viewer.is_none()
            && self.image_editor.is_none()
            && !self.server_menu
            && self.switcher.is_none()
            && self.server_settings.page.is_none()
            && self.forwarding.is_none()
            && self.new_message.is_none()
            && self.polling.is_none()
            && self.names.form.is_none()
            && self.rail.settings.is_none()
            && self.presence.dialog.is_none()
            && !self.shortcuts.open
            && !self.context_menu.is_open()
            && self.sdk_ui.profile.card.is_none()
            && self.sdk_ui.recovery_key.is_none()
            && (reader || self.sdk_ui.verification.is_none())
    }

    pub fn auto_target(&self) -> Option<(&str, &str)> {
        if !self.logged_in
            || !self.verified
            || !self.connected
            || !self.conversation_visible()
            || self.scrolled_away
            || self.writing_read(&self.selected)
        {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.focused {
            return None;
        }
        let r = self.live.list.get(&self.selected)?;
        let id = r.read.target()?;
        if !r.unread || r.read.marked || r.read.attempted.as_deref() == Some(id) {
            return None;
        }
        let visible = r.read.timeline.values().rev().find_map(|id| r.by_id(id))?;
        visible
            .reactable
            .then_some((id, visible.event_id.as_deref()?))
    }
    pub fn check_reading(&self) -> Task<Msg> {
        if !self.reading_focused() {
            return Task::none();
        }
        let main = self.auto_target().map(|(id, visible)| {
            let (room, id, visible) = (self.selected.clone(), id.to_owned(), visible.to_owned());
            crate::search::bookmark::visible_at_tail(self.timeline_id(), &visible).map(
                move |at_tail| Msg::ReadVisible(room.clone(), id.clone(), visible.clone(), at_tail),
            )
        });
        Task::batch([main.unwrap_or_else(Task::none), self.check_thread_reading()])
    }
    /// Any room, not just the open one: the sidebar's menu marks others read.
    pub fn mark_room(&mut self, room: String, event: Option<String>) {
        if !self.logged_in || !self.verified || !self.connected || self.writing_read(&room) {
            return;
        }
        let public = self.read_sharing.public && !self.changing_read_sharing();
        let Some(r) = self.live.list.get_mut(&room) else {
            return;
        };
        if let Some(id) = &event {
            if !r.unread || r.read.target() != Some(id.as_str()) {
                return;
            }
            r.read.attempted = Some(id.clone());
            self.rpc(
                "mark_read",
                json!({"room_id":room,"event_id":id,"receipt_type":if public{"m.read"}else{"m.read.private"}}),
                Request::ReadState(room, event),
            );
        } else if !r.unread {
            self.rpc(
                "set_account_data",
                json!({"room_id":room,"type":"m.marked_unread","content":{"unread":true}}),
                Request::ReadState(room, None),
            );
        }
    }
    pub fn read_result(&mut self, room: String, event: Option<String>, ok: bool) {
        if ok {
            return;
        }
        self.status = if self.selected != room {
            let name = self
                .live
                .list
                .get(&room)
                .map_or("a room", |r| r.name.as_str());
            format!("Could not mark {name} read. Try again.")
        } else if event.is_some() {
            "Could not mark this room read. Use Mark read to retry.".into()
        } else {
            "Could not mark this room unread. Try again.".into()
        };
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// Receipts from an engine snapshot of events $1..$5 in order.
    fn read(state: &mut State, receipts: &[(&str, &str, i64)]) {
        state.apply_engine(
            ["$1", "$2", "$3", "$4", "$5"].into_iter(),
            receipts.iter().copied(),
        );
    }

    #[test]
    fn each_readers_picture_sits_on_the_newest_message_they_read() {
        let mut state = State::default();
        read(
            &mut state,
            &[
                ("$2", "@alice:x", 10),
                ("$3", "@bob:x", 20),
                ("$3", "@carol:x", 30),
                ("$5", "@me:x", 50),
                ("$5", "@dave:x", 40),
            ],
        );
        let seen = state.seen("@me:x");
        let row = |event, author| row_readers(&seen, [(event, author)]);
        assert_eq!(row("$1", "@dave:x"), vec![]);
        assert_eq!(row("$2", "@dave:x"), vec![("@alice:x", 10)]);
        // The latest reader first.
        assert_eq!(row("$3", "@dave:x"), vec![("@carol:x", 30), ("@bob:x", 20)]);
        // Not yourself, nor the message's author.
        assert_eq!(row("$5", "@dave:x"), vec![]);
        assert_eq!(row("$5", "@erin:x"), vec![("@dave:x", 40)]);
        // A gallery row gathers its messages' readers.
        assert_eq!(
            row_readers(&seen, [("$2", "@dave:x"), ("$3", "@dave:x")]),
            vec![("@carol:x", 30), ("@bob:x", 20), ("@alice:x", 10)]
        );

        // Alice reads on: her picture moves down to $4. An older receipt
        // (Bob's on $1, say from a paginated page) moves no one back.
        read(
            &mut state,
            &[
                ("$4", "@alice:x", 60),
                ("$1", "@bob:x", 5),
                ("$3", "@carol:x", 30),
            ],
        );
        let seen = state.seen("@me:x");
        let row = |event| row_readers(&seen, [(event, "@dave:x")]);
        assert_eq!(row("$1"), vec![]);
        assert_eq!(row("$2"), vec![]);
        assert_eq!(row("$3"), vec![("@carol:x", 30), ("@bob:x", 20)]);
        assert_eq!(row("$4"), vec![("@alice:x", 60)]);
    }

    #[test]
    fn past_three_pictures_two_show_and_a_count_of_the_rest() {
        assert_eq!(pictures_shown(0), (0, 0));
        assert_eq!(pictures_shown(1), (1, 0));
        assert_eq!(pictures_shown(3), (3, 0));
        assert_eq!(pictures_shown(4), (2, 2));
        assert_eq!(pictures_shown(25), (2, 23));
    }

    #[test]
    fn the_readers_list_toggles_and_belongs_to_its_room() {
        let (transfers, _) = async_channel::bounded(1);
        let mut app = App::new(transfers);
        app.selected = "!a:x".into();
        app.show_readers(Some("$1".into()));
        assert_eq!(app.readers_open(), Some("$1"));
        app.show_readers(Some("$2".into()));
        assert_eq!(app.readers_open(), Some("$2"));
        app.selected = "!b:x".into();
        assert_eq!(app.readers_open(), None, "not shown in another room");
        app.selected = "!a:x".into();
        app.show_readers(Some("$2".into()));
        assert_eq!(app.readers_open(), None, "the same pictures close it");
        app.show_readers(Some("$1".into()));
        app.show_readers(None);
        assert_eq!(app.readers_open(), None);
    }

    #[test]
    fn unread_summary_keeps_the_server_count_when_the_marker_is_unloaded() {
        let mut room = rooms::Room::default();
        room.read.messages = 27;
        room.read.fully_read = Some("$marker".into());
        assert_eq!(room.read.unread_summary(&room), Some((27, None)));

        room.insert(&json!({
            "rowid": 1,
            "event_id": "$marker",
            "type": "m.room.message",
            "timestamp": 1_735_732_800_000i64,
            "sender": "@alice:example.org",
            "content": {"msgtype": "m.text", "body": "Read marker"}
        }));
        let time = room.by_id("$marker").unwrap().clock.as_str();
        assert_eq!(room.read.unread_summary(&room), Some((27, Some(time))));

        room.read.messages = 0;
        assert_eq!(room.read.unread_summary(&room), None);
    }
}
