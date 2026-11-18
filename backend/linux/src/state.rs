use std::collections::HashMap;
use std::sync::Arc;

use hyperx_domain::{builtin_catalog_entries, BackendEvent, InstallDetails, RunningState};

use crate::*;

/// Internal shared state of [`LinuxBackend`].
pub(crate) struct DownloadSlotCoordinator {
    pub(crate) max_concurrent: std::sync::atomic::AtomicUsize,
    pub(crate) notify: tokio::sync::Notify,
}

impl DownloadSlotCoordinator {
    pub(crate) fn new(max_concurrent: u32) -> Self {
        Self {
            max_concurrent: std::sync::atomic::AtomicUsize::new(max_concurrent.max(1) as usize),
            notify: tokio::sync::Notify::new(),
        }
    }

    pub(crate) fn set_max_concurrent(&self, max_concurrent: u32) {
        self.max_concurrent
            .store(max_concurrent.max(1) as usize, std::sync::atomic::Ordering::Release);
        self.notify.notify_waiters();
    }

    pub(crate) fn max_concurrent(&self) -> usize {
        self.max_concurrent
            .load(std::sync::atomic::Ordering::Acquire)
            .max(1)
    }
}

pub struct LinuxBackendInner {
    pub(crate) config: LinuxBackendConfig,
    pub(crate) store: LinuxConfigStore,
    pub(crate) presets_store: LinuxPresetsStore,
    pub(crate) schema: std::sync::Mutex<ConfigFileSchema>,
    pub(crate) presets: std::sync::Mutex<Vec<EnvPreset>>,
    pub(crate) subscribers: std::sync::Mutex<Vec<async_channel::Sender<BackendEvent>>>,
    pub(crate) running_state: std::sync::Mutex<RunningState>,
    pub(crate) connectivity: std::sync::Mutex<hyperx_domain::ConnectivityStatus>,
    pub(crate) active_launch_handle: std::sync::Mutex<Option<RunningProcessSession>>,
    pub(crate) runtime_manager: RuntimeManager,
    pub(crate) catalog_service: ProtonCatalogService,
    pub(crate) installer: RunnerInstallManager,
    pub(crate) queue: Arc<QueueCoordinator>,
    pub(crate) media_cache: media_cache::MediaCacheService,
    pub(crate) latest_versions: std::sync::Mutex<HashMap<String, String>>,
    pub(crate) runner_download_lock: Arc<tokio::sync::Mutex<()>>,
    pub(crate) download_slots: Arc<DownloadSlotCoordinator>,
    pub(crate) worker_pool: Arc<game_downloader::FairWorkerPool>,
    pub(crate) rate_limiter: Arc<game_downloader::SharedRateLimiter>,
    pub(crate) http: reqwest::Client,
    pub(crate) handle: tokio::runtime::Handle,
}

impl LinuxBackendInner {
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
    ) -> (Vec<hyperx_domain::InstallCard>, Option<InstallDetails>) {
        let mut lv = self
            .latest_versions
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        for (k, v) in &guard.latest_versions {
            lv.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let cards: Vec<hyperx_domain::InstallCard> = guard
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

    pub fn build_catalog(
        &self,
        cards: &[hyperx_domain::InstallCard],
        repos: &[game_manifest::PersistedRepoSpec],
    ) -> Vec<hyperx_domain::GameEntry> {
        let mut catalog = build_catalog_for_cards_and_repos(cards, repos);
        for entry in &mut catalog {
            let cached = self.media_cache.read_cached(&entry.id);
            if let Some(img) = cached.image_path {
                entry.banner_url = Some(img.to_string_lossy().into_owned());
            }
            if let Some(vid) = cached.video_path {
                entry.background_video_path = Some(vid.to_string_lossy().into_owned());
            }
        }
        catalog
    }
}

pub(crate) fn build_catalog_for_cards_and_repos(
    cards: &[hyperx_domain::InstallCard],
    repos: &[game_manifest::PersistedRepoSpec],
) -> Vec<hyperx_domain::GameEntry> {
    let mut catalog = builtin_catalog_entries();
    let reg = game_manifest::GameManifestRegistry::merge_repositories(repos);
    for spec in reg.all() {
        if let Some(existing) = catalog.iter_mut().find(|c| c.id == spec.game_id) {
            existing.title = spec.title.clone();
            if let Some(ref desc) = spec.description {
                existing.description = desc.clone();
            }
            if let Some(ref icon) = spec.icon_url {
                existing.icon_url = Some(icon.clone());
            }
            if let Some(ref banner) = spec.banner_url {
                existing.banner_url = Some(banner.clone());
            }
        } else {
            catalog.push(hyperx_domain::GameEntry {
                id: spec.game_id.clone(),
                title: spec.title.clone(),
                description: spec
                    .description
                    .clone()
                    .unwrap_or_else(|| "Custom repository game manifest.".to_string()),
                icon_url: spec.icon_url.clone(),
                banner_url: spec.banner_url.clone(),
                background_video_path: None,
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
    card: &mut hyperx_domain::InstallCard,
    cache: &media_cache::MediaCacheService,
) {
    let cached = cache.read_cached(&card.game_id);
    if let Some(img) = cached.image_path {
        card.background_path = Some(img.to_string_lossy().into_owned());
    }
    if let Some(vid) = cached.video_path {
        card.background_video_path = Some(vid.to_string_lossy().into_owned());
    }
}

pub(crate) fn apply_cached_media_to_details(
    details: &mut InstallDetails,
    cache: &media_cache::MediaCacheService,
) {
    let cached = cache.read_cached(&details.game_id);
    if let Some(img) = cached.image_path {
        details.banner_url = Some(img.to_string_lossy().into_owned());
    }
    if let Some(vid) = cached.video_path {
        details.background_video_path = Some(vid.to_string_lossy().into_owned());
    }
}

