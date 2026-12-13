use crate::dto::WsEnvelopeDto;
use futures_util::StreamExt;
use rand::Rng;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use url::Url;
use wahadesk_core::{redact_secret, validate_endpoint_url, ConnectionKind};

/// Bounded event queue capacity: 1,000 events (FR-009, NFR-06).
pub const WS_EVENT_QUEUE_CAPACITY: usize = 1_000;
const MIN_BACKOFF_SECS: u64 = 1;
const MAX_BACKOFF_SECS: u64 = 60;

/// Authentication mode for WAHA WebSocket (Spike S3 / A-04).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsAuthMode {
    /// Preferred: send `X-Api-Key` via HTTP upgrade header so proxy logs do not see query strings.
    Header,
    /// Fallback if WAHA instance requires `x-api-key` query parameter (use read-only key per Bagian 9).
    QueryParam,
}

static WS_DROPPED_EVENTS: AtomicU64 = AtomicU64::new(0);

/// Returns cumulative WebSocket events dropped due to bounded queue saturation.
pub fn ws_dropped_event_count() -> u64 {
    WS_DROPPED_EVENTS.load(Ordering::Relaxed)
}

#[derive(Clone)]
pub struct WsConfig {
    pub base_url: String,
    pub mode: ConnectionKind,
    pub session_filter: String,
    pub api_key: String,
    pub auth_mode: WsAuthMode,
}

impl std::fmt::Debug for WsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsConfig")
            .field("base_url", &self.base_url)
            .field("mode", &self.mode)
            .field("session_filter", &self.session_filter)
            .field("api_key", &redact_secret(&self.api_key))
            .field("auth_mode", &self.auth_mode)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub enum WsClientEvent {
    Connected,
    Reconnecting { attempt: u32, backoff_secs: u64 },
    WahaEvent(WsEnvelopeDto),
    QueueOverflow { dropped_count: u64 },
    Disconnected(String),
}

fn build_ws_url(cfg: &WsConfig) -> Result<Url, String> {
    let mut url = validate_endpoint_url(&cfg.base_url, cfg.mode).map_err(|e| e.to_string())?;
    let ws_scheme = match url.scheme() {
        "https" => "wss",
        "http" => "ws",
        other => return Err(format!("Skema tidak didukung untuk WebSocket: {other}")),
    };
    url.set_scheme(ws_scheme)
        .map_err(|_| "Gagal mengubah skema ke WebSocket".to_string())?;
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| "URL tidak mendukung path segments".to_string())?;
        path.pop_if_empty();
        path.push("ws");
    }
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("session", &cfg.session_filter);
        pairs.append_pair("events", "message");
        pairs.append_pair("events", "message.any");
        pairs.append_pair("events", "message.edited");
        pairs.append_pair("events", "message.revoked");
        pairs.append_pair("events", "message.ack");
        pairs.append_pair("events", "message.reaction");
        pairs.append_pair("events", "presence.update");
        pairs.append_pair("events", "chat.archive");
        pairs.append_pair("events", "session.status");
        // Event grup WAHA resmi (embedded tidak mengirimnya; handler
        // worker mengabaikan event tak dikenal dengan aman).
        pairs.append_pair("events", "group.v2.join");
        pairs.append_pair("events", "group.v2.leave");
        pairs.append_pair("events", "group.v2.update");
        pairs.append_pair("events", "group.v2.participants");
        if cfg.auth_mode == WsAuthMode::QueryParam {
            pairs.append_pair("x-api-key", &cfg.api_key);
        }
    }
    Ok(url)
}

/// Spawns a resilient WebSocket event listener with exponential backoff + jitter (1..=60s)
/// and a bounded 1,000-item event queue (FR-009, ADR-02).
pub fn spawn_ws_listener(
    cfg: WsConfig,
) -> (mpsc::Receiver<WsClientEvent>, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel(WS_EVENT_QUEUE_CAPACITY);

    let handle = tokio::spawn(async move {
        let mut attempt: u32 = 0;

        loop {
            let ws_url = match build_ws_url(&cfg) {
                Ok(u) => u,
                Err(e) => {
                    let _ = tx.send(WsClientEvent::Disconnected(e)).await;
                    return;
                }
            };

            let mut req = match ws_url.as_str().into_client_request() {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx
                        .send(WsClientEvent::Disconnected(format!(
                            "Request WebSocket tidak valid: {e}"
                        )))
                        .await;
                    return;
                }
            };

            if cfg.auth_mode == WsAuthMode::Header {
                if let Ok(val) = HeaderValue::from_str(&cfg.api_key) {
                    req.headers_mut().insert("X-Api-Key", val);
                }
            }

            match tokio_tungstenite::connect_async(req).await {
                Ok((ws_stream, _)) => {
                    attempt = 0;
                    if tx.send(WsClientEvent::Connected).await.is_err() {
                        return;
                    }
                    let (_write, mut read) = ws_stream.split();
                    while let Some(frame) = read.next().await {
                        match frame {
                            Ok(tokio_tungstenite::tungstenite::Message::Text(text)) => {
                                if let Ok(env) = serde_json::from_str::<WsEnvelopeDto>(&text) {
                                    // Bounded queue backpressure: record overflow and trigger reconciliation
                                    match tx.try_send(WsClientEvent::WahaEvent(env)) {
                                        Ok(()) => {}
                                        Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                                            let total_dropped = WS_DROPPED_EVENTS
                                                .fetch_add(1, Ordering::Relaxed)
                                                + 1;
                                            tracing::warn!(
                                                total_dropped,
                                                "Antrean event WebSocket penuh (kapasitas 1000); memicu rekonsiliasi"
                                            );
                                            // Signal overflow asynchronously on a best-effort basis without blocking indefinitely
                                            let _ = tx.try_send(WsClientEvent::QueueOverflow {
                                                dropped_count: total_dropped,
                                            });
                                        }
                                        Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                            return
                                        }
                                    }
                                }
                            }
                            Ok(tokio_tungstenite::tungstenite::Message::Close(_)) => break,
                            Err(_) => break,
                            _ => {}
                        }
                    }
                }
                Err(_) => {
                    // Never log ws_url directly in case QueryParam mode is used (R6, NFR-07).
                    tracing::warn!(
                        attempt,
                        "Koneksi WebSocket WAHA gagal; menjadwalkan reconnect"
                    );
                }
            }

            attempt = attempt.saturating_add(1);
            let exp = MIN_BACKOFF_SECS
                .saturating_mul(1u64 << attempt.min(6))
                .min(MAX_BACKOFF_SECS);
            let jitter: u64 = rand::thread_rng().gen_range(0..=exp.max(1));
            let backoff = (exp / 2 + jitter / 2).clamp(MIN_BACKOFF_SECS, MAX_BACKOFF_SECS);

            if tx
                .send(WsClientEvent::Reconnecting {
                    attempt,
                    backoff_secs: backoff,
                })
                .await
                .is_err()
            {
                return;
            }
            tokio::time::sleep(Duration::from_secs(backoff)).await;
        }
    });

    (rx, handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::SinkExt;
    use std::sync::{Arc, Mutex};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
    use tokio_tungstenite::tungstenite::Message as WsMsg;

    #[tokio::test]
    async fn spike_s3_ws_sends_header_auth_receives_event_and_reconnects() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_key = Arc::new(Mutex::new(None::<String>));
        let seen_key_srv = seen_key.clone();

        // Mock WAHA WebSocket server accepting 2 connections:
        // 1st connection sends one message then drops to force reconnect;
        // 2nd connection sends a post-reconnect message.
        let srv = tokio::spawn(async move {
            for conn_idx in 0..2 {
                let (stream, _) = listener.accept().await.unwrap();
                let key_slot = seen_key_srv.clone();
                let mut ws = tokio_tungstenite::accept_hdr_async(
                    stream,
                    move |req: &Request, resp: Response| {
                        let key = req
                            .headers()
                            .get("x-api-key")
                            .and_then(|v| v.to_str().ok())
                            .map(|s| s.to_string());
                        *key_slot.lock().unwrap() = key;
                        Ok(resp)
                    },
                )
                .await
                .unwrap();

                let payload = format!(
                    r#"{{"id":"evt-{conn_idx}","event":"message","session":"default","payload":{{"id":"m-{conn_idx}","from":"628111@c.us","fromMe":false,"body":"halo {conn_idx}","timestamp":170000000{conn_idx}}}}}"#
                );
                ws.send(WsMsg::Text(payload.into())).await.unwrap();
                let _ = ws.close(None).await;
            }
        });

        let (mut rx, handle) = spawn_ws_listener(WsConfig {
            base_url: format!("http://{addr}"),
            mode: ConnectionKind::Local,
            session_filter: "*".into(),
            api_key: "spike-s3-secret".into(),
            auth_mode: WsAuthMode::Header,
        });

        let mut received_ids = Vec::new();
        let mut saw_reconnect = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);

        while received_ids.len() < 2 && tokio::time::Instant::now() < deadline {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(4), rx.recv()).await {
                match ev {
                    WsClientEvent::WahaEvent(env) => received_ids.push(env.dedupe_event_id()),
                    WsClientEvent::Reconnecting { .. } => saw_reconnect = true,
                    _ => {}
                }
            }
        }

        handle.abort();
        let _ = srv.await;

        assert_eq!(seen_key.lock().unwrap().as_deref(), Some("spike-s3-secret"));
        assert!(
            saw_reconnect,
            "harus mendeteksi reconnect setelah server putus"
        );
        assert_eq!(received_ids, vec!["evt-0", "evt-1"]);
    }

    #[test]
    fn ws_config_debug_redacts_api_key() {
        let cfg = WsConfig {
            base_url: "https://waha.example.com".into(),
            mode: ConnectionKind::Remote,
            session_filter: "*".into(),
            api_key: "ws-secret-token-xyz".into(),
            auth_mode: WsAuthMode::Header,
        };
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("ws-secret-token-xyz"));
        assert!(dbg.contains("[REDACTED]"));
    }
}
