//! Strict disk cache for official game looping background videos under
//! `<cache_dir>/media/<game_id>/`. Never fetches from network during normal reads.

use std::path::{Path, PathBuf};

use hyperx_cdn_kuro::fetch_kuro_media;
use hyperx_cdn_sophon::fetch_hoyo_media;
use hyperx_domain::{BackendError, GameManifestSpec, ManifestProviderKind, MediaAssetInfo};
use hyperx_storage::atomic_write_bytes;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CachedGameMedia {
    pub video_path: Option<PathBuf>,
    pub image_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
struct MediaCacheMetadata {
    #[serde(default)]
    video_url: Option<String>,
    #[serde(default)]
    video_file: Option<String>,
    #[serde(default)]
    image_url: Option<String>,
    #[serde(default)]
    image_file: Option<String>,
}

/// Manages local disk caching of official game background videos.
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

    /// Pure disk read of cached media for `game_id`. Never touches the network.
    pub fn read_cached(&self, game_id: &str) -> CachedGameMedia {
        let dir = self.game_dir(game_id);
        let meta = self.read_meta(&dir);

        let image_path = meta
            .image_file
            .as_deref()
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

        let video_path = meta
            .video_file
            .as_deref()
            .map(|f| dir.join(f))
            .filter(|p| p.is_file())
            .or_else(|| {
                ["background_video.webm", "background_video.mp4"]
                    .into_iter()
                    .map(|name| dir.join(name))
                    .find(|p| p.is_file())
            })
            .or_else(|| image_path.clone());

        CachedGameMedia {
            video_path,
            image_path,
        }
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

    /// Fetches official video URL for `spec`, downloads video in background, and notifies `on_update`.
    /// Skips re-downloading files whose cached URL matches `media.json` and file exists on disk.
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

        let asset_info: MediaAssetInfo = match spec.provider {
            ManifestProviderKind::HoyoverseSophon => fetch_hoyo_media(http, spec).await?,
            ManifestProviderKind::KuroCdn => fetch_kuro_media(http, spec).await?,
        };

        let mut meta = self.read_meta(&dir);
        let mut current = self.read_cached(&spec.game_id);

        let mut any_downloaded = false;

        if let Some(ref vid_url) = asset_info.video_url {
            let cached_ok = meta.video_url.as_deref() == Some(vid_url.as_str())
                && current.video_path.as_ref().is_some_and(|p| p.is_file());
            if !cached_ok {
                let ext = infer_ext(vid_url, "webm");
                let file_name = format!("background_video.{ext}");
                let dest = dir.join(&file_name);
                if download_to_file_atomic(http, vid_url, &dest).await.is_ok() {
                    meta.video_url = Some(vid_url.clone());
                    meta.video_file = Some(file_name);
                    let _ = self.save_meta(&dir, &meta);
                    current.video_path = Some(dest);
                    any_downloaded = true;
                    on_update(current.clone());
                }
            }
        } else {
            // Remove stale video file when switching from video to static image (or no video).
            let mut removed_stale_video = false;
            if let Some(old_vid) = meta.video_file.take() {
                let _ = std::fs::remove_file(dir.join(old_vid));
                removed_stale_video = true;
            }
            for fallback_vid in ["background_video.webm", "background_video.mp4"] {
                let p = dir.join(fallback_vid);
                if p.is_file() {
                    let _ = std::fs::remove_file(p);
                    removed_stale_video = true;
                }
            }
            if meta.video_url.take().is_some() || removed_stale_video {
                let _ = self.save_meta(&dir, &meta);
                current.video_path = current.image_path.clone();
            }
        }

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
                    current.image_path = Some(dest.clone());
                    if asset_info.video_url.is_none() {
                        current.video_path = Some(dest);
                    }
                    any_downloaded = true;
                    on_update(current.clone());
                }
            } else {
                current.image_path = Some(dest.clone());
                if asset_info.video_url.is_none() {
                    current.video_path = Some(dest);
                }
            }
        }

        if !any_downloaded && (current.video_path.is_some() || current.image_path.is_some()) {
            on_update(current.clone());
        }

        Ok(current)
    }
}

fn infer_ext(url: &str, default_ext: &str) -> &'static str {
    let clean = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if clean.ends_with(".png") {
        "png"
    } else if clean.ends_with(".jpg") || clean.ends_with(".jpeg") {
        "jpg"
    } else if clean.ends_with(".webp") {
        "webp"
    } else if clean.ends_with(".mp4") {
        "mp4"
    } else if clean.ends_with(".webm") {
        "webm"
    } else {
        match default_ext {
            "mp4" => "mp4",
            "webm" => "webm",
            "png" => "png",
            _ => "webp",
        }
    }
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
    let mut resp = http
        .get(url)
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Media GET failed ({url}): {e}")))?;
    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "Media GET HTTP {} ({url})",
            resp.status()
        )));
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
    fn read_cached_returns_both_video_and_image_paths_when_present() {
        let temp = std::env::temp_dir().join(format!(
            "hx_media_cache_both_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let game_dir = temp.join("wuwa");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("background_video.mp4"), b"vid").unwrap();
        std::fs::write(game_dir.join("background_image.webp"), b"img").unwrap();

        let service = MediaCacheService::new(temp.clone());
        let cached = service.read_cached("wuwa");

        assert_eq!(cached.video_path, Some(game_dir.join("background_video.mp4")));
        assert_eq!(cached.image_path, Some(game_dir.join("background_image.webp")));

        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn read_cached_keeps_video_fallback_to_image_when_only_image_exists() {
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

        assert_eq!(cached.video_path, Some(game_dir.join("background_image.jpg")));
        assert_eq!(cached.image_path, Some(game_dir.join("background_image.jpg")));

        let _ = std::fs::remove_dir_all(&temp);
    }
}
