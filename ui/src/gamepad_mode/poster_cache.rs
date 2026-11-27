use std::collections::HashMap;
use std::path::PathBuf;

/// Lightweight cache mapping poster/artwork paths to resolved display paths.
#[derive(Debug, Default)]
pub struct PosterCache {
    resolved: HashMap<String, Option<PathBuf>>,
    max_entries: usize,
}

impl PosterCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            resolved: HashMap::new(),
            max_entries: max_entries.max(8),
        }
    }

    pub fn resolve(&mut self, poster_path: Option<&str>) -> Option<PathBuf> {
        let raw = poster_path?.trim();
        if raw.is_empty() {
            return None;
        }
        if let Some(cached) = self.resolved.get(raw) {
            return cached.clone();
        }
        if self.resolved.len() >= self.max_entries
            && let Some(oldest_key) = self.resolved.keys().next().cloned()
        {
            self.resolved.remove(&oldest_key);
        }
        let path = PathBuf::from(raw);
        let valid = path.exists().then_some(path);
        self.resolved.insert(raw.to_string(), valid.clone());
        valid
    }

    pub fn clear(&mut self) {
        self.resolved.clear();
    }
}
