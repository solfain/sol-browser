//! Tab model: the application-layer source of truth for tabs.
//!
//! Ports the BrowserOS `packages/browser-core` tab semantics (`PageManager`
//! `PageInfo` registry, `tab-groups.ts` `TabGroup`) to Rust. This crate is
//! pure state: it never talks to the engine. `sol-app` reconciles it with the
//! Chromium tab registry through `sol-chromium` and pushes changes to the UI
//! through `sol-ipc`.

use std::collections::BTreeMap;

use sol_core::error::SolError;
use sol_core::ids::{GroupId, PageId, TabId, WindowId};
use sol_core::snapshots::{GroupSnapshot, TabSnapshot};
use serde::{Deserialize, Serialize};

/// Changes applied to a tab in one operation (partial update).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TabChanges {
    pub url: Option<String>,
    pub title: Option<String>,
    pub is_loading: Option<bool>,
    pub load_progress: Option<f64>,
}

/// Events emitted by the model for the IPC event stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TabEvent {
    Created(TabSnapshot),
    Updated(TabSnapshot),
    Closed(TabId),
    Activated(TabId),
    Moved { tab_id: TabId, index: u32 },
    GroupChanged(GroupId),
}

/// In-memory tab registry with per-window ordering and group membership.
pub struct TabModel {
    tabs: BTreeMap<TabId, TabSnapshot>,
    groups: BTreeMap<GroupId, GroupSnapshot>,
    active: BTreeMap<WindowId, TabId>,
    next_tab: u32,
    next_page: u32,
    next_group: u64,
    events: Vec<TabEvent>,
}

impl TabModel {
    /// An empty model.
    pub fn new() -> Self {
        Self {
            tabs: BTreeMap::new(),
            groups: BTreeMap::new(),
            active: BTreeMap::new(),
            next_tab: 1,
            next_page: 1,
            next_group: 1,
            events: Vec::new(),
        }
    }

    /// Creates a tab appended to `window_id`, optionally activating it.
    pub fn create(
        &mut self,
        window_id: WindowId,
        url: &str,
        activate: bool,
    ) -> Result<TabId, SolError> {
        let tab_id = TabId::new(self.next_tab);
        self.next_tab += 1;
        let page_id = PageId::new(self.next_page);
        self.next_page += 1;
        let index = self.count_in_window(window_id);
        let snapshot = TabSnapshot {
            page_id,
            target_id: String::new(),
            tab_id,
            url: url.to_string(),
            title: String::new(),
            is_active: false,
            is_loading: !url.is_empty(),
            load_progress: 0.0,
            is_pinned: false,
            window_id: Some(window_id),
            index: Some(index),
            group_id: None,
        };
        self.tabs.insert(tab_id, snapshot.clone());
        self.events.push(TabEvent::Created(snapshot));
        if activate {
            self.activate(tab_id)?;
        }
        Ok(tab_id)
    }

    /// Applies a partial update (URL, title, load state) to a tab.
    pub fn update(&mut self, tab_id: TabId, changes: TabChanges) -> Result<(), SolError> {
        let tab = self.tab_mut(tab_id)?;
        if let Some(url) = changes.url {
            tab.url = url;
        }
        if let Some(title) = changes.title {
            tab.title = title;
        }
        if let Some(loading) = changes.is_loading {
            tab.is_loading = loading;
        }
        if let Some(progress) = changes.load_progress {
            tab.load_progress = progress.clamp(0.0, 1.0);
        }
        let snapshot = self.tabs.get(&tab_id).cloned().ok_or_else(|| SolError::NotFound(format!("tab {tab_id}")))?;
        self.events.push(TabEvent::Updated(snapshot));
        Ok(())
    }

    /// Marks `tab_id` as the active tab of its window.
    pub fn activate(&mut self, tab_id: TabId) -> Result<(), SolError> {
        let window_id = self
            .tabs
            .get(&tab_id)
            .and_then(|t| t.window_id)
            .ok_or_else(|| SolError::NotFound(format!("tab {tab_id}")))?;
        if let Some(previous) = self.active.get(&window_id).copied() {
            if previous == tab_id {
                return Ok(());
            }
            if let Some(old) = self.tabs.get_mut(&previous) {
                old.is_active = false;
                let snapshot = old.clone();
                self.events.push(TabEvent::Updated(snapshot));
            }
        }
        let tab = self.tab_mut(tab_id)?;
        tab.is_active = true;
        self.active.insert(window_id, tab_id);
        self.events.push(TabEvent::Activated(tab_id));
        Ok(())
    }

    /// Closes a tab, reindexing its window and repairing group membership.
    pub fn close(&mut self, tab_id: TabId) -> Result<(), SolError> {
        let removed = self
            .tabs
            .remove(&tab_id)
            .ok_or_else(|| SolError::NotFound(format!("tab {tab_id}")))?;
        if let (Some(window_id), Some(index)) = (removed.window_id, removed.index) {
            for tab in self.tabs.values_mut() {
                let same_window = tab.window_id == Some(window_id);
                if same_window && tab.index.is_some_and(|i| i > index) {
                    tab.index = tab.index.map(|i| i - 1);
                }
            }
            let was_active = self.active.get(&window_id).copied() == Some(tab_id);
            if was_active {
                self.active.remove(&window_id);
                // Activate the neighbour that slid into the closed index, else the last tab.
                let successor = self
                    .tabs
                    .values()
                    .filter(|t| t.window_id == Some(window_id))
                    .filter_map(|t| t.index.map(|i| (i, t.tab_id)))
                    .filter(|(i, _)| *i >= index)
                    .min_by_key(|(i, _)| *i)
                    .map(|(_, id)| id)
                    .or_else(|| {
                        self.tabs
                            .values()
                            .filter(|t| t.window_id == Some(window_id))
                            .filter_map(|t| t.index.map(|i| (i, t.tab_id)))
                            .max_by_key(|(i, _)| *i)
                            .map(|(_, id)| id)
                    });
                if let Some(next) = successor {
                    // `activate` cannot fail here: the tab exists in the map.
                    if self.activate(next).is_err() {
                        self.active.remove(&window_id);
                    }
                }
            }
        }
        if let Some(group_id) = removed.group_id {
            if let Some(group) = self.groups.get_mut(&group_id) {
                group.tab_ids.retain(|id| *id != tab_id);
                self.events.push(TabEvent::GroupChanged(group_id));
            }
        }
        self.events.push(TabEvent::Closed(tab_id));
        Ok(())
    }

    /// Moves a tab to `new_index` within its window (clamped to range).
    pub fn move_tab(&mut self, tab_id: TabId, new_index: u32) -> Result<(), SolError> {
        let window_id = self
            .tabs
            .get(&tab_id)
            .and_then(|t| t.window_id)
            .ok_or_else(|| SolError::NotFound(format!("tab {tab_id}")))?;
        let mut order: Vec<TabId> = self.window_order(window_id);
        if order.len() < 2 {
            return Ok(());
        }
        order.retain(|id| *id != tab_id);
        let target = (new_index as usize).min(order.len());
        order.insert(target, tab_id);
        for (i, id) in order.iter().enumerate() {
            if let Some(tab) = self.tabs.get_mut(id) {
                tab.index = Some(i as u32);
            }
        }
        self.events.push(TabEvent::Moved {
            tab_id,
            index: target as u32,
        });
        Ok(())
    }

    /// Sets the pinned flag on a tab.
    pub fn set_pinned(&mut self, tab_id: TabId, pinned: bool) -> Result<(), SolError> {
        let tab = self.tab_mut(tab_id)?;
        tab.is_pinned = pinned;
        let snapshot = self.tabs.get(&tab_id).cloned().ok_or_else(|| SolError::NotFound(format!("tab {tab_id}")))?;
        self.events.push(TabEvent::Updated(snapshot));
        Ok(())
    }

    /// Creates a group covering `tab_ids` (all must belong to `window_id`).
    pub fn create_group(
        &mut self,
        window_id: WindowId,
        title: &str,
        color: &str,
        tab_ids: Vec<TabId>,
    ) -> Result<GroupId, SolError> {
        if tab_ids.is_empty() {
            return Err(SolError::Invalid("a tab group needs at least one tab".to_string()));
        }
        for id in &tab_ids {
            let tab = self
                .tabs
                .get(id)
                .ok_or_else(|| SolError::NotFound(format!("tab {id}")))?;
            if tab.window_id != Some(window_id) {
                return Err(SolError::Invalid(format!("tab {id} is not in window {window_id}")));
            }
        }
        let group_id = GroupId::new(format!("group-{}", self.next_group));
        self.next_group += 1;
        for id in &tab_ids {
            self.detach_from_group(*id);
            if let Some(tab) = self.tabs.get_mut(id) {
                tab.group_id = Some(group_id.clone());
                let snapshot = tab.clone();
                self.events.push(TabEvent::Updated(snapshot));
            }
        }
        let snapshot = GroupSnapshot {
            group_id: group_id.clone(),
            window_id,
            title: title.to_string(),
            color: color.to_string(),
            collapsed: false,
            tab_ids,
        };
        self.groups.insert(group_id.clone(), snapshot);
        self.events.push(TabEvent::GroupChanged(group_id.clone()));
        Ok(group_id)
    }

    /// Updates group metadata (title, color, collapsed) in place.
    pub fn update_group(
        &mut self,
        group_id: &GroupId,
        title: Option<String>,
        color: Option<String>,
        collapsed: Option<bool>,
    ) -> Result<(), SolError> {
        let group = self
            .groups
            .get_mut(group_id)
            .ok_or_else(|| SolError::NotFound(format!("group {group_id}")))?;
        if let Some(title) = title {
            group.title = title;
        }
        if let Some(color) = color {
            group.color = color;
        }
        if let Some(collapsed) = collapsed {
            group.collapsed = collapsed;
        }
        self.events.push(TabEvent::GroupChanged(group_id.clone()));
        Ok(())
    }

    /// Adds tabs to a group (tabs must share the group's window).
    pub fn add_to_group(&mut self, group_id: &GroupId, tab_ids: Vec<TabId>) -> Result<(), SolError> {
        let window_id = self
            .groups
            .get(group_id)
            .map(|g| g.window_id)
            .ok_or_else(|| SolError::NotFound(format!("group {group_id}")))?;
        for id in &tab_ids {
            let tab = self
                .tabs
                .get(id)
                .ok_or_else(|| SolError::NotFound(format!("tab {id}")))?;
            if tab.window_id != Some(window_id) {
                return Err(SolError::Invalid(format!("tab {id} is not in window {window_id}")));
            }
        }
        for id in &tab_ids {
            self.detach_from_group(*id);
            if let Some(tab) = self.tabs.get_mut(id) {
                tab.group_id = Some(group_id.clone());
                let snapshot = tab.clone();
                self.events.push(TabEvent::Updated(snapshot));
            }
            if let Some(group) = self.groups.get_mut(group_id) {
                if !group.tab_ids.contains(id) {
                    group.tab_ids.push(*id);
                }
            }
        }
        self.events.push(TabEvent::GroupChanged(group_id.clone()));
        Ok(())
    }

    /// Removes tabs from a group without closing them.
    pub fn remove_from_group(&mut self, group_id: &GroupId, tab_ids: Vec<TabId>) -> Result<(), SolError> {
        let group = self
            .groups
            .get_mut(group_id)
            .ok_or_else(|| SolError::NotFound(format!("group {group_id}")))?;
        group.tab_ids.retain(|id| !tab_ids.contains(id));
        for id in tab_ids {
            if let Some(tab) = self.tabs.get_mut(&id) {
                if tab.group_id.as_ref() == Some(group_id) {
                    tab.group_id = None;
                    let snapshot = tab.clone();
                    self.events.push(TabEvent::Updated(snapshot));
                }
            }
        }
        self.events.push(TabEvent::GroupChanged(group_id.clone()));
        Ok(())
    }

    /// Dissolves a group; member tabs stay open.
    pub fn close_group(&mut self, group_id: &GroupId) -> Result<(), SolError> {
        let group = self
            .groups
            .remove(group_id)
            .ok_or_else(|| SolError::NotFound(format!("group {group_id}")))?;
        for id in group.tab_ids {
            if let Some(tab) = self.tabs.get_mut(&id) {
                tab.group_id = None;
                let snapshot = tab.clone();
                self.events.push(TabEvent::Updated(snapshot));
            }
        }
        self.events.push(TabEvent::GroupChanged(group_id.clone()));
        Ok(())
    }

    /// One tab by id.
    pub fn get(&self, tab_id: TabId) -> Option<&TabSnapshot> {
        self.tabs.get(&tab_id)
    }

    /// Tabs of one window ordered by index.
    pub fn list(&self, window_id: WindowId) -> Vec<TabSnapshot> {
        let mut out: Vec<TabSnapshot> = self
            .tabs
            .values()
            .filter(|t| t.window_id == Some(window_id))
            .cloned()
            .collect();
        out.sort_by_key(|t| (t.index.unwrap_or(u32::MAX), t.tab_id));
        out
    }

    /// Every tab ordered by (window, index).
    pub fn list_all(&self) -> Vec<TabSnapshot> {
        let mut out: Vec<TabSnapshot> = self.tabs.values().cloned().collect();
        out.sort_by_key(|t| {
            (
                t.window_id.map(|w| w.get()).unwrap_or(i64::MAX),
                t.index.unwrap_or(u32::MAX),
                t.tab_id,
            )
        });
        out
    }

    /// The active tab of a window, if any.
    pub fn active_tab(&self, window_id: WindowId) -> Option<&TabSnapshot> {
        self.active.get(&window_id).and_then(|id| self.tabs.get(id))
    }

    /// One group by id.
    pub fn group(&self, group_id: &GroupId) -> Option<&GroupSnapshot> {
        self.groups.get(group_id)
    }

    /// All groups of one window.
    pub fn list_groups(&self, window_id: WindowId) -> Vec<GroupSnapshot> {
        self.groups
            .values()
            .filter(|g| g.window_id == window_id)
            .cloned()
            .collect()
    }

    /// All groups across windows.
    pub fn list_groups_all(&self) -> Vec<GroupSnapshot> {
        self.groups.values().cloned().collect()
    }

    /// Takes the accumulated events since the last drain.
    pub fn drain_events(&mut self) -> Vec<TabEvent> {
        std::mem::take(&mut self.events)
    }

    fn tab_mut(&mut self, tab_id: TabId) -> Result<&mut TabSnapshot, SolError> {
        self.tabs
            .get_mut(&tab_id)
            .ok_or_else(|| SolError::NotFound(format!("tab {tab_id}")))
    }

    fn count_in_window(&self, window_id: WindowId) -> u32 {
        self.tabs
            .values()
            .filter(|t| t.window_id == Some(window_id))
            .count() as u32
    }

    fn window_order(&self, window_id: WindowId) -> Vec<TabId> {
        let mut tabs: Vec<&TabSnapshot> = self
            .tabs
            .values()
            .filter(|t| t.window_id == Some(window_id))
            .collect();
        tabs.sort_by_key(|t| (t.index.unwrap_or(u32::MAX), t.tab_id));
        tabs.into_iter().map(|t| t.tab_id).collect()
    }

    /// Removes a tab from its current group's member list (no events).
    fn detach_from_group(&mut self, tab_id: TabId) {
        let previous = self.tabs.get(&tab_id).and_then(|t| t.group_id.clone());
        if let Some(group_id) = previous {
            if let Some(group) = self.groups.get_mut(&group_id) {
                group.tab_ids.retain(|id| *id != tab_id);
            }
        }
    }
}

impl Default for TabModel {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn window(n: i64) -> WindowId {
        WindowId::new(n)
    }

    #[test]
    fn create_activate_and_list() {
        let mut model = TabModel::new();
        let w = window(1);
        let a = model.create(w, "https://a.example", true).unwrap();
        let b = model.create(w, "https://b.example", false).unwrap();
        let c = model.create(w, "", false).unwrap();

        assert_eq!(model.list(w).len(), 3);
        assert_eq!(model.active_tab(w).map(|t| t.tab_id), Some(a));
        assert!(model.get(a).unwrap().is_active);
        assert!(!model.get(b).unwrap().is_active);
        assert!(!model.get(c).unwrap().is_loading); // empty URL starts idle
        assert!(model.get(b).unwrap().is_loading);
    }

    #[test]
    fn close_reindexes_and_reactivates() {
        let mut model = TabModel::new();
        let w = window(1);
        let _a = model.create(w, "https://a.example", true).unwrap();
        let b = model.create(w, "https://b.example", false).unwrap();
        let _c = model.create(w, "https://c.example", false).unwrap();

        model.close(b).unwrap();
        let remaining = model.list(w);
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].index, Some(0));
        assert_eq!(remaining[1].index, Some(1));
        // Closing the active tab activates a neighbour.
        assert_eq!(model.active_tab(w).map(|t| t.tab_id), Some(_a));
    }

    #[test]
    fn move_tab_reorders_window() {
        let mut model = TabModel::new();
        let w = window(1);
        let _a = model.create(w, "https://a.example", true).unwrap();
        let _b = model.create(w, "https://b.example", false).unwrap();
        let c = model.create(w, "https://c.example", false).unwrap();

        model.move_tab(c, 0).unwrap();
        let order: Vec<String> = model.list(w).into_iter().map(|t| t.url).collect();
        assert_eq!(order, vec!["https://c.example", "https://a.example", "https://b.example"]);
    }

    #[test]
    fn pinning_and_partial_update() {
        let mut model = TabModel::new();
        let w = window(1);
        let a = model.create(w, "https://a.example", true).unwrap();
        model.set_pinned(a, true).unwrap();
        model
            .update(
                a,
                TabChanges {
                    title: Some("Example".to_string()),
                    is_loading: Some(false),
                    load_progress: Some(1.5), // clamped to 1.0
                    ..TabChanges::default()
                },
            )
            .unwrap();
        let tab = model.get(a).unwrap();
        assert!(tab.is_pinned);
        assert_eq!(tab.title, "Example");
        assert_eq!(tab.load_progress, 1.0);
    }

    #[test]
    fn group_lifecycle() {
        let mut model = TabModel::new();
        let w = window(1);
        let a = model.create(w, "https://a.example", true).unwrap();
        let b = model.create(w, "https://b.example", false).unwrap();
        let c = model.create(w, "https://c.example", false).unwrap();

        let group = model
            .create_group(w, "Research", "blue", vec![a, b])
            .unwrap();
        assert_eq!(model.group(&group).unwrap().tab_ids, vec![a, b]);
        assert_eq!(model.get(a).unwrap().group_id, Some(group.clone()));

        model.add_to_group(&group, vec![c]).unwrap();
        assert_eq!(model.group(&group).unwrap().tab_ids.len(), 3);

        model.remove_from_group(&group, vec![b]).unwrap();
        assert_eq!(model.get(b).unwrap().group_id, None);

        model.close_group(&group).unwrap();
        assert!(model.group(&group).is_none());
        assert_eq!(model.get(c).unwrap().group_id, None);

        // Cross-window grouping is rejected.
        let other = window(2);
        let d = model.create(other, "https://d.example", false).unwrap();
        assert!(model.create_group(w, "Bad", "red", vec![d]).is_err());
    }

    #[test]
    fn events_are_emitted_and_drained() {
        let mut model = TabModel::new();
        let w = window(1);
        let a = model.create(w, "https://a.example", true).unwrap();
        model.close(a).unwrap();
        let events = model.drain_events();
        assert!(events.iter().any(|e| matches!(e, TabEvent::Created(_))));
        assert!(events.iter().any(|e| matches!(e, TabEvent::Closed(_))));
        assert!(model.drain_events().is_empty());
    }
}
