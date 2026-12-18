//! Typed CDP client over [`crate::ws::WsConnection`].
//!
//! Browser-level operations (targets, windows, profiles) plus flat-mode page
//! sessions (navigation, history, screenshots, input, viewport). Method names
//! follow the verified extended dialect where BrowserOS extends CDP
//! (`Browser.*`) and standard CDP for `Target.*` / `Page.*` / `Input.*` /
//! `Emulation.*` / `Network.*`.
//!
//! Page-domain verbs are called through [`CdpClient::page`] helpers rather
//! than the [`crate::commands::BrowserCommand`] enum, which stays the typed
//! surface for the extended browser/bookmark/history dialect (codegen at M2
//! will consolidate both).

use std::time::Duration;

use serde_json::{json, Value};
use sol_core::error::SolError;

use crate::ws::WsConnection;

/// A page target with its flat-mode session handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageSession {
    pub target_id: String,
    pub session_id: String,
}

/// CDP client bound to one engine instance.
pub struct CdpClient {
    conn: WsConnection,
}

impl CdpClient {
    /// Wraps a live browser-level WebSocket connection.
    pub fn new(conn: WsConnection) -> Self {
        Self { conn }
    }

    /// Discovers the browser WebSocket endpoint from an engine's
    /// `--remote-debugging-port` (GET `http://127.0.0.1:<port>/json/version`).
    ///
    /// The engine's DevTools HTTP server answers with a complete body but does
    /// not reliably close the connection (even with `Connection: close`), so
    /// the response is read incrementally until the JSON parses, with a hard
    /// deadline. Chunked framing is tolerated.
    pub async fn discover_ws_endpoint(port: u16) -> Result<String, SolError> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(|e| SolError::Engine(format!("engine port {port} not reachable: {e}")))?;
        stream
            .write_all(
                format!("GET /json/version HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .map_err(|e| SolError::Engine(e.to_string()))?;

        let mut raw: Vec<u8> = Vec::new();
        let mut buf = [0u8; 4096];
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut parsed: Option<Value> = None;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, stream.read(&mut buf)).await {
                Ok(Ok(0)) => break,
                Ok(Ok(n)) => {
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(value) = parse_ws_endpoint_body(&raw) {
                        parsed = Some(value);
                        break;
                    }
                }
                Ok(Err(error)) => {
                    return Err(SolError::Engine(format!("read /json/version: {error}")));
                }
                Err(_) => break,
            }
        }
        let value = parsed
            .or_else(|| parse_ws_endpoint_body(&raw))
            .ok_or_else(|| {
                SolError::Engine(format!(
                    "engine /json/version had no parseable JSON body ({} bytes read)",
                    raw.len()
                ))
            })?;
        value
            .get("webSocketDebuggerUrl")
            .and_then(Value::as_str)
            .map(|s| s.to_string())
            .ok_or_else(|| SolError::Engine("engine did not report a webSocketDebuggerUrl".to_string()))
    }

    /// Waits for the engine's debug port to answer, then connects.
    pub async fn connect_with_retry(port: u16, attempts: u32) -> Result<Self, SolError> {
        let mut last = String::new();
        for _ in 0..attempts.max(1) {
            match Self::discover_ws_endpoint(port).await {
                Ok(endpoint) => {
                    let conn = WsConnection::connect(&endpoint).await?;
                    return Ok(Self::new(conn));
                }
                Err(error) => {
                    last = error.to_string();
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
        }
        Err(SolError::Engine(format!(
            "could not reach engine CDP on port {port}: {last}"
        )))
    }

    /// Raw method call (browser level or with a flat session).
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, SolError> {
        self.conn.request(method, params, session).await
    }

    /// Receives the next engine event (waits up to `wait`).
    pub async fn next_event(&mut self, wait: Duration) -> Option<crate::msg::CdpEvent> {
        self.conn.next_event(wait).await
    }

    // ------------------------------------------------------------------
    // Targets & sessions
    // ------------------------------------------------------------------

    /// Lists current targets (`Target.getTargets`).
    pub async fn list_targets(&self) -> Result<Vec<Value>, SolError> {
        let result = self.call("Target.getTargets", json!({}), None).await?;
        Ok(result
            .get("targetInfos")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// Creates a page target and returns its id.
    pub async fn create_page(&self, url: &str) -> Result<String, SolError> {
        let result = self
            .call("Target.createTarget", json!({ "url": url }), None)
            .await?;
        result
            .get("targetId")
            .and_then(Value::as_str)
            .map(|s| s.to_string())
            .ok_or_else(|| SolError::Engine("createTarget returned no targetId".to_string()))
    }

    /// Attaches to a target in flat mode and returns the session handle.
    pub async fn attach(&self, target_id: &str) -> Result<PageSession, SolError> {
        let result = self
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target_id, "flatten": true }),
                None,
            )
            .await?;
        let session_id = result
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| SolError::Engine("attachToTarget returned no sessionId".to_string()))?
            .to_string();
        Ok(PageSession {
            target_id: target_id.to_string(),
            session_id,
        })
    }

    /// Closes a target.
    pub async fn close_target(&self, target_id: &str) -> Result<(), SolError> {
        self.call("Target.closeTarget", json!({ "targetId": target_id }), None)
            .await?;
        Ok(())
    }

    /// Brings a target to the front.
    pub async fn activate_target(&self, target_id: &str) -> Result<(), SolError> {
        self.call(
            "Target.activateTarget",
            json!({ "targetId": target_id }),
            None,
        )
        .await?;
        Ok(())
    }

    /// Enables page and network domains on a session (nav + load events).
    pub async fn enable_page(&self, session: &PageSession) -> Result<(), SolError> {
        self.call("Page.enable", json!({}), Some(&session.session_id))
            .await?;
        self.call("Network.enable", json!({}), Some(&session.session_id))
            .await?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Navigation
    // ------------------------------------------------------------------

    /// Navigates a session to `url`.
    ///
    /// Standard CDP reports navigation failures in `errorText` with an RPC
    /// success; this helper turns those into errors so callers never mistake
    /// a failed load for a successful one.
    pub async fn navigate(&self, session: &PageSession, url: &str) -> Result<Value, SolError> {
        let result = self
            .call(
                "Page.navigate",
                json!({ "url": url }),
                Some(&session.session_id),
            )
            .await?;
        if let Some(text) = result.get("errorText").and_then(Value::as_str) {
            if !text.is_empty() {
                return Err(SolError::Engine(format!("navigate to {url} failed: {text}")));
            }
        }
        Ok(result)
    }

    /// The session's navigation history (`Page.getNavigationHistory`).
    pub async fn navigation_history(&self, session: &PageSession) -> Result<Value, SolError> {
        self.call("Page.getNavigationHistory", json!({}), Some(&session.session_id))
            .await
    }

    /// Navigates to a history entry (`Page.navigateToHistoryEntry`).
    pub async fn navigate_to_history_entry(
        &self,
        session: &PageSession,
        entry_id: i64,
    ) -> Result<(), SolError> {
        self.call(
            "Page.navigateToHistoryEntry",
            json!({ "entryId": entry_id }),
            Some(&session.session_id),
        )
        .await?;
        Ok(())
    }

    /// Reloads the session's current page.
    pub async fn reload(&self, session: &PageSession) -> Result<(), SolError> {
        self.call("Page.reload", json!({}), Some(&session.session_id))
            .await?;
        Ok(())
    }

    /// Stops loading the session's current page.
    pub async fn stop_loading(&self, session: &PageSession) -> Result<(), SolError> {
        self.call("Page.stopLoading", json!({}), Some(&session.session_id))
            .await?;
        Ok(())
    }

    /// Reads the live document title (used by integration tests and state sync).
    pub async fn page_title(&self, session: &PageSession) -> Result<String, SolError> {
        let result = self
            .call(
                "Runtime.evaluate",
                json!({ "expression": "document.title", "returnByValue": true }),
                Some(&session.session_id),
            )
            .await?;
        Ok(result
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string())
    }

    /// Reads the live document URL.
    pub async fn page_url(&self, session: &PageSession) -> Result<String, SolError> {
        let result = self
            .call(
                "Runtime.evaluate",
                json!({ "expression": "location.href", "returnByValue": true }),
                Some(&session.session_id),
            )
            .await?;
        Ok(result
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string())
    }

    // ------------------------------------------------------------------
    // Rendering, viewport, input
    // ------------------------------------------------------------------

    /// Captures the session's viewport as JPEG bytes.
    pub async fn capture_screenshot(&self, session: &PageSession) -> Result<Vec<u8>, SolError> {
        let result = self
            .call(
                "Page.captureScreenshot",
                json!({ "format": "jpeg", "quality": 60, "fromSurface": true }),
                Some(&session.session_id),
            )
            .await?;
        let data = result
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| SolError::Engine("captureScreenshot returned no data".to_string()))?;
        base64_decode(data).ok_or_else(|| SolError::Engine("bad base64 in screenshot".to_string()))
    }

    /// Sets the session viewport (window-resize semantics for the content area).
    pub async fn set_viewport(
        &self,
        session: &PageSession,
        width: u32,
        height: u32,
    ) -> Result<(), SolError> {
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": width,
                "height": height,
                "deviceScaleFactor": 1,
                "mobile": false
            }),
            Some(&session.session_id),
        )
        .await?;
        Ok(())
    }

    /// Dispatches a mouse press/release/click at viewport coordinates.
    pub async fn dispatch_mouse(
        &self,
        session: &PageSession,
        event_type: &str,
        x: f64,
        y: f64,
        button: &str,
        buttons: i64,
        click_count: i64,
    ) -> Result<(), SolError> {
        self.call(
            "Input.dispatchMouseEvent",
            json!({
                "type": event_type,
                "x": x,
                "y": y,
                "button": button,
                "buttons": buttons,
                "clickCount": click_count
            }),
            Some(&session.session_id),
        )
        .await?;
        Ok(())
    }

    /// Dispatches a wheel event (scrolling).
    pub async fn dispatch_wheel(
        &self,
        session: &PageSession,
        x: f64,
        y: f64,
        delta_x: f64,
        delta_y: f64,
    ) -> Result<(), SolError> {
        self.call(
            "Input.dispatchMouseEvent",
            json!({
                "type": "mouseWheel",
                "x": x,
                "y": y,
                "deltaX": delta_x,
                "deltaY": delta_y,
                "button": "none",
                "buttons": 0
            }),
            Some(&session.session_id),
        )
        .await?;
        Ok(())
    }

    /// Dispatches a key event to the page.
    pub async fn dispatch_key(
        &self,
        session: &PageSession,
        event_type: &str,
        key: &str,
        code: &str,
        text: &str,
    ) -> Result<(), SolError> {
        let mut params = json!({
            "type": event_type,
            "key": key,
            "code": code,
        });
        if !text.is_empty() {
            params["text"] = json!(text);
            params["unmodifiedText"] = json!(text);
        }
        self.call("Input.dispatchKeyEvent", params, Some(&session.session_id))
            .await?;
        Ok(())
    }

    /// Closes the underlying connection.
    pub fn close(self) {
        self.conn.close();
    }
}

/// Extracts the first JSON object from an HTTP response buffer (headers
/// stripped, chunked framing tolerated, trailing bytes ignored).
fn parse_ws_endpoint_body(raw: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(raw).ok()?;
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .unwrap_or(text);
    let body = decode_chunked(body);
    let at = body.find('{')?;
    let mut stream = serde_json::Deserializer::from_str(&body[at..]).into_iter::<Value>();
    stream.next().and_then(Result::ok)
}

/// Strips HTTP/1.1 chunked transfer framing if present (the DevTools HTTP
/// server may respond chunked); passes other bodies through unchanged.
fn decode_chunked(body: &str) -> String {
    let trimmed = body.trim_start();
    let is_chunked = trimmed
        .split_once("\r\n")
        .map(|(first, _)| !first.is_empty() && first.chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or(false);
    if !is_chunked {
        return body.to_string();
    }
    let mut out = String::new();
    let mut rest = trimmed;
    loop {
        let Some((size_line, tail)) = rest.split_once("\r\n") else {
            break;
        };
        let Ok(size) = usize::from_str_radix(size_line.trim(), 16) else {
            break;
        };
        if size == 0 {
            break;
        }
        let take = size.min(tail.len());
        out.push_str(&tail[..take]);
        rest = tail[take..].trim_start_matches("\r\n");
    }
    out
}

/// Minimal base64 decoder (standard alphabet, with padding) — avoids a dep.
fn base64_decode(input: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some(u32::from(c - b'A')),
            b'a'..=b'z' => Some(u32::from(c - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(c - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for &c in input.as_bytes() {
        if c == b'=' || c == b'\n' || c == b'\r' {
            continue;
        }
        let v = val(c)?;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trip_smoke() {
        // "hello" = aGVsbG8=
        assert_eq!(base64_decode("aGVsbG8="), Some(b"hello".to_vec()));
        assert_eq!(base64_decode("aGVsbG8h"), Some(b"hello!".to_vec()));
        assert!(base64_decode("!!").is_none());
    }

    #[test]
    fn decode_chunked_handles_framing() {
        let framed = "1a\r\n{\"webSocketDebuggerUrl\":x}\r\n0\r\n\r\n";
        assert_eq!(decode_chunked(framed), "{\"webSocketDebuggerUrl\":x}");
        assert_eq!(decode_chunked("{\"a\":1}"), "{\"a\":1}");
    }

    #[test]
    fn parse_ws_endpoint_body_reads_json_past_headers() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 449\r\nContent-Type: application/json\r\n\r\n{\n   \"Browser\": \"HeadlessChrome/158\",\n   \"webSocketDebuggerUrl\": \"ws://127.0.0.1:9337/devtools/browser/abc\"\n}";
        let value = parse_ws_endpoint_body(raw).expect("parses");
        assert_eq!(
            value.get("webSocketDebuggerUrl").and_then(Value::as_str),
            Some("ws://127.0.0.1:9337/devtools/browser/abc")
        );
    }
}
