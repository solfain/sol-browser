//! Profile catalog: creation, switching and on-disk layout.
//!
//! Follows the verified engine semantics (`Browser.getProfiles` /
//! `Browser.loadProfile`, `BrowserProfileID` handles): a profile is a catalog
//! entry with a stable handle and a path under `<root>/Profiles/<id>`; the
//! engine loads it on request. This crate is pure bookkeeping — `sol-app`
//! performs the directory creation and the engine load.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sol_core::error::SolError;
use sol_core::ids::ProfileId;
use sol_core::snapshots::ProfileSnapshot;

/// Catalog entry with creation metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub snapshot: ProfileSnapshot,
    /// Unix time in milliseconds.
    pub created_at_ms: i64,
}

/// Profile catalog and current-profile pointer.
pub struct ProfileManager {
    root: PathBuf,
    profiles: BTreeMap<ProfileId, ProfileRecord>,
    current: Option<ProfileId>,
    default_id: Option<ProfileId>,
}

impl ProfileManager {
    /// A catalog rooted at `root` (profile directories live under
    /// `<root>/Profiles/<id>`).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            profiles: BTreeMap::new(),
            current: None,
            default_id: None,
        }
    }

    /// Creates a profile and returns its handle. The first profile becomes the
    /// default and current one.
    pub fn create(&mut self, name: &str, now_ms: i64) -> Result<ProfileId, SolError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(SolError::Invalid("profile name is empty".to_string()));
        }
        if self.profiles.values().any(|p| p.snapshot.name == trimmed) {
            return Err(SolError::Conflict(format!("profile '{trimmed}' already exists")));
        }
        let id = ProfileId::new(format!("p-{}", uuid::Uuid::new_v4().simple()));
        let path = self
            .root
            .join("Profiles")
            .join(id.as_str())
            .to_string_lossy()
            .to_string();
        let is_default = self.profiles.is_empty();
        let snapshot = ProfileSnapshot {
            id: id.clone(),
            name: trimmed.to_string(),
            path,
            is_default,
            loaded: false,
        };
        self.profiles.insert(
            id.clone(),
            ProfileRecord {
                snapshot,
                created_at_ms: now_ms,
            },
        );
        if is_default {
            self.default_id = Some(id.clone());
            self.current = Some(id.clone());
        }
        Ok(id)
    }

    /// Marks a profile as the one the engine has loaded.
    pub fn switch(&mut self, id: &ProfileId) -> Result<(), SolError> {
        if !self.profiles.contains_key(id) {
            return Err(SolError::NotFound(format!("profile {id}")));
        }
        for (pid, record) in self.profiles.iter_mut() {
            record.snapshot.loaded = pid == id;
        }
        self.current = Some(id.clone());
        Ok(())
    }

    /// Deletes a profile. The current profile cannot be deleted.
    pub fn delete(&mut self, id: &ProfileId) -> Result<(), SolError> {
        if self.current.as_ref() == Some(id) {
            return Err(SolError::Invalid("cannot delete the current profile".to_string()));
        }
        self.profiles
            .remove(id)
            .ok_or_else(|| SolError::NotFound(format!("profile {id}")))?;
        if self.default_id.as_ref() == Some(id) {
            self.default_id = self.profiles.keys().min().cloned();
            if let Some(new_default) = self.default_id.clone() {
                if let Some(record) = self.profiles.get_mut(&new_default) {
                    record.snapshot.is_default = true;
                }
            }
        }
        Ok(())
    }

    /// Marks a profile as the default for future sessions.
    pub fn set_default(&mut self, id: &ProfileId) -> Result<(), SolError> {
        if !self.profiles.contains_key(id) {
            return Err(SolError::NotFound(format!("profile {id}")));
        }
        for (pid, record) in self.profiles.iter_mut() {
            record.snapshot.is_default = pid == id;
        }
        self.default_id = Some(id.clone());
        Ok(())
    }

    /// All profiles ordered by handle.
    pub fn list(&self) -> Vec<ProfileSnapshot> {
        self.profiles.values().map(|r| r.snapshot.clone()).collect()
    }

    /// One profile by handle.
    pub fn get(&self, id: &ProfileId) -> Option<&ProfileRecord> {
        self.profiles.get(id)
    }

    /// The currently loaded profile handle, if any.
    pub fn current(&self) -> Option<&ProfileId> {
        self.current.as_ref()
    }

    /// Directory path for a profile id (does not touch the filesystem).
    pub fn profile_dir(&self, id: &ProfileId) -> PathBuf {
        self.root.join("Profiles").join(id.as_str())
    }

    /// The catalog root.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn first_profile_becomes_default_and_current() {
        let mut manager = ProfileManager::new("/data/sol");
        let id = manager.create("Personal", 1000).unwrap();
        assert_eq!(manager.current(), Some(&id));
        let snapshot = manager.get(&id).unwrap().snapshot.clone();
        assert!(snapshot.is_default);
        // Component-wise prefix check keeps the test platform-agnostic
        // (Windows builds paths with backslashes).
        let expected_dir = PathBuf::from("/data/sol").join("Profiles");
        assert!(Path::new(&snapshot.path).starts_with(&expected_dir));
        assert_eq!(manager.profile_dir(&id), PathBuf::from("/data/sol").join("Profiles").join(id.as_str()));
    }

    #[test]
    fn switch_delete_and_default_rules() {
        let mut manager = ProfileManager::new("/data/sol");
        let a = manager.create("Personal", 1000).unwrap();
        let b = manager.create("Work", 2000).unwrap();

        manager.switch(&b).unwrap();
        assert!(manager.get(&b).unwrap().snapshot.loaded);
        assert!(!manager.get(&a).unwrap().snapshot.loaded);
        assert!(manager.delete(&b).is_err(), "current profile cannot be deleted");

        manager.switch(&a).unwrap();
        manager.delete(&b).unwrap();
        assert!(manager.get(&b).is_none());
        assert!(manager.create("Personal", 3000).is_err(), "duplicate names rejected");
    }
}
