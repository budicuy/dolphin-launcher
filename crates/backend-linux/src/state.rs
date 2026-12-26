use std::collections::HashMap;
use std::sync::Arc;

use dolphin_domain::{
    builtin_catalog_entries, BackendEvent, InstallDetails, InstallId, RunningState,
};

use crate::*;

fn running_state_rank(state: RunningState) -> u8 {
    match state {
        RunningState::Idle => 0,
        RunningState::Preparing => 1,
        RunningState::Launching => 2,
        RunningState::Running => 3,
    }
}

/// Computes the global aggregate [`RunningState`] across all active per-install sessions
/// using strict priority `Running > Launching > Preparing > Idle`.
pub(crate) fn aggregate_running_state(states: &HashMap<InstallId, RunningState>) -> RunningState {
    states
        .values()
        .copied()
        .max_by_key(|&s| running_state_rank(s))
        .unwrap_or(RunningState::Idle)
}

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
    pub(crate) running_installs: std::sync::Mutex<HashMap<InstallId, RunningState>>,
    pub(crate) connectivity: std::sync::Mutex<dolphin_domain::ConnectivityStatus>,
    pub(crate) active_launch_handles: std::sync::Mutex<HashMap<InstallId, RunningProcessSession>>,
    pub(crate) queue: Arc<QueueCoordinator>,
    pub(crate) media_cache: media_cache::MediaCacheService,
    pub(crate) manifest_registry: game_manifest::GameManifestRegistry,
    pub(crate) latest_versions: std::sync::Mutex<HashMap<String, String>>,
    pub(crate) preflight_sizes: std::sync::Mutex<HashMap<String, u64>>,
    pub(crate) download_slots: Arc<DownloadSlotCoordinator>,
    pub(crate) worker_pool: Arc<game_downloader::WorkerPool>,
    pub(crate) rate_limiter: Arc<game_downloader::SharedRateLimiter>,
    pub(crate) http: reqwest::Client,
    pub(crate) handle: tokio::runtime::Handle,
    pub(crate) proton_op_in_progress: std::sync::atomic::AtomicBool,
    pub(crate) proton_status: std::sync::Mutex<dolphin_domain::NativeProtonStatus>,
    pub(crate) hud_op_in_progress: std::sync::atomic::AtomicBool,
    pub(crate) hud_status: std::sync::Mutex<dolphin_domain::DolphinHudStatus>,
    pub(crate) app_update_op_in_progress: std::sync::atomic::AtomicBool,
    pub(crate) app_update_status: std::sync::Mutex<dolphin_domain::AppUpdateStatus>,
    pub(crate) cached_app_manifest: std::sync::Mutex<Option<dolphin_self_updater::ReleaseManifest>>,
    pub(crate) game_rules:
        Arc<std::sync::RwLock<dolphin_game_launcher::game_rules::GameRulesCatalog>>,
    pub(crate) sync_cache_lock: std::sync::Mutex<()>,
    pub(crate) nte_runtime_lock: tokio::sync::Mutex<()>,
    pub(crate) endfield_runtime_lock: tokio::sync::Mutex<()>,
    pub(crate) endfield_runtime_sources: crate::game_cdn::endfield_launcher::EndfieldRuntimeSources,
    pub(crate) xxmi_runtime: std::sync::Mutex<crate::ops::xxmi_ops::XxmiRuntimeState>,
    pub(crate) local_runtime_op_in_progress: std::sync::atomic::AtomicBool,
    pub(crate) local_runtime_cancel:
        std::sync::Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    pub(crate) local_runtime_state:
        std::sync::Mutex<crate::ops::local_runtime_ops::LocalRuntimeInnerState>,
    pub(crate) active_local_runtimes:
        std::sync::Mutex<HashMap<InstallId, crate::ops::local_runtime_ops::ActiveLocalRuntime>>,
    pub(crate) deferred_startup_sync_pending: std::sync::atomic::AtomicBool,
    pub(crate) startup_sync_tasks: std::sync::Mutex<Vec<tokio::task::AbortHandle>>,
}

impl LinuxBackendInner {
    pub(crate) fn current_game_rules(&self) -> dolphin_game_launcher::game_rules::GameRulesCatalog {
        self.game_rules
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn resolve_install_settings(
        &self,
        inst: &dolphin_storage::store::PersistedInstall,
    ) -> dolphin_domain::InstallSettings {
        if inst.is_local_game {
            return inst
                .settings
                .to_domain_for_game(&inst.id, &inst.game_id, &inst.executable_path);
        }
        let eval = self.current_game_rules().evaluate(
            &inst.game_id,
            dolphin_game_launcher::game_rules::RunnerKind::DolphinProton,
        );
        inst.settings.to_domain_for_game_with_defaults(
            &inst.id,
            &inst.game_id,
            &inst.executable_path,
            eval.default_wayland,
            eval.default_graphics_api,
        )
    }

    pub(crate) fn read_sync_cache<T>(&self, f: impl FnOnce(&fast_startup::StartupSyncCache) -> T) -> T {
        let _guard = self
            .sync_cache_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let cache = fast_startup::StartupSyncCache::load(&self.config.dirs.cache_dir);
        f(&cache)
    }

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

    pub(crate) fn defer_or_spawn_startup_sync(self: &Arc<Self>) -> bool {
        self.deferred_startup_sync_pending
            .store(true, std::sync::atomic::Ordering::Release);
        if crate::ops::proton_ops::is_backend_idle(self)
            && self
                .deferred_startup_sync_pending
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            crate::ops::library_ops::spawn_post_render_startup_sync(Arc::clone(self));
            return false;
        }
        true
    }

    /// Aborts any unfinished startup sync tasks and marks startup sync deferred if at least
    /// one in-flight task was cancelled, re-checking Idle to avoid lost-deferral races.
    pub(crate) fn abort_in_flight_startup_sync(self: &Arc<Self>) {
        let handles = {
            let mut tasks = self
                .startup_sync_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *tasks)
        };
        let mut aborted_any = false;
        for handle in handles {
            if !handle.is_finished() {
                handle.abort();
                aborted_any = true;
            }
        }
        if aborted_any {
            let _ = self.defer_or_spawn_startup_sync();
        }
    }

    /// Atomically updates per-install running state, recomputes the global aggregate
    /// `running_state`, and emits `InstallSessionsChanged` followed by `SessionChanged`.
    /// Aborts in-flight startup sync when leaving `Idle`, and spawns deferred startup sync
    /// when returning to `Idle`.
    pub(crate) fn set_install_running_state(self: &Arc<Self>, install_id: &str, state: RunningState) {
        let (prev_aggregate, snapshot, aggregate) = {
            let mut installs = self
                .running_installs
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if state == RunningState::Idle {
                installs.remove(install_id);
                self.active_local_runtimes
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .remove(install_id);
            } else {
                installs.insert(install_id.to_string(), state);
            }
            let aggregate = aggregate_running_state(&installs);
            let mut running_guard = self
                .running_state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let prev_aggregate = *running_guard;
            *running_guard = aggregate;
            (prev_aggregate, installs.clone(), aggregate)
        };
        let connectivity = *self
            .connectivity
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.emit(BackendEvent::InstallSessionsChanged(snapshot));
        self.emit(BackendEvent::SessionChanged {
            connectivity,
            running: aggregate,
        });
        if prev_aggregate == RunningState::Idle && aggregate != RunningState::Idle {
            self.abort_in_flight_startup_sync();
        } else if prev_aggregate != RunningState::Idle
            && aggregate == RunningState::Idle
            && self
                .deferred_startup_sync_pending
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            crate::ops::library_ops::spawn_post_render_startup_sync(Arc::clone(self));
        }
    }

    /// Removes the launch handle for `install_id` only if its `session_token` matches `token`,
    /// preventing stale exit callbacks from evicting a newer relaunched session handle.
    /// Returns `true` only when a matching handle was actually present and removed.
    pub(crate) fn remove_launch_handle_if_token(&self, install_id: &str, token: &str) -> bool {
        let mut handles = self
            .active_launch_handles
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let matches = handles
            .get(install_id)
            .and_then(|session| session.session_token())
            == Some(token);
        if matches {
            handles.remove(install_id);
            true
        } else {
            false
        }
    }

    /// Returns `true` if another active session (other than `excluding_install_id`) is currently
    /// running inside the same `wineprefix`.
    pub(crate) fn has_other_session_in_prefix(
        &self,
        excluding_install_id: &str,
        wineprefix: &str,
    ) -> bool {
        if wineprefix.is_empty() {
            return false;
        }
        {
            let handles = self
                .active_launch_handles
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let found_in_memory = handles.iter().any(|(id, session)| {
                id != excluding_install_id && session.wineprefix() == Some(wineprefix)
            });
            if found_in_memory {
                return true;
            }
        }
        load_all_live_sessions(
            &self.config.dirs.active_sessions_dir(),
            &self.config.dirs.active_session_file(),
        )
        .into_iter()
        .any(|(_, info)| {
            info.install_id != excluding_install_id
                && info.wineprefix.to_str() == Some(wineprefix)
        })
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
        let latest_versions = self
            .latest_versions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let preflight_sizes = self
            .preflight_sizes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        for entry in &mut catalog {
            if let Some(ver) = latest_versions.get(&entry.id)
                && !ver.trim().is_empty()
            {
                entry.latest_version = ver.clone();
            }
            if let Some(&size) = preflight_sizes.get(&entry.id)
                && size > 0
            {
                entry.download_size_bytes = size;
                entry.installed_size_bytes = size;
            }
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

    #[test]
    fn aggregate_running_state_respects_priority_running_over_launching_preparing_idle() {
        let mut states: HashMap<InstallId, RunningState> = HashMap::new();
        assert_eq!(aggregate_running_state(&states), RunningState::Idle);

        states.insert("a".to_string(), RunningState::Idle);
        assert_eq!(aggregate_running_state(&states), RunningState::Idle);

        states.insert("b".to_string(), RunningState::Preparing);
        assert_eq!(aggregate_running_state(&states), RunningState::Preparing);

        states.insert("c".to_string(), RunningState::Launching);
        assert_eq!(aggregate_running_state(&states), RunningState::Launching);

        states.insert("d".to_string(), RunningState::Running);
        assert_eq!(aggregate_running_state(&states), RunningState::Running);

        states.remove("d");
        assert_eq!(aggregate_running_state(&states), RunningState::Launching);

        states.remove("c");
        assert_eq!(aggregate_running_state(&states), RunningState::Preparing);

        states.remove("b");
        assert_eq!(aggregate_running_state(&states), RunningState::Idle);
    }

    #[test]
    fn remove_launch_handle_if_token_preserves_newer_handle_on_mismatch_and_removes_on_match() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let backend = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs.clone()))
            .expect("construct LinuxBackend");

        let info = PersistedSessionInfo {
            install_id: "hsr".to_string(),
            session_token: "tok-new".to_string(),
            pgid: None,
            wineprefix: tmp.path().join("pfx"),
            proton_path: std::path::PathBuf::new(),
            executable: std::path::PathBuf::from("/tmp/StarRail.exe"),
            tracked_child_exe: None,
        };
        let session = {
            let _guard = backend.inner.handle.enter();
            attach_persisted_session(
                info,
                dirs.active_session_file_for("hsr"),
                dolphin_domain::ConnectivityStatus::Online,
                |_| {},
            )
        };
        backend
            .inner
            .active_launch_handles
            .lock()
            .unwrap()
            .insert("hsr".to_string(), session);

        assert!(
            !backend
                .inner
                .remove_launch_handle_if_token("hsr", "tok-old"),
            "mismatched token must return false and preserve newer handle"
        );
        assert!(
            !backend
                .inner
                .remove_launch_handle_if_token("wuwa", "tok-new"),
            "mismatched install_id must return false"
        );
        assert_eq!(
            backend
                .inner
                .active_launch_handles
                .lock()
                .unwrap()
                .get("hsr")
                .and_then(|s| s.session_token()),
            Some("tok-new")
        );

        assert!(
            backend
                .inner
                .remove_launch_handle_if_token("hsr", "tok-new"),
            "matching token must remove handle and return true"
        );
        assert!(
            !backend
                .inner
                .active_launch_handles
                .lock()
                .unwrap()
                .contains_key("hsr")
        );
        assert!(
            !backend
                .inner
                .remove_launch_handle_if_token("hsr", "tok-new"),
            "subsequent removal after handle is gone must return false"
        );
    }
}

