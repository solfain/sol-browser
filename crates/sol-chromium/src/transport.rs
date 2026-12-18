//! Transport abstraction between the application layer and the engine.
//!
//! M1 provides the trait plus an in-memory scripted implementation so every
//! consumer can be tested without a live engine. M2 adds a real WebSocket
//! client (`tokio-tungstenite` over loopback) implementing the same trait.

use std::collections::VecDeque;

use sol_core::error::SolError;

use crate::msg::{CdpEvent, CdpRequest, CdpResponse};

/// A request/response + event channel to one engine instance.
pub trait EngineTransport {
    /// Sends a request and returns the engine's response.
    fn request(&mut self, request: CdpRequest) -> Result<CdpResponse, SolError>;
    /// Polls for the next unsolicited event (non-blocking).
    fn poll_event(&mut self) -> Result<Option<CdpEvent>, SolError>;
    /// Human-readable endpoint description for logs.
    fn endpoint(&self) -> String;
}

/// Scripted transport for tests and early wiring: each `request` consumes a
/// queued canned response; unexpected requests fail loudly.
pub struct InMemoryTransport {
    responses: VecDeque<CdpResponse>,
    events: VecDeque<CdpEvent>,
    endpoint: String,
}

impl InMemoryTransport {
    /// An empty scripted transport.
    pub fn new() -> Self {
        Self {
            responses: VecDeque::new(),
            events: VecDeque::new(),
            endpoint: "memory://engine".to_string(),
        }
    }

    /// Queues the next canned response (FIFO).
    pub fn push_response(&mut self, response: CdpResponse) {
        self.responses.push_back(response);
    }

    /// Queues an event to be returned by `poll_event`.
    pub fn push_event(&mut self, event: CdpEvent) {
        self.events.push_back(event);
    }
}

impl Default for InMemoryTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineTransport for InMemoryTransport {
    fn request(&mut self, request: CdpRequest) -> Result<CdpResponse, SolError> {
        self.responses.pop_front().ok_or_else(|| {
            SolError::Engine(format!(
                "unexpected engine request {} ({}); no canned response queued",
                request.id, request.method
            ))
        })
    }

    fn poll_event(&mut self) -> Result<Option<CdpEvent>, SolError> {
        Ok(self.events.pop_front())
    }

    fn endpoint(&self) -> String {
        self.endpoint.clone()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::commands::BrowserCommand;
    use serde_json::json;

    #[test]
    fn scripted_transport_answers_queued_responses() {
        let mut transport = InMemoryTransport::new();
        transport.push_response(CdpResponse {
            id: 1,
            result: json!({ "tabs": [] }),
            error: None,
        });
        let response = transport
            .request(BrowserCommand::GetTabs.to_request(1))
            .unwrap();
        assert_eq!(response.result["tabs"], json!([]));
        assert!(
            transport.request(BrowserCommand::GetTabs.to_request(2)).is_err(),
            "unscripted requests fail loudly"
        );
    }

    #[test]
    fn scripted_transport_delivers_events_in_order() {
        let mut transport = InMemoryTransport::new();
        assert!(transport.poll_event().unwrap().is_none());
        transport.push_event(CdpEvent {
            method: "Page.loadEventFired".to_string(),
            params: json!({}),
            session_id: None,
        });
        let event = transport.poll_event().unwrap().unwrap();
        assert_eq!(event.method, "Page.loadEventFired");
        assert_eq!(transport.endpoint(), "memory://engine");
    }
}
