use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::Message;

pub type Reply = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;
pub type Dispatch = Arc<dyn Fn(String, Value) -> Reply + Send + Sync>;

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

    pub async fn serve(self, dispatch: Dispatch) {
        let listener = match TcpListener::from_std(self.listener) {
            Ok(listener) => listener,
            Err(e) => return tracing::error!("websocket server: {e}"),
        };
        let (token, origins) = (Arc::new(self.token), Arc::new(self.origins));
        while let Ok((stream, _)) = listener.accept().await {
            let (dispatch, token, origins) = (dispatch.clone(), token.clone(), origins.clone());
            tokio::spawn(async move {
                if let Err(e) = connection(stream, dispatch, &token, &origins).await {
                    tracing::warn!("websocket connection: {e}");
                }
            });
        }
    }
}

async fn connection(
    stream: TcpStream,
    dispatch: Dispatch,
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

    let (replies, mut outbox) = mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        while let Some(reply) = outbox.recv().await {
            if sink.send(Message::text(reply.to_string())).await.is_err() {
                break;
            }
        }
    });

    while let Some(message) = source.next().await {
        let Message::Text(text) = message? else {
            continue;
        };
        let mut call: Value = serde_json::from_str(&text)?;
        let cmd = call["cmd"].as_str().unwrap_or_default().to_owned();
        tracing::debug!("websocket call {cmd}");
        let reply = dispatch(cmd, call["args"].take());
        let replies = replies.clone();
        tokio::spawn(async move {
            let frame = match reply.await {
                Ok(ok) => json!({ "id": call["id"], "ok": ok }),
                Err(err) => json!({ "id": call["id"], "err": err }),
            };
            replies.send(frame).ok();
        });
    }
    Ok(())
}
