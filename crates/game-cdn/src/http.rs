use std::io::Read;
use std::time::Duration;

use dolphin_domain::BackendError;
use flate2::read::GzDecoder;
use serde::de::DeserializeOwned;

const MAX_RETRIES: usize = 3;
pub(crate) const CACHE_CONTROL_NO_CACHE: &str = "no-cache, no-store, max-age=0";
pub(crate) const PRAGMA_NO_CACHE: &str = "no-cache";

pub async fn fetch_bytes_with_retry(
    http: &reqwest::Client,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<Vec<u8>, BackendError> {
    let mut last_err = String::new();
    for attempt in 0..MAX_RETRIES {
        let mut req = http
            .get(url)
            .header(reqwest::header::CACHE_CONTROL, CACHE_CONTROL_NO_CACHE)
            .header(reqwest::header::PRAGMA, PRAGMA_NO_CACHE);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn test_http_fetch_bytes_sends_no_cache_headers() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(String::new()));
        let captured_srv = Arc::clone(&captured);

        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            *captured_srv.lock().unwrap() =
                String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            let body = b"ok";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
            sock.write_all(body).await.unwrap();
        });

        let client = reqwest::Client::new();
        let url = format!("http://{addr}/live.json");
        let bytes = fetch_bytes_with_retry(&client, &url, &[]).await.unwrap();
        assert_eq!(bytes, b"ok");
        srv.await.unwrap();

        let raw_req = captured.lock().unwrap().clone();
        assert!(
            raw_req.contains("cache-control: no-cache, no-store, max-age=0"),
            "missing Cache-Control no-cache header in request: {raw_req}"
        );
        assert!(
            raw_req.contains("pragma: no-cache"),
            "missing Pragma no-cache header in request: {raw_req}"
        );
    }
}
