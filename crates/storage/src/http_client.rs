//! Shared HTTP client configuration.

/// Helper function to construct a reqwest Client with the required User-Agent and timeouts.
pub fn default_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("dolphin-launcher/0.1")
        .connect_timeout(std::time::Duration::from_secs(15))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .unwrap_or_default()
}
