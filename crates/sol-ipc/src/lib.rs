//! `sol-ipc` — local API edge for `sol` and its UIs.
//!
//! JSON-RPC 2.0 over HTTP with bearer-token auth, a WebSocket event stream,
//! live page frames and input forwarding, plus the embedded SOL window shell.
//!
//! Layers:
//!
//! * [`state`] — the app-wide store holder passed to handlers;
//! * [`engine`] — engine command channel (UI requests → browser service);
//! * [`rpc`] — method dispatch and request/response envelopes;
//! * [`server`] — the axum router (shell UI, rpc, events, frames, input);
//! * [`static_files`] — the embedded SOL window shell;
//! * [`endpoint`] — token lifecycle and server metadata.

pub mod endpoint;
pub mod engine;
pub mod rpc;
pub mod server;
pub mod static_files;
pub mod state;

pub use endpoint::{remove_endpoint_file, write_endpoint_file};
pub use rpc::{capture_session, parse_body, run_method, RpcError};
pub use server::{build_router, RpcExchange, RpcRequest, RpcResponse};
pub use state::{lock, AppState};
