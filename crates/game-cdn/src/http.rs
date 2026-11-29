use std::io::Read;
use std::time::Duration;

use dolphin_domain::BackendError;
use flate2::read::GzDecoder;
use serde::de::DeserializeOwned;

const MAX_RETRIES: usize = 3;

pub async fn fetch_bytes_with_retry(
    http: &reqwest::Client,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<Vec<u8>, BackendError> {
    let mut last_err = String::new();
    for attempt in 0..MAX_RETRIES {
        let mut req = http.get(url);
        for &(k, v) in headers {
            req = req.header(k, v);
        }
        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    match resp.bytes().await {
                        Ok(bytes) => return Ok(bytes.to_vec()),
                        Err(e) => last_err = format!("Failed reading body from {url}: {e}"),
                    }
                } else {
                    last_err = format!("HTTP {status} from {url}");
                    if !status.is_server_error() && status != reqwest::StatusCode::TOO_MANY_REQUESTS
                    {
                        return Err(BackendError::Network(last_err));
                    }
                }
            }
            Err(e) => last_err = format!("Request to {url} failed: {e}"),
        }
        if attempt + 1 < MAX_RETRIES {
            tokio::time::sleep(Duration::from_millis(200 * (1u64 << attempt))).await;
        }
    }
    Err(BackendError::Network(last_err))
}

pub async fn fetch_json_maybe_gzip<T: DeserializeOwned>(
    http: &reqwest::Client,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<T, BackendError> {
    let bytes = fetch_bytes_with_retry(http, url, headers).await?;
    let decoded = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut gz = GzDecoder::new(&bytes[..]);
        let mut out = Vec::new();
        gz.read_to_end(&mut out)
            .map_err(|e| BackendError::Network(format!("Gzip decode failed for {url}: {e}")))?;
        out
    } else {
        bytes
    };
    serde_json::from_slice(&decoded)
        .map_err(|e| BackendError::Network(format!("Invalid JSON from {url}: {e}")))
}
