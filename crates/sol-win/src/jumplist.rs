//! Jump-list model (recent/frequent destinations for the taskbar menu).

use serde::{Deserialize, Serialize};

/// One jump-list destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JumpItem {
    pub title: String,
    /// File path or URL the item opens.
    pub path: String,
    /// Launch arguments.
    pub args: String,
}

/// Recent/frequent destination lists with dedupe and caps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct JumpList {
    pub recent: Vec<JumpItem>,
    pub frequent: Vec<JumpItem>,
}

impl JumpList {
    /// Maximum items retained per list (Windows shows roughly ten).
    pub const CAP: usize = 10;

    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a destination at the top of `recent`, deduped by path.
    pub fn add_recent(&mut self, item: JumpItem) {
        Self::push_deduped(&mut self.recent, item);
    }

    /// Records a destination at the top of `frequent`, deduped by path.
    pub fn add_frequent(&mut self, item: JumpItem) {
        Self::push_deduped(&mut self.frequent, item);
    }

    fn push_deduped(list: &mut Vec<JumpItem>, item: JumpItem) {
        list.retain(|existing| existing.path != item.path);
        list.insert(0, item);
        list.truncate(Self::CAP);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn item(path: &str) -> JumpItem {
        JumpItem {
            title: path.to_string(),
            path: path.to_string(),
            args: String::new(),
        }
    }

    #[test]
    fn dedupes_and_caps() {
        let mut list = JumpList::new();
        for n in 0..12 {
            list.add_recent(item(&format!("p{n}")));
        }
        assert_eq!(list.recent.len(), JumpList::CAP);
        list.add_recent(item("p11"));
        assert_eq!(list.recent[0].path, "p11");
        assert_eq!(list.recent.iter().filter(|i| i.path == "p11").count(), 1);
    }
}
