//! Application state: session capture/restore and the recently-closed stack.
//!
//! Ports the BrowserOS `core/session.ts` role (without the engine glue). The
//! edge (`sol-app`) serializes `SessionSnapshot` values to disk and feeds the
//! store; persistence beyond JSON files (crash markers, migration) is M2.

use serde::{Deserialize, Serialize};

use sol_core::error::SolError;
use sol_core::snapshots::{SessionSnapshot, TabSnapshot};

/// One recently-closed item awaiting restore.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClosedItem {
    /// A single tab with its last known state.
    Tab(TabSnapshot),
    /// A window with the tabs it contained at close time.
    Window(Vec<TabSnapshot>),
}

/// Session capture with clean/crash shutdown markers.
pub struct SessionStore {
    current: Option<SessionSnapshot>,
    clean_shutdown: bool,
}

impl SessionStore {
    /// An empty store assuming a previous clean shutdown.
    pub fn new() -> Self {
        Self {
            current: None,
            clean_shutdown: true,
        }
    }

    /// Saves a session capture (overwrites the previous one).
    pub fn save(&mut self, snapshot: SessionSnapshot) {
        self.current = Some(snapshot);
        self.clean_shutdown = true;
    }

    /// The stored capture, if any.
    pub fn restore(&self) -> Option<&SessionSnapshot> {
        self.current.as_ref()
    }

    /// Marks an unexpected exit; the next start should offer crash restore.
    pub fn mark_crash(&mut self) {
        self.clean_shutdown = false;
    }

    /// Whether the previous run exited cleanly.
    pub fn exited_cleanly(&self) -> bool {
        self.clean_shutdown
    }

    /// Serializes the stored session to JSON (for the shutdown write path).
    pub fn to_json(&self) -> Result<Option<String>, SolError> {
        self.current
            .as_ref()
            .map(|s| serde_json::to_string(s).map_err(|e| SolError::Storage(e.to_string())))
            .transpose()
    }

    /// Loads a session from JSON (for the startup read path).
    pub fn from_json(json: &str) -> Result<Self, SolError> {
        let snapshot: SessionSnapshot =
            serde_json::from_str(json).map_err(|e| SolError::Storage(e.to_string()))?;
        let mut store = Self::new();
        store.save(snapshot);
        Ok(store)
    }
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}

/// Recently-closed tabs and windows, newest first, with a capacity cap.
pub struct RecentlyClosed {
    items: Vec<ClosedItem>,
    cap: usize,
}

impl RecentlyClosed {
    /// A stack holding at most `cap` items (clamped to at least 1).
    pub fn new(cap: usize) -> Self {
        Self {
            items: Vec::new(),
            cap: cap.max(1),
        }
    }

    /// Pushes an item, dropping the oldest beyond the cap.
    pub fn push(&mut self, item: ClosedItem) {
        self.items.push(item);
        if self.items.len() > self.cap {
            let overflow = self.items.len() - self.cap;
            self.items.drain(..overflow);
        }
    }

    /// Pops the most recently closed item.
    pub fn pop(&mut self) -> Option<ClosedItem> {
        self.items.pop()
    }

    /// Items newest-last (as stored).
    pub fn list(&self) -> &[ClosedItem] {
        &self.items
    }

    /// Number of retained items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the stack is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl Default for RecentlyClosed {
    fn default() -> Self {
        Self::new(25)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use sol_core::ids::{PageId, TabId, WindowId};

    fn tab(n: u32) -> TabSnapshot {
        TabSnapshot {
            page_id: PageId::new(n),
            target_id: String::new(),
            tab_id: TabId::new(n),
            url: format!("https://example.test/{n}"),
            title: String::new(),
            is_active: false,
            is_loading: false,
            load_progress: 1.0,
            is_pinned: false,
            window_id: Some(WindowId::new(1)),
            index: Some(n),
            group_id: None,
        }
    }

    #[test]
    fn session_round_trips_through_json() {
        let mut store = SessionStore::new();
        let mut snapshot = SessionSnapshot::empty(1000);
        snapshot.tabs.push(tab(1));
        snapshot.tabs.push(tab(2));
        store.save(snapshot);

        let json = store.to_json().unwrap().unwrap();
        let restored = SessionStore::from_json(&json).unwrap();
        assert_eq!(restored.restore().unwrap().tabs.len(), 2);
        assert!(restored.exited_cleanly());
    }

    #[test]
    fn crash_marker_flips_clean_flag() {
        let mut store = SessionStore::new();
        assert!(store.exited_cleanly());
        store.mark_crash();
        assert!(!store.exited_cleanly());
    }

    #[test]
    fn recently_closed_caps_and_pops_lifo() {
        let mut stack = RecentlyClosed::new(2);
        stack.push(ClosedItem::Tab(tab(1)));
        stack.push(ClosedItem::Tab(tab(2)));
        stack.push(ClosedItem::Window(vec![tab(3)]));
        assert_eq!(stack.len(), 2);
        match stack.pop() {
            Some(ClosedItem::Window(tabs)) => assert_eq!(tabs.len(), 1),
            other => panic!("unexpected item: {other:?}"),
        }
        assert!(matches!(stack.pop(), Some(ClosedItem::Tab(t)) if t.tab_id == TabId::new(2)));
        // Tab(1) was evicted by the cap, so the stack is exhausted now.
        assert!(stack.pop().is_none());
        assert!(stack.is_empty());
    }
}
