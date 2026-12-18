//! Composed application state shared by the IPC handlers.

use std::sync::{Mutex, MutexGuard};

use sol_bookmarks::BookmarkStore;
use sol_downloads::DownloadModel;
use sol_history::HistoryStore;
use sol_nav::NavigationBook;
use sol_profiles::ProfileManager;
use sol_settings::SettingsStore;
use sol_state::{RecentlyClosed, SessionStore};
use sol_tabs::TabModel;
use sol_window::WindowModel;

/// All application stores plus run metadata.
///
/// Domain ops are fast and synchronous, so a std mutex per store is enough;
/// handlers never hold a lock across an await point.
pub struct AppState {
    pub tabs: Mutex<TabModel>,
    pub windows: Mutex<WindowModel>,
    pub nav: Mutex<NavigationBook>,
    pub bookmarks: Mutex<BookmarkStore>,
    pub history: Mutex<HistoryStore>,
    pub downloads: Mutex<DownloadModel>,
    pub settings: Mutex<SettingsStore>,
    pub profiles: Mutex<ProfileManager>,
    pub session: Mutex<SessionStore>,
    pub recently_closed: Mutex<RecentlyClosed>,
    /// Human-readable engine status ("not configured", "running (pid N)", …).
    pub engine_status: Mutex<String>,
    /// Per-run bearer token required on `/rpc` and `/events`.
    pub token: String,
    pub started_at: chrono::DateTime<chrono::Utc>,
}

impl AppState {
    /// Builds the state with default stores and a fresh profile manager rooted
    /// at `profile_root`.
    pub fn new(profile_root: impl Into<std::path::PathBuf>, token: String) -> Self {
        Self {
            tabs: Mutex::new(TabModel::new()),
            windows: Mutex::new(WindowModel::new()),
            nav: Mutex::new(NavigationBook::new()),
            bookmarks: Mutex::new(BookmarkStore::new()),
            history: Mutex::new(HistoryStore::new(10_000)),
            downloads: Mutex::new(DownloadModel::new()),
            settings: Mutex::new(SettingsStore::new()),
            profiles: Mutex::new(ProfileManager::new(profile_root)),
            session: Mutex::new(SessionStore::new()),
            recently_closed: Mutex::new(RecentlyClosed::default()),
            engine_status: Mutex::new("not configured".to_string()),
            token,
            started_at: chrono::Utc::now(),
        }
    }
}

/// Locks a store, treating poisoning as recoverable (the models are plain
/// data; a panicked handler must not take the whole API down).
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
