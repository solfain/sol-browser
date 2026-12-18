//! Embedded shell UI assets (compiled into `sol`).
//!
//! The original SOL window shell: tab strip, address/search bar, toolbar,
//! menus, new-tab page and light/dark themes. Served at `/`, `/styles.css`
//! and `/app.js` by the IPC server so the preview host can render the real
//! browser window.

/// `index.html` — the shell document.
pub const INDEX_HTML: &str = include_str!("../../../ui/shell/index.html");

/// `styles.css` — the SOL design system.
pub const STYLES_CSS: &str = include_str!("../../../ui/shell/styles.css");

/// `app.js` — the shell controller.
pub const APP_JS: &str = include_str!("../../../ui/shell/app.js");
