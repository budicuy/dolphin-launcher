//! `dolphin-backend-linux`: Native Linux backend for Dolphin Gaming Launcher.

pub mod ops;
pub mod state;

pub use dolphin_game_cdn as game_cdn;
pub use dolphin_game_downloader as game_downloader;
pub use dolphin_game_import as game_import;
pub use dolphin_game_manifest as game_manifest;
pub use dolphin_media_cache as media_cache;
pub use dolphin_queue_engine as queue;
pub use dolphin_storage::fast_startup;

pub use dolphin_game_launcher::*;
pub use dolphin_game_manifest::*;
pub use dolphin_queue_engine::*;
pub use dolphin_storage::*;
pub use dolphin_wine_prefix::*;
pub use ops::*;
pub use state::LinuxBackendInner;

use state::DownloadSlotCoordinator;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;

use dolphin_backend_api::{BackendFuture, LauncherBackend};
use dolphin_domain::{
    builtin_catalog_entries, BackendError, BackendEvent, BootstrapSnapshot,
    CreateInstallRequest, ExternalTarget, GameAction, GlobalSettingsPatch,
    InstallDetails, InstallId, InstallSettingPatch, QueueCommand, QueueJob, RunningState,
    UninstallOptions,
};


/// Native Linux implementation of [`LauncherBackend`] providing direct `Dolphin Proton`
/// execution and atomic persistence.
pub struct LinuxBackend {
    pub(crate) inner: Arc<LinuxBackendInner>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for LinuxBackend {
    fn drop(&mut self) {
        let running_id = self.inner.queue.snapshot().running.map(|r| r.id);
        self.inner.queue.pause_all_for_shutdown();
        self.inner.download_slots.notify.notify_waiters();
        if let Some(ref rid) = running_id {
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
            while self.inner.queue.has_control(rid) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        let sessions: Vec<(InstallId, RunningProcessSession)> = {
            let mut handles = self
                .inner
                .active_launch_handles
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            handles.drain().collect()
        };
        let detached_prefixes: std::collections::HashSet<String> = sessions
            .iter()
            .filter(|(_, session)| !session.should_terminate_on_drop())
            .filter_map(|(_, session)| session.wineprefix().map(str::to_string))
            .collect();
        let mut attached_prefix_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for (_, session) in &sessions {
            if session.should_terminate_on_drop()
                && let Some(prefix) = session.wineprefix()
            {
                *attached_prefix_counts.entry(prefix.to_string()).or_insert(0) += 1;
            }
        }
        for (_, mut session) in sessions {
            if !session.should_terminate_on_drop() {
                continue;
            }
            let kill_wineserver = match session.wineprefix() {
                Some(prefix) => {
                    let remaining = attached_prefix_counts
                        .get_mut(prefix)
                        .map(|count| {
                            *count = count.saturating_sub(1);
                            *count
                        })
                        .unwrap_or(0);
                    remaining == 0 && !detached_prefixes.contains(prefix)
                }
                None => true,
            };
            session.terminate_with_wineserver(kill_wineserver);
        }
        if let Some(rt) = self.runtime.take() {
            if tokio::runtime::Handle::try_current().is_ok() {
                let _ = std::thread::spawn(move || drop(rt)).join();
            } else {
                drop(rt);
            }
        }
    }
}

impl LinuxBackend {
    /// Creates a new `LinuxBackend` with default configuration.
    pub fn new() -> Result<Self, BackendError> {
        Self::with_config(LinuxBackendConfig::default())
    }

    /// Creates a new `LinuxBackend` with the specified configuration.
    pub fn with_config(config: LinuxBackendConfig) -> Result<Self, BackendError> {
        Self::with_config_and_registry(config, game_manifest::GameManifestRegistry::from_builtin())
    }

    pub fn with_config_and_registry(
        config: LinuxBackendConfig,
        manifest_registry: game_manifest::GameManifestRegistry,
    ) -> Result<Self, BackendError> {
        Self::with_config_registry_and_endfield_sources(
            config,
            manifest_registry,
            game_cdn::endfield_launcher::EndfieldRuntimeSources::default(),
        )
    }

    #[doc(hidden)]
    pub fn with_config_registry_and_endfield_sources(
        config: LinuxBackendConfig,
        manifest_registry: game_manifest::GameManifestRegistry,
        endfield_runtime_sources: game_cdn::endfield_launcher::EndfieldRuntimeSources,
    ) -> Result<Self, BackendError> {
        // 1. Ensure mandatory directory layout
        config
            .dirs
            .ensure_base_directories()
            .map_err(|e| BackendError::Io(format!("Failed to create base directories: {e}")))?;

        // 2. Build bounded internal multi-thread Tokio runtime to limit idle worker/blocking threads.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(8)
            .thread_keep_alive(std::time::Duration::from_secs(5))
            .enable_all()
            .build()
            .map_err(|e| BackendError::Runtime(format!("Failed to build Tokio runtime: {e}")))?;

        let handle = runtime.handle().clone();

        // 3. Initialize config store and load or create config.json
        let store = LinuxConfigStore::from_dirs(&config.dirs);
        let load_res = store.load_or_init()?;
        let mut schema = load_res.schema;

        // Carry-over note 1: If default_install_dir or default_prefix_dir is empty,
        // populate them from XDG directories and persist so config.json and UI reflect them on first run.
        let mut changed = false;
        if schema.global.default_install_dir.trim().is_empty() {
            schema.global.default_install_dir =
                config.dirs.games_dir().to_string_lossy().to_string();
            changed = true;
        }
        if schema.global.default_prefix_dir.trim().is_empty() {
            schema.global.default_prefix_dir =
                config.dirs.prefixes_dir().to_string_lossy().to_string();
            changed = true;
        }
        if changed {
            store.save_atomic(&schema)?;
        }

        let http = default_http_client();
        let queue = Arc::new(QueueCoordinator::new());
        let media_cache = media_cache::MediaCacheService::new(config.dirs.media_cache_dir());

        let recovered_sessions = load_all_live_sessions(
            &config.dirs.active_sessions_dir(),
            &config.dirs.active_session_file(),
        );
        let mut initial_running_installs: std::collections::HashMap<InstallId, RunningState> =
            std::collections::HashMap::new();
        for (_, info) in &recovered_sessions {
            initial_running_installs.insert(info.install_id.clone(), RunningState::Running);
        }
        let initial_running_state = state::aggregate_running_state(&initial_running_installs);

        let initial_workers = schema.global.download_workers;
        let initial_speed_kbps = schema.global.max_download_speed_kbps;

        let update_layout = dolphin_self_updater::InstallLayout::resolve_from_env();
        if schema.global.update_channel.is_none()
            && let Some(meta) = dolphin_self_updater::read_install_meta(&update_layout.meta_file)
        {
            schema.global.update_channel = Some(meta.channel.into());
        }
        let initial_update_channel = schema.global.to_domain().update_channel;
        let build_info = dolphin_self_updater::BuildInfo::current();
        let current_exe = std::env::current_exe().unwrap_or_default();
        let (managed_install, unmanaged_reason) =
            match dolphin_self_updater::detect_install_manageability(&current_exe, &update_layout) {
                dolphin_self_updater::InstallManageability::Managed => (true, None),
                dolphin_self_updater::InstallManageability::Unmanaged(reason) => (false, Some(reason)),
            };
        let initial_launcher_changelog = ops::changelog_cache::load_cached_changelog(
            &ops::changelog_cache::launcher_changelog_cache_path(&config.dirs.cache_dir),
        );
        let initial_proton_changelog = ops::changelog_cache::load_cached_changelog(
            &ops::changelog_cache::proton_changelog_cache_path(&config.dirs.cache_dir),
        );
        let startup_sync_cache = fast_startup::StartupSyncCache::load(&config.dirs.cache_dir);
        let cached_app_download_size = startup_sync_cache
            .cached_app_update(
                initial_update_channel.as_str(),
                build_info.version,
                build_info.commit,
            )
            .and_then(|entry| entry.download_size_bytes);
        let initial_app_update = dolphin_domain::AppUpdateStatus {
            current_version: build_info.version.to_string(),
            current_commit: build_info.commit.to_string(),
            current_channel: build_info.channel.to_string(),
            channel: initial_update_channel,
            latest_version: None,
            latest_commit: None,
            update_available: false,
            is_channel_switch: false,
            release_notes: None,
            published_at: None,
            changelog_history: initial_launcher_changelog,
            latest_download_size_bytes: cached_app_download_size,
            managed_install,
            unmanaged_reason,
            operation: dolphin_domain::AppUpdateOperationState::Idle,
        };
        let initial_proton_status = dolphin_domain::NativeProtonStatus {
            changelog_history: initial_proton_changelog,
            latest_download_size_bytes: startup_sync_cache.cached_proton_download_size_bytes(),
            ..Default::default()
        };
        let initial_hud_status = dolphin_domain::DolphinHudStatus {
            latest_download_size_bytes: startup_sync_cache.cached_hud_download_size_bytes(),
            ..Default::default()
        };

        let initial_game_rules = Arc::new(std::sync::RwLock::new(
            ops::game_rules_ops::load_initial_game_rules_catalog(&config.dirs.cache_dir),
        ));
        let initial_xxmi_runtime = ops::xxmi_ops::XxmiRuntimeState::hydrate_from_disk_cache(&config.dirs);

        let inner = Arc::new(LinuxBackendInner {
            config,
            store,
            schema: std::sync::Mutex::new(schema),
            subscribers: std::sync::Mutex::new(Vec::new()),
            running_state: std::sync::Mutex::new(initial_running_state),
            running_installs: std::sync::Mutex::new(initial_running_installs),
            connectivity: std::sync::Mutex::new(dolphin_domain::ConnectivityStatus::Online),
            active_launch_handles: std::sync::Mutex::new(std::collections::HashMap::new()),
            queue,
            media_cache,
            manifest_registry,
            latest_versions: std::sync::Mutex::new(
                startup_sync_cache.cached_game_latest_versions().clone(),
            ),
            preflight_sizes: std::sync::Mutex::new(std::collections::HashMap::new()),
            download_slots: Arc::new(DownloadSlotCoordinator::new()),
            worker_pool: Arc::new(game_downloader::WorkerPool::new(initial_workers)),
            rate_limiter: Arc::new(game_downloader::SharedRateLimiter::new(initial_speed_kbps)),
            http,
            handle: handle.clone(),
            proton_op_in_progress: std::sync::atomic::AtomicBool::new(false),
            proton_status: std::sync::Mutex::new(initial_proton_status),
            hud_op_in_progress: std::sync::atomic::AtomicBool::new(false),
            hud_status: std::sync::Mutex::new(initial_hud_status),
            app_update_op_in_progress: std::sync::atomic::AtomicBool::new(false),
            app_update_status: std::sync::Mutex::new(initial_app_update),
            cached_app_manifest: std::sync::Mutex::new(None),
            game_rules: initial_game_rules,
            sync_cache_lock: std::sync::Mutex::new(()),
            nte_runtime_lock: tokio::sync::Mutex::new(()),
            endfield_runtime_lock: tokio::sync::Mutex::new(()),
            endfield_runtime_sources,
            xxmi_runtime: std::sync::Mutex::new(initial_xxmi_runtime),
            local_runtime_op_in_progress: std::sync::atomic::AtomicBool::new(false),
            local_runtime_cancel: std::sync::Mutex::new(None),
            local_runtime_state: std::sync::Mutex::new(
                ops::local_runtime_ops::LocalRuntimeInnerState::default(),
            ),
            active_local_runtimes: std::sync::Mutex::new(std::collections::HashMap::new()),
            deferred_startup_sync_pending: std::sync::atomic::AtomicBool::new(false),
            startup_sync_tasks: std::sync::Mutex::new(Vec::new()),
        });

        ops::local_runtime_ops::init_local_runtime_on_startup(&inner);

        if !recovered_sessions.is_empty() {
            struct RecoveredCallbackState {
                token: Option<String>,
                exited: bool,
            }
            let terminate_on_drop = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.global.resolved_after_launch() == dolphin_domain::AfterLaunchAction::KeepOpen
            };
            let _guard = handle.enter();
            for (session_file, info) in recovered_sessions {
                let cb_state = Arc::new(std::sync::Mutex::new(RecoveredCallbackState {
                    token: None,
                    exited: false,
                }));
                let cb_state_for_events = Arc::clone(&cb_state);
                let inner_for_events = Arc::clone(&inner);
                let install_id = info.install_id.clone();
                let event_install_id = install_id.clone();
                let recovered_local_runtime =
                    ops::local_runtime_ops::resolve_recovered_local_runtime(
                        &inner,
                        &install_id,
                        &info.proton_path,
                    );
                if let Some(active_rt) = recovered_local_runtime {
                    inner
                        .active_local_runtimes
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .insert(install_id.clone(), active_rt);
                }
                let session = attach_persisted_session_with_options(
                    info,
                    session_file,
                    dolphin_domain::ConnectivityStatus::Online,
                    terminate_on_drop,
                    move |event| {
                        if let BackendEvent::SessionChanged {
                            running,
                            connectivity,
                        } = event
                        {
                            *inner_for_events
                                .connectivity
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner()) = connectivity;
                            if running == RunningState::Idle {
                                let token_opt = {
                                    let mut st = cb_state_for_events
                                        .lock()
                                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                                    st.exited = true;
                                    st.token.clone()
                                };
                                if let Some(token) = token_opt
                                    && !inner_for_events
                                        .remove_launch_handle_if_token(&event_install_id, &token)
                                {
                                    return;
                                }
                            }
                            inner_for_events.set_install_running_state(&event_install_id, running);
                        } else {
                            inner_for_events.emit(event);
                        }
                    },
                );
                {
                    let mut st = cb_state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    st.token = session.session_token().map(str::to_string);
                    if !st.exited {
                        inner
                            .active_launch_handles
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .insert(install_id, session);
                    } else {
                        inner
                            .active_local_runtimes
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .remove(&install_id);
                    }
                }
            }
        }

        Ok(Self {
            inner,
            runtime: Some(runtime),
        })
    }

    fn block_on_backend<T: Send + 'static>(
        &self,
        fut: BackendFuture<Result<T, BackendError>>,
    ) -> Result<T, BackendError> {
        let handle = self.inner.handle.clone();
        if tokio::runtime::Handle::try_current().is_ok() {
            std::thread::spawn(move || handle.block_on(fut))
                .join()
                .map_err(|_| BackendError::Runtime("Backend bootstrap thread panicked".into()))?
        } else {
            handle.block_on(fut)
        }
    }

    /// Synchronously executes local initial `bootstrap()` and `select_install()` before opening
    /// the UI window so Frame 1 renders fully populated without empty-state flicker.
    pub fn bootstrap_initial_snapshot_blocking(
        &self,
    ) -> Result<(BootstrapSnapshot, Result<Option<InstallDetails>, BackendError>), BackendError>
    {
        let snapshot = self.block_on_backend(self.bootstrap_impl())?;
        let details_res = match snapshot.active_install_id.as_deref() {
            Some(install_id) => self
                .block_on_backend(self.select_install_impl(install_id))
                .map(Some),
            None => Ok(None),
        };
        Ok((snapshot, details_res))
    }

    /// Bridges asynchronous calls from the caller's executor (e.g. GPUI executor)
    /// into the internal Tokio runtime using an isolated `async_channel`.
    pub(crate) fn bridge<F, Fut, T>(&self, f: F) -> BackendFuture<Result<T, BackendError>>
    where
        F: FnOnce(Arc<LinuxBackendInner>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, BackendError>> + Send + 'static,
        T: Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        let (tx, rx) = async_channel::bounded(1);

        self.inner.handle.spawn(async move {
            let res = f(inner).await;
            let _ = tx.send(res).await;
        });

        Box::pin(async move {
            match rx.recv().await {
                Ok(res) => res,
                Err(_) => Err(BackendError::Runtime(
                    "Backend worker terminated or channel closed unexpectedly".to_string(),
                )),
            }
        })
    }

    #[doc(hidden)]
    pub fn test_enqueue_job_for_e2e(&self, job: QueueJob) {
        let inner = Arc::clone(&self.inner);
        self.inner
            .queue
            .enqueue(vec![job], &move |ev| inner.emit(ev));
    }
}

impl LauncherBackend for LinuxBackend {
    fn bootstrap(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
        self.bootstrap_impl()
    }

    fn select_install(&self, id: &str) -> BackendFuture<Result<InstallDetails, BackendError>> {
        self.select_install_impl(id)
    }

    fn add_install(
        &self,
        req: CreateInstallRequest,
    ) -> BackendFuture<Result<InstallId, BackendError>> {
        self.add_install_impl(req)
    }

    fn reorder_installs(
        &self,
        ordered_ids: Vec<InstallId>,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.reorder_installs_impl(ordered_ids)
    }

    fn update_install_setting(
        &self,
        id: &str,
        patch: InstallSettingPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.update_install_setting_impl(id, patch)
    }

    fn remove_install(
        &self,
        id: &str,
        opts: UninstallOptions,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.remove_install_impl(id, opts)
    }

    fn trigger_game_action(
        &self,
        install_id: &str,
        action: GameAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.trigger_game_action_impl(install_id, action)
    }

    fn resolve_game_preflight(
        &self,
        game_id: &str,
        install_dir: &str,
    ) -> BackendFuture<Result<dolphin_domain::GamePreflightInfo, BackendError>> {
        self.resolve_game_preflight_impl(game_id, install_dir)
    }

    fn verify_install(
        &self,
        install_id: &str,
        scope: dolphin_domain::VerifyScope,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.verify_install_impl(install_id, scope)
    }

    fn manage_optional_package(
        &self,
        install_id: &str,
        package_id: &str,
        action: dolphin_domain::OptionalPackAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.manage_optional_package_impl(install_id, package_id, action)
    }

    fn queue_command(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
        self.queue_command_impl(cmd)
    }

    fn delete_prefix(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
        self.delete_prefix_impl(prefix_name)
    }

    fn cached_storage_summary(&self) -> Vec<dolphin_domain::InstallStorageSummary> {
        self.cached_storage_summary_impl()
    }

    fn refresh_storage_summary(
        &self,
    ) -> BackendFuture<Result<Vec<dolphin_domain::InstallStorageSummary>, BackendError>> {
        self.refresh_storage_summary_impl()
    }

    fn relocate_game_prefix(
        &self,
        install_id: &str,
        new_prefix_dir: &str,
        mode: dolphin_domain::PrefixRelocateMode,
    ) -> BackendFuture<Result<InstallDetails, BackendError>> {
        self.relocate_game_prefix_impl(install_id, new_prefix_dir, mode)
    }

    fn update_install_path(
        &self,
        install_id: &str,
        new_install_dir: &str,
        new_executable_path: Option<&str>,
    ) -> BackendFuture<Result<InstallDetails, BackendError>> {
        self.update_install_path_impl(install_id, new_install_dir, new_executable_path)
    }

    fn delete_game_data_in_prefix(
        &self,
        prefix_name: &str,
        game_id: &str,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.delete_game_data_in_prefix_impl(prefix_name, game_id)
    }

    fn update_global_settings(
        &self,
        patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.update_global_settings_impl(patch)
    }

    fn open_external(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        self.open_external_impl(target)
    }

    fn check_proton_update(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::NativeProtonStatus, BackendError>> {
        self.check_proton_update_impl()
    }

    fn install_or_update_proton(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::NativeProtonStatus, BackendError>> {
        self.install_or_update_proton_impl()
    }

    fn repair_proton(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::NativeProtonStatus, BackendError>> {
        self.repair_proton_impl()
    }

    fn check_dolphin_hud_update(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::DolphinHudStatus, BackendError>> {
        self.check_dolphin_hud_update_impl()
    }

    fn install_or_update_dolphin_hud(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::DolphinHudStatus, BackendError>> {
        self.install_or_update_dolphin_hud_impl()
    }

    fn repair_dolphin_hud(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::DolphinHudStatus, BackendError>> {
        self.repair_dolphin_hud_impl()
    }

    fn delete_dolphin_hud(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::DolphinHudStatus, BackendError>> {
        self.delete_dolphin_hud_impl()
    }

    fn check_app_update(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::AppUpdateStatus, BackendError>> {
        self.check_app_update_impl()
    }

    fn install_app_update(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::AppUpdateStatus, BackendError>> {
        self.install_app_update_impl()
    }

    fn repair_app_update(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::AppUpdateStatus, BackendError>> {
        self.repair_app_update_impl()
    }

    fn request_restart_for_update(&self) -> BackendFuture<Result<(), BackendError>> {
        self.request_restart_for_update_impl()
    }

    fn get_shader_cache_info(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<dolphin_domain::ShaderCacheInfo, BackendError>> {
        self.get_shader_cache_info_impl(install_id)
    }

    fn open_shader_cache_dir(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>> {
        self.open_shader_cache_dir_impl(install_id)
    }

    fn clear_shader_cache(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<dolphin_domain::ShaderCacheInfo, BackendError>> {
        self.clear_shader_cache_impl(install_id)
    }

    fn search_game_artwork(
        &self,
        query: &str,
    ) -> BackendFuture<Result<Vec<dolphin_domain::ArtworkCandidate>, BackendError>> {
        let query = query.to_string();
        self.bridge(move |inner| async move {
            let api_key = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let trimmed = guard.global.steamgriddb_api_key.trim().to_string();
                (!trimmed.is_empty()).then_some(trimmed)
            };
            dolphin_local_game::search_game_artwork(
                &inner.http,
                &query,
                api_key.as_deref(),
                &dolphin_local_game::ArtworkSearchEndpoints::default(),
            )
            .await
        })
    }

    fn search_artwork_images(
        &self,
        query: &str,
        kind: dolphin_domain::ArtworkSearchKind,
    ) -> BackendFuture<Result<Vec<dolphin_domain::ArtworkImageOption>, BackendError>> {
        self.search_artwork_images_with_provider(query, kind, None)
    }

    fn search_artwork_images_with_provider(
        &self,
        query: &str,
        kind: dolphin_domain::ArtworkSearchKind,
        provider: Option<dolphin_domain::ArtworkProviderKind>,
    ) -> BackendFuture<Result<Vec<dolphin_domain::ArtworkImageOption>, BackendError>> {
        let query = query.to_string();
        self.bridge(move |inner| async move {
            let api_key = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let trimmed = guard.global.steamgriddb_api_key.trim().to_string();
                (!trimmed.is_empty()).then_some(trimmed)
            };
            dolphin_local_game::search_artwork_images_by_provider(
                &inner.http,
                &query,
                kind,
                provider,
                api_key.as_deref(),
                &dolphin_local_game::ArtworkSearchEndpoints::default(),
            )
            .await
        })
    }

    fn fetch_artwork_preview(&self, url: &str) -> BackendFuture<Result<String, BackendError>> {
        let url = url.to_string();
        self.bridge(move |inner| async move {
            let store =
                dolphin_local_game::LocalArtworkStore::new(inner.config.dirs.media_cache_dir());
            let path = store.fetch_preview_to_temp_cache(&inner.http, &url).await?;
            Ok(path.to_string_lossy().into_owned())
        })
    }

    fn get_xxmi_overview(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.get_xxmi_overview_impl()
    }

    fn set_xxmi_enabled(
        &self,
        enabled: bool,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.set_xxmi_enabled_impl(enabled)
    }

    fn set_xxmi_game_enabled(
        &self,
        game_id: &str,
        enabled: bool,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.set_xxmi_game_enabled_impl(game_id, enabled)
    }

    fn check_xxmi_updates(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.check_xxmi_updates_impl()
    }

    fn download_or_update_xxmi_package(
        &self,
        pkg: dolphin_domain::XxmiPackageId,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.download_or_update_xxmi_package_impl(pkg)
    }

    fn download_or_update_xxmi_package_with_options(
        &self,
        pkg: dolphin_domain::XxmiPackageId,
        clean_existing_user_data: bool,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.download_or_update_xxmi_package_with_options_impl(pkg, clean_existing_user_data)
    }

    fn delete_xxmi(
        &self,
        mode: dolphin_domain::XxmiDeleteMode,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.delete_xxmi_impl(mode)
    }

    fn delete_xxmi_package(
        &self,
        pkg: dolphin_domain::XxmiPackageId,
        mode: dolphin_domain::XxmiDeleteMode,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.delete_xxmi_package_impl(pkg, mode)
    }

    fn open_xxmi_mods_dir(&self, game_id: &str) -> BackendFuture<Result<(), BackendError>> {
        self.open_xxmi_mods_dir_impl(game_id)
    }

    fn download_or_update_nrmm(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.download_or_update_nrmm_impl()
    }

    fn launch_nrmm(&self) -> BackendFuture<Result<(), BackendError>> {
        self.launch_nrmm_impl()
    }

    fn set_nrmm_auto_launch(
        &self,
        enabled: bool,
    ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
        self.set_nrmm_auto_launch_impl(enabled)
    }

    fn get_local_runtime_overview(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.get_local_runtime_overview_impl()
    }

    fn refresh_local_runtime_releases(
        &self,
        variant: Option<dolphin_domain::ProtonVariant>,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.refresh_local_runtime_releases_impl(variant)
    }

    fn install_or_update_umu(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.install_or_update_umu_impl()
    }

    fn remove_umu(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.remove_umu_impl()
    }

    fn install_or_update_steamrt(
        &self,
        variant: dolphin_domain::SteamRtVariant,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.install_or_update_steamrt_impl(variant)
    }

    fn remove_steamrt(
        &self,
        variant: dolphin_domain::SteamRtVariant,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.remove_steamrt_impl(variant)
    }

    fn install_proton_release(
        &self,
        variant: dolphin_domain::ProtonVariant,
        tag: String,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.install_proton_release_impl(variant, tag)
    }

    fn remove_proton(
        &self,
        folder_name: String,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.remove_proton_impl(folder_name)
    }

    fn install_or_update_anticheat(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.install_or_update_anticheat_impl()
    }

    fn remove_anticheat(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.remove_anticheat_impl()
    }

    fn install_or_update_voices(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.install_or_update_voices_impl()
    }

    fn remove_voices(
        &self,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.remove_voices_impl()
    }

    fn cancel_local_runtime_operation(&self) -> BackendFuture<Result<(), BackendError>> {
        self.cancel_local_runtime_operation_impl()
    }

    fn open_local_runtime_dir(&self) -> BackendFuture<Result<(), BackendError>> {
        self.open_local_runtime_dir_impl()
    }

    fn update_local_runtime_settings(
        &self,
        settings: dolphin_domain::LocalRuntimeSettings,
    ) -> BackendFuture<Result<dolphin_domain::LocalRuntimeOverview, BackendError>> {
        self.update_local_runtime_settings_impl(settings)
    }

    fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent> {
        let (tx, rx) = async_channel::unbounded();
        let mut subs = self
            .inner
            .subscribers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        subs.push(tx);
        rx
    }
}

#[cfg(test)]
mod endfield_state_tests {
    use super::*;

    #[test]
    fn with_config_registry_and_endfield_sources_stores_custom_sources_and_unlocked_mutex() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let config = LinuxBackendConfig { dirs };
        let custom_url = "http://127.0.0.1:18999/hgshim.json".to_string();
        let sources = game_cdn::endfield_launcher::EndfieldRuntimeSources {
            hgshim_manifest_url: custom_url.clone(),
        };

        let backend = LinuxBackend::with_config_registry_and_endfield_sources(
            config,
            game_manifest::GameManifestRegistry::from_builtin(),
            sources,
        )
        .expect("construct LinuxBackend with custom endfield sources");

        assert_eq!(
            backend.inner.endfield_runtime_sources.hgshim_manifest_url,
            custom_url
        );
        assert!(backend.inner.endfield_runtime_lock.try_lock().is_ok());
    }

    #[test]
    fn sync_cache_helpers_serialize_read_and_atomic_update() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let config = LinuxBackendConfig { dirs };
        let backend = LinuxBackend::with_config(config).expect("construct LinuxBackend");

        let now = 1_700_000_000u64;
        backend.inner.update_sync_cache(|cache| {
            cache.mark_proton_synced(
                now,
                Some("GE-Proton9-25".to_string()),
                Some("Release notes".to_string()),
            );
            cache.mark_app_update_synced(
                now,
                fast_startup::CachedAppUpdateEntry {
                    channel: "stable".to_string(),
                    current_version: "1.0.0".to_string(),
                    current_commit: "abc1234".to_string(),
                    latest_version: Some("1.1.0".to_string()),
                    latest_commit: Some("def5678".to_string()),
                    release_notes: Some("Bug fixes".to_string()),
                    published_at: Some("2026-12-06T00:00:00Z".to_string()),
                    update_available: true,
                    is_channel_switch: false,
                    download_size_bytes: None,
                },
            );
        });

        let (should_sync_proton, cached_app) = backend.inner.read_sync_cache(|cache| {
            (
                cache.should_sync_proton(now + 60),
                cache.cached_app_update("stable", "1.0.0", "abc1234"),
            )
        });
        assert!(!should_sync_proton);
        let entry = cached_app.expect("cached app update entry should be persisted");
        assert_eq!(entry.latest_version.as_deref(), Some("1.1.0"));
        assert!(entry.update_available);

        // Verify persisted on disk by loading a fresh StartupSyncCache
        let reloaded = fast_startup::StartupSyncCache::load(&backend.inner.config.dirs.cache_dir);
        assert!(!reloaded.should_sync_proton(now + 60));
        assert_eq!(
            reloaded
                .cached_app_update("stable", "1.0.0", "abc1234")
                .and_then(|e| e.latest_version),
            Some("1.1.0".to_string())
        );
    }

    #[test]
    fn linux_backend_hydrates_cached_game_latest_versions_on_startup() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        std::fs::create_dir_all(&dirs.cache_dir).expect("create cache dir");
        std::fs::write(
            dirs.cache_dir.join("startup-cache-state.json"),
            r#"{"cached_game_latest_versions":{"wuwa":"9.9.9"}}"#,
        )
        .expect("write startup cache");

        let backend = LinuxBackend::with_config(LinuxBackendConfig { dirs })
            .expect("construct LinuxBackend");
        let lv = backend
            .inner
            .latest_versions
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        assert_eq!(lv.get("wuwa").map(String::as_str), Some("9.9.9"));
    }
}
