use super::{
    App, BOLD, El, Icon, Msg, composer_editor, composer_send_key, emoji_picker, face, icon,
    icon_button, input_style, label_owned, line_rule, link_preview, nav, plain, scroll_style,
    surface, thin_scrollbar,
};
use crate::engine::{
    Command, Failure, Message,
    pins::Pin,
    threads::{Page, Request, Response},
};
use crate::media::{Kind as MediaKind, LocalFile, Media, PreviewRef};
use crate::palette::pal;
use crate::view::text_field::edit_input;
use iced::{
    Alignment::Center,
    ContentFit, Fill,
    widget::{button, column, container, image, row, scrollable, text, text_editor, tooltip},
};

use crate::engine::rt::Instant;
use std::collections::{BTreeMap, BTreeSet};

const REPLIES: &str = "thread-replies";
const MAX_JUMP_PAGES: u8 = 10;

// Text lives in the same account-scoped store as room drafts. Keep file
// handles in memory only, and track sends even when the panel has closed.
#[derive(Default)]
pub(crate) struct Drafts {
    photos: BTreeMap<String, LocalFile>,
    sending: BTreeMap<i64, String>,
}

fn draft_key(room: &str, root: &str) -> String {
    format!("thread:{}:{room}{root}", room.len())
}

/// The room of a [`draft_key`].
fn draft_room(key: &str) -> Option<&str> {
    let (len, rest) = key.strip_prefix("thread:")?.split_once(':')?;
    rest.get(..len.parse().ok()?)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Panel {
    Pins,
    Threads,
    Replies(String),
}

#[derive(Clone)]
pub(crate) enum Action {
    Open(Panel),
    Close,
    Pin(String, bool),
    Draft(text_editor::Action),
    ToggleEmoji,
    EmojiQuery(String),
    Emoji(String),
    RemoveImage,
    Send,
    More,
    Refresh,
}

#[derive(Default)]
pub(crate) struct State {
    room: String,
    pub(crate) panel: Option<Panel>,
    waiting: Option<(i64, bool)>,
    writing: bool,
    pins: Vec<Pin>,
    pub(crate) root: Option<Box<Message>>,
    pub(crate) messages: Vec<Message>,
    pub(crate) before: Option<String>,
    images: BTreeMap<String, Media>,
    preview_links: BTreeMap<String, Vec<String>>,
    pub(crate) draft: text_editor::Content,
    emoji_search: Option<String>,
    pub(crate) photo: Option<LocalFile>,
    upload: Option<async_channel::Sender<()>>,
    picker: Option<i64>,
    pub(crate) error: Option<&'static str>,
    jump: Option<(String, u8)>,
    highlighted: Option<(String, Instant)>,
    read_through: Option<String>,
}

impl State {
    fn draft_key(&self) -> Option<String> {
        match &self.panel {
            Some(Panel::Replies(root)) => Some(draft_key(&self.room, root)),
            _ => None,
        }
    }

    pub(crate) fn thread_read_result(&mut self, root: &str, event: String, ok: bool) {
        if matches!(&self.panel, Some(Panel::Replies(id)) if id == root) {
            if ok {
                self.read_through = Some(event);
            } else if self.error.is_none() {
                self.error = Some("Couldn’t mark this thread read. Refresh to retry.");
            }
        }
    }

    pub(crate) fn has_pending_work(&self) -> bool {
        self.writing
            || self.adding_photo()
            || matches!(self.panel, Some(Panel::Replies(_)))
                && (self.photo.is_some() || !self.draft.text().is_empty())
    }

    /// Whether a photo for the thread is being picked or uploaded, which
    /// closing its panel cancels.
    pub(crate) fn adding_photo(&self) -> bool {
        self.upload.is_some() || self.picker.is_some()
    }

    pub(crate) fn clear_jump(&mut self) {
        self.jump = None;
        self.highlighted = None;
    }

    pub(crate) fn loading(&self) -> bool {
        self.waiting.is_some()
    }

    pub(crate) fn pinned(&self, room: &str, event: &str) -> bool {
        self.room == room && self.pins.iter().any(|pin| pin.event == event)
    }
}

impl App {
    /// Whether the member list, or search in a narrow window, shows in place
    /// of an open thread. Neither does in a call's docked chat.
    fn thread_covered(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.stage_shown() {
            return false;
        }
        self.people || self.search.is_some() && self.window_size.width < super::ONE_PANEL
    }

    /// Forget the thread drafts of a room this account has left.
    pub(crate) fn forget_thread_drafts(&mut self, room: &str) {
        let prefix = draft_key(room, "");
        self.thread_drafts
            .photos
            .retain(|key, _| !key.starts_with(&prefix));
        self.thread_drafts
            .sending
            .retain(|_, key| !key.starts_with(&prefix));
        let before = self.drafts.len();
        self.drafts.retain(|key, _| !key.starts_with(&prefix));
        if self.drafts.len() != before {
            self.drafts_changed();
        }
    }

    /// Unsent replies to threads in `old` go on in the composer of `new`,
    /// which replaced it: the threads stay behind. One that is being sent
    /// waits for its answer (`discussion_response`).
    pub(crate) fn carry_thread_drafts(&mut self, old: &str, new: &str) {
        let prefix = draft_key(old, "");
        let drafts = &self.thread_drafts;
        let keys: BTreeSet<String> = self
            .drafts
            .keys()
            .chain(drafts.photos.keys())
            .filter(|key| key.starts_with(&prefix))
            .filter(|key| drafts.sending.values().all(|sending| sending != *key))
            .cloned()
            .collect();
        for key in keys {
            if let Some(photo) = self.thread_drafts.photos.remove(&key) {
                self.outbox.stage(new, vec![photo], self.media_limit);
            }
            if let Some(text) = self.drafts.remove(&key) {
                self.add_to_draft(new, text);
            }
        }
    }

    pub(crate) fn save_thread_draft(&mut self) {
        let Some(key) = self.discussions.draft_key() else {
            return;
        };
        if crate::drafts::update(&mut self.drafts, &key, self.discussions.draft.text()) {
            self.drafts_changed();
        }
    }

    pub(crate) fn sending_thread_reply(&self) -> bool {
        self.discussions
            .draft_key()
            .is_some_and(|key| self.thread_drafts.sending.values().any(|k| k == &key))
    }

    // The parent room's counters can already be zero. Only the displayed
    // replies, their own scroll position and a thread-specific receipt count.
    pub(crate) fn thread_read_target(&self) -> Option<(&str, &str)> {
        let state = &self.discussions;
        let Panel::Replies(root) = state.panel.as_ref()? else {
            return None;
        };
        if state.room != self.selected
            || self.thread_covered()
            || !self.logged_in
            || !self.verified
            || !self.connected
            || state.loading()
            || state.jump.is_some()
            || state.error.is_some()
            || !self.chat_uncovered()
        {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.focused {
            return None;
        }
        let last = state.messages.last()?;
        let event = last.event_id.as_ref()?;
        if event == root
            || state.read_through.as_ref() == Some(event)
            || matches!(last.kind, crate::engine::Kind::Undecryptable(_))
            || self
                .pending
                .values()
                .any(|r| matches!(r, crate::Request::ThreadRead { root: id, .. } if id == root))
        {
            return None;
        }
        Some((root, event))
    }

    pub(crate) fn check_thread_reading(&self) -> iced::Task<Msg> {
        let Some((root, event)) = self.thread_read_target() else {
            return iced::Task::none();
        };
        let (root, event) = (root.to_owned(), event.to_owned());
        crate::search::bookmark::visible_at_tail(REPLIES.into(), &event).then(move |visible| {
            if visible {
                iced::Task::done(Msg::ThreadVisible {
                    root: root.clone(),
                    event: event.clone(),
                })
            } else {
                iced::Task::none()
            }
        })
    }

    pub(crate) fn mark_thread_read(&mut self, root: String, event: String) {
        // The layout check can finish after a switch, dismissal or refresh.
        if self.reading_focused() {
            self.send_thread_receipt(root, event);
        }
    }

    pub(crate) fn send_thread_receipt(&mut self, root: String, event: String) {
        if self.thread_read_target() != Some((&root, &event)) {
            return;
        }
        let public = self.read_sharing.public && !self.changing_read_sharing();
        let room = self.selected.clone();
        let request = crate::Request::ThreadRead {
            root: root.clone(),
            event: event.clone(),
        };
        self.command(
            |id| Command::MarkThreadRead {
                id,
                room,
                root,
                event,
                public,
            },
            request,
        );
    }

    pub(crate) fn jump_to_thread(&mut self, root: String, reply: String) {
        let panel = Panel::Replies(root);
        let state = &mut self.discussions;
        if state.writing || state.upload.is_some() || state.picker.is_some() {
            self.status = "Finish the current action before opening another reply.".into();
            return;
        }
        if state.panel.as_ref() != Some(&panel) && state.has_pending_work() {
            self.status = "Finish your thread draft before opening another thread.".into();
            return;
        }
        // Supersede an old panel fetch. Its response is matched by request ID.
        state.waiting = None;
        self.discussion(Action::Open(panel.clone()));
        if self.discussions.panel == Some(panel) {
            self.discussions.jump = Some((reply, 1));
        }
    }

    pub(crate) fn reveal_thread_reply(&mut self) -> iced::Task<Msg> {
        let covered = self.thread_covered();
        let state = &mut self.discussions;
        if state.loading()
            || covered
            || state.room != self.selected
            || self.search.is_some()
            || self.mentions.is_some()
            || self.account
        {
            return iced::Task::none();
        }
        let Some((event, pages)) = state.jump.take() else {
            return iced::Task::none();
        };
        if state
            .messages
            .iter()
            .any(|m| m.event_id.as_ref() == Some(&event))
        {
            state.highlighted = Some((event.clone(), Instant::now()));
            return crate::search::bookmark::reveal_row(REPLIES.into(), &event, false);
        }
        if state.error.is_none() {
            if state.before.is_some() && pages >= MAX_JUMP_PAGES {
                state.error =
                    Some("This reply may be further back. Load older replies to continue.");
                state.jump = Some((event, 0));
            } else if state.before.is_some() && self.logged_in && self.connected && self.verified {
                state.jump = Some((event, pages + 1));
                self.discussion(Action::More);
            } else {
                state.error = Some("Couldn’t find this reply in the thread.");
            }
        }
        iced::Task::none()
    }

    pub(crate) fn shown_thread_messages(&self) -> impl Iterator<Item = &Message> {
        let state = &self.discussions;
        let shown = state.room == self.selected
            && !self.thread_covered()
            && matches!(state.panel, Some(Panel::Replies(_)));
        shown.then_some(state).into_iter().flat_map(|state| {
            state
                .root
                .iter()
                .map(Box::as_ref)
                .chain(state.messages.iter().rev())
        })
    }

    pub(crate) fn thread_preview_links(&self) -> impl Iterator<Item = &str> {
        self.shown_thread_messages()
            .flat_map(|message| self.discussions.links(message).iter().map(String::as_str))
    }

    pub(crate) fn thread_image_sources(&self) -> impl Iterator<Item = &PreviewRef> {
        self.shown_thread_messages()
            .filter_map(|message| self.discussions.image(message)?.preview.as_ref())
    }

    pub(crate) fn pick_thread_image(&mut self) -> iced::Task<Msg> {
        if self.discussions.loading() || !matches!(self.discussions.panel, Some(Panel::Replies(_)))
        {
            return iced::Task::none();
        }
        self.seq += 1;
        self.discussions.picker = Some(self.seq);
        let token = format!("thread-image:{}", self.seq);
        #[cfg(target_arch = "wasm32")]
        {
            crate::web_files::pick_avatar(&token);
            iced::Task::none()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            iced::Task::perform(
                async {
                    #[cfg(target_os = "linux")]
                    crate::app_id::portal_ready().await;
                    let picked = rfd::AsyncFileDialog::new()
                        .add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                        .pick_file()
                        .await?;
                    LocalFile::from_path(picked.path().to_owned())
                },
                move |file| Msg::Files(token, file.into_iter().collect()),
            )
        }
    }

    pub(crate) fn thread_image_picked(&mut self, picker: i64, file: Option<LocalFile>) {
        let state = &mut self.discussions;
        if state.picker.take_if(|id| *id == picker).is_none() || state.loading() {
            return;
        }
        if let Some(file) = file {
            if file.size > self.media_limit {
                state.error = Some("This image exceeds the homeserver upload limit.");
            } else {
                if let Some(key) = state.draft_key() {
                    self.thread_drafts.photos.insert(key, file.clone());
                }
                state.photo = Some(file);
                state.error = None;
            }
        }
    }

    pub(crate) fn thread_uploaded(&mut self, id: i64, result: Result<serde_json::Value, Failure>) {
        let state = &mut self.discussions;
        if !state.waiting.is_some_and(|(waiting, _)| waiting == id) || state.upload.take().is_none()
        {
            return;
        }
        state.waiting = None;
        let Some(Panel::Replies(root)) = &state.panel else {
            return;
        };
        let Ok(mut content) = result else {
            state.error = Some("Image upload failed. Send again to retry.");
            return;
        };
        if content["msgtype"] != "m.image" {
            state.error = Some("Choose a supported image file.");
            return;
        }
        let caption = state.draft.text();
        if !caption.trim().is_empty() {
            content["filename"] = content["body"].clone();
            content["body"] = serde_json::json!(caption);
        }
        let request = Request::ReplyImage {
            root: root.clone(),
            latest: state.latest(root),
            content,
        };
        self.queue_discussion(request, false);
    }

    pub(crate) fn discussion(&mut self, action: Action) {
        if matches!(action, Action::Send) && !self.chat_reachable() {
            return;
        }
        if matches!(
            action,
            Action::Draft(_) | Action::Emoji(_) | Action::RemoveImage | Action::Send
        ) && (self.sending_thread_reply()
            || self.show_rooms
            || self.account
            || self.thread_covered())
        {
            return;
        }
        let state = &mut self.discussions;
        if state.room != self.selected {
            *state = State {
                room: self.selected.clone(),
                ..State::default()
            };
        }
        match action {
            Action::Close => {
                state.clear_jump();
                state.panel = None;
                state.picker = None;
                state.emoji_search = None;
                if state.upload.take().is_some() {
                    state.waiting = None;
                }
                return;
            }
            Action::ToggleEmoji => {
                state.emoji_search = state.emoji_search.is_none().then(String::new);
                return;
            }
            Action::EmojiQuery(query) => {
                state.emoji_search = Some(query);
                return;
            }
            Action::Emoji(emoji) => {
                if !state.loading() && state.emoji_search.take().is_some() {
                    state
                        .draft
                        .perform(text_editor::Action::Edit(text_editor::Edit::Paste(
                            std::sync::Arc::new(emoji),
                        )));
                    self.save_thread_draft();
                }
                return;
            }
            Action::RemoveImage => {
                if !state.loading() {
                    state.photo = None;
                    if let Some(key) = state.draft_key() {
                        self.thread_drafts.photos.remove(&key);
                    }
                }
                return;
            }
            Action::Draft(draft) => {
                if !state.loading() {
                    let edited = draft.is_edit();
                    state.draft.perform(draft);
                    if edited {
                        self.save_thread_draft();
                    }
                }
                return;
            }
            _ => {}
        }
        if !self.logged_in || !self.verified || !self.connected || state.loading() {
            return;
        }
        let more = matches!(action, Action::More);
        let pin = match action {
            Action::Open(panel) => {
                self.show_rooms = false;
                state.clear_jump();
                if state.panel.as_ref() != Some(&panel) {
                    state.messages.clear();
                    state.root = None;
                    state.before = None;
                    state.preview_links.clear();
                    state.images.clear();
                    state.draft = text_editor::Content::new();
                    state.photo = None;
                    if let Panel::Replies(root) = &panel {
                        let key = draft_key(&state.room, root);
                        if let Some(text) = self.drafts.get(&key) {
                            state.draft = text_editor::Content::with_text(text);
                        }
                        state.photo = self.thread_drafts.photos.get(&key).cloned();
                    }
                    state.picker = None;
                    state.emoji_search = None;
                }
                state.panel = Some(panel);
                self.people = false;
                None
            }
            Action::Pin(event, pinned) => {
                state.clear_jump();
                state.panel = Some(Panel::Pins);
                state.picker = None;
                self.people = false;
                Some(Request::SetPin { event, pinned })
            }
            Action::Send => {
                let Some(Panel::Replies(root)) = &state.panel else {
                    return;
                };
                let Some(room) = self.live.list.get(&state.room) else {
                    return;
                };
                if state.root.is_none()
                    || room.successor.is_some()
                    || room.posting.can_post(&self.matrix_id, room.encrypted) == Some(false)
                {
                    return;
                }
                if let Some(file) = &state.photo {
                    if !room.has_metadata {
                        state.error = Some("Waiting for room encryption information. Try again.");
                        return;
                    }
                    let (lease, cancel) = async_channel::bounded(1);
                    self.seq += 1;
                    if self
                        .commands
                        .try_send(crate::backend::Command::Upload {
                            cancel,
                            id: self.seq,
                            file: file.clone(),
                            encrypt: room.encrypted,
                            limit: self.media_limit,
                        })
                        .is_ok()
                    {
                        state.waiting = Some((self.seq, false));
                        state.upload = Some(lease);
                        state.error = None;
                        state.emoji_search = None;
                    } else {
                        state.error = Some("Could not queue the image upload. Try again.");
                    }
                    return;
                }
                let body = state.draft.text();
                if body.trim().is_empty() {
                    return;
                }
                Some(Request::Reply {
                    root: root.clone(),
                    latest: state.latest(root),
                    body,
                })
            }
            Action::More if state.before.is_none() => return,
            Action::More | Action::Refresh => None,
            Action::Close
            | Action::Draft(_)
            | Action::ToggleEmoji
            | Action::EmojiQuery(_)
            | Action::Emoji(_)
            | Action::RemoveImage => return,
        };
        let before = more.then(|| state.before.clone()).flatten();
        let request = match (pin, &state.panel) {
            (Some(request), _) => request,
            (None, Some(Panel::Pins)) => Request::Pins,
            (None, Some(Panel::Threads)) => Request::Threads { before },
            (None, Some(Panel::Replies(root))) => Request::Replies {
                root: root.clone(),
                before,
            },
            (None, None) => return,
        };
        self.queue_discussion(request, more);
    }

    fn queue_discussion(&mut self, request: Request, more: bool) {
        let state = &mut self.discussions;
        self.seq += 1;
        state.error = None;
        let writing = matches!(
            request,
            Request::Reply { .. } | Request::ReplyImage { .. } | Request::SetPin { .. }
        );
        if self.sdk.as_ref().is_some_and(|sdk| {
            sdk.try_send(Command::Discussion {
                id: self.seq,
                room: state.room.clone(),
                action: request,
            })
            .is_ok()
        }) {
            state.waiting = Some((self.seq, more));
            state.writing = writing;
            if writing && let Some(key) = state.draft_key() {
                self.thread_drafts.sending.insert(self.seq, key);
            }
        } else {
            state.error = Some("Could not queue the request. Try again.");
        }
    }

    pub(crate) fn discussion_response(&mut self, id: i64, result: Result<Response, Failure>) {
        if let Some(key) = self.thread_drafts.sending.remove(&id) {
            let open = self.discussions.draft_key().as_ref() == Some(&key);
            // The room closed and the thread opened again since: its panel
            // isn't waiting for this send, so show the outcome here.
            let reopened = open
                && self
                    .discussions
                    .waiting
                    .is_none_or(|(waiting, _)| waiting != id);
            if matches!(result, Ok(Response::Sent(_))) {
                self.thread_drafts.photos.remove(&key);
                if self.drafts.remove(&key).is_some() {
                    self.drafts_changed();
                }
                if open {
                    self.discussions.draft = text_editor::Content::new();
                    self.discussions.photo = None;
                }
                if reopened && self.connected {
                    // A fetch under way may have missed the new reply.
                    self.discussions.waiting = None;
                    self.discussion(Action::Refresh);
                }
            } else if reopened {
                self.discussions.error =
                    Some("Couldn’t send your reply. Your draft is still saved.");
            } else if !open {
                self.status = "Couldn’t send a thread reply. Your draft is still saved.".into();
            }
            // The room may have been upgraded meanwhile.
            if let Some(room) = draft_room(&key) {
                self.carry_unsent(room);
            }
        }
        let state = &mut self.discussions;
        let Some((_, more)) = state.waiting.filter(|(waiting, _)| *waiting == id) else {
            return;
        };
        state.waiting = None;
        state.writing = false;
        match result {
            Ok(Response::Pins(pins)) => state.pins = pins,
            Ok(Response::Threads(page)) => state.page(page, more, false),
            Ok(Response::Replies { root, page }) => {
                if !more {
                    state.root = root;
                    state.preview_links.clear();
                    state.images.clear();
                }
                for message in state.root.iter().map(Box::as_ref).chain(&page.messages) {
                    if let Some(event) = &message.event_id {
                        if let Some(media) = message.media.as_ref().and_then(Media::parse)
                            && media.kind == MediaKind::Image
                        {
                            state.images.insert(event.clone(), media);
                        }
                        state.preview_links.entry(event.clone()).or_insert_with(|| {
                            if matches!(message.kind, crate::engine::Kind::Text) {
                                crate::link_previews::message_links(
                                    &message.body,
                                    message.formatted.as_deref(),
                                )
                            } else {
                                Vec::new()
                            }
                        });
                    }
                }
                state.page(page, more, true);
            }
            Ok(Response::PinChanged) => self.discussion(Action::Refresh),
            Ok(Response::Sent(_)) => self.discussion(Action::Refresh),
            Err(Failure::Forbidden) => state.error = Some("The homeserver denied this action."),
            Err(_) => state.error = Some("The request failed. Try again."),
        }
    }
}

impl State {
    fn latest(&self, root: &str) -> String {
        self.messages
            .iter()
            .rev()
            .find_map(|m| m.event_id.clone())
            .unwrap_or_else(|| root.to_owned())
    }

    fn image(&self, message: &Message) -> Option<&Media> {
        self.images.get(message.event_id.as_ref()?)
    }

    fn links(&self, message: &Message) -> &[String] {
        message
            .event_id
            .as_ref()
            .and_then(|id| self.preview_links.get(id))
            .map_or(&[], Vec::as_slice)
    }

    fn page(&mut self, mut page: Page, more: bool, older_first: bool) {
        if more {
            page.messages.retain(|message| {
                !self
                    .messages
                    .iter()
                    .any(|old| message.event_id.is_some() && message.event_id == old.event_id)
            });
            if older_first {
                page.messages.append(&mut self.messages);
                self.messages = page.messages;
            } else {
                self.messages.append(&mut page.messages);
            }
        } else {
            self.messages = page.messages;
        }
        self.before = page
            .before
            .filter(|token| !more || Some(token) != self.before.as_ref());
    }
}

fn control<'a>(label: &'a str, action: Action, enabled: bool) -> El<'a> {
    button(text(label).size(12))
        .padding([2, 4])
        .style(plain(pal().text_muted, pal().text_normal))
        .on_press_maybe(enabled.then_some(Msg::Discussion(action)))
        .into()
}

fn message<'a>(app: &App, message: &'a Message) -> El<'a> {
    let room = app.live.list.get(&app.selected);
    let name = room
        .and_then(|r| r.members.get(&message.sender).map(String::as_str))
        .or(message.sender_name.as_deref())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| crate::rooms::short(&message.sender));
    let avatar = room.and_then(|r| r.avatars.get(&message.sender).map(String::as_str));
    let picture = app.avatars.get(avatar.or(message.sender_avatar.as_deref()));
    let body: El = match crate::rooms::notice(message.kind) {
        Some((why, says)) => super::rich::notice(why, says, 14.),
        None => text(crate::rich::preview(
            &message.body,
            message.formatted.as_deref(),
        ))
        .size(14)
        .color(pal().text_normal)
        .into(),
    };
    row![
        face(name, picture, 32.),
        column![
            text(name.to_owned())
                .size(14)
                .font(BOLD)
                .color(pal().text_strong),
            body,
        ]
        .spacing(4)
        .width(Fill),
    ]
    .spacing(10)
    .into()
}

fn thread_message<'a>(app: &'a App, item: &'a Message) -> El<'a> {
    let row = message(app, item);
    let mut content = column![row].spacing(8);
    if let Some(media) = app.discussions.image(item)
        && let Some(source) = &media.preview
    {
        let (w, h) = media.inline_size().unwrap_or((270., 165.));
        let scale = (270. / w).min(210. / h).min(1.);
        let (width, height) = (w * scale, h * scale);
        let preview: El = if let Some(handle) = app.inline.ready(source) {
            image(handle)
                .width(width)
                .height(height)
                .content_fit(ContentFit::Contain)
                .border_radius(6)
                .into()
        } else if app.inline.pending(source) {
            container(text("Loading image…").size(13).color(pal().text_secondary))
                .center_x(width)
                .center_y(height)
                .style(|_| surface(pal().bg_primary, 6.))
                .into()
        } else {
            button(text("Retry image preview").size(13))
                .style(nav(false))
                .on_press(Msg::ShowInline(source.clone()))
                .into()
        };
        content = content.push(preview);
    }
    if app
        .live
        .list
        .get(&app.selected)
        .is_some_and(|room| room.link_previews)
        && let Some(cards) = link_preview::view_links(
            app,
            item.event_id.as_deref(),
            app.discussions.links(item).iter().map(String::as_str),
            270.,
        )
    {
        content = content.push(cards);
    }
    content.into()
}

fn thread_origin<'a>(
    app: &'a App,
    event: &str,
    root: Option<&'a Message>,
    loading: bool,
) -> El<'a> {
    let mut content = column![label_owned("Original message".into())].spacing(10);
    if let Some(root) = root {
        content = content.push(thread_message(app, root));
    } else if !loading {
        content = content.push(
            text("Message preview unavailable")
                .size(13)
                .color(pal().text_secondary),
        );
    }
    content = content.push(
        button(text("Jump to original").size(13).font(BOLD))
            .style(nav(false))
            .padding([5, 8])
            .on_press(Msg::Jump(event.to_owned())),
    );
    container(content)
        .padding(12)
        .width(Fill)
        .style(|_| surface(pal().bg_primary, 6.))
        .into()
}

pub(super) fn view(app: &App) -> Option<El<'_>> {
    let state = &app.discussions;
    let panel = state
        .panel
        .as_ref()
        .filter(|_| state.room == app.selected)?;
    let ready = app.connected && app.verified && !state.loading();
    let can_pin = ready
        && app
            .live
            .list
            .get(&app.selected)
            .is_some_and(|room| room.posting.can_pin_message(&app.matrix_id));
    let can_reply = ready
        && !app.sending_thread_reply()
        && state.root.is_some()
        && app.live.list.get(&app.selected).is_some_and(|room| {
            room.posting.can_post(&app.matrix_id, room.encrypted) != Some(false)
        });
    let title = match panel {
        Panel::Pins => "Pinned Messages",
        Panel::Threads => "Threads",
        Panel::Replies(_) => "Thread",
    };
    let mut entries = column![].spacing(10);
    match panel {
        Panel::Pins => {
            for pin in &state.pins {
                let preview = pin.message.as_ref().map_or_else(
                    || text("This pinned message is unavailable.").size(14).into(),
                    |entry| message(app, entry),
                );
                entries = entries.push(
                    column![
                        preview,
                        row![
                            button(text("Jump to message").size(12))
                                .padding([2, 4])
                                .style(plain(pal().text_muted, pal().text_normal))
                                .on_press(Msg::Jump(pin.event.clone())),
                            control("Unpin", Action::Pin(pin.event.clone(), false), can_pin),
                        ]
                        .spacing(6)
                    ]
                    .spacing(4)
                    .padding([5, 8]),
                );
            }
            if ready && state.error.is_none() && state.pins.is_empty() {
                entries = entries.push(
                    text("No pinned messages.")
                        .size(13)
                        .color(pal().text_secondary),
                );
            }
        }
        Panel::Threads => {
            for root in &state.messages {
                if let Some(event) = &root.event_id {
                    entries =
                        entries.push(
                            button(
                                row![
                                    message(app, root),
                                    icon(Icon::ChevronRight, 14., pal().icon)
                                ]
                                .spacing(6)
                                .align_y(Center),
                            )
                            .width(Fill)
                            .padding([5, 8])
                            .style(nav(false))
                            .on_press_maybe(ready.then(|| {
                                Msg::Discussion(Action::Open(Panel::Replies(event.clone())))
                            })),
                        );
                }
            }
            if ready && state.error.is_none() && state.messages.is_empty() {
                entries = entries.push(text("No threads.").size(13).color(pal().text_secondary));
            }
            if state.before.is_some() {
                entries = entries.push(control("More threads", Action::More, ready));
            }
        }
        Panel::Replies(event) => {
            entries = entries
                .push(thread_origin(
                    app,
                    event,
                    state.root.as_deref(),
                    state.loading(),
                ))
                .push(
                    row![label_owned("Replies".into()), line_rule(pal().border),]
                        .spacing(8)
                        .align_y(Center),
                );
            if state.before.is_some() {
                entries = entries.push(control("Load older replies", Action::More, ready));
            }
            for reply in &state.messages {
                let mut row = container(thread_message(app, reply)).padding([5, 4]);
                if let Some(id) = &reply.event_id {
                    row = row.id(format!("post-{id}"));
                }
                let at = state
                    .highlighted
                    .as_ref()
                    .filter(|(id, _)| reply.event_id.as_ref() == Some(id))
                    .map(|(_, at)| *at);
                entries = entries.push(super::hover::row(
                    row,
                    iced::widget::Space::new(),
                    None,
                    false,
                    at,
                    0.,
                ));
            }
            if ready && state.error.is_none() && state.messages.is_empty() {
                entries =
                    entries.push(text("No replies yet.").size(13).color(pal().text_secondary));
            }
        }
    }
    let mut header = row![container(label_owned(title.to_uppercase())).width(Fill)]
        .align_y(Center)
        .spacing(6);
    if matches!(panel, Panel::Replies(_)) {
        header = row![
            icon_button(
                Icon::ChevronLeft,
                "Back to Threads",
                false,
                ready.then_some(Msg::Discussion(Action::Open(Panel::Threads))),
                tooltip::Position::Bottom,
            ),
            header,
        ]
        .align_y(Center)
        .spacing(4);
    }
    let mut panel_view = column![
        header
            .push(icon_button(
                Icon::Refresh,
                "Refresh",
                false,
                ready.then_some(Msg::Discussion(Action::Refresh)),
                tooltip::Position::Bottom,
            ))
            .push(icon_button(
                Icon::Close,
                "Close",
                false,
                Some(Msg::Discussion(Action::Close)),
                tooltip::Position::Bottom,
            ))
    ]
    .spacing(10)
    .padding([12, 8]);
    if state.loading() {
        panel_view = panel_view.push(text("Loading…").size(13).color(pal().text_muted));
    }
    if let Some(error) = state.error {
        panel_view = panel_view.push(text(error).size(13));
    }
    panel_view = panel_view.push(
        scrollable(entries)
            .id(REPLIES)
            .direction(thin_scrollbar())
            .style(scroll_style(None))
            .height(Fill),
    );
    if matches!(panel, Panel::Replies(_)) {
        let on_edit: fn(text_editor::Action) -> Msg = |edit| Msg::Discussion(Action::Draft(edit));
        let input = composer_editor(
            &state.draft,
            "thread-composer",
            "Reply in thread".into(),
            can_reply.then_some(on_edit),
            None,
            |press| {
                if composer_send_key(&press) {
                    Some(text_editor::Binding::Custom(Msg::Discussion(Action::Send)))
                } else {
                    text_editor::Binding::from_key_press(press)
                }
            },
        );
        if let Some(query) = &state.emoji_search {
            panel_view = panel_view.push(emoji_picker::panel(
                "Emoji",
                query,
                edit_input("Search emoji", query)
                    .style(input_style)
                    .on_input(|query| Msg::Discussion(Action::EmojiQuery(query)))
                    .into(),
                None,
                None,
                |emoji| Some(Msg::Discussion(Action::Emoji(emoji.into()))),
                |_| false,
            ));
        }
        if let Some(photo) = &state.photo {
            panel_view = panel_view.push(
                row![
                    text(&photo.name).size(13).width(Fill),
                    icon_button(
                        Icon::Close,
                        "Remove image",
                        false,
                        (!state.loading()).then_some(Msg::Discussion(Action::RemoveImage)),
                        tooltip::Position::Top
                    ),
                ]
                .align_y(Center),
            );
        }
        panel_view = panel_view.push(
            container(
                row![
                    icon_button(
                        Icon::Plus,
                        "Attach image",
                        false,
                        can_reply.then_some(Msg::PickThreadImage),
                        tooltip::Position::Top
                    ),
                    input,
                    icon_button(
                        Icon::Smile,
                        "Emoji",
                        state.emoji_search.is_some(),
                        can_reply.then_some(Msg::Discussion(Action::ToggleEmoji)),
                        tooltip::Position::Top
                    ),
                    icon_button(
                        Icon::Send,
                        "Send Reply",
                        false,
                        (can_reply
                            && (state.photo.is_some() || !state.draft.text().trim().is_empty()))
                        .then_some(Msg::Discussion(Action::Send)),
                        tooltip::Position::Top,
                    ),
                ]
                .align_y(Center)
                .spacing(6)
                .padding([0, 8]),
            )
            .width(Fill)
            .style(|_| surface(pal().bg_input, 8.)),
        );
    }
    Some(
        container(panel_view)
            .width(if app.single_panel() {
                Fill
            } else if matches!(panel, Panel::Replies(_)) {
                iced::Length::Fixed(320.)
            } else {
                iced::Length::Fixed(240.)
            })
            .height(Fill)
            .style(|_| surface(pal().bg_secondary, 0.0))
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_thread() -> (App, async_channel::Receiver<Command>) {
        let (mut app, _) = crate::viewer::tests::room_with(vec![]);
        let (sdk, commands) = async_channel::bounded(8);
        app.sdk = Some(sdk);
        app.focused = true;
        app.discussions.room = app.selected.clone();
        app.discussions.panel = Some(Panel::Replies("$root".into()));
        (app, commands)
    }

    #[test]
    fn only_the_current_visible_thread_tail_gets_a_receipt() {
        let (mut app, commands) = open_thread();
        let next_receipt = || {
            std::iter::from_fn(|| commands.try_recv().ok()).find(|cmd| {
                matches!(
                    cmd,
                    Command::MarkThreadRead { .. } | Command::MarkRead { .. }
                )
            })
        };
        assert!(app.thread_read_target().is_none(), "no replies");
        app.discussions
            .messages
            .push(crate::viewer::tests::picture(1, "@peer:h", 1));
        let seen = || Msg::ThreadVisible {
            root: "$root".into(),
            event: "$1".into(),
        };
        assert_eq!(app.thread_read_target(), Some(("$root", "$1")));
        app.account = true;
        let _ = app.update(seen());
        app.account = false;
        app.focused = false;
        let _ = app.update(seen());
        app.focused = true;
        app.discussions.panel = Some(Panel::Replies("$other".into()));
        let _ = app.update(seen());
        app.discussions.panel = Some(Panel::Replies("$root".into()));
        app.discussions
            .messages
            .push(crate::viewer::tests::picture(2, "@peer:h", 2));
        let _ = app.update(seen());
        assert!(
            next_receipt().is_none(),
            "a stale measurement must not mark anything read"
        );
        let newest = || Msg::ThreadVisible {
            root: "$root".into(),
            event: "$2".into(),
        };
        let _ = app.update(newest());
        let Some(Command::MarkThreadRead {
            id,
            room,
            root,
            event,
            public,
        }) = next_receipt()
        else {
            panic!("expected a thread receipt");
        };
        assert_eq!(room, app.selected);
        assert_eq!(
            (root.as_str(), event.as_str(), public),
            ("$root", "$2", false)
        );
        let _ = app.update(newest());
        app.engine_event(crate::engine::Event::Done { id, result: Ok(()) });
        let _ = app.update(newest());
        assert!(
            next_receipt().is_none(),
            "only one receipt per displayed tail"
        );
        assert!(app.thread_read_target().is_none());
    }

    #[test]
    fn thread_receipts_follow_the_sharing_preference_and_stop_on_failure() {
        let (mut app, commands) = open_thread();
        app.discussions
            .messages
            .push(crate::viewer::tests::picture(1, "@peer:h", 1));
        app.read_sharing.set_from_engine(true);
        app.mark_thread_read("$root".into(), "$1".into());
        let Ok(Command::MarkThreadRead {
            id, public: true, ..
        }) = commands.try_recv()
        else {
            panic!("expected a public thread receipt");
        };
        app.engine_event(crate::engine::Event::Done {
            id,
            result: Err(Failure::Failed),
        });
        assert!(app.thread_read_target().is_none());
        assert!(app.discussions.error.is_some());
        app.discussion(Action::Refresh);
        let Ok(Command::Discussion { id, .. }) = commands.try_recv() else {
            panic!("expected a thread reload");
        };
        app.discussion_response(
            id,
            Ok(Response::Replies {
                root: None,
                page: Page {
                    messages: vec![crate::viewer::tests::picture(1, "@peer:h", 1)],
                    before: None,
                },
            }),
        );
        assert_eq!(app.thread_read_target(), Some(("$root", "$1")));
    }

    #[test]
    fn drafts_survive_closing_and_a_late_send_clears_only_its_own_thread() {
        let (mut app, commands) = open_thread();
        app.discussions.root = Some(Box::new(crate::viewer::tests::picture(1, "@peer:h", 1)));
        let type_text = |text: &str| {
            Action::Draft(text_editor::Action::Edit(text_editor::Edit::Paste(
                std::sync::Arc::new(text.to_owned()),
            )))
        };
        app.discussion(type_text("My reply"));
        let key = draft_key(&app.selected, "$root");
        app.discussion(Action::Close);
        app.discussion(Action::Open(Panel::Replies("$root".into())));
        assert_eq!(app.discussions.draft.text(), "My reply");
        let Ok(Command::Discussion { id, .. }) = commands.try_recv() else {
            panic!("thread fetch")
        };
        app.discussion_response(
            id,
            Ok(Response::Replies {
                root: Some(Box::new(crate::viewer::tests::picture(1, "@peer:h", 1))),
                page: Page {
                    messages: vec![],
                    before: None,
                },
            }),
        );
        app.discussion(Action::Send);
        let Ok(Command::Discussion {
            id,
            action: Request::Reply { .. },
            ..
        }) = commands.try_recv()
        else {
            panic!("send reply")
        };
        app.discussions = State::default();
        app.discussions.room = app.selected.clone();
        app.discussions.panel = Some(Panel::Replies("$another".into()));
        app.discussion(type_text("Second reply"));
        assert_eq!(app.drafts[&key], "My reply");
        app.discussion_response(id, Ok(Response::Sent("$sent".into())));
        assert!(!app.drafts.contains_key(&key));
        assert_eq!(app.discussions.draft.text(), "Second reply");
    }

    #[test]
    fn small_windows_keep_the_parent_visible_or_reject_stale_room_edits_and_sends() {
        let (mut app, commands) = open_thread();
        app.window_size = iced::Size::new(760., 500.);
        assert!(app.hide_navigation() && app.room_editor_visible());
        app.window_size = iced::Size::new(390., 844.);
        assert!(!app.room_editor_visible());
        app.editor = text_editor::Content::with_text("Parent draft");
        let _ = app.update(Msg::Draft(text_editor::Action::Edit(
            text_editor::Edit::Insert('x'),
        )));
        let _ = app.update(Msg::Send);
        assert!(commands.is_empty());
        assert_eq!(app.editor.text(), "Parent draft");
        app.discussion(Action::Close);
        assert!(app.room_editor_visible());
        let _ = app.update(Msg::ShowRooms(true));
        assert!(!app.room_editor_visible());
    }

    fn paste(text: &str) -> Action {
        Action::Draft(text_editor::Action::Edit(text_editor::Edit::Paste(
            std::sync::Arc::new(text.to_owned()),
        )))
    }

    fn thread_root() -> Box<Message> {
        Box::new(crate::viewer::tests::picture(1, "@peer:h", 1))
    }

    /// The next thread request sent to the engine, and its ID.
    fn request(commands: &async_channel::Receiver<Command>) -> Option<(i64, Request)> {
        std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
            Command::Discussion { id, action, .. } => Some((id, action)),
            _ => None,
        })
    }

    #[test]
    fn a_reply_sends_beside_search_results_but_not_under_them() {
        let (mut app, commands) = open_thread();
        app.discussions.root = Some(thread_root());
        app.window_size = iced::Size::new(690., 700.);
        let _ = app.search_ready(app.selected.clone(), Default::default());
        assert!(app.search.is_some());
        app.discussion(paste("Hidden"));
        app.discussion(Action::Send);
        assert!(app.discussions.draft.text().is_empty() && request(&commands).is_none());
        app.window_size = iced::Size::new(1180., 700.);
        app.discussion(paste("Beside search"));
        app.discussion(Action::Send);
        assert!(matches!(
            request(&commands),
            Some((_, Request::Reply { body, .. })) if body == "Beside search"
        ));
        assert!(app.thread_read_target().is_none(), "nothing counts as read");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_calls_docked_thread_ignores_the_member_list_behind_it() {
        let (mut app, _backend) = crate::stage::tests::in_call();
        let (sdk, commands) = async_channel::bounded(8);
        app.sdk = Some(sdk);
        app.discussions.room = app.selected.clone();
        app.discussions.panel = Some(Panel::Replies("$root".into()));
        app.discussions.root = Some(thread_root());
        app.people = true;
        app.discussion(paste("Hidden by the stage"));
        app.discussion(Action::Send);
        assert!(request(&commands).is_none());
        app.discussions.draft = text_editor::Content::new();
        app.call.as_mut().unwrap().chat_docked = true;
        app.discussion(paste("From the dock"));
        app.discussion(Action::Send);
        assert!(matches!(
            request(&commands),
            Some((_, Request::Reply { body, .. })) if body == "From the dock"
        ));
    }

    #[test]
    fn a_reopened_thread_shows_how_its_earlier_send_ended() {
        for sent in [false, true] {
            for fetched in [false, true] {
                let (mut app, commands) = open_thread();
                app.discussions.root = Some(thread_root());
                app.discussion(paste("My reply"));
                app.discussion(Action::Send);
                let (send, _) = request(&commands).expect("the reply");
                // Another room, and back to the thread.
                app.discussions = State::default();
                app.discussion(Action::Open(Panel::Replies("$root".into())));
                let (fetch, _) = request(&commands).expect("the thread");
                let page = || {
                    Ok(Response::Replies {
                        root: Some(thread_root()),
                        page: Page {
                            messages: vec![],
                            before: None,
                        },
                    })
                };
                if fetched {
                    app.discussion_response(fetch, page());
                }
                if sent {
                    app.discussion_response(send, Ok(Response::Sent("$sent".into())));
                    assert!(app.discussions.draft.text().is_empty());
                    let (again, action) = request(&commands).expect("a refresh");
                    assert!(matches!(action, Request::Replies { before: None, .. }));
                    app.discussion_response(fetch, page());
                    assert!(app.discussions.loading(), "the old fetch is out of date");
                    app.discussion_response(again, page());
                    assert!(!app.discussions.loading() && app.discussions.error.is_none());
                } else {
                    app.discussion_response(send, Err(Failure::Failed));
                    app.discussion_response(fetch, page());
                    assert!(app.discussions.error.is_some(), "fetched first: {fetched}");
                    assert_eq!(app.discussions.draft.text(), "My reply");
                }
            }
        }
    }

    #[test]
    fn leaving_a_room_forgets_its_thread_drafts_only() {
        let (mut app, _commands) = open_thread();
        let room = app.selected.clone();
        let longer = format!("{room}2");
        for key in [
            draft_key(&room, "$root"),
            draft_key(&room, "$other"),
            draft_key(&longer, "$root"),
            longer.clone(),
        ] {
            app.drafts.insert(key, "unsent".into());
        }
        app.thread_drafts
            .sending
            .insert(7, draft_key(&room, "$root"));
        app.engine_event(crate::engine::Event::Rooms(crate::engine::RoomList {
            invites: Vec::new(),
            rooms: Vec::new(),
            children: Default::default(),
        }));
        assert_eq!(
            app.drafts.keys().collect::<Vec<_>>(),
            [&longer, &draft_key(&longer, "$root")]
        );
        assert!(app.thread_drafts.sending.is_empty());
    }

    #[test]
    fn unsent_thread_replies_go_on_in_the_room_that_replaced_theirs() {
        let photo = || LocalFile {
            name: "photo.png".into(),
            size: 1,
            origin: crate::media::NativeSource::Path("unused".into()),
        };
        let upgraded = || {
            let room = |id: &str| crate::engine::RoomSummary {
                id: id.into(),
                ..Default::default()
            };
            let (mut old, mut new) = (room("!r:h"), room("!new:h"));
            old.successor = Some(new.id.clone());
            new.predecessor = Some(old.id.clone());
            crate::engine::Event::Rooms(crate::engine::RoomList {
                invites: Vec::new(),
                rooms: vec![old, new],
                children: Default::default(),
            })
        };
        for delivered in [true, false] {
            let (mut app, commands) = open_thread();
            app.discussions.root = Some(thread_root());
            app.discussion(paste("Being sent"));
            app.discussion(Action::Send);
            let (send, _) = request(&commands).expect("the reply");
            let other = draft_key("!r:h", "$other");
            app.drafts.insert(other.clone(), "Half a reply".into());
            app.thread_drafts.photos.insert(other, photo());

            app.engine_event(upgraded());
            assert_eq!(app.selected, "!new:h");
            assert_eq!(app.editor.text().trim_end(), "Half a reply");
            assert_eq!(app.outbox.rooms["!new:h"].len(), 1, "with its photo");
            assert!(app.thread_drafts.photos.is_empty());
            // The one being sent waits for its answer.
            let key = draft_key("!r:h", "$root");
            assert!(app.drafts.contains_key(&key));
            let result = delivered
                .then(|| Response::Sent("$sent".into()))
                .ok_or(Failure::Failed);
            app.discussion_response(send, result);
            assert_eq!(app.drafts.keys().collect::<Vec<_>>(), ["!new:h"]);
            assert_eq!(app.editor.text().contains("Being sent"), !delivered);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_notice_for_the_open_room_leaves_a_threads_upload_running() {
        for event in [None, Some("$1".to_owned())] {
            let (mut app, _commands) = open_thread();
            let room = app.selected.clone();
            app.window_size = iced::Size::new(600., 700.);
            let (lease, upload) = async_channel::bounded(1);
            app.discussions.upload = Some(lease);
            let _ = app.open_message_notice(room.clone(), event.clone());
            assert!(app.discussions.panel.is_some() && !upload.is_closed());
            assert!(app.status.contains("still being added"), "{}", app.status);
            // Uploaded, it no longer keeps the timeline away.
            app.discussions.upload = None;
            let _ = app.open_message_notice(room, event);
            assert!(app.discussions.panel.is_none());
        }
        // Another room never keeps this one's thread.
        let (mut app, _commands) = open_thread();
        app.live.list.entry("!other:h".into()).or_default();
        app.window_size = iced::Size::new(600., 700.);
        let (lease, upload) = async_channel::bounded(1);
        app.discussions.upload = Some(lease);
        let _ = app.update(Msg::Open("!other:h".into()));
        assert!(app.discussions.panel.is_none() && upload.is_closed());
        assert!(!app.status.contains("still being added"));
    }

    #[test]
    fn one_panel_windows_show_the_timeline_for_a_jump_or_a_room() {
        let (mut app, _commands) = open_thread();
        let room = app.selected.clone();
        let _ = app.update(Msg::Jump("$1".into()));
        assert!(app.discussions.panel.is_some(), "both fit");
        app.window_size = iced::Size::new(390., 844.);
        let _ = app.update(Msg::Jump("$1".into()));
        assert!(app.discussions.panel.is_none() && app.room_editor_visible());
        app.people = true;
        let _ = app.update(Msg::Jump("$1".into()));
        assert!(!app.people && app.room_editor_visible());
        app.people = true;
        let _ = app.update(Msg::Open(room));
        assert!(!app.people && app.room_editor_visible());
    }

    #[test]
    fn jumping_cannot_replace_a_draft_or_forget_an_inflight_send() {
        let (mut app, _rx) = crate::viewer::tests::room_with(vec![]);
        let state = &mut app.discussions;
        state.room = app.selected.clone();
        state.panel = Some(Panel::Replies("$one".into()));
        state.draft = text_editor::Content::with_text("unfinished");
        app.jump_to_thread("$two".into(), "$reply".into());
        assert_eq!(app.discussions.draft.text(), "unfinished");
        assert_eq!(app.discussions.panel, Some(Panel::Replies("$one".into())));
        app.discussions.waiting = Some((10, false));
        app.discussions.writing = true;
        app.jump_to_thread("$one".into(), "$reply".into());
        assert_eq!(app.discussions.waiting, Some((10, false)));
    }

    #[test]
    fn automatic_paging_stops_at_the_limit_or_on_a_repeated_token() {
        let (mut app, _rx) = crate::viewer::tests::room_with(vec![]);
        let state = &mut app.discussions;
        state.room = app.selected.clone();
        state.panel = Some(Panel::Replies("$one".into()));
        state.jump = Some(("$older".into(), MAX_JUMP_PAGES));
        state.before = Some("next".into());
        let _ = app.reveal_thread_reply();
        assert!(!app.discussions.loading());
        assert!(app.discussions.error.is_some());
        app.discussions.page(
            Page {
                messages: vec![],
                before: Some("next".into()),
            },
            true,
            true,
        );
        assert!(app.discussions.before.is_none());
    }
}
