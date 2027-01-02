//! The few HTTP requests a call makes, in the browser, under `reqwest`'s
//! names. reqwest would follow redirects there, and a call hands its
//! services a token that is meant for nobody else: these refuse to.
use super::rt::time;
use serde::{Serialize, de::DeserializeOwned};
use std::time::Duration;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{RequestInit, RequestRedirect};

#[derive(Clone, Copy, Debug)]
pub(super) struct StatusCode(u16);
impl StatusCode {
    pub(super) fn as_u16(self) -> u16 {
        self.0
    }
}
#[derive(Debug)]
pub(super) enum Error {
    TimedOut,
    Status(StatusCode),
    Failed,
}
impl Error {
    pub(super) fn is_timeout(&self) -> bool {
        matches!(self, Self::TimedOut)
    }
    pub(super) fn status(&self) -> Option<StatusCode> {
        match self {
            Self::Status(code) => Some(*code),
            _ => None,
        }
    }
}

/// How long a request may take unless it says.
const TIMEOUT: Duration = Duration::from_secs(7);

#[derive(Clone)]
pub(super) struct Client;
impl Client {
    pub(super) fn get(&self, url: impl Into<String>) -> RequestBuilder {
        RequestBuilder::new("GET", url.into())
    }
    pub(super) fn post(&self, url: impl Into<String>) -> RequestBuilder {
        RequestBuilder::new("POST", url.into())
    }
}
pub(super) struct RequestBuilder {
    method: &'static str,
    url: String,
    body: Option<String>,
    timeout: Duration,
}
impl RequestBuilder {
    fn new(method: &'static str, url: String) -> Self {
        Self {
            method,
            url,
            body: None,
            timeout: TIMEOUT,
        }
    }
    pub(super) fn json(mut self, body: &impl Serialize) -> Self {
        self.body = serde_json::to_string(body).ok();
        self
    }
    pub(super) fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    pub(super) async fn send(self) -> Result<Response, Error> {
        let init = RequestInit::new();
        init.set_method(self.method);
        init.set_redirect(RequestRedirect::Error);
        if let Some(body) = &self.body {
            init.set_body(&body.as_str().into());
            let headers = js_sys::Object::new();
            let _ =
                js_sys::Reflect::set(&headers, &"Content-Type".into(), &"application/json".into());
            init.set_headers(&headers);
        }
        let window = web_sys::window().ok_or(Error::Failed)?;
        let request = JsFuture::from(window.fetch_with_str_and_init(&self.url, &init));
        let response: JsValue = time::timeout(self.timeout, request)
            .await
            .map_err(|_| Error::TimedOut)?
            .map_err(|_| Error::Failed)?;
        response.dyn_into().map(Response).map_err(|_| Error::Failed)
    }
}
pub(super) struct Response(web_sys::Response);
impl Response {
    pub(super) fn error_for_status(self) -> Result<Self, Error> {
        if self.0.ok() {
            Ok(self)
        } else {
            Err(Error::Status(StatusCode(self.0.status())))
        }
    }
    pub(super) async fn json<T: DeserializeOwned>(self) -> Result<T, Error> {
        let text = self.0.text().map_err(|_| Error::Failed)?;
        let text = time::timeout(TIMEOUT, JsFuture::from(text))
            .await
            .map_err(|_| Error::TimedOut)?
            .map_err(|_| Error::Failed)?;
        serde_json::from_str(&text.as_string().ok_or(Error::Failed)?).map_err(|_| Error::Failed)
    }
}
