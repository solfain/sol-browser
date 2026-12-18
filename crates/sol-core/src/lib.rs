//! `sol-core` — shared vocabulary for the SOL application layer.
//!
//! Every cross-module identifier and state snapshot lives here so the domain
//! crates (`sol-tabs`, `sol-nav`, …) and the edge crates (`sol-chromium`,
//! `sol-ipc`, `sol-app`) speak one language. The shapes are ported from the
//! verified BrowserOS `packages/browser-core` model (`PageInfo`, `TabGroup`,
//! `WindowInfo`, profile semantics) and from the engine's extended CDP dialect
//! so the Rust layer stays wire-compatible with the Chromium integration.
//!
//! This crate is layer 0: it must not depend on any other SOL crate and holds
//! no I/O.

pub mod download_types;
pub mod error;
pub mod ids;
pub mod nav_types;
pub mod snapshots;
