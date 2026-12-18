//! AppUserModelID derivation for taskbar/start-menu identity.

/// Derives the AppUserModelID string, e.g. `SOL.SolBrowser`.
///
/// Windows requires a non-empty, space-free identity; invalid characters are
/// stripped and the result falls back to `SOL.Browser`.
pub fn app_user_model_id(vendor: &str, product: &str) -> String {
    let sanitize = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric() || *c == '.' || *c == '_')
            .collect()
    };
    let id = format!("{}.{}", sanitize(vendor), sanitize(product));
    if id == "." || id.trim_matches('.').is_empty() {
        "SOL.Browser".to_string()
    } else {
        id
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn derives_clean_identity() {
        assert_eq!(app_user_model_id("SOL", "SolBrowser"), "SOL.SolBrowser");
        assert_eq!(app_user_model_id("SOL Corp!", "Sol Browser"), "SOLCorp.SolBrowser");
        assert_eq!(app_user_model_id("", ""), "SOL.Browser");
    }
}
