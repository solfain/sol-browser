//! Typed commands of the extended CDP dialect.
//!
//! Method names are verified against the audited BrowserOS protocol snapshot
//! (`agent/crates/browseros-cdp/protocol/protocol.json`). Parameter *shapes*
//! are best-effort until SOL vendors its own protocol snapshot at M2
//! (`sol-chromium/protocol/`), after which codegen replaces this module.

use serde::{Deserialize, Serialize};
use sol_core::snapshots::Bounds;

use crate::msg::CdpRequest;

/// Engine commands used by the SOL application layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BrowserCommand {
    // -- tabs (Browser domain extensions) --
    GetTabs,
    CreateTab {
        url: String,
        window_id: Option<i64>,
        background: bool,
    },
    CloseTab {
        tab_id: u32,
    },
    ActivateTab {
        tab_id: u32,
    },
    MoveTab {
        tab_id: u32,
        index: u32,
    },
    DuplicateTab {
        tab_id: u32,
    },
    PinTab {
        tab_id: u32,
    },
    UnpinTab {
        tab_id: u32,
    },
    // -- tab groups --
    GetTabGroups,
    CreateTabGroup {
        window_id: i64,
        title: String,
        color: String,
        tab_ids: Vec<u32>,
    },
    UpdateTabGroup {
        group_id: String,
        title: Option<String>,
        color: Option<String>,
        collapsed: Option<bool>,
    },
    CloseTabGroup {
        group_id: String,
    },
    AddTabsToGroup {
        group_id: String,
        tab_ids: Vec<u32>,
    },
    RemoveTabsFromGroup {
        group_id: String,
        tab_ids: Vec<u32>,
    },
    // -- windows --
    GetWindows,
    CreateWindow {
        url: Option<String>,
    },
    CloseWindow {
        window_id: i64,
    },
    ActivateWindow {
        window_id: i64,
    },
    SetWindowBounds {
        window_id: i64,
        bounds: Bounds,
    },
    // -- profiles --
    GetProfiles,
    LoadProfile {
        profile_id: String,
    },
    // -- downloads --
    SetDownloadBehavior {
        behavior: String,
        download_path: Option<String>,
    },
    CancelDownload {
        guid: String,
    },
    // -- history (custom domain) --
    HistorySearch {
        query: String,
        limit: u32,
    },
    HistoryRecent {
        limit: u32,
    },
    HistoryDeleteUrl {
        url: String,
    },
    // -- bookmarks (custom domain) --
    GetBookmarks,
    SearchBookmarks {
        query: String,
    },
    CreateBookmark {
        parent_id: Option<String>,
        title: String,
        url: Option<String>,
    },
    // -- misc --
    GetVersion,
}

impl BrowserCommand {
    /// The wire method name (`Domain.method`), verified against the audit.
    pub fn method(&self) -> &'static str {
        match self {
            Self::GetTabs => "Browser.getTabs",
            Self::CreateTab { .. } => "Browser.createTab",
            Self::CloseTab { .. } => "Browser.closeTab",
            Self::ActivateTab { .. } => "Browser.activateTab",
            Self::MoveTab { .. } => "Browser.moveTab",
            Self::DuplicateTab { .. } => "Browser.duplicateTab",
            Self::PinTab { .. } => "Browser.pinTab",
            Self::UnpinTab { .. } => "Browser.unpinTab",
            Self::GetTabGroups => "Browser.getTabGroups",
            Self::CreateTabGroup { .. } => "Browser.createTabGroup",
            Self::UpdateTabGroup { .. } => "Browser.updateTabGroup",
            Self::CloseTabGroup { .. } => "Browser.closeTabGroup",
            Self::AddTabsToGroup { .. } => "Browser.addTabsToGroup",
            Self::RemoveTabsFromGroup { .. } => "Browser.removeTabsFromGroup",
            Self::GetWindows => "Browser.getWindows",
            Self::CreateWindow { .. } => "Browser.createWindow",
            Self::CloseWindow { .. } => "Browser.closeWindow",
            Self::ActivateWindow { .. } => "Browser.activateWindow",
            Self::SetWindowBounds { .. } => "Browser.setWindowBounds",
            Self::GetProfiles => "Browser.getProfiles",
            Self::LoadProfile { .. } => "Browser.loadProfile",
            Self::SetDownloadBehavior { .. } => "Browser.setDownloadBehavior",
            Self::CancelDownload { .. } => "Browser.cancelDownload",
            Self::HistorySearch { .. } => "History.search",
            Self::HistoryRecent { .. } => "History.getRecent",
            Self::HistoryDeleteUrl { .. } => "History.deleteUrl",
            Self::GetBookmarks => "Bookmarks.getBookmarks",
            Self::SearchBookmarks { .. } => "Bookmarks.searchBookmarks",
            Self::CreateBookmark { .. } => "Bookmarks.createBookmark",
            Self::GetVersion => "Browser.getVersion",
        }
    }

    /// The wire parameters (camelCase keys per CDP convention).
    pub fn params(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            Self::GetTabs
            | Self::GetTabGroups
            | Self::GetWindows
            | Self::GetProfiles
            | Self::GetBookmarks
            | Self::GetVersion => json!({}),
            Self::CreateTab {
                url,
                window_id,
                background,
            } => json!({ "url": url, "windowId": window_id, "background": background }),
            Self::CloseTab { tab_id } | Self::ActivateTab { tab_id } | Self::PinTab { tab_id } | Self::UnpinTab { tab_id } | Self::DuplicateTab { tab_id } => {
                json!({ "tabId": tab_id })
            }
            Self::MoveTab { tab_id, index } => json!({ "tabId": tab_id, "index": index }),
            Self::CreateTabGroup {
                window_id,
                title,
                color,
                tab_ids,
            } => json!({ "windowId": window_id, "title": title, "color": color, "tabIds": tab_ids }),
            Self::UpdateTabGroup {
                group_id,
                title,
                color,
                collapsed,
            } => json!({ "groupId": group_id, "title": title, "color": color, "collapsed": collapsed }),
            Self::CloseTabGroup { group_id } => json!({ "groupId": group_id }),
            Self::AddTabsToGroup { group_id, tab_ids } | Self::RemoveTabsFromGroup { group_id, tab_ids } => {
                json!({ "groupId": group_id, "tabIds": tab_ids })
            }
            Self::CreateWindow { url } => json!({ "url": url }),
            Self::CloseWindow { window_id } | Self::ActivateWindow { window_id } => {
                json!({ "windowId": window_id })
            }
            Self::SetWindowBounds { window_id, bounds } => {
                json!({ "windowId": window_id, "bounds": {
                    "left": bounds.x, "top": bounds.y,
                    "width": bounds.width, "height": bounds.height
                }})
            }
            Self::LoadProfile { profile_id } => json!({ "profileId": profile_id }),
            Self::SetDownloadBehavior {
                behavior,
                download_path,
            } => json!({ "behavior": behavior, "downloadPath": download_path }),
            Self::CancelDownload { guid } => json!({ "guid": guid }),
            Self::HistorySearch { query, limit } => json!({ "query": query, "limit": limit }),
            Self::HistoryRecent { limit } => json!({ "limit": limit }),
            Self::HistoryDeleteUrl { url } => json!({ "url": url }),
            Self::SearchBookmarks { query } => json!({ "query": query }),
            Self::CreateBookmark {
                parent_id,
                title,
                url,
            } => json!({ "parentId": parent_id, "title": title, "url": url }),
        }
    }

    /// Builds the wire request with the given correlation id.
    pub fn to_request(&self, id: u64) -> CdpRequest {
        CdpRequest {
            id,
            method: self.method().to_string(),
            params: self.params(),
            session_id: None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn method_names_match_the_verified_dialect() {
        assert_eq!(BrowserCommand::GetTabs.method(), "Browser.getTabs");
        assert_eq!(
            BrowserCommand::CreateTab {
                url: "https://sol.dev".into(),
                window_id: Some(1),
                background: false
            }
            .method(),
            "Browser.createTab"
        );
        assert_eq!(BrowserCommand::GetTabGroups.method(), "Browser.getTabGroups");
        assert_eq!(
            BrowserCommand::HistorySearch { query: "x".into(), limit: 5 }.method(),
            "History.search"
        );
        assert_eq!(BrowserCommand::GetBookmarks.method(), "Bookmarks.getBookmarks");
        assert_eq!(BrowserCommand::GetVersion.method(), "Browser.getVersion");
    }

    #[test]
    fn request_building_serializes_expected_shape() {
        let command = BrowserCommand::MoveTab {
            tab_id: 7,
            index: 2,
        };
        let request = command.to_request(42);
        assert_eq!(request.id, 42);
        assert_eq!(request.method, "Browser.moveTab");
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["params"]["tabId"], 7);
        assert_eq!(json["params"]["index"], 2);

        let bounds = BrowserCommand::SetWindowBounds {
            window_id: 3,
            bounds: Bounds {
                x: 10,
                y: 20,
                width: 800,
                height: 600,
            },
        };
        let json = bounds.params();
        assert_eq!(json["bounds"]["left"], 10);
        assert_eq!(json["bounds"]["width"], 800);
    }
}
