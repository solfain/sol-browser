//! Download coordinator model.
//!
//! Maps the engine's download events (`Browser.downloadWillBegin` with
//! `suggestedFilename`, `Browser.downloadProgress` with `guid`/`state`/
//! `filePath`) onto coordinator tasks with legal state transitions. File
//! naming follows the browser convention `name (2).ext` on collision.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sol_core::download_types::{DownloadProgress, DownloadState};
use sol_core::error::SolError;
use sol_core::ids::DownloadId;

/// One download task tracked by the coordinator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadTask {
    pub id: DownloadId,
    /// Engine download guid (from `downloadWillBegin.guid`).
    pub guid: String,
    pub url: String,
    pub suggested_filename: String,
    /// Final target path decided by the coordinator (edge fills the directory).
    pub target_path: String,
    pub state: DownloadState,
    pub progress: DownloadProgress,
    /// Unix time in milliseconds.
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
    /// Engine or security flagged the file as potentially unsafe.
    pub dangerous: bool,
}

/// Download registry with state-machine guards.
pub struct DownloadModel {
    tasks: BTreeMap<DownloadId, DownloadTask>,
    next_id: u64,
    events: Vec<DownloadId>,
}

impl DownloadModel {
    /// An empty model.
    pub fn new() -> Self {
        Self {
            tasks: BTreeMap::new(),
            next_id: 1,
            events: Vec::new(),
        }
    }

    /// Registers a new task (engine announced the download).
    pub fn begin(
        &mut self,
        guid: &str,
        url: &str,
        suggested_filename: &str,
        target_path: &str,
        now_ms: i64,
    ) -> DownloadId {
        let id = DownloadId::new(self.next_id);
        self.next_id += 1;
        self.tasks.insert(
            id,
            DownloadTask {
                id,
                guid: guid.to_string(),
                url: url.to_string(),
                suggested_filename: suggested_filename.to_string(),
                target_path: target_path.to_string(),
                state: DownloadState::Pending,
                progress: DownloadProgress::default(),
                started_at_ms: now_ms,
                finished_at_ms: None,
                dangerous: false,
            },
        );
        self.events.push(id);
        id
    }

    /// Applies byte progress; terminal states reject further updates.
    pub fn progress(
        &mut self,
        id: DownloadId,
        received_bytes: u64,
        total_bytes: Option<u64>,
    ) -> Result<(), SolError> {
        let task = self.task_mut(id)?;
        if task.state.is_terminal() {
            return Err(SolError::Invalid(format!(
                "download {id} already {:?}",
                task.state
            )));
        }
        task.state = DownloadState::InProgress;
        task.progress = DownloadProgress {
            received_bytes,
            total_bytes,
        };
        self.events.push(id);
        Ok(())
    }

    /// Marks a download completed (idempotent-safe: only from non-terminal).
    pub fn complete(&mut self, id: DownloadId, now_ms: i64) -> Result<(), SolError> {
        let task = self.task_mut(id)?;
        if task.state.is_terminal() {
            return Err(SolError::Invalid(format!("download {id} already {:?}", task.state)));
        }
        if let Some(total) = task.progress.total_bytes {
            task.progress.received_bytes = total;
        }
        task.state = DownloadState::Completed;
        task.finished_at_ms = Some(now_ms);
        self.events.push(id);
        Ok(())
    }

    /// Marks a download failed.
    pub fn fail(&mut self, id: DownloadId, now_ms: i64) -> Result<(), SolError> {
        let task = self.task_mut(id)?;
        if task.state.is_terminal() {
            return Err(SolError::Invalid(format!("download {id} already {:?}", task.state)));
        }
        task.state = DownloadState::Failed;
        task.finished_at_ms = Some(now_ms);
        self.events.push(id);
        Ok(())
    }

    /// Marks a download cancelled.
    pub fn cancel(&mut self, id: DownloadId, now_ms: i64) -> Result<(), SolError> {
        let task = self.task_mut(id)?;
        if task.state.is_terminal() {
            return Err(SolError::Invalid(format!("download {id} already {:?}", task.state)));
        }
        task.state = DownloadState::Cancelled;
        task.finished_at_ms = Some(now_ms);
        self.events.push(id);
        Ok(())
    }

    /// Marks a download as dangerous (kept pending user confirmation).
    pub fn set_dangerous(&mut self, id: DownloadId, dangerous: bool) -> Result<(), SolError> {
        let task = self.task_mut(id)?;
        task.dangerous = dangerous;
        self.events.push(id);
        Ok(())
    }

    /// One task by id.
    pub fn get(&self, id: DownloadId) -> Option<&DownloadTask> {
        self.tasks.get(&id)
    }

    /// All tasks ordered by id (creation order).
    pub fn list(&self) -> Vec<DownloadTask> {
        self.tasks.values().cloned().collect()
    }

    /// Takes the ids touched since the last drain (for the event stream).
    pub fn drain_events(&mut self) -> Vec<DownloadId> {
        std::mem::take(&mut self.events)
    }

    fn task_mut(&mut self, id: DownloadId) -> Result<&mut DownloadTask, SolError> {
        self.tasks
            .get_mut(&id)
            .ok_or_else(|| SolError::NotFound(format!("download {id}")))
    }
}

impl Default for DownloadModel {
    fn default() -> Self {
        Self::new()
    }
}

/// Picks a collision-free file name: `report.pdf` → `report (2).pdf`.
///
/// `taken` holds the names already used in the target directory
/// (case-insensitive comparison, matching Windows behaviour).
pub fn unique_filename(filename: &str, taken: &[String]) -> String {
    let lower: Vec<String> = taken.iter().map(|n| n.to_lowercase()).collect();
    if !lower.contains(&filename.to_lowercase()) {
        return filename.to_string();
    }
    let (stem, ext) = split_name(filename);
    for n in 2..10_000u32 {
        let candidate = if ext.is_empty() {
            format!("{stem} ({n})")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        if !lower.contains(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    filename.to_string()
}

/// Splits `archive.tar.gz` into (`archive.tar`, `gz`); extensionless → (name, "").
fn split_name(filename: &str) -> (&str, &str) {
    match filename.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && !ext.contains('/') => (stem, ext),
        _ => (filename, ""),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn state_machine_guards() {
        let mut model = DownloadModel::new();
        let id = model.begin("guid-1", "https://a.test/file.bin", "file.bin", "C:/dl/file.bin", 100);
        model.progress(id, 512, Some(1024)).unwrap();
        assert_eq!(model.get(id).unwrap().state, DownloadState::InProgress);
        model.complete(id, 200).unwrap();
        assert!(model.progress(id, 1, None).is_err(), "terminal state rejects progress");
        assert!(model.cancel(id, 300).is_err());
        assert_eq!(model.get(id).unwrap().progress.received_bytes, 1024);
    }

    #[test]
    fn fail_cancel_and_dangerous() {
        let mut model = DownloadModel::new();
        let a = model.begin("g-a", "https://a.test", "a.bin", "C:/dl/a.bin", 1);
        let b = model.begin("g-b", "https://b.test", "b.bin", "C:/dl/b.bin", 2);
        model.fail(a, 3).unwrap();
        model.cancel(b, 4).unwrap();
        assert_eq!(model.get(a).unwrap().state, DownloadState::Failed);
        assert_eq!(model.get(b).unwrap().state, DownloadState::Cancelled);
        model.set_dangerous(a, true).unwrap();
        assert!(model.get(a).unwrap().dangerous);
        assert_eq!(model.list().len(), 2);
    }

    #[test]
    fn unique_filename_follows_browser_convention() {
        let taken = vec!["report.pdf".to_string(), "report (2).pdf".to_string()];
        assert_eq!(unique_filename("notes.txt", &taken), "notes.txt");
        assert_eq!(unique_filename("report.pdf", &taken), "report (3).pdf");
        assert_eq!(unique_filename("Makefile", &["Makefile".to_string()]), "Makefile (2)");
        assert_eq!(unique_filename("archive.tar.gz", &["archive.tar.gz".to_string()]), "archive.tar (2).gz");
        assert_eq!(unique_filename("REPORT.PDF", &taken), "REPORT (3).PDF");
    }

    #[test]
    fn engine_state_parsing() {
        assert_eq!(DownloadState::from_engine("inProgress"), Some(DownloadState::InProgress));
        assert_eq!(DownloadState::from_engine("canceled"), Some(DownloadState::Cancelled));
        assert_eq!(DownloadState::from_engine("nope"), None);
        assert_eq!(DownloadState::Completed.to_engine(), Some("completed"));
    }
}
