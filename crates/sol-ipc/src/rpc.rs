//! JSON-RPC 2.0 types and method dispatch onto the application stores.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sol_core::error::SolError;
use sol_core::ids::{BookmarkId, DownloadId, TabId, WindowId};
use sol_core::snapshots::SessionSnapshot;

use crate::state::{lock, AppState};

/// JSON-RPC 2.0 request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    #[serde(default = "default_jsonrpc")]
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

fn default_jsonrpc() -> String {
    "2.0".to_string()
}

/// JSON-RPC 2.0 error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
}

impl JsonRpcError {
    /// Invalid method name.
    pub fn method_not_found(method: &str) -> Self {
        Self {
            code: -32601,
            message: format!("method not found: {method}"),
        }
    }

    /// Parameters missing or malformed.
    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self {
            code: -32602,
            message: message.into(),
        }
    }

    /// Anything else (mapped from [`SolError`]).
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            code: -32603,
            message: message.into(),
        }
    }
}

impl From<SolError> for JsonRpcError {
    fn from(error: SolError) -> Self {
        match error {
            SolError::Invalid(message) => Self::invalid_params(message),
            other => Self::internal(other.to_string()),
        }
    }
}

/// JSON-RPC 2.0 response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    fn err(id: Value, error: JsonRpcError) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// Handles one request body: a single request object or a batch array.
pub fn handle_body(app: &AppState, body: Value) -> Value {
    match body {
        Value::Array(items) => Value::Array(items.into_iter().map(|item| handle_one(app, item)).collect()),
        other => handle_one(app, other),
    }
}

fn handle_one(app: &AppState, body: Value) -> Value {
    let request: JsonRpcRequest = match serde_json::from_value(body) {
        Ok(request) => request,
        Err(error) => {
            let response = JsonRpcResponse::err(Value::Null, JsonRpcError::invalid_params(error.to_string()));
            return serde_json::to_value(response).unwrap_or(Value::Null);
        }
    };
    let response = dispatch(app, &request);
    serde_json::to_value(response).unwrap_or(Value::Null)
}

/// Dispatches one parsed request against the stores.
pub fn dispatch(app: &AppState, request: &JsonRpcRequest) -> JsonRpcResponse {
    let id = request.id.clone();
    match run_method(app, request) {
        Ok(result) => JsonRpcResponse::ok(id, result),
        Err(error) => JsonRpcResponse::err(id, error),
    }
}

fn run_method(app: &AppState, request: &JsonRpcRequest) -> Result<Value, JsonRpcError> {
    let params = &request.params;
    match request.method.as_str() {
        "app.ping" => Ok(json!("pong")),
        "app.status" => {
            let engine = lock(&app.engine_status).clone();
            let uptime_ms = (chrono::Utc::now() - app.started_at).num_milliseconds().max(0);
            Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "engine": engine,
                "startedAt": app.started_at.to_rfc3339(),
                "uptimeMs": uptime_ms,
            }))
        }
        "tabs.list" => to_value(lock(&app.tabs).list_all()),
        "tabs.create" => {
            let window_id = match param_i64(params, "windowId") {
                Some(id) => WindowId::new(id),
                None => {
                    let mut windows = lock(&app.windows);
                    match windows.list().first() {
                        Some(window) => window.window_id,
                        None => windows.create(sol_core::snapshots::Bounds::default()),
                    }
                }
            };
            let url = param_str(params, "url").unwrap_or("");
            let activate = param_bool(params, "activate").unwrap_or(true);
            let tab_id = lock(&app.tabs).create(window_id, url, activate)?;
            Ok(json!({ "tabId": tab_id }))
        }
        "tabs.close" => {
            let tab_id = require_tab_id(params)?;
            lock(&app.tabs).close(tab_id)?;
            lock(&app.nav).remove(tab_id);
            Ok(Value::Null)
        }
        "tabs.activate" => {
            let tab_id = require_tab_id(params)?;
            lock(&app.tabs).activate(tab_id)?;
            Ok(Value::Null)
        }
        "tabs.move" => {
            let tab_id = require_tab_id(params)?;
            let index = param_u64(params, "index")
                .ok_or_else(|| JsonRpcError::invalid_params("missing 'index'"))? as u32;
            lock(&app.tabs).move_tab(tab_id, index)?;
            Ok(Value::Null)
        }
        "windows.list" => to_value(lock(&app.windows).list()),
        "windows.create" => {
            let window_id = lock(&app.windows).create(sol_core::snapshots::Bounds::default());
            Ok(json!({ "windowId": window_id }))
        }
        "windows.close" => {
            let window_id = WindowId::new(
                param_i64(params, "windowId")
                    .ok_or_else(|| JsonRpcError::invalid_params("missing 'windowId'"))?,
            );
            lock(&app.windows).close(window_id)?;
            Ok(Value::Null)
        }
        "nav.state" => {
            let tab_id = require_tab_id(params)?;
            match lock(&app.nav).frame(tab_id) {
                Some(frame) => to_value(frame),
                None => Err(JsonRpcError::from(SolError::NotFound(format!("tab {tab_id}")))),
            }
        }
        "bookmarks.children" => {
            let parent = param_u64(params, "parentId")
                .map(|id| BookmarkId::new(id))
                .unwrap_or_else(|| lock(&app.bookmarks).root_id());
            to_value(lock(&app.bookmarks).children(parent))
        }
        "bookmarks.add" => {
            let parent = param_u64(params, "parentId")
                .map(BookmarkId::new)
                .ok_or_else(|| JsonRpcError::invalid_params("missing 'parentId'"))?;
            let title = param_str(params, "title").unwrap_or("");
            let mut bookmarks = lock(&app.bookmarks);
            let id = match param_str(params, "url") {
                Some(url) => bookmarks.add_url(parent, title, url)?,
                None => bookmarks.add_folder(parent, title)?,
            };
            Ok(json!({ "bookmarkId": id }))
        }
        "bookmarks.search" => {
            let query = param_str(params, "query").unwrap_or("");
            to_value(lock(&app.bookmarks).search(query))
        }
        "history.recent" => {
            let limit = param_u64(params, "limit").unwrap_or(20).min(200) as usize;
            to_value(lock(&app.history).recent(limit))
        }
        "history.search" => {
            let query = param_str(params, "query").unwrap_or("");
            let limit = param_u64(params, "limit").unwrap_or(20).min(200) as usize;
            to_value(lock(&app.history).search(query, limit))
        }
        "history.deleteUrl" => {
            let url = param_str(params, "url")
                .ok_or_else(|| JsonRpcError::invalid_params("missing 'url'"))?;
            let removed = lock(&app.history).delete_url(url);
            Ok(json!({ "removed": removed }))
        }
        "downloads.list" => to_value(lock(&app.downloads).list()),
        "settings.get" => to_value(lock(&app.settings).get()),
        "settings.set" => {
            let key = param_str(params, "key")
                .ok_or_else(|| JsonRpcError::invalid_params("missing 'key'"))?;
            let value = params
                .get("value")
                .ok_or_else(|| JsonRpcError::invalid_params("missing 'value'"))?;
            apply_setting(app, key, value)
        }
        "profiles.list" => to_value(lock(&app.profiles).list()),
        "session.status" => {
            let session = lock(&app.session);
            let recently = lock(&app.recently_closed);
            Ok(json!({
                "exitedCleanly": session.exited_cleanly(),
                "hasSession": session.restore().is_some(),
                "recentlyClosed": recently.len(),
            }))
        }
        other => Err(JsonRpcError::method_not_found(other)),
    }
}

fn apply_setting(app: &AppState, key: &str, value: &Value) -> Result<Value, JsonRpcError> {
    use sol_settings::{StartupMode, ThemeMode};
    let mut settings = lock(&app.settings);
    match key {
        "theme" => {
            let mode = match value.as_str() {
                Some("light") => ThemeMode::Light,
                Some("dark") => ThemeMode::Dark,
                Some("system") => ThemeMode::System,
                _ => return Err(JsonRpcError::invalid_params("theme: light|dark|system")),
            };
            settings.set_theme(mode);
        }
        "searchEngine" => {
            let template = value
                .as_str()
                .ok_or_else(|| JsonRpcError::invalid_params("searchEngine: string"))?;
            settings.set_search_engine(template)?;
        }
        "startup" => {
            let mode = match value.as_str() {
                Some("newTab") => StartupMode::NewTab,
                Some("restore") => StartupMode::RestoreSession,
                Some("custom") => StartupMode::Custom,
                _ => return Err(JsonRpcError::invalid_params("startup: newTab|restore|custom")),
            };
            settings.set_startup_mode(mode);
        }
        "downloadsDir" => {
            let dir = value.as_str().unwrap_or("");
            settings.set_downloads_dir(dir);
        }
        "askEachTime" => settings.set_ask_each_time(value.as_bool().unwrap_or(false)),
        "bookmarksBar" => settings.set_bookmarks_bar_visible(value.as_bool().unwrap_or(false)),
        "doNotTrack" => settings.set_do_not_track(value.as_bool().unwrap_or(false)),
        "blockTrackers" => settings.set_block_trackers(value.as_bool().unwrap_or(false)),
        other => return Err(JsonRpcError::invalid_params(format!("unknown setting: {other}"))),
    }
    Ok(json!({ "applied": key }))
}

/// Builds a `SessionSnapshot` from the live tab/window stores (shutdown path).
pub fn capture_session(app: &AppState, now_ms: i64) -> SessionSnapshot {
    SessionSnapshot {
        saved_at_ms: now_ms,
        windows: lock(&app.windows).list(),
        tabs: lock(&app.tabs).list_all(),
        groups: lock(&app.tabs).list_groups_all(),
    }
}

fn to_value<T: Serialize>(value: T) -> Result<Value, JsonRpcError> {
    serde_json::to_value(value).map_err(|e| JsonRpcError::internal(e.to_string()))
}

fn param_str<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params.get(key).and_then(Value::as_str)
}

fn param_u64(params: &Value, key: &str) -> Option<u64> {
    params.get(key).and_then(Value::as_u64)
}

fn param_i64(params: &Value, key: &str) -> Option<i64> {
    params.get(key).and_then(Value::as_i64)
}

fn param_bool(params: &Value, key: &str) -> Option<bool> {
    params.get(key).and_then(Value::as_bool)
}

fn require_tab_id(params: &Value) -> Result<TabId, JsonRpcError> {
    Ok(TabId::new(
        param_u64(params, "tabId")
            .ok_or_else(|| JsonRpcError::invalid_params("missing 'tabId'"))? as u32,
    ))
}

/// Downcasts a download id from params (used by future download verbs).
#[allow(dead_code)]
fn require_download_id(params: &Value) -> Result<DownloadId, JsonRpcError> {
    Ok(DownloadId::new(
        param_u64(params, "downloadId")
            .ok_or_else(|| JsonRpcError::invalid_params("missing 'downloadId'"))?,
    ))
}
