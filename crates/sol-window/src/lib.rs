//! Window model: the application-layer source of truth for browser windows.
//!
//! Mirrors the verbs of BrowserOS `packages/browser-core` `WindowManager`
//! (`list`, `create`, `close`, `activate`, bounds) minus the CDP transport.
//! `sol-chromium` maps these onto the engine's `Browser.getWindows` /
//! `Browser.createWindow` dialect; the UI observes them over `sol-ipc`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sol_core::error::SolError;
use sol_core::ids::WindowId;
use sol_core::snapshots::{Bounds, WindowSnapshot};

/// Events emitted by the window model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowEvent {
    Created(WindowSnapshot),
    Updated(WindowSnapshot),
    Closed(WindowId),
    Activated(WindowId),
}

/// In-memory window registry.
pub struct WindowModel {
    windows: BTreeMap<WindowId, WindowSnapshot>,
    next_id: i64,
    focused: Option<WindowId>,
    events: Vec<WindowEvent>,
}

impl WindowModel {
    /// An empty model.
    pub fn new() -> Self {
        Self {
            windows: BTreeMap::new(),
            next_id: 1,
            focused: None,
            events: Vec::new(),
        }
    }

    /// Creates a window with the given bounds and focuses it.
    pub fn create(&mut self, bounds: Bounds) -> WindowId {
        let window_id = WindowId::new(self.next_id);
        self.next_id += 1;
        let snapshot = WindowSnapshot {
            window_id,
            bounds,
            is_focused: false,
            is_maximized: false,
            is_fullscreen: false,
        };
        self.windows.insert(window_id, snapshot.clone());
        self.events.push(WindowEvent::Created(snapshot));
        self.activate(window_id);
        window_id
    }

    /// Closes a window. Closing the focused window focuses the newest one left.
    pub fn close(&mut self, window_id: WindowId) -> Result<(), SolError> {
        self.windows
            .remove(&window_id)
            .ok_or_else(|| SolError::NotFound(format!("window {window_id}")))?;
        if self.focused == Some(window_id) {
            self.focused = None;
            if let Some(next) = self.windows.keys().max().copied() {
                self.activate(next);
            }
        }
        self.events.push(WindowEvent::Closed(window_id));
        Ok(())
    }

    /// Focuses a window.
    pub fn activate(&mut self, window_id: WindowId) {
        if !self.windows.contains_key(&window_id) {
            return;
        }
        if let Some(previous) = self.focused {
            if previous != window_id {
                if let Some(old) = self.windows.get_mut(&previous) {
                    old.is_focused = false;
                    let snapshot = old.clone();
                    self.events.push(WindowEvent::Updated(snapshot));
                }
            }
        }
        if let Some(window) = self.windows.get_mut(&window_id) {
            window.is_focused = true;
            let snapshot = window.clone();
            self.events.push(WindowEvent::Updated(snapshot));
        }
        self.focused = Some(window_id);
        self.events.push(WindowEvent::Activated(window_id));
    }

    /// Updates placement/state flags of a window.
    pub fn set_state(
        &mut self,
        window_id: WindowId,
        bounds: Option<Bounds>,
        is_maximized: Option<bool>,
        is_fullscreen: Option<bool>,
    ) -> Result<(), SolError> {
        let window = self
            .windows
            .get_mut(&window_id)
            .ok_or_else(|| SolError::NotFound(format!("window {window_id}")))?;
        if let Some(bounds) = bounds {
            window.bounds = bounds;
        }
        if let Some(maximized) = is_maximized {
            window.is_maximized = maximized;
        }
        if let Some(fullscreen) = is_fullscreen {
            window.is_fullscreen = fullscreen;
        }
        let snapshot = window.clone();
        self.events.push(WindowEvent::Updated(snapshot));
        Ok(())
    }

    /// All windows ordered by id.
    pub fn list(&self) -> Vec<WindowSnapshot> {
        self.windows.values().cloned().collect()
    }

    /// One window by id.
    pub fn get(&self, window_id: WindowId) -> Option<&WindowSnapshot> {
        self.windows.get(&window_id)
    }

    /// The focused window, if any.
    pub fn focused(&self) -> Option<&WindowSnapshot> {
        self.focused.and_then(|id| self.windows.get(&id))
    }

    /// Takes the accumulated events since the last drain.
    pub fn drain_events(&mut self) -> Vec<WindowEvent> {
        std::mem::take(&mut self.events)
    }
}

impl Default for WindowModel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn create_focus_close() {
        let mut model = WindowModel::new();
        let a = model.create(Bounds::default());
        let b = model.create(Bounds {
            x: 100,
            y: 100,
            width: 1280,
            height: 800,
        });
        assert_eq!(model.list().len(), 2);
        assert_eq!(model.focused().map(|w| w.window_id), Some(b));

        model.close(b).unwrap();
        // Focus falls back to the remaining window.
        assert_eq!(model.focused().map(|w| w.window_id), Some(a));
        assert!(model.close(b).is_err());
    }

    #[test]
    fn set_state_updates_bounds_and_flags() {
        let mut model = WindowModel::new();
        let a = model.create(Bounds::default());
        model
            .set_state(
                a,
                Some(Bounds {
                    x: 10,
                    y: 20,
                    width: 800,
                    height: 600,
                }),
                Some(true),
                None,
            )
            .unwrap();
        let window = model.get(a).unwrap();
        assert_eq!(window.bounds.width, 800);
        assert!(window.is_maximized);
        assert!(!window.is_fullscreen);
    }

    #[test]
    fn events_are_emitted() {
        let mut model = WindowModel::new();
        let a = model.create(Bounds::default());
        let _ = model.drain_events();
        model.activate(a);
        let events = model.drain_events();
        assert!(events.iter().any(|e| matches!(e, WindowEvent::Activated(_))));
    }
}
