//! What `js/livekit.js` and the browser library's own objects offer.
use wasm_bindgen::prelude::*;
use web_sys::MediaStreamTrack;

#[wasm_bindgen(module = "/js/livekit.js")]
extern "C" {
    pub type Keys;
    #[wasm_bindgen(constructor)]
    pub fn new(ratchet_window: i32, ring: i32) -> Keys;
    #[wasm_bindgen(method)]
    pub fn set(this: &Keys, identity: &str, index: i32, bytes: &[u8]);
    #[wasm_bindgen(method)]
    pub fn select(this: &Keys, identity: &str, index: i32) -> bool;
    #[wasm_bindgen(method)]
    pub fn selected(this: &Keys, identity: &str) -> i32;

    #[derive(Clone)]
    pub type Link;
    #[wasm_bindgen(method, getter)]
    pub fn room(this: &Link) -> Room;
    #[wasm_bindgen(method)]
    pub fn encrypted(this: &Link) -> bool;
    #[wasm_bindgen(method)]
    pub fn encrypts_data(this: &Link) -> bool;
    #[wasm_bindgen(method)]
    pub fn hush(this: &Link);
    #[wasm_bindgen(method, catch)]
    pub async fn close(this: &Link) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub async fn publish(
        this: &Link,
        media: &MediaStreamTrack,
        kind: &str,
        muted: bool,
        options: &JsValue,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub async fn unpublish(this: &Link, sid: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub async fn send(
        this: &Link,
        payload: js_sys::Uint8Array,
        reliable: bool,
        topic: Option<String>,
        to: Vec<String>,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub async fn stats(this: &Link) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch)]
    pub async fn load() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    pub async fn connect(
        url: &str,
        token: &str,
        keys: &Keys,
        auto_subscribe: bool,
        dynacast: bool,
        pending: &js_sys::Object,
        tell: &js_sys::Function,
    ) -> Result<JsValue, JsValue>;
    pub fn give_up(pending: &js_sys::Object);
    pub fn publications(participant: &Participant) -> Vec<Publication>;
    pub fn others(link: &Link) -> Vec<Participant>;
    pub fn why_left(participant: &Participant) -> i32;
    pub fn mute(publication: &Publication, muted: bool);
    #[wasm_bindgen(catch)]
    pub async fn replace(
        publication: &Publication,
        media: &MediaStreamTrack,
    ) -> Result<JsValue, JsValue>;
}

// The library's objects, read as they are at each call.
#[wasm_bindgen]
extern "C" {
    pub type Room;
    #[wasm_bindgen(method, getter)]
    pub fn state(this: &Room) -> String;
    #[wasm_bindgen(method, getter, js_name = localParticipant)]
    pub fn local(this: &Room) -> Participant;

    #[derive(Clone)]
    pub type Participant;
    #[wasm_bindgen(method, getter)]
    pub fn identity(this: &Participant) -> String;
    #[wasm_bindgen(method, getter, js_name = isSpeaking)]
    pub fn speaking(this: &Participant) -> bool;

    #[derive(Clone)]
    pub type Publication;
    #[wasm_bindgen(method, getter, js_name = trackSid)]
    pub fn sid(this: &Publication) -> String;
    #[wasm_bindgen(method, getter)]
    pub fn source(this: &Publication) -> String;
    #[wasm_bindgen(method, getter)]
    pub fn kind(this: &Publication) -> String;
    #[wasm_bindgen(method, getter, js_name = isEncrypted)]
    pub fn encrypted(this: &Publication) -> bool;
    #[wasm_bindgen(method, getter, js_name = isMuted)]
    pub fn muted(this: &Publication) -> bool;
    #[wasm_bindgen(method, getter)]
    pub fn track(this: &Publication) -> Option<Track>;
    #[wasm_bindgen(method, getter)]
    pub fn simulcasted(this: &Publication) -> Option<bool>;
    #[wasm_bindgen(method, getter)]
    pub fn dimensions(this: &Publication) -> Option<Size>;
    // Someone else's only.
    #[wasm_bindgen(method, getter, js_name = isDesired)]
    pub fn desired(this: &Publication) -> bool;
    #[wasm_bindgen(method, getter, js_name = isSubscribed)]
    pub fn subscribed(this: &Publication) -> bool;
    #[wasm_bindgen(method, getter, js_name = isEnabled)]
    pub fn enabled(this: &Publication) -> bool;
    #[wasm_bindgen(method, js_name = setSubscribed)]
    pub fn set_subscribed(this: &Publication, on: bool);
    #[wasm_bindgen(method, js_name = setEnabled)]
    pub fn set_enabled(this: &Publication, on: bool);
    #[wasm_bindgen(method, js_name = setVideoDimensions)]
    pub fn set_dimensions(this: &Publication, size: &Size);

    #[derive(Clone)]
    pub type Track;
    #[wasm_bindgen(method, getter, js_name = mediaStreamTrack)]
    pub fn media(this: &Track) -> MediaStreamTrack;

    #[derive(Clone)]
    #[wasm_bindgen(extends = js_sys::Object)]
    pub type Size;
    #[wasm_bindgen(method, getter)]
    pub fn width(this: &Size) -> u32;
    #[wasm_bindgen(method, getter)]
    pub fn height(this: &Size) -> u32;
}

/// A plain object with these fields.
pub fn object(fields: &[(&str, JsValue)]) -> js_sys::Object {
    let object = js_sys::Object::new();
    for (name, value) in fields {
        // Setting a field of a plain object can't fail.
        let _ = js_sys::Reflect::set(&object, &(*name).into(), value);
    }
    object
}
