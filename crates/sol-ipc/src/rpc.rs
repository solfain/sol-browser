//! JSON-RPC method dispatch for the IPC endpoint.
//!
//! Engine-bound operations (`tabs.create/close/activate`, `nav.*`,
//! `windows.create`) are forwarded to the browser service via
//! [`crate::engine::EngineCommand`] when an engine is attached, with pure
//! model fallbacks otherwise. Store operations act directly on the domain
//! models.

use std::sync::Arc;

use serde_json::{json, Value};
use sol_core::error::SolError;
use sol_core::ids::{BookmarkId, TabId, WindowId};
use sol_core::snapshots::Bounds;
use sol_settings::{StartupMode, ThemeMode};
use sol_tabs::TabChanges;

use crate::engine::{EngineCommand, EngineHandle, NavStateDto};
use crate::state::AppState;

/// A JSON-RPC error object.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    /// -32602: invalid params.
    pub fn invalid_params(message: &str) -> Self {
        Self {
            code: -32602,
            message: message.to_string(),
        }
    }
    /// -32601: method not found.
    pub fn method_not_found(method: &str) -> Self {
        Self {
            code: -32601,
            message: format!("method not found: {method}"),
        }
    }
    /// -32000: execution error.
    pub fn internal(message: impl ToString) -> Self {
        Self {
            code: -32000,
            message: message.to_string(),
        }
    }
}

type RpcResult = Result<Value, RpcError>;

fn param_u32(params: &Value, key: &str) -> Result<u32, RpcError> {
    params
        .get(key)
        .and_then(Value::as_u64)
        .map(|v| v as u32)
        .ok_or_else(|| RpcError::invalid_params(&format!("missing or invalid '{key}'")))
}

fn param_str<'a>(params: &'a Value, key: &str) -> Result<&'a str, RpcError> {
    params
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::invalid_params(&format!("missing or invalid '{key}'")))
}

fn tab_id_of(params: &Value) -> Result<TabId, RpcError> {
    param_u32(params, "tab_id").map(TabId::new)
}

fn to_rpc_error(error: SolError) -> RpcError {
    RpcError::internal(error.to_string())
}

/// The window tabs are created in when no engine attaches its own.
fn default_window(app: &Arc<AppState>) -> Result<WindowId, RpcError> {
    let mut windows = app.windows.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(window) = windows.focused() {
        return Ok(window.window_id);
    }
    if let Some(window) = windows.list().first() {
        return Ok(window.window_id);
    }
    Ok(windows.create(Bounds {
        x: 80,
        y: 60,
        width: 1280,
        height: 800,
    }))
}

/// Engine-backed call helper.
async fn engine_call<T>(
    handle: &EngineHandle,
    build: impl FnOnce(tokio::sync::oneshot::Sender<Result<T, SolError>>) -> EngineCommand,
) -> Result<T, RpcError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // Bounded enqueue: a saturated browser service must surface an error,
    // never hang the HTTP handler.
    let command = build(tx);
    match tokio::time::timeout(std::time::Duration::from_secs(5), handle.send(command)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return Err(to_rpc_error(error)),
        Err(_) => {
            return Err(RpcError::internal(
                "browser service command queue is saturated (5s)",
            ));
        }
    }
    EngineHandle::await_reply(rx).await.map_err(to_rpc_error)
}

fn theme_name(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "system",
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    }
}

fn startup_name(mode: StartupMode) -> &'static str {
    match mode {
        StartupMode::NewTab => "new_tab",
        StartupMode::RestoreSession => "restore_session",
        StartupMode::Custom => "custom",
    }
}

fn search_engine_name(template: &str) -> &'static str {
    if template.contains("duckduckgo") {
        "duckduckgo"
    } else if template.contains("google") {
        "google"
    } else if template.contains("bing") {
        "bing"
    } else {
        "custom"
    }
}

fn search_engine_template(name: &str) -> &'static str {
    match name {
        "google" => "https://www.google.com/search?q={query}",
        "bing" => "https://www.bing.com/search?q={query}",
        _ => "https://duckduckgo.com/?q={query}",
    }
}

/// Runs one method against the application state.
pub async fn run_method(app: &Arc<AppState>, method: &str, params: &Value) -> RpcResult {
    let engine = app.engine_handle();
    match method {
        // ---------------- app / engine ----------------
        "app.status" => {
            let status = app
                .engine_status
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            let tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
            Ok(json!({
                "version": "0.1.0",
                "stage": 3,
                "engine_status": status,
                "engine_attached": engine.is_some(),
                "started_at": app.started_at.to_rfc3339(),
                "tabs": tabs.list_all().len(),
            }))
        }
        "engine.status" => {
            let status = app
                .engine_status
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            Ok(json!({ "status": status, "attached": engine.is_some() }))
        }

        // ---------------- tabs ----------------
        "tabs.list" => {
            let tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
            Ok(serde_json::to_value(tabs.list_all()).unwrap_or_else(|_| json!([])))
        }
        "tabs.get" => {
            let id = param_u32(params, "id").map(TabId::new)?;
            let tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
            match tabs.get(id) {
                Some(tab) => serde_json::to_value(tab).map_err(RpcError::internal),
                None => Err(RpcError::internal(format!("no tab {id}"))),
            }
        }
        "tabs.active_id" => {
            let tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
            Ok(tabs
                .list_all()
                .into_iter()
                .find(|t| t.is_active)
                .map(|t| json!(t.tab_id.get()))
                .unwrap_or(Value::Null))
        }
        "tabs.create" => {
            let url = params.get("url").and_then(Value::as_str).unwrap_or("").to_string();
            let activate = params.get("activate").and_then(Value::as_bool).unwrap_or(true);
            if let Some(handle) = &engine {
                let id = engine_call(handle, |reply| EngineCommand::CreateTab {
                    url,
                    activate,
                    reply,
                })
                .await?;
                let tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
                match tabs.get(id) {
                    Some(tab) => serde_json::to_value(tab).map_err(RpcError::internal),
                    None => Err(RpcError::internal("created tab vanished".to_string())),
                }
            } else {
                let window_id = default_window(app)?;
                let mut tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
                let id = tabs.create(window_id, &url, activate).map_err(to_rpc_error)?;
                let snapshot = tabs.get(id).cloned();
                drop(tabs);
                app.publish(&json!({ "type": "state" }).to_string());
                match snapshot {
                    Some(tab) => serde_json::to_value(tab).map_err(RpcError::internal),
                    None => Err(RpcError::internal("created tab vanished".to_string())),
                }
            }
        }
        "tabs.close" => {
            let id = param_u32(params, "id").map(TabId::new)?;
            if let Some(handle) = &engine {
                engine_call(handle, |reply| EngineCommand::CloseTab { tab_id: id, reply }).await?;
                Ok(json!({ "closed": id }))
            } else {
                let mut tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
                let snapshot = tabs.get(id).cloned();
                tabs.close(id).map_err(to_rpc_error)?;
                drop(tabs);
                if let Some(tab) = snapshot {
                    app.recently_closed
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .push(sol_state::ClosedItem::Tab(tab));
                }
                app.publish(&json!({ "type": "state" }).to_string());
                Ok(json!({ "closed": id }))
            }
        }
        "tabs.activate" => {
            let id = param_u32(params, "id").map(TabId::new)?;
            if let Some(handle) = &engine {
                engine_call(handle, |reply| EngineCommand::ActivateTab { tab_id: id, reply })
                    .await?;
            } else {
                let mut tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
                tabs.activate(id).map_err(to_rpc_error)?;
                drop(tabs);
                app.publish(&json!({ "type": "state" }).to_string());
            }
            Ok(json!({ "active": id }))
        }
        "tabs.move" => {
            let tab_id = param_u32(params, "tab_id").map(TabId::new)?;
            let index = param_u32(params, "index")?;
            let mut tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
            tabs.move_tab(tab_id, index).map_err(to_rpc_error)?;
            Ok(json!({ "moved": tab_id, "index": index }))
        }
        "tabs.update" => {
            let id = param_u32(params, "id").map(TabId::new)?;
            let mut tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
            let changes = TabChanges {
                url: params.get("url").and_then(Value::as_str).map(String::from),
                title: params.get("title").and_then(Value::as_str).map(String::from),
                is_loading: params.get("is_loading").and_then(Value::as_bool),
                load_progress: params.get("load_progress").and_then(Value::as_f64),
            };
            tabs.update(id, changes).map_err(to_rpc_error)?;
            Ok(json!({ "updated": id }))
        }

        // ---------------- navigation (engine-backed) ----------------
        "nav.goto" => {
            let tab_id = tab_id_of(params)?;
            let url = param_str(params, "url")?.to_string();
            if let Some(handle) = &engine {
                engine_call(handle, |reply| EngineCommand::Goto { tab_id, url, reply }).await?;
            } else {
                let mut tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
                tabs.update(
                    tab_id,
                    TabChanges {
                        url: Some(url),
                        ..Default::default()
                    },
                )
                .map_err(to_rpc_error)?;
                drop(tabs);
                app.publish(&json!({ "type": "state" }).to_string());
            }
            Ok(json!({ "ok": true }))
        }
        "nav.back" | "nav.forward" | "nav.reload" | "nav.stop" => {
            let tab_id = tab_id_of(params)?;
            let Some(handle) = &engine else {
                return Err(RpcError::internal(
                    "no engine attached: navigation requires a running engine",
                ));
            };
            let reply_value = match method {
                "nav.back" => {
                    let url = engine_call(handle, |reply| EngineCommand::Back { tab_id, reply }).await?;
                    json!({ "url": url })
                }
                "nav.forward" => {
                    let url = engine_call(handle, |reply| EngineCommand::Forward { tab_id, reply }).await?;
                    json!({ "url": url })
                }
                "nav.reload" => {
                    engine_call(handle, |reply| EngineCommand::Reload { tab_id, reply }).await?;
                    json!({ "ok": true })
                }
                _ => {
                    engine_call(handle, |reply| EngineCommand::Stop { tab_id, reply }).await?;
                    json!({ "ok": true })
                }
            };
            Ok(reply_value)
        }
        "nav.state" => {
            let tab_id = tab_id_of(params)?;
            match &engine {
                Some(handle) => {
                    let state: NavStateDto =
                        engine_call(handle, |reply| EngineCommand::NavState { tab_id, reply }).await?;
                    serde_json::to_value(state).map_err(RpcError::internal)
                }
                None => {
                    let tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner());
                    match tabs.get(tab_id) {
                        Some(tab) => Ok(json!({
                            "url": tab.url,
                            "is_loading": tab.is_loading,
                            "can_go_back": false,
                            "can_go_forward": false,
                        })),
                        None => Err(RpcError::internal(format!("no tab {tab_id}"))),
                    }
                }
            }
        }

        // ---------------- windows ----------------
        "windows.list" => {
            let windows = app.windows.lock().unwrap_or_else(|p| p.into_inner());
            Ok(serde_json::to_value(windows.list()).unwrap_or_else(|_| json!([])))
        }
        "windows.create" => {
            let activate = params.get("activate").and_then(Value::as_bool).unwrap_or(true);
            if let Some(handle) = &engine {
                let id = engine_call(handle, |reply| EngineCommand::NewWindow { reply }).await?;
                Ok(json!({ "window_id": id.get(), "engine": true, "activate": activate }))
            } else {
                let mut windows = app.windows.lock().unwrap_or_else(|p| p.into_inner());
                let id = windows.create(Bounds {
                    x: 120,
                    y: 80,
                    width: 1280,
                    height: 800,
                });
                if activate {
                    windows.activate(id);
                }
                Ok(json!({ "window_id": id.get(), "engine": false }))
            }
        }

        // ---------------- bookmarks ----------------
        "bookmarks.list" => {
            let store = app.bookmarks.lock().unwrap_or_else(|p| p.into_inner());
            // Flatten the tree (depth-first) for the UI list.
            let mut out = Vec::new();
            let mut stack = vec![store.root_id()];
            while let Some(parent) = stack.pop() {
                for node in store.children(parent) {
                    if node.is_folder {
                        stack.push(node.id);
                    }
                    out.push(node);
                }
            }
            Ok(serde_json::to_value(out).unwrap_or_else(|_| json!([])))
        }
        "bookmarks.add" => {
            let url = param_str(params, "url")?.to_string();
            let title = params
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut store = app.bookmarks.lock().unwrap_or_else(|p| p.into_inner());
            let parent = store.root_id();
            let id = store.add_url(parent, &title, &url).map_err(to_rpc_error)?;
            Ok(json!({ "id": id }))
        }
        "bookmarks.remove" => {
            let id = params
                .get("id")
                .and_then(Value::as_u64)
                .map(BookmarkId::new)
                .ok_or_else(|| RpcError::invalid_params("missing or invalid 'id'"))?;
            let mut store = app.bookmarks.lock().unwrap_or_else(|p| p.into_inner());
            store.remove(id).map_err(to_rpc_error)?;
            Ok(json!({ "removed": true }))
        }

        // ---------------- history ----------------
        "history.recent" => {
            let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
            let store = app.history.lock().unwrap_or_else(|p| p.into_inner());
            Ok(serde_json::to_value(store.recent(limit)).unwrap_or_else(|_| json!([])))
        }
        "history.search" => {
            let query = params.get("query").and_then(Value::as_str).unwrap_or("");
            let limit = params.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
            let store = app.history.lock().unwrap_or_else(|p| p.into_inner());
            Ok(serde_json::to_value(store.search(query, limit)).unwrap_or_else(|_| json!([])))
        }
        "history.delete_url" => {
            let url = param_str(params, "url")?;
            let mut store = app.history.lock().unwrap_or_else(|p| p.into_inner());
            let deleted = store.delete_url(url);
            Ok(json!({ "deleted": deleted }))
        }

        // ---------------- settings ----------------
        "settings.get" => {
            let store = app.settings.lock().unwrap_or_else(|p| p.into_inner());
            let settings = store.get();
            let key = params.get("key").and_then(Value::as_str);
            match key {
                Some("theme") => Ok(json!(theme_name(settings.appearance.theme))),
                Some("searchEngine") => Ok(json!(search_engine_name(
                    &settings.search.engine_url_template
                ))),
                Some(k) => Err(RpcError::invalid_params(&format!("unknown setting '{k}'"))),
                None => Ok(json!({
                    "theme": theme_name(settings.appearance.theme),
                    "searchEngine": search_engine_name(&settings.search.engine_url_template),
                    "searchTemplate": settings.search.engine_url_template,
                    "startupMode": startup_name(settings.startup.mode),
                    "downloadsDir": settings.downloads.directory,
                    "askWhereToSave": settings.downloads.ask_each_time,
                    "bookmarksBarVisible": settings.bookmarks_bar.visible,
                    "doNotTrack": settings.privacy.do_not_track,
                    "blockTrackers": settings.privacy.block_trackers,
                })),
            }
        }
        "settings.set" => {
            let key = param_str(params, "key")?;
            let value = params.get("value").cloned().unwrap_or(Value::Null);
            {
                let mut store = app.settings.lock().unwrap_or_else(|p| p.into_inner());
                match key {
                    "theme" => {
                        let mode = match value.as_str().unwrap_or("system") {
                            "light" => ThemeMode::Light,
                            "dark" => ThemeMode::Dark,
                            _ => ThemeMode::System,
                        };
                        store.set_theme(mode);
                    }
                    "searchEngine" => {
                        let name = value.as_str().unwrap_or("duckduckgo");
                        // Accept either a preset name or a full `{query}` template.
                        let template = if name.contains("{query}") {
                            name.to_string()
                        } else {
                            search_engine_template(name).to_string()
                        };
                        store.set_search_engine(&template).map_err(to_rpc_error)?;
                    }
                    "startupMode" => {
                        let mode = match value.as_str().unwrap_or("new_tab") {
                            "restore_session" => StartupMode::RestoreSession,
                            "custom" => StartupMode::Custom,
                            _ => StartupMode::NewTab,
                        };
                        store.set_startup_mode(mode);
                    }
                    "downloadsDir" => {
                        let v = value.as_str().unwrap_or("");
                        store.set_downloads_dir(v);
                    }
                    "askWhereToSave" => store.set_ask_each_time(value.as_bool().unwrap_or(false)),
                    "bookmarksBarVisible" => {
                        store.set_bookmarks_bar_visible(value.as_bool().unwrap_or(false));
                    }
                    "doNotTrack" => store.set_do_not_track(value.as_bool().unwrap_or(false)),
                    "blockTrackers" => store.set_block_trackers(value.as_bool().unwrap_or(false)),
                    other => {
                        return Err(RpcError::invalid_params(&format!("unknown setting '{other}'")));
                    }
                }
            }
            app.publish(&json!({ "type": "settings" }).to_string());
            Ok(json!({ "ok": true }))
        }

        // ---------------- profiles / session / downloads ----------------
        "profiles.current" => {
            let mgr = app.profiles.lock().unwrap_or_else(|p| p.into_inner());
            match mgr.current() {
                Some(profile) => serde_json::to_value(profile).map_err(RpcError::internal),
                None => Ok(Value::Null),
            }
        }
        "profiles.create" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("Profile");
            let mut mgr = app.profiles.lock().unwrap_or_else(|p| p.into_inner());
            let profile = mgr
                .create(name, chrono::Utc::now().timestamp_millis())
                .map_err(to_rpc_error)?;
            serde_json::to_value(profile).map_err(RpcError::internal)
        }
        "profiles.list" => {
            let mgr = app.profiles.lock().unwrap_or_else(|p| p.into_inner());
            Ok(serde_json::to_value(mgr.list()).unwrap_or_else(|_| json!([])))
        }
        "session.save" => {
            let snapshot = capture_session(app, chrono::Utc::now().timestamp_millis());
            let mut session = app.session.lock().unwrap_or_else(|p| p.into_inner());
            session.save(snapshot);
            Ok(json!({ "ok": true }))
        }
        "downloads.list" => {
            let model = app.downloads.lock().unwrap_or_else(|p| p.into_inner());
            Ok(serde_json::to_value(model.list()).unwrap_or_else(|_| json!([])))
        }

        other => Err(RpcError::method_not_found(other)),
    }
}

/// Captures the current window/tab/group state as a restorable session.
pub fn capture_session(app: &Arc<AppState>, saved_at_ms: i64) -> sol_core::snapshots::SessionSnapshot {
    let windows = app.windows.lock().unwrap_or_else(|p| p.into_inner()).list();
    let tabs = app.tabs.lock().unwrap_or_else(|p| p.into_inner()).list_all();
    let groups = app
        .tabs
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .list_groups_all();
    sol_core::snapshots::SessionSnapshot {
        saved_at_ms,
        windows,
        tabs,
        groups,
    }
}

/// Parses an incoming request body (`{id, method, params}` per JSON-RPC 2.0).
pub fn parse_body(body: &str) -> Result<(Option<Value>, String, Value), RpcError> {
    let value: Value =
        serde_json::from_str(body).map_err(|e| RpcError::invalid_params(&format!("bad json: {e}")))?;
    let id = value.get("id").cloned();
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::invalid_params("missing 'method'"))?
        .to_string();
    let params = value.get("params").cloned().unwrap_or_else(|| json!({}));
    Ok((id, method, params))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn test_app() -> Arc<AppState> {
        Arc::new(AppState::new("/tmp/sol-rpc-tests", "tok".to_string()))
    }

    #[tokio::test]
    async fn list_empty_tabs() {
        let app = test_app();
        let result = run_method(&app, "tabs.list", &json!({})).await.unwrap();
        assert_eq!(result, json!([]));
    }

    #[tokio::test]
    async fn create_activate_and_close_round_trip() {
        let app = test_app();
        let created = run_method(&app, "tabs.create", &json!({ "url": "https://example.com" }))
            .await
            .unwrap();
        let id = created["tab_id"].as_u64().unwrap() as u32;
        run_method(&app, "tabs.activate", &json!({ "id": id }))
            .await
            .unwrap();
        let active = run_method(&app, "tabs.active_id", &json!({})).await.unwrap();
        assert_eq!(active, json!(id));
        run_method(&app, "tabs.close", &json!({ "id": id })).await.unwrap();
        let after = run_method(&app, "tabs.list", &json!({})).await.unwrap();
        assert_eq!(after, json!([]));
    }

    #[tokio::test]
    async fn nav_without_engine_is_honest() {
        let app = test_app();
        let created = run_method(&app, "tabs.create", &json!({ "url": "https://example.com" }))
            .await
            .unwrap();
        let id = created["tab_id"].as_u64().unwrap();
        let err = run_method(&app, "nav.back", &json!({ "tab_id": id })).await;
        assert!(err.is_err(), "nav.back must not pretend to work without an engine");
    }

    #[tokio::test]
    async fn settings_round_trip() {
        let app = test_app();
        run_method(&app, "settings.set", &json!({ "key": "theme", "value": "dark" }))
            .await
            .unwrap();
        let got = run_method(&app, "settings.get", &json!({ "key": "theme" }))
            .await
            .unwrap();
        assert_eq!(got, json!("dark"));
    }

    #[tokio::test]
    async fn parse_body_shape() {
        let (id, method, params) =
            parse_body(r#"{"id": 7, "method": "tabs.list", "params": {"x": 1}}"#).unwrap();
        assert_eq!(id, Some(json!(7)));
        assert_eq!(method, "tabs.list");
        assert_eq!(params["x"], json!(1));
    }
}
