//! Sign-in through the system browser: homeserver single sign-on
//! (`m.login.sso`) and OAuth 2.0 with the homeserver's authentication service
//! (MAS, MSC3861). The browser comes back to a one-shot listener on
//! 127.0.0.1 (RFC 8252 loopback redirect), so no URL scheme is registered.
//! Web sign-in returns through a static same-origin callback.
use super::{BrowserMethod, Failure, LoginOptions, session};
use matrix_sdk::{Client, ruma::api::client::session::get_login_types::v3::LoginType};
use matrix_sdk::{
    authentication::oauth::{
        ClientRegistrationData,
        registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType},
    },
    ruma::{api::client::discovery::get_authorization_server_metadata::v1::Prompt, serde::Raw},
    utils::UrlOrQuery,
};
use std::sync::Arc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use url::Url;

/// Opens a sign-in page. Tests replace the system browser.
pub type Opener = Arc<dyn Fn(Url) + Send + Sync>;

/// The project page shown by OAuth 2.0 consent screens.
#[cfg(not(target_arch = "wasm32"))]
const CLIENT_URI: &str = "https://github.com/koalexbear/untethered";
/// How long a browser sign-in may take before it is abandoned.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

/// The user's browser, started without a shell.
#[cfg(target_arch = "wasm32")]
pub fn system() -> Opener {
    Arc::new(|_| {})
}
/// The user's browser, started without a shell.
#[cfg(not(target_arch = "wasm32"))]
pub fn system() -> Opener {
    Arc::new(|url: Url| {
        #[cfg(target_os = "linux")]
        let child = std::process::Command::new("xdg-open")
            .arg(url.as_str())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        #[cfg(windows)]
        let child = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url.as_str()])
            .spawn();
        #[cfg(not(any(target_os = "linux", windows)))]
        let child: std::io::Result<std::process::Child> =
            Err(std::io::ErrorKind::Unsupported.into());
        if let Ok(mut child) = child {
            std::thread::spawn(move || child.wait());
        }
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn open(opener: &Opener, url: Url) -> Result<(), Failure> {
    // Only web pages: never hand a server-chosen file: or app: URL to the OS.
    if !matches!(url.scheme(), "https" | "http") {
        return Err(Failure::Failed);
    }
    opener(url);
    Ok(())
}

pub async fn options(homeserver: &str) -> Result<LoginOptions, Failure> {
    let client = Client::builder()
        .server_name_or_homeserver_url(homeserver)
        .build()
        .await
        .map_err(|_| Failure::Unreachable)?;
    let metadata = client.oauth().server_metadata().await.ok();
    let mut options = LoginOptions {
        homeserver: client.homeserver().to_string(),
        oauth: metadata.is_some(),
        oauth_register: metadata
            .as_ref()
            .is_some_and(|m| m.prompt_values_supported.contains(&Prompt::Create)),
        ..LoginOptions::default()
    };
    let types = client.matrix_auth().get_login_types().await;
    let types = match types {
        Ok(types) => types,
        Err(_) if options.oauth => return Ok(options),
        Err(_) => return Err(Failure::Unreachable),
    };
    for flow in types.flows {
        match flow {
            LoginType::Password(_) => options.password = true,
            LoginType::Sso(sso) => {
                options.sso = true;
                options
                    .providers
                    .extend(sso.identity_providers.into_iter().map(|p| (p.id, p.name)));
            }
            _ => {}
        }
    }
    Ok(options)
}

pub async fn login(
    profile: &session::Profile,
    homeserver: &str,
    method: BrowserMethod,
    opener: Opener,
) -> Result<Client, Failure> {
    let (builder, secret) = session::fresh_store(profile).await?;
    let result = async {
        let client = builder
            .server_name_or_homeserver_url(homeserver)
            .build()
            .await
            .map_err(|_| Failure::Unreachable)?;
        if client.available_sliding_sync_versions().await.is_empty() {
            return Err(Failure::NoSlidingSync);
        }
        let flow = async {
            match method {
                BrowserMethod::Sso { provider } => sso(&client, provider, &opener).await,
                method => oauth(&client, &opener, method == BrowserMethod::OAuthRegister).await,
            }
        };
        super::rt::timeout(PATIENCE, flow)
            .await
            .map_err(|_| Failure::Cancelled)??;
        session::save(profile, &client, &secret).await?;
        Ok(client)
    }
    .await;
    if result.is_err() {
        session::forget(profile).await;
    }
    result
}

#[cfg(not(target_arch = "wasm32"))]
async fn sso(client: &Client, provider: Option<String>, opener: &Opener) -> Result<(), Failure> {
    let (listener, redirect) = listen().await?;
    let url = client
        .matrix_auth()
        .get_sso_login_url(redirect.as_str(), provider.as_deref())
        .await
        .map_err(|_| Failure::Failed)?;
    open(opener, Url::parse(&url).map_err(|_| Failure::Failed)?)?;
    let back = redirected(listener, &redirect).await?;
    finish_sso(client, back.query().unwrap_or_default()).await
}

async fn finish_sso(client: &Client, query: &str) -> Result<(), Failure> {
    let token = url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "loginToken")
        .map(|(_, value)| value.into_owned())
        .ok_or(Failure::Forbidden)?;
    client
        .matrix_auth()
        .login_token(&token)
        .initial_device_display_name("Untethered")
        .await
        .map_err(|e| {
            if e.client_api_error_kind().is_some() {
                Failure::Forbidden
            } else {
                Failure::Unreachable
            }
        })?;
    Ok(())
}

async fn oauth_url(client: &Client, redirect: &Url, register: bool) -> Result<Url, Failure> {
    #[cfg(target_arch = "wasm32")]
    let (application, registered_redirect, client_uri) = (
        ApplicationType::Web,
        redirect.clone(),
        redirect.join("./").map_err(|_| Failure::Failed)?,
    );
    #[cfg(not(target_arch = "wasm32"))]
    let (application, registered_redirect, client_uri) = {
        let mut registered = redirect.clone();
        registered.set_port(None).map_err(|_| Failure::Failed)?;
        (
            ApplicationType::Native,
            registered,
            Url::parse(CLIENT_URI).expect("valid client URI"),
        )
    };
    let mut metadata = ClientMetadata::new(
        application,
        vec![OAuthGrantType::AuthorizationCode {
            redirect_uris: vec![registered_redirect],
        }],
        Localized::new(client_uri, []),
    );
    metadata.client_name = Some(Localized::new("Untethered".to_owned(), []));
    let registration =
        ClientRegistrationData::new(Raw::new(&metadata).map_err(|_| Failure::Failed)?);
    let builder = client
        .oauth()
        .login(redirect.clone(), None, Some(registration), None);
    let builder = if register {
        builder.prompt(vec![Prompt::Create])
    } else {
        builder
    };
    let data = builder.build().await.map_err(|_| Failure::Failed)?;
    Ok(data.url)
}

#[cfg(not(target_arch = "wasm32"))]
async fn oauth(client: &Client, opener: &Opener, register: bool) -> Result<(), Failure> {
    let (listener, redirect) = listen().await?;
    open(opener, oauth_url(client, &redirect, register).await?)?;
    let back = redirected(listener, &redirect).await?;
    client
        .oauth()
        .finish_login(UrlOrQuery::Url(back))
        .await
        .map_err(|_| Failure::Forbidden)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(module = "/web/auth.js")]
extern "C" {
    fn browser_redirect() -> String;
    fn sso_nonce() -> String;
    #[wasm_bindgen::prelude::wasm_bindgen(catch)]
    async fn await_browser_login(
        url: &str,
        state: &str,
    ) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>;
    fn cancel_browser_login(state: &str);
}

#[cfg(target_arch = "wasm32")]
async fn web_redirect(url: Url, state: &str) -> Result<String, Failure> {
    if !matches!(url.scheme(), "https" | "http") {
        return Err(Failure::Failed);
    }
    struct Pending<'a>(&'a str);
    impl Drop for Pending<'_> {
        fn drop(&mut self) {
            cancel_browser_login(self.0);
        }
    }
    let _pending = Pending(state);
    await_browser_login(url.as_str(), state)
        .await
        .map_err(|_| Failure::Cancelled)?
        .as_string()
        .ok_or(Failure::Failed)
}

#[cfg(target_arch = "wasm32")]
async fn sso(client: &Client, provider: Option<String>, _: &Opener) -> Result<(), Failure> {
    let state = sso_nonce();
    let mut redirect = Url::parse(&browser_redirect()).map_err(|_| Failure::Failed)?;
    redirect.query_pairs_mut().append_pair("sso_state", &state);
    let url = client
        .matrix_auth()
        .get_sso_login_url(redirect.as_str(), provider.as_deref())
        .await
        .map_err(|_| Failure::Failed)?;
    let query = web_redirect(Url::parse(&url).map_err(|_| Failure::Failed)?, &state).await?;
    finish_sso(client, &query).await
}

#[cfg(target_arch = "wasm32")]
async fn oauth(client: &Client, _: &Opener, register: bool) -> Result<(), Failure> {
    let redirect = Url::parse(&browser_redirect()).map_err(|_| Failure::Failed)?;
    let mut url = oauth_url(client, &redirect, register).await?;
    let state = url
        .query_pairs()
        .find(|(key, _)| key == "state")
        .map(|(_, value)| value.into_owned())
        .ok_or(Failure::Failed)?;
    if redirect.scheme() == "https" {
        url.query_pairs_mut()
            .append_pair("response_mode", "fragment");
    }
    let query = web_redirect(url, &state).await?;
    client
        .oauth()
        .finish_login(UrlOrQuery::Query(query))
        .await
        .map_err(|_| Failure::Forbidden)
}

#[cfg(not(target_arch = "wasm32"))]
async fn listen() -> Result<(TcpListener, Url), Failure> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| Failure::Failed)?;
    let port = listener.local_addr().map_err(|_| Failure::Failed)?.port();
    let url = Url::parse(&format!("http://127.0.0.1:{port}/")).map_err(|_| Failure::Failed)?;
    Ok((listener, url))
}

/// Wait for the browser to come back to `base` and answer it.
#[cfg(not(target_arch = "wasm32"))]
async fn redirected(listener: TcpListener, base: &Url) -> Result<Url, Failure> {
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|_| Failure::Failed)?;
        let mut request = Vec::new();
        let mut chunk = [0u8; 2048];
        let read = tokio::time::timeout(Duration::from_secs(10), async {
            while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 16 * 1024 {
                let n = stream.read(&mut chunk).await.ok()?;
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..n]);
            }
            Some(())
        })
        .await;
        let target = (read.is_ok())
            .then(|| String::from_utf8_lossy(&request).into_owned())
            .and_then(|text| {
                let line = text.lines().next()?.to_owned();
                let mut parts = line.split_whitespace();
                (parts.next() == Some("GET")).then(|| parts.next().map(str::to_owned))?
            });
        let Some(target) = target.filter(|t| t.starts_with("/?")) else {
            let _ = stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            continue;
        };
        let page = "<!doctype html><meta charset=utf-8><title>Untethered</title>\
            <p>You can close this tab and return to Untethered.</p>";
        let _ = stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                    page.len()
                )
                .as_bytes(),
            )
            .await;
        return base.join(&target).map_err(|_| Failure::Failed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn loopback_listener_returns_the_redirect_and_ignores_other_paths() {
        let (listener, base) = listen().await.unwrap();
        let waiting = base.clone();
        let back = tokio::spawn(async move { redirected(listener, &waiting).await });
        let http = reqwest::Client::new();
        let icon = http.get(format!("{base}favicon.ico")).send().await.unwrap();
        assert_eq!(icon.status(), 404);
        let page = http
            .get(format!("{base}?code=abc&state=xyz"))
            .send()
            .await
            .unwrap();
        assert!(page.text().await.unwrap().contains("return to Untethered"));
        let url = back.await.unwrap().unwrap();
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        assert_eq!(url.query(), Some("code=abc&state=xyz"));
    }

    #[test]
    fn only_web_pages_reach_the_browser() {
        let opened = Arc::new(AtomicUsize::new(0));
        let count = opened.clone();
        let opener: Opener = Arc::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
        });
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "x-scheme-handler:open",
        ] {
            assert!(open(&opener, Url::parse(bad).unwrap()).is_err(), "{bad}");
        }
        assert_eq!(opened.load(Ordering::SeqCst), 0);
        open(&opener, Url::parse("https://example.org/login").unwrap()).unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 1);
    }
}
