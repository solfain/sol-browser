//! Navigation model types.
//!
//! Semantics are ported from `packages/browser-core` `core/navigation.ts`:
//! each tab owns a back/forward stack of `NavEntry` values plus a lifecycle
//! status. `NavMode` records why the current transition started so a commit
//! knows whether to push a new entry (fresh navigation), step the cursor
//! (back/forward) or refresh the current entry (reload).

use serde::{Deserialize, Serialize};

/// One entry in a tab's back/forward stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavEntry {
    pub url: String,
    pub title: String,
    /// Unix time in milliseconds when the entry was committed.
    pub visited_at_ms: i64,
}

/// Navigation lifecycle state for one tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum NavStatus {
    /// No navigation in flight; nothing loaded yet or last one finished.
    #[default]
    Idle,
    /// A navigation is in flight (engine load started).
    Loading,
    /// The last navigation committed (engine load event received).
    Committed,
    /// The last navigation failed (network error, abort).
    Failed,
}

/// Why the current transition started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum NavMode {
    /// A fresh navigation pushing a new stack entry on commit.
    #[default]
    New,
    /// Back/forward: commit must not push, only move the cursor.
    Back,
    Forward,
    /// Reload of the current entry.
    Reload,
}

/// Per-tab navigation state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NavFrame {
    pub entries: Vec<NavEntry>,
    /// Index of the current entry within `entries`.
    pub cursor: usize,
    pub status: NavStatus,
    pub mode: NavMode,
    /// URL requested but not yet committed.
    pub pending_url: Option<String>,
}

impl NavFrame {
    /// A fresh frame with no history.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            cursor: 0,
            status: NavStatus::Idle,
            mode: NavMode::New,
            pending_url: None,
        }
    }

    /// The entry the tab is currently on, if any.
    pub fn current(&self) -> Option<&NavEntry> {
        self.entries.get(self.cursor)
    }

    /// Whether a back step is possible.
    pub fn can_go_back(&self) -> bool {
        !self.entries.is_empty() && self.cursor > 0
    }

    /// Whether a forward step is possible.
    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }
}

impl Default for NavFrame {
    fn default() -> Self {
        Self::new()
    }
}
