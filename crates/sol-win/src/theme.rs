//! Window theme state and the DWM dark-titlebar flag value.

use serde::{Deserialize, Serialize};

/// Window chrome theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WindowTheme {
    #[default]
    Light,
    Dark,
}

/// Value passed to `DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)`
/// for the requested theme. The M2 FFI layer applies it; keeping the mapping
/// here makes it testable and platform-independent.
pub fn dwm_dark_titlebar_value(theme: WindowTheme) -> i32 {
    match theme {
        WindowTheme::Dark => 1,
        WindowTheme::Light => 0,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn maps_theme_to_dwm_flag() {
        assert_eq!(dwm_dark_titlebar_value(WindowTheme::Dark), 1);
        assert_eq!(dwm_dark_titlebar_value(WindowTheme::Light), 0);
    }
}
