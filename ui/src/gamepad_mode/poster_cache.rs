use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::imageops::FilterType;

use crate::assets::CachedImageHandle;

const POSTER_MAX_WIDTH: u32 = 720;
const CARD_ASPECT_RATIO: f32 = 16.0 / 10.0;
const CARD_FOCAL_ZOOM: f32 = 1.15;
const CARD_VERTICAL_CENTER: f32 = 0.40;

/// In-memory cache of decoded GPU poster textures (`Arc<RenderImage>`) for 16:10 carousel cards.
///
/// Eviction uses deterministic FIFO insertion order via `order` rather than arbitrary
/// `HashMap` iteration order so visible recently-loaded posters are not randomly churned.
#[derive(Default)]
pub struct PosterCache {
    handles: HashMap<String, CachedImageHandle>,
    order: VecDeque<String>,
    in_flight: HashSet<String>,
    failed: HashSet<String>,
    max_entries: usize,
}

impl PosterCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            handles: HashMap::new(),
            order: VecDeque::new(),
            in_flight: HashSet::new(),
            failed: HashSet::new(),
            max_entries: max_entries.max(8),
        }
    }

    pub fn get(&self, key: &str) -> Option<CachedImageHandle> {
        self.handles.get(key).cloned()
    }

    /// Returns `true` when `key` is already cached, currently decoding, or previously failed.
    pub fn is_known(&self, key: &str) -> bool {
        self.handles.contains_key(key)
            || self.in_flight.contains(key)
            || self.failed.contains(key)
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
    ///
    /// Evicts the oldest inserted entry when capacity is reached.
    pub fn finish_load(&mut self, key: &str, result: Option<CachedImageHandle>) {
        self.in_flight.remove(key);
        match result {
            Some(handle) => {
                if self.handles.contains_key(key) {
                    self.order.retain(|existing| existing != key);
                } else {
                    while self.handles.len() >= self.max_entries {
                        let Some(oldest_key) = self.order.pop_front() else {
                            break;
                        };
                        self.handles.remove(&oldest_key);
                    }
                }
                self.failed.remove(key);
                self.handles.insert(key.to_string(), handle);
                self.order.push_back(key.to_string());
            }
            None => {
                self.failed.insert(key.to_string());
            }
        }
    }

    pub fn clear(&mut self) {
        self.handles.clear();
        self.order.clear();
        self.in_flight.clear();
        self.failed.clear();
    }
}

/// Precomputed poster lookup entry for a single carousel card, built outside `render()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedPosterEntry {
    pub cache_key: String,
    pub image_path: Option<String>,
}

/// Cached mapping from `(is_installed, card_id)` to poster cache key and resolved image path.
///
/// Refreshed only when `LibraryEntity` changes so `GamepadShell::render()` performs zero
/// `std::fs::metadata()` syscalls on every frame.
#[derive(Debug, Default, Clone)]
pub struct PosterKeyCache {
    by_card: HashMap<(bool, String), CachedPosterEntry>,
}

impl PosterKeyCache {
    /// Rebuilds the cache from `(is_installed, card_id, game_id, image_path)` tuples using
    /// real filesystem metadata lookups.
    pub fn rebuild_from_items<'a>(
        &mut self,
        items: impl IntoIterator<Item = (bool, &'a str, &'a str, Option<&'a str>)>,
    ) {
        self.rebuild_with_stat(items, stat_file_meta);
    }

    /// Rebuilds the cache using an injectable metadata lookup so unit tests can assert that
    /// subsequent reads never re-stat files.
    pub fn rebuild_with_stat<'a, F>(
        &mut self,
        items: impl IntoIterator<Item = (bool, &'a str, &'a str, Option<&'a str>)>,
        mut stat_fn: F,
    ) where
        F: FnMut(&str) -> Option<(u64, u128)>,
    {
        self.by_card.clear();
        for (is_installed, card_id, game_id, image_path) in items {
            let cache_key = format_poster_cache_key_with_stat(game_id, image_path, &mut stat_fn);
            self.by_card.insert(
                (is_installed, card_id.to_string()),
                CachedPosterEntry {
                    cache_key,
                    image_path: image_path.map(str::to_string),
                },
            );
        }
    }

    /// Returns the precomputed poster entry without touching the filesystem.
    pub fn get(&self, is_installed: bool, card_id: &str) -> Option<&CachedPosterEntry> {
        self.by_card.get(&(is_installed, card_id.to_string()))
    }
}

fn stat_file_meta(path: &str) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((meta.len(), mtime_ns))
}

fn format_poster_cache_key_with_stat(
    game_id: &str,
    path: Option<&str>,
    stat_fn: &mut impl FnMut(&str) -> Option<(u64, u128)>,
) -> String {
    let Some(raw) = path.map(str::trim).filter(|p| !p.is_empty()) else {
        return format!("{game_id}|");
    };
    if let Some((len, mtime_ns)) = stat_fn(raw) {
        format!("{game_id}|{raw}|{len}:{mtime_ns}")
    } else {
        format!("{game_id}|{raw}")
    }
}

/// Builds a poster cache key that includes file length and modification timestamp so
/// in-place background image replacements (e.g. live CDN artwork refresh) invalidate stale posters.
pub fn build_poster_cache_key(game_id: &str, path: Option<&str>) -> String {
    format_poster_cache_key_with_stat(game_id, path, &mut stat_file_meta)
}

/// Computes a 16:10 upper-center focal crop `(x, y, crop_w, crop_h)` for wide card artwork
/// so cards emphasize the subject rather than duplicating the full-frame background stage.
pub fn compute_focal_card_crop(src_w: u32, src_h: u32) -> (u32, u32, u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (0, 0, 0, 0);
    }

    let src_wf = src_w as f32;
    let src_hf = src_h as f32;
    let (fit_w, fit_h) = if src_wf / src_hf > CARD_ASPECT_RATIO {
        (src_hf * CARD_ASPECT_RATIO, src_hf)
    } else {
        (src_wf, src_wf / CARD_ASPECT_RATIO)
    };

    let crop_w = ((fit_w / CARD_FOCAL_ZOOM).round() as u32).clamp(1, src_w);
    let crop_h = ((fit_h / CARD_FOCAL_ZOOM).round() as u32).clamp(1, src_h);

    let x = (src_w - crop_w) / 2;
    let desired_center_y = src_hf * CARD_VERTICAL_CENTER;
    let raw_y = (desired_center_y - (crop_h as f32) * 0.5)
        .round()
        .max(0.0) as u32;
    let y = raw_y.min(src_h.saturating_sub(crop_h));

    (x, y, crop_w, crop_h)
}

fn decode_image_to_render_handle(path: &Path) -> Option<CachedImageHandle> {
    let img = image::open(path).ok()?;
    let (crop_x, crop_y, crop_w, crop_h) = compute_focal_card_crop(img.width(), img.height());
    if crop_w == 0 || crop_h == 0 {
        return None;
    }
    let cropped = img.crop_imm(crop_x, crop_y, crop_w, crop_h);
    let resized = if cropped.width() > POSTER_MAX_WIDTH {
        let ratio = POSTER_MAX_WIDTH as f32 / cropped.width() as f32;
        let target_h = ((cropped.height() as f32) * ratio).round().max(1.0) as u32;
        cropped.resize_exact(POSTER_MAX_WIDTH, target_h, FilterType::Triangle)
    } else {
        cropped
    };
    let mut rgba = resized.to_rgba8();
    // GPUI RenderImage expects BGRA8 pixel layout.
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let frame = image::Frame::new(rgba);
    Some(Arc::new(gpui::RenderImage::new(vec![frame])))
}

/// Decodes, focal-crops to 16:10, and resizes a static background image (`<= 720px` wide) off the UI thread.
pub fn load_poster_blocking(background_image_path: Option<PathBuf>) -> Option<CachedImageHandle> {
    let img_path = background_image_path?;
    if img_path.as_os_str().is_empty() || !img_path.is_file() {
        return None;
    }
    decode_image_to_render_handle(&img_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focal_card_crop_handles_zero_dimensions() {
        assert_eq!(compute_focal_card_crop(0, 0), (0, 0, 0, 0));
        assert_eq!(compute_focal_card_crop(0, 1080), (0, 0, 0, 0));
        assert_eq!(compute_focal_card_crop(1920, 0), (0, 0, 0, 0));
    }

    #[test]
    fn focal_card_crop_focuses_upper_center_16_10_on_widescreen() {
        let (x, y, w, h) = compute_focal_card_crop(2560, 1440);
        assert!(x > 0 && x + w <= 2560);
        assert!(y + h <= 1440);
        assert!(w < 2560 && h < 1440, "focal zoom must crop tighter than full frame");

        let aspect = w as f32 / h as f32;
        assert!(
            (aspect - CARD_ASPECT_RATIO).abs() < 0.02,
            "expected ~1.6 aspect ratio, got {aspect}"
        );

        let crop_center_y = y as f32 + h as f32 * 0.5;
        assert!(
            crop_center_y < 1440.0 * 0.5,
            "upper-center crop center ({crop_center_y}) must sit above vertical midpoint"
        );
    }

    #[test]
    fn focal_card_crop_stays_within_bounds_for_portrait_and_square() {
        for (src_w, src_h) in [(1000, 1600), (1080, 1080), (4, 4), (1, 1)] {
            let (x, y, w, h) = compute_focal_card_crop(src_w, src_h);
            assert!(w >= 1 && h >= 1);
            assert!(x + w <= src_w, "x+w out of bounds for {src_w}x{src_h}");
            assert!(y + h <= src_h, "y+h out of bounds for {src_w}x{src_h}");
        }
    }

    fn dummy_handle() -> CachedImageHandle {
        let frame = image::Frame::new(image::RgbaImage::new(1, 1));
        Arc::new(gpui::RenderImage::new(vec![frame]))
    }

    #[test]
    fn finish_load_evicts_oldest_inserted_key_fifo() {
        // PosterCache enforces a minimum capacity of 8 entries. Run multiple key sets
        // so random HashMap iteration order reliably fails without FIFO tracking.
        for round in 0..20 {
            let mut cache = PosterCache::new(8);
            for i in 0..8 {
                let key = format!("r{round}_k{i}");
                assert!(cache.begin_load(&key));
                cache.finish_load(&key, Some(dummy_handle()));
            }

            let ninth = format!("r{round}_k8");
            assert!(cache.begin_load(&ninth));
            cache.finish_load(&ninth, Some(dummy_handle()));
            let oldest = format!("r{round}_k0");
            assert!(
                cache.get(&oldest).is_none(),
                "oldest key {oldest} must be evicted first"
            );
            for i in 1..=8 {
                let k = format!("r{round}_k{i}");
                assert!(cache.get(&k).is_some(), "{k} must remain cached");
            }
        }
    }

    #[test]
    fn poster_key_cache_updates_on_refresh_and_skips_stat_on_read() {
        use std::cell::Cell;

        let stat_calls = Cell::new(0usize);
        let mut cache = PosterKeyCache::default();
        let initial_items = vec![
            (true, "inst-1", "genshin", Some("/tmp/a.png")),
            (false, "hsr", "hsr", Some("/tmp/b.png")),
        ];
        cache.rebuild_with_stat(initial_items, |path| {
            stat_calls.set(stat_calls.get() + 1);
            if path == "/tmp/a.png" {
                Some((100, 1))
            } else {
                Some((200, 2))
            }
        });
        assert_eq!(stat_calls.get(), 2);

        // Repeated reads mimicking GamepadShell::render() must not invoke stat again.
        for _ in 0..5 {
            assert_eq!(
                cache.get(true, "inst-1").map(|e| e.cache_key.as_str()),
                Some("genshin|/tmp/a.png|100:1")
            );
            assert_eq!(
                cache.get(false, "hsr").map(|e| e.cache_key.as_str()),
                Some("hsr|/tmp/b.png|200:2")
            );
        }
        assert_eq!(stat_calls.get(), 2);

        // Refreshing after a library change recomputes keys and drops removed entries.
        let updated_items = vec![(true, "inst-1", "genshin", Some("/tmp/a.png"))];
        cache.rebuild_with_stat(updated_items, |_| {
            stat_calls.set(stat_calls.get() + 1);
            Some((150, 9))
        });
        assert_eq!(stat_calls.get(), 3);
        assert_eq!(
            cache.get(true, "inst-1").map(|e| e.cache_key.as_str()),
            Some("genshin|/tmp/a.png|150:9")
        );
        assert!(cache.get(false, "hsr").is_none());
    }
}
