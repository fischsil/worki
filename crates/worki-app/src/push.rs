//! When a session starts waiting for the user: the `session-waiting` event, which the desktop app
//! shows as a notification, and Web Push to the browsers that turned notifications on (ADR 0022).
//! When it stops waiting, a silent push closes that notification again.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use anyhow::Context as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::Generate;
use serde::Deserialize as _;
use serde_json::{json, Value};
use web_push_native::WebPushBuilder;
use worki_pty::{Activity, SessionInfo, SessionState};

use crate::{err, err_chain, App, AppState, CmdResult, State};

/// The VAPID subject: push services want a way to reach whoever sends.
const CONTACT: &str = "https://github.com/fischsil/worki";

#[derive(Default)]
pub struct Push {
    /// The open request each waiting session was last notified about; `None` for a terminal.
    notified: Mutex<HashMap<String, Option<String>>>,
    key: OnceLock<SigningKey>,
    client: OnceLock<reqwest::Client>,
}

/// What a session's change means for its notification.
#[derive(Debug, PartialEq)]
enum Change {
    Notify,
    /// It stopped waiting on the request it was notified about (`None` for a terminal).
    Close(Option<String>),
    Nothing,
}

impl Push {
    pub fn session_changed(&self, app: &App, info: &SessionInfo) {
        let waiting = info.state == SessionState::Running && info.activity == Activity::Waiting;
        let request = info.request.as_ref().filter(|_| waiting);
        match self.change(&info.id, waiting, request.map(|r| r.id.as_str())) {
            Change::Notify => {}
            Change::Close(request) => {
                let message = json!({ "session": info.id, "close": request }).to_string();
                let app = app.clone();
                crate::runtime::spawn(async move { send_all(&app, message, true).await });
                return;
            }
            Change::Nothing => return,
        }
        let ask = request.filter(|r| !r.questions);
        let body = match (ask, &info.attention) {
            (Some(r), _) => format!("{}: {}", r.tool, r.subject.as_deref().unwrap_or_default()),
            (None, Some(attention)) => attention.clone(),
            (None, None) => {
                let worktree = info.worktree_path.file_name().unwrap_or_default();
                format!("In {}", worktree.to_string_lossy())
            }
        };
        let answerable = ask.is_some_and(|r| {
            crate::risk::quick_allowable(&r.tool, r.subject.as_deref(), &info.worktree_path)
        });
        let message = json!({
            "session": info.id,
            "request": request.map(|r| &r.id),
            "title": format!("{} is waiting", info.title),
            "body": clip(body, 300),
            "answerable": answerable,
        });
        app.emit("session-waiting", &message);
        let app = app.clone();
        crate::runtime::spawn(async move { send_all(&app, message.to_string(), false).await });
    }

    fn change(&self, id: &str, waiting: bool, request: Option<&str>) -> Change {
        let mut notified = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        if !waiting {
            return notified.remove(id).map_or(Change::Nothing, Change::Close);
        }
        let request = request.map(str::to_owned);
        if notified.insert(id.to_owned(), request.clone()) == Some(request) {
            Change::Nothing
        } else {
            Change::Notify
        }
    }

    fn key(&self) -> anyhow::Result<&SigningKey> {
        if let Some(key) = self.key.get() {
            return Ok(key);
        }
        let key = load_key()?;
        Ok(self.key.get_or_init(|| key))
    }

    fn client(&self) -> &reqwest::Client {
        self.client.get_or_init(|| {
            #[allow(deprecated, reason = "ADR 0022 chooses ring")]
            rustls::crypto::ring::default_provider()
                .install_default()
                .ok();
            reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .expect("an HTTP client with only a timeout")
        })
    }

    /// Whether the push service took it; `false` when the subscription is gone for good.
    async fn send(
        &self,
        key: &SigningKey,
        subscription: &Value,
        message: &str,
        urgency: &str,
    ) -> anyhow::Result<bool> {
        let target = WebPushBuilder::deserialize(subscription)?;
        let request = target.build(message)?;
        let (parts, body) = request.into_parts();
        let response = self
            .client()
            .post(parts.uri.to_string())
            .headers(parts.headers)
            .header("Authorization", vapid(key, &parts.uri)?)
            .header("Urgency", urgency)
            .body(body)
            .send()
            .await?;
        match response.status().as_u16() {
            404 | 410 => Ok(false),
            status if status >= 400 => {
                anyhow::bail!("{status}: {}", response.text().await.unwrap_or_default())
            }
            _ => Ok(true),
        }
    }
}

/// Sends `message` to every subscription; a `silent` one, which shows nothing, only to the push
/// services that allow that. Safari drops a subscription after a few, and Firefox limits them.
async fn send_all(app: &App, message: String, silent: bool) {
    let push = app.state::<Push>();
    let projects = app.state::<AppState>().projects.clone();
    let loaded = crate::spawn_traced(move || -> anyhow::Result<_> {
        let subscriptions = projects.push_subscriptions()?;
        if subscriptions.is_empty() {
            return Ok(None);
        }
        Ok(Some((subscriptions, push.key()?)))
    })
    .await;
    let (subscriptions, key) = match loaded {
        Ok(Ok(Some(loaded))) => loaded,
        Ok(Ok(None)) => return,
        Ok(Err(e)) => return tracing::warn!("reading push subscriptions: {e:#}"),
        Err(e) => return tracing::warn!("reading push subscriptions: {e}"),
    };
    let subscriptions: Vec<_> = subscriptions
        .into_iter()
        .filter(|s| !silent || allows_silent(s["endpoint"].as_str().unwrap_or_default()))
        .collect();
    let urgency = if silent { "normal" } else { "high" };
    let sent = futures_util::future::join_all(
        subscriptions
            .iter()
            .map(|subscription| push.send(key, subscription, &message, urgency)),
    )
    .await;
    let mut gone = Vec::new();
    for (subscription, sent) in subscriptions.iter().zip(sent) {
        match sent {
            Ok(true) => {}
            Ok(false) => gone.push(subscription["endpoint"].clone()),
            Err(e) => tracing::warn!("sending a push notification: {e:#}"),
        }
    }
    if !gone.is_empty() {
        let projects = app.state::<AppState>().projects.clone();
        crate::spawn_traced(move || {
            let expired = |s: &Value| gone.contains(&s["endpoint"]);
            if let Err(e) = projects.update_push_subscriptions(|list| list.retain(|s| !expired(s)))
            {
                tracing::warn!("dropping expired push subscriptions: {e:#}");
            }
        });
    }
}

fn allows_silent(endpoint: &str) -> bool {
    let host = endpoint.split('/').nth(2).unwrap_or_default();
    !host.ends_with("push.apple.com") && !host.ends_with("mozilla.com")
}

/// At most `max` bytes of `text`, so a push stays far below the push services' 4 KB.
fn clip(mut text: String, max: usize) -> String {
    if text.len() > max {
        text.truncate(text.floor_char_boundary(max));
        text.push('…');
    }
    text
}

/// The `Authorization` header of RFC 8292: a JWT for the push service's origin, signed with the
/// VAPID key, and the key's public half.
fn vapid(key: &SigningKey, endpoint: &http::Uri) -> anyhow::Result<String> {
    let audience = format!(
        "{}://{}",
        endpoint
            .scheme_str()
            .context("push endpoint without a scheme")?,
        endpoint
            .authority()
            .context("push endpoint without a host")?
    );
    let expires = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs()
        + 12 * 60 * 60;
    let part = |value: Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let unsigned = format!(
        "{}.{}",
        part(json!({ "typ": "JWT", "alg": "ES256" })),
        part(json!({ "aud": audience, "exp": expires, "sub": CONTACT }))
    );
    let signature: Signature = key.sign(unsigned.as_bytes());
    Ok(format!(
        "vapid t={unsigned}.{}, k={}",
        URL_SAFE_NO_PAD.encode(signature.to_bytes()),
        public_key(key)
    ))
}

fn public_key(key: &SigningKey) -> String {
    URL_SAFE_NO_PAD.encode(key.verifying_key().to_sec1_point(false).as_bytes())
}

/// The VAPID key, kept in the data folder: browsers subscribe to its public half.
fn load_key() -> anyhow::Result<SigningKey> {
    let path = worki_core::paths::data_dir().join("push-key");
    let text = crate::ws::private_file(&path, || {
        URL_SAFE_NO_PAD.encode(SigningKey::generate().to_bytes())
    })?;
    let bytes = URL_SAFE_NO_PAD
        .decode(text)
        .context("reading the push key")?;
    SigningKey::from_slice(&bytes).context("reading the push key")
}

/// The key browsers pass to `pushManager.subscribe` as `applicationServerKey`.
#[worki_macros::command]
pub fn push_key(push: State<'_, Push>) -> CmdResult<String> {
    Ok(public_key(push.key().map_err(err_chain)?))
}

#[worki_macros::command]
pub fn subscribe_push(state: State<'_, AppState>, subscription: Value) -> CmdResult<()> {
    WebPushBuilder::deserialize(&subscription).map_err(err)?;
    state
        .projects
        .update_push_subscriptions(|list| {
            if !list.contains(&subscription) {
                list.retain(|s| s["endpoint"] != subscription["endpoint"]);
                list.push(subscription);
            }
        })
        .map_err(err)
}

#[worki_macros::command]
pub fn unsubscribe_push(state: State<'_, AppState>, endpoint: String) -> CmdResult<()> {
    state
        .projects
        .update_push_subscriptions(|list| list.retain(|s| s["endpoint"] != endpoint.as_str()))
        .map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifies_once_for_each_request_and_closes_what_it_notified() {
        let push = Push::default();
        let r1 = || Change::Close(Some("r1".into()));
        assert_eq!(push.change("a", false, None), Change::Nothing);
        assert_eq!(push.change("a", true, Some("r1")), Change::Notify);
        assert_eq!(push.change("a", true, Some("r1")), Change::Nothing);
        assert_eq!(push.change("a", false, None), r1());
        assert_eq!(push.change("a", false, None), Change::Nothing);
        assert_eq!(push.change("a", true, Some("r1")), Change::Notify);
        assert_eq!(push.change("a", true, Some("r2")), Change::Notify);
        assert_eq!(push.change("b", true, None), Change::Notify);
        assert_eq!(push.change("b", false, None), Change::Close(None));
    }

    #[test]
    fn sends_silent_pushes_only_where_they_are_allowed() {
        assert!(allows_silent("https://fcm.googleapis.com/fcm/send/x"));
        assert!(!allows_silent("https://web.push.apple.com/x"));
        assert!(!allows_silent(
            "https://updates.push.services.mozilla.com/wpush/v2/x"
        ));
    }

    #[test]
    fn clips_long_text_on_a_character() {
        assert_eq!(clip("äbc".into(), 3), "äb…");
        assert_eq!(clip("äbc".into(), 1), "…");
        assert_eq!(clip("abc".into(), 3), "abc");
    }

    fn subscription(endpoint: &str) -> Value {
        json!({
            "endpoint": endpoint,
            "expirationTime": null,
            "keys": {
                "p256dh": "BLn9b-VR0ca83knDNZ32dCHGyjJp-1riX9ZTN40MqV8K_LpQmLqxC_DoHvqvFXO_nGdAB4W9dogZb_sM-uV4JbY",
                "auth": "_ordMnz7uTCmrpBTeUV4Bw",
            },
        })
    }

    /// A push service that answers each request with `status` and hands back what it got.
    async fn push_service(status: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/send/abc", listener.local_addr().unwrap());
        let served = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 64 * 1024];
            let read = stream.read(&mut request).await.unwrap();
            let reply = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
            stream.write_all(reply.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&request[..read]).into_owned()
        });
        (url, served)
    }

    #[tokio::test]
    async fn sends_a_signed_encrypted_urgent_push() {
        let (url, served) = push_service("201 Created").await;
        let key = SigningKey::generate();
        let sent = Push::default()
            .send(&key, &subscription(&url), "hi", "high")
            .await;
        assert!(sent.unwrap());
        let request = served.await.unwrap();
        let authorization = request
            .lines()
            .find_map(|l| l.strip_prefix("authorization: vapid t="))
            .unwrap();
        let (token, public) = authorization.split_once(", k=").unwrap();
        assert_eq!(public, public_key(&key));
        let (unsigned, signature) = token.rsplit_once('.').unwrap();
        let signature = Signature::from_slice(&URL_SAFE_NO_PAD.decode(signature).unwrap()).unwrap();
        use p256::ecdsa::signature::Verifier;
        key.verifying_key()
            .verify(unsigned.as_bytes(), &signature)
            .unwrap();
        let claims = unsigned.split('.').nth(1).unwrap();
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
        assert_eq!(
            claims["aud"],
            format!("http://{}", url.split('/').nth(2).unwrap())
        );
        assert_eq!(claims["sub"], CONTACT);
        let request = request.to_lowercase();
        assert!(request.starts_with("post /send/abc "));
        assert!(request.contains("content-encoding: aes128gcm"));
        assert!(request.contains("authorization: vapid t="));
        assert!(request.contains("urgency: high"));
    }

    #[tokio::test]
    #[ignore = "reaches the real push services of Google and Apple"]
    async fn reaches_real_push_services_over_tls() {
        let push = Push::default();
        for host in ["https://fcm.googleapis.com", "https://web.push.apple.com"] {
            let response = push.client().post(host).send().await;
            assert!(response.is_ok(), "{host}: {response:?}");
        }
    }

    #[tokio::test]
    async fn reports_a_subscription_the_push_service_forgot() {
        let (url, _) = push_service("410 Gone").await;
        let key = SigningKey::generate();
        let sent = Push::default()
            .send(&key, &subscription(&url), "hi", "high")
            .await;
        assert!(!sent.unwrap());
    }
}
