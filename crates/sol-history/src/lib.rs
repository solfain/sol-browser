//! Browsing history: URL-deduped visit records with search and eviction.
//!
//! The engine's custom CDP `History` domain (`search`, `getRecent`,
//! `deleteUrl`, `deleteRange`) provides import/compat at M2; this store is the
//! Rust-owned source the SOL UI reads. Timestamps are unix milliseconds,
//! injected by callers so tests stay pure.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sol_core::error::SolError;
use sol_core::ids::VisitId;

/// How a page was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VisitTransition {
    /// Followed a link.
    #[default]
    Link,
    /// Typed into the address bar or search box.
    Typed,
    /// Submitted a form.
    FormSubmit,
    /// Reloaded.
    Reload,
    /// Anything else (redirect chains, restores).
    Other,
}

/// One URL record: last title, last visit time and visit counter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisitRecord {
    pub id: VisitId,
    pub url: String,
    pub title: String,
    /// Unix time in milliseconds of the most recent visit.
    pub last_visit_ms: i64,
    pub visit_count: u64,
    pub transition: VisitTransition,
}

/// History store with a size cap (oldest-by-last-visit evicted first).
pub struct HistoryStore {
    records: BTreeMap<VisitId, VisitRecord>,
    by_url: BTreeMap<String, VisitId>,
    next_id: u64,
    max_urls: usize,
}

impl HistoryStore {
    /// A store retaining at most `max_urls` distinct URLs.
    pub fn new(max_urls: usize) -> Self {
        Self {
            records: BTreeMap::new(),
            by_url: BTreeMap::new(),
            next_id: 1,
            max_urls: max_urls.max(1),
        }
    }

    /// Records a visit, deduping by URL (bumps counter, refreshes title/time).
    pub fn add_visit(
        &mut self,
        url: &str,
        title: &str,
        visit_time_ms: i64,
        transition: VisitTransition,
    ) -> Result<VisitId, SolError> {
        if url.trim().is_empty() {
            return Err(SolError::Invalid("history url is empty".to_string()));
        }
        if let Some(existing) = self.by_url.get(url).copied() {
            if let Some(record) = self.records.get_mut(&existing) {
                record.title = title.to_string();
                record.last_visit_ms = visit_time_ms;
                record.visit_count = record.visit_count.saturating_add(1);
                record.transition = transition;
                return Ok(existing);
            }
        }
        let id = VisitId::new(self.next_id);
        self.next_id += 1;
        self.records.insert(
            id,
            VisitRecord {
                id,
                url: url.to_string(),
                title: title.to_string(),
                last_visit_ms: visit_time_ms,
                visit_count: 1,
                transition,
            },
        );
        self.by_url.insert(url.to_string(), id);
        self.evict_over_cap();
        Ok(id)
    }

    /// Case-insensitive substring search over URLs and titles, newest first.
    pub fn search(&self, query: &str, limit: usize) -> Vec<VisitRecord> {
        let needle = query.to_lowercase();
        let mut out: Vec<VisitRecord> = self
            .records
            .values()
            .filter(|r| {
                r.url.to_lowercase().contains(&needle) || r.title.to_lowercase().contains(&needle)
            })
            .cloned()
            .collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.last_visit_ms));
        out.truncate(limit);
        out
    }

    /// Most recently visited records, newest first.
    pub fn recent(&self, limit: usize) -> Vec<VisitRecord> {
        let mut out: Vec<VisitRecord> = self.records.values().cloned().collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.last_visit_ms));
        out.truncate(limit);
        out
    }

    /// Deletes one URL from history.
    pub fn delete_url(&mut self, url: &str) -> bool {
        if let Some(id) = self.by_url.remove(url) {
            self.records.remove(&id);
            return true;
        }
        false
    }

    /// Deletes every record last visited within `[from_ms, to_ms]` inclusive.
    /// Returns the number of removed records.
    pub fn delete_range(&mut self, from_ms: i64, to_ms: i64) -> usize {
        let doomed: Vec<VisitId> = self
            .records
            .values()
            .filter(|r| r.last_visit_ms >= from_ms && r.last_visit_ms <= to_ms)
            .map(|r| r.id)
            .collect();
        let count = doomed.len();
        for id in doomed {
            if let Some(record) = self.records.remove(&id) {
                self.by_url.remove(&record.url);
            }
        }
        count
    }

    /// Number of distinct URLs retained.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Drops the oldest-by-last-visit records beyond the cap.
    fn evict_over_cap(&mut self) {
        if self.records.len() <= self.max_urls {
            return;
        }
        let mut by_age: Vec<(i64, VisitId)> = self
            .records
            .values()
            .map(|r| (r.last_visit_ms, r.id))
            .collect();
        by_age.sort();
        let overflow = self.records.len() - self.max_urls;
        for (_, id) in by_age.into_iter().take(overflow) {
            if let Some(record) = self.records.remove(&id) {
                self.by_url.remove(&record.url);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn dedupes_by_url_and_counts_visits() {
        let mut store = HistoryStore::new(10);
        let a = store
            .add_visit("https://a.test", "A", 100, VisitTransition::Typed)
            .unwrap();
        let b = store
            .add_visit("https://a.test", "A v2", 200, VisitTransition::Link)
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(store.len(), 1);
        let record = &store.recent(10)[0];
        assert_eq!(record.visit_count, 2);
        assert_eq!(record.title, "A v2");
        assert_eq!(record.last_visit_ms, 200);
    }

    #[test]
    fn search_and_recent_are_newest_first() {
        let mut store = HistoryStore::new(10);
        store
            .add_visit("https://rust-lang.org", "Rust", 100, VisitTransition::Typed)
            .unwrap();
        store
            .add_visit("https://example.com/boats", "Boats", 300, VisitTransition::Link)
            .unwrap();
        store
            .add_visit("https://example.com/cats", "Cats", 200, VisitTransition::Link)
            .unwrap();

        let hits = store.search("example", 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Boats");
        assert_eq!(store.search("rust", 10).len(), 1);
        assert_eq!(store.recent(1)[0].title, "Boats");
    }

    #[test]
    fn delete_url_range_and_eviction() {
        let mut store = HistoryStore::new(2);
        store.add_visit("https://a.test", "A", 100, VisitTransition::Typed).unwrap();
        store.add_visit("https://b.test", "B", 200, VisitTransition::Typed).unwrap();
        store.add_visit("https://c.test", "C", 300, VisitTransition::Typed).unwrap();
        // Cap 2: "a" (oldest) evicted.
        assert_eq!(store.len(), 2);
        assert!(store.delete_url("https://b.test"));
        assert!(!store.delete_url("https://b.test"));
        assert_eq!(store.delete_range(250, 400), 1);
        assert!(store.is_empty());
    }
}
