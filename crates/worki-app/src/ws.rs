use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc, Notify};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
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

pub struct Server {
    listener: std::net::TcpListener,
    token: String,
    origins: Vec<String>,
}

impl Server {
    pub fn bind(origins: Vec<String>) -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            token: uuid::Uuid::new_v4().simple().to_string(),
            origins,
        })
    }

    pub fn init_script(&self) -> std::io::Result<String> {
        let port = self.listener.local_addr()?.port();
        Ok(format!(
            r#"window.__WORKI_WS__ = {{ port: {port}, token: "{}" }};"#,
            self.token
        ))
    }

    pub async fn serve(self, dispatch: Dispatch, events: Events) {
        let listener = match TcpListener::from_std(self.listener) {
            Ok(listener) => listener,
            Err(e) => return tracing::error!("websocket server: {e}"),
        };
        let (token, origins) = (Arc::new(self.token), Arc::new(self.origins));
        while let Ok((stream, _)) = listener.accept().await {
            let (dispatch, events) = (dispatch.clone(), events.clone());
            let (token, origins) = (token.clone(), origins.clone());
            tokio::spawn(async move {
                if let Err(e) = connection(stream, &dispatch, &events, &token, &origins).await {
                    tracing::warn!("websocket connection: {e}");
                }
            });
        }
    }
}

async fn connection(
    stream: TcpStream,
    dispatch: &Dispatch,
    events: &Events,
    token: &str,
    origins: &[String],
) -> anyhow::Result<()> {
    // tungstenite's handshake callback fixes this error type.
    #[allow(clippy::result_large_err)]
    let check_origin = |req: &Request, res: Response| -> Result<Response, ErrorResponse> {
        let origin = req.headers().get("origin").and_then(|o| o.to_str().ok());
        if origin.is_some_and(|o| origins.iter().any(|allowed| allowed == o)) {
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
            .is_some_and(|v| v["token"] == token),
        _ => false,
    };
    if !signed_in {
        anyhow::bail!("refused: wrong or missing token");
    }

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

    async fn start() -> (String, String, Events) {
        let server = Server::bind(vec!["tauri://localhost".into()]).unwrap();
        let script = server.init_script().unwrap();
        let port = script
            .split("port: ")
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap()
            .to_owned();
        let token = server.token.clone();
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

        events.emit("jobs-changed", ());
        assert_eq!(
            next(&mut ws).await,
            json!({ "event": "jobs-changed", "payload": null })
        );
    }

    #[tokio::test]
    async fn refuses_a_wrong_token() {
        let (url, _, _) = start().await;
        let mut ws = connect(&url, "wrong").await;
        assert!(!matches!(ws.next().await, Some(Ok(Message::Text(_)))));
    }
}
