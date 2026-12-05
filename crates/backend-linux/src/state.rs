use std::collections::HashMap;
use std::sync::Arc;

use dolphin_domain::{builtin_catalog_entries, BackendEvent, InstallDetails, RunningState};

use crate::*;

/// Internal shared state of [`LinuxBackend`].
pub(crate) struct DownloadSlotCoordinator {
    pub(crate) notify: tokio::sync::Notify,
    pub(crate) execution_gate: Arc<tokio::sync::Semaphore>,
}

impl DownloadSlotCoordinator {
    pub(crate) fn new() -> Self {
        Self {
            notify: tokio::sync::Notify::new(),
            execution_gate: Arc::new(tokio::sync::Semaphore::new(1)),
        }
    }
}

pub struct LinuxBackendInner {
    pub(crate) config: LinuxBackendConfig,
    pub(crate) store: LinuxConfigStore,
    pub(crate) schema: std::sync::Mutex<ConfigFileSchema>,
    pub(crate) subscribers: std::sync::Mutex<Vec<async_channel::Sender<BackendEvent>>>,
    pub(crate) running_state: std::sync::Mutex<RunningState>,
    pub(crate) connectivity: std::sync::Mutex<dolphin_domain::ConnectivityStatus>,
    pub(crate) active_launch_handle: std::sync::Mutex<Option<RunningProcessSession>>,
    pub(crate) queue: Arc<QueueCoordinator>,
    pub(crate) media_cache: media_cache::MediaCacheService,
    pub(crate) manifest_registry: game_manifest::GameManifestRegistry,
    pub(crate) latest_versions: std::sync::Mutex<HashMap<String, String>>,
    pub(crate) download_slots: Arc<DownloadSlotCoordinator>,
    pub(crate) worker_pool: Arc<game_downloader::WorkerPool>,
    pub(crate) rate_limiter: Arc<game_downloader::SharedRateLimiter>,
    pub(crate) http: reqwest::Client,
    pub(crate) handle: tokio::runtime::Handle,
    pub(crate) proton_op_in_progress: std::sync::atomic::AtomicBool,
    pub(crate) proton_status: std::sync::Mutex<dolphin_domain::NativeProtonStatus>,
    pub(crate) app_update_op_in_progress: std::sync::atomic::AtomicBool,
    pub(crate) app_update_status: std::sync::Mutex<dolphin_domain::AppUpdateStatus>,
    pub(crate) cached_app_manifest: std::sync::Mutex<Option<dolphin_self_updater::ReleaseManifest>>,
    pub(crate) sync_cache_lock: std::sync::Mutex<()>,
    pub(crate) endfield_runtime_lock: tokio::sync::Mutex<()>,
    pub(crate) endfield_runtime_sources: crate::game_cdn::endfield_launcher::EndfieldRuntimeSources,
}

impl LinuxBackendInner {
    #[allow(dead_code)]
    pub(crate) fn read_sync_cache<T>(&self, f: impl FnOnce(&fast_startup::StartupSyncCache) -> T) -> T {
        let _guard = self
            .sync_cache_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let cache = fast_startup::StartupSyncCache::load(&self.config.dirs.cache_dir);
        f(&cache)
    }

    #[allow(dead_code)]
    pub(crate) fn update_sync_cache<T>(
        &self,
        f: impl FnOnce(&mut fast_startup::StartupSyncCache) -> T,
    ) -> T {
        let _guard = self
            .sync_cache_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut cache = fast_startup::StartupSyncCache::load(&self.config.dirs.cache_dir);
        let out = f(&mut cache);
        let _ = cache.save();
        out
    }

    pub(crate) fn emit(&self, event: BackendEvent) {
        let mut subs = self
            .subscribers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        subs.retain(|tx| !tx.is_closed());
        for tx in subs.iter() {
            let _ = tx.try_send(event.clone());
        }
    }

    pub fn sync_cards_and_selected_details(
        &self,
        guard: &ConfigFileSchema,
    ) -> (Vec<dolphin_domain::InstallCard>, Option<InstallDetails>) {
        let lv = self
            .latest_versions
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let cards: Vec<dolphin_domain::InstallCard> = guard
            .installs
            .iter()
            .map(|i| {
                let latest = lv
                    .get(&i.game_id)
                    .cloned()
                    .unwrap_or_else(|| i.installed_version.clone());
                let mut c = i.to_card(&latest);
                apply_cached_media_to_card(&mut c, &self.media_cache);
                c
            })
            .collect();
        let selected_details = guard
            .selected_install_id
            .as_deref()
            .and_then(|sid| guard.installs.iter().find(|i| i.id == sid))
            .map(|i| {
                let latest = lv
                    .get(&i.game_id)
                    .cloned()
                    .or_else(|| Some(i.installed_version.clone()));
                let mut d = i.to_details(latest);
                apply_cached_media_to_details(&mut d, &self.media_cache);
                d
            });
        (cards, selected_details)
    }

    pub fn build_catalog(&self, cards: &[dolphin_domain::InstallCard]) -> Vec<dolphin_domain::GameEntry> {
        let mut catalog = build_catalog_for_cards(cards, &self.manifest_registry);
        for entry in &mut catalog {
            let cached = self.media_cache.read_cached(&entry.id);
            if let Some(img) = cached.image_path {
                entry.background_image_path = Some(img.to_string_lossy().into_owned());
            }
        }
        catalog
    }
}

pub(crate) fn build_catalog_for_cards(
    cards: &[dolphin_domain::InstallCard],
    reg: &game_manifest::GameManifestRegistry,
) -> Vec<dolphin_domain::GameEntry> {
    let mut catalog = builtin_catalog_entries();
    for spec in reg.all() {
        if let Some(existing) = catalog.iter_mut().find(|c| c.id == spec.game_id) {
            existing.title = spec.title.clone();
            if let Some(ref desc) = spec.description {
                existing.description = desc.clone();
            }
            if let Some(ref icon) = spec.icon_url {
                existing.icon_url = Some(icon.clone());
            }
            existing.overview = spec.overview.clone();
        } else {
            catalog.push(dolphin_domain::GameEntry {
                id: spec.game_id.clone(),
                title: spec.title.clone(),
                description: spec
                    .description
                    .clone()
                    .unwrap_or_else(|| "Custom game manifest.".to_string()),
                icon_url: spec.icon_url.clone(),
                background_image_path: None,
                overview: spec.overview.clone(),
                latest_version: String::new(),
                installed: false,
                download_size_bytes: 0,
                installed_size_bytes: 0,
            });
        }
    }
    for entry in &mut catalog {
        entry.installed = cards.iter().any(|c| c.game_id == entry.id);
    }
    catalog
}

pub(crate) fn apply_cached_media_to_card(
    card: &mut dolphin_domain::InstallCard,
    cache: &media_cache::MediaCacheService,
) {
    if card.background_image_path.is_some() {
        return;
    }
    let cached = cache.read_cached(&card.game_id);
    if let Some(img) = cached.image_path {
        card.background_image_path = Some(img.to_string_lossy().into_owned());
    }
}

pub(crate) fn apply_cached_media_to_details(
    details: &mut InstallDetails,
    cache: &media_cache::MediaCacheService,
) {
    if details.background_image_path.is_some() {
        return;
    }
    let cached = cache.read_cached(&details.game_id);
    if let Some(img) = cached.image_path {
        details.background_image_path = Some(img.to_string_lossy().into_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_catalog_for_cards_populates_manifest_overview_metadata() {
        let reg = game_manifest::GameManifestRegistry::from_builtin();
        let catalog = build_catalog_for_cards(&[], &reg);
        for spec in reg.all() {
            let id = spec.game_id.as_str();
            let entry = catalog
                .iter()
                .find(|e| e.id == id)
                .unwrap_or_else(|| panic!("missing catalog entry {id}"));
            assert!(
                entry.overview.publisher.is_some(),
                "{id} should have overview.publisher"
            );
            assert!(
                entry.overview.links.website.is_some(),
                "{id} should have overview.links.website"
            );
        }
    }
}

