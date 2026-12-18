//! Toast notification payloads (Windows toast XML is rendered from these at M2).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sol_core::error::SolError;

/// One toast notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToastPayload {
    pub title: String,
    pub body: String,
    /// Activation arguments delivered back to the app on click.
    pub args: BTreeMap<String, String>,
}

impl ToastPayload {
    /// Builds a payload, rejecting empty titles.
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Result<Self, SolError> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(SolError::Invalid("toast title is empty".to_string()));
        }
        Ok(Self {
            title,
            body: body.into(),
            args: BTreeMap::new(),
        })
    }

    /// Adds an activation argument.
    pub fn with_arg(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.args.insert(key.into(), value.into());
        self
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_validates() {
        let toast = ToastPayload::new("Download complete", "report.pdf")
            .unwrap()
            .with_arg("open", "report.pdf");
        assert_eq!(toast.args.get("open").map(String::as_str), Some("report.pdf"));
        assert!(ToastPayload::new("  ", "body").is_err());
    }
}
