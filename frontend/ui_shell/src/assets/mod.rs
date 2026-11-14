//! Asset source and LRU background artwork cache.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use gpui::{AssetSource, RenderImage, SharedString};
use rust_embed::RustEmbed;

/// Embedded asset provider packaging icons, fonts, and developer backgrounds.
#[derive(RustEmbed)]
#[folder = "../../assets"]
pub struct HyperxAssets;

/// Custom asset source implementing [`gpui::AssetSource`] via embedded resources.
#[derive(Clone, Copy, Debug, Default)]
pub struct HyperxAssetSource;

impl AssetSource for HyperxAssetSource {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let clean = path.strip_prefix('/').unwrap_or(path);
        if let Some(file) = HyperxAssets::get(clean) {
            return Ok(Some(file.data));
        }
        if let Some(stripped) = clean.strip_prefix("assets/")
            && let Some(file) = HyperxAssets::get(stripped)
        {
            return Ok(Some(file.data));
        }
        Ok(None)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let clean = path.strip_prefix('/').unwrap_or(path);
        let prefix = clean.strip_prefix("assets/").unwrap_or(clean);
        let mut results = Vec::new();
        for file in HyperxAssets::iter() {
            if prefix.is_empty() || file.starts_with(prefix) {
                results.push(SharedString::from(file.to_string()));
            }
        }
        Ok(results)
    }
}

/// Handle to a decoded and cached GPU-renderable background image.
pub type CachedImageHandle = Arc<RenderImage>;

/// Maximum width for proportional downscaling of cached background textures.
const MAX_DECODED_WIDTH: u32 = 1920;
/// Maximum height for proportional downscaling of cached background textures.
const MAX_DECODED_HEIGHT: u32 = 1080;

/// Bounded least-recently-used cache for game backdrop images.
///
/// Keeps active and recently selected artwork in memory while gracefully evicting
/// older textures to avoid unbounded RAM/VRAM growth.
pub struct BackgroundCache {
    capacity: usize,
    entries: HashMap<String, CachedImageHandle>,
    lru_order: VecDeque<String>,
}

impl BackgroundCache {
    /// Creates a new background cache with the specified entry capacity.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: HashMap::with_capacity(capacity),
            lru_order: VecDeque::with_capacity(capacity),
        }
    }

    /// Moves a key to the back of the LRU queue (most recently used).
    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.lru_order.iter().position(|k| k == key) {
            self.lru_order.remove(pos);
        }
        self.lru_order.push_back(key.to_string());
    }

    /// Retrieves a cached image handle and updates its LRU recency.
    pub fn get(&mut self, key: &str) -> Option<CachedImageHandle> {
        if let Some(handle) = self.entries.get(key).cloned() {
            self.touch(key);
            Some(handle)
        } else {
            None
        }
    }

    /// Inspects a cached image handle without altering LRU order.
    pub fn peek(&self, key: &str) -> Option<&CachedImageHandle> {
        self.entries.get(key)
    }

    /// Checks whether an entry exists in the cache.
    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Number of items currently stored in the cache.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the cache holds zero entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Maximum capacity of this cache.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Clears all entries from the cache.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.lru_order.clear();
    }

    /// Removes an entry by key if present.
    pub fn remove(&mut self, key: &str) -> Option<CachedImageHandle> {
        if let Some(pos) = self.lru_order.iter().position(|k| k == key) {
            self.lru_order.remove(pos);
        }
        self.entries.remove(key)
    }

    /// Inserts a pre-decoded [`CachedImageHandle`] into the cache, evicting the oldest entry if full.
    pub fn insert(&mut self, key: String, handle: CachedImageHandle) {
        if self.capacity == 0 {
            return;
        }
        if !self.entries.contains_key(&key) {
            while self.entries.len() >= self.capacity {
                if let Some(oldest) = self.lru_order.pop_front() {
                    self.entries.remove(&oldest);
                } else {
                    break;
                }
            }
        }
        self.entries.insert(key.clone(), handle);
        self.touch(&key);
    }

    /// Inserts or decodes an image from raw bytes, evicting the oldest entry if full.
    ///
    /// If `key` is already present, its recency is refreshed and the existing handle
    /// is returned. If decoding fails, an error is returned and existing cache entries
    /// remain untouched.
    pub fn insert_or_decode_bytes(
        &mut self,
        key: &str,
        bytes: &[u8],
    ) -> Result<CachedImageHandle, String> {
        if let Some(existing) = self.entries.get(key) {
            let handle = Arc::clone(existing);
            self.touch(key);
            return Ok(handle);
        }

        let render_image = decode_and_downscale_image(bytes)?;
        self.insert(key.to_string(), Arc::clone(&render_image));
        Ok(render_image)
    }
}

/// Pure CPU decoding and Full-HD downscaling into GPUI BGRA [`CachedImageHandle`].
pub fn decode_and_downscale_image(bytes: &[u8]) -> Result<CachedImageHandle, String> {
    let decoded = image::load_from_memory(bytes).map_err(|err| err.to_string())?;

    let scaled = if decoded.width() > MAX_DECODED_WIDTH || decoded.height() > MAX_DECODED_HEIGHT {
        decoded.thumbnail(MAX_DECODED_WIDTH, MAX_DECODED_HEIGHT)
    } else {
        decoded
    };

    let mut pixel_buffer = scaled.into_rgba8();
    // Convert to BGRA order expected by gpui GPU texture pipeline
    for pixel in pixel_buffer.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }

    let frame = image::Frame::new(pixel_buffer);
    Ok(Arc::new(RenderImage::new(vec![frame])))
}

impl Default for BackgroundCache {
    fn default() -> Self {
        Self::new(4)
    }
}
