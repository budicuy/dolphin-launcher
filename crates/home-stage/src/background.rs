//! Non-GPUI background stage image transition state and bounded LRU eviction tracker.

use std::collections::{HashMap, VecDeque};

/// Maximum number of decoded background images retained in memory while idle so switching
/// across installed games is instant. Evicted down to 1 active image by `trim_for_low_power`
/// whenever a game starts running.
pub const MAX_BACKGROUND_IMAGE_CACHE: usize = 24;

/// Non-GPUI LRU eviction tracker and value store for cached background images.
#[derive(Debug, Clone)]
pub struct ImageLruCache<V> {
    capacity: usize,
    order: VecDeque<String>,
    entries: HashMap<String, V>,
}

impl<V> Default for ImageLruCache<V> {
    fn default() -> Self {
        Self::new(MAX_BACKGROUND_IMAGE_CACHE)
    }
}

impl<V> ImageLruCache<V> {
    /// Creates an empty image LRU cache bounded by `capacity`.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            order: VecDeque::with_capacity(capacity),
            entries: HashMap::with_capacity(capacity),
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Returns cached entry without updating LRU recency.
    pub fn peek(&self, key: &str) -> Option<&V> {
        self.entries.get(key)
    }

    /// Returns cached entry and marks `key` as most-recently-used.
    pub fn get(&mut self, key: &str) -> Option<&V> {
        if self.entries.contains_key(key) {
            self.touch_key(key);
            self.entries.get(key)
        } else {
            None
        }
    }

    /// Inserts or updates `key` as most-recently-used, returning any evicted `(key, value)` if capacity is full.
    pub fn insert(&mut self, key: String, value: V) -> Option<(String, V)> {
        if self.capacity == 0 {
            return Some((key, value));
        }

        if let Some(existing) = self.entries.get_mut(&key) {
            *existing = value;
            self.touch_key(&key);
            return None;
        }

        let evicted = if self.entries.len() >= self.capacity
            && let Some(oldest_key) = self.order.pop_front()
        {
            self.entries
                .remove(&oldest_key)
                .map(|old_val| (oldest_key, old_val))
        } else {
            None
        };

        self.order.push_back(key.clone());
        self.entries.insert(key, value);
        evicted
    }

    fn touch_key(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
            self.order.push_back(key.to_string());
        }
    }

    /// Retains at most `keep_key` in the cache, removing and returning all evicted `(key, value)` pairs.
    pub fn retain_only(&mut self, keep_key: Option<&str>) -> Vec<(String, V)> {
        let mut evicted = Vec::new();
        let mut retained_order = VecDeque::new();
        while let Some(key) = self.order.pop_front() {
            if keep_key == Some(key.as_str()) {
                retained_order.push_back(key);
            } else if let Some(val) = self.entries.remove(&key) {
                evicted.push((key, val));
            }
        }
        self.order = retained_order;
        evicted
    }

    /// Iterates over all retained values (useful for pointer-equality checks before retiring GPUI frames).
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.values()
    }

    /// Returns keys ordered from least-recently-used (front) to most-recently-used (back).
    pub fn keys_lru_order(&self) -> Vec<&str> {
        self.order.iter().map(String::as_str).collect()
    }
}

/// Action returned when switching the active background image path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackgroundChangeAction {
    NoChange,
    ApplyCachedImage {
        image_path: String,
    },
    DecodeImage {
        image_path: String,
        generation: u64,
    },
    Cleared,
}

/// Non-GPUI state machine for background image generation and crossfade transition IDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundImageState {
    image_path: Option<String>,
    transition_id: u64,
    generation: u64,
    has_loaded_or_pending_file: bool,
}

impl Default for BackgroundImageState {
    fn default() -> Self {
        Self::new()
    }
}

impl BackgroundImageState {
    /// Creates an idle background image state starting at `transition_id = 1` and `generation = 0`.
    pub fn new() -> Self {
        Self {
            image_path: None,
            transition_id: 1,
            generation: 0,
            has_loaded_or_pending_file: false,
        }
    }

    pub fn image_path(&self) -> Option<&str> {
        self.image_path.as_deref()
    }

    pub fn transition_id(&self) -> u64 {
        self.transition_id
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Advances `transition_id` once a newly decoded or cached image becomes active.
    pub fn advance_transition(&mut self) -> u64 {
        self.transition_id = self.transition_id.wrapping_add(1);
        self.transition_id
    }

    /// Processes a background image selection change without touching GPUI or filesystem directly.
    pub fn begin_image_change(
        &mut self,
        image_path: Option<String>,
        path_is_file: bool,
        has_cached_image: bool,
    ) -> BackgroundChangeAction {
        if self.image_path == image_path && (self.has_loaded_or_pending_file || !path_is_file) {
            return BackgroundChangeAction::NoChange;
        }

        self.image_path = image_path.clone();
        self.generation = self.generation.wrapping_add(1);

        match image_path {
            Some(path) if path_is_file => {
                self.has_loaded_or_pending_file = true;
                if has_cached_image {
                    self.transition_id = self.transition_id.wrapping_add(1);
                    BackgroundChangeAction::ApplyCachedImage { image_path: path }
                } else {
                    BackgroundChangeAction::DecodeImage {
                        image_path: path,
                        generation: self.generation,
                    }
                }
            }
            _ => {
                self.has_loaded_or_pending_file = false;
                BackgroundChangeAction::Cleared
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_lru_cache_evicts_least_recently_used_beyond_max_capacity() {
        assert_eq!(MAX_BACKGROUND_IMAGE_CACHE, 24);
        let mut cache = ImageLruCache::default();

        for idx in 0..MAX_BACKGROUND_IMAGE_CACHE {
            let evicted = cache.insert(format!("image_{idx}.webp"), idx);
            assert_eq!(evicted, None);
        }
        assert_eq!(cache.len(), MAX_BACKGROUND_IMAGE_CACHE);

        // Touch image_0 so image_1 becomes the least recently used entry
        assert_eq!(cache.get("image_0.webp"), Some(&0));

        let next_key = format!("image_{MAX_BACKGROUND_IMAGE_CACHE}.webp");
        let evicted = cache
            .insert(next_key.clone(), MAX_BACKGROUND_IMAGE_CACHE)
            .expect("insert beyond capacity must evict LRU");
        assert_eq!(evicted, ("image_1.webp".to_string(), 1));
        assert!(!cache.contains_key("image_1.webp"));
        assert!(cache.contains_key("image_0.webp"));
        assert!(cache.contains_key(&next_key));
        assert_eq!(cache.len(), MAX_BACKGROUND_IMAGE_CACHE);

        // Re-inserting existing key updates value and promotes to MRU without evicting
        let reinsert_evicted = cache.insert("image_2.webp".to_string(), 200);
        assert_eq!(reinsert_evicted, None);
        assert_eq!(cache.peek("image_2.webp"), Some(&200));
        assert_eq!(cache.keys_lru_order().last().copied(), Some("image_2.webp"));
    }

    #[test]
    fn image_lru_cache_retain_only_evicts_all_other_keys_and_preserves_order() {
        let mut cache = ImageLruCache::new(4);
        for idx in 0..4 {
            cache.insert(format!("image_{idx}.webp"), idx);
        }

        let evicted = cache.retain_only(Some("image_2.webp"));
        assert_eq!(evicted.len(), 3);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.keys_lru_order(), vec!["image_2.webp"]);
        assert_eq!(cache.peek("image_2.webp"), Some(&2));

        let evicted_all = cache.retain_only(None);
        assert_eq!(evicted_all, vec![("image_2.webp".to_string(), 2)]);
        assert!(cache.is_empty());
        assert!(cache.keys_lru_order().is_empty());
    }

    #[test]
    fn background_image_state_handles_same_cached_uncached_and_missing_transitions() {
        let mut state = BackgroundImageState::new();
        assert_eq!(state.transition_id(), 1);
        assert_eq!(state.generation(), 0);
        assert_eq!(state.image_path(), None);

        // Same None path -> NoChange
        assert_eq!(
            state.begin_image_change(None, false, false),
            BackgroundChangeAction::NoChange
        );
        assert_eq!(state.generation(), 0);

        // Missing file clears active frame without advancing transition_id, while retaining image_path
        let missing = state.begin_image_change(Some("/missing.webp".into()), false, false);
        assert_eq!(missing, BackgroundChangeAction::Cleared);
        assert_eq!(state.image_path(), Some("/missing.webp"));
        assert_eq!(state.transition_id(), 1);
        assert_eq!(state.generation(), 1);

        // Same missing path while still missing -> NoChange
        assert_eq!(
            state.begin_image_change(Some("/missing.webp".into()), false, false),
            BackgroundChangeAction::NoChange
        );

        // Cached image advances transition_id immediately
        let cached = state.begin_image_change(Some("/cached.webp".into()), true, true);
        assert_eq!(
            cached,
            BackgroundChangeAction::ApplyCachedImage {
                image_path: "/cached.webp".into(),
            }
        );
        assert_eq!(state.transition_id(), 2);
        assert_eq!(state.generation(), 2);

        // Same active path again -> NoChange
        assert_eq!(
            state.begin_image_change(Some("/cached.webp".into()), true, true),
            BackgroundChangeAction::NoChange
        );

        // Uncached image advances generation, keeps transition_id unchanged until decode finishes
        let uncached = state.begin_image_change(Some("/uncached.webp".into()), true, false);
        assert_eq!(
            uncached,
            BackgroundChangeAction::DecodeImage {
                image_path: "/uncached.webp".into(),
                generation: 3,
            }
        );
        assert_eq!(state.transition_id(), 2);
        assert_eq!(state.generation(), 3);

        // Advancing transition_id once decode completes
        assert_eq!(state.advance_transition(), 3);
        assert_eq!(state.transition_id(), 3);

        // Clearing back to None
        let cleared = state.begin_image_change(None, false, false);
        assert_eq!(cleared, BackgroundChangeAction::Cleared);
        assert_eq!(state.image_path(), None);
        assert_eq!(state.generation(), 4);
    }

    #[test]
    fn background_image_state_retries_decode_when_previously_missing_file_appears() {
        let mut state = BackgroundImageState::new();
        assert_eq!(
            state.begin_image_change(Some("/bg.webp".into()), false, false),
            BackgroundChangeAction::Cleared
        );

        let retry = state.begin_image_change(Some("/bg.webp".into()), true, false);
        assert_eq!(
            retry,
            BackgroundChangeAction::DecodeImage {
                image_path: "/bg.webp".into(),
                generation: 2,
            }
        );
    }
}
