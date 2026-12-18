//! State snapshots shared between the domain layer, the engine channel and IPC.
//!
//! Field sets are ported from the verified BrowserOS shapes: `TabSnapshot`
//! matches `packages/browser-core` `PageInfo`, `GroupSnapshot` matches
//! `TabGroup`, and `ProfileSnapshot` follows the engine's `BrowserProfileInfo`.

use crate::ids::{GroupId, PageId, ProfileId, TabId, WindowId};
use serde::{Deserialize, Serialize};

/// Window placement rectangle in device-independent pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Tab state. Mirrors the `PageInfo` field set so engine snapshots map 1:1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabSnapshot {
    pub page_id: PageId,
    /// CDP target id of the attached page (assigned at engine attach time).
    pub target_id: String,
    pub tab_id: TabId,
    pub url: String,
    pub title: String,
    pub is_active: bool,
    pub is_loading: bool,
    /// Load progress in `0.0..=1.0`.
    pub load_progress: f64,
    pub is_pinned: bool,
    pub window_id: Option<WindowId>,
    pub index: Option<u32>,
    pub group_id: Option<GroupId>,
}

/// Window state (`WindowInfo` plus placement).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSnapshot {
    pub window_id: WindowId,
    pub bounds: Bounds,
    pub is_focused: bool,
    pub is_maximized: bool,
    pub is_fullscreen: bool,
}

/// Tab group. Mirrors the `TabGroup` field set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupSnapshot {
    pub group_id: GroupId,
    pub window_id: WindowId,
    pub title: String,
    pub color: String,
    pub collapsed: bool,
    pub tab_ids: Vec<TabId>,
}

/// Profile catalog entry (engine `BrowserProfileInfo` semantics).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSnapshot {
    pub id: ProfileId,
    pub name: String,
    pub path: String,
    pub is_default: bool,
    /// Whether the engine currently has this profile loaded.
    pub loaded: bool,
}

/// Restorable application session written at shutdown and on crash recovery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSnapshot {
    /// Unix time in milliseconds when the session was captured.
    pub saved_at_ms: i64,
    pub windows: Vec<WindowSnapshot>,
    pub tabs: Vec<TabSnapshot>,
    pub groups: Vec<GroupSnapshot>,
}

impl SessionSnapshot {
    /// An empty session capture.
    pub fn empty(saved_at_ms: i64) -> Self {
        Self {
            saved_at_ms,
            windows: Vec::new(),
            tabs: Vec::new(),
            groups: Vec::new(),
        }
    }
}
