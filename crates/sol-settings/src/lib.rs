//! Typed application settings with change events.
//!
//! The schema covers the Comet-inspired surface (appearance, search, startup,
//! downloads, bookmarks bar, privacy placeholders). Engine-side preferences
//! (Chromium `Preferences`) are synchronized from this store at M2; here the
//! store is pure and JSON round-trippable for the `settings.*` IPC surface.

use serde::{Deserialize, Serialize};
use sol_core::error::SolError;

/// Theme selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    /// Follow the operating system.
    #[default]
    System,
    Light,
    Dark,
}

/// What a new window shows first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StartupMode {
    /// Open the SOL new-tab page.
    #[default]
    NewTab,
    /// Restore the previous session.
    RestoreSession,
    /// Open a fixed set of URLs.
    Custom,
}

/// Appearance settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Appearance {
    pub theme: ThemeMode,
}

/// Search settings (omnibox default engine).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Search {
    /// Template with `{query}` placeholder, e.g. `https://duckduckgo.com/?q={query}`.
    pub engine_url_template: String,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            engine_url_template: "https://duckduckgo.com/?q={query}".to_string(),
        }
    }
}

/// Startup behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Startup {
    pub mode: StartupMode,
}

/// Download behaviour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Downloads {
    /// Target directory; empty means the platform default.
    pub directory: String,
    pub ask_each_time: bool,
}

impl Default for Downloads {
    fn default() -> Self {
        Self {
            directory: String::new(),
            ask_each_time: true,
        }
    }
}

/// Bookmarks bar visibility.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct BookmarksBar {
    pub visible: bool,
}

/// Privacy toggles (placeholders until the content-filter phase).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Privacy {
    pub do_not_track: bool,
    pub block_trackers: bool,
}

/// The full settings document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Settings {
    pub appearance: Appearance,
    pub search: Search,
    pub startup: Startup,
    pub downloads: Downloads,
    pub bookmarks_bar: BookmarksBar,
    pub privacy: Privacy,
}

/// Identifies which setting changed (for the `settings.changed` event).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingKey {
    Theme,
    SearchEngine,
    StartupMode,
    DownloadsDir,
    AskEachTime,
    BookmarksBarVisible,
    DoNotTrack,
    BlockTrackers,
}

/// Settings document plus accumulated change events.
pub struct SettingsStore {
    settings: Settings,
    events: Vec<SettingKey>,
}

impl SettingsStore {
    /// A store with defaults.
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
            events: Vec::new(),
        }
    }

    /// A store from a previously serialized document.
    pub fn from_json(json: &str) -> Result<Self, SolError> {
        let settings: Settings =
            serde_json::from_str(json).map_err(|e| SolError::Invalid(e.to_string()))?;
        Ok(Self {
            settings,
            events: Vec::new(),
        })
    }

    /// Serializes the current document.
    pub fn to_json(&self) -> Result<String, SolError> {
        serde_json::to_string_pretty(&self.settings).map_err(|e| SolError::Storage(e.to_string()))
    }

    /// The current document.
    pub fn get(&self) -> &Settings {
        &self.settings
    }

    /// Sets the theme mode.
    pub fn set_theme(&mut self, mode: ThemeMode) {
        self.settings.appearance.theme = mode;
        self.events.push(SettingKey::Theme);
    }

    /// Sets the omnibox search engine template (must contain `{query}`).
    pub fn set_search_engine(&mut self, template: &str) -> Result<(), SolError> {
        if !template.contains("{query}") {
            return Err(SolError::Invalid(
                "search engine template must contain {query}".to_string(),
            ));
        }
        self.settings.search.engine_url_template = template.to_string();
        self.events.push(SettingKey::SearchEngine);
        Ok(())
    }

    /// Sets the startup mode.
    pub fn set_startup_mode(&mut self, mode: StartupMode) {
        self.settings.startup.mode = mode;
        self.events.push(SettingKey::StartupMode);
    }

    /// Sets the downloads directory (empty = platform default).
    pub fn set_downloads_dir(&mut self, dir: &str) {
        self.settings.downloads.directory = dir.to_string();
        self.events.push(SettingKey::DownloadsDir);
    }

    /// Sets "ask where to save each file".
    pub fn set_ask_each_time(&mut self, ask: bool) {
        self.settings.downloads.ask_each_time = ask;
        self.events.push(SettingKey::AskEachTime);
    }

    /// Sets bookmarks bar visibility.
    pub fn set_bookmarks_bar_visible(&mut self, visible: bool) {
        self.settings.bookmarks_bar.visible = visible;
        self.events.push(SettingKey::BookmarksBarVisible);
    }

    /// Sets the Do Not Track preference.
    pub fn set_do_not_track(&mut self, enabled: bool) {
        self.settings.privacy.do_not_track = enabled;
        self.events.push(SettingKey::DoNotTrack);
    }

    /// Sets the tracker-blocking placeholder preference.
    pub fn set_block_trackers(&mut self, enabled: bool) {
        self.settings.privacy.block_trackers = enabled;
        self.events.push(SettingKey::BlockTrackers);
    }

    /// Takes the change events since the last drain.
    pub fn drain_events(&mut self) -> Vec<SettingKey> {
        std::mem::take(&mut self.events)
    }
}

impl Default for SettingsStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sane() {
        let store = SettingsStore::new();
        assert_eq!(store.get().appearance.theme, ThemeMode::System);
        assert!(store.get().downloads.ask_each_time);
        assert!(store.get().search.engine_url_template.contains("{query}"));
    }

    #[test]
    fn setters_emit_events_and_round_trip() {
        let mut store = SettingsStore::new();
        store.set_theme(ThemeMode::Dark);
        store.set_search_engine("https://sol.search/?q={query}").unwrap();
        store.set_ask_each_time(false);
        assert!(store.set_search_engine("https://broken.example/").is_err());
        assert_eq!(store.drain_events().len(), 3);
        assert!(store.drain_events().is_empty());

        let json = store.to_json().unwrap();
        let restored = SettingsStore::from_json(&json).unwrap();
        assert_eq!(restored.get().appearance.theme, ThemeMode::Dark);
        assert_eq!(restored.get().search.engine_url_template, "https://sol.search/?q={query}");
        assert!(!restored.get().downloads.ask_each_time);
    }
}
