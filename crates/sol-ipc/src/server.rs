//! axum HTTP/WS service exposing the application stores.

use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::rpc;
use crate::state::{lock, AppState};

/// Builds the IPC router. `AppState` travels as `Arc` so the caller can keep a
/// handle for the shutdown path.
pub fn router(app: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/rpc", post(rpc))
        .route("/events", get(events))
        .with_state(app)
}

/// Liveness probe: open (no token) so process supervisors can poll it.
async fn health(State(app): State<Arc<AppState>>) -> Json<Value> {
    let engine = lock(&app.engine_status).clone();
    Json(json!({
        "status": "ok",
        "service": "sol-ipc",
        "version": env!("CARGO_PKG_VERSION"),
        "engine": engine,
    }))
}

/// JSON-RPC 2.0 endpoint (single request or batch array).
async fn rpc(
    State(app): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if !authorized(&headers, &app.token) {
        return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    }
    Json(rpc::handle_body(&app, body)).into_response()
}

/// WebSocket event stream. M1 sends a connected notice and answers protocol
/// pings; model events are wired in at M2 when the engine loop runs.
async fn events(
    State(app): State<Arc<AppState>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !authorized(&headers, &app.token) {
        return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    }
    ws.on_upgrade(socket_loop)
}

async fn socket_loop(mut socket: WebSocket) {
    if socket
        .send(Message::Text(r#"{"type":"connected"}"#.into()))
        .await
        .is_err()
    {
        return;
    }
    while let Some(message) = socket.recv().await {
        match message {
            Ok(Message::Ping(payload)) => {
                if socket.send(Message::Pong(payload)).await.is_err() {
                    break;
                }
            }
            Ok(Message::Close(_)) | Err(_) => break,
            _ => {}
        }
    }
}

fn authorized(headers: &HeaderMap, token: &str) -> bool {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        == Some(token)
}
