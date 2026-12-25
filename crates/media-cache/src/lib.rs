//! Strict disk cache for official game static background images under
//! `<cache_dir>/media/<game_id>/`. Never fetches from network during normal reads.

use std::io::{Cursor, Read as _};
use std::path::{Path, PathBuf};

use dolphin_domain::{BackendError, GameManifestSpec, MediaAssetInfo};
use dolphin_game_cdn::resolve_media;
use dolphin_storage::atomic_write_bytes;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

const PERFECTWORLD_REFERER: &str = "https://nte.perfectworld.com/";
const MAX_ZIP_MEDIA_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CachedGameMedia {
    pub image_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
struct MediaCacheMetadata {
    #[serde(default)]
    image_url: Option<String>,
    #[serde(default)]
    image_file: Option<String>,
}

/// Manages local disk caching of official game background images.
#[derive(Debug, Clone)]
pub struct MediaCacheService {
    media_root: PathBuf,
}

impl MediaCacheService {
    pub fn new(media_root: PathBuf) -> Self {
        Self { media_root }
    }

    fn game_dir(&self, game_id: &str) -> PathBuf {
        let safe: String = game_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.media_root.join(safe)
    }
}

/// Ensures a `media.json` `image_file` value is a single safe normal filename (no directory
/// traversal, separators, absolute paths, or NUL bytes) before joining onto the game cache dir.
fn is_safe_single_filename(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') || name.contains('/') || name.contains('\\') {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(
        (comps.next(), comps.next()),
        (Some(std::path::Component::Normal(_)), None)
    )
}

impl MediaCacheService {
    /// Pure disk read of cached media for `game_id`. Never touches the network.
    pub fn read_cached(&self, game_id: &str) -> CachedGameMedia {
        let dir = self.game_dir(game_id);
        let meta = self.read_meta(&dir);

        let image_path = meta
            .image_file
            .as_deref()
            .filter(|name| is_safe_single_filename(name))
            .map(|f| dir.join(f))
            .filter(|p| p.is_file())
            .or_else(|| {
                [
                    "background_image.webp",
                    "background_image.jpg",
                    "background_image.png",
                ]
                .into_iter()
                .map(|name| dir.join(name))
                .find(|p| p.is_file())
            });

        CachedGameMedia { image_path }
    }

    /// Removes stale regular files inside `<cache_dir>/media/<game_id>/` using an allowlist:
    /// keeps `media.json`, the active image file, and any in-flight `*.hxpart` temp files.
    pub fn prune_stale_files(&self, game_id: &str) -> usize {
        let dir = self.game_dir(game_id);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return 0;
        };

        let meta = self.read_meta(&dir);
        let active_image_name = self
            .read_cached(game_id)
            .image_path
            .and_then(|p| p.file_name().map(|n| n.to_os_string()))
            .or_else(|| meta.image_file.map(std::ffi::OsString::from));

        let mut removed = 0usize;
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_file() {
                continue;
            }
            let name = entry.file_name();
            if name == "media.json" {
                continue;
            }
            if active_image_name.as_deref() == Some(name.as_os_str()) {
                continue;
            }
            let name_lossy = name.to_string_lossy();
            if name_lossy.ends_with(".hxpart")
                || name_lossy.starts_with("custom_icon_")
                || name_lossy.starts_with("custom_background_")
            {
                continue;
            }
            if std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        removed
    }

    fn read_meta(&self, dir: &Path) -> MediaCacheMetadata {
        std::fs::read_to_string(dir.join("media.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save_meta(&self, dir: &Path, meta: &MediaCacheMetadata) -> Result<(), BackendError> {
        let bytes = serde_json::to_vec_pretty(meta).map_err(|e| BackendError::Io(e.to_string()))?;
        atomic_write_bytes(&dir.join("media.json"), &bytes)
            .map_err(|e| BackendError::Io(e.to_string()))
    }

    /// Fetches official image URL for `spec`, downloads image atomically if needed,
    /// prunes stale files, and notifies `on_update`.
    pub async fn sync_media_staged(
        &self,
        http: &reqwest::Client,
        spec: &GameManifestSpec,
        on_update: impl Fn(CachedGameMedia) + Send + Sync + 'static,
    ) -> Result<CachedGameMedia, BackendError> {
        let dir = self.game_dir(&spec.game_id);
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;

        let asset_info: MediaAssetInfo = resolve_media(http, spec).await?;

        let mut meta = self.read_meta(&dir);
        let mut current = self.read_cached(&spec.game_id);
        let mut any_downloaded = false;

        if let Some(ref img_url) = asset_info.image_url {
            let ext = infer_ext(img_url, "webp");
            let file_name = format!("background_image.{ext}");
            let dest = dir.join(&file_name);
            let cached_ok = meta.image_url.as_deref() == Some(img_url.as_str())
                && meta.image_file.as_deref() == Some(file_name.as_str())
                && dest.is_file();

            if !cached_ok {
                if download_to_file_atomic(http, img_url, &dest).await.is_ok() {
                    meta.image_url = Some(img_url.clone());
                    meta.image_file = Some(file_name);
                    let _ = self.save_meta(&dir, &meta);
                    current.image_path = Some(dest);
                    any_downloaded = true;
                    let _ = self.prune_stale_files(&spec.game_id);
                    on_update(current.clone());
                }
            } else {
                current.image_path = Some(dest);
                let _ = self.prune_stale_files(&spec.game_id);
            }
        } else {
            let _ = self.prune_stale_files(&spec.game_id);
        }

        if !any_downloaded && current.image_path.is_some() {
            on_update(current.clone());
        }

        Ok(current)
    }
}

fn infer_ext(url: &str, default_ext: &str) -> &'static str {
    let base = url
        .split(&['?', '#'][..])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    let clean = base.strip_suffix(".zip").unwrap_or(&base);
    if clean.ends_with(".png") {
        "png"
    } else if clean.ends_with(".jpg") || clean.ends_with(".jpeg") {
        "jpg"
    } else if clean.ends_with(".webp") {
        "webp"
    } else {
        match default_ext {
            "png" => "png",
            "jpg" => "jpg",
            _ => "webp",
        }
    }
}

fn is_perfectworld_host(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| {
            parsed.host_str().map(|host| {
                let host = host.to_ascii_lowercase();
                host == "perfectworld.com" || host.ends_with(".perfectworld.com")
            })
        })
        .unwrap_or(false)
}

fn build_media_request(http: &reqwest::Client, url: &str) -> reqwest::RequestBuilder {
    let req = http.get(url);
    if is_perfectworld_host(url) {
        req.header(reqwest::header::REFERER, PERFECTWORLD_REFERER)
    } else {
        req
    }
}

fn is_zip_media_url(url: &str) -> bool {
    url.split(&['?', '#'][..])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase()
        .ends_with(".zip")
}

fn extract_first_zip_image(zip_bytes: Vec<u8>) -> Result<Vec<u8>, BackendError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| BackendError::Validation(format!("Invalid media zip archive: {e}")))?;

    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .map_err(|e| BackendError::Validation(format!("Corrupt zip entry: {e}")))?;
        if !entry.is_file() {
            continue;
        }
        if entry.size() > MAX_ZIP_MEDIA_BYTES as u64 {
            return Err(BackendError::Validation(format!(
                "Extracted media entry exceeds {MAX_ZIP_MEDIA_BYTES} byte limit"
            )));
        }
        let mut out = Vec::with_capacity(entry.size().min(MAX_ZIP_MEDIA_BYTES as u64) as usize);
        entry
            .take((MAX_ZIP_MEDIA_BYTES as u64) + 1)
            .read_to_end(&mut out)
            .map_err(|e| BackendError::Validation(format!("Failed to read zip entry: {e}")))?;
        if out.len() > MAX_ZIP_MEDIA_BYTES {
            return Err(BackendError::Validation(format!(
                "Extracted media entry exceeds {MAX_ZIP_MEDIA_BYTES} byte limit"
            )));
        }
        if out.is_empty() {
            return Err(BackendError::Validation(
                "Media zip archive contains an empty image file".to_string(),
            ));
        }
        return Ok(out);
    }

    Err(BackendError::Validation(
        "Media zip archive contains no image file".to_string(),
    ))
}

async fn download_to_file_atomic(
    http: &reqwest::Client,
    url: &str,
    dest: &Path,
) -> Result<(), BackendError> {
    let part = PathBuf::from(format!("{}.hxpart", dest.display()));
    struct TempFileGuard {
        path: PathBuf,
        armed: bool,
    }
    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            if self.armed {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
    let mut part_guard = TempFileGuard {
        path: part.clone(),
        armed: true,
    };
    let mut resp = build_media_request(http, url)
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Media GET failed ({url}): {e}")))?;
    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "Media GET HTTP {} ({url})",
            resp.status()
        )));
    }

    if is_zip_media_url(url) {
        if let Some(len) = resp.content_length()
            && len > MAX_ZIP_MEDIA_BYTES as u64
        {
            return Err(BackendError::Validation(format!(
                "Media zip archive exceeds {MAX_ZIP_MEDIA_BYTES} byte limit"
            )));
        }
        let mut zip_buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| BackendError::Network(e.to_string()))?
        {
            if zip_buf.len().saturating_add(chunk.len()) > MAX_ZIP_MEDIA_BYTES {
                return Err(BackendError::Validation(format!(
                    "Media zip archive exceeds {MAX_ZIP_MEDIA_BYTES} byte limit"
                )));
            }
            zip_buf.extend_from_slice(&chunk);
        }
        let extracted = tokio::task::spawn_blocking(move || extract_first_zip_image(zip_buf))
            .await
            .map_err(|e| BackendError::Io(format!("Zip extraction task failed: {e}")))??;

        let mut f = tokio::fs::File::create(&part)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
        if let Err(err) = f.write_all(&extracted).await {
            drop(f);
            let _ = tokio::fs::remove_file(&part).await;
            return Err(BackendError::Io(err.to_string()));
        }
        f.flush().await.map_err(|e| BackendError::Io(e.to_string()))?;
        drop(f);
        tokio::fs::rename(&part, dest)
            .await
            .map_err(|e| BackendError::Io(e.to_string()))?;
        part_guard.armed = false;
        return Ok(());
    }

    let mut f = tokio::fs::File::create(&part)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| BackendError::Network(e.to_string()))?
    {
        if let Err(err) = f.write_all(&chunk).await {
            drop(f);
            let _ = tokio::fs::remove_file(&part).await;
            return Err(BackendError::Io(err.to_string()));
        }
    }
    f.flush().await.map_err(|e| BackendError::Io(e.to_string()))?;
    drop(f);
    tokio::fs::rename(&part, dest)
        .await
        .map_err(|e| BackendError::Io(e.to_string()))?;
    part_guard.armed = false;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_cached_returns_image_path_when_present_ignoring_non_image_files() {
        let temp = std::env::temp_dir().join(format!(
            "hx_media_cache_img_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let game_dir = temp.join("wuwa");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("old_media.mp4"), b"stale").unwrap();
        std::fs::write(game_dir.join("background_image.webp"), b"img").unwrap();

        let service = MediaCacheService::new(temp.clone());
        let cached = service.read_cached("wuwa");

        assert_eq!(cached.image_path, Some(game_dir.join("background_image.webp")));

        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn read_cached_falls_back_to_jpg_when_no_metadata_exists() {
        let temp = std::env::temp_dir().join(format!(
            "hx_media_cache_img_only_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let game_dir = temp.join("genshin");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("background_image.jpg"), b"img").unwrap();

        let service = MediaCacheService::new(temp.clone());
        let cached = service.read_cached("genshin");

        assert_eq!(cached.image_path, Some(game_dir.join("background_image.jpg")));

        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn prune_stale_files_preserves_custom_artwork_prefixes() {
        let temp = std::env::temp_dir().join(format!(
            "hx_media_cache_prune_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let game_dir = temp.join("genshin");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("media.json"), b"{}").unwrap();
        std::fs::write(game_dir.join("background_image.webp"), b"bg").unwrap();
        std::fs::write(game_dir.join("custom_icon_abc123.png"), b"icon").unwrap();
        std::fs::write(game_dir.join("custom_background_def456.jpg"), b"cbg").unwrap();
        std::fs::write(game_dir.join("stale_old.tmp"), b"stale").unwrap();

        let service = MediaCacheService::new(temp.clone());
        let removed = service.prune_stale_files("genshin");

        assert_eq!(removed, 1);
        assert!(!game_dir.join("stale_old.tmp").exists());
        assert!(game_dir.join("custom_icon_abc123.png").exists());
        assert!(game_dir.join("custom_background_def456.jpg").exists());
        assert!(game_dir.join("background_image.webp").exists());
        assert!(game_dir.join("media.json").exists());

        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn infer_ext_strips_zip_suffix_and_query_fragment() {
        assert_eq!(
            infer_ext(
                "https://ntecdn2.perfectworld.com/hd/publish_PC/launcher/1.0.8.1102_4/ResFilesM/3000001/bgimgs/bg_0.png.zip?t=1#frag",
                "webp"
            ),
            "png"
        );
        assert_eq!(infer_ext("https://example.com/bg.jpg.zip", "webp"), "jpg");
        assert_eq!(infer_ext("https://example.com/bg.jpeg.zip", "webp"), "jpg");
        assert_eq!(infer_ext("https://example.com/bg.webp.zip", "png"), "webp");
    }

    #[test]
    fn build_media_request_adds_referer_only_for_perfectworld_hosts() {
        let http = reqwest::Client::new();

        let pw_req = build_media_request(
            &http,
            "https://ntecdn2.perfectworld.com/hd/publish_PC/launcher/bg_0.png.zip",
        )
        .build()
        .unwrap();
        assert_eq!(
            pw_req
                .headers()
                .get(reqwest::header::REFERER)
                .and_then(|v| v.to_str().ok()),
            Some(PERFECTWORLD_REFERER)
        );

        let root_pw_req = build_media_request(&http, "https://perfectworld.com/bg.png")
            .build()
            .unwrap();
        assert_eq!(
            root_pw_req
                .headers()
                .get(reqwest::header::REFERER)
                .and_then(|v| v.to_str().ok()),
            Some(PERFECTWORLD_REFERER)
        );

        let other_req = build_media_request(&http, "https://example.com/bg.png")
            .build()
            .unwrap();
        assert!(other_req.headers().get(reqwest::header::REFERER).is_none());
    }

    #[test]
    fn extract_first_zip_image_rejects_empty_and_dir_only_archives() {
        let mut empty_zip = Cursor::new(Vec::new());
        zip::ZipWriter::new(&mut empty_zip).finish().unwrap();
        assert!(extract_first_zip_image(empty_zip.into_inner()).is_err());

        let mut dir_only_zip = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut dir_only_zip);
            w.add_directory("nested/", zip::write::SimpleFileOptions::default())
                .unwrap();
            w.finish().unwrap();
        }
        assert!(extract_first_zip_image(dir_only_zip.into_inner()).is_err());

        let mut empty_file_zip = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut empty_file_zip);
            w.start_file("bg_0.png", zip::write::SimpleFileOptions::default())
                .unwrap();
            w.finish().unwrap();
        }
        assert!(extract_first_zip_image(empty_file_zip.into_inner()).is_err());
    }

    #[test]
    fn read_cached_rejects_traversal_image_file() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let secret = tmp.path().join("secret.txt");
        std::fs::write(&secret, b"sensitive").unwrap();

        let store = MediaCacheService::new(tmp.path().join("media"));
        let game_dir = store.game_dir("genshin");
        std::fs::create_dir_all(&game_dir).unwrap();
        let nested = game_dir.join("sub");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("pic.png"), b"not-allowed").unwrap();

        for bad in [
            "../secret.txt".to_string(),
            secret.to_string_lossy().into_owned(),
            "sub/pic.png".to_string(),
            "/etc/passwd".to_string(),
        ] {
            let meta = serde_json::json!({ "image_file": bad });
            std::fs::write(game_dir.join("media.json"), meta.to_string()).unwrap();
            assert!(
                store.read_cached("genshin").image_path.is_none(),
                "traversal image_file must be rejected: {bad}"
            );
        }
    }
}
