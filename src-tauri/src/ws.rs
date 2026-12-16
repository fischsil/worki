//! Spike for ADR 0021: the UI's WebSocket to the backend, on `127.0.0.1` with a token for this
//! launch. Answers `ping` and `list_projects` only.

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::Message;

use crate::AppState;

const ALLOWED_ORIGINS: &[&str] = &[
    "tauri://localhost",
    "http://tauri.localhost",
    #[cfg(debug_assertions)]
    "http://localhost:1420",
];

pub struct Server {
    listener: std::net::TcpListener,
    pub port: u16,
    pub token: String,
}

impl Server {
    pub fn bind() -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            port: listener.local_addr()?.port(),
            listener,
            token: uuid::Uuid::new_v4().simple().to_string(),
        })
    }

    /// Tells the window where the server is and how to sign in.
    pub fn init_script(&self) -> String {
        format!(
            "window.__WORKI_WS__ = {};",
            json!({ "url": format!("ws://127.0.0.1:{}/ws", self.port), "token": self.token })
        )
    }

    pub fn serve(self, app: AppHandle) {
        tauri::async_runtime::spawn(async move {
            let listener = match TcpListener::from_std(self.listener) {
                Ok(listener) => listener,
                Err(e) => return tracing::error!("websocket server: {e}"),
            };
            tracing::info!("websocket server on 127.0.0.1:{}", self.port);
            while let Ok((stream, _)) = listener.accept().await {
                let (app, token) = (app.clone(), self.token.clone());
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = connection(stream, &app, &token).await {
                        tracing::warn!("websocket connection: {e}");
                    }
                });
            }
        });
    }
}

async fn connection(stream: TcpStream, app: &AppHandle, token: &str) -> anyhow::Result<()> {
    // tungstenite's handshake callback fixes this error type.
    #[allow(clippy::result_large_err)]
    let check_origin = |req: &Request, res: Response| -> Result<Response, ErrorResponse> {
        let origin = req
            .headers()
            .get("origin")
            .and_then(|o| o.to_str().ok())
            .unwrap_or("");
        tracing::info!("websocket upgrade from origin {origin:?}");
        if ALLOWED_ORIGINS.contains(&origin) {
            Ok(res)
        } else {
            let mut refused = ErrorResponse::new(None);
            *refused.status_mut() = StatusCode::FORBIDDEN;
            Err(refused)
        }
    };
    let mut ws = tokio_tungstenite::accept_hdr_async(stream, check_origin).await?;

    let signed_in = match ws.next().await {
        Some(Ok(Message::Text(first))) => serde_json::from_str::<Value>(&first)
            .ok()
            .is_some_and(|v| v["token"] == token),
        _ => false,
    };
    if !signed_in {
        anyhow::bail!("refused: wrong or missing token");
    }
    tracing::info!("websocket signed in");

    while let Some(message) = ws.next().await {
        let Message::Text(text) = message? else {
            continue;
        };
        let call: Value = serde_json::from_str(&text)?;
        tracing::info!("websocket call {}", call["cmd"]);
        let reply = match call["cmd"].as_str() {
            Some("ping") => json!({ "id": call["id"], "ok": "pong" }),
            Some("list_projects") => match app.state::<AppState>().projects.list_projects() {
                Ok(projects) => json!({ "id": call["id"], "ok": projects }),
                Err(e) => json!({ "id": call["id"], "err": format!("{e:#}") }),
            },
            other => json!({ "id": call["id"], "err": format!("unknown command {other:?}") }),
        };
        ws.send(Message::text(reply.to_string())).await?;
    }
    Ok(())
}
