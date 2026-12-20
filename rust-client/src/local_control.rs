//! Linux desktop control API. The Iced update loop owns all mutations; HTTP
//! clients share a watch channel containing only the latest public state.
use crate::{App, Msg, tray};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Sse, sse},
    routing::{get, post, put},
};
use iced::{Task, widget::image::Handle};
use image::ImageEncoder;
use serde::{Deserialize, Serialize};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io,
    net::Ipv4Addr,
    path::PathBuf,
    time::Duration,
};
use tokio::sync::watch;
use tokio_stream::{StreamExt, wrappers::WatchStream};

#[derive(Clone, PartialEq, Eq, Serialize)]
pub(super) struct Snapshot {
    muted: bool,
    deafened: bool,
    in_call: bool,
    call_participants: Vec<String>,
    call_id: Option<String>,
    call_members: Vec<CallMember>,
    self_name: Option<String>,
    self_speaking: bool,
    self_avatar_revision: Option<String>,
    #[serde(skip)]
    self_avatar: Option<Handle>,
    ringing: bool,
    unread: bool,
    mentions: u64,
    dnd: Option<bool>,
    dnd_pending: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
struct CallMember {
    user: String,
    name: String,
    muted: bool,
    speaking: bool,
    avatar_revision: Option<String>,
    #[serde(skip)]
    avatar: Option<Handle>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Control {
    Mute,
    Deafen,
    Dnd,
}

#[derive(Clone)]
pub(super) struct Request {
    operation: Operation,
    answer: async_channel::Sender<StatusCode>,
}

#[derive(Clone)]
enum Operation {
    Control(Control, Option<bool>), // None toggles atomically on the UI thread.
    EndCall(uuid::Uuid),
    PeerMute {
        call: uuid::Uuid,
        user: String,
        muted: bool,
    },
}

impl App {
    pub(super) fn control_snapshot(&self, tray: &tray::Snapshot) -> Snapshot {
        let call = self.call.as_ref().filter(|call| !call.cancel.is_closed());
        let call_members = call.map_or_else(Vec::new, |call| self.control_call_members(call));
        let room = call.and_then(|call| self.live.list.get(&call.room));
        let own_picture = room.and_then(|room| self.own_picture(room));
        let self_name = self.logged_in.then(|| {
            room.and_then(|room| room.me.as_ref()?.name.as_deref())
                .filter(|name| !name.trim().is_empty())
                .or_else(|| (!self.profile.trim().is_empty()).then_some(self.profile.as_str()))
                .unwrap_or_else(|| crate::rooms::short(&self.matrix_id))
                .to_owned()
        });
        let self_avatar = self
            .control_avatar(own_picture)
            .or_else(|| self.control_avatar(self.own_avatar.as_deref()));
        Snapshot {
            muted: self.local_audio.muted || self.local_audio.deafened,
            deafened: self.local_audio.deafened,
            in_call: tray.call.is_some(),
            call_participants: call_members
                .iter()
                .map(|member| member.name.clone())
                .collect(),
            call_id: call.map(|call| call.id.to_string()),
            call_members,
            self_name,
            self_speaking: !self.local_audio.muted
                && !self.local_audio.deafened
                && call.is_some_and(|call| {
                    call.roster
                        .borrow()
                        .get(&self.matrix_id)
                        .is_some_and(|participant| participant.speaking)
                }),
            self_avatar_revision: avatar_revision(self_avatar.as_ref()),
            self_avatar,
            ringing: tray.ringing.is_some(),
            unread: tray.badge != tray::Badge::None,
            mentions: match tray.badge {
                tray::Badge::Mentions(n) => n,
                _ => 0,
            },
            dnd: tray.dnd,
            dnd_pending: self.changing_dnd(),
        }
    }

    fn control_call_members(&self, call: &crate::desktop_call::ActiveCall) -> Vec<CallMember> {
        let room = self.live.list.get(&call.room);
        let audio = call.audio.borrow();
        call.roster
            .borrow()
            .iter()
            .filter(|(user, _)| *user != &self.matrix_id)
            .map(|(user, participant)| {
                let avatar =
                    self.control_avatar(room.and_then(|room| self.member_avatar(room, user)));
                CallMember {
                    user: user.clone(),
                    name: room
                        .map_or_else(|| crate::rooms::short(user), |room| room.display(user))
                        .to_owned(),
                    muted: audio.volume(user) == 0,
                    speaking: participant.speaking,
                    avatar_revision: avatar_revision(avatar.as_ref()),
                    avatar,
                }
            })
            .collect()
    }

    fn control_avatar(&self, mxc: Option<&str>) -> Option<Handle> {
        self.avatars
            .get(mxc)
            .filter(|handle| matches!(handle, Handle::Rgba { .. }))
            .cloned()
    }

    fn control_peer_mute(&mut self, id: uuid::Uuid, user: String, muted: bool) -> StatusCode {
        let Some(call) = self
            .call
            .as_ref()
            .filter(|call| call.id == id && !call.cancel.is_closed())
        else {
            return StatusCode::CONFLICT;
        };
        if user == self.matrix_id || !call.roster.borrow().contains_key(&user) {
            return StatusCode::NOT_FOUND;
        }
        if (call.audio.borrow().volume(&user) == 0) != muted {
            let _ = self.participant(id, user, crate::desktop_call::Peer::Mute(muted));
        }
        StatusCode::NO_CONTENT
    }

    fn control_end_call(&mut self, id: uuid::Uuid) -> StatusCode {
        if !self.call.as_ref().is_some_and(|call| call.id == id) {
            return StatusCode::CONFLICT;
        }
        let _ = self.update(Msg::EndCall);
        StatusCode::NO_CONTENT
    }

    pub(super) fn start_local_control(&mut self) -> Task<Msg> {
        let Ok(profile) = crate::engine::profile_root() else {
            return Task::none();
        };
        let (tx, snapshot) = watch::channel(self.control_snapshot(&self.tray_snapshot()));
        self.control_state = Some(tx);
        let (requests, rx) = async_channel::bounded(32);
        let api = Api { snapshot, requests };
        let server = Task::future(async move {
            if let Err(e) = serve(profile, api).await {
                eprintln!("Local control unavailable: {e}");
            }
        });
        Task::batch([server.discard(), Task::run(rx, Msg::LocalControl)])
    }

    pub(super) fn control_request(&mut self, req: Request) -> Task<Msg> {
        if req.answer.is_closed() {
            return Task::none();
        }
        let result = if self.closing {
            StatusCode::SERVICE_UNAVAILABLE
        } else {
            match req.operation {
                Operation::Control(control, value) => self.apply_control(control, value),
                Operation::EndCall(id) => self.control_end_call(id),
                Operation::PeerMute { call, user, muted } => {
                    self.control_peer_mute(call, user, muted)
                }
            }
        };
        if let Some(tx) = &self.control_state {
            // GET immediately after a successful write must see its result.
            self.publish_control(tx, &self.tray_snapshot());
        }
        let _ = req.answer.try_send(result);
        Task::none()
    }

    pub(super) fn publish_control(&self, tx: &watch::Sender<Snapshot>, tray: &tray::Snapshot) {
        let now = self.control_snapshot(tray);
        tx.send_if_modified(|previous| {
            if *previous == now {
                return false;
            }
            *previous = now;
            true
        });
    }

    fn apply_control(&mut self, control: Control, value: Option<bool>) -> StatusCode {
        match control {
            Control::Mute => {
                if self.local_audio.deafened {
                    if value != Some(true) {
                        return StatusCode::CONFLICT;
                    }
                } else if value != Some(self.local_audio.muted) {
                    self.toggle_mute();
                }
            }
            Control::Deafen => {
                if value != Some(self.local_audio.deafened) {
                    self.toggle_deafen();
                }
            }
            Control::Dnd => {
                let Some(on) = self.tray_snapshot().dnd.filter(|_| !self.changing_dnd()) else {
                    return StatusCode::CONFLICT;
                };
                if value != Some(on) {
                    self.change_dnd(!on);
                    return if self.changing_dnd() {
                        StatusCode::ACCEPTED
                    } else {
                        StatusCode::SERVICE_UNAVAILABLE
                    };
                }
            }
        }
        StatusCode::NO_CONTENT
    }
}

#[derive(Clone)]
struct Api {
    snapshot: watch::Receiver<Snapshot>,
    requests: async_channel::Sender<Request>,
}

async fn serve(profile: PathBuf, api: Api) -> io::Result<()> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let path = profile.join("control-v1.json");
    let file = tempfile::NamedTempFile::new_in(&profile)?;
    serde_json::to_writer(
        &file,
        &serde_json::json!({
            "port": listener.local_addr()?.port(), "token": token,
        }),
    )?;
    file.persist(&path)?;
    let _remove_on_exit = tempfile::TempPath::try_from_path(path)?;
    let routes = Router::new()
        .route("/v1/state", get(state))
        .route("/v1/events", get(events))
        .route("/v1/avatar", get(own_avatar))
        .route("/v1/calls/{call}/end", put(end_call))
        .route("/v1/controls/{control}", put(set))
        .route("/v1/controls/{control}/toggle", post(toggle))
        .route("/v1/calls/{call}/members/{user}/mute", put(peer_mute))
        .route("/v1/calls/{call}/members/{user}/avatar", get(peer_avatar))
        .layer(DefaultBodyLimit::max(1024))
        .layer(middleware::from_fn_with_state(
            format!("Bearer {token}"),
            authenticate,
        ))
        .with_state(api);
    axum::serve(listener, routes).await
}

async fn authenticate(
    State(expected): State<String>,
    req: axum::extract::Request,
    next: Next,
) -> axum::response::Response {
    if req
        .headers()
        .get(header::AUTHORIZATION)
        .map(|h| h.as_bytes())
        != Some(expected.as_bytes())
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(req).await
}

async fn state(State(api): State<Api>) -> Json<Snapshot> {
    Json(api.snapshot.borrow().clone())
}

async fn events(State(api): State<Api>) -> impl IntoResponse {
    let stream = WatchStream::new(api.snapshot)
        .map(|state| sse::Event::default().event("state").json_data(state));
    Sse::new(stream).keep_alive(sse::KeepAlive::default())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetValue {
    value: bool,
}

async fn set(
    State(api): State<Api>,
    Path(control): Path<Control>,
    Json(set): Json<SetValue>,
) -> StatusCode {
    api.submit(Operation::Control(control, Some(set.value)))
        .await
}

async fn toggle(State(api): State<Api>, Path(control): Path<Control>) -> StatusCode {
    api.submit(Operation::Control(control, None)).await
}

async fn end_call(State(api): State<Api>, Path(call): Path<String>) -> StatusCode {
    let Ok(call) = call.parse() else {
        return StatusCode::NOT_FOUND;
    };
    api.submit(Operation::EndCall(call)).await
}

async fn peer_mute(
    State(api): State<Api>,
    Path((call, user)): Path<(String, String)>,
    Json(set): Json<SetValue>,
) -> StatusCode {
    let Ok(call) = call.parse() else {
        return StatusCode::NOT_FOUND;
    };
    api.submit(Operation::PeerMute {
        call,
        user,
        muted: set.value,
    })
    .await
}

async fn peer_avatar(
    State(api): State<Api>,
    Path((call, user)): Path<(String, String)>,
) -> Result<impl IntoResponse, StatusCode> {
    let avatar = {
        let snapshot = api.snapshot.borrow();
        if snapshot.call_id.as_deref() != Some(call.as_str()) {
            return Err(StatusCode::NOT_FOUND);
        }
        snapshot
            .call_members
            .iter()
            .find(|member| member.user == user)
            .and_then(|member| member.avatar.clone())
    };
    avatar_response(avatar)
}

async fn own_avatar(State(api): State<Api>) -> Result<impl IntoResponse, StatusCode> {
    let avatar = api.snapshot.borrow().self_avatar.clone();
    avatar_response(avatar)
}

fn avatar_revision(avatar: Option<&Handle>) -> Option<String> {
    avatar.map(|handle| {
        let mut revision = DefaultHasher::new();
        handle.id().hash(&mut revision);
        revision.finish().to_string()
    })
}

fn avatar_response(avatar: Option<Handle>) -> Result<impl IntoResponse, StatusCode> {
    let Some(Handle::Rgba {
        width,
        height,
        pixels,
        ..
    }) = avatar
    else {
        return Err(StatusCode::NOT_FOUND);
    };
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        png,
    ))
}

impl Api {
    async fn submit(&self, operation: Operation) -> StatusCode {
        let (answer, rx) = async_channel::bounded(1);
        if self
            .requests
            .try_send(Request { operation, answer })
            .is_err()
        {
            return StatusCode::SERVICE_UNAVAILABLE;
        }
        match tokio::time::timeout(Duration::from_secs(3), rx.recv()).await {
            Ok(Ok(status)) => status,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mute_is_shared_with_the_ui_and_setting_it_twice_is_idempotent() {
        let (backend, _rx) = async_channel::bounded(8);
        let mut app = App::new(backend);
        let (tx, snapshot) = watch::channel(app.control_snapshot(&app.tray_snapshot()));
        app.control_state = Some(tx);
        let _ = app.step(Msg::ToggleMic);
        assert!(snapshot.borrow().muted);
        for _ in 0..2 {
            let (answer, rx) = async_channel::bounded(1);
            let _ = app.step(Msg::LocalControl(Request {
                operation: Operation::Control(Control::Mute, Some(false)),
                answer,
            }));
            assert_eq!(rx.try_recv().unwrap(), StatusCode::NO_CONTENT);
            assert!(!snapshot.borrow().muted);
        }
        let _ = app.step(Msg::ToggleDeafen);
        assert!(snapshot.borrow().deafened && snapshot.borrow().muted);
        assert_eq!(app.apply_control(Control::Mute, None), StatusCode::CONFLICT);
        let _ = app.step(Msg::ToggleDeafen);
        assert!(!snapshot.borrow().muted);
    }

    #[test]
    fn local_control_updates_participant_names_when_the_call_roster_changes() {
        use crate::desktop_call::{Participant, Roster};

        let (commands, backend) = async_channel::bounded(8);
        let mut app = App::new(commands);
        app.logged_in = true;
        app.verified = true;
        app.connected = true;
        app.matrix_id = "@me:x".into();
        app.live.list.insert(
            "!lounge".into(),
            crate::rooms::Room {
                name: "Lounge".into(),
                has_metadata: true,
                voice: true,
                encrypted: true,
                members: [("@bo:x".into(), "Bo am PC".into())].into_iter().collect(),
                ..Default::default()
            },
        );
        let (tx, mut snapshot) = watch::channel(app.control_snapshot(&app.tray_snapshot()));
        app.control_state = Some(tx);
        let _ = app.step(Msg::OpenVoice("!lounge".into()));
        let command = backend.try_recv().expect("the call didn't start");
        assert!(matches!(&command, crate::backend::Command::Voice { .. }));
        assert!(snapshot.borrow_and_update().call_participants.is_empty());

        let (roster, participants) = watch::channel(Roster::from([
            ("@me:x".into(), Participant::default()),
            ("@bo:x".into(), Participant::default()),
            ("@sam:x".into(), Participant::default()),
        ]));
        app.call.as_mut().unwrap().roster = participants;
        let _ = app.sync_tray();
        assert!(snapshot.has_changed().unwrap());
        assert_eq!(
            snapshot.borrow_and_update().call_participants,
            ["Bo am PC", "sam"]
        );

        roster.send_modify(|roster| roster.get_mut("@bo:x").unwrap().speaking = true);
        let _ = app.sync_tray();
        assert!(snapshot.has_changed().unwrap());
        assert!(snapshot.borrow_and_update().call_members[0].speaking);
        roster.send_modify(|roster| roster.get_mut("@bo:x").unwrap().speaking = false);
        let _ = app.sync_tray();
        assert!(snapshot.has_changed().unwrap());
        assert!(!snapshot.borrow_and_update().call_members[0].speaking);

        roster.send_modify(|roster| roster.get_mut("@me:x").unwrap().speaking = true);
        let _ = app.sync_tray();
        assert!(snapshot.borrow().self_speaking);
        let _ = app.step(Msg::ToggleMic);
        assert!(!snapshot.borrow().self_speaking);
        let _ = app.step(Msg::ToggleMic);

        let call = app.call.as_ref().unwrap().id;
        app.peer_volume(call, "@bo:x".into(), 60);
        for muted in [true, true, false, false] {
            let (answer, replies) = async_channel::bounded(1);
            let _ = app.step(Msg::LocalControl(Request {
                operation: Operation::PeerMute {
                    call,
                    user: "@bo:x".into(),
                    muted,
                },
                answer,
            }));
            assert_eq!(replies.try_recv().unwrap(), StatusCode::NO_CONTENT);
            assert_eq!(snapshot.borrow().call_members[0].muted, muted);
        }
        assert_eq!(
            app.call.as_ref().unwrap().audio.borrow().volume("@bo:x"),
            60
        );
        assert_eq!(
            app.control_peer_mute(uuid::Uuid::new_v4(), "@bo:x".into(), true),
            StatusCode::CONFLICT
        );

        roster.send_modify(|roster| {
            roster.remove("@bo:x");
        });
        let _ = app.sync_tray();
        assert!(snapshot.has_changed().unwrap());
        assert_eq!(snapshot.borrow_and_update().call_participants, ["sam"]);

        for (id, expected) in [
            (uuid::Uuid::new_v4(), StatusCode::CONFLICT),
            (call, StatusCode::NO_CONTENT),
        ] {
            let (answer, replies) = async_channel::bounded(1);
            let _ = app.step(Msg::LocalControl(Request {
                operation: Operation::EndCall(id),
                answer,
            }));
            assert_eq!(replies.try_recv().unwrap(), expected);
            assert_eq!(app.call.as_ref().unwrap().cancel.is_closed(), id == call);
        }
        assert!(snapshot.borrow().call_id.is_none());
        app.call = None;
        let _ = app.sync_tray();
        let ended = snapshot.borrow();
        assert!(!ended.in_call);
        assert!(ended.call_participants.is_empty());
    }

    #[test]
    fn dnd_reports_acceptance_separately_from_server_confirmation() {
        let (backend, _rx) = async_channel::bounded(8);
        let mut app = App::new(backend);
        assert_eq!(app.apply_control(Control::Dnd, None), StatusCode::CONFLICT);
        let (sdk, _rx) = async_channel::bounded(8);
        app.sdk = Some(sdk);
        app.connected = true;
        app.logged_in = true;
        app.verified = true;
        app.alerts.dnd = Some(false);
        assert_eq!(
            app.apply_control(Control::Dnd, Some(true)),
            StatusCode::ACCEPTED
        );
        let pending = app.control_snapshot(&app.tray_snapshot());
        assert_eq!(pending.dnd, Some(false));
        assert!(pending.dnd_pending);
        assert_eq!(app.apply_control(Control::Dnd, None), StatusCode::CONFLICT);
    }
}
