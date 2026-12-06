//! Content-hashed local artwork storage for custom icons, backgrounds, and preview cache.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dolphin_domain::{ArtworkSource, BackendError};
use dolphin_storage::atomic_write_bytes;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat};
use sha2::{Digest, Sha256};

/// Maximum permitted artwork payload size (15 MiB).
pub const MAX_ARTWORK_BYTES: usize = 15 * 1024 * 1024;
const MAX_ICON_SIZE: u32 = 256;
const MAX_BACKGROUND_WIDTH: u32 = 2560;
const MAX_PREVIEW_FILES: usize = 64;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(20);

/// Manages content-hashed custom icons and backgrounds under `<media_root>/<install_id>/`.
#[derive(Debug, Clone)]
pub struct LocalArtworkStore {
    media_root: PathBuf,
    allow_insecure_http_for_tests: bool,
}

impl LocalArtworkStore {
    /// Creates a production store that enforces `https://` for remote artwork downloads.
    pub fn new(media_root: PathBuf) -> Self {
        Self {
            media_root,
            allow_insecure_http_for_tests: false,
        }
    }

    /// Creates a test store that also permits `http://` URLs for offline mock servers.
    pub fn new_for_tests(media_root: PathBuf) -> Self {
        Self {
            media_root,
            allow_insecure_http_for_tests: true,
        }
    }

    fn install_dir(&self, install_id: &str) -> PathBuf {
        let mut safe: String = install_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if safe.is_empty() {
            safe.push('_');
        }
        self.media_root.join(safe)
    }

    fn previews_dir(&self) -> PathBuf {
        self.media_root.join("_previews")
    }

    fn validate_remote_url(&self, url: &str) -> Result<(), BackendError> {
        let trimmed = url.trim();
        if trimmed.starts_with("https://") {
            return Ok(());
        }
        if self.allow_insecure_http_for_tests && trimmed.starts_with("http://") {
            return Ok(());
        }
        Err(BackendError::Validation(
            "Artwork URL must use HTTPS".to_string(),
        ))
    }

    /// Installs a custom icon from a local file or remote URL, center-cropped to 1:1 (max 256x256)
    /// and saved atomically as `<media_root>/<install_id>/custom_icon_<sha8>.png`.
    pub async fn install_custom_icon(
        &self,
        http: &reqwest::Client,
        install_id: &str,
        source: &ArtworkSource,
    ) -> Result<PathBuf, BackendError> {
        let raw_bytes = self.load_source_bytes(http, source, true).await?;
        let img = decode_image(&raw_bytes)?;

        let cropped = center_crop_square(&img);
        let resized = if cropped.width() > MAX_ICON_SIZE {
            cropped.resize_exact(MAX_ICON_SIZE, MAX_ICON_SIZE, FilterType::Lanczos3)
        } else {
            cropped
        };

        let mut png_bytes = Cursor::new(Vec::new());
        resized
            .write_to(&mut png_bytes, ImageFormat::Png)
            .map_err(|err| BackendError::Runtime(format!("Failed to encode icon PNG: {err}")))?;
        let encoded = png_bytes.into_inner();

        let sha8 = sha256_prefix(&encoded, 8);
        let dir = self.install_dir(install_id);
        let target = dir.join(format!("custom_icon_{sha8}.png"));

        atomic_write_bytes(&target, &encoded)
            .map_err(|err| BackendError::Io(format!("Failed to write custom icon: {err}")))?;
        remove_matching_files(&dir, "custom_icon_", Some(&target));

        Ok(target)
    }

    /// Installs a custom background from a local file or remote URL.
    /// When a Steam `/library_hero.jpg` URL returns 404, automatically falls back to
    /// `/page_bg_raw.jpg` and `/header.jpg` on the same base path.
    pub async fn install_custom_background(
        &self,
        http: &reqwest::Client,
        install_id: &str,
        source: &ArtworkSource,
    ) -> Result<PathBuf, BackendError> {
        let raw_bytes = self.load_source_bytes(http, source, true).await?;
        let img = decode_image(&raw_bytes)?;

        let resized = if img.width() > MAX_BACKGROUND_WIDTH {
            let ratio = MAX_BACKGROUND_WIDTH as f64 / img.width() as f64;
            let new_height = ((img.height() as f64) * ratio).round().max(1.0) as u32;
            img.resize(MAX_BACKGROUND_WIDTH, new_height, FilterType::Lanczos3)
        } else {
            img
        };

        let (encoded, ext) = if resized.color().has_alpha() {
            let mut buf = Cursor::new(Vec::new());
            resized
                .write_to(&mut buf, ImageFormat::Png)
                .map_err(|err| {
                    BackendError::Runtime(format!("Failed to encode background PNG: {err}"))
                })?;
            (buf.into_inner(), "png")
        } else {
            let mut buf = Cursor::new(Vec::new());
            let mut encoder = JpegEncoder::new_with_quality(&mut buf, 90);
            encoder
                .encode_image(&resized.to_rgb8())
                .map_err(|err| {
                    BackendError::Runtime(format!("Failed to encode background JPEG: {err}"))
                })?;
            (buf.into_inner(), "jpg")
        };

        let sha8 = sha256_prefix(&encoded, 8);
        let dir = self.install_dir(install_id);
        let target = dir.join(format!("custom_background_{sha8}.{ext}"));

        atomic_write_bytes(&target, &encoded).map_err(|err| {
            BackendError::Io(format!("Failed to write custom background: {err}"))
        })?;
        remove_matching_files(&dir, "custom_background_", Some(&target));

        Ok(target)
    }

    /// Removes any custom icon files for `install_id`.
    pub fn clear_custom_icon(&self, install_id: &str) -> Result<(), BackendError> {
        let dir = self.install_dir(install_id);
        remove_matching_files(&dir, "custom_icon_", None);
        Ok(())
    }

    /// Removes any custom background files for `install_id`.
    pub fn clear_custom_background(&self, install_id: &str) -> Result<(), BackendError> {
        let dir = self.install_dir(install_id);
        remove_matching_files(&dir, "custom_background_", None);
        Ok(())
    }

    /// Removes the entire `<media_root>/<install_id>/` directory.
    pub fn remove_install_media_dir(&self, install_id: &str) -> Result<(), BackendError> {
        let dir = self.install_dir(install_id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|err| {
                BackendError::Io(format!("Failed to remove install media dir: {err}"))
            })?;
        }
        Ok(())
    }

    /// Downloads and validates a remote preview image into `<media_root>/_previews/<sha16>.<ext>`,
    /// pruning older previews if the directory exceeds 64 files.
    pub async fn fetch_preview_to_temp_cache(
        &self,
        http: &reqwest::Client,
        url: &str,
    ) -> Result<PathBuf, BackendError> {
        let trimmed = url.trim();
        self.validate_remote_url(trimmed)?;

        let previews_dir = self.previews_dir();
        let sha16 = sha256_prefix(trimmed.as_bytes(), 16);

        if let Some(existing) = find_existing_preview(&previews_dir, &sha16) {
            return Ok(existing);
        }

        let bytes = download_image_bytes_with_steam_fallback(http, trimmed).await?;
        let _decoded = decode_image(&bytes)?;

        let ext = match image::guess_format(&bytes) {
            Ok(ImageFormat::Png) => "png",
            Ok(ImageFormat::Jpeg) => "jpg",
            Ok(ImageFormat::WebP) => "webp",
            Ok(ImageFormat::Ico) => "ico",
            _ => "img",
        };

        let target = previews_dir.join(format!("{sha16}.{ext}"));
        atomic_write_bytes(&target, &bytes)
            .map_err(|err| BackendError::Io(format!("Failed to write preview cache: {err}")))?;

        prune_preview_cache(&previews_dir, MAX_PREVIEW_FILES);
        Ok(target)
    }

    async fn load_source_bytes(
        &self,
        http: &reqwest::Client,
        source: &ArtworkSource,
        allow_steam_hero_fallback: bool,
    ) -> Result<Vec<u8>, BackendError> {
        match source {
            ArtworkSource::LocalFile(raw_path) => {
                let path = Path::new(raw_path.trim());
                if !path.is_file() {
                    return Err(BackendError::Validation(format!(
                        "Artwork file does not exist: '{}'",
                        path.display()
                    )));
                }
                let meta = std::fs::metadata(path)
                    .map_err(|err| BackendError::Io(format!("Failed to stat artwork: {err}")))?;
                if meta.len() > MAX_ARTWORK_BYTES as u64 {
                    return Err(BackendError::Validation(format!(
                        "Artwork file exceeds maximum size of {} MiB",
                        MAX_ARTWORK_BYTES / (1024 * 1024)
                    )));
                }
                std::fs::read(path)
                    .map_err(|err| BackendError::Io(format!("Failed to read artwork file: {err}")))
            }
            ArtworkSource::RemoteUrl(url) => {
                let trimmed = url.trim();
                self.validate_remote_url(trimmed)?;
                if allow_steam_hero_fallback {
                    return download_image_bytes_with_steam_fallback(http, trimmed).await;
                }
                download_image_bytes(http, trimmed).await
            }
        }
    }
}

fn steam_fallback_candidates(url: &str) -> Vec<String> {
    if let Some(base) = url.strip_suffix("/page_bg_raw.jpg") {
        vec![
            url.to_string(),
            format!("{base}/library_hero.jpg"),
            format!("{base}/header.jpg"),
        ]
    } else if let Some(base) = url.strip_suffix("/library_hero.jpg") {
        vec![
            url.to_string(),
            format!("{base}/page_bg_raw.jpg"),
            format!("{base}/header.jpg"),
        ]
    } else if let Some(base) = url.strip_suffix("/library_600x900_2x.jpg") {
        vec![
            url.to_string(),
            format!("{base}/library_600x900.jpg"),
            format!("{base}/header.jpg"),
        ]
    } else {
        vec![url.to_string()]
    }
}

async fn download_image_bytes_with_steam_fallback(
    http: &reqwest::Client,
    url: &str,
) -> Result<Vec<u8>, BackendError> {
    let candidates = steam_fallback_candidates(url);
    let mut last_err = None;
    for candidate in candidates {
        match download_image_bytes(http, &candidate).await {
            Ok(bytes) => return Ok(bytes),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| BackendError::Network("Failed to download artwork".to_string())))
}

async fn download_image_bytes(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, BackendError> {
    let mut resp = http
        .get(url)
        .timeout(DOWNLOAD_TIMEOUT)
        .send()
        .await
        .map_err(|err| BackendError::Network(format!("Artwork download failed: {err}")))?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "Artwork download returned HTTP {}",
            resp.status()
        )));
    }

    if let Some(len) = resp.content_length()
        && len > MAX_ARTWORK_BYTES as u64
    {
        return Err(BackendError::Validation(format!(
            "Artwork payload exceeds maximum size of {} MiB",
            MAX_ARTWORK_BYTES / (1024 * 1024)
        )));
    }

    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|err| BackendError::Network(format!("Artwork stream read failed: {err}")))?
    {
        if buf.len().saturating_add(chunk.len()) > MAX_ARTWORK_BYTES {
            return Err(BackendError::Validation(format!(
                "Artwork payload exceeds maximum size of {} MiB",
                MAX_ARTWORK_BYTES / (1024 * 1024)
            )));
        }
        buf.extend_from_slice(&chunk);
    }

    Ok(buf)
}

fn decode_image(bytes: &[u8]) -> Result<DynamicImage, BackendError> {
    image::load_from_memory(bytes)
        .map_err(|err| BackendError::Validation(format!("Invalid or unsupported image: {err}")))
}

fn center_crop_square(img: &DynamicImage) -> DynamicImage {
    let w = img.width();
    let h = img.height();
    let side = w.min(h);
    if w == h {
        return img.clone();
    }
    let x = (w - side) / 2;
    let y = (h - side) / 2;
    img.crop_imm(x, y, side, side)
}

fn sha256_prefix(bytes: &[u8], hex_len: usize) -> String {
    let digest = Sha256::digest(bytes);
    let encoded = hex::encode(digest);
    encoded[..hex_len.min(encoded.len())].to_string()
}

fn remove_matching_files(dir: &Path, prefix: &str, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && keep != Some(path.as_path())
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.starts_with(prefix)
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn find_existing_preview(dir: &Path, sha16: &str) -> Option<PathBuf> {
    let prefix = format!("{sha16}.");
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.starts_with(&prefix)
        {
            return Some(path);
        }
    }
    None
}

fn prune_preview_cache(dir: &Path, max_files: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();

    if files.len() <= max_files {
        return;
    }

    files.sort_by_key(|(modified, _)| *modified);
    let to_remove = files.len() - max_files;
    for (_, path) in files.into_iter().take(to_remove) {
        let _ = std::fs::remove_file(path);
    }
}
