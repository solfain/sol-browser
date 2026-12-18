//! `sol-win` — native Windows shell integration.
//!
//! Split in two layers so the workspace builds and tests on every platform:
//!
//! * **portable core** (this crate): real logic for single-instance locking,
//!   AppUserModelID derivation, taskbar progress state, toast payloads, jump
//!   lists, window theme flags and DPI math.
//! * **Win32 FFI layer** (M2, `windows` crate, version pinned under CI):
//!   `CreateMutexW`/`SetWindowTheme`, `DwmSetWindowAttribute`
//!   (dark titlebar), ITaskbarList3 progress, toast activation, jump-list COM,
//!   per-monitor DPI awareness. The seams below are exactly where those calls
//!   plug in — see `docs/architecture/RUST_WORKSPACE_DESIGN.md` §3.12.

pub mod aumid;
pub mod dpi;
pub mod instance;
pub mod jumplist;
pub mod taskbar;
pub mod theme;
pub mod toast;
