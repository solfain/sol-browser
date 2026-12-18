//! Navigation coordination for open tabs.
//!
//! Ports the BrowserOS `packages/browser-core` `core/navigation.ts` semantics:
//! every tab owns a back/forward stack; commits push, truncate forward entries
//! or move the cursor depending on how the transition started (`NavMode`).
//! The engine reports load events; this crate decides what they mean for the
//! tab's history.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sol_core::error::SolError;
use sol_core::ids::TabId;
use sol_core::nav_types::{NavEntry, NavFrame, NavMode, NavStatus};

/// Events emitted by the navigation coordinator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavEvent {
    /// A navigation started (URL requested).
    Started { tab_id: TabId, url: String },
    /// A navigation committed (engine load finished).
    Committed { tab_id: TabId, url: String },
    /// A navigation failed.
    Failed { tab_id: TabId, url: String },
    /// Back/forward/reload produced a target URL to load.
    Retargeted { tab_id: TabId, url: String },
}

/// Per-tab navigation stacks.
pub struct NavigationBook {
    frames: BTreeMap<TabId, NavFrame>,
    events: Vec<NavEvent>,
}

impl NavigationBook {
    /// An empty book.
    pub fn new() -> Self {
        Self {
            frames: BTreeMap::new(),
            events: Vec::new(),
        }
    }

    /// Starts a fresh navigation to `url` (will push a new entry on commit).
    pub fn begin(&mut self, tab_id: TabId, url: &str) {
        let frame = self.frames.entry(tab_id).or_default();
        frame.status = NavStatus::Loading;
        frame.mode = NavMode::New;
        frame.pending_url = Some(url.to_string());
        self.events.push(NavEvent::Started {
            tab_id,
            url: url.to_string(),
        });
    }

    /// Commits a finished navigation with its final URL and title.
    ///
    /// `now_ms` is supplied by the caller (clock injection keeps tests pure).
    pub fn commit(&mut self, tab_id: TabId, url: &str, title: &str, now_ms: i64) -> Result<(), SolError> {
        let frame = self.frame_mut(tab_id)?;
        let entry = NavEntry {
            url: url.to_string(),
            title: title.to_string(),
            visited_at_ms: now_ms,
        };
        match frame.mode {
            NavMode::New => {
                // A commit after `begin` truncates any forward entries and pushes.
                let cursor = if frame.entries.is_empty() {
                    0
                } else {
                    frame.cursor + 1
                };
                frame.entries.truncate(cursor);
                frame.entries.push(entry);
                frame.cursor = cursor;
            }
            NavMode::Reload => {
                if let Some(current) = frame.entries.get_mut(frame.cursor) {
                    current.title = title.to_string();
                    current.visited_at_ms = now_ms;
                } else {
                    frame.entries.push(entry);
                    frame.cursor = frame.entries.len() - 1;
                }
            }
            NavMode::Back | NavMode::Forward => {
                // Cursor already moved in `back`/`forward`; refresh metadata only.
                if let Some(current) = frame.entries.get_mut(frame.cursor) {
                    current.title = title.to_string();
                    current.visited_at_ms = now_ms;
                }
            }
        }
        frame.status = NavStatus::Committed;
        frame.mode = NavMode::New;
        frame.pending_url = None;
        self.events.push(NavEvent::Committed {
            tab_id,
            url: url.to_string(),
        });
        Ok(())
    }

    /// Marks the in-flight navigation as failed.
    pub fn fail(&mut self, tab_id: TabId) -> Result<(), SolError> {
        let frame = self.frame_mut(tab_id)?;
        let url = frame
            .pending_url
            .clone()
            .or_else(|| frame.current().map(|e| e.url.clone()))
            .unwrap_or_default();
        frame.status = NavStatus::Failed;
        frame.mode = NavMode::New;
        frame.pending_url = None;
        self.events.push(NavEvent::Failed { tab_id, url });
        Ok(())
    }

    /// Steps back; returns the URL the tab should now load.
    pub fn back(&mut self, tab_id: TabId) -> Result<String, SolError> {
        let frame = self.frame_mut(tab_id)?;
        if !frame.can_go_back() {
            return Err(SolError::Invalid("no back entry".to_string()));
        }
        frame.cursor -= 1;
        frame.mode = NavMode::Back;
        frame.status = NavStatus::Loading;
        let url = frame
            .current()
            .map(|e| e.url.clone())
            .ok_or_else(|| SolError::Invalid("empty nav stack".to_string()))?;
        self.events.push(NavEvent::Retargeted {
            tab_id,
            url: url.clone(),
        });
        Ok(url)
    }

    /// Steps forward; returns the URL the tab should now load.
    pub fn forward(&mut self, tab_id: TabId) -> Result<String, SolError> {
        let frame = self.frame_mut(tab_id)?;
        if !frame.can_go_forward() {
            return Err(SolError::Invalid("no forward entry".to_string()));
        }
        frame.cursor += 1;
        frame.mode = NavMode::Forward;
        frame.status = NavStatus::Loading;
        let url = frame
            .current()
            .map(|e| e.url.clone())
            .ok_or_else(|| SolError::Invalid("empty nav stack".to_string()))?;
        self.events.push(NavEvent::Retargeted {
            tab_id,
            url: url.clone(),
        });
        Ok(url)
    }

    /// Reloads the current entry; returns its URL.
    pub fn reload(&mut self, tab_id: TabId) -> Result<String, SolError> {
        let frame = self.frame_mut(tab_id)?;
        let url = frame
            .current()
            .map(|e| e.url.clone())
            .ok_or_else(|| SolError::Invalid("nothing to reload".to_string()))?;
        frame.mode = NavMode::Reload;
        frame.status = NavStatus::Loading;
        frame.pending_url = Some(url.clone());
        self.events.push(NavEvent::Retargeted {
            tab_id,
            url: url.clone(),
        });
        Ok(url)
    }

    /// Navigation state of one tab.
    pub fn frame(&self, tab_id: TabId) -> Option<&NavFrame> {
        self.frames.get(&tab_id)
    }

    /// Forgets a closed tab's stack.
    pub fn remove(&mut self, tab_id: TabId) {
        self.frames.remove(&tab_id);
    }

    /// Takes the accumulated events since the last drain.
    pub fn drain_events(&mut self) -> Vec<NavEvent> {
        std::mem::take(&mut self.events)
    }

    fn frame_mut(&mut self, tab_id: TabId) -> Result<&mut NavFrame, SolError> {
        self.frames
            .get_mut(&tab_id)
            .ok_or_else(|| SolError::NotFound(format!("tab {tab_id}")))
    }
}

impl Default for NavigationBook {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn tab(n: u32) -> TabId {
        TabId::new(n)
    }

    #[test]
    fn begin_commit_pushes_and_truncates_forward() {
        let mut book = NavigationBook::new();
        let t = tab(1);
        book.begin(t, "https://a.example");
        book.commit(t, "https://a.example", "A", 100).unwrap();

        book.begin(t, "https://b.example");
        book.commit(t, "https://b.example", "B", 200).unwrap();

        book.begin(t, "https://c.example");
        book.commit(t, "https://c.example", "C", 300).unwrap();

        let frame = book.frame(t).unwrap();
        assert_eq!(frame.entries.len(), 3);
        assert_eq!(frame.cursor, 2);

        // Go back twice, then commit a new URL: forward entries are truncated.
        book.back(t).unwrap();
        book.back(t).unwrap();
        book.begin(t, "https://d.example");
        book.commit(t, "https://d.example", "D", 400).unwrap();
        let frame = book.frame(t).unwrap();
        assert_eq!(frame.entries.len(), 2);
        assert_eq!(frame.current().unwrap().url, "https://d.example");
    }

    #[test]
    fn back_forward_reload() {
        let mut book = NavigationBook::new();
        let t = tab(1);
        book.begin(t, "https://a.example");
        book.commit(t, "https://a.example", "A", 100).unwrap();
        book.begin(t, "https://b.example");
        book.commit(t, "https://b.example", "B", 200).unwrap();

        assert!(book.back(t).is_ok());
        assert_eq!(book.frame(t).unwrap().current().unwrap().url, "https://a.example");
        assert_eq!(book.forward(t).unwrap(), "https://b.example");
        assert_eq!(book.reload(t).unwrap(), "https://b.example");
        assert!(book.forward(t).is_err());
    }

    #[test]
    fn fail_marks_failed_and_clears_pending() {
        let mut book = NavigationBook::new();
        let t = tab(1);
        book.begin(t, "https://a.example");
        book.fail(t).unwrap();
        let frame = book.frame(t).unwrap();
        assert_eq!(frame.status, NavStatus::Failed);
        assert!(frame.pending_url.is_none());
        assert!(book.frame(tab(99)).is_none());
        assert!(book.commit(tab(99), "x", "y", 1).is_err());
    }
}
