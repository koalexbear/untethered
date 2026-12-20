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
use iced::Task;
use serde::{Deserialize, Serialize};
use std::{io, net::Ipv4Addr, path::PathBuf, time::Duration};
use tokio::sync::watch;
use tokio_stream::{StreamExt, wrappers::WatchStream};

#[derive(Clone, PartialEq, Eq, Serialize)]
pub(super) struct Snapshot {
    muted: bool,
    deafened: bool,
    in_call: bool,
    call_participants: Vec<String>,
    ringing: bool,
    unread: bool,
    mentions: u64,
    dnd: Option<bool>,
    dnd_pending: bool,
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
    control: Control,
    value: Option<bool>, // None = toggle on the UI thread, atomically.
    answer: async_channel::Sender<StatusCode>,
}

impl App {
    pub(super) fn control_snapshot(&self, tray: &tray::Snapshot) -> Snapshot {
        Snapshot {
            muted: self.local_audio.muted || self.local_audio.deafened,
            deafened: self.local_audio.deafened,
            in_call: tray.call.is_some(),
            call_participants: self.control_call_participants(),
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

    fn control_call_participants(&self) -> Vec<String> {
        let Some(call) = self.call.as_ref().filter(|call| !call.cancel.is_closed()) else {
            return Vec::new();
        };
        let room = self.live.list.get(&call.room);
        call.roster
            .borrow()
            .keys()
            .filter(|user| *user != &self.matrix_id)
            .map(|user| {
                room.map_or_else(|| crate::rooms::short(user), |room| room.display(user))
                    .to_owned()
            })
            .collect()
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
            self.apply_control(req.control, req.value)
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
        .route("/v1/controls/{control}", put(set))
        .route("/v1/controls/{control}/toggle", post(toggle))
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
    api.submit(control, Some(set.value)).await
}

async fn toggle(State(api): State<Api>, Path(control): Path<Control>) -> StatusCode {
    api.submit(control, None).await
}

impl Api {
    async fn submit(&self, control: Control, value: Option<bool>) -> StatusCode {
        let (answer, rx) = async_channel::bounded(1);
        if self
            .requests
            .try_send(Request {
                control,
                value,
                answer,
            })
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
                control: Control::Mute,
                value: Some(false),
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

        roster.send_modify(|roster| {
            roster.remove("@bo:x");
        });
        let _ = app.sync_tray();
        assert!(snapshot.has_changed().unwrap());
        assert_eq!(snapshot.borrow_and_update().call_participants, ["sam"]);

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
