use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use image::imageops::FilterType;

use crate::assets::CachedImageHandle;

const POSTER_MAX_WIDTH: u32 = 720;

/// In-memory cache of decoded GPU poster textures (`Arc<RenderImage>`) for 16:10 carousel cards.
/// Decodes static images directly and lazily extracts a cached JPEG poster frame from looping
/// `.mp4`/`.webm` background videos when no static poster exists yet.
#[derive(Default)]
pub struct PosterCache {
    handles: HashMap<String, CachedImageHandle>,
    in_flight: HashSet<String>,
    failed: HashSet<String>,
    max_entries: usize,
}

impl PosterCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            handles: HashMap::new(),
            in_flight: HashSet::new(),
            failed: HashSet::new(),
            max_entries: max_entries.max(8),
        }
    }

    pub fn get(&self, key: &str) -> Option<CachedImageHandle> {
        self.handles.get(key).cloned()
    }

    /// Marks `key` as in-flight if not already cached, failed, or loading.
    /// Returns `true` when the caller should spawn a background decode task.
    pub fn begin_load(&mut self, key: &str) -> bool {
        if self.handles.contains_key(key)
            || self.in_flight.contains(key)
            || self.failed.contains(key)
        {
            return false;
        }
        self.in_flight.insert(key.to_string());
        true
    }

    /// Stores a decoded GPU poster handle (or marks the key as failed) once background work finishes.
    pub fn finish_load(&mut self, key: &str, result: Option<CachedImageHandle>) {
        self.in_flight.remove(key);
        match result {
            Some(handle) => {
                if self.handles.len() >= self.max_entries
                    && let Some(oldest_key) = self.handles.keys().next().cloned()
                {
                    self.handles.remove(&oldest_key);
                }
                self.failed.remove(key);
                self.handles.insert(key.to_string(), handle);
            }
            None => {
                self.failed.insert(key.to_string());
            }
        }
    }

    pub fn clear(&mut self) {
        self.handles.clear();
        self.in_flight.clear();
        self.failed.clear();
    }
}

fn is_static_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "webp" | "png" | "jpg" | "jpeg"
            )
        })
}

fn decode_image_to_render_handle(path: &Path) -> Option<CachedImageHandle> {
    let img = image::open(path).ok()?;
    let resized = if img.width() > POSTER_MAX_WIDTH {
        let ratio = POSTER_MAX_WIDTH as f32 / img.width() as f32;
        let target_h = ((img.height() as f32) * ratio).round().max(1.0) as u32;
        img.resize_exact(POSTER_MAX_WIDTH, target_h, FilterType::Triangle)
    } else {
        img
    };
    let mut rgba = resized.to_rgba8();
    // GPUI RenderImage expects BGRA8 pixel layout.
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let frame = image::Frame::new(rgba);
    Some(Arc::new(gpui::RenderImage::new(vec![frame])))
}

fn extract_video_poster_file(video_path: &Path) -> Option<PathBuf> {
    let parent = video_path.parent()?;
    let thumb_path = parent.join("poster_thumb.jpg");
    if thumb_path.is_file() {
        return Some(thumb_path);
    }

    let tmp_path = parent.join("poster_thumb.tmp.jpg");
    let run_ffmpeg = |seek: &str| -> bool {
        Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-ss",
                seek,
                "-i",
            ])
            .arg(video_path)
            .args([
                "-vframes",
                "1",
                "-vf",
                "scale=720:-2",
                "-q:v",
                "2",
            ])
            .arg(&tmp_path)
            .status()
            .is_ok_and(|s| s.success() && tmp_path.is_file())
    };

    let extracted = run_ffmpeg("1") || run_ffmpeg("0");
    if extracted {
        let _ = std::fs::rename(&tmp_path, &thumb_path);
        if thumb_path.is_file() {
            return Some(thumb_path);
        }
    }
    let _ = std::fs::remove_file(&tmp_path);
    None
}

/// Resolves and decodes a poster image off the UI thread.
/// Prefers explicit `poster_image_path`, falls back to static `background_video_path`,
/// or extracts & caches `poster_thumb.jpg` from `.mp4`/`.webm` background videos.
pub fn load_poster_blocking(
    poster_image_path: Option<PathBuf>,
    background_video_path: Option<PathBuf>,
) -> Option<CachedImageHandle> {
    if let Some(ref img_path) = poster_image_path
        && img_path.is_file()
        && let Some(handle) = decode_image_to_render_handle(img_path)
    {
        return Some(handle);
    }

    if let Some(ref media_path) = background_video_path
        && media_path.is_file()
    {
        if is_static_image(media_path) {
            return decode_image_to_render_handle(media_path);
        }
        if let Some(thumb) = extract_video_poster_file(media_path) {
            return decode_image_to_render_handle(&thumb);
        }
    }

    None
}
