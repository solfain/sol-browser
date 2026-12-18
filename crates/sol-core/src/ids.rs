//! Strongly typed identifiers shared across SOL modules.
//!
//! Numeric ids mirror the engine-side registries (`PageInfo.pageId`,
//! `TabInfo.tabId`, window ids); string ids mirror the engine's
//! `BrowserProfileID` and tab-group handles. Newtypes keep `TabId` and
//! `WindowId` from being swapped at call sites.

use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! numeric_id {
    ($name:ident, $inner:ty, $doc:expr) => {
        #[doc = $doc]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub $inner);

        impl $name {
            /// Wraps a raw value coming from the engine or an internal counter.
            pub const fn new(value: $inner) -> Self {
                Self(value)
            }

            /// Returns the raw value.
            pub const fn get(self) -> $inner {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

macro_rules! string_id {
    ($name:ident, $doc:expr) => {
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            /// Wraps a raw handle string coming from the engine or a generator.
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            /// Returns the handle as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

numeric_id!(TabId, u32, "Stable tab identifier owned by `sol-tabs`.");
numeric_id!(PageId, u32, "Page registry id (`PageInfo.pageId` semantics).");
numeric_id!(WindowId, i64, "Browser window id (engine window semantics).");
numeric_id!(DownloadId, u64, "Download task id.");
numeric_id!(BookmarkId, u64, "Bookmark node id.");
numeric_id!(VisitId, u64, "History visit id.");

string_id!(ProfileId, "Profile handle (engine `BrowserProfileID` semantics).");
string_id!(GroupId, "Tab-group handle (`TabGroup.groupId` semantics).");
