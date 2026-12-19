//! Real WebSocket transport for the engine's CDP endpoint.
//!
//! Connects to `ws://127.0.0.1:<port>/devtools/browser/...` (or a page
//! target), sends JSON-RPC requests and demultiplexes responses from
//! unsolicited events. The sync [`crate::transport::EngineTransport`] trait
//! and its in-memory implementation remain the test seam; this struct is the
//! production channel used by `sol-app`'s browser service.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use sol_core::error::SolError;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{timeout, Duration};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

use crate::msg::{CdpError, CdpEvent, CdpRequest, CdpResponse};

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;
type PendingMap = Arc<Mutex<HashMap<u64, oneshot::Sender<CdpResponse>>>>;

/// Live WebSocket connection to one engine (browser-level endpoint).
pub struct WsConnection {
    to_writer: mpsc::Sender<Message>,
    events: mpsc::UnboundedReceiver<CdpEvent>,
    pending: PendingMap,
    next_id: std::sync::atomic::AtomicU64,
    reader_task: tokio::task::JoinHandle<()>,
    writer_task: tokio::task::JoinHandle<()>,
}

impl WsConnection {
    /// Connects to a CDP WebSocket endpoint (e.g. the browser target URL from
    /// `/json/version` `webSocketDebuggerUrl`).
    pub async fn connect(endpoint: &str) -> Result<Self, SolError> {
        let (ws, _) = connect_async(endpoint)
            .await
            .map_err(|e| SolError::Engine(format!("cdp connect to {endpoint} failed: {e}")))?;
        Ok(Self::from_stream(ws))
    }

    /// Wraps an established stream (used by [`Self::connect`]).
    pub fn from_stream(ws: WsStream) -> Self {
        let (mut writer, mut reader) = ws.split();
        let (to_writer, mut from_service) = mpsc::channel::<Message>(1024);
        let (event_tx, event_rx) = mpsc::unbounded_channel::<CdpEvent>();
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let pending_reader = pending.clone();
        let pong_writer = to_writer.clone();

        // Reader task: routes responses to waiters, events to the stream and
        // pongs back through the writer channel.
        let reader_task = tokio::spawn(async move {
            while let Some(message) = reader.next().await {
                match message {
                    Ok(Message::Text(text)) => {
                        if let Ok(value) = serde_json::from_str::<Value>(&text) {
                            if value.get("id").is_some() {
                                if let Ok(response) = serde_json::from_value::<CdpResponse>(value) {
                                    let waiter = {
                                        let mut map = pending_reader
                                            .lock()
                                            .unwrap_or_else(|p| p.into_inner());
                                        map.remove(&response.id)
                                    };
                                    if let Some(waiter) = waiter {
                                        let _ = waiter.send(response);
                                    }
                                }
                            } else if let Ok(event) = serde_json::from_value::<CdpEvent>(value) {
                                if event_tx.send(event).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    Ok(Message::Ping(payload)) => {
                        let _ = pong_writer.send(Message::Pong(payload)).await;
                    }
                    Ok(Message::Close(_)) | Err(_) => break,
                    _ => {}
                }
            }
            // Fail all outstanding waiters so callers unblock.
            let mut map = pending_reader.lock().unwrap_or_else(|p| p.into_inner());
            for (_, waiter) in map.drain() {
                let _ = waiter.send(CdpResponse {
                    id: 0,
                    result: Value::Null,
                    error: Some(CdpError {
                        code: -1,
                        message: "connection closed".to_string(),
                    }),
                });
            }
        });

        // Writer task: sends queued messages (requests + pongs).
        let writer_task = tokio::spawn(async move {
            while let Some(message) = from_service.recv().await {
                if writer.send(message).await.is_err() {
                    break;
                }
            }
        });

        Self {
            to_writer,
            events: event_rx,
            pending,
            next_id: std::sync::atomic::AtomicU64::new(1),
            reader_task,
            writer_task,
        }
    }

    /// Sends a request and awaits its response (10s timeout).
    ///
    /// `session_id` targets a flat-mode session (page commands).
    pub async fn request(
        &self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
    ) -> Result<Value, SolError> {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let request = CdpRequest {
            id,
            method: method.to_string(),
            params,
            session_id: session_id.map(|s| s.to_string()),
        };
        let (tx, rx) = oneshot::channel();
        {
            let mut map = self.pending.lock().unwrap_or_else(|p| p.into_inner());
            map.insert(id, tx);
        }
        let text = serde_json::to_string(&request).map_err(|e| SolError::Engine(e.to_string()))?;
        // The send is bounded too: a wedged writer queue must fail the request
        // instead of stalling the caller (and with it the browser service).
        timeout(
            Duration::from_secs(5),
            self.to_writer.send(Message::Text(text.into())),
        )
        .await
        .map_err(|_| SolError::Engine(format!("cdp send queue full/timeout on {method}")))?
        .map_err(|e| SolError::Engine(format!("cdp send failed: {e}")))?;
        let response = timeout(Duration::from_secs(10), rx)
            .await
            .map_err(|_| SolError::Engine(format!("cdp timeout on {method}")))?
            .map_err(|_| SolError::Engine(format!("cdp cancelled on {method}")))?;
        match response.error {
            Some(error) => Err(SolError::Engine(format!(
                "{method} failed: {} (code {})",
                error.message, error.code
            ))),
            None => Ok(response.result),
        }
    }

    /// Receives the next engine event, waiting up to `wait` for one.
    pub async fn next_event(&mut self, wait: Duration) -> Option<CdpEvent> {
        match timeout(wait, self.events.recv()).await {
            Ok(event) => event,
            Err(_) => None,
        }
    }

    /// Closes the connection and stops the reader/writer tasks.
    pub fn close(self) {
        self.reader_task.abort();
        self.writer_task.abort();
    }
}
