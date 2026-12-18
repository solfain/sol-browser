//! HTTP + WebSocket server exposing the UI shell and the RPC edge.
//!
//! Routes:
//!
//! * `GET  /` · `/styles.css` · `/app.js` — the embedded SOL window shell;
//! * `POST /rpc` — JSON-RPC 2.0 (batch supported) with bearer auth;
//! * `GET  /events` — WebSocket state-change stream;
//! * `GET  /frame/{tabId}` — live JPEG frame of a real engine page;
//! * `POST /input` — page input forwarding (mouse/key/wheel/viewport);
//! * `GET  /health` — liveness.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::ws::{Message as WsMessage, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::engine::{EngineCommand, EngineHandle, InputEvent};
use crate::rpc::{self, RpcError};
use crate::state::AppState;
use crate::static_files;

type SharedState = Arc<AppState>;

/// One JSON-RPC exchange (request envelope + response envelope).
///
/// Kept in this module (transport edge) rather than `rpc` (domain dispatch).
#[derive(Debug, Clone, PartialEq)]
pub struct RpcExchange {
    pub request: RpcRequest,
    pub response: RpcResponse,
}

/// JSON-RPC 2.0 request.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcRequest {
    pub id: Option<Value>,
    pub method: String,
    pub params: Value,
}

/// JSON-RPC 2.0 response.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcResponse {
    pub id: Value,
    pub result: Option<Value>,
    pub error: Option<RpcError>,
}

/// Envelope shape accepted on `/rpc` (single or batch).
#[derive(serde::Deserialize)]
struct RequestEnvelope {
    #[serde(default)]
    id: Option<Value>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

/// Envelope shape emitted on `/rpc`.
#[derive(serde::Serialize)]
struct ResponseEnvelope {
    jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<ErrorObject>,
}

#[derive(serde::Serialize)]
struct ErrorObject {
    code: i64,
    message: String,
}

impl From<RpcError> for ErrorObject {
    fn from(error: RpcError) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}

/// Builds the application router.
pub fn build_router(state: SharedState) -> Router {
    Router::new()
        .route("/", get(index_page))
        .route("/styles.css", get(styles_page))
        .route("/app.js", get(app_js_page))
        .route("/health", get(health))
        .route("/rpc", post(handle_rpc))
        .route("/events", get(events_stream))
        .route("/frame/{tab_id}", get(frame_handler))
        .route("/input", post(input_handler))
        .with_state(state)
}

/// Serves the UI and RPC/WS endpoints on `address` until shutdown.
pub async fn serve(
    state: SharedState,
    address: SocketAddr,
    mut shutdown: tokio::sync::oneshot::Receiver<()>,
) -> Result<(), sol_core::error::SolError> {
    let router = build_router(state);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|e| sol_core::error::SolError::Ipc(format!("bind {address} failed: {e}")))?;
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = &mut shutdown.await;
        })
        .await
        .map_err(|e| sol_core::error::SolError::Ipc(format!("serve error: {e}")))?;
    Ok(())
}

// ----------------------------------------------------------------------
// auth
// ----------------------------------------------------------------------

fn check_auth(state: &AppState, headers: &HeaderMap, query_token: Option<&str>) -> bool {
    let bearer = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.to_string());
    bearer.as_deref() == Some(state.token.as_str())
        || query_token == Some(state.token.as_str())
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "missing or invalid bearer token" })),
    )
        .into_response()
}

// ----------------------------------------------------------------------
// static shell
// ----------------------------------------------------------------------

async fn index_page() -> Response {
    ([(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")], static_files::INDEX_HTML)
        .into_response()
}

async fn styles_page() -> Response {
    (
        [(axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8")],
        static_files::STYLES_CSS,
    )
        .into_response()
}

async fn app_js_page() -> Response {
    (
        [(axum::http::header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        static_files::APP_JS,
    )
        .into_response()
}

async fn health(State(state): State<SharedState>) -> Json<Value> {
    let status = state
        .engine_status
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    Json(json!({ "ok": true, "engine": status }))
}

// ----------------------------------------------------------------------
// rpc
// ----------------------------------------------------------------------

async fn handle_rpc(
    State(state): State<SharedState>,
    headers: HeaderMap,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    body: String,
) -> Response {
    let token_value = query
        .as_deref()
        .unwrap_or("")
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
        .map(|t| percent_decode(t));
    if !check_auth(&state, &headers, token_value.as_deref()) {
        return unauthorized();
    }
    let parsed: Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(error) => {
            return Json(ResponseEnvelope {
                jsonrpc: "2.0",
                id: None,
                result: None,
                error: Some(ErrorObject {
                    code: -32700,
                    message: format!("parse error: {error}"),
                }),
            })
            .into_response();
        }
    };

    if let Value::Array(batch) = parsed {
        let mut responses = Vec::with_capacity(batch.len());
        for item in batch {
            let envelope: RequestEnvelope = serde_json::from_value(item).unwrap_or(RequestEnvelope {
                id: None,
                method: None,
                params: Value::Null,
            });
            responses.push(dispatch_envelope(&state, envelope).await);
        }
        return Json(responses).into_response();
    }

    let envelope: RequestEnvelope = match serde_json::from_value(parsed) {
        Ok(envelope) => envelope,
        Err(error) => {
            return Json(ResponseEnvelope {
                jsonrpc: "2.0",
                id: None,
                result: None,
                error: Some(ErrorObject {
                    code: -32600,
                    message: format!("invalid request: {error}"),
                }),
            })
            .into_response();
        }
    };
    Json(dispatch_envelope(&state, envelope).await).into_response()
}

async fn dispatch_envelope(state: &Arc<AppState>, envelope: RequestEnvelope) -> ResponseEnvelope {
    let id = envelope.id.clone();
    let Some(method) = envelope.method else {
        return ResponseEnvelope {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(ErrorObject {
                code: -32600,
                message: "missing 'method'".to_string(),
            }),
        };
    };
    match rpc::run_method(state, &method, &envelope.params).await {
        Ok(result) => ResponseEnvelope {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        },
        Err(error) => ResponseEnvelope {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(error.into()),
        },
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ----------------------------------------------------------------------
// events stream
// ----------------------------------------------------------------------

async fn events_stream(
    State(state): State<SharedState>,
    headers: HeaderMap,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    upgrade: WebSocketUpgrade,
) -> Response {
    let token_value = query
        .as_deref()
        .unwrap_or("")
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
        .map(|t| percent_decode(t));
    if !check_auth(&state, &headers, token_value.as_deref()) {
        return unauthorized();
    }
    let mut rx = state.events.subscribe();
    upgrade.on_upgrade(move |mut socket| async move {
        let hello = json!({ "type": "hello", "engine": *state.engine_status.lock().unwrap_or_else(|p| p.into_inner()) })
            .to_string();
        let _ = socket.send(WsMessage::Text(hello.into())).await;
        loop {
            tokio::select! {
                event = rx.recv() => {
                    match event {
                        Ok(text) => {
                            if socket.send(WsMessage::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
                message = socket.recv() => {
                    match message {
                        Some(Ok(WsMessage::Close(_))) | None => break,
                        _ => {}
                    }
                }
            }
        }
    })
}

// ----------------------------------------------------------------------
// frame + input (engine passthrough)
// ----------------------------------------------------------------------

async fn frame_handler(
    State(state): State<SharedState>,
    Path(tab_id): Path<u32>,
    headers: HeaderMap,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Response {
    let token_value = query
        .as_deref()
        .unwrap_or("")
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
        .map(|t| percent_decode(t));
    if !check_auth(&state, &headers, token_value.as_deref()) {
        return unauthorized();
    }
    let Some(handle) = state.engine_handle() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no engine attached").into_response();
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    if handle
        .send(EngineCommand::CaptureFrame {
            tab_id: sol_core::ids::TabId::from(tab_id),
            reply: tx,
        })
        .await
        .is_err()
    {
        return (StatusCode::BAD_GATEWAY, "browser service unavailable").into_response();
    }
    match EngineHandle::await_reply(rx).await {
        Ok(bytes) => (
            [
                (axum::http::header::CONTENT_TYPE, "image/jpeg".to_string()),
                (axum::http::header::CACHE_CONTROL, "no-store".to_string()),
            ],
            axum::body::Body::from(bytes),
        )
            .into_response(),
        Err(error) => (StatusCode::BAD_GATEWAY, error.to_string()).into_response(),
    }
}

async fn input_handler(
    State(state): State<SharedState>,
    headers: HeaderMap,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    Json(body): Json<Value>,
) -> Response {
    let token_value = query
        .as_deref()
        .unwrap_or("")
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
        .map(|t| percent_decode(t));
    if !check_auth(&state, &headers, token_value.as_deref()) {
        return unauthorized();
    }
    let Some(handle) = state.engine_handle() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "no engine attached").into_response();
    };

    // Viewport updates share the endpoint; anything else is a page input event.
    if body.get("kind").and_then(Value::as_str) == Some("viewport") {
        let width = body.get("width").and_then(Value::as_u64).unwrap_or(800) as u32;
        let height = body.get("height").and_then(Value::as_u64).unwrap_or(600) as u32;
        let (tx, rx) = tokio::sync::oneshot::channel();
        if handle
            .send(EngineCommand::SetViewport {
                width,
                height,
                reply: tx,
            })
            .await
            .is_err()
        {
            return (StatusCode::BAD_GATEWAY, "browser service unavailable").into_response();
        }
        return match EngineHandle::await_reply(rx).await {
            Ok(()) => Json(json!({ "ok": true })).into_response(),
            Err(error) => (StatusCode::BAD_GATEWAY, error.to_string()).into_response(),
        };
    }

    let event: InputEvent = match serde_json::from_value(body) {
        Ok(event) => event,
        Err(error) => {
            return (StatusCode::BAD_REQUEST, format!("bad input event: {error}")).into_response();
        }
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    if handle
        .send(EngineCommand::Input { event, reply: tx })
        .await
        .is_err()
    {
        return (StatusCode::BAD_GATEWAY, "browser service unavailable").into_response();
    }
    match EngineHandle::await_reply(rx).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(error) => (StatusCode::BAD_GATEWAY, error.to_string()).into_response(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn health_reports_engine() {
        let state = Arc::new(AppState::new("/tmp/sol-server-tests", "sekrit".to_string()));
        let router = build_router(state);
        let response = tower::ServiceExt::oneshot(
            router,
            axum::http::Request::builder()
                .uri("/health")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn rpc_requires_token() {
        let state = Arc::new(AppState::new("/tmp/sol-server-tests2", "sekrit".to_string()));
        let router = build_router(state);
        let response = tower::ServiceExt::oneshot(
            router,
            axum::http::Request::builder()
                .uri("/rpc")
                .method("POST")
                .body(axum::body::Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn percent_decode_handles_plus_and_hex() {
        assert_eq!(percent_decode("a%20b+c"), "a b c");
        assert_eq!(percent_decode("plain"), "plain");
    }
}
