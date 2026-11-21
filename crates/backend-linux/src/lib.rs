//! `hyperx-backend-linux`: Native Linux backend for HyperX Gaming Launcher.

pub mod ops;
pub mod state;

pub use hyperx_cdn_kuro as kuro_cdn;
pub use hyperx_cdn_sophon as sophon;
pub use hyperx_game_downloader as game_downloader;
pub use hyperx_game_import as game_import;
pub use hyperx_game_manifest as game_manifest;
pub use hyperx_media_cache as media_cache;
pub use hyperx_queue_engine as queue;
pub use hyperx_storage::fast_startup;

pub use hyperx_game_launcher::*;
pub use hyperx_game_manifest::*;
pub use hyperx_presets::*;
pub use hyperx_proton_manager::*;
pub use hyperx_queue_engine::*;
pub use hyperx_steam_runtime::*;
pub use hyperx_storage::*;
pub use hyperx_wine_prefix::*;
pub use ops::*;
pub use state::LinuxBackendInner;

use state::DownloadSlotCoordinator;

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::path::Path;
use std::sync::Arc;

use hyperx_backend_api::{BackendFuture, LauncherBackend};
use hyperx_domain::{
    builtin_catalog_entries, AuthkeyMode, BackendError, BackendEvent, BootstrapSnapshot,
    CreateInstallRequest, EnvPreset, ExternalTarget, GameAction, GlobalSettingsPatch,
    InstallDetails, InstallId, InstallSettingPatch, JobId, QueueCommand, QueueJob, RunningState,
    SteamRuntimeId, UninstallOptions,
};


/// Native Linux implementation of [`LauncherBackend`] providing full Proton lifecycle,
/// runner downloading, UMU runtime management, and atomic persistence.
pub struct LinuxBackend {
    pub(crate) inner: Arc<LinuxBackendInner>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for LinuxBackend {
    fn drop(&mut self) {
        self.inner.queue.cancel_all();
        if let Some(mut session) = self
            .inner
            .active_launch_handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            session.terminate_if_attached();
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
        // 1. Ensure mandatory directory layout
        config
            .dirs
            .ensure_base_directories()
            .map_err(|e| BackendError::Io(format!("Failed to create base directories: {e}")))?;
        game_manifest::ensure_local_manifests_seeded(&config.dirs.manifests_dir())?;

        // 2. Build internal dedicated multi-thread Tokio runtime
        let runtime = tokio::runtime::Builder::new_multi_thread()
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
        let presets_store = LinuxPresetsStore::new(config.dirs.presets_file());
        let initial_presets = presets_store.load_or_seed()?;
        let queue = Arc::new(QueueCoordinator::new());
        let runtime_manager = RuntimeManager::new(
            config.dirs.clone(),
            config.steamrt3_archive_url.clone(),
            config.steamrt4_archive_url.clone(),
            http.clone(),
        )
        .with_queue(Arc::clone(&queue));
        let catalog_service = ProtonCatalogService::new(config.clone(), http.clone());
        let installer = RunnerInstallManager::new(config.dirs.clone(), http.clone());
        let media_cache = media_cache::MediaCacheService::new(config.dirs.media_cache_dir());

        let session_file = config.dirs.active_session_file();
        let recovered_session = PersistedSessionInfo::load_from_file(&session_file).and_then(|info| {
            if is_session_alive(&info) {
                Some(info)
            } else {
                PersistedSessionInfo::remove_file(&session_file);
                None
            }
        });
        let initial_running_state = if recovered_session.is_some() {
            RunningState::Running
        } else {
            RunningState::Idle
        };

        let initial_latest_versions = schema.latest_versions.clone();
        let initial_max_concurrent = schema.global.max_concurrent_downloads;
        let initial_workers = schema.global.download_workers;
        let initial_speed_kbps = schema.global.max_download_speed_kbps;
        let inner = Arc::new(LinuxBackendInner {
            config,
            store,
            presets_store,
            schema: std::sync::Mutex::new(schema),
            presets: std::sync::Mutex::new(initial_presets),
            subscribers: std::sync::Mutex::new(Vec::new()),
            running_state: std::sync::Mutex::new(initial_running_state),
            connectivity: std::sync::Mutex::new(hyperx_domain::ConnectivityStatus::Online),
            active_launch_handle: std::sync::Mutex::new(None),
            runtime_manager,
            catalog_service,
            installer,
            queue,
            media_cache,
            latest_versions: std::sync::Mutex::new(initial_latest_versions),
            runner_download_lock: Arc::new(tokio::sync::Mutex::new(())),
            download_slots: Arc::new(DownloadSlotCoordinator::new(initial_max_concurrent)),
            worker_pool: Arc::new(game_downloader::FairWorkerPool::new(initial_workers)),
            rate_limiter: Arc::new(game_downloader::SharedRateLimiter::new(initial_speed_kbps)),
            http,
            handle: handle.clone(),
        });

        if let Some(info) = recovered_session {
            let inner_for_events = Arc::clone(&inner);
            let _guard = handle.enter();
            let session = attach_persisted_session(
                info,
                session_file,
                hyperx_domain::ConnectivityStatus::Online,
                move |event| {
                    if let BackendEvent::SessionChanged {
                        running,
                        connectivity,
                    } = event
                    {
                        *inner_for_events
                            .running_state
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = running;
                        *inner_for_events
                            .connectivity
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = connectivity;
                    }
                    inner_for_events.emit(event);
                },
            );
            *inner
                .active_launch_handle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(session);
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
    ) -> BackendFuture<Result<hyperx_domain::GamePreflightInfo, BackendError>> {
        self.resolve_game_preflight_impl(game_id, install_dir)
    }

    fn check_game_updates(&self) -> BackendFuture<Result<(), BackendError>> {
        self.check_game_updates_impl()
    }

    fn verify_install(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>> {
        self.verify_install_impl(install_id)
    }

    fn update_optional_packages(
        &self,
        install_id: &str,
        package_ids: Vec<String>,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.update_optional_packages_impl(install_id, package_ids)
    }

    fn queue_command(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
        self.queue_command_impl(cmd)
    }

    fn install_runner(&self, version: &str) -> BackendFuture<Result<(), BackendError>> {
        self.install_runner_impl(version)
    }

    fn remove_runner(&self, version: &str) -> BackendFuture<Result<(), BackendError>> {
        self.remove_runner_impl(version)
    }

    fn install_steam_runtime(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        self.install_steam_runtime_impl(id)
    }

    fn repair_steam_runtime(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        self.repair_steam_runtime_impl(id)
    }

    fn uninstall_steam_runtime(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        self.uninstall_steam_runtime_impl(id)
    }

    fn delete_prefix(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
        self.delete_prefix_impl(prefix_name)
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

    fn save_env_preset(&self, preset: EnvPreset) -> BackendFuture<Result<(), BackendError>> {
        self.save_env_preset_impl(preset)
    }

    fn delete_env_preset(&self, preset_id: &str) -> BackendFuture<Result<(), BackendError>> {
        self.delete_env_preset_impl(preset_id)
    }

    fn copy_authkey(
        &self,
        install_id: &str,
        mode: AuthkeyMode,
    ) -> BackendFuture<Result<String, BackendError>> {
        self.copy_authkey_impl(install_id, mode)
    }

    fn open_external(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        self.open_external_impl(target)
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
