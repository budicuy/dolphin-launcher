//! Pure `std` shared helpers reused across Dolphin Launcher crates.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::events::BackendError;

/// Convenience extension trait for recovering from poisoned mutexes without panicking.
pub trait MutexExt<T> {
    /// Acquires the mutex lock, recovering the inner value if a previous holder panicked.
    fn lock_unpoisoned(&self) -> MutexGuard<'_, T>;
}

impl<T> MutexExt<T> for Mutex<T> {
    fn lock_unpoisoned(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Expands a leading `~` or `~/` path prefix using `$HOME`.
/// Returns the input unchanged when `$HOME` is unset or the path does not start with `~`.
pub fn expand_tilde(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return std::env::var("HOME").unwrap_or_else(|_| trimmed.to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return format!("{home}/{rest}");
    }
    trimmed.to_string()
}

/// Validates that an external URL uses `https://`, is non-empty after trimming,
/// and contains no whitespace or ASCII control characters.
pub fn validate_https_url(url: &str) -> Result<&str, BackendError> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(BackendError::Validation(
            "URL cannot be empty".to_string(),
        ));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(BackendError::Validation(
            "URL must not contain whitespace or control characters".to_string(),
        ));
    }
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err(BackendError::Validation(
            "Only https:// URLs are allowed".to_string(),
        ));
    };
    if rest.is_empty() || rest.starts_with('/') {
        return Err(BackendError::Validation(
            "URL must include a valid host".to_string(),
        ));
    }
    Ok(trimmed)
}

/// Sanitizes an install ID into a safe single filename component (`[a-zA-Z0-9_-]`).
/// Empty strings, `.`, and `..` fall back to `"session"`.
pub fn sanitize_install_id(install_id: &str) -> String {
    let trimmed = install_id.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return "session".to_string();
    }
    let sanitized: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
        "session".to_string()
    } else {
        sanitized
    }
}

/// Returns a traversal-safe default prefix path for a local game under
/// `<base_dir>/local/<sanitized_id>`.
pub fn default_local_prefix_path(base_dir: &Path, install_id: &str) -> PathBuf {
    base_dir.join("local").join(sanitize_install_id(install_id))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use super::*;

    #[test]
    fn mutex_ext_recovers_from_poisoned_mutex() {
        let mutex = Arc::new(Mutex::new(42_u32));
        let cloned = Arc::clone(&mutex);
        let handle = thread::spawn(move || {
            let mut guard = cloned.lock().unwrap();
            *guard = 99;
            panic!("intentional poison");
        });
        assert!(handle.join().is_err());
        assert!(mutex.is_poisoned());
        assert_eq!(*mutex.lock_unpoisoned(), 99);
    }

    #[test]
    fn expand_tilde_expands_home_and_preserves_other_paths() {
        let home = std::env::var("HOME").unwrap_or_default();
        if !home.is_empty() {
            assert_eq!(expand_tilde("~"), home);
            assert_eq!(expand_tilde("~/games/wuwa"), format!("{home}/games/wuwa"));
        }
        assert_eq!(expand_tilde("/mnt/games/wuwa"), "/mnt/games/wuwa");
        assert_eq!(expand_tilde("  /abs/path  "), "/abs/path");
        assert_eq!(expand_tilde("~other/path"), "~other/path");
    }

    #[test]
    fn validate_https_url_accepts_https_and_rejects_unsafe_inputs() {
        assert_eq!(
            validate_https_url("https://example.com/path?a=1"),
            Ok("https://example.com/path?a=1")
        );
        assert_eq!(
            validate_https_url("  https://ok.example  "),
            Ok("https://ok.example")
        );
        assert!(validate_https_url("").is_err());
        assert!(validate_https_url("http://example.com").is_err());
        assert!(validate_https_url("file:///etc/passwd").is_err());
        assert!(validate_https_url("javascript:alert(1)").is_err());
        assert!(validate_https_url("https://example.com/has space").is_err());
        assert!(validate_https_url("https://example.com\nheader").is_err());
        assert!(validate_https_url("https://example.com\rheader").is_err());
        assert!(validate_https_url("https://").is_err());
        assert!(validate_https_url("https:///nohost").is_err());
    }

    #[test]
    fn sanitize_install_id_and_default_local_prefix_path_prevent_traversal() {
        assert_eq!(sanitize_install_id(""), "session");
        assert_eq!(sanitize_install_id("."), "session");
        assert_eq!(sanitize_install_id(".."), "session");
        assert_eq!(sanitize_install_id("hsr-global_1"), "hsr-global_1");
        assert_eq!(sanitize_install_id("../evil/id"), "___evil_id");

        let base = Path::new("/tmp/prefixes");
        assert_eq!(
            default_local_prefix_path(base, "local-123"),
            Path::new("/tmp/prefixes/local/local-123")
        );
        assert_eq!(
            default_local_prefix_path(base, "../shared/evil"),
            Path::new("/tmp/prefixes/local/___shared_evil")
        );
    }
}
