//! CDP wire messages: JSON-RPC 2.0 shapes used by the DevTools protocol.

use serde::{Deserialize, Serialize};

/// A request sent to the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CdpRequest {
    pub id: u64,
    /// `Domain.method`, e.g. `Browser.createTab`.
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
    /// Flat session handle for page-targeted commands.
    #[serde(default, rename = "sessionId", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

/// A response returned by the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CdpResponse {
    pub id: u64,
    #[serde(default)]
    pub result: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<CdpError>,
}

/// An error payload inside a failed response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CdpError {
    pub code: i64,
    pub message: String,
}

/// An unsolicited event from the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CdpEvent {
    /// `Domain.event`, e.g. `Browser.downloadProgress`.
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
    #[serde(default, rename = "sessionId", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}
