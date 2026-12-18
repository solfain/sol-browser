//! Endpoint discovery file (`<profile>/sol-ipc.json`).
//!
//! Written at startup with the bound port and per-run token so other
//! processes (the chrome bridge, dev tools, future MCP adapter) can find and
//! authenticate against the API — the same hand-off pattern BrowserOS uses
//! with its sidecar JSON config.

use std::fs;
use std::path::Path;

use serde_json::json;
use sol_core::error::SolError;

/// Writes the endpoint file atomically-enough for local discovery.
pub fn write_endpoint_file(path: &Path, port: u16, token: &str) -> Result<(), SolError> {
    let payload = json!({
        "ipc_port": port,
        "token": token,
        "pid": std::process::id(),
    });
    let text = serde_json::to_string_pretty(&payload)
        .map_err(|e| SolError::Storage(e.to_string()))?;
    fs::write(path, text).map_err(|e| {
        SolError::Storage(format!("cannot write endpoint file {}: {e}", path.display()))
    })
}

/// Removes the endpoint file (best-effort at shutdown).
pub fn remove_endpoint_file(path: &Path) {
    let _ = fs::remove_file(path);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_removes() {
        let path = std::env::temp_dir().join(format!("sol-ipc-endpoint-test-{}.json", std::process::id()));
        let _ = fs::remove_file(&path);
        write_endpoint_file(&path, 9300, "secret").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"ipc_port\": 9300"));
        assert!(text.contains("secret"));
        remove_endpoint_file(&path);
        assert!(!path.exists());
    }
}
