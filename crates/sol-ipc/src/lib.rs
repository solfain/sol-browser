//! `sol-ipc` — the local API surface of the SOL application layer.
//!
//! The UI (and later the chrome bridge and future AI slot) talk to this crate
//! only: JSON-RPC 2.0 over `POST /rpc`, a WebSocket event stream at
//! `GET /events`, and a plain `GET /health`. Authentication is a per-run
//! bearer token written together with the bound port into
//! `<profile>/sol-ipc.json` (the BrowserOS sidecar-JSON hand-off pattern).
//!
//! The stores in [`state::AppState`] are the single source of truth; handlers
//! never talk to the engine directly (`sol-app` reconciles engine state).

pub mod endpoint;
pub mod rpc;
pub mod server;
pub mod state;

pub use endpoint::{remove_endpoint_file, write_endpoint_file};
pub use rpc::{handle_body, JsonRpcError, JsonRpcRequest, JsonRpcResponse};
pub use server::router;
pub use state::AppState;
