//! Web Push to the browsers that turned notifications on (ADR 0022): a session that starts
//! waiting for the user notifies them, as the desktop app's own notification does.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, OnceLock};

use anyhow::Context as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::Generate;
use serde_json::{json, Value};
use web_push_native::WebPushBuilder;
use worki_pty::{Activity, SessionInfo, SessionState};

use crate::{err, err_chain, App, AppState, CmdResult, State};

/// The VAPID subject: push services want a way to reach whoever sends.
const CONTACT: &str = "https://github.com/fischsil/worki";

#[derive(Default)]
pub struct Push {
    waiting: Mutex<HashSet<String>>,
    subscriptions: Mutex<()>,
    key: OnceLock<SigningKey>,
    client: OnceLock<reqwest::Client>,
}

impl Push {
    pub fn session_changed(&self, app: &App, info: &SessionInfo) {
        let waiting = info.state == SessionState::Running && info.activity == Activity::Waiting;
        if !self.starts_waiting(&info.id, waiting) {
            return;
        }
        let worktree = info
            .worktree_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let message = json!({
            "title": format!("{} is waiting", info.title),
            "body": info.attention.clone().unwrap_or_else(|| format!("In {worktree}")),
            "session": info.id,
        });
        let app = app.clone();
        crate::runtime::spawn(async move { send_all(&app, message.to_string()).await });
    }

    fn starts_waiting(&self, id: &str, waiting: bool) -> bool {
        let mut set = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        if waiting {
            set.insert(id.to_owned())
        } else {
            set.remove(id);
            false
        }
    }

    fn key(&self) -> anyhow::Result<&SigningKey> {
        if let Some(key) = self.key.get() {
            return Ok(key);
        }
        let key = load_key()?;
        Ok(self.key.get_or_init(|| key))
    }

    fn client(&self) -> anyhow::Result<&reqwest::Client> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }
        rustls::crypto::ring::default_provider()
            .install_default()
            .ok();
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(self.client.get_or_init(|| client))
    }

    fn edit_subscriptions(&self) -> MutexGuard<'_, ()> {
        self.subscriptions.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the push service took it; `false` when the subscription is gone for good.
    async fn send(
        &self,
        key: &SigningKey,
        subscription: &Value,
        message: &str,
    ) -> anyhow::Result<bool> {
        let target: WebPushBuilder = serde_json::from_value(subscription.clone())?;
        let request = target.build(message)?;
        let (parts, body) = request.into_parts();
        let response = self
            .client()?
            .post(parts.uri.to_string())
            .headers(parts.headers)
            .header("Authorization", vapid(key, &parts.uri)?)
            .header("Urgency", "high")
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

async fn send_all(app: &App, message: String) {
    let push = app.state::<Push>();
    let projects = app.state::<AppState>().projects.clone();
    let subscriptions = match crate::spawn_traced(move || projects.push_subscriptions()).await {
        Ok(Ok(subscriptions)) => subscriptions,
        Ok(Err(e)) => return tracing::warn!("reading push subscriptions: {e:#}"),
        Err(e) => return tracing::warn!("reading push subscriptions: {e}"),
    };
    if subscriptions.is_empty() {
        return;
    }
    let key = match push.key() {
        Ok(key) => key,
        Err(e) => return tracing::warn!("reading the push key: {e:#}"),
    };
    let sent = futures_util::future::join_all(
        subscriptions
            .iter()
            .map(|subscription| push.send(key, subscription, &message)),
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
        let app = app.clone();
        crate::spawn_traced(move || {
            if let Err(e) =
                update_subscriptions(&app, |list| list.retain(|s| !gone.contains(&s["endpoint"])))
            {
                tracing::warn!("dropping expired push subscriptions: {e:#}");
            }
        });
    }
}

fn update_subscriptions(app: &App, change: impl FnOnce(&mut Vec<Value>)) -> anyhow::Result<()> {
    let _editing = app.state::<Push>().edit_subscriptions();
    let projects = &app.state::<AppState>().projects;
    let mut list = projects.push_subscriptions()?;
    change(&mut list);
    Ok(projects.set_push_subscriptions(&list)?)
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
    use std::io::Write;
    let path = worki_core::paths::data_dir().join("push-key");
    if let Ok(text) = std::fs::read_to_string(&path) {
        let bytes = URL_SAFE_NO_PAD
            .decode(text.trim())
            .context("reading the push key")?;
        return SigningKey::from_slice(&bytes).context("reading the push key");
    }
    let key = SigningKey::generate();
    let mut file = std::fs::File::create_new(&path)?;
    worki_isolation::os::set_mode(&path, worki_isolation::os::Mode::Private)?;
    file.write_all(URL_SAFE_NO_PAD.encode(key.to_bytes()).as_bytes())?;
    Ok(key)
}

/// The key browsers pass to `pushManager.subscribe` as `applicationServerKey`.
#[worki_macros::command]
pub fn push_key(push: State<'_, Push>) -> CmdResult<String> {
    Ok(public_key(push.key().map_err(err_chain)?))
}

#[worki_macros::command]
pub fn subscribe_push(state: State<'_, AppState>, subscription: Value) -> CmdResult<()> {
    serde_json::from_value::<WebPushBuilder>(subscription.clone()).map_err(err)?;
    let endpoint = subscription["endpoint"].clone();
    update_subscriptions(&state.app, |list| {
        list.retain(|s| s["endpoint"] != endpoint);
        list.push(subscription);
    })
    .map_err(err_chain)
}

#[worki_macros::command]
pub fn unsubscribe_push(state: State<'_, AppState>, endpoint: String) -> CmdResult<()> {
    update_subscriptions(&state.app, |list| {
        list.retain(|s| s["endpoint"] != endpoint.as_str())
    })
    .map_err(err_chain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifies_once_each_time_a_session_starts_waiting() {
        let push = Push::default();
        assert!(push.starts_waiting("a", true));
        assert!(!push.starts_waiting("a", true));
        assert!(!push.starts_waiting("a", false));
        assert!(push.starts_waiting("a", true));
        assert!(push.starts_waiting("b", true));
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
        let sent = Push::default().send(&key, &subscription(&url), "hi").await;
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
            let response = push.client().unwrap().post(host).send().await;
            assert!(response.is_ok(), "{host}: {response:?}");
        }
    }

    #[tokio::test]
    async fn reports_a_subscription_the_push_service_forgot() {
        let (url, _) = push_service("410 Gone").await;
        let key = SigningKey::generate();
        let sent = Push::default().send(&key, &subscription(&url), "hi").await;
        assert!(!sent.unwrap());
    }
}
