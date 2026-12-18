//! Bookmark tree store.
//!
//! Owns the bookmark hierarchy that the SOL UI renders (bookmarks bar,
//! manager). The engine's custom CDP `Bookmarks` domain
//! (`getBookmarks`/`searchBookmarks`/`createBookmark`/… ) is used at M2 to
//! migrate engine-side bookmarks and Chrome imports arrive through
//! `import_chrome_json` (Chrome's `Bookmarks` file format).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sol_core::error::SolError;
use sol_core::ids::BookmarkId;

/// One bookmark node: a URL bookmark or a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkNode {
    pub id: BookmarkId,
    pub parent: BookmarkId,
    pub title: String,
    /// `None` for folders.
    pub url: Option<String>,
    pub index: u32,
    pub is_folder: bool,
}

/// Bookmark tree with a fixed root folder (id 1).
pub struct BookmarkStore {
    nodes: BTreeMap<BookmarkId, BookmarkNode>,
    next_id: u64,
}

impl BookmarkStore {
    /// A tree containing only the root folder.
    pub fn new() -> Self {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            BookmarkId::new(1),
            BookmarkNode {
                id: BookmarkId::new(1),
                parent: BookmarkId::new(1),
                title: "root".to_string(),
                url: None,
                index: 0,
                is_folder: true,
            },
        );
        Self { nodes, next_id: 2 }
    }

    /// The root folder id.
    pub fn root_id(&self) -> BookmarkId {
        BookmarkId::new(1)
    }

    /// Adds a folder under `parent`.
    pub fn add_folder(&mut self, parent: BookmarkId, title: &str) -> Result<BookmarkId, SolError> {
        self.insert_node(parent, title.to_string(), None, true)
    }

    /// Adds a URL bookmark under `parent`.
    pub fn add_url(&mut self, parent: BookmarkId, title: &str, url: &str) -> Result<BookmarkId, SolError> {
        if url.trim().is_empty() {
            return Err(SolError::Invalid("bookmark url is empty".to_string()));
        }
        self.insert_node(parent, title.to_string(), Some(url.to_string()), false)
    }

    /// Updates title and/or URL of a node (folders ignore URL updates).
    pub fn update(
        &mut self,
        id: BookmarkId,
        title: Option<String>,
        url: Option<String>,
    ) -> Result<(), SolError> {
        let node = self
            .nodes
            .get_mut(&id)
            .ok_or_else(|| SolError::NotFound(format!("bookmark {id}")))?;
        if let Some(title) = title {
            node.title = title;
        }
        if let (Some(url), false) = (url, node.is_folder) {
            node.url = Some(url);
        }
        Ok(())
    }

    /// Moves a node under `new_parent` at `new_index`, shifting siblings.
    ///
    /// Folders cannot be moved inside their own subtree.
    pub fn move_node(
        &mut self,
        id: BookmarkId,
        new_parent: BookmarkId,
        new_index: u32,
    ) -> Result<(), SolError> {
        self.ensure_exists(&id)?;
        self.ensure_folder(&new_parent)?;
        if id == self.root_id() {
            return Err(SolError::Invalid("cannot move the root folder".to_string()));
        }
        if self.is_descendant(&new_parent, &id) {
            return Err(SolError::Invalid("cannot move a folder into itself".to_string()));
        }
        let old_parent = self
            .nodes
            .get(&id)
            .map(|n| n.parent)
            .ok_or_else(|| SolError::NotFound(format!("bookmark {id}")))?;
        // Close the gap under the old parent.
        if let Some(old_index) = self.nodes.get(&id).map(|n| n.index) {
            for node in self.nodes.values_mut() {
                if node.parent == old_parent && node.id != id && node.index > old_index {
                    node.index -= 1;
                }
            }
        }
        // Make room under the new parent and place the node.
        let target = new_index.min(self.child_count(&new_parent));
        for node in self.nodes.values_mut() {
            if node.parent == new_parent && node.id != id && node.index >= target {
                node.index += 1;
            }
        }
        if let Some(node) = self.nodes.get_mut(&id) {
            node.parent = new_parent;
            node.index = target;
        }
        Ok(())
    }

    /// Removes a node; removing a folder removes its whole subtree.
    pub fn remove(&mut self, id: BookmarkId) -> Result<(), SolError> {
        self.ensure_exists(&id)?;
        if id == self.root_id() {
            return Err(SolError::Invalid("cannot remove the root folder".to_string()));
        }
        let (parent, index) = self
            .nodes
            .get(&id)
            .map(|n| (n.parent, n.index))
            .ok_or_else(|| SolError::NotFound(format!("bookmark {id}")))?;
        let mut doomed = Vec::new();
        self.collect_subtree(&id, &mut doomed);
        for node_id in &doomed {
            self.nodes.remove(node_id);
        }
        // Close the gap left among the removed node's former siblings.
        for node in self.nodes.values_mut() {
            if node.parent == parent && node.index > index {
                node.index -= 1;
            }
        }
        Ok(())
    }

    /// Children of a folder ordered by index.
    pub fn children(&self, parent: BookmarkId) -> Vec<BookmarkNode> {
        let mut out: Vec<BookmarkNode> = self
            .nodes
            .values()
            .filter(|n| n.parent == parent && n.id != parent)
            .cloned()
            .collect();
        out.sort_by_key(|n| (n.index, n.id));
        out
    }

    /// One node by id.
    pub fn get(&self, id: BookmarkId) -> Option<&BookmarkNode> {
        self.nodes.get(&id)
    }

    /// Substring search over titles and URLs (case-insensitive).
    pub fn search(&self, query: &str) -> Vec<BookmarkNode> {
        let needle = query.to_lowercase();
        self.nodes
            .values()
            .filter(|n| n.id != self.root_id())
            .filter(|n| {
                n.title.to_lowercase().contains(&needle)
                    || n.url.as_deref().map(|u| u.to_lowercase().contains(&needle)) == Some(true)
            })
            .cloned()
            .collect()
    }

    /// Total node count excluding the root.
    pub fn len(&self) -> usize {
        self.nodes.len().saturating_sub(1)
    }

    /// Whether the store holds no bookmarks.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Imports Chrome's `Bookmarks` JSON file (the `roots` object shape).
    ///
    /// Each Chrome root (`bookmark_bar`, `other`, `synced`) becomes a folder
    /// under the SOL root. Returns the number of imported nodes.
    pub fn import_chrome_json(&mut self, value: &serde_json::Value) -> Result<u32, SolError> {
        let roots = value
            .get("roots")
            .ok_or_else(|| SolError::Invalid("missing 'roots' in Chrome bookmarks".to_string()))?;
        let mut imported = 0;
        for (key, root) in roots.as_object().map(|o| o.iter()).into_iter().flatten() {
            if !root.is_object() {
                continue;
            }
            let label = match key.as_str() {
                "bookmark_bar" => "Bookmarks bar",
                "other" => "Other bookmarks",
                "synced" => "Mobile bookmarks",
                other => other,
            };
            let folder = self.add_folder(self.root_id(), label)?;
            self.import_chrome_children(root, folder, &mut imported, 0)?;
        }
        Ok(imported)
    }

    fn import_chrome_children(
        &mut self,
        chrome_node: &serde_json::Value,
        parent: BookmarkId,
        imported: &mut u32,
        depth: u32,
    ) -> Result<(), SolError> {
        if depth > 64 {
            return Err(SolError::Invalid("Chrome bookmark tree too deep".to_string()));
        }
        let children = chrome_node.get("children").and_then(|c| c.as_array());
        for child in children.into_iter().flatten() {
            let name = child.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let ty = child.get("type").and_then(|t| t.as_str()).unwrap_or("url");
            if ty == "folder" {
                let folder = self.add_folder(parent, name)?;
                *imported += 1;
                self.import_chrome_children(child, folder, imported, depth + 1)?;
            } else {
                let url = child.get("url").and_then(|u| u.as_str()).unwrap_or("");
                if !url.is_empty() {
                    self.add_url(parent, name, url)?;
                    *imported += 1;
                }
            }
        }
        Ok(())
    }

    fn insert_node(
        &mut self,
        parent: BookmarkId,
        title: String,
        url: Option<String>,
        is_folder: bool,
    ) -> Result<BookmarkId, SolError> {
        self.ensure_folder(&parent)?;
        let id = BookmarkId::new(self.next_id);
        self.next_id += 1;
        let index = self.child_count(&parent);
        self.nodes.insert(
            id,
            BookmarkNode {
                id,
                parent,
                title,
                url,
                index,
                is_folder,
            },
        );
        Ok(id)
    }

    fn ensure_exists(&self, id: &BookmarkId) -> Result<(), SolError> {
        if self.nodes.contains_key(id) {
            Ok(())
        } else {
            Err(SolError::NotFound(format!("bookmark {id}")))
        }
    }

    fn ensure_folder(&self, id: &BookmarkId) -> Result<(), SolError> {
        match self.nodes.get(id) {
            Some(node) if node.is_folder => Ok(()),
            Some(_) => Err(SolError::Invalid(format!("bookmark {id} is not a folder"))),
            None => Err(SolError::NotFound(format!("bookmark {id}"))),
        }
    }

    fn child_count(&self, parent: &BookmarkId) -> u32 {
        self.nodes
            .values()
            .filter(|n| n.parent == *parent && n.id != *parent)
            .count() as u32
    }

    fn is_descendant(&self, candidate: &BookmarkId, ancestor: &BookmarkId) -> bool {
        let mut cursor = Some(*candidate);
        while let Some(id) = cursor {
            if id == *ancestor {
                return true;
            }
            cursor = self.nodes.get(&id).map(|n| n.parent);
            if cursor == Some(id) {
                break; // reached the root
            }
        }
        false
    }

    fn collect_subtree(&self, id: &BookmarkId, out: &mut Vec<BookmarkId>) {
        out.push(*id);
        for child in self.nodes.values().filter(|n| n.parent == *id && n.id != *id) {
            self.collect_subtree(&child.id, out);
        }
    }
}

impl Default for BookmarkStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn add_update_search() {
        let mut store = BookmarkStore::new();
        let root = store.root_id();
        let bar = store.add_folder(root, "Bookmarks bar").unwrap();
        let a = store.add_url(bar, "Rust", "https://rust-lang.org").unwrap();
        store.update(a, Some("Rust Lang".to_string()), None).unwrap();
        assert_eq!(store.get(a).unwrap().title, "Rust Lang");
        assert_eq!(store.search("rust").len(), 1);
        assert_eq!(store.search("nope").len(), 0);
        assert_eq!(store.children(bar).len(), 1);
    }

    #[test]
    fn move_node_reindexes_siblings() {
        let mut store = BookmarkStore::new();
        let root = store.root_id();
        let a = store.add_url(root, "A", "https://a.test").unwrap();
        let _b = store.add_url(root, "B", "https://b.test").unwrap();
        let c = store.add_url(root, "C", "https://c.test").unwrap();

        store.move_node(c, root, 0).unwrap();
        let titles: Vec<String> = store.children(root).into_iter().map(|n| n.title).collect();
        assert_eq!(titles, vec!["C", "A", "B"]);
        assert!(store.move_node(a, a, 0).is_err(), "folder target must exist and not be self");
    }

    #[test]
    fn folder_subtree_guard_and_removal() {
        let mut store = BookmarkStore::new();
        let root = store.root_id();
        let folder = store.add_folder(root, "F").unwrap();
        let inner = store.add_folder(folder, "Inner").unwrap();
        store.add_url(inner, "X", "https://x.test").unwrap();

        assert!(store.move_node(folder, inner, 0).is_err(), "cannot move folder into its subtree");
        store.remove(folder).unwrap();
        assert_eq!(store.len(), 0);
    }

    #[test]
    fn imports_chrome_format() {
        let mut store = BookmarkStore::new();
        let json = serde_json::json!({
            "roots": {
                "bookmark_bar": {
                    "name": "Bookmarks bar",
                    "children": [
                        {"type": "url", "name": "Rust", "url": "https://rust-lang.org"},
                        {"type": "folder", "name": "News", "children": [
                            {"type": "url", "name": "Example", "url": "https://example.com"}
                        ]}
                    ]
                },
                "other": {"name": "Other bookmarks", "children": []}
            }
        });
        let imported = store.import_chrome_json(&json).unwrap();
        assert_eq!(imported, 3);
        assert_eq!(store.search("rust").len(), 1);
        assert_eq!(store.search("example").len(), 1);
    }
}
