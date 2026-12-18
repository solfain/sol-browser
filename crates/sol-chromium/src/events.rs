//! Engine event decoding.
//!
//! Covers the events the application layer reacts to, with verified names and
//! parameter shapes from the audited protocol snapshot:
//!
//! * `Browser.downloadWillBegin` `{frameId, guid, url, suggestedFilename}`
//! * `Browser.downloadProgress` `{guid, totalBytes, receivedBytes, state, filePath}`
//! * `Page.downloadWillBegin` / `Page.downloadProgress` (same, no `filePath`)
//! * `Page.loadEventFired` `{timestamp}`
//! * `Page.frameNavigated` `{frame, type}` (reads `frame.url` when present)

use serde::{Deserialize, Serialize};
use sol_core::download_types::DownloadState;

use crate::msg::CdpEvent;

/// Decoded engine events relevant to the application layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineEvent {
    /// A download started (`downloadWillBegin`).
    DownloadWillBegin {
        guid: String,
        url: String,
        suggested_filename: String,
    },
    /// Download byte progress (`downloadProgress`).
    DownloadProgress {
        guid: String,
        received_bytes: u64,
        total_bytes: Option<u64>,
        state: DownloadState,
        file_path: Option<String>,
    },
    /// A page finished loading (`Page.loadEventFired`).
    LoadFinished {
        session_id: Option<String>,
    },
    /// A frame committed a navigation (`Page.frameNavigated`).
    FrameNavigated {
        session_id: Option<String>,
        url: String,
    },
    /// Any other engine event, kept opaque for logging/forwarding.
    Unknown {
        method: String,
    },
}

/// CDP writes numbers that may arrive as JSON floats (`123.0`); accept both.
fn number_as_u64(value: &serde_json::Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_f64().map(|f| f.max(0.0) as u64))
}

impl EngineEvent {
    /// Decodes a raw CDP event. Never fails: unknown methods map to
    /// [`EngineEvent::Unknown`].
    pub fn from_cdp(event: &CdpEvent) -> Self {
        let p = &event.params;
        match event.method.as_str() {
            "Browser.downloadWillBegin" | "Page.downloadWillBegin" => Self::DownloadWillBegin {
                guid: p["guid"].as_str().unwrap_or_default().to_string(),
                url: p["url"].as_str().unwrap_or_default().to_string(),
                suggested_filename: p["suggestedFilename"].as_str().unwrap_or_default().to_string(),
            },
            "Browser.downloadProgress" | "Page.downloadProgress" => {
                let state = p["state"]
                    .as_str()
                    .and_then(DownloadState::from_engine)
                    .unwrap_or(DownloadState::InProgress);
                Self::DownloadProgress {
                    guid: p["guid"].as_str().unwrap_or_default().to_string(),
                    received_bytes: number_as_u64(&p["receivedBytes"]).unwrap_or_default(),
                    total_bytes: number_as_u64(&p["totalBytes"]),
                    state,
                    file_path: p["filePath"].as_str().map(|s| s.to_string()),
                }
            }
            "Page.loadEventFired" => Self::LoadFinished {
                session_id: event.session_id.clone(),
            },
            "Page.frameNavigated" => Self::FrameNavigated {
                session_id: event.session_id.clone(),
                url: p["frame"]["url"].as_str().unwrap_or_default().to_string(),
            },
            other => Self::Unknown {
                method: other.to_string(),
            },
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(method: &str, params: serde_json::Value) -> CdpEvent {
        CdpEvent {
            method: method.to_string(),
            params,
            session_id: None,
        }
    }

    #[test]
    fn decodes_download_lifecycle() {
        let begin = EngineEvent::from_cdp(&event(
            "Browser.downloadWillBegin",
            json!({ "frameId": "F1", "guid": "G1", "url": "https://a.test/f.bin", "suggestedFilename": "f.bin" }),
        ));
        assert_eq!(
            begin,
            EngineEvent::DownloadWillBegin {
                guid: "G1".to_string(),
                url: "https://a.test/f.bin".to_string(),
                suggested_filename: "f.bin".to_string(),
            }
        );

        let progress = EngineEvent::from_cdp(&event(
            "Browser.downloadProgress",
            json!({ "guid": "G1", "totalBytes": 100.0, "receivedBytes": 50.0, "state": "inProgress", "filePath": "C:/dl/f.bin" }),
        ));
        match progress {
            EngineEvent::DownloadProgress {
                guid,
                received_bytes,
                total_bytes,
                state,
                file_path,
            } => {
                assert_eq!(guid, "G1");
                assert_eq!(received_bytes, 50);
                assert_eq!(total_bytes, Some(100));
                assert_eq!(state, DownloadState::InProgress);
                assert_eq!(file_path.as_deref(), Some("C:/dl/f.bin"));
            }
            other => panic!("unexpected decode: {other:?}"),
        }
    }

    #[test]
    fn decodes_navigation_events_and_unknown() {
        let load = EngineEvent::from_cdp(&event("Page.loadEventFired", json!({ "timestamp": 1.5 })));
        assert!(matches!(load, EngineEvent::LoadFinished { .. }));

        let navigated = EngineEvent::from_cdp(&event(
            "Page.frameNavigated",
            json!({ "frame": { "url": "https://a.test" }, "type": "Navigation" }),
        ));
        assert_eq!(
            navigated,
            EngineEvent::FrameNavigated {
                session_id: None,
                url: "https://a.test".to_string(),
            }
        );

        let unknown = EngineEvent::from_cdp(&event("Target.attachedToTarget", json!({})));
        assert!(matches!(unknown, EngineEvent::Unknown { method } if method == "Target.attachedToTarget"));
    }
}
