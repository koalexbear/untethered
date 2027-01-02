//! Right-click menus for messages, people and channels, as on Discord
//! (ROADMAP M4). An entry sends the message its toolbar, panel or footer
//! counterpart already sends wherever one exists, and the hover toolbar is
//! built from the same list, so every toolbar action is also in the menu and
//! the two can't drift apart. The view (`view/context_menu.rs`) draws the
//! menu at the pointer and turns a chosen entry into [`Event::Pick`].
use crate::{
    App, Msg, Request, Section, moderation,
    rooms::{Post, Room},
};
use iced::{Task, Vector};

/// What a menu is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A message in the open room.
    Message {
        room: String,
        event: String,
    },
    /// A person as `room` shows them: an author, a member or a DM peer.
    User {
        room: String,
        user: String,
    },
    Channel(String),
    /// The image or video the media viewer shows (viewer.rs): the media
    /// entries of its message's menu.
    Media {
        room: String,
        event: String,
    },
}

/// The menu on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub target: Target,
    /// Which of the places showing `target` was clicked, as the view names
    /// them: a person has a picture and a name on each of their messages and
    /// a row in the member list, and only the clicked one draws the menu.
    pub place: String,
    /// Where it opens, from the top-left corner of what was clicked. None
    /// anchors it to that area instead (Shift+F10 with nothing hovered).
    pub at: Option<Vector>,
    /// Opened from the keyboard, so the first entry starts highlighted.
    pub keyboard: bool,
    /// Tells a menu apart from the next one opened at the same target.
    pub serial: u64,
}

#[derive(Default)]
pub struct State {
    pub open: Option<Open>,
    pub text_field: std::sync::Weak<iced::advanced::widget::Id>,
    serial: u64,
    /// The room waiting for Leave to be confirmed.
    pub leaving: Option<String>,
    pub deleting: Option<(String, String)>,
    /// The poll waiting for End Poll to be confirmed (polls.rs).
    pub ending: Option<(String, String)>,
    /// The person waiting for Block to be confirmed (dms.rs).
    pub blocking: Option<String>,
}
impl State {
    /// Escape closes the menu or the leave dialog before anything beneath.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
            || self.leaving.is_some()
            || self.deleting.is_some()
            || self.ending.is_some()
            || self.blocking.is_some()
    }
    pub fn dismiss(&mut self) {
        self.open = None;
        self.leaving = None;
        self.deleting = None;
        self.ending = None;
        self.blocking = None;
    }
}

#[derive(Clone)]
pub enum Event {
    TextField(crate::view::text_field::Event),
    /// Right click, or Shift+F10 / the Menu key, over a menu area.
    Open {
        target: Target,
        place: String,
        at: Option<Vector>,
        keyboard: bool,
    },
    /// Shift+F10 or the Menu key with nothing hovered: the newest message.
    Keyboard,
    Close,
    /// An entry was chosen: close the menu, then do what it says.
    Pick(Box<Msg>),
    // The entries with no counterpart elsewhere in the app. They name what
    // to copy, and read it when chosen: the toolbar builds every row's list.
    Copy(String),
    /// A message's text, as it reads when chosen.
    CopyText(String),
    /// A matrix.to link to a room or one of its messages.
    CopyLink {
        room: String,
        event: Option<String>,
    },
    Profile {
        room: String,
        user: String,
    },
    MemberActions {
        room: String,
        user: String,
    },
    Mention {
        room: String,
        user: String,
    },
    /// Open an existing direct message room.
    Direct(String),
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    Alerts(String),
    /// Ask before leaving a room.
    Leave(String),
    ConfirmLeave,
    Delete {
        room: String,
        event: String,
    },
    ConfirmDelete,
    /// Ask before ending a poll (polls.rs).
    EndPoll {
        room: String,
        event: String,
    },
    ConfirmEndPoll,
    /// Ask before blocking someone; unblocking doesn't ask.
    Block(String),
    ConfirmBlock,
    Unblock(String),
    /// Mark a room read whose timeline isn't open, so its newest event is
    /// unknown here: the engine finds it among what sync delivered.
    MarkLatestRead(String),
}

/// One entry. Its label, icon and position come from the view; its order in
/// the list is the menu's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    AddReaction,
    Reply,
    Forward,
    Edit,
    /// Your poll, until someone votes (polls.rs).
    EditPoll,
    EndPoll,
    CopyText,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    CopyImage,
    /// An attachment, as the viewer's Download button saves it.
    Save(crate::media::Kind),
    MarkUnread,
    CopyMessageLink,
    ReplyInThread,
    PinMessage,
    UnpinMessage,
    Delete,
    Report,
    Profile,
    /// Your nickname in the room's space (names.rs).
    EditServerProfile,
    Mention,
    Message,
    /// A call participant's entries (calls plan U3): their volume as a
    /// slider, mute for yourself only, and not receiving their camera.
    #[cfg_attr(not(calls), allow(dead_code))]
    UserVolume,
    #[cfg(calls)]
    NoiseSuppression,
    #[cfg(calls)]
    AutomaticGain,
    #[cfg_attr(not(calls), allow(dead_code))]
    LocalMute,
    #[cfg_attr(not(calls), allow(dead_code))]
    DisableVideo,
    Kick,
    Ban,
    Block,
    Unblock,
    CopyUserId,
    MarkRead,
    #[cfg(calls)]
    StartVoiceChat,
    #[cfg(calls)]
    JoinVoiceChat,
    #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
    Notifications,
    /// The room's link preview switch (link_previews.rs), as it would turn.
    ShowLinkPreviews,
    HideLinkPreviews,
    CopyLink,
    LeaveChannel,
    LeaveConversation,
}
impl Entry {
    pub fn label(self) -> &'static str {
        match self {
            Self::AddReaction => "Add Reaction",
            Self::Reply => "Reply",
            Self::Forward => "Forward",
            Self::Edit => "Edit Message",
            Self::EditPoll => "Edit Poll",
            Self::EndPoll => "End Poll Now…",
            Self::CopyText => "Copy Text",
            Self::CopyImage => "Copy Image",
            Self::Save(crate::media::Kind::Image) => "Save Image",
            Self::Save(crate::media::Kind::Video) => "Save Video",
            Self::Save(_) => "Save File",
            Self::MarkUnread => "Mark Unread",
            Self::CopyMessageLink => "Copy Message Link",
            Self::ReplyInThread => "Reply in Thread",
            Self::PinMessage => "Pin Message",
            Self::UnpinMessage => "Unpin Message",
            Self::Report => "Report Message",
            Self::Delete => "Delete Message…",
            Self::Profile => "Profile",
            Self::EditServerProfile => "Edit Server Profile",
            Self::Mention => "Mention",
            Self::Message => "Message",
            Self::UserVolume => "User Volume",
            #[cfg(calls)]
            Self::NoiseSuppression => "Noise Suppression",
            #[cfg(calls)]
            Self::AutomaticGain => "Automatic Gain",
            Self::LocalMute => "Mute",
            Self::DisableVideo => "Disable Video",
            // Both open the member card, where a reason goes with the action.
            Self::Kick => "Kick…",
            Self::Ban => "Ban…",
            Self::Block => "Block…",
            Self::Unblock => "Unblock",
            Self::CopyUserId => "Copy User ID",
            Self::MarkRead => "Mark as Read",
            #[cfg(calls)]
            Self::StartVoiceChat => "Start voice chat",
            #[cfg(calls)]
            Self::JoinVoiceChat => "Join voice chat",
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Self::Notifications => "Notification Settings",
            Self::ShowLinkPreviews => "Show Link Previews",
            Self::HideLinkPreviews => "Hide Link Previews",
            Self::CopyLink => "Copy Link",
            Self::LeaveChannel => "Leave Channel",
            Self::LeaveConversation => "Leave Conversation",
        }
    }
    /// The hover toolbar's shorter tooltip; None for entries it doesn't show.
    pub fn toolbar_hint(self) -> Option<&'static str> {
        match self {
            Self::AddReaction => Some("Add Reaction"),
            Self::Reply => Some("Reply"),
            Self::Forward => Some("Forward"),
            Self::Edit | Self::EditPoll => Some("Edit"),
            Self::Report => Some("Report Message"),
            _ => None,
        }
    }
    /// Entries of one group sit together, with a rule between groups.
    pub fn group(self) -> u8 {
        match self {
            Self::AddReaction
            | Self::Profile
            | Self::EditServerProfile
            | Self::Mention
            | Self::Message
            | Self::MarkRead => 0,
            #[cfg(calls)]
            Self::StartVoiceChat | Self::JoinVoiceChat => 0,
            Self::Reply
            | Self::Forward
            | Self::Edit
            | Self::EditPoll
            | Self::EndPoll
            | Self::CopyText
            | Self::CopyImage
            | Self::Save(_)
            | Self::MarkUnread
            | Self::CopyMessageLink
            | Self::ReplyInThread
            | Self::PinMessage
            | Self::UnpinMessage
            | Self::Kick
            | Self::Ban => 1,
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Self::Notifications => 1,
            Self::ShowLinkPreviews | Self::HideLinkPreviews => 1,
            Self::UserVolume | Self::LocalMute | Self::DisableVideo => 4,
            #[cfg(calls)]
            Self::NoiseSuppression | Self::AutomaticGain => 4,
            Self::Block | Self::Unblock => 2,
            Self::Report | Self::CopyUserId | Self::CopyLink => 2,
            Self::Delete | Self::LeaveChannel | Self::LeaveConversation => 3,
        }
    }
    /// In the media viewer's menu too: what acts on the shown picture or
    /// video, and nothing that needs the timeline beneath.
    pub fn media(self) -> bool {
        matches!(
            self,
            Self::Forward | Self::CopyImage | Self::Save(_) | Self::CopyMessageLink
        )
    }
    /// Red, as Discord marks what affects someone else or can't be undone.
    pub fn danger(self) -> bool {
        matches!(
            self,
            Self::Report
                | Self::Delete
                | Self::Kick
                | Self::Ban
                | Self::Block
                | Self::LeaveChannel
                | Self::LeaveConversation
        )
    }
}

#[derive(Clone)]
pub struct Item {
    pub entry: Entry,
    /// None shows the entry disabled.
    pub msg: Option<Msg>,
    /// A box after the label, ticked or not (Mute, Disable Video).
    pub check: Option<bool>,
    /// A slider in place of the button (User Volume).
    pub slider: Option<Slider>,
    /// Mutually exclusive choices, adjustable without closing the menu.
    pub choices: Vec<Choice>,
}

#[derive(Clone)]
pub struct Choice {
    pub label: &'static str,
    pub selected: bool,
    pub msg: Msg,
}
fn item(entry: Entry, msg: Option<Msg>) -> Item {
    Item {
        entry,
        msg,
        check: None,
        slider: None,
        choices: Vec::new(),
    }
}

/// A menu row's slider: its value in `0..=max`, and what moving it sends.
/// It doesn't close the menu.
#[derive(Clone)]
pub struct Slider {
    pub value: u8,
    pub max: u8,
    pub change: std::rc::Rc<dyn Fn(u8) -> Msg>,
}
fn act(e: Event) -> Msg {
    Msg::ContextMenu(e)
}

/// What a media viewer menu's entry can do with the viewer still up: copy
/// or save. Anything else opens beneath it.
fn over_viewer(msg: &Msg) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if matches!(msg, Msg::CopyImage(_)) {
        return true;
    }
    matches!(msg, Msg::SaveFile(_) | Msg::ContextMenu(_))
}

/// A matrix.to permalink, as Element builds them: the room ID, the event ID
/// if any, and the servers to join through.
pub fn matrix_to(room: &str, event: Option<&str>, me: &str) -> String {
    fn escape(id: &str) -> String {
        let mut out = String::with_capacity(id.len());
        for c in id.chars() {
            if c.is_ascii_alphanumeric() || "!$:@+-._~=".contains(c) {
                out.push(c);
            } else {
                let mut buf = [0; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
        out
    }
    let mut link = format!("https://matrix.to/#/{}", escape(room));
    if let Some(event) = event {
        link.push('/');
        link.push_str(&escape(event));
    }
    // Version 12 room IDs name no server, so also offer our own.
    let mut via: Vec<&str> = Vec::new();
    for server in [room.split_once(':'), me.split_once(':')]
        .into_iter()
        .flatten()
        .map(|(_, s)| s)
    {
        if !server.is_empty() && !via.contains(&server) {
            via.push(server);
        }
    }
    for (i, server) in via.iter().enumerate() {
        link.push(if i == 0 { '?' } else { '&' });
        link.push_str("via=");
        link.push_str(&escape(server));
    }
    link
}

/// Put `text` on the clipboard.
pub fn copy(text: String) -> Task<Msg> {
    #[cfg(not(target_arch = "wasm32"))]
    return iced::clipboard::write(text);
    #[cfg(target_arch = "wasm32")]
    Task::perform(
        wasm_bindgen_futures::JsFuture::from(
            web_sys::window()
                .unwrap()
                .navigator()
                .clipboard()
                .write_text(&text),
        ),
        |r| Msg::ClipboardResult(r.is_ok()),
    )
}

impl App {
    /// What a message's menu offers, in order. The hover toolbar shows the
    /// entries that have a [`Entry::toolbar_hint`].
    pub fn message_items(&self, room: &str, p: &Post) -> Vec<Item> {
        let mut items = Vec::new();
        let (Some(r), Some(id)) = (self.live.list.get(room), p.event_id.as_ref()) else {
            return items;
        };
        if !self.logged_in || room != self.selected {
            return items;
        }
        let ready = self.verified && self.connected;
        // Not where the room's power levels refuse reactions (C2).
        if p.reactable && self.may_react(room) {
            items.push(item(
                Entry::AddReaction,
                ready.then(|| Msg::ReactionPicker(id.clone())),
            ));
        }
        // An older room's message (upgrades.rs) can't be replied to from here.
        if p.from.is_none() {
            items.push(item(Entry::Reply, Some(Msg::Reply(id.clone()))));
        }
        // Also an older room's (forward.rs).
        if p.forwardable && self.verified {
            items.push(item(
                Entry::Forward,
                self.connected.then(|| {
                    Msg::Forward(crate::forward::Input::Open {
                        room: room.to_owned(),
                        event: id.clone(),
                    })
                }),
            ));
        }
        if p.from.is_none() && p.reactable && self.verified {
            use crate::view::discussions::{Action, Panel};
            items.push(item(
                Entry::ReplyInThread,
                ready.then(|| Msg::Discussion(Action::Open(Panel::Replies(id.clone())))),
            ));
            if r.posting.can_pin_message(&self.matrix_id) {
                let pinned = self.discussions.pinned(room, id);
                items.push(item(
                    if pinned {
                        Entry::UnpinMessage
                    } else {
                        Entry::PinMessage
                    },
                    ready.then(|| Msg::Discussion(Action::Pin(id.clone(), !pinned))),
                ));
            }
        }
        if p.may_edit(&self.matrix_id) && r.has_metadata && r.encrypted == p.encrypted {
            items.push(item(
                Entry::Edit,
                (self.connected && self.editing.is_none()).then(|| Msg::Edit(id.clone())),
            ));
        }
        if self.may_edit_poll(p) {
            items.push(item(
                Entry::EditPoll,
                (self.polling.is_none()).then(|| {
                    Msg::Poll(crate::polls::Input::Edit {
                        room: room.to_owned(),
                        event: id.clone(),
                    })
                }),
            ));
        }
        if self.may_end_poll(p) {
            items.push(item(
                Entry::EndPoll,
                (!self.poll_ending()).then(|| {
                    act(Event::EndPoll {
                        room: room.to_owned(),
                        event: id.clone(),
                    })
                }),
            ));
        }
        if (p.reactable || p.from.is_some()) && p.notice.is_none() && !p.text().trim().is_empty() {
            items.push(item(
                Entry::CopyText,
                Some(act(Event::CopyText(id.clone()))),
            ));
        }
        // The picture itself, as on Discord (copy_image.rs).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(media) = p
            .media
            .as_ref()
            .filter(|m| m.kind == crate::media::Kind::Image)
        {
            items.push(item(
                Entry::CopyImage,
                (self.connected && !self.copying_image()).then(|| Msg::CopyImage(media.clone())),
            ));
        }
        if let Some(media) = &p.media {
            items.push(item(
                Entry::Save(media.kind),
                self.connected.then(|| Msg::SaveFile(media.clone())),
            ));
        }
        // Receipts never move back in Matrix, so this marks the room unread
        // (`m.marked_unread`), as the footer's Mark unread does.
        items.push(item(
            Entry::MarkUnread,
            (ready && !r.unread && !self.writing_read(room))
                .then(|| Msg::MarkRoom(room.to_owned(), None)),
        ));
        items.push(item(
            Entry::CopyMessageLink,
            Some(act(Event::CopyLink {
                room: p.from.clone().unwrap_or_else(|| room.to_owned()),
                event: Some(id.clone()),
            })),
        ));
        if self.verified && p.report_id(&self.matrix_id).is_some() {
            items.push(item(
                Entry::Report,
                (self.connected && self.reporting.is_none() && !self.report_pending())
                    .then(|| Msg::Report(room.to_owned(), id.clone())),
            ));
        }
        if self.verified && self.may_delete(room, p) {
            items.push(item(
                Entry::Delete,
                (ready && !self.deleting_message(room, id)).then(|| {
                    act(Event::Delete {
                        room: room.to_owned(),
                        event: id.clone(),
                    })
                }),
            ));
        }
        items
    }

    fn may_delete(&self, room: &str, post: &Post) -> bool {
        post.from.is_none()
            && post.reactable
            && self
                .live
                .list
                .get(room)
                .is_some_and(|r| r.posting.can_redact_message(&self.matrix_id, &post.sender))
    }

    fn deleting_message(&self, room: &str, event: &str) -> bool {
        self.pending
            .values()
            .any(|p| matches!(p, Request::Redact(r, e) if r == room && e == event))
    }

    /// What a person's menu offers, as `room` shows them.
    pub fn user_items(&self, room: &str, user: &str) -> Vec<Item> {
        let mut items = Vec::new();
        let Some(r) = self.live.list.get(room) else {
            return items;
        };
        if !self.logged_in || user.is_empty() {
            return items;
        }
        let ready = self.verified && self.connected;
        let me = user == self.matrix_id;
        let profile = || {
            act(Event::Profile {
                room: room.to_owned(),
                user: user.to_owned(),
            })
        };
        items.push(item(Entry::Profile, ready.then(profile)));
        // Right-clicking your own name, as on Discord (names.rs).
        if me
            && self.may_edit_server_profile()
            && let Some(space) = self.server_of(room)
        {
            items.push(item(
                Entry::EditServerProfile,
                self.connected
                    .then(|| Msg::Names(crate::names::Input::Open(space))),
            ));
        }
        items.push(item(
            Entry::Mention,
            (room == self.selected && self.can_stage()).then(|| {
                act(Event::Mention {
                    room: room.to_owned(),
                    user: user.to_owned(),
                })
            }),
        ));
        if !me && let Some(dm) = self.direct_with(user) {
            items.push(item(Entry::Message, Some(act(Event::Direct(dm.clone())))));
        }
        #[cfg(calls)]
        if !me {
            items.extend(self.call_items(user));
        }
        if !me && ready {
            // The member list knows their membership once it has loaded.
            let membership = (self.people && room == self.selected)
                .then(|| self.directory.users.get(user).map(|m| m.kind))
                .flatten();
            for (entry, action) in [
                (Entry::Kick, moderation::Action::Kick),
                (Entry::Ban, moderation::Action::Ban),
            ] {
                if r.posting.can_moderate(&self.matrix_id, user, action)
                    && membership.is_none_or(|kind| action.applies(kind))
                {
                    items.push(item(
                        entry,
                        Some(act(Event::MemberActions {
                            room: room.to_owned(),
                            user: user.to_owned(),
                        })),
                    ));
                }
            }
        }
        if !me {
            let block = if self.is_blocked(user) {
                (Entry::Unblock, Event::Unblock(user.to_owned()))
            } else {
                (Entry::Block, Event::Block(user.to_owned()))
            };
            items.push(item(
                block.0,
                (ready && !self.blocking(user)).then(|| act(block.1)),
            ));
        }
        items.push(item(
            Entry::CopyUserId,
            Some(act(Event::Copy(user.to_owned()))),
        ));
        items
    }

    /// A call participant's entries, wherever their menu opens: their
    /// voice row, a stage tile, their messages or the member list. None
    /// unless they're in your running call.
    #[cfg(calls)]
    fn call_items(&self, user: &str) -> Vec<Item> {
        use crate::call_settings::{Noise, PeerVoiceChange};
        use crate::desktop_call::Peer;
        let Some(call) = self.call.as_ref().filter(|c| !c.cancel.is_closed()) else {
            return Vec::new();
        };
        let joined = if call.group {
            call.roster.borrow().contains_key(user)
                || self
                    .live
                    .list
                    .get(&call.room)
                    .is_some_and(|r| r.voice_users().contains(user))
        } else {
            call.peer.as_deref() == Some(user)
        };
        if !joined {
            return Vec::new();
        }
        let id = call.id;
        let (volume, camera_off, voice) = {
            let mode = call.audio.borrow();
            (
                mode.volume(user),
                mode.camera_off(user),
                mode.peer_voice(user),
            )
        };
        let who = user.to_owned();
        let peer = |action| Some(Msg::Participant(id, user.to_owned(), action));
        let mut items = vec![
            Item {
                slider: Some(Slider {
                    value: volume,
                    max: 200,
                    change: std::rc::Rc::new(move |v| Msg::PeerVolume(id, who.clone(), v)),
                }),
                ..item(Entry::UserVolume, None)
            },
            Item {
                check: Some(volume == 0),
                ..item(Entry::LocalMute, peer(Peer::Mute(volume > 0)))
            },
            Item {
                check: Some(camera_off),
                ..item(Entry::DisableVideo, peer(Peer::Video(camera_off)))
            },
        ];
        // In the browser a voice goes from its decoder to the speakers as it is.
        if cfg!(not(target_arch = "wasm32")) {
            items.splice(
                1..1,
                [
                    Item {
                        choices: Noise::CHOICES
                            .into_iter()
                            .map(|(label, noise)| Choice {
                                label,
                                selected: voice.noise == noise,
                                msg: Msg::Participant(
                                    id,
                                    user.to_owned(),
                                    Peer::Voice(PeerVoiceChange::Noise(noise)),
                                ),
                            })
                            .collect(),
                        ..item(Entry::NoiseSuppression, None)
                    },
                    Item {
                        check: Some(voice.automatic_gain),
                        ..item(
                            Entry::AutomaticGain,
                            peer(Peer::Voice(PeerVoiceChange::AutomaticGain(
                                !voice.automatic_gain,
                            ))),
                        )
                    },
                ],
            );
        }
        items
    }

    /// What a channel's (or DM's) menu in the sidebar offers.
    pub fn channel_items(&self, room: &str) -> Vec<Item> {
        let mut items = Vec::new();
        let Some(r) = self.live.list.get(room) else {
            return items;
        };
        if !self.logged_in {
            return items;
        }
        let ready = self.verified && self.connected;
        items.push(item(
            Entry::MarkRead,
            (ready && r.unread && !self.writing_read(room)).then(|| match r.read.target() {
                Some(target) => Msg::MarkRoom(room.to_owned(), Some(target.to_owned())),
                None => act(Event::MarkLatestRead(room.to_owned())),
            }),
        ));
        #[cfg(calls)]
        if r.text_voice() && self.call.is_none() {
            let join_only = !r.voice_users().is_empty();
            items.push(item(
                if join_only {
                    Entry::JoinVoiceChat
                } else {
                    Entry::StartVoiceChat
                },
                (ready && self.inbox.ringing.is_none()).then(|| Msg::TextVoice {
                    room: room.to_owned(),
                    join_only,
                }),
            ));
        }
        if r.dm
            && let Some(peer) = self.dm_peer(r)
        {
            items.push(item(
                Entry::Profile,
                ready.then(|| {
                    act(Event::Profile {
                        room: room.to_owned(),
                        user: peer.to_owned(),
                    })
                }),
            ));
        }
        #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
        items.push(item(
            Entry::Notifications,
            self.verified.then(|| act(Event::Alerts(room.to_owned()))),
        ));
        // A direct call has no participant rows underneath its DM in the
        // sidebar. The conversation row is where people right-click instead.
        #[cfg(calls)]
        if let Some(peer) = self
            .call
            .as_ref()
            .filter(|c| c.room == room)
            .and_then(|c| c.peer.as_deref())
        {
            items.extend(self.call_items(peer));
        }
        items.push(item(
            if r.link_previews {
                Entry::HideLinkPreviews
            } else {
                Entry::ShowLinkPreviews
            },
            ready.then(|| Msg::LinkPreviews(room.to_owned(), !r.link_previews)),
        ));
        items.push(item(
            Entry::CopyLink,
            Some(act(Event::CopyLink {
                room: room.to_owned(),
                event: None,
            })),
        ));
        items.push(item(
            if r.dm {
                Entry::LeaveConversation
            } else {
                Entry::LeaveChannel
            },
            (ready && !self.leaving_room(room)).then(|| act(Event::Leave(room.to_owned()))),
        ));
        items
    }

    pub fn menu_items(&self, target: &Target) -> Vec<Item> {
        match target {
            Target::Message { room, event } => self
                .visible_post(event)
                .map(|p| self.message_items(room, p))
                .unwrap_or_default(),
            Target::User { room, user } => self.user_items(room, user),
            Target::Channel(room) => self.channel_items(room),
            Target::Media { room, event } => self.media_items(room, event),
        }
    }

    /// What the media viewer's menu offers while it shows `event`: the
    /// [`Entry::media`] entries of the message's own menu, so the two agree.
    pub fn media_items(&self, room: &str, event: &str) -> Vec<Item> {
        let shown = self
            .viewer
            .as_ref()
            .is_some_and(|v| v.room == room && v.event == event);
        let Some(p) = self.visible_post(event).filter(|_| shown) else {
            return Vec::new();
        };
        let mut items = self.message_items(room, p);
        items.retain(|i| i.entry.media());
        items
    }

    /// Use the SDK's direct target even before the room's timeline is loaded.
    fn dm_peer<'a>(&self, r: &'a Room) -> Option<&'a str> {
        if let Some(peer) = &r.dm_peer {
            return Some(peer);
        }
        let mut others = r
            .members
            .keys()
            .map(String::as_str)
            .filter(|user| *user != self.matrix_id);
        let peer = others.next()?;
        others.next().is_none().then_some(peer)
    }

    pub(crate) fn direct_with(&self, user: &str) -> Option<&String> {
        self.live
            .list
            .iter()
            .find(|(_, r)| r.dm && self.dm_peer(r) == Some(user))
            .map(|(id, _)| id)
    }

    pub fn leaving_room(&self, room: &str) -> bool {
        self.pending
            .values()
            .any(|p| matches!(p, Request::LeaveRoom(r) if r == room))
    }

    /// The newest message on screen, for Shift+F10 with nothing hovered;
    /// over the media viewer, what it shows.
    fn keyboard_target(&self) -> Option<Target> {
        if let Some(v) = &self.viewer {
            // The browser's video is the page's own player, over the menu.
            #[cfg(target_arch = "wasm32")]
            if v.web_video {
                return None;
            }
            return Some(Target::Media {
                room: v.room.clone(),
                event: v.event.clone(),
            });
        }
        let event = if let Some(jumped) = self.jumped_to() {
            jumped.to_owned()
        } else {
            let r = self.live.list.get(&self.selected)?;
            r.posts_in(self.timeline_range(r))
                .rev()
                .find(|p| p.reactable)?
                .event_id
                .clone()?
        };
        Some(Target::Message {
            room: self.selected.clone(),
            event,
        })
    }

    pub fn context_menu_event(&mut self, e: Event) -> Task<Msg> {
        match e {
            Event::TextField(event) => {
                if let crate::view::text_field::Event::Focus(field) = &event {
                    self.context_menu.text_field = field.clone();
                }
                return event.task();
            }
            Event::Open {
                target,
                place,
                at,
                keyboard,
            } => {
                // Over the media viewer only its own menu opens: the rest
                // would be about the timeline it covers.
                let media = matches!(target, Target::Media { .. });
                if !self.account
                    && self.viewer.is_some() == media
                    && self.context_menu.leaving.is_none()
                    && self.context_menu.deleting.is_none()
                    && !self.menu_items(&target).is_empty()
                {
                    self.server_menu = false;
                    self.context_menu.serial += 1;
                    self.context_menu.open = Some(Open {
                        target,
                        place,
                        at,
                        keyboard,
                        serial: self.context_menu.serial,
                    });
                }
            }
            Event::Keyboard => {
                if self.context_menu.open.is_none()
                    && self.mentions.is_none()
                    && self.setup.is_none()
                    && let Some(target) = self.keyboard_target()
                {
                    return self.context_menu_event(Event::Open {
                        target,
                        place: String::new(),
                        at: None,
                        keyboard: true,
                    });
                }
            }
            Event::Close => self.context_menu.dismiss(),
            Event::Pick(msg) => {
                let open = self.context_menu.open.take();
                // Copying and saving leave the viewer up; the rest (the
                // forward picker) opens over the room, which it covers.
                let media = open.is_some_and(|o| matches!(o.target, Target::Media { .. }));
                if media && !over_viewer(&msg) {
                    self.close_viewer();
                }
                return self.update(*msg);
            }
            Event::Copy(text) => return copy(text),
            Event::CopyText(event) => {
                if let Some(p) = self.visible_post(&event) {
                    return copy(p.text().to_owned());
                }
            }
            Event::CopyLink { room, event } => {
                return copy(matrix_to(&room, event.as_deref(), &self.matrix_id));
            }
            Event::Profile { room, user } => {
                return self.profile_action(crate::engine::profile::Action::Open { room, user });
            }
            Event::MemberActions { room, user } => return self.show_member_actions(room, user),
            Event::Mention { room, user } => return self.insert_mention(&room, &user),
            Event::Direct(room) if self.live.list.contains_key(&room) => {
                // Open first, so the section doesn't open another DM on the way.
                let open = self.update(Msg::Open(room));
                return Task::batch([open, self.update(Msg::Section(Section::Direct))]);
            }
            Event::Direct(_) => {}
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Event::Alerts(room) if self.live.list.contains_key(&room) => {
                // The room alerts panel is for the open room.
                let task = if room == self.selected {
                    Task::none()
                } else {
                    self.update(Msg::Open(room))
                };
                self.alerts.panel = true;
                return task;
            }
            #[cfg(any(target_os = "linux", target_arch = "wasm32"))]
            Event::Alerts(_) => {}
            Event::Leave(room) => {
                if self.live.list.contains_key(&room) && !self.leaving_room(&room) {
                    self.context_menu.open = None;
                    self.context_menu.leaving = Some(room);
                }
            }
            Event::MarkLatestRead(room) => {
                if self.verified
                    && self.live.list.get(&room).is_some_and(|r| r.unread)
                    && !self.writing_read(&room)
                {
                    let public = self.read_sharing.public && !self.changing_read_sharing();
                    let target = room.clone();
                    // An empty event: the newest one, which the engine looks up.
                    self.command(
                        move |id| crate::engine::Command::MarkRoomRead {
                            id,
                            room: target,
                            public,
                        },
                        Request::ReadState(room, Some(String::new())),
                    );
                }
            }
            Event::Delete { room, event } => {
                if self.can_delete(&room, &event) {
                    self.context_menu.dismiss();
                    self.context_menu.deleting = Some((room, event));
                }
            }
            Event::ConfirmDelete => {
                if let Some((room, event)) = self.context_menu.deleting.take()
                    && self.can_delete(&room, &event)
                {
                    let request = Request::Redact(room.clone(), event.clone());
                    self.command(
                        |id| crate::engine::Command::Redact { id, room, event },
                        request,
                    );
                }
            }
            Event::EndPoll { room, event } => {
                if self.can_end_poll(&room, &event) {
                    self.context_menu.dismiss();
                    self.context_menu.ending = Some((room, event));
                }
            }
            Event::ConfirmEndPoll => {
                if let Some((room, event)) = self.context_menu.ending.take()
                    && self.can_end_poll(&room, &event)
                {
                    self.end_poll(room, event);
                }
            }
            Event::Block(user) => {
                if user != self.matrix_id && !self.is_blocked(&user) {
                    self.context_menu.open = None;
                    // The card would cover the dialog.
                    self.sdk_ui.profile.dismiss_card();
                    self.context_menu.blocking = Some(user);
                }
            }
            Event::ConfirmBlock => {
                if let Some(user) = self.context_menu.blocking.take()
                    && self.verified
                {
                    self.set_blocked(user, true);
                }
            }
            Event::Unblock(user) => self.set_blocked(user, false),
            Event::ConfirmLeave => {
                if let Some(room) = self.context_menu.leaving.take()
                    && self.verified
                    && !self.leaving_room(&room)
                {
                    let target = room.clone();
                    self.command(
                        move |id| crate::engine::Command::LeaveRoom { id, room: target },
                        Request::LeaveRoom(room),
                    );
                }
            }
        }
        Task::none()
    }

    pub(super) fn can_delete(&self, room: &str, event: &str) -> bool {
        self.logged_in
            && self.verified
            && self.connected
            && room == self.selected
            && self
                .visible_post(event)
                .is_some_and(|post| self.may_delete(room, post))
            && !self.deleting_message(room, event)
    }

    pub(super) fn can_end_poll(&self, room: &str, event: &str) -> bool {
        room == self.selected
            && !self.poll_ending()
            && self
                .visible_post(event)
                .is_some_and(|post| self.may_end_poll(post))
    }

    /// Close a menu whose message, person or room has gone (a removed
    /// message, a left room): nothing would draw it, yet toolbars stay hidden.
    pub fn prune_context_menu(&mut self) {
        if let Some(open) = &self.context_menu.open
            && self.menu_items(&open.target).is_empty()
        {
            self.context_menu.open = None;
        }
        if let Some((room, event)) = &self.context_menu.deleting
            && !self.can_delete(room, event)
        {
            self.context_menu.deleting = None;
        }
        if let Some((room, event)) = &self.context_menu.ending
            && !self.can_end_poll(room, event)
        {
            self.context_menu.ending = None;
        }
        if let Some(room) = &self.context_menu.leaving
            && !self.live.list.contains_key(room)
        {
            self.context_menu.leaving = None;
        }
    }

    /// The member card for `user` in `room`'s member list, which also holds
    /// Kick and Ban with a reason.
    fn show_member_actions(&mut self, room: String, user: String) -> Task<Msg> {
        if !self.live.list.contains_key(&room) {
            return Task::none();
        }
        let task = if room == self.selected {
            Task::none()
        } else {
            self.update(Msg::Open(room))
        };
        if self.directory.users.contains_key(&user) {
            self.directory.choose(Some(user));
            return task;
        }
        if !self.people {
            self.people = true;
            self.reset_directory();
        }
        self.directory.want = Some(user);
        if !self.membership_busy() {
            self.read_directory(None);
        }
        task
    }

    /// Mention `user` in the composer: the same pill a pick from the
    /// autocomplete popup makes, sent with `m.mentions`.
    pub fn insert_mention(&mut self, room: &str, user: &str) -> Task<Msg> {
        if !self.live.list.contains_key(room) || room != self.selected || !self.can_stage() {
            return Task::none();
        }
        let task = self.mention(user);
        self.record_current_draft();
        task
    }

    /// The homeserver answered a leave request.
    pub fn left_room(&mut self, room: &str, ok: bool) {
        if !ok {
            let name = self
                .live
                .list
                .get(room)
                .map_or("the room", |r| r.name.as_str());
            self.status = format!("Could not leave {name}. Try again.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        moderation::{Kind, Member},
        permissions::StateDoc,
    };
    use serde_json::{Value, json};

    const ME: &str = "@me:h";
    const ROOM: &str = "!room:h";

    fn doc(id: &str, sender: &str, content: Value) -> StateDoc {
        StateDoc {
            event_id: id.into(),
            sender: sender.into(),
            content,
            redacted: false,
        }
    }
    fn message(row: i64, sender: &str, body: &str) -> Value {
        json!({"rowid":row,"event_id":format!("$m{row}"),"timestamp":row,"sender":sender,
            "type":"m.room.message","content":{"msgtype":"m.text","body":body}})
    }
    /// Signed in as `@me:h` at power `level` (kick and ban need 50) in a room
    /// with one message from each of us and `@low:h` at 0, `@high:h` at 100.
    fn app(level: i64) -> App {
        let (tx, _) = async_channel::bounded(8);
        let mut a = App::new(tx);
        a.logged_in = true;
        a.verified = true;
        a.connected = true;
        a.matrix_id = ME.into();
        a.selected = ROOM.into();
        let mut r = Room {
            has_metadata: true,
            ..Room::default()
        };
        r.insert(&message(1, "@low:h", "hello"));
        r.insert(&message(2, ME, "hi"));
        r.posting.store_snapshot(
            Some(doc("$c", "@creator:h", json!({"room_version":"11"}))),
            Some(doc(
                "$p",
                "@creator:h",
                json!({"users":{ME:level,"@high:h":100},"kick":50,"ban":50}),
            )),
        );
        a.live.list.insert(ROOM.into(), r);
        a
    }
    fn entries(items: &[Item]) -> Vec<Entry> {
        items.iter().map(|i| i.entry).collect()
    }
    fn post(a: &App, event: &str) -> Vec<Entry> {
        entries(&a.message_items(ROOM, a.visible_post(event).unwrap()))
    }

    #[test]
    fn own_messages_can_be_edited_or_deleted_and_others_reported() {
        let a = app(0);
        use Entry::*;
        assert_eq!(
            post(&a, "$m2"),
            [
                AddReaction,
                Reply,
                Forward,
                ReplyInThread,
                Edit,
                CopyText,
                MarkUnread,
                CopyMessageLink,
                Delete
            ]
        );
        assert_eq!(
            post(&a, "$m1"),
            [
                AddReaction,
                Reply,
                Forward,
                ReplyInThread,
                CopyText,
                MarkUnread,
                CopyMessageLink,
                Report
            ]
        );
        assert!(post(&app(50), "$m1").contains(&Delete));
        assert!(post(&app(50), "$m1").contains(&PinMessage));
    }

    #[test]
    fn reactions_are_offered_only_where_the_room_allows_them() {
        // Add reactions needs 25 here (ROADMAP C2's per-channel limits).
        let locked = |level: i64| {
            let mut a = app(level);
            a.live.list.get_mut(ROOM).unwrap().posting.store_snapshot(
                None,
                Some(doc(
                    "$q",
                    "@creator:h",
                    json!({"users": {ME: level}, "events": {"m.reaction": 25}}),
                )),
            );
            a
        };
        let mut member = locked(0);
        assert!(!post(&member, "$m1").contains(&Entry::AddReaction));
        assert!(post(&member, "$m1").contains(&Entry::Reply));
        let op =
            crate::reactions::Toggle::for_post(ROOM, member.visible_post("$m1").unwrap(), "👍")
                .unwrap();
        assert!(!member.may_toggle(&op));
        member.toggle_reaction(op);
        assert!(member.pending.is_empty(), "a refused reaction was sent");
        let _ = member.toggle_reaction_picker("$m1".into(), false);
        assert!(member.reaction_picker.is_none());
        let helper = locked(25);
        assert!(post(&helper, "$m1").contains(&Entry::AddReaction));
    }

    #[test]
    fn every_toolbar_action_is_in_the_menu() {
        let a = app(0);
        for event in ["$m1", "$m2"] {
            let items = a.message_items(ROOM, a.visible_post(event).unwrap());
            let toolbar: Vec<_> = items
                .iter()
                .filter(|i| i.entry.toolbar_hint().is_some())
                .map(|i| i.entry)
                .collect();
            // The toolbar is built from this list, Forward next to Reply as
            // on Discord.
            let expected: &[Entry] = if event == "$m2" {
                &[
                    Entry::AddReaction,
                    Entry::Reply,
                    Entry::Forward,
                    Entry::Edit,
                ]
            } else {
                &[
                    Entry::AddReaction,
                    Entry::Reply,
                    Entry::Forward,
                    Entry::Report,
                ]
            };
            assert_eq!(toolbar, expected);
        }
    }

    #[test]
    fn entries_disable_while_their_action_is_busy() {
        let mut a = app(0);
        a.connected = false;
        let items = a.message_items(ROOM, a.visible_post("$m2").unwrap());
        let enabled: Vec<_> = items
            .iter()
            .filter(|i| i.msg.is_some())
            .map(|i| i.entry)
            .collect();
        // Offline, only what needs no homeserver still works.
        assert_eq!(
            enabled,
            [Entry::Reply, Entry::CopyText, Entry::CopyMessageLink]
        );
        a.connected = true;
        a.live.list.get_mut(ROOM).unwrap().unread = true;
        let items = a.message_items(ROOM, a.visible_post("$m2").unwrap());
        assert!(
            items
                .iter()
                .any(|i| i.entry == Entry::MarkUnread && i.msg.is_none()),
            "an unread room can't be marked unread"
        );
    }

    #[test]
    fn kick_and_ban_follow_power_levels_and_membership() {
        use Entry::*;
        let moderator = app(50);
        assert_eq!(
            entries(&moderator.user_items(ROOM, "@low:h")),
            [Profile, Mention, Kick, Ban, Block, CopyUserId]
        );
        // Not over someone with more power, nor over yourself, whom you
        // can't block either.
        assert_eq!(
            entries(&moderator.user_items(ROOM, "@high:h")),
            [Profile, Mention, Block, CopyUserId]
        );
        assert_eq!(
            entries(&moderator.user_items(ROOM, ME)),
            [Profile, Mention, CopyUserId]
        );
        let member = app(0);
        assert_eq!(
            entries(&member.user_items(ROOM, "@low:h")),
            [Profile, Mention, Block, CopyUserId]
        );
        // Once the member list says they've left, there's no one to kick.
        let mut a = app(50);
        a.people = true;
        a.directory.users.insert(
            "@low:h".into(),
            Member {
                kind: Kind::Left,
                name: String::new(),
                avatar: None,
                event: "$leave".into(),
            },
        );
        assert_eq!(
            entries(&a.user_items(ROOM, "@low:h")),
            [Profile, Mention, Ban, Block, CopyUserId]
        );
    }

    #[test]
    fn a_direct_message_room_is_offered_for_its_peer() {
        let mut a = app(0);
        let dm = Room {
            dm: true,
            members: [("@low:h".to_owned(), "Low".to_owned())].into(),
            ..Room::default()
        };
        a.live.list.insert("!dm:h".into(), dm);
        let items = a.user_items(ROOM, "@low:h");
        let message = items.iter().find(|i| i.entry == Entry::Message).unwrap();
        assert!(matches!(
            &message.msg,
            Some(Msg::ContextMenu(Event::Direct(room))) if room == "!dm:h"
        ));
        let dm = entries(&a.channel_items("!dm:h"));
        assert_eq!(dm.first(), Some(&Entry::MarkRead));
        assert!(dm.contains(&Entry::Profile));
        assert_eq!(dm.last(), Some(&Entry::LeaveConversation));
    }

    #[test]
    fn channels_mark_read_only_when_unread() {
        let mut a = app(0);
        a.live
            .list
            .get_mut(ROOM)
            .unwrap()
            .read
            .set_latest(Some("$m2".into()));
        let mark = |a: &App| {
            a.channel_items(ROOM)
                .into_iter()
                .find(|i| i.entry == Entry::MarkRead)
                .unwrap()
                .msg
        };
        assert!(mark(&a).is_none());
        a.live.list.get_mut(ROOM).unwrap().unread = true;
        // A room never opened here has no known newest event; the engine finds it.
        let mut side = Room {
            unread: true,
            ..Room::default()
        };
        side.read.set_latest(None);
        a.live.list.insert("!side:h".into(), side);
        assert!(matches!(
            a.channel_items("!side:h")[0].msg,
            Some(Msg::ContextMenu(Event::MarkLatestRead(ref room))) if room == "!side:h"
        ));
        assert!(matches!(
            mark(&a),
            Some(Msg::MarkRoom(room, Some(event))) if room == ROOM && event == "$m2"
        ));
        let channel = entries(&a.channel_items(ROOM));
        assert!(!channel.contains(&Entry::Profile));
        assert_eq!(channel.last(), Some(&Entry::LeaveChannel));
    }

    #[test]
    fn signed_out_previews_have_no_menus() {
        let mut a = app(50);
        a.logged_in = false;
        assert!(a.menu_items(&Target::Channel(ROOM.into())).is_empty());
        assert!(
            a.menu_items(&Target::User {
                room: ROOM.into(),
                user: "@low:h".into()
            })
            .is_empty()
        );
    }

    #[test]
    fn links_point_at_the_room_or_event_through_both_servers() {
        assert_eq!(
            matrix_to("!a:one.org", Some("$e"), "@me:two.org"),
            "https://matrix.to/#/!a:one.org/$e?via=one.org&via=two.org"
        );
        // Version 12 room IDs have no server part; reserved characters are escaped.
        assert_eq!(
            matrix_to("!a/b?c", None, "@me:h"),
            "https://matrix.to/#/!a%2Fb%3Fc?via=h"
        );
    }

    #[test]
    fn opening_choosing_and_escaping() {
        let mut a = app(0);
        let target = Target::Message {
            room: ROOM.into(),
            event: "$m1".into(),
        };
        let _ = a.context_menu_event(Event::Open {
            target: target.clone(),
            place: String::new(),
            at: Some(Vector::new(4., 4.)),
            keyboard: false,
        });
        assert_eq!(
            a.context_menu.open.as_ref().map(|o| &o.target),
            Some(&target)
        );
        // Choosing an entry closes the menu and does what it says.
        let _ = a.context_menu_event(Event::Pick(Box::new(Msg::Reply("$m1".into()))));
        assert!(a.context_menu.open.is_none());
        assert_eq!(a.reply_drafts.get(ROOM).map(|q| q.id.as_str()), Some("$m1"));
        // Shift+F10 with nothing hovered opens the newest message's menu.
        let _ = a.context_menu_event(Event::Keyboard);
        let open = a.context_menu.open.clone().unwrap();
        assert!(open.keyboard);
        assert_eq!(
            open.target,
            Target::Message {
                room: ROOM.into(),
                event: "$m2".into()
            }
        );
        let _ = a.update(Msg::Escape);
        assert!(a.context_menu.open.is_none());
        // Leave asks first; Escape cancels.
        let _ = a.context_menu_event(Event::Leave(ROOM.into()));
        assert_eq!(a.context_menu.leaving.as_deref(), Some(ROOM));
        let _ = a.update(Msg::Escape);
        assert!(a.context_menu.leaving.is_none());
    }

    #[test]
    fn the_media_viewer_menu_acts_on_what_it_shows() {
        use crate::{
            media::Kind as Media,
            viewer::tests::{picture, room_with},
        };
        use Entry::*;
        let (mut a, _commands) =
            room_with((1..=3).map(|n| picture(n, "@mira:h", n * 1000)).collect());
        let room = "!r:h";
        let media = |event: &str| Target::Media {
            room: room.into(),
            event: event.into(),
        };
        let open = |a: &mut App, target: Target| {
            let _ = a.update(Msg::ContextMenu(Event::Open {
                target,
                place: String::new(),
                at: Some(Vector::new(4., 4.)),
                keyboard: false,
            }));
            a.context_menu.open.as_ref().map(|o| o.target.clone())
        };
        let pick = |a: &mut App, event: &str, entry: Entry| {
            let items = a.menu_items(&media(event));
            let msg = items.into_iter().find(|i| i.entry == entry).unwrap().msg;
            let _ = a.update(Msg::ContextMenu(Event::Pick(Box::new(msg.unwrap()))));
        };
        // The timeline's menu saves an attachment as the viewer does.
        let timeline = entries(&a.message_items(room, a.visible_post("$2").unwrap()));
        assert!(timeline.contains(&Save(Media::Image)));
        assert_eq!(open(&mut a, media("$2")), None, "no viewer, no media menu");

        let _ = a.update(Msg::OpenViewer("$2".into()));
        // The timeline beneath has no menu now, nor does a picture not shown.
        let message = Target::Message {
            room: room.into(),
            event: "$2".into(),
        };
        assert_eq!(open(&mut a, message), None);
        assert_eq!(open(&mut a, media("$1")), None);
        // The shown picture's menu: its message's media entries, in order.
        assert_eq!(open(&mut a, media("$2")), Some(media("$2")));
        let shown = entries(&a.menu_items(&media("$2")));
        assert_eq!(
            shown,
            [Forward, CopyImage, Save(Media::Image), CopyMessageLink]
        );
        assert_eq!(
            shown,
            timeline
                .into_iter()
                .filter(|e| e.media())
                .collect::<Vec<_>>()
        );
        // Escape closes the menu and leaves the viewer up for the next one.
        let _ = a.update(Msg::Escape);
        assert!(a.context_menu.open.is_none());
        assert!(a.viewer.is_some());

        // Stepping on leaves the old picture's menu behind.
        open(&mut a, media("$2"));
        let _ = a.update(Msg::ViewerStep(1));
        assert!(a.context_menu.open.is_none());
        // Copy Message Link names the shown message, and the viewer stays.
        let link = a
            .menu_items(&media("$3"))
            .into_iter()
            .find(|i| i.entry == CopyMessageLink)
            .and_then(|i| i.msg);
        assert!(matches!(
            link,
            Some(Msg::ContextMenu(Event::CopyLink { room: ref r, event: Some(ref e) }))
                if r == room && e == "$3"
        ));
        open(&mut a, media("$3"));
        pick(&mut a, "$3", CopyMessageLink);
        assert!(a.context_menu.open.is_none());
        open(&mut a, media("$3"));
        pick(&mut a, "$3", Save(Media::Image));
        assert_eq!(a.viewer.as_ref().map(|v| v.event.as_str()), Some("$3"));

        // Shift+F10 with nothing hovered opens it from the keyboard.
        let _ = a.update(Msg::ContextMenu(Event::Keyboard));
        let open = a.context_menu.open.clone().unwrap();
        assert!(open.keyboard);
        assert_eq!(open.target, media("$3"));
        // Forward's picker opens over the room, so the viewer closes first.
        pick(&mut a, "$3", Forward);
        assert!(a.viewer.is_none());
        let form = a.forwarding.as_ref().unwrap();
        assert_eq!((form.room.as_str(), form.event.as_str()), (room, "$3"));
    }
}
