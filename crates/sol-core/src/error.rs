//! Error taxonomy shared by every SOL crate.
//!
//! One enum keeps failures comparable across module boundaries and maps
//! cleanly onto JSON-RPC error codes in `sol-ipc`.

use thiserror::Error;

/// Errors produced by SOL application-layer modules.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SolError {
    /// A referenced entity does not exist.
    #[error("{0} not found")]
    NotFound(String),
    /// The operation conflicts with current state (e.g. single instance).
    #[error("conflict: {0}")]
    Conflict(String),
    /// Caller supplied invalid input or an illegal state transition.
    #[error("invalid input: {0}")]
    Invalid(String),
    /// The Chromium engine channel failed.
    #[error("engine error: {0}")]
    Engine(String),
    /// Persistence failed.
    #[error("storage error: {0}")]
    Storage(String),
    /// The local IPC layer failed.
    #[error("ipc error: {0}")]
    Ipc(String),
}
