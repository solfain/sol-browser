//! Single-instance lock for the SOL application.
//!
//! Portable core: an atomically created lock file holding the owning PID.
//! The M2 Win32 layer upgrades this to a named mutex (`CreateMutexW`); the
//! file form also gives diagnostics ("who is running?") for free.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use sol_core::error::SolError;

/// Holds the single-instance lock until dropped.
pub struct SingleInstanceLock {
    path: PathBuf,
    _file: File,
}

impl SingleInstanceLock {
    /// Acquires the lock at `path`.
    ///
    /// Fails with [`SolError::Conflict`] when another instance already holds
    /// it; the message carries the recorded PID when available.
    pub fn acquire(path: impl Into<PathBuf>) -> Result<Self, SolError> {
        let path = path.into();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    let pid = fs::read_to_string(&path)
                        .ok()
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .map(|pid| format!(" (pid {pid})"))
                        .unwrap_or_default();
                    SolError::Conflict(format!(
                        "another SOL instance holds {}{pid}",
                        path.display()
                    ))
                } else {
                    SolError::Storage(format!("cannot create {}: {e}", path.display()))
                }
            })?;
        write!(file, "{}", std::process::id())
            .map_err(|e| SolError::Storage(format!("cannot write lock file: {e}")))?;
        Ok(Self { path, _file: file })
    }

    /// Path of the lock file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SingleInstanceLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn temp_lock_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "sol-instance-test-{}-{tag}.lock",
            std::process::id()
        ))
    }

    #[test]
    fn acquires_and_releases() {
        let path = temp_lock_path("acquire");
        let _ = fs::remove_file(&path);
        {
            let lock = SingleInstanceLock::acquire(&path).unwrap();
            assert!(lock.path().exists());
            let second = SingleInstanceLock::acquire(&path);
            assert!(matches!(second, Err(SolError::Conflict(_))));
        }
        assert!(!path.exists(), "lock released on drop");
    }
}
