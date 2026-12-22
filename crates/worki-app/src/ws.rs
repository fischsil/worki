use std::borrow::Cow;
use std::future::Future;
use std::marker::PhantomData;
use std::net::SocketAddr;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc, Notify};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};

const QUEUE: usize = 4096;

pub type Reply = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;
pub type Dispatch = Arc<dyn Fn(Conn, &str, Value) -> Reply + Send + Sync>;

/// What a connection sends. A full queue closes the connection, so a slow client never blocks
/// the session output that feeds it; the UI reloads and attaches again.
#[derive(Clone)]
pub struct Conn {
    outbox: mpsc::Sender<Utf8Bytes>,
    overflow: Arc<Notify>,
}

impl Conn {
    fn send(&self, frame: Value) -> bool {
        match self.outbox.try_send(frame.to_string().into()) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.overflow.notify_one();
                false
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    }
}

/// Messages for one call, in place of Tauri's `Channel`.
pub struct Stream<T> {
    inner: Arc<StreamId>,
    _data: PhantomData<fn(T)>,
}

struct StreamId {
    conn: Conn,
    id: u64,
}

impl Drop for StreamId {
    fn drop(&mut self) {
        self.conn.send(json!({ "stream": self.id, "end": true }));
    }
}

impl<T> Clone for Stream<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            _data: PhantomData,
        }
    }
}

impl<T> Stream<T> {
    pub fn from_arg(conn: &Conn, arg: Option<Value>) -> Result<Self, String> {
        let id = arg
            .and_then(|id| id.as_u64())
            .ok_or("expected a stream id")?;
        Ok(Self {
            inner: Arc::new(StreamId {
                conn: conn.clone(),
                id,
            }),
            _data: PhantomData,
        })
    }

    /// False once the connection is gone.
    pub fn send_bytes(&self, bytes: &[u8]) -> bool {
        let bytes = base64::engine::general_purpose::STANDARD.encode(bytes);
        self.inner
            .conn
            .send(json!({ "stream": self.inner.id, "bytes": bytes }))
    }
}

impl<T: Serialize> Stream<T> {
    /// False once the connection is gone.
    pub fn send(&self, data: T) -> bool {
        self.inner
            .conn
            .send(json!({ "stream": self.inner.id, "data": data }))
    }
}

#[derive(Clone)]
pub struct Events(broadcast::Sender<Utf8Bytes>);

impl Default for Events {
    fn default() -> Self {
        Self(broadcast::channel(QUEUE).0)
    }
}

impl Events {
    pub fn emit(&self, event: &str, payload: impl Serialize) {
        let frame = json!({ "event": event, "payload": payload }).to_string();
        self.0.send(frame.into()).ok();
    }
}

/// Who may open the socket, by the page's `Origin`.
pub enum Origins {
    /// The desktop window's own origins.
    Only(Vec<String>),
    /// Pages this server served itself, whatever host and port the browser reached it by.
    Same,
}

struct Settings {
    token: String,
    commands: Vec<&'static str>,
    origins: Origins,
    ui: Option<UiFiles>,
    clients: Option<Clients>,
}

/// A client signed in to a server that counts them.
#[derive(Clone)]
pub struct Client {
    id: u64,
    /// Where it connects from: behind a proxy such as `tailscale serve`, the proxy.
    pub address: String,
}

/// The clients signed in now; `on_change` runs after each change.
#[derive(Clone)]
pub struct Clients {
    list: Arc<Mutex<Vec<Client>>>,
    on_change: Arc<dyn Fn() + Send + Sync>,
}

impl Clients {
    pub fn new(on_change: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            list: Arc::default(),
            on_change: Arc::new(on_change),
        }
    }

    pub fn list(&self) -> Vec<Client> {
        self.list.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn change(&self, f: impl FnOnce(&mut Vec<Client>)) {
        f(&mut self.list.lock().unwrap_or_else(|e| e.into_inner()));
        (self.on_change)();
    }

    fn join(&self, address: SocketAddr) -> Signout {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let client = Client {
            id,
            address: address.ip().to_string(),
        };
        self.change(|list| list.push(client));
        Signout {
            clients: self.clone(),
            id,
        }
    }
}

/// Takes its client off the list when the connection ends.
struct Signout {
    clients: Clients,
    id: u64,
}

impl Drop for Signout {
    fn drop(&mut self) {
        let id = self.id;
        self.clients.change(|list| list.retain(|c| c.id != id));
    }
}

/// A file of the built UI by its path, such as `assets/index.js`.
pub type UiFiles = Arc<dyn Fn(&str) -> Option<Cow<'static, [u8]>> + Send + Sync>;

/// A dev build listens on its own port, so it runs next to the installed app.
pub const BROWSER_PORT: u16 = if cfg!(debug_assertions) { 7341 } else { 7340 };

/// Where browsers reach worki: `worki-server`'s default, and the desktop app's browser access.
pub const BROWSER_ADDRESS: &str = if cfg!(debug_assertions) {
    "127.0.0.1:7341"
} else {
    "127.0.0.1:7340"
};

/// The desktop app's browser access when other computers may connect too.
pub const BROWSER_REMOTE_ADDRESS: &str = if cfg!(debug_assertions) {
    "0.0.0.0:7341"
} else {
    "0.0.0.0:7340"
};

fn browser_token_path() -> std::path::PathBuf {
    worki_core::paths::data_dir().join("server-token")
}

/// Drops the sign-in token, so the next server start makes a new one and old links stop working.
pub fn forget_browser_token() -> std::io::Result<()> {
    match std::fs::remove_file(browser_token_path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The token browsers sign in with, kept in the data folder so links keep working.
pub fn browser_token() -> anyhow::Result<String> {
    private_file(&browser_token_path(), new_token)
}

/// A secret kept in a file only the user can read; `make` gives it the first time.
pub(crate) fn private_file(path: &Path, make: impl FnOnce() -> String) -> anyhow::Result<String> {
    use std::io::Write;
    if let Ok(text) = std::fs::read_to_string(path) {
        return Ok(text.trim().to_owned());
    }
    let text = make();
    let mut file = std::fs::File::create_new(path)?;
    worki_isolation::os::set_mode(path, worki_isolation::os::Mode::Private)?;
    file.write_all(text.as_bytes())?;
    Ok(text)
}

/// The link that signs a browser in. A listener on every interface gets a link to this computer.
pub fn browser_link(address: &str, token: &str) -> String {
    let address = match address.parse::<std::net::SocketAddr>() {
        Ok(a) if a.ip().is_unspecified() => format!("127.0.0.1:{}", a.port()),
        _ => address.to_owned(),
    };
    format!("http://{address}/#token={token}")
}

pub struct Server {
    listener: std::net::TcpListener,
    settings: Settings,
}

pub fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

impl Server {
    /// `commands` are the names `dispatch` answers; each client gets them when it signs in.
    pub fn bind(
        address: &str,
        origins: Origins,
        token: String,
        commands: Vec<&'static str>,
    ) -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            settings: Settings {
                token,
                commands,
                origins,
                ui: None,
                clients: None,
            },
        })
    }

    /// Also serves the built UI to plain HTTP requests.
    pub fn serving(mut self, files: UiFiles) -> Self {
        self.settings.ui = Some(files);
        self
    }

    pub fn counting(mut self, clients: Option<Clients>) -> Self {
        self.settings.clients = clients;
        self
    }

    pub fn port(&self) -> std::io::Result<u16> {
        Ok(self.listener.local_addr()?.port())
    }

    pub fn init_script(&self) -> std::io::Result<String> {
        Ok(format!(
            r#"window.__WORKI_WS__ = {{ url: "ws://127.0.0.1:{}/ws", token: "{}" }};"#,
            self.port()?,
            self.settings.token
        ))
    }

    pub async fn serve(self, dispatch: Dispatch, events: Events) {
        let listener = match TcpListener::from_std(self.listener) {
            Ok(listener) => listener,
            Err(e) => return tracing::error!("websocket server: {e}"),
        };
        let settings = Arc::new(self.settings);
        // Dropping `serve` closes its connections too, which turning browser access off relies on.
        let mut connections = tokio::task::JoinSet::new();
        while let Ok((stream, peer)) = listener.accept().await {
            while connections.try_join_next().is_some() {}
            let (dispatch, events, settings) = (dispatch.clone(), events.clone(), settings.clone());
            connections.spawn(async move {
                if let Err(e) = accept(stream, peer, &dispatch, &events, &settings).await {
                    tracing::warn!("websocket connection: {e}");
                }
            });
        }
    }
}

async fn accept(
    stream: TcpStream,
    peer: SocketAddr,
    dispatch: &Dispatch,
    events: &Events,
    settings: &Settings,
) -> anyhow::Result<()> {
    if let Some(ui) = &settings.ui {
        if !asks_for_socket(&stream).await? {
            return Ok(serve_file(stream, ui).await?);
        }
    }
    connection(stream, peer, dispatch, events, settings).await
}

async fn asks_for_socket(stream: &TcpStream) -> std::io::Result<bool> {
    let mut start = [0; 512];
    for _ in 0..200 {
        let read = stream.peek(&mut start).await?;
        if let Some(end) = start[..read].iter().position(|&b| b == b'\n') {
            let line = String::from_utf8_lossy(&start[..end]);
            let path = line.split(' ').nth(1).unwrap_or_default();
            return Ok(path == "/ws" || path.starts_with("/ws?"));
        }
        if read == 0 || read == start.len() {
            return Ok(false);
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    Ok(false)
}

async fn serve_file(mut stream: TcpStream, ui: &UiFiles) -> std::io::Result<()> {
    let mut head = Vec::new();
    let mut chunk = [0; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = stream.read(&mut chunk).await?;
        if read == 0 || head.len() > 64 * 1024 {
            return Ok(());
        }
        head.extend_from_slice(&chunk[..read]);
    }
    let head = String::from_utf8_lossy(&head);
    let path = head.split(' ').nth(1).unwrap_or("/");
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let (status, mime, body) = match file(ui, path) {
        Some((mime, body)) => ("200 OK", mime, body),
        None => (
            "404 Not Found",
            "text/plain",
            Cow::Borrowed(&b"Not found"[..]),
        ),
    };
    let cache = if path.starts_with("/assets/") {
        "max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: {cache}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.shutdown().await
}

/// A file of the built UI; paths without an extension get `index.html`, as the UI routes itself.
fn file(ui: &UiFiles, path: &str) -> Option<(&'static str, Cow<'static, [u8]>)> {
    let relative = path.trim_start_matches('/');
    if relative.split(['/', '\\']).any(|part| part == "..") {
        return None;
    }
    let (name, body) = match ui(relative) {
        Some(body) if !relative.is_empty() => (relative, body),
        _ if Path::new(relative).extension().is_none() => ("index.html", ui("index.html")?),
        _ => return None,
    };
    let mime = match Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    };
    Some((mime, body))
}

async fn connection(
    stream: TcpStream,
    peer: SocketAddr,
    dispatch: &Dispatch,
    events: &Events,
    settings: &Settings,
) -> anyhow::Result<()> {
    // tungstenite's handshake callback fixes this error type.
    #[allow(clippy::result_large_err)]
    let check_origin = |req: &Request, res: Response| -> Result<Response, ErrorResponse> {
        let header = |name| req.headers().get(name).and_then(|v| v.to_str().ok());
        let allowed = match (header("origin"), &settings.origins) {
            (Some(origin), Origins::Only(allowed)) => allowed.iter().any(|a| a == origin),
            (Some(origin), Origins::Same) => header("host").is_some_and(|host| {
                origin == format!("http://{host}") || origin == format!("https://{host}")
            }),
            (None, _) => false,
        };
        if allowed {
            Ok(res)
        } else {
            let mut refused = ErrorResponse::new(None);
            *refused.status_mut() = StatusCode::FORBIDDEN;
            Err(refused)
        }
    };
    let ws = tokio_tungstenite::accept_hdr_async(stream, check_origin).await?;
    let (mut sink, mut source) = ws.split();

    let signed_in = match source.next().await {
        Some(Ok(Message::Text(first))) => serde_json::from_str::<Value>(&first)
            .ok()
            .is_some_and(|v| v["token"] == settings.token.as_str()),
        _ => false,
    };
    if !signed_in {
        let refused = CloseFrame {
            code: CloseCode::Library(4401),
            reason: "wrong token".into(),
        };
        sink.send(Message::Close(Some(refused))).await.ok();
        anyhow::bail!("refused: wrong or missing token");
    }
    let hello = json!({ "commands": settings.commands }).to_string();
    sink.send(Message::Text(hello.into())).await?;
    let _signout = settings.clients.as_ref().map(|c| c.join(peer));

    let (outbox, mut queued) = mpsc::channel::<Utf8Bytes>(QUEUE);
    let conn = Conn {
        outbox,
        overflow: Arc::new(Notify::new()),
    };
    let writer = tokio::spawn(async move {
        while let Some(frame) = queued.recv().await {
            if sink.send(Message::Text(frame)).await.is_err() {
                break;
            }
        }
    });
    let mut broadcast = events.0.subscribe();

    let result = loop {
        tokio::select! {
            message = source.next() => {
                let Some(message) = message else { break Ok(()) };
                let Message::Text(text) = message? else { continue };
                call(dispatch, &conn, serde_json::from_str(&text)?);
            }
            event = broadcast.recv() => match event {
                Ok(frame) => {
                    if conn.outbox.try_send(frame).is_err() {
                        break Err(anyhow::anyhow!("closed: too far behind"));
                    }
                }
                Err(e) => break Err(anyhow::anyhow!("closed: events {e}")),
            },
            () = conn.overflow.notified() => break Err(anyhow::anyhow!("closed: too far behind")),
        }
    };
    writer.abort();
    result
}

fn call(dispatch: &Dispatch, conn: &Conn, mut call: Value) {
    let cmd = call["cmd"].as_str().unwrap_or_default().to_owned();
    tracing::debug!("websocket call {cmd}");
    let reply = dispatch(conn.clone(), &cmd, call["args"].take());
    let conn = conn.clone();
    tokio::spawn(async move {
        let frame = match reply.await {
            Ok(ok) => json!({ "id": call["id"], "ok": ok }),
            Err(err) => json!({ "id": call["id"], "err": err }),
        };
        conn.send(frame);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    #[test]
    fn browser_addresses_use_the_browser_port() {
        for address in [BROWSER_ADDRESS, BROWSER_REMOTE_ADDRESS] {
            assert!(address.ends_with(&format!(":{BROWSER_PORT}")), "{address}");
        }
    }

    async fn start() -> (String, String, Events) {
        let token = new_token();
        let origins = Origins::Only(vec!["tauri://localhost".into()]);
        let server = Server::bind("127.0.0.1:0", origins, token.clone(), vec!["echo"]).unwrap();
        let port = server.port().unwrap().to_string();
        let events = Events::default();
        let dispatch: Dispatch = Arc::new(|conn, cmd, args| {
            let cmd = cmd.to_owned();
            Box::pin(async move {
                match cmd.as_str() {
                    "echo" => Ok(args),
                    "stream" => {
                        let stream = Stream::<()>::from_arg(&conn, Some(args["on"].clone()))?;
                        stream.send_bytes(b"hi");
                        Ok(Value::Null)
                    }
                    _ => Err("nope".into()),
                }
            })
        });
        tokio::spawn(server.serve(dispatch, events.clone()));
        (format!("ws://127.0.0.1:{port}/ws"), token, events)
    }

    type Client = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    async fn connect(url: &str, token: &str) -> Client {
        let mut req = url.into_client_request().unwrap();
        req.headers_mut()
            .insert("origin", "tauri://localhost".parse().unwrap());
        let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        ws.send(Message::text(json!({ "token": token }).to_string()))
            .await
            .unwrap();
        ws
    }

    async fn next(ws: &mut Client) -> Value {
        let Some(Ok(Message::Text(text))) = ws.next().await else {
            panic!("closed")
        };
        serde_json::from_str(&text).unwrap()
    }

    #[tokio::test]
    async fn answers_calls_streams_and_events() {
        let (url, token, events) = start().await;
        let mut ws = connect(&url, &token).await;
        let send = |frame: Value| Message::text(frame.to_string());
        assert_eq!(next(&mut ws).await, json!({ "commands": ["echo"] }));

        ws.send(send(json!({ "id": 1, "cmd": "echo", "args": { "a": 1 } })))
            .await
            .unwrap();
        assert_eq!(next(&mut ws).await, json!({ "id": 1, "ok": { "a": 1 } }));

        ws.send(send(json!({ "id": 2, "cmd": "other" })))
            .await
            .unwrap();
        assert_eq!(next(&mut ws).await, json!({ "id": 2, "err": "nope" }));

        ws.send(send(
            json!({ "id": 3, "cmd": "stream", "args": { "on": 7 } }),
        ))
        .await
        .unwrap();
        assert_eq!(next(&mut ws).await, json!({ "stream": 7, "bytes": "aGk=" }));
        assert_eq!(next(&mut ws).await, json!({ "stream": 7, "end": true }));
        assert_eq!(next(&mut ws).await, json!({ "id": 3, "ok": null }));

        events.emit("open-settings", ());
        assert_eq!(
            next(&mut ws).await,
            json!({ "event": "open-settings", "payload": null })
        );
    }

    #[tokio::test]
    async fn counts_signed_in_clients_until_they_leave() {
        let token = new_token();
        let origins = Origins::Only(vec!["tauri://localhost".into()]);
        let changes = Arc::new(AtomicU64::new(0));
        let clients = {
            let changes = changes.clone();
            Clients::new(move || {
                changes.fetch_add(1, Ordering::Relaxed);
            })
        };
        let server = Server::bind("127.0.0.1:0", origins, token.clone(), vec![])
            .unwrap()
            .counting(Some(clients.clone()));
        let url = format!("ws://127.0.0.1:{}/ws", server.port().unwrap());
        let dispatch: Dispatch = Arc::new(|_, _, _| Box::pin(async { Ok(Value::Null) }));
        tokio::spawn(server.serve(dispatch, Events::default()));

        let mut ws = connect(&url, &token).await;
        next(&mut ws).await;
        let list = clients.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].address, "127.0.0.1");

        ws.close(None).await.unwrap();
        for _ in 0..100 {
            if clients.list().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(clients.list().is_empty());
        assert_eq!(changes.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn refuses_a_wrong_token() {
        let (url, _, _) = start().await;
        let mut ws = connect(&url, "wrong").await;
        assert!(!matches!(ws.next().await, Some(Ok(Message::Text(_)))));
    }

    #[test]
    fn serves_the_manifest_as_a_web_app_manifest() {
        let ui: UiFiles = Arc::new(|_| Some(Cow::Borrowed(&b"{}"[..])));
        assert_eq!(
            file(&ui, "/manifest.webmanifest").map(|(mime, _)| mime),
            Some("application/manifest+json")
        );
    }

    #[test]
    fn links_to_this_computer_when_listening_everywhere() {
        assert_eq!(
            browser_link("0.0.0.0:7340", "t"),
            "http://127.0.0.1:7340/#token=t"
        );
        assert_eq!(
            browser_link("127.0.0.1:7340", "t"),
            "http://127.0.0.1:7340/#token=t"
        );
    }
}
