//! Account-scoped composer text, including captions in rooms with staged files.
//! Keep the attachment payload and upload state out of the draft document.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::collections::BTreeMap;

type Drafts = BTreeMap<String, String>;

/// Return true when the stored text changed. Empty composers have no entry.
pub(crate) fn update(drafts: &mut Drafts, room: &str, text: String) -> bool {
    if room.is_empty() {
        return false;
    }
    if text.is_empty() {
        return drafts.remove(room).is_some();
    }
    if drafts.get(room) == Some(&text) {
        return false;
    }
    drafts.insert(room.to_owned(), text);
    true
}

pub(crate) fn account_key(account: &str) -> String {
    URL_SAFE_NO_PAD.encode(account)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod disk {
    use super::{Drafts, account_key};
    use std::{fs, io, path::Path};

    pub(crate) fn load(root: &Path, account: &str) -> io::Result<Drafts> {
        match fs::read(root.join("drafts").join(account_key(account))) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Drafts::new()),
            Err(err) => Err(err),
        }
    }

    pub(crate) fn save(root: &Path, account: &str, drafts: &Drafts) -> io::Result<()> {
        let dir = root.join("drafts");
        let path = dir.join(account_key(account));
        if drafts.is_empty() {
            return match fs::remove_file(path) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        fs::create_dir_all(&dir)?;
        let mut pending = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut pending, drafts)?;
        pending.as_file().sync_all()?;
        pending.persist(path)?;
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) mod browser {
    use super::{Drafts, account_key};
    use wasm_bindgen::JsValue;

    fn storage() -> Result<web_sys::Storage, JsValue> {
        web_sys::window()
            .ok_or_else(|| JsValue::from_str("No browser window"))?
            .local_storage()?
            .ok_or_else(|| JsValue::from_str("Local storage unavailable"))
    }

    fn key(account: &str) -> String {
        format!("untethered:drafts:v1:{}", account_key(account))
    }

    pub(crate) fn load(account: &str) -> Result<Drafts, JsValue> {
        storage()?
            .get_item(&key(account))?
            .map(|value| {
                serde_json::from_str(&value).map_err(|e| JsValue::from_str(&e.to_string()))
            })
            .unwrap_or_else(|| Ok(Drafts::new()))
    }

    pub(crate) fn save(account: &str, drafts: &Drafts) -> Result<(), JsValue> {
        let storage = storage()?;
        let key = key(account);
        if drafts.is_empty() {
            storage.remove_item(&key)
        } else {
            let value =
                serde_json::to_string(drafts).map_err(|e| JsValue::from_str(&e.to_string()))?;
            storage.set_item(&key, &value)
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::engine::{Command, Event, RoomList, RoomSummary};

    /// An app with unsent text in its open room, `!r:h`, then `rooms` joined.
    fn typed_then(rooms: Vec<RoomSummary>) -> crate::App {
        let (mut app, _commands) = crate::viewer::tests::room_with(vec![]);
        app.editor = iced::widget::text_editor::Content::with_text("unsent");
        app.record_current_draft();
        assert!(app.drafts.contains_key("!r:h"));
        app.engine_event(Event::Rooms(RoomList {
            invites: Vec::new(),
            rooms,
            children: Default::default(),
        }));
        app
    }

    #[test]
    fn leaving_the_open_room_forgets_its_unsent_text() {
        let other = RoomSummary {
            id: "!other:h".into(),
            ..Default::default()
        };
        for (rooms, next) in [(vec![], ""), (vec![other], "!other:h")] {
            let mut app = typed_then(rooms);
            // As closing the window does.
            app.record_current_draft();
            assert_eq!(app.selected, next);
            assert!(app.drafts.is_empty(), "{:?}", app.drafts);
            assert!(app.editor.text().trim().is_empty());
        }
    }

    /// `!r:h` and the room that replaced it, `!new:h`.
    fn upgrade() -> [RoomSummary; 2] {
        let old = RoomSummary {
            id: "!r:h".into(),
            successor: Some("!new:h".into()),
            ..Default::default()
        };
        let new = RoomSummary {
            id: "!new:h".into(),
            predecessor: Some("!r:h".into()),
            ..Default::default()
        };
        [old, new]
    }

    #[test]
    fn an_upgraded_rooms_unsent_text_goes_on_in_the_new_room() {
        let app = typed_then(upgrade().into());
        assert_eq!(app.selected, "!new:h");
        assert_eq!(app.editor.text().trim_end(), "unsent");
        let drafts = app.drafts.iter().map(|(k, v)| (k.as_str(), v.trim_end()));
        assert_eq!(drafts.collect::<Vec<_>>(), [("!new:h", "unsent")]);
        // Until the new room is joined, it waits in the old one.
        let [old, _] = upgrade();
        let app = typed_then(vec![old]);
        assert_eq!(app.selected, "!r:h");
        assert_eq!(app.editor.text().trim_end(), "unsent");
    }

    fn joined(rooms: Vec<RoomSummary>) -> Event {
        Event::Rooms(RoomList {
            invites: Vec::new(),
            rooms,
            children: Default::default(),
        })
    }

    /// `!r:h` open with `text` typed, and what the engine is asked for.
    fn typing(text: &str) -> (crate::App, async_channel::Receiver<Command>) {
        let (mut app, _) = crate::viewer::tests::room_with(vec![]);
        let (sdk, commands) = async_channel::bounded(64);
        app.sdk = Some(sdk);
        app.editor = iced::widget::text_editor::Content::with_text(text);
        app.record_current_draft();
        (app, commands)
    }

    fn photo() -> crate::media::LocalFile {
        crate::media::LocalFile {
            name: "photo.png".into(),
            size: 1,
            origin: crate::media::NativeSource::Path("unused".into()),
        }
    }

    /// The first command `pick` takes, of those sent so far.
    fn sent<T>(
        commands: &async_channel::Receiver<Command>,
        pick: impl FnMut(Command) -> Option<T>,
    ) -> Option<T> {
        std::iter::from_fn(|| commands.try_recv().ok()).find_map(pick)
    }

    #[test]
    fn an_upgrade_keeps_staged_files_and_mentions_with_their_text() {
        let (mut app, commands) = typing("Look at this ");
        app.editor.perform(iced::widget::text_editor::Action::Move(
            iced::widget::text_editor::Motion::DocumentEnd,
        ));
        app.live.list.get_mut("!r:h").unwrap().dm = false;
        let _ = app.mention("@mira:h");
        app.record_current_draft();
        let _ = app.stage_files("!r:h".into(), vec![photo()]);
        let id = app.outbox.rooms["!r:h"][0].id;
        // As from a file uploaded for the old room, whose send failed.
        let staged = app.outbox.get_mut("!r:h", id).unwrap();
        staged.descriptor = Some(serde_json::json!({"msgtype": "m.image"}));
        staged.error = Some("Transfer failed.".into());

        app.engine_event(joined(upgrade().into()));
        assert_eq!(app.selected, "!new:h");
        assert!(app.editor.text().starts_with("Look at this @"));
        assert_eq!(app.outbox.rooms.keys().collect::<Vec<_>>(), ["!new:h"]);
        let carried = &app.outbox.rooms["!new:h"][0];
        assert!(carried.descriptor.is_none(), "uploaded again for this room");
        assert!(carried.error.is_some() && !carried.busy);
        let pills = |room: &str| {
            let field = crate::autocomplete::Field::Composer;
            app.completion.pills(field, room).len()
        };
        assert_eq!((pills("!r:h"), pills("!new:h")), (0, 1));
        // A thumbnail made for it before the upgrade still arrives.
        let thumb = iced::widget::image::Handle::from_rgba(1, 1, vec![0; 4]);
        let _ = app.update(crate::Msg::Thumbnail("!r:h".into(), id, Some(thumb)));
        assert!(app.outbox.rooms["!new:h"][0].thumbnail.is_some());
        // Enter sends the file, not its caption alone.
        let (backend, uploads) = async_channel::bounded(4);
        app.commands = backend;
        while commands.try_recv().is_ok() {}
        let _ = app.update(crate::Msg::Send);
        assert!(app.batch.as_ref().is_some_and(|b| b.room == "!new:h"));
        assert!(uploads.try_recv().is_ok());
        assert!(
            sent(&commands, |c| matches!(c, Command::Send { .. })
                .then_some(()))
            .is_none()
        );
    }

    #[test]
    fn an_upgrade_stops_an_upload_and_stages_its_file_in_the_new_room() {
        let (mut app, _commands) = typing("caption");
        let (backend, uploads) = async_channel::bounded(4);
        app.commands = backend;
        app.live.list.get_mut("!r:h").unwrap().has_metadata = true;
        let _ = app.stage_files("!r:h".into(), vec![photo()]);
        let _ = app.update(crate::Msg::Send);
        let Ok(crate::backend::Command::Upload { id, cancel, .. }) = uploads.try_recv() else {
            panic!("an upload");
        };
        app.engine_event(joined(upgrade().into()));
        assert!(cancel.is_closed() && app.batch.is_none());
        assert!(app.status.contains("upgraded"), "{}", app.status);
        assert_eq!(app.outbox.rooms["!new:h"][0].status_label(), "Ready");
        // One that finished all the same isn't sent.
        app.engine_event(Event::Uploaded {
            id,
            result: Ok(serde_json::json!({"msgtype": "m.image", "url": "mxc://h/1"})),
        });
        assert!(app.batch.is_none() && app.outbox.rooms["!new:h"].len() == 1);
        assert_eq!(app.editor.text().trim_end(), "caption");
    }

    #[test]
    fn a_message_sent_as_its_room_is_upgraded_is_unsent_only_if_it_failed() {
        for delivered in [true, false] {
            let (mut app, commands) = typing("on my way");
            let _ = app.update(crate::Msg::Send);
            let id = sent(&commands, |c| match c {
                Command::Send { id, .. } => Some(id),
                _ => None,
            })
            .expect("the message");
            app.engine_event(joined(upgrade().into()));
            assert_eq!(app.selected, "!new:h");
            assert!(app.editor.text().trim().is_empty(), "not unsent yet");
            // As a later sync does.
            app.engine_event(joined(upgrade().into()));
            assert_eq!(app.drafts.keys().collect::<Vec<_>>(), ["!r:h"]);
            let result = delivered
                .then_some(())
                .ok_or(crate::engine::Failure::Failed);
            app.engine_event(Event::Done { id, result });
            let left = if delivered { "" } else { "on my way" };
            assert_eq!(app.editor.text().trim_end(), left);
            assert_eq!(app.drafts.len(), usize::from(!delivered));
            assert!(!app.drafts.contains_key("!r:h"));
        }
    }

    #[test]
    fn text_stranded_by_an_earlier_upgrade_joins_the_new_rooms() {
        let [_, new] = upgrade();
        let mut app = typed_then(vec![new]);
        assert!(app.drafts.is_empty(), "left, whatever the new room claims");
        assert!(app.selected == "!new:h" && app.editor.text().trim().is_empty());
        // The upgrade came while the app was closed: nothing leaves the list.
        app.editor = iced::widget::text_editor::Content::with_text("here");
        app.record_current_draft();
        app.drafts.insert("!r:h".into(), "stranded".into());
        for _ in 0..2 {
            app.engine_event(Event::Rooms(RoomList {
                invites: Vec::new(),
                rooms: upgrade().into(),
                children: Default::default(),
            }));
            let text = app.editor.text();
            assert_eq!(
                text.split_whitespace().collect::<Vec<_>>(),
                ["here", "stranded"]
            );
            assert_eq!(app.drafts.keys().collect::<Vec<_>>(), ["!new:h"]);
        }
    }

    #[test]
    fn drafts_round_trip_independently_by_account_and_room() {
        let root = tempfile::tempdir().unwrap();
        let mut drafts = Drafts::new();
        assert!(update(&mut drafts, "!chat:example", "unfinished".into()));
        assert!(update(&mut drafts, "!files:example", "caption".into()));
        assert!(!update(&mut drafts, "!chat:example", "unfinished".into()));
        disk::save(root.path(), "@alice:example", &drafts).unwrap();

        assert_eq!(disk::load(root.path(), "@alice:example").unwrap(), drafts);
        assert!(disk::load(root.path(), "@bob:example").unwrap().is_empty());

        assert!(update(&mut drafts, "!chat:example", String::new()));
        assert!(update(&mut drafts, "!files:example", String::new()));
        disk::save(root.path(), "@alice:example", &drafts).unwrap();
        assert!(
            disk::load(root.path(), "@alice:example")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            std::fs::read_dir(root.path().join("drafts"))
                .unwrap()
                .count(),
            0
        );
    }
}

impl crate::App {
    pub(crate) fn record_current_draft(&mut self) {
        if !self.selected.is_empty() && update(&mut self.drafts, &self.selected, self.editor.text())
        {
            self.drafts_changed();
        }
    }

    /// What's unsent in `old`, a joined room that was upgraded, goes on in
    /// the room that replaced it, below what's already there: the text with
    /// its mentions, the files staged with it, and replies to threads, which
    /// stay behind. While `old` is still sending, the answer decides what is
    /// left, so this waits, and runs again then.
    pub(crate) fn carry_unsent(&mut self, old: &str) {
        let new = self.live.newest(old).to_owned();
        if new == old {
            return;
        }
        if !self.sending_from(old) {
            // What it replied to can't be replied to from the new room.
            self.reply_drafts.remove(old);
            if self.stop_batch(old) {
                self.status = "This room was upgraded before your files were sent. \
                               Send them again in the new room."
                    .into();
            }
            self.outbox.carry(old, &new);
            self.completion.carry(old, &new);
            if let Some(text) = self.drafts.remove(old) {
                self.add_to_draft(&new, text);
            }
        }
        self.carry_thread_drafts(old, &new);
    }

    /// Whether a message or file is on its way to `room`, with its draft
    /// kept until the answer.
    pub(crate) fn sending_from(&self, room: &str) -> bool {
        use crate::Request::{MediaSend, Send};
        self.pending
            .values()
            .any(|r| matches!(r, Send(to, ..) | MediaSend(to, _) if to == room))
    }

    /// Put `text` below what's unsent in `room`.
    pub(crate) fn add_to_draft(&mut self, room: &str, mut text: String) {
        if let Some(there) = self.drafts.get(room) {
            text = format!("{there}\n{text}");
        }
        if self.selected == room {
            self.editor = iced::widget::text_editor::Content::with_text(&text);
        }
        self.drafts.insert(room.to_owned(), text);
        self.drafts_changed();
    }

    pub(crate) fn drafts_changed(&mut self) {
        if self.logged_in && !self.matrix_id.is_empty() {
            self.drafts_dirty = true;
            #[cfg(target_arch = "wasm32")]
            self.persist_drafts();
        }
    }

    pub(crate) fn load_drafts(&mut self) {
        self.drafts_dirty = false;
        self.drafts.clear();
        if !self.logged_in || self.matrix_id.is_empty() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let loaded = crate::engine::profile_root()
            .ok()
            .and_then(|root| disk::load(&root, &self.matrix_id).ok());
        #[cfg(target_arch = "wasm32")]
        let loaded = browser::load(&self.matrix_id).ok();
        if let Some(drafts) = loaded {
            self.drafts = drafts;
        }
    }

    pub(crate) fn persist_drafts(&mut self) {
        if !std::mem::take(&mut self.drafts_dirty) {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let saved = crate::engine::profile_root()
            .ok()
            .is_some_and(|root| disk::save(&root, &self.matrix_id, &self.drafts).is_ok());
        #[cfg(target_arch = "wasm32")]
        let saved = browser::save(&self.matrix_id, &self.drafts).is_ok();
        if !saved {
            self.status = "Could not save message drafts on this device.".into();
        }
    }
}
