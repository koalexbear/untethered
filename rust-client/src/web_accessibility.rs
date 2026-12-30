//! Semantic browser controls for the same session and drafts as the canvas.
//! Never serialize a whole App, engine event or credential to the page.
use crate::{
    App, Msg, Request, Section,
    engine::{
        BrowserMethod, Stage,
        account_ui::{Action, SignOutScope},
    },
    view::discussions::{Action as Discussion, Panel},
};
use iced::{Task, widget::text_editor};
use serde_json::json;
use wasm_bindgen::{closure::Closure, prelude::*};

#[wasm_bindgen(module = "/web/reader.js")]
extern "C" {
    #[wasm_bindgen(js_name = installReader)]
    fn install(send: JsValue);
    #[wasm_bindgen(js_name = renderReader)]
    fn render(json: &str);
    pub fn active() -> bool;
    #[wasm_bindgen(catch, js_name = fallbackFont)]
    async fn fallback_font(file: &str) -> Result<js_sys::Uint8Array, JsValue>;
}

#[derive(Clone, serde::Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub(crate) enum Input {
    Activate,
    Signin,
    Preview,
    Server {
        value: String,
    },
    Login {
        server: String,
        user: String,
        password: String,
    },
    Browser,
    Cancel,
    Logout {
        account: String,
    },
    Open {
        account: String,
        room: String,
    },
    Thread {
        #[serde(flatten)]
        target: Target,
        root: String,
    },
    Back {
        #[serde(flatten)]
        target: Target,
    },
    More {
        #[serde(flatten)]
        target: Target,
    },
    Read {
        #[serde(flatten)]
        target: Target,
        event: String,
    },
    Draft {
        #[serde(flatten)]
        target: Target,
        value: String,
    },
    Send {
        #[serde(flatten)]
        target: Target,
        value: String,
    },
    Verify {
        answer: Answer,
    },
}

/// The buttons of the device verification prompt.
#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Answer {
    Accept,
    Cancel,
    Match,
    Mismatch,
    Close,
}

#[derive(Clone, serde::Deserialize)]
pub(crate) struct Target {
    account: String,
    room: String,
    thread: Option<String>,
}

pub fn start() -> Task<Msg> {
    let (tx, rx) = async_channel::unbounded();
    let send = Closure::<dyn FnMut(String)>::new(move |data: String| {
        if let Ok(input) = serde_json::from_str(&data) {
            let _ = tx.try_send(input);
        }
    });
    install(send.into_js_value());
    // Load standalone assets in parallel with session restoration. The SDK
    // worker shares our WASM module and doesn't need its own copy of the fonts.
    let fonts = [
        "NotoSansArabic-Regular.ttf",
        "NotoSansDevanagari-Regular.ttf",
        "NotoColorEmoji.ttf",
        "NotoSansCJKjp-Regular.otf",
    ]
    .map(|file| {
        Task::future(async move { fallback_font(file).await.ok().map(|b| b.to_vec()) }).then(
            |bytes| match bytes {
                Some(data) => iced::font::load(data).map(|_| Msg::WebFontLoaded),
                None => Task::none(),
            },
        )
    });
    Task::batch([Task::run(rx, Msg::Reader), Task::batch(fonts)])
}

fn account(app: &App) -> &str {
    if app.logged_in { &app.matrix_id } else { "" }
}

fn thread(app: &App) -> Option<&str> {
    match &app.discussions.panel {
        Some(Panel::Replies(root)) if !app.people && app.search.is_none() => Some(root),
        _ => None,
    }
}

fn writable(app: &App) -> bool {
    if !app.logged_in {
        return !app.account;
    }
    app.verified
        && app.connected
        && app.chat_uncovered()
        && app.rooms().list.get(&app.selected).is_some_and(|room| {
            !room.space
                && room.successor.is_none()
                && room.posting.can_post(&app.matrix_id, room.encrypted) != Some(false)
        })
        && if thread(app).is_some() {
            app.discussions.root.is_some() && app.discussions.photo.is_none()
        } else {
            app.room_editor_visible()
                && app.editing.is_none()
                && app.voice_recorder.current.is_none()
                && !app.reply_drafts.contains_key(&app.selected)
                && app
                    .outbox
                    .rooms
                    .get(&app.selected)
                    .is_none_or(|q| q.is_empty())
        }
}

impl Target {
    fn current(&self, app: &App) -> bool {
        self.account == account(app)
            && self.room == app.selected
            && self.thread.as_deref() == thread(app)
            && !app.account
            && (!app.logged_in || app.verified)
    }
}

pub fn handle(app: &mut App, input: Input) -> Task<Msg> {
    use Input::*;
    // Screen reader navigation may activate a button without focusing it.
    let msg = match input {
        Activate => {
            app.discard_hidden_recording(true);
            sync(app);
            return Task::none();
        }
        Signin if !app.logged_in => Msg::Account,
        Preview if !app.logged_in => Msg::Back,
        Server { value } if app.account && !app.logged_in => Msg::Server(value),
        Login {
            server,
            user,
            password,
        } if app.account && !app.logged_in => {
            if app.server != server {
                let _ = app.change_sign_in_server(server);
            }
            app.username = user;
            app.password = password;
            Msg::Login
        }
        Browser if app.account && !app.logged_in => {
            let Some(options) = app.sdk_current_options() else {
                return Task::none();
            };
            Msg::Sdk(Action::BrowserLogin(if options.oauth {
                BrowserMethod::OAuth
            } else if options.sso {
                BrowserMethod::Sso { provider: None }
            } else {
                return Task::none();
            }))
        }
        Cancel => Msg::Sdk(Action::CancelBrowserLogin),
        Logout { account } if app.logged_in && app.matrix_id == account => {
            app.sdk_ui.signing_out = Some(SignOutScope::ThisDevice);
            Msg::Sdk(Action::SignOut)
        }
        Open {
            account: owner,
            room,
        } if owner == account(app)
            && (!app.logged_in || app.verified)
            && app.rooms().list.get(&room).is_some_and(|r| !r.space) =>
        {
            app.account = false;
            app.section = Section::All;
            app.clear_search();
            app.close_viewer();
            app.people = false;
            if app.discussions.panel.is_some() {
                app.discussion(Discussion::Close);
            }
            Msg::Open(room)
        }
        Thread { target, root }
            if target.current(app)
                && app.logged_in
                && app
                    .live
                    .list
                    .get(&target.room)
                    .and_then(|r| r.by_id(&root))
                    .is_some() =>
        {
            Msg::Discussion(Discussion::Open(Panel::Replies(root)))
        }
        Back { target } if target.current(app) => Msg::Discussion(Discussion::Close),
        More { target } if target.current(app) => {
            if target.thread.is_some() {
                Msg::Discussion(Discussion::More)
            } else {
                Msg::More
            }
        }
        Read { target, event } if target.current(app) && active() && app.verified => {
            if let Some(root) = target.thread {
                app.send_thread_receipt(root, event);
            } else {
                app.mark_room(target.room, Some(event));
            }
            return Task::none();
        }
        Verify { answer } => Msg::Sdk(match answer {
            Answer::Accept => Action::AcceptVerification,
            Answer::Cancel => Action::CancelVerification,
            Answer::Match => Action::EmojiMatch(true),
            Answer::Mismatch => Action::EmojiMatch(false),
            Answer::Close => Action::CloseVerification,
        }),
        Draft { target, value } if target.current(app) && writable(app) => {
            if target.thread.is_some() {
                // A reply being sent keeps its text until it arrives, and the
                // page's box is read-only meanwhile. Loading replies changes
                // nothing here.
                if !app.sending_thread_reply() {
                    app.discussions.draft = text_editor::Content::with_text(&value);
                    app.save_thread_draft();
                }
            } else {
                app.editor = text_editor::Content::with_text(&value);
                app.record_current_draft();
                app.composer_changed();
            }
            return Task::none();
        }
        Send { target, value } if target.current(app) && writable(app) => {
            if target.thread.is_some() && value == app.discussions.draft.text() {
                Msg::Discussion(Discussion::Send)
            } else if target.thread.is_none() && value == app.editor.text() {
                Msg::Send
            } else {
                return Task::none();
            }
        }
        _ => return Task::none(),
    };
    app.update(msg)
}

/// The device verification prompt (view/sdk_account.rs), which the canvas
/// draws under the reader: its heading, text and buttons.
fn verification(app: &App) -> Option<serde_json::Value> {
    use Answer::*;
    let v = app.sdk_ui.verification.as_ref()?;
    let device = v.device.as_deref().unwrap_or("your other device");
    let cancel = vec![("Cancel", Cancel)];
    let (title, body, answers) = match &v.stage {
        Stage::Requested => (
            "Verify a new device?",
            format!("{device} is asking to be verified. Accept only if you just signed in there."),
            vec![("Decline", Cancel), ("Accept", Accept)],
        ),
        Stage::Waiting => (
            "Verify this device",
            "Accept the request on a device that’s already verified, in Yapwing or Element.".into(),
            cancel,
        ),
        Stage::Starting => (
            "Verify this device",
            format!("Connecting to {device}…"),
            cancel,
        ),
        Stage::Emoji(emoji) => (
            "Compare emoji",
            format!(
                "Check that {device} shows these emoji in the same order: {}.",
                emoji
                    .iter()
                    .map(|(symbol, name)| format!("{symbol} {name}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            vec![("They don’t match", Mismatch), ("They match", Match)],
        ),
        Stage::Confirmed => (
            "Compare emoji",
            format!("Waiting for {device} to confirm…"),
            cancel,
        ),
        Stage::Done => (
            "Verified",
            if v.incoming {
                format!("{device} is verified and can read your encrypted messages.")
            } else {
                "This device is verified. Your encrypted messages are unlocking.".into()
            },
            vec![("Continue", Close)],
        ),
        Stage::Cancelled(reason) => (
            "Verification stopped",
            reason.clone(),
            vec![("Close", Close)],
        ),
    };
    Some(json!({"title": title, "body": body, "answers": answers}))
}

pub fn sync(app: &App) {
    let options = app.sdk_current_options();
    let screen = if app.logged_in && !app.verified {
        "verify"
    } else if !app.logged_in && app.account {
        "login"
    } else {
        "chat"
    };
    if screen != "chat" {
        render(&json!({
            "screen": screen, "server": app.server, "status": app.status,
            "verification": verification(app),
            "browser": options.is_some_and(|o| o.sso || o.oauth),
            "waiting": app.sdk_ui.browser,
            "busy": app.sdk_ui.browser || app.pending.values().any(|r| matches!(r, Request::Login)),
        }).to_string());
        return;
    }
    let store = app.rooms();
    let rooms = store
        .list
        .iter()
        .filter(|(_, r)| !r.space)
        .map(|(id, r)| {
            (
                id,
                format!(
                    "{} · {}",
                    app.place_name(id),
                    if r.dm {
                        "Direct message"
                    } else if r.voice {
                        "Voice channel"
                    } else {
                        "Room"
                    }
                ),
            )
        })
        .collect::<Vec<_>>();
    let root = thread(app);
    let mut messages = vec![];
    let mut more = false;
    let mut read = None;
    if let Some(room) = store.list.get(&app.selected) {
        if root.is_some() {
            more = app.discussions.before.is_some();
            read = app.thread_read_target().map(|(_, event)| event);
            for m in app
                .discussions
                .root
                .iter()
                .map(Box::as_ref)
                .chain(&app.discussions.messages)
            {
                if app.blocked.contains(&m.sender) {
                    continue;
                }
                let notice = crate::rooms::notice(m.kind);
                messages.push(json!([
                    m.event_id,
                    room.display(&m.sender),
                    notice.map_or_else(
                        || crate::rich::preview(&m.body, m.formatted.as_deref()),
                        |(_, says)| says
                    ),
                    m.time,
                    null,
                    notice.is_some(),
                    null
                ]));
            }
        } else {
            more = !room.end && app.logged_in;
            if room.unread {
                read = room.read.target();
            }
            for p in room.posts() {
                if app.blocked.contains(&p.sender) {
                    continue;
                }
                messages.push(json!([
                    p.event_id,
                    room.display(&p.sender),
                    crate::rich::preview(p.text(), p.formatted.as_deref()),
                    p.time,
                    p.thread_replies,
                    p.notice.is_some(),
                    match p.delivery {
                        crate::engine::Delivery::Sent => None,
                        crate::engine::Delivery::Sending => Some("Sending…"),
                        crate::engine::Delivery::Failed => Some("Failed to send"),
                    }
                ]));
            }
        }
    }
    let busy = if root.is_some() {
        app.discussions.loading() || app.sending_thread_reply()
    } else {
        app.pending
            .values()
            .any(|r| matches!(r, Request::Send(id, ..) if id == &app.selected))
    };
    let draft = if root.is_some() {
        app.discussions.draft.text()
    } else {
        app.editor.text()
    };
    let status = app
        .discussions
        .error
        .filter(|_| root.is_some())
        .unwrap_or(&app.status);
    render(&json!({
        "screen":screen, "account":account(app), "rooms":rooms, "room":app.selected,
        "title":app.place_name(&app.selected), "messages":messages, "thread":root,
        "draft":draft, "busy":busy, "status":status, "writable":writable(app), "more":more, "read":read,
        "sending":root.is_some() && app.sending_thread_reply(), "verification":verification(app),
    }).to_string());
}
