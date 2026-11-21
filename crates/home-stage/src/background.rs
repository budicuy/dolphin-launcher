//! Non-GPUI background stage video transition state and bounded poster LRU eviction tracker.

use std::collections::{HashMap, VecDeque};

/// Maximum number of decoded first-frame video posters retained in memory.
pub const MAX_VIDEO_POSTER_CACHE: usize = 8;

/// Non-GPUI LRU eviction tracker and value store for cached background video posters.
#[derive(Debug, Clone)]
pub struct PosterLruCache<V> {
    capacity: usize,
    order: VecDeque<String>,
    entries: HashMap<String, V>,
}

impl<V> Default for PosterLruCache<V> {
    fn default() -> Self {
        Self::new(MAX_VIDEO_POSTER_CACHE)
    }
}

impl<V> PosterLruCache<V> {
    /// Creates an empty poster LRU cache bounded by `capacity`.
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

    /// Iterates over all retained values (useful for pointer-equality checks before retiring GPUI frames).
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.values()
    }

    /// Returns keys ordered from least-recently-used (front) to most-recently-used (back).
    pub fn keys_lru_order(&self) -> Vec<&str> {
        self.order.iter().map(String::as_str).collect()
    }
}

/// Action returned when switching the active background video path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoChangeAction {
    NoChange,
    ApplyCachedPoster {
        video_path: String,
        generation: u64,
        start_loop: bool,
    },
    DecodeVideo {
        video_path: String,
        generation: u64,
        poster_only: bool,
    },
    Cleared,
}

/// Action returned when toggling background pause state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PauseChangeAction {
    NoChange,
    PausedWithCachedPoster {
        video_path: String,
    },
    PausedDecodePoster {
        video_path: String,
        generation: u64,
    },
    PausedHoldFrame,
    ResumeLoop {
        video_path: String,
        generation: u64,
    },
    PausedIdle,
}

/// Non-GPUI state machine for background video generation, crossfade transition IDs, and pause state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundVideoState {
    video_path: Option<String>,
    transition_id: u64,
    video_generation: u64,
    paused: bool,
}

impl Default for BackgroundVideoState {
    fn default() -> Self {
        Self::new()
    }
}

impl BackgroundVideoState {
    pub fn new() -> Self {
        Self {
            video_path: None,
            transition_id: 1,
            video_generation: 0,
            paused: false,
        }
    }

    pub fn video_path(&self) -> Option<&str> {
        self.video_path.as_deref()
    }

    pub fn transition_id(&self) -> u64 {
        self.transition_id
    }

    pub fn video_generation(&self) -> u64 {
        self.video_generation
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Advances `transition_id` once a new first frame / cached poster becomes active.
    pub fn advance_transition(&mut self) -> u64 {
        self.transition_id = self.transition_id.wrapping_add(1);
        self.transition_id
    }

    /// Processes a background video selection change without touching GPUI or filesystem directly.
    pub fn begin_video_change(
        &mut self,
        video_path: Option<String>,
        path_is_file: bool,
        has_cached_poster: bool,
    ) -> VideoChangeAction {
        if self.video_path == video_path {
            return VideoChangeAction::NoChange;
        }

        self.video_path = video_path.clone();
        self.video_generation = self.video_generation.wrapping_add(1);

        match video_path {
            Some(vp) if path_is_file => {
                if has_cached_poster {
                    self.transition_id = self.transition_id.wrapping_add(1);
                    VideoChangeAction::ApplyCachedPoster {
                        video_path: vp,
                        generation: self.video_generation,
                        start_loop: !self.paused,
                    }
                } else {
                    VideoChangeAction::DecodeVideo {
                        video_path: vp,
                        generation: self.video_generation,
                        poster_only: self.paused,
                    }
                }
            }
            _ => VideoChangeAction::Cleared,
        }
    }

    /// Processes a pause/resume request without touching GPUI or filesystem directly.
    pub fn set_paused(
        &mut self,
        paused: bool,
        path_is_file: bool,
        has_video_frame: bool,
        has_cached_poster: bool,
    ) -> PauseChangeAction {
        if self.paused == paused {
            return PauseChangeAction::NoChange;
        }

        self.paused = paused;
        self.video_generation = self.video_generation.wrapping_add(1);

        if paused {
            if !has_video_frame
                && let Some(vp) = self.video_path.clone()
                && path_is_file
            {
                if has_cached_poster {
                    self.transition_id = self.transition_id.wrapping_add(1);
                    PauseChangeAction::PausedWithCachedPoster { video_path: vp }
                } else {
                    PauseChangeAction::PausedDecodePoster {
                        video_path: vp,
                        generation: self.video_generation,
                    }
                }
            } else if has_video_frame {
                PauseChangeAction::PausedHoldFrame
            } else {
                PauseChangeAction::PausedIdle
            }
        } else if let Some(vp) = self.video_path.clone()
            && path_is_file
        {
            PauseChangeAction::ResumeLoop {
                video_path: vp,
                generation: self.video_generation,
            }
        } else {
            PauseChangeAction::NoChange
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poster_lru_cache_evicts_least_recently_used_beyond_max_capacity() {
        assert_eq!(MAX_VIDEO_POSTER_CACHE, 8);
        let mut cache = PosterLruCache::default();

        for idx in 0..MAX_VIDEO_POSTER_CACHE {
            let evicted = cache.insert(format!("video_{idx}.webm"), idx);
            assert_eq!(evicted, None);
        }
        assert_eq!(cache.len(), 8);

        // Touch video_0 so video_1 becomes the least recently used entry
        assert_eq!(cache.get("video_0.webm"), Some(&0));

        let evicted = cache
            .insert("video_8.webm".to_string(), 8)
            .expect("9th insert must evict LRU");
        assert_eq!(evicted, ("video_1.webm".to_string(), 1));
        assert!(!cache.contains_key("video_1.webm"));
        assert!(cache.contains_key("video_0.webm"));
        assert!(cache.contains_key("video_8.webm"));
        assert_eq!(cache.len(), 8);

        // Re-inserting existing key updates value and promotes to MRU without evicting
        let reinsert_evicted = cache.insert("video_2.webm".to_string(), 200);
        assert_eq!(reinsert_evicted, None);
        assert_eq!(cache.peek("video_2.webm"), Some(&200));
        assert_eq!(cache.keys_lru_order().last().copied(), Some("video_2.webm"));
    }

    #[test]
    fn background_video_state_handles_missing_cached_and_paused_transitions() {
        let mut state = BackgroundVideoState::new();
        let initial_transition = state.transition_id();
        assert_eq!(initial_transition, 1);
        assert!(!state.is_paused());

        // Missing file clears active frame without advancing transition_id, while retaining video_path
        let missing = state.begin_video_change(Some("/missing.webm".into()), false, false);
        assert_eq!(missing, VideoChangeAction::Cleared);
        assert_eq!(state.video_path(), Some("/missing.webm"));
        assert_eq!(state.transition_id(), initial_transition);

        // Cached poster advances transition_id immediately
        let cached = state.begin_video_change(Some("/cached.webm".into()), true, true);
        assert_eq!(
            cached,
            VideoChangeAction::ApplyCachedPoster {
                video_path: "/cached.webm".into(),
                generation: state.video_generation(),
                start_loop: true,
            }
        );
        assert_eq!(state.transition_id(), initial_transition + 1);

        // Pausing when frame exists holds frame without decoding
        let paused = state.set_paused(true, true, true, true);
        assert_eq!(paused, PauseChangeAction::PausedHoldFrame);
        assert!(state.is_paused());

        // Switching to uncached video while paused requests poster_only decode
        let uncached_paused =
            state.begin_video_change(Some("/uncached.webm".into()), true, false);
        assert_eq!(
            uncached_paused,
            VideoChangeAction::DecodeVideo {
                video_path: "/uncached.webm".into(),
                generation: state.video_generation(),
                poster_only: true,
            }
        );

        // Resuming starts live loop
        let resumed = state.set_paused(false, true, true, false);
        assert_eq!(
            resumed,
            PauseChangeAction::ResumeLoop {
                video_path: "/uncached.webm".into(),
                generation: state.video_generation(),
            }
        );
    }
}
