//! Plain-WebSocket client service (GPUI desktop transport).
//!
//! A dedicated thread owns a Tokio runtime and the socket; commands flow in
//! over a Tokio unbounded channel, parsed server frames flow back out over
//! another. The UI thread only ever awaits channel items inside GPUI tasks.
//!
//! Reconnect policy (Phoenix brief §3.8): the loop lives HERE, not in the
//! UI. On disconnect we emit a synthetic `__closed` once per episode, back
//! off (1s doubling to 30s, ±20% jitter), reconnect with the same URL, and
//! emit `__reconnected` on success so root resyncs state. An HTTP 401
//! handshake rejection emits `__closed` with `{"reason":"auth"}` and stops
//! (root drops to login instead of looping forever). Sends issued while
//! disconnected are queued and flushed on reconnect.

use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Error as WsError;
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

/// Backoff for reconnect attempt n: 1s doubling to a 30s cap, ±20% jitter
/// derived from `seed` (nanosecond clock fudge supplied by the caller).
fn backoff_delay(attempt: u32, seed: u64) -> Duration {
    let base_secs = (1u64 << attempt.min(5)).min(30);
    let jitter = ((seed % 1000) as f64 / 1000.0 - 0.5) * 0.4; // -20%..+20%
    let secs = (base_secs as f64 * (1.0 + jitter)).max(0.2);
    Duration::from_secs_f64(secs)
}

fn is_auth_rejection(e: &WsError) -> bool {
    matches!(e, WsError::Http(resp) if resp.status().as_u16() == 401)
}

fn seed_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// Connect to the server's plain-WebSocket endpoint. Returns the command
/// sender; server frames flow to `events`, plus synthetic `__closed`
/// (payload null, or {"reason":"auth"}) and `__reconnected` markers.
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
            let mut attempt: u32 = 0;
            let mut ever_connected = false;
            let mut closed_announced = false;
            let mut pending: Vec<(String, Value, Option<String>)> = Vec::new();

            'outer: loop {
                match tokio_tungstenite::connect_async(&url).await {
                    Ok((ws, _)) => {
                        if ever_connected {
                            let _ = events.send(json!({ "event": "__reconnected", "payload": null }));
                        }
                        ever_connected = true;
                        closed_announced = false;
                        attempt = 0;
                        let (mut write, mut read) = ws.split();
                        // Flush anything queued while we were down.
                        let queued = std::mem::take(&mut pending);
                        let mut flush_failed = false;
                        for (event, payload, ack_id) in queued {
                            let frame = frame_json(&event, payload, ack_id);
                            if write.send(WsMessage::Text(frame.into())).await.is_err() {
                                flush_failed = true;
                                break;
                            }
                        }
                        if !flush_failed {
                            'inner: loop {
                                tokio::select! {
                                    cmd = cmd_rx.recv() => {
                                        match cmd {
                                            Some(WsCommand::Send { event, payload, ack_id }) => {
                                                let frame = frame_json(&event, payload, ack_id);
                                                if write.send(WsMessage::Text(frame.into())).await.is_err() {
                                                    break 'inner;
                                                }
                                            }
                                            Some(WsCommand::Close) | None => {
                                                let _ = write.close().await;
                                                return;
                                            }
                                        }
                                    }
                                    msg = read.next() => {
                                        match msg {
                                            Some(Ok(WsMessage::Text(text))) => {
                                                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                                                    if events.send(value).is_err() {
                                                        break 'inner;
                                                    }
                                                }
                                            }
                                            Some(Ok(WsMessage::Binary(bytes))) => {
                                                if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                                                    if events.send(value).is_err() {
                                                        break 'inner;
                                                    }
                                                }
                                            }
                                            Some(Ok(WsMessage::Close(_))) | None => break 'inner,
                                            Some(Ok(_)) => {}
                                            Some(Err(_)) => break 'inner,
                                        }
                                    }
                                }
                            }
                        }
                        let _ = write.close().await;
                    }
                    Err(e) => {
                        if is_auth_rejection(&e) {
                            let _ = events.send(
                                json!({ "event": "__closed", "payload": { "reason": "auth" } }),
                            );
                            return;
                        }
                    }
                }

                // Disconnected episode: announce once, then back off
                // (interruptible by Close; queue Sends meanwhile).
                if !closed_announced {
                    let _ = events.send(json!({ "event": "__closed", "payload": null }));
                    closed_announced = true;
                }
                let delay = backoff_delay(attempt, seed_now());
                attempt = attempt.saturating_add(1);
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    cmd = cmd_rx.recv() => {
                        match cmd {
                            Some(WsCommand::Send { event, payload, ack_id }) => {
                                pending.push((event, payload, ack_id));
                            }
                            Some(WsCommand::Close) | None => break 'outer,
                        }
                    }
                }
            }
        });
    });
    cmd_tx
}

fn frame_json(event: &str, payload: Value, ack_id: Option<String>) -> String {
    match ack_id {
        Some(ack_id) => json!({
            "event": event,
            "payload": payload,
            "ackId": ack_id
        })
        .to_string(),
        None => json!({
            "event": event,
            "payload": payload
        })
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_building() {
        assert_eq!(
            ws_url("http://127.0.0.1:3001", "tok"),
            "ws://127.0.0.1:3001/ws?token=tok"
        );
        assert_eq!(
            ws_url("https://example.com/", "tok"),
            "wss://example.com/ws?token=tok"
        );
    }

    #[test]
    fn backoff_bounds() {
        for attempt in 0..10u32 {
            for seed in [0u64, 250, 500, 750, 999] {
                let d = backoff_delay(attempt, seed).as_secs_f64();
                let base = (1f64 * 2f64.powi(attempt.min(5) as i32)).min(30.0);
                assert!(
                    d >= base * 0.79 && d <= base * 1.21,
                    "attempt={attempt} seed={seed} delay={d} base={base}"
                );
            }
        }
        assert!(backoff_delay(20, 500).as_secs() <= 30);
    }
}
