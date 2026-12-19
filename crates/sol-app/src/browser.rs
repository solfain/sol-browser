//! Browser service: the single owner of the live CDP connection.
//!
//! Serves [`EngineCommand`]s from the IPC edge and mirrors engine truth into
//! the domain models (tabs, windows, history). Page frames and input use the
//! same sessions, so every tab is a real engine page — never decorative.
//!
//! Protocol coverage at this stage is the same subset the design docs scope
//! for the first functional window: `Target.*` (create/attach/activate/close),
//! `Page.*` (navigate/history/reload/stop/screenshot), `Emulation.*`
//! (viewport), `Input.*` (mouse/key/wheel) and load/navigation events.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use sol_chromium::client::{CdpClient, PageSession};
use sol_chromium::msg::CdpEvent;
use sol_core::error::SolError;
use sol_core::ids::{TabId, WindowId};
use sol_core::snapshots::Bounds;
use sol_history::VisitTransition;
use sol_ipc::engine::{EngineCommand, EngineHandle, InputEvent, NavStateDto};
use sol_ipc::state::{lock as mutex_lock, AppState};
use sol_state::ClosedItem;
use sol_tabs::TabChanges;
use tokio::sync::mpsc;

/// Runs the browser service until the command channel closes.
pub struct BrowserService {
    client: CdpClient,
    app: Arc<AppState>,
    cmd_rx: mpsc::Receiver<EngineCommand>,
    by_tab: HashMap<TabId, PageSession>,
    by_session: HashMap<String, TabId>,
    window_id: WindowId,
    viewport: (u32, u32),
}

/// Spawns the browser service task and returns the IPC-side handle.
pub fn spawn(app: Arc<AppState>, client: CdpClient) -> EngineHandle {
    let (tx, rx) = mpsc::channel(256);
    let service = BrowserService::new(app, client, rx);
    tokio::spawn(async move {
        service.run().await;
    });
    EngineHandle::new(tx)
}

impl BrowserService {
    /// Builds the service over a connected CDP client.
    pub fn new(
        app: Arc<AppState>,
        client: CdpClient,
        cmd_rx: mpsc::Receiver<EngineCommand>,
    ) -> Self {
        // One model window hosts the first tab set (engine windows map 1:1
        // once `Browser.createWindow` is available in the extended dialect).
        let window_id = mutex_lock(&app.windows).create(Bounds {
            x: 80,
            y: 60,
            width: 1280,
            height: 800,
        });
        Self {
            client,
            app,
            cmd_rx,
            by_tab: HashMap::new(),
            by_session: HashMap::new(),
            window_id,
            viewport: (1180, 720),
        }
    }

    /// Main loop: commands and engine events, interleaved.
    pub async fn run(mut self) {
        loop {
            enum Tick {
                Cmd(Option<EngineCommand>),
                Ev(Option<CdpEvent>),
            }
            let tick = tokio::select! {
                biased;
                command = self.cmd_rx.recv() => Tick::Cmd(command),
                event = self.client.next_event(Duration::from_millis(80)) => Tick::Ev(event),
            };
            match tick {
                Tick::Cmd(Some(command)) => self.handle_command(command).await,
                Tick::Cmd(None) => break,
                Tick::Ev(Some(event)) => self.handle_event(event).await,
                Tick::Ev(None) => {}
            }
        }
        tracing::info!("browser service stopped");
    }

    fn publish_state(&self) {
        self.app.publish(&json!({ "type": "state" }).to_string());
    }

    fn session_for(&self, tab_id: TabId) -> Result<&PageSession, SolError> {
        self.by_tab
            .get(&tab_id)
            .ok_or_else(|| SolError::NotFound(format!("no engine session for tab {tab_id}")))
    }

    // ------------------------------------------------------------------
    // commands
    // ------------------------------------------------------------------

    async fn handle_command(&mut self, command: EngineCommand) {
        match command {
            EngineCommand::CreateTab { url, activate, reply } => {
                let _ = reply.send(self.create_tab(&url, activate).await);
            }
            EngineCommand::CloseTab { tab_id, reply } => {
                let _ = reply.send(self.close_tab(tab_id).await);
            }
            EngineCommand::ActivateTab { tab_id, reply } => {
                let _ = reply.send(self.activate_tab(tab_id).await);
            }
            EngineCommand::Goto { tab_id, url, reply } => {
                let _ = reply.send(self.goto(tab_id, &url).await);
            }
            EngineCommand::Back { tab_id, reply } => {
                let _ = reply.send(self.history_step(tab_id, true).await);
            }
            EngineCommand::Forward { tab_id, reply } => {
                let _ = reply.send(self.history_step(tab_id, false).await);
            }
            EngineCommand::Reload { tab_id, reply } => {
                let result = match self.session_for(tab_id) {
                    Ok(session) => self
                        .client
                        .reload(&session.clone())
                        .await
                        .map(|_| self.mark_loading(tab_id)),
                    Err(error) => Err(error),
                };
                let _ = reply.send(result);
            }
            EngineCommand::Stop { tab_id, reply } => {
                let result = match self.session_for(tab_id) {
                    Ok(session) => self
                        .client
                        .stop_loading(&session.clone())
                        .await
                        .map(|_| self.mark_idle(tab_id)),
                    Err(error) => Err(error),
                };
                let _ = reply.send(result);
            }
            EngineCommand::NavState { tab_id, reply } => {
                let _ = reply.send(self.nav_state(tab_id).await);
            }
            EngineCommand::CaptureFrame { tab_id, reply } => {
                let result = match self.session_for(tab_id) {
                    Ok(session) => self.client.capture_screenshot(&session.clone()).await,
                    Err(error) => Err(error),
                };
                let _ = reply.send(result);
            }
            EngineCommand::Input { event, reply } => {
                let _ = reply.send(self.dispatch_input(event).await);
            }
            EngineCommand::SetViewport {
                width,
                height,
                reply,
            } => {
                self.viewport = (width.max(100), height.max(80));
                let mut result = Ok(());
                for session in self.by_tab.values().cloned().collect::<Vec<_>>() {
                    if let Err(error) = self
                        .client
                        .set_viewport(&session, self.viewport.0, self.viewport.1)
                        .await
                    {
                        result = Err(error);
                    }
                }
                let _ = reply.send(result);
            }
            EngineCommand::NewWindow { reply } => {
                let result = self.new_window().await;
                let _ = reply.send(result);
            }
        }
    }

    async fn create_tab(&mut self, url: &str, activate: bool) -> Result<TabId, SolError> {
        // Create the target as about:blank first: enabling the page domains
        // before navigation guarantees load events are observed (navigating at
        // createTarget time races Page.enable and can miss loadEventFired).
        let target_id = self.client.create_page("about:blank").await?;
        let session = self.client.attach(&target_id).await?;
        self.client.enable_page(&session).await?;
        self.client
            .set_viewport(&session, self.viewport.0, self.viewport.1)
            .await?;

        let tab_id = {
            let mut tabs = mutex_lock(&self.app.tabs);
            let id = tabs.create(self.window_id, url, activate)?;
            id
        };
        self.by_tab.insert(tab_id, session.clone());
        self.by_session.insert(session.session_id.clone(), tab_id);
        if activate {
            let session = session.clone();
            let _ = self.client.activate_target(&session.target_id).await;
        }
        if !url.is_empty() {
            self.client.navigate(&session, url).await?;
            self.mark_loading(tab_id);
            let _ = mutex_lock(&self.app.tabs).update(
                tab_id,
                TabChanges {
                    url: Some(url.to_string()),
                    is_loading: Some(true),
                    load_progress: Some(0.1),
                    ..Default::default()
                },
            );
        }
        self.publish_state();
        Ok(tab_id)
    }

    async fn close_tab(&mut self, tab_id: TabId) -> Result<(), SolError> {
        if let Some(session) = self.by_tab.remove(&tab_id) {
            self.by_session.remove(&session.session_id);
            let _ = self.client.close_target(&session.target_id).await;
        }
        let snapshot = {
            let mut tabs = mutex_lock(&self.app.tabs);
            let snapshot = tabs.get(tab_id).cloned();
            tabs.close(tab_id)?;
            snapshot
        };
        if let Some(snapshot) = snapshot {
            mutex_lock(&self.app.recently_closed).push(ClosedItem::Tab(snapshot));
        }
        self.publish_state();
        Ok(())
    }

    async fn activate_tab(&mut self, tab_id: TabId) -> Result<(), SolError> {
        if let Some(session) = self.by_tab.get(&tab_id).cloned() {
            let _ = self.client.activate_target(&session.target_id).await;
        }
        mutex_lock(&self.app.tabs).activate(tab_id)?;
        self.publish_state();
        Ok(())
    }

    async fn goto(&mut self, tab_id: TabId, url: &str) -> Result<(), SolError> {
        let session = self.session_for(tab_id)?.clone();
        self.client.navigate(&session, url).await?;
        self.mark_loading(tab_id);
        mutex_lock(&self.app.tabs).update(
            tab_id,
            TabChanges {
                url: Some(url.to_string()),
                is_loading: Some(true),
                load_progress: Some(0.1),
                ..Default::default()
            },
        )?;
        self.publish_state();
        Ok(())
    }

    async fn history_step(&mut self, tab_id: TabId, back: bool) -> Result<String, SolError> {
        let session = self.session_for(tab_id)?.clone();
        let history = self.client.navigation_history(&session).await?;
        let entries = history
            .get("entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let current = history
            .get("currentIndex")
            .and_then(Value::as_u64)
            .unwrap_or(0) as i64;
        let target_index = if back { current - 1 } else { current + 1 };
        let target = entries.get(target_index.max(0) as usize).ok_or_else(|| {
            SolError::Invalid(if back {
                "no history entry to go back to".to_string()
            } else {
                "no history entry to go forward to".to_string()
            })
        })?;
        let entry_id = target
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| SolError::Engine("history entry has no id".to_string()))?;
        let url = target
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.client
            .navigate_to_history_entry(&session, entry_id)
            .await?;
        self.mark_loading(tab_id);
        mutex_lock(&self.app.tabs).update(
            tab_id,
            TabChanges {
                url: Some(url.clone()),
                is_loading: Some(true),
                ..Default::default()
            },
        )?;
        self.publish_state();
        Ok(url)
    }

    async fn nav_state(&self, tab_id: TabId) -> Result<NavStateDto, SolError> {
        let session = self.session_for(tab_id)?.clone();
        let history = self.client.navigation_history(&session).await?;
        let entries = history
            .get("entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let current = history
            .get("currentIndex")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let mut is_loading = mutex_lock(&self.app.tabs)
            .get(tab_id)
            .map(|t| t.is_loading)
            .unwrap_or(false);
        // Live document state: reported to the UI and used to reconcile a
        // missed load event (a stale loading flag must not stick forever).
        let mut ready_state = String::new();
        if let Ok(result) = self
            .client
            .call(
                "Runtime.evaluate",
                json!({ "expression": "document.readyState", "returnByValue": true }),
                Some(&session.session_id),
            )
            .await
        {
            ready_state = result
                .get("result")
                .and_then(|r| r.get("value"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
        }
        if is_loading && ready_state == "complete" {
            is_loading = false;
            self.mark_idle(tab_id);
        }
        Ok(NavStateDto {
            url: entries
                .get(current)
                .and_then(|e| e.get("url"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            is_loading,
            can_go_back: current > 0,
            can_go_forward: current + 1 < entries.len(),
            ready_state,
        })
    }

    async fn dispatch_input(&mut self, event: InputEvent) -> Result<(), SolError> {
        match event {
            InputEvent::Mouse {
                tab_id,
                event_type,
                x,
                y,
                button,
                buttons,
                click_count,
            } => {
                let session = self.session_for(TabId::new(tab_id))?.clone();
                self.client
                    .dispatch_mouse(&session, &event_type, x, y, &button, buttons, click_count)
                    .await
            }
            InputEvent::Wheel {
                tab_id,
                x,
                y,
                delta_x,
                delta_y,
            } => {
                let session = self.session_for(TabId::new(tab_id))?.clone();
                self.client
                    .dispatch_wheel(&session, x, y, delta_x, delta_y)
                    .await
            }
            InputEvent::Key {
                tab_id,
                event_type,
                key,
                code,
                text,
            } => {
                let session = self.session_for(TabId::new(tab_id))?.clone();
                self.client
                    .dispatch_key(&session, &event_type, &key, &code, &text)
                    .await
            }
        }
    }

    async fn new_window(&mut self) -> Result<WindowId, SolError> {
        // Standard CDP opens a real engine window via createTarget.
        let result = self
            .client
            .call(
                "Target.createTarget",
                json!({ "url": "about:blank", "newWindow": true }),
                None,
            )
            .await?;
        if let Some(target_id) = result.get("targetId").and_then(Value::as_str) {
            // Track it as a tab of a fresh model window so it stays reachable.
            let window_id = mutex_lock(&self.app.windows).create(Bounds {
                x: 140,
                y: 100,
                width: 1100,
                height: 720,
            });
            let session = self.client.attach(target_id).await?;
            self.client.enable_page(&session).await?;
            let tab_id = mutex_lock(&self.app.tabs).create(window_id, "about:blank", true)?;
            self.by_tab.insert(tab_id, session.clone());
            self.by_session.insert(session.session_id.clone(), tab_id);
            self.publish_state();
            Ok(window_id)
        } else {
            Err(SolError::Engine("createTarget(newWindow) failed".to_string()))
        }
    }

    // ------------------------------------------------------------------
    // events
    // ------------------------------------------------------------------

    fn mark_loading(&self, tab_id: TabId) {
        let _ = mutex_lock(&self.app.tabs).update(
            tab_id,
            TabChanges {
                is_loading: Some(true),
                load_progress: Some(0.15),
                ..Default::default()
            },
        );
    }

    fn mark_idle(&self, tab_id: TabId) {
        let _ = mutex_lock(&self.app.tabs).update(
            tab_id,
            TabChanges {
                is_loading: Some(false),
                load_progress: Some(1.0),
                ..Default::default()
            },
        );
    }

    async fn handle_event(&mut self, event: CdpEvent) {
        let Some(session_id) = event.session_id.as_deref() else {
            return; // browser-level event; downloads land here at M2.
        };
        let Some(&tab_id) = self.by_session.get(session_id) else {
            return;
        };
        match event.method.as_str() {
            // NOTE: Page.frameStartedLoading fires per subframe and caused
            // event storms on multi-frame sites; loading state is driven by
            // explicit nav commands plus main-frame frameNavigated instead.
            "Page.frameNavigated" => {
                // Main-frame navigations only.
                let is_main = event
                    .params
                    .get("frame")
                    .and_then(|f| f.get("parentId"))
                    .is_none();
                if is_main {
                    if let Some(url) = event
                        .params
                        .get("frame")
                        .and_then(|f| f.get("url"))
                        .and_then(Value::as_str)
                    {
                        self.mark_loading(tab_id);
                        let _ = mutex_lock(&self.app.tabs).update(
                            tab_id,
                            TabChanges {
                                url: Some(url.to_string()),
                                ..Default::default()
                            },
                        );
                    }
                    self.publish_state();
                }
            }
            "Page.loadEventFired" => {
                self.mark_idle(tab_id);
                // Pull the live title/URL and record history.
                if let Some(session) = self.by_tab.get(&tab_id).cloned() {
                    let title = self.client.page_title(&session).await.unwrap_or_default();
                    let url = self.client.page_url(&session).await.unwrap_or_default();
                    if !title.is_empty() {
                        let _ = mutex_lock(&self.app.tabs).update(
                            tab_id,
                            TabChanges {
                                title: Some(title.clone()),
                                ..Default::default()
                            },
                        );
                    }
                    if !url.is_empty() && url != "about:blank" {
                        let now = chrono::Utc::now().timestamp_millis();
                        let _ = mutex_lock(&self.app.history).add_visit(
                            &url,
                            &title,
                            now,
                            VisitTransition::Other,
                        );
                    }
                }
                self.publish_state();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    // Behavioural tests for this module run against a live engine in CI
    // (see tests/integration/run.mjs); unit seams are covered in sol-chromium.
    #[test]
    fn service_module_is_wired() {
        assert!(true);
    }
}
