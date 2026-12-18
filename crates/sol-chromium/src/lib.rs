//! `sol-chromium` — the channel between the SOL application layer and the
//! preserved Chromium engine.
//!
//! The engine is driven over the **extended CDP dialect** that BrowserOS's
//! patched Chromium already exposes (verified: custom `Browser` tab/window/
//! profile verbs plus `Bookmarks` and `History` domains — see
//! `docs/architecture/CHROMIUM_INTEGRATION.md`). This crate provides:
//!
//! * [`msg`] — JSON-RPC message types of the CDP wire format;
//! * [`commands`] — a typed command surface with the verified method names;
//! * [`events`] — engine event decoding (downloads, navigation);
//! * [`transport`] — a transport trait with an in-memory implementation for
//!   tests;
//! * [`ws`] / [`client`] — the **production** WebSocket CDP channel and typed
//!   client (targets, page sessions, navigation, screenshots, input);
//! * [`supervisor`] — engine process specification and supervision states.
//!
//! No domain logic lives here: `sol-app` translates between these verbs and
//! the pure model crates.

pub mod client;
pub mod commands;
pub mod events;
pub mod msg;
pub mod supervisor;
pub mod transport;
pub mod ws;
