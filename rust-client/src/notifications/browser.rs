use crate::Msg;
use iced::Task;
use wasm_bindgen::{closure::Closure, prelude::*};

#[wasm_bindgen(module = "/web/notifications.js")]
extern "C" {
    pub fn permission() -> String;
    #[wasm_bindgen(catch)]
    fn request() -> Result<js_sys::Promise, JsValue>;
    #[wasm_bindgen(catch)]
    pub fn show(
        user: &str,
        room: &str,
        event: &str,
        title: &str,
        body: &str,
        silent: bool,
    ) -> Result<(), JsValue>;
    /// The notice of an incoming call.
    type Ring;
    #[wasm_bindgen(catch)]
    fn ring(user: &str, room: &str, event: &str, title: &str, body: &str) -> Result<Ring, JsValue>;
    #[wasm_bindgen(method)]
    fn close(this: &Ring);
    fn install_alerts(open: JsValue, failed: JsValue);
    pub fn push_available() -> bool;
    pub fn push_enabled(user: &str) -> bool;
    pub fn push_owner() -> Option<String>;
    pub fn pending_push_room(user: &str) -> Option<String>;
    fn pending_push_event(user: &str) -> Option<String>;
    pub fn opened_push_room();
    pub fn forget_push();
    #[wasm_bindgen(catch)]
    async fn configure_push(user: &str, enable: bool, register: &JsValue) -> Result<(), JsValue>;
}
/// Show an incoming call until `closed` says it's over. Its sound is the
/// ring's own (incoming.rs).
pub fn call_notice(
    user: &str,
    offer: &crate::incoming::Offer,
    caller: &str,
    closed: async_channel::Receiver<()>,
) {
    let body = if offer.video {
        "Incoming video call"
    } else {
        "Incoming call"
    };
    if permission() == "granted"
        && let Ok(notice) = ring(user, &offer.room, &offer.event, caller, body)
    {
        wasm_bindgen_futures::spawn_local(async move {
            let _ = closed.recv().await;
            notice.close();
        });
    }
}
pub fn ask() -> Task<Msg> {
    // Initiate the permission request during the button action, not on startup
    // or after awaiting a worker/network response.
    let prompt = request();
    Task::perform(
        async move {
            if let Ok(p) = prompt {
                let _ = wasm_bindgen_futures::JsFuture::from(p).await;
            }
        },
        |()| Msg::BrowserPermissionDone,
    )
}
pub fn listen() -> Task<Msg> {
    let (tx, rx) = async_channel::bounded(4);
    let errors = tx.clone();
    let failed = Closure::<dyn FnMut()>::new(move || {
        let _ = errors.try_send(Msg::DesktopDelivery(false));
    });
    let open =
        Closure::<dyn FnMut(String, String, Option<String>)>::new(move |user, room, event| {
            let _ = tx.try_send(Msg::OpenBrowserAlert(user, room, event));
        });
    install_alerts(open.into_js_value(), failed.into_js_value());
    Task::run(rx, |m| m)
}

impl crate::App {
    // On cold launch the click usually arrives before either the account or
    // its rooms. Keep it until both are ready, and only for its owner.
    pub(crate) fn restore_web_push(
        &mut self,
        account_report: bool,
        was_verified: bool,
    ) -> Option<Task<Msg>> {
        let mut tasks = Vec::new();
        if account_report {
            let owner = push_owner();
            if (was_verified && !self.verified)
                || owner
                    .as_ref()
                    .is_some_and(|u| !self.logged_in || *u != self.matrix_id)
            {
                forget_push();
            } else if self.verified && !was_verified && owner.is_some() {
                tasks.push(self.configure_web_push(
                    self.desktop_notifications()
                        && push_enabled(&self.matrix_id)
                        && push_available()
                        && permission() == "granted",
                ));
            }
        }
        if self.verified
            && let Some(room) = pending_push_room(&self.matrix_id)
            && self.live.list.contains_key(&room)
        {
            let event = pending_push_event(&self.matrix_id);
            tasks.push(self.update(Msg::OpenBrowserAlert(self.matrix_id.clone(), room, event)));
        }
        (!tasks.is_empty()).then(|| Task::batch(tasks))
    }

    pub(crate) fn configure_web_push(&mut self, enable: bool) -> Task<Msg> {
        let user = self.matrix_id.clone();
        self.alerts.push_busy = true;
        self.alerts.push_error = false;
        let (tx, rx) = async_channel::bounded(1);
        let account = user.clone();
        let write = Closure::<dyn Fn(String) -> js_sys::Promise>::new(move |json: String| {
            let (tx, user) = (tx.clone(), account.clone());
            wasm_bindgen_futures::future_to_promise(async move {
                let action = serde_json::from_str(&json).map_err(|_| JsValue::NULL)?;
                let (reply, result) = async_channel::bounded(1);
                tx.send(Msg::RegisterWebPush(user, action, reply))
                    .await
                    .map_err(|_| JsValue::NULL)?;
                match result.recv().await {
                    Ok(true) => Ok(JsValue::UNDEFINED),
                    _ => Err(JsValue::NULL),
                }
            })
        });
        Task::batch([
            Task::run(rx, |m| m),
            Task::perform(
                async move {
                    let ok = configure_push(&user, enable, write.as_ref()).await.is_ok();
                    (user, ok)
                },
                |(user, ok)| Msg::WebPushDone(user, ok),
            ),
        ])
    }
}
