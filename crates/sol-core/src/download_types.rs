//! Download model types shared by `sol-downloads`, `sol-chromium` and IPC.
//!
//! `DownloadState` names follow the engine's download events
//! (`Browser.downloadWillBegin` / `Browser.downloadProgress` with `state`
//! values `inProgress`, `completed`, `canceled`), extended with the
//! coordinator-side `Pending` and `Failed` phases.

use serde::{Deserialize, Serialize};

/// Lifecycle state of one download task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DownloadState {
    /// Accepted by the coordinator, not yet reported by the engine.
    #[default]
    Pending,
    /// Engine reports bytes flowing.
    InProgress,
    /// All bytes written to disk.
    Completed,
    /// Engine or coordinator aborted with an error.
    Failed,
    /// Cancelled by the user or policy.
    Cancelled,
}

impl DownloadState {
    /// Parses the engine's wire name for a download state.
    pub fn from_engine(name: &str) -> Option<Self> {
        match name {
            "inProgress" | "in_progress" => Some(Self::InProgress),
            "completed" => Some(Self::Completed),
            "canceled" | "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }

    /// The engine wire name for this state, if the engine knows it.
    pub fn to_engine(self) -> Option<&'static str> {
        match self {
            Self::InProgress => Some("inProgress"),
            Self::Completed => Some("completed"),
            Self::Cancelled => Some("canceled"),
            Self::Pending | Self::Failed => None,
        }
    }

    /// Terminal states accept no further progress transitions.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

/// Byte progress for an in-flight download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DownloadProgress {
    pub received_bytes: u64,
    /// `None` when the total size is unknown.
    pub total_bytes: Option<u64>,
}
