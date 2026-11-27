use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::imageops::FilterType;

use crate::assets::CachedImageHandle;

const POSTER_MAX_WIDTH: u32 = 720;

/// In-memory cache of decoded GPU poster textures (`Arc<RenderImage>`) for 16:10 carousel cards.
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

/// Decodes and resizes a static background image (`<= 720px` wide) off the UI thread.
pub fn load_poster_blocking(background_image_path: Option<PathBuf>) -> Option<CachedImageHandle> {
    let img_path = background_image_path?;
    if !img_path.is_file() {
        return None;
    }
    decode_image_to_render_handle(&img_path)
}
