//! Engine command channel: the seam between IPC handlers (UI requests) and
//! `sol-app`'s browser service (the single owner of the CDP connection).
//!
//! Handlers never touch CDP; they post an [`EngineCommand`] with a oneshot
//! reply and await the result. When no engine is attached (`app.status` shows
//! `not configured`), handlers fall back to pure model behaviour so the API
//! remains useful standalone.

use serde::{Deserialize, Serialize};
use sol_core::error::SolError;
use sol_core::ids::{TabId, WindowId};
use tokio::sync::{mpsc, oneshot};

/// Navigation state of one tab (engine-backed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NavStateDto {
    pub url: String,
    pub is_loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// Live `document.readyState` of the engine page.
    #[serde(default)]
    pub ready_state: String,
}

/// Input events forwarded from the shell UI to the page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InputEvent {
    /// `mousePressed` / `mouseReleased` / `mouseMoved`.
    Mouse {
        tab_id: u32,
        event_type: String,
        x: f64,
        y: f64,
        button: String,
        buttons: i64,
        click_count: i64,
    },
    /// Scroll wheel.
    Wheel {
        tab_id: u32,
        x: f64,
        y: f64,
        delta_x: f64,
        delta_y: f64,
    },
    /// `keyDown` / `keyUp` / `char`.
    Key {
        tab_id: u32,
        event_type: String,
        key: String,
        code: String,
        text: String,
    },
}

/// Commands the browser service executes against the engine.
#[derive(Debug)]
pub enum EngineCommand {
    CreateTab {
        url: String,
        activate: bool,
        reply: oneshot::Sender<Result<TabId, SolError>>,
    },
    CloseTab {
        tab_id: TabId,
        reply: oneshot::Sender<Result<(), SolError>>,
    },
    ActivateTab {
        tab_id: TabId,
        reply: oneshot::Sender<Result<(), SolError>>,
    },
    Goto {
        tab_id: TabId,
        url: String,
        reply: oneshot::Sender<Result<(), SolError>>,
    },
    Back {
        tab_id: TabId,
        reply: oneshot::Sender<Result<String, SolError>>,
    },
    Forward {
        tab_id: TabId,
        reply: oneshot::Sender<Result<String, SolError>>,
    },
    Reload {
        tab_id: TabId,
        reply: oneshot::Sender<Result<(), SolError>>,
    },
    Stop {
        tab_id: TabId,
        reply: oneshot::Sender<Result<(), SolError>>,
    },
    NavState {
        tab_id: TabId,
        reply: oneshot::Sender<Result<NavStateDto, SolError>>,
    },
    CaptureFrame {
        tab_id: TabId,
        reply: oneshot::Sender<Result<Vec<u8>, SolError>>,
    },
    Input {
        event: InputEvent,
        reply: oneshot::Sender<Result<(), SolError>>,
    },
    SetViewport {
        width: u32,
        height: u32,
        reply: oneshot::Sender<Result<(), SolError>>,
    },
    NewWindow {
        reply: oneshot::Sender<Result<WindowId, SolError>>,
    },
}

/// Handle used by IPC handlers to reach the browser service.
#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<EngineCommand>,
}

impl EngineHandle {
    /// Wraps the service command sender.
    pub fn new(tx: mpsc::Sender<EngineCommand>) -> Self {
        Self { tx }
    }

    /// Posts a command and awaits the reply (15s ceiling).
    pub async fn send(&self, command: EngineCommand) -> Result<(), SolError> {
        self.tx
            .send(command)
            .await
            .map_err(|_| SolError::Engine("browser service is not running".to_string()))
    }

    /// Helper: await a oneshot reply with a timeout.
    pub async fn await_reply<T>(reply: oneshot::Receiver<Result<T, SolError>>) -> Result<T, SolError> {
        match tokio::time::timeout(std::time::Duration::from_secs(15), reply).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(SolError::Engine("browser service dropped the reply".to_string())),
            Err(_) => Err(SolError::Engine("browser service timed out".to_string())),
        }
    }
}
