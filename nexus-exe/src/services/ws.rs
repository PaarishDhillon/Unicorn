//! Plain-WebSocket client service (GPUI desktop transport).
//!
//! A dedicated thread owns a Tokio runtime and the socket; commands flow in
//! over a Tokio unbounded channel, parsed server frames flow back out over
//! another. The UI thread only ever awaits channel items inside GPUI tasks.

use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message as WsMessage;

pub enum WsCommand {
    Send {
        event: String,
        payload: Value,
        ack_id: Option<String>,
    },
    Close,
}

fn ws_url(base_url: &str, token: &str) -> String {
    let ws_base = base_url
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1);
    format!("{}/ws?token={}", ws_base.trim_end_matches('/'), token)
}

/// Connect to the server's plain-WebSocket endpoint. Returns the command
/// sender; server frames (and a synthetic `__closed` on disconnect) are
/// forwarded to `events`.
pub fn connect_ws(
    base_url: &str,
    token: &str,
    events: tokio::sync::mpsc::UnboundedSender<Value>,
) -> tokio::sync::mpsc::UnboundedSender<WsCommand> {
    let url = ws_url(base_url, token);
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<WsCommand>();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(_) => return,
        };
        runtime.block_on(async move {
            let (mut write, mut read) = match tokio_tungstenite::connect_async(&url).await {
                Ok((ws, _)) => ws.split(),
                Err(_) => {
                    let _ = events.send(json!({ "event": "__closed", "payload": null }));
                    return;
                }
            };
            loop {
                tokio::select! {
                    cmd = cmd_rx.recv() => {
                        match cmd {
                            Some(WsCommand::Send { event, payload, ack_id }) => {
                                let frame = match ack_id {
                                    Some(ack_id) => json!({
                                        "event": event,
                                        "payload": payload,
                                        "ackId": ack_id
                                    }),
                                    None => json!({
                                        "event": event,
                                        "payload": payload
                                    }),
                                };
                                if write
                                    .send(WsMessage::Text(frame.to_string().into()))
                                    .await
                                    .is_err()
                                {
                                    break;
                                }
                            }
                            Some(WsCommand::Close) | None => break,
                        }
                    }
                    msg = read.next() => {
                        match msg {
                            Some(Ok(WsMessage::Text(text))) => {
                                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                                    if events.send(value).is_err() {
                                        break;
                                    }
                                }
                            }
                            Some(Ok(WsMessage::Close(_))) | None => break,
                            Some(Ok(_)) => {}
                            Some(Err(_)) => break,
                        }
                    }
                }
            }
            let _ = write.close().await;
            let _ = events.send(json!({ "event": "__closed", "payload": null }));
        });
    });
    cmd_tx
}
