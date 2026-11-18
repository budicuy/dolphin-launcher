//! `hyperx-backend-linux`: Native Linux backend for HyperX Gaming Launcher.

pub mod fs_ops;
pub mod game_downloader;
pub mod game_manifest;
pub mod kuro_cdn;
pub mod launcher;
pub mod media_cache;
pub mod paths;
pub mod prefix;
pub mod presets;
pub mod proton_catalog;
pub mod proton_installer;
pub mod queue;
pub mod runtime;
pub mod sophon;
pub mod store;

pub use fs_ops::*;
pub use game_manifest::*;
pub use launcher::*;
pub use paths::*;
pub use prefix::*;
pub use presets::*;
pub use proton_catalog::*;
pub use proton_installer::*;
pub use queue::*;
pub use runtime::*;
pub use store::*;

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hyperx_backend_api::{BackendFuture, LauncherBackend};
use hyperx_domain::{
    builtin_catalog_entries, AddRepoRequest, AuthkeyMode, BackendError, BackendEvent,
    BootstrapSnapshot, CreateInstallRequest, EnvPreset, ExternalTarget, GameAction,
    GlobalSettingsPatch, InstallDetails, InstallId, InstallSettingPatch, JobId, PrefixEntryInfo,
    QueueCommand, QueueJob, RepoInfo, RunningState, SteamRuntimeId, UninstallOptions,
};

/// Internal shared state of [`LinuxBackend`].
struct DownloadSlotCoordinator {
    max_concurrent: std::sync::atomic::AtomicUsize,
    notify: tokio::sync::Notify,
}

impl DownloadSlotCoordinator {
    fn new(max_concurrent: u32) -> Self {
        Self {
            max_concurrent: std::sync::atomic::AtomicUsize::new(max_concurrent.max(1) as usize),
            notify: tokio::sync::Notify::new(),
        }
    }

    fn set_max_concurrent(&self, max_concurrent: u32) {
        self.max_concurrent
            .store(max_concurrent.max(1) as usize, std::sync::atomic::Ordering::Release);
        self.notify.notify_waiters();
    }

    fn max_concurrent(&self) -> usize {
        self.max_concurrent
            .load(std::sync::atomic::Ordering::Acquire)
            .max(1)
    }
}

struct LinuxBackendInner {
    config: LinuxBackendConfig,
    store: LinuxConfigStore,
    presets_store: LinuxPresetsStore,
    schema: std::sync::Mutex<ConfigFileSchema>,
    presets: std::sync::Mutex<Vec<EnvPreset>>,
    subscribers: std::sync::Mutex<Vec<async_channel::Sender<BackendEvent>>>,
    running_state: std::sync::Mutex<RunningState>,
    connectivity: std::sync::Mutex<hyperx_domain::ConnectivityStatus>,
    active_launch_handle: std::sync::Mutex<Option<RunningProcessSession>>,
    runtime_manager: RuntimeManager,
    catalog_service: ProtonCatalogService,
    installer: RunnerInstallManager,
    queue: Arc<QueueCoordinator>,
    media_cache: media_cache::MediaCacheService,
    latest_versions: std::sync::Mutex<HashMap<String, String>>,
    runner_download_lock: Arc<tokio::sync::Mutex<()>>,
    download_slots: Arc<DownloadSlotCoordinator>,
    worker_pool: Arc<game_downloader::FairWorkerPool>,
    rate_limiter: Arc<game_downloader::SharedRateLimiter>,
    http: reqwest::Client,
    handle: tokio::runtime::Handle,
}

impl LinuxBackendInner {
    fn emit(&self, event: BackendEvent) {
        let mut subs = self
            .subscribers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        subs.retain(|tx| !tx.is_closed());
        for tx in subs.iter() {
            let _ = tx.try_send(event.clone());
        }
    }
}

/// Native Linux implementation of [`LauncherBackend`] providing full Proton lifecycle,
/// runner downloading, UMU runtime management, and atomic persistence.
pub struct LinuxBackend {
    inner: Arc<LinuxBackendInner>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for LinuxBackend {
    fn drop(&mut self) {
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

    /// Bridges asynchronous calls from the caller's executor (e.g. GPUI executor)
    /// into the internal Tokio runtime using an isolated `async_channel`.
    fn bridge<F, Fut, T>(&self, f: F) -> BackendFuture<Result<T, BackendError>>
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
        self.bridge(move |inner| async move {
            // 1. Build immediate local snapshot
            let (
                installs,
                active_id_opt,
                install_settings,
                global_settings,
                prefixes,
                repositories,
                repo_specs,
            ) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());

                let mut global_settings = guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy());
                global_settings.runtime_ready =
                    matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);

                let mut installs = Vec::with_capacity(guard.installs.len());
                let mut settings_map = HashMap::with_capacity(guard.installs.len());
                let cached_latest = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone();

                for inst in &guard.installs {
                    let latest = cached_latest
                        .get(&inst.game_id)
                        .cloned()
                        .unwrap_or_else(|| inst.installed_version.clone());
                    let mut card = inst.to_card(&latest);
                    apply_cached_media_to_card(&mut card, &inner.media_cache);
                    installs.push(card);
                    settings_map.insert(
                        inst.id.clone(),
                        inst.settings.to_domain(&inst.id, &inst.executable_path),
                    );
                }

                let mut active_id = guard.selected_install_id.clone();
                if active_id.is_none() || !guard.installs.iter().any(|i| Some(&i.id) == active_id.as_ref())
                {
                    active_id = guard.installs.first().map(|i| i.id.clone());
                    if guard.selected_install_id != active_id {
                        guard.selected_install_id = active_id.clone();
                        let _ = inner.store.save_atomic(&guard);
                    }
                }

                let prefixes = list_prefixes_for_schema(&inner.config.dirs, &guard);
                let repositories: Vec<hyperx_domain::RepoEntry> =
                    guard.repositories.iter().map(|r| r.to_domain()).collect();
                let repo_specs = guard.repositories.clone();
                (
                    installs,
                    active_id,
                    settings_map,
                    global_settings,
                    prefixes,
                    repositories,
                    repo_specs,
                )
            };
            let active_install_id = active_id_opt;

            let catalog = build_catalog_for_cards_and_repos(&installs, &repo_specs);

            // Restore any interrupted game downloads into paused_jobs (no silent auto-download)
            let incomplete = game_downloader::load_incomplete_download_states(
                &inner.config.dirs.downloads_state_dir(),
            );
            if !incomplete.is_empty() {
                let paused_jobs: Vec<QueueJob> = incomplete
                    .into_iter()
                    .map(|st| QueueJob {
                        id: format!("game:{}", st.install_id),
                        install_id: st.install_id,
                        title: format!("{} ({})", st.game_id, st.target_version),
                        progress: 0.0,
                        bytes_downloaded: 0,
                        total_bytes: 0,
                        speed_bps: 0,
                    })
                    .collect();
                inner.queue.restore_paused_jobs(paused_jobs);
            }

            let (runners, _) = inner.catalog_service.load_cached_with_disk();
            let connectivity = *inner
                .connectivity
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let running_state = *inner
                .running_state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            let presets = inner
                .presets
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();

            let steam_runtimes = inner.runtime_manager.list_runtimes();

            let snapshot = BootstrapSnapshot {
                installs,
                active_install_id,
                queue: inner.queue.snapshot(),
                runners,
                repositories,
                catalog,
                install_settings,
                global_settings,
                presets,
                steam_runtimes,
                prefixes,
                connectivity,
                running_state,
            };

            // 2. Spawn non-blocking background synchronization tasks
            let inner_bg = Arc::clone(&inner);
            inner.handle.spawn(async move {
                // (a) Recalculate installed_size_bytes on disk if changed
                let mut size_changed = false;
                let (installs_to_check, selected_id) = {
                    let guard = inner_bg
                        .schema
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    (guard.installs.clone(), guard.selected_install_id.clone())
                };

                for inst in &installs_to_check {
                    let p = Path::new(&inst.install_path);
                    if p.exists() {
                        let size = calculate_dir_size_bytes(p);
                        if size != inst.installed_size_bytes {
                            let mut guard = inner_bg
                                .schema
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            if let Some(target) = guard.installs.iter_mut().find(|i| i.id == inst.id) {
                                target.installed_size_bytes = size;
                                size_changed = true;
                            }
                        }
                    }
                }

                if size_changed {
                    let (cards, selected_details) = {
                        let guard = inner_bg
                            .schema
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        let _ = inner_bg.store.save_atomic(&guard);
                        let lv = inner_bg
                            .latest_versions
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .clone();
                        let cards: Vec<_> = guard
                            .installs
                            .iter()
                            .map(|i| {
                                let latest = lv
                                    .get(&i.game_id)
                                    .cloned()
                                    .unwrap_or_else(|| i.installed_version.clone());
                                let mut c = i.to_card(&latest);
                                apply_cached_media_to_card(&mut c, &inner_bg.media_cache);
                                c
                            })
                            .collect();
                        let details = selected_id.as_ref().and_then(|sid| {
                            guard.installs.iter().find(|i| &i.id == sid).map(|i| {
                                let latest = lv
                                    .get(&i.game_id)
                                    .cloned()
                                    .unwrap_or_else(|| i.installed_version.clone());
                                let mut d = i.to_details(Some(latest));
                                apply_cached_media_to_details(&mut d, &inner_bg.media_cache);
                                d
                            })
                        });
                        (cards, details)
                    };
                    inner_bg.emit(BackendEvent::LibrarySynced(cards));
                    if let Some(details) = selected_details {
                        inner_bg.emit(BackendEvent::InstallSelected(details));
                    }
                }

                // (a2) Lightweight latest_version check for installed games (no media fetch, no full manifest)
                let (installed_game_ids, repos_bg) = {
                    let guard = inner_bg
                        .schema
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let gids: Vec<String> = guard
                        .installs
                        .iter()
                        .map(|i| i.game_id.clone())
                        .collect();
                    (gids, guard.repositories.clone())
                };
                if !installed_game_ids.is_empty() {
                    if let Ok(updated_files) = game_manifest::sync_manifests_from_github(
                        &inner_bg.http,
                        &inner_bg.config.dirs.manifests_dir(),
                    )
                    .await
                        && !updated_files.is_empty()
                    {
                        inner_bg.emit(BackendEvent::info_toast(format!(
                            "Manifest source updated from GitHub: {}",
                            updated_files.join(", ")
                        )));
                    }
                    let registry = game_manifest::GameManifestRegistry::load_from_dir(
                        &inner_bg.config.dirs.manifests_dir(),
                        &repos_bg,
                    );
                    let mut fetched = HashMap::new();
                    for gid in installed_game_ids {
                        if fetched.contains_key(&gid) {
                            continue;
                        }
                        if let Some(spec) = registry.get(&gid)
                            && let Ok(ver) =
                                resolve_latest_version_for_spec(&inner_bg.http, spec).await
                        {
                            fetched.insert(gid, ver);
                        }
                    }
                    if !fetched.is_empty() {
                        let (cards, selected_details) = {
                            let mut lv = inner_bg
                                .latest_versions
                                .lock()
                                .unwrap_or_else(|p| p.into_inner());
                            lv.extend(fetched);
                            let lv_clone = lv.clone();
                            drop(lv);

                            let mut guard = inner_bg
                                .schema
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            let mut emitted = None;
                            if guard.latest_versions != lv_clone {
                                guard.latest_versions = lv_clone.clone();
                                let _ = inner_bg.store.save_atomic(&guard);
                                let cards: Vec<_> = guard
                                    .installs
                                    .iter()
                                    .map(|i| {
                                        let latest = lv_clone
                                            .get(&i.game_id)
                                            .cloned()
                                            .unwrap_or_else(|| i.installed_version.clone());
                                        let mut c = i.to_card(&latest);
                                        apply_cached_media_to_card(&mut c, &inner_bg.media_cache);
                                        c
                                    })
                                    .collect();
                                let details = selected_id.as_ref().and_then(|sid| {
                                    guard.installs.iter().find(|i| &i.id == sid).map(|i| {
                                        let latest = lv_clone
                                            .get(&i.game_id)
                                            .cloned()
                                            .unwrap_or_else(|| i.installed_version.clone());
                                        let mut d = i.to_details(Some(latest));
                                        apply_cached_media_to_details(
                                            &mut d,
                                            &inner_bg.media_cache,
                                        );
                                        d
                                    })
                                });
                                emitted = Some((cards, details));
                            }
                            emitted
                        }
                        .unwrap_or_default();
                        if !cards.is_empty() {
                            inner_bg.emit(BackendEvent::LibrarySynced(cards));
                            if let Some(details) = selected_details {
                                inner_bg.emit(BackendEvent::InstallSelected(details));
                            }
                        }
                    }
                }

                // (b) Refresh remote Proton releases index (no auto-download on startup;
                //     first-run setup wizard schedules runtime & chosen Proton downloads)
                if let Ok((groups, _meta, conn)) =
                    inner_bg.catalog_service.refresh_remote(false).await
                {
                    inner_bg.emit(BackendEvent::RunnersSynced(groups));
                    let mut conn_guard = inner_bg
                        .connectivity
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if *conn_guard != conn {
                        *conn_guard = conn;
                        let running = *inner_bg
                            .running_state
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        inner_bg.emit(BackendEvent::SessionChanged {
                            connectivity: conn,
                            running,
                        });
                    }
                }
            });

            Ok(snapshot)
        })
    }

    fn select_install(&self, id: &str) -> BackendFuture<Result<InstallDetails, BackendError>> {
        let id = id.to_string();
        self.bridge(move |inner| async move {
            let details = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let inst = guard
                    .installs
                    .iter()
                    .find(|i| i.id == id)
                    .cloned()
                    .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

                guard.selected_install_id = Some(id.clone());
                let _ = inner.store.save_atomic(&guard);

                let latest = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get(&inst.game_id)
                    .cloned()
                    .or_else(|| Some(inst.installed_version.clone()));
                let mut details = inst.to_details(latest);
                apply_cached_media_to_details(&mut details, &inner.media_cache);
                details
            };

            inner.emit(BackendEvent::InstallSelected(details.clone()));
            Ok(details)
        })
    }

    fn add_install(
        &self,
        req: CreateInstallRequest,
    ) -> BackendFuture<Result<InstallId, BackendError>> {
        self.bridge(move |inner| async move {
            let game_id = req.game_id.trim().to_string();
            if game_id.is_empty() {
                return Err(BackendError::Validation(
                    "Game ID cannot be empty".to_string(),
                ));
            }

            let install_dir = req.install_dir.trim().to_string();
            if install_dir.is_empty() {
                return Err(BackendError::Validation(
                    "Install directory cannot be empty".to_string(),
                ));
            }

            let repos_snapshot = {
                inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .repositories
                    .clone()
            };
            let registry = game_manifest::GameManifestRegistry::load_from_dir(
                &inner.config.dirs.manifests_dir(),
                &repos_snapshot,
            );
            let spec_opt = registry.get(&game_id).cloned();

            let install_dir_path = PathBuf::from(&install_dir);

            let (exe_path, detected_version, installed_size_bytes) = if req.existing_install {
                let executable_rel = req.executable_path.trim();
                if executable_rel.is_empty() {
                    return Err(BackendError::Validation(
                        "Executable path cannot be empty".to_string(),
                    ));
                }
                let exe_path = if Path::new(executable_rel).is_absolute() {
                    PathBuf::from(executable_rel)
                } else {
                    install_dir_path.join(executable_rel)
                };
                if !exe_path.exists() {
                    return Err(BackendError::NotFound(format!(
                        "Executable not found at {}",
                        exe_path.display()
                    )));
                }
                let exe_path = if exe_path.file_name().and_then(|n| n.to_str()) == Some("Wuthering Waves.exe") {
                    if let Some(ref spec) = spec_opt {
                        let preferred = install_dir_path.join(&spec.executable_rel_path);
                        if preferred.is_file() {
                            preferred
                        } else {
                            exe_path
                        }
                    } else {
                        exe_path
                    }
                } else {
                    exe_path
                };
                let ver = detect_local_game_version(spec_opt.as_ref(), &install_dir_path)
                    .unwrap_or_else(|| "Imported".to_string());
                let size = calculate_dir_size_bytes(&install_dir_path);
                (exe_path, ver, size)
            } else {
                let spec = spec_opt.clone().ok_or_else(|| {
                    BackendError::Validation(format!(
                        "Direct download is not supported for '{game_id}'; use Import Existing instead"
                    ))
                })?;
                let preflight =
                    resolve_preflight_for_spec(&inner.http, &spec, &install_dir_path).await?;
                let mut required = preflight.required_disk_bytes;
                for opt in &preflight.optional_packages {
                    if req.selected_optional_packages.contains(&opt.id) {
                        required = required.saturating_add(opt.required_disk_bytes);
                    }
                }
                if preflight.available_disk_bytes < required {
                    return Err(BackendError::Validation(format!(
                        "Insufficient disk space at {} (required {} bytes, available {} bytes)",
                        install_dir_path.display(),
                        required,
                        preflight.available_disk_bytes
                    )));
                }
                let exe_path = install_dir_path.join(&spec.executable_rel_path);
                (exe_path, "0.0.0".to_string(), 0u64)
            };

            let (use_shared_prefix, default_pfx_dir, default_runner, default_bg_mode) = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                (
                    guard.global.use_shared_prefix,
                    PathBuf::from(&guard.global.default_prefix_dir),
                    guard.global.default_runner.clone(),
                    guard.global.default_background_mode.clone(),
                )
            };

            let prefix_path = if !req.prefix_dir.trim().is_empty() {
                PathBuf::from(req.prefix_dir.trim())
            } else {
                generate_unique_prefix_path(&default_pfx_dir, &game_id, use_shared_prefix)
            };

            std::fs::create_dir_all(&prefix_path).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to create prefix directory {}: {e}",
                    prefix_path.display()
                ))
            })?;

            let builtin = builtin_catalog_entries();
            let catalog_entry = builtin.into_iter().find(|e| e.id == game_id);
            let (display_name, icon_path, background_path) = match (&catalog_entry, &spec_opt) {
                (Some(entry), _) => (entry.title.clone(), entry.icon_url.clone(), entry.banner_url.clone()),
                (None, Some(spec)) => (spec.title.clone(), spec.icon_url.clone(), spec.banner_url.clone()),
                (None, None) => (game_id.clone(), None, None),
            };

            let runner_version = req
                .runner_version
                .filter(|r| !r.trim().is_empty())
                .unwrap_or(default_runner);

            let (preset_env_vars, preset_launch_args) = {
                let presets_guard = inner
                    .presets
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                resolve_preset(&presets_guard, &game_id, req.preset_id.as_deref())
                    .map(|p| (p.env_vars.clone(), p.launch_args.clone()))
                    .unwrap_or_default()
            };

            let (install_id, cards, mut details, install_settings, prefixes) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());

                let mut id = game_id.clone();
                let mut idx = 1;
                while guard.installs.iter().any(|i| i.id == id) {
                    id = format!("{game_id}-{idx}");
                    idx += 1;
                }

                let install = PersistedInstall {
                    id: id.clone(),
                    game_id: game_id.clone(),
                    display_name: display_name.clone(),
                    icon_path,
                    background_path,
                    installed_version: detected_version,
                    sort_order: guard.installs.len(),
                    install_path: install_dir_path.to_string_lossy().to_string(),
                    executable_path: exe_path.to_string_lossy().to_string(),
                    installed_size_bytes,
                    selected_optional_packages: req.selected_optional_packages.clone(),
                    settings: PersistedInstallSettings {
                        runner_version,
                        prefix_path: prefix_path.to_string_lossy().to_string(),
                        env_vars: preset_env_vars,
                        launch_args: preset_launch_args,
                        background_media_mode: default_bg_mode,
                        ..Default::default()
                    },
                };

                guard.installs.push(install.clone());
                if guard.selected_install_id.is_none() || !req.existing_install {
                    guard.selected_install_id = Some(id.clone());
                }
                inner.store.save_atomic(&guard)?;

                let latest_map = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone();
                let cards: Vec<_> = guard
                    .installs
                    .iter()
                    .map(|i| {
                        let lv = latest_map
                            .get(&i.game_id)
                            .cloned()
                            .unwrap_or_else(|| i.installed_version.clone());
                        let mut c = i.to_card(&lv);
                        apply_cached_media_to_card(&mut c, &inner.media_cache);
                        c
                    })
                    .collect();
                let details = install.to_details(
                    latest_map
                        .get(&install.game_id)
                        .cloned()
                        .or_else(|| Some(install.installed_version.clone())),
                );
                let install_settings = install.settings.to_domain(&id, &install.executable_path);
                let prefixes = list_prefixes_for_schema(&inner.config.dirs, &guard);
                (id, cards, details, install_settings, prefixes)
            };

            apply_cached_media_to_details(&mut details, &inner.media_cache);

            let catalog = build_catalog_for_cards_and_repos(&cards, &repos_snapshot);
            inner.emit(BackendEvent::LibrarySynced(cards));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            inner.emit(BackendEvent::InstallSelected(details));
            inner.emit(BackendEvent::InstallSettingsUpdated {
                install_id: install_id.clone(),
                settings: install_settings,
            });
            inner.emit(BackendEvent::PrefixesUpdated(prefixes));

            if let Some(ref spec) = spec_opt {
                spawn_media_sync_task(Arc::clone(&inner), spec.clone());
            }

            if !req.existing_install {
                if let Some(spec) = spec_opt {
                    spawn_game_download_task(
                        Arc::clone(&inner),
                        install_id.clone(),
                        spec,
                        game_downloader::GameDownloadMode::FreshInstall,
                        req.selected_optional_packages,
                    );
                }
                inner.emit(BackendEvent::info_toast(format!(
                    "Queued download for {display_name}"
                )));
            } else {
                if req.verify_on_import
                    && let Some(spec) = spec_opt
                {
                    spawn_game_download_task(
                        Arc::clone(&inner),
                        install_id.clone(),
                        spec,
                        game_downloader::GameDownloadMode::VerifyRepair,
                        req.selected_optional_packages,
                    );
                }
                inner.emit(BackendEvent::info_toast(format!(
                    "Imported {display_name}"
                )));
            }

            Ok(install_id)
        })
    }

    fn reorder_installs(
        &self,
        ordered_ids: Vec<InstallId>,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            let cards = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());

                for inst in &mut guard.installs {
                    if let Some(pos) = ordered_ids.iter().position(|id| id == &inst.id) {
                        inst.sort_order = pos;
                    }
                }
                guard.installs.sort_by_key(|i| i.sort_order);
                for (idx, inst) in guard.installs.iter_mut().enumerate() {
                    inst.sort_order = idx;
                }
                inner.store.save_atomic(&guard)?;

                guard
                    .installs
                    .iter()
                    .map(|i| i.to_card(&i.installed_version))
                    .collect()
            };

            inner.emit(BackendEvent::LibrarySynced(cards));
            Ok(())
        })
    }

    fn update_install_setting(
        &self,
        id: &str,
        patch: InstallSettingPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        let id = id.to_string();
        self.bridge(move |inner| async move {
            let (updated_settings, details_to_emit) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let inst = guard
                    .installs
                    .iter_mut()
                    .find(|i| i.id == id)
                    .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

                if let Some(p) = patch.executable_path {
                    inst.executable_path = p;
                }
                if let Some(a) = patch.launch_args {
                    inst.settings.launch_args = a;
                }
                if let Some(e) = patch.env_vars {
                    inst.settings.env_vars = e;
                }
                if let Some(r) = patch.runner_version {
                    inst.settings.runner_version = r;
                }
                if let Some(p) = patch.prefix_path {
                    inst.settings.prefix_path = p;
                }
                if let Some(b) = patch.enable_mangohud {
                    inst.settings.mangohud = b;
                }
                if let Some(b) = patch.enable_gamemode {
                    inst.settings.gamemode = b;
                }
                if let Some(b) = patch.enable_gamescope {
                    inst.settings.gamescope = b;
                }
                if let Some(a) = patch.gamescope_args {
                    inst.settings.gamescope_args = a;
                }
                if let Some(b) = patch.fps_unlock {
                    inst.settings.fps_unlock = b;
                }
                if let Some(f) = patch.target_fps {
                    inst.settings.target_fps = f;
                }
                if let Some(b) = patch.xxmi_enabled {
                    inst.settings.xxmi_enabled = b;
                }
                if let Some(p) = patch.xxmi_path {
                    inst.settings.xxmi_path = p;
                }
                if let Some(mode) = patch.background_media_mode {
                    inst.settings.background_media_mode = media_mode_to_str(mode);
                }

                let updated = inst.settings.to_domain(&inst.id, &inst.executable_path);
                let inst_details = inst.to_details(Some(inst.installed_version.clone()));

                let details = if guard.selected_install_id.as_deref() == Some(&id) {
                    Some(inst_details)
                } else {
                    None
                };

                inner.store.save_atomic(&guard)?;

                (updated, details)
            };

            inner.emit(BackendEvent::InstallSettingsUpdated {
                install_id: id,
                settings: updated_settings,
            });
            if let Some(details) = details_to_emit {
                inner.emit(BackendEvent::InstallSelected(details));
            }
            inner.emit(BackendEvent::info_toast("Installation settings saved"));

            Ok(())
        })
    }

    fn remove_install(
        &self,
        id: &str,
        opts: UninstallOptions,
    ) -> BackendFuture<Result<(), BackendError>> {
        let id = id.to_string();
        self.bridge(move |inner| async move {
            if !opts.acknowledged {
                return Err(BackendError::Validation(
                    "Uninstall operation must be acknowledged".to_string(),
                ));
            }

            let (removed_display_name, cards, next_details) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());

                let pos = guard
                    .installs
                    .iter()
                    .position(|i| i.id == id)
                    .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

                let target = guard.installs.remove(pos);

                // Collect other prefix paths for hard guard validation
                let other_prefixes: Vec<PathBuf> = guard
                    .installs
                    .iter()
                    .map(|i| PathBuf::from(&i.settings.prefix_path))
                    .collect();

                let default_prefix_dir = PathBuf::from(&guard.global.default_prefix_dir);
                let use_shared_prefix = guard.global.use_shared_prefix;

                // Handle prefix removal with strict hard guards
                if opts.delete_prefix {
                    let target_pfx = Path::new(&target.settings.prefix_path);
                    match validate_prefix_removal(
                        target_pfx,
                        use_shared_prefix,
                        &default_prefix_dir,
                        &other_prefixes,
                    ) {
                        Ok(()) => {
                            let _ = std::fs::remove_dir_all(target_pfx);
                        }
                        Err(_e) => {
                            // Hard guard triggered: prefix is shared or unsafe; keep intact on disk
                        }
                    }
                }

                // Handle game files removal
                if opts.delete_game_files {
                    let game_dir = Path::new(&target.install_path);
                    if is_safe_user_subdir_for_removal(game_dir) {
                        let _ = std::fs::remove_dir_all(game_dir);
                    }
                }

                // Maintain sort_order and selected_install_id consistency
                for (idx, inst) in guard.installs.iter_mut().enumerate() {
                    inst.sort_order = idx;
                }

                if guard.selected_install_id.as_deref() == Some(&id) {
                    guard.selected_install_id = guard.installs.first().map(|i| i.id.clone());
                }

                inner.store.save_atomic(&guard)?;

                let cards: Vec<_> = guard
                    .installs
                    .iter()
                    .map(|i| i.to_card(&i.installed_version))
                    .collect();
                let next_details = guard.selected_install_id.as_ref().and_then(|sid| {
                    guard
                        .installs
                        .iter()
                        .find(|i| &i.id == sid)
                        .map(|i| i.to_details(Some(i.installed_version.clone())))
                });

                (target.display_name, cards, next_details)
            };

            let catalog = build_catalog_for_cards(&cards);
            inner.emit(BackendEvent::LibrarySynced(cards));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            if let Some(details) = next_details {
                inner.emit(BackendEvent::InstallSelected(details));
            }
            inner.emit(BackendEvent::info_toast(format!(
                "Uninstalled {removed_display_name}"
            )));

            Ok(())
        })
    }

    fn trigger_game_action(
        &self,
        install_id: &str,
        action: GameAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.bridge(move |inner| async move {
            if matches!(
                action,
                GameAction::Update | GameAction::Download | GameAction::Pause | GameAction::Resume
            ) {
                let job_id = format!("game:{install_id}");
                return match action {
                    GameAction::Pause => {
                        let res = inner
                            .queue
                            .handle_command(QueueCommand::Pause(job_id), &|ev| inner.emit(ev));
                        inner.download_slots.notify.notify_waiters();
                        res
                    }
                    GameAction::Resume => {
                        resume_job_with_preempt(&inner, &job_id, &install_id)
                    }
                    GameAction::Update | GameAction::Download => {
                        let (inst, repos) = {
                            let guard = inner
                                .schema
                                .lock()
                                .unwrap_or_else(|p| p.into_inner());
                            let inst = guard
                                .installs
                                .iter()
                                .find(|i| i.id == install_id)
                                .cloned()
                                .ok_or_else(|| {
                                    BackendError::NotFound(format!("Install '{install_id}' not found"))
                                })?;
                            (inst, guard.repositories.clone())
                        };
                        let registry =
                            game_manifest::GameManifestRegistry::load_from_dir(
                                &inner.config.dirs.manifests_dir(),
                                &repos,
                            );
                        let spec = registry.get(&inst.game_id).cloned().ok_or_else(|| {
                            BackendError::Validation(format!(
                                "Update/Download not supported for '{}'",
                                inst.game_id
                            ))
                        })?;
                        let selected =
                            game_downloader::load_managed_manifest(Path::new(&inst.install_path))
                                .map(|m| m.selected_components)
                                .unwrap_or_default();
                        let mode = if action == GameAction::Update {
                            game_downloader::GameDownloadMode::Update
                        } else {
                            game_downloader::GameDownloadMode::FreshInstall
                        };
                        spawn_media_sync_task(Arc::clone(&inner), spec.clone());
                        spawn_game_download_task(
                            Arc::clone(&inner),
                            install_id,
                            spec,
                            mode,
                            selected,
                        );
                        Ok(())
                    }
                    _ => Ok(()),
                };
            }

            if action == GameAction::Cancel {
                let job_id = format!("game:{install_id}");
                if inner.queue.is_active(&job_id) {
                    return inner
                        .queue
                        .handle_command(QueueCommand::Cancel(job_id), &|ev| inner.emit(ev));
                }
                let active_session = inner
                    .active_launch_handle
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                let session_file = inner.config.dirs.active_session_file();
                let had_session = if let Some(mut session) = active_session {
                    session.terminate();
                    true
                } else if let Some(info) = PersistedSessionInfo::load_from_file(&session_file) {
                    terminate_session_processes(&info);
                    PersistedSessionInfo::remove_file(&session_file);
                    true
                } else {
                    false
                };

                if had_session {
                    *inner
                        .running_state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = RunningState::Idle;
                    let connectivity = *inner
                        .connectivity
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    inner.emit(BackendEvent::SessionChanged {
                        connectivity,
                        running: RunningState::Idle,
                    });
                    inner.emit(BackendEvent::info_toast("Game session ended"));
                    return Ok(());
                }
                return Err(BackendError::Validation(
                    "No active game session to end".to_string(),
                ));
            }
            if action != GameAction::Launch {
                return Err(BackendError::Validation(format!(
                    "Unsupported game action {action:?}"
                )));
            }

            // Ensure no concurrent game launch is running and claim Preparing atomically
            {
                let mut state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "A game is already running or preparing to launch".to_string(),
                    ));
                }
                *state = RunningState::Preparing;
            }
            struct LaunchStateResetGuard {
                inner: Arc<LinuxBackendInner>,
                armed: bool,
            }
            impl Drop for LaunchStateResetGuard {
                fn drop(&mut self) {
                    if self.armed {
                        *self
                            .inner
                            .running_state
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = RunningState::Idle;
                    }
                }
            }
            let mut launch_reset_guard = LaunchStateResetGuard {
                inner: Arc::clone(&inner),
                armed: true,
            };

            let (inst, exit_after_launch) = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let inst = guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Install '{install_id}' not found"))
                    })?;
                (inst, guard.global.exit_after_launch)
            };

            // Resolve runner directory
            let runner_version = inst.settings.runner_version.trim();
            if runner_version.is_empty() {
                return Err(BackendError::Validation(
                    "Runner version is not configured for this game".to_string(),
                ));
            }

            let proton_path = if Path::new(runner_version).is_absolute()
                && Path::new(runner_version).exists()
            {
                PathBuf::from(runner_version)
            } else {
                let mut found = None;
                for group in &["Proton-GE", "UMU-Proton", "Proton-CachyOS", "DW-Proton"] {
                    let candidate = inner
                        .config
                        .dirs
                        .runners_dir()
                        .join(group)
                        .join(runner_version);
                    if candidate.exists() {
                        found = Some(candidate);
                        break;
                    }
                }
                if found.is_none() {
                    let candidate = inner.config.dirs.runners_dir().join(runner_version);
                    if candidate.exists() {
                        found = Some(candidate);
                    }
                }
                found.ok_or_else(|| {
                    BackendError::NotFound(format!(
                        "Runner '{runner_version}' not found in runners directory {}",
                        inner.config.dirs.runners_dir().display()
                    ))
                })?
            };

            // Mandatory Steam Runtime validation before launching any game
            let prefer_rt4 = std::fs::read_to_string(proton_path.join("toolmanifest.vdf"))
                .map(|c| !c.contains("1628350"))
                .unwrap_or(true);
            let steamrt_entry_point = inner.runtime_manager.resolve_entry_point(prefer_rt4)?;

            // Build default environment variables (mangohud, gamemode, fps_unlock/target_fps, xxmi)
            // and override with user env_vars
            let mut env_map = BTreeMap::new();

            // Auto-mount game directory in steamrt container when located outside $HOME (e.g. /mnt/...)
            let exe_path_obj = Path::new(&inst.executable_path);
            if let Some(game_parent) = exe_path_obj.parent() {
                let in_home = std::env::var_os("HOME")
                    .filter(|h| !h.is_empty())
                    .map(PathBuf::from)
                    .is_some_and(|home| game_parent.starts_with(&home));
                if !in_home {
                    let mount_target = Path::new(&inst.install_path);
                    let mount_path = if mount_target.exists() {
                        mount_target
                    } else {
                        game_parent
                    };
                    env_map.insert(
                        "STEAM_COMPAT_MOUNTS".to_string(),
                        mount_path.to_string_lossy().to_string(),
                    );
                }
            }

            if inst.settings.mangohud {
                env_map.insert("MANGOHUD".to_string(), "1".to_string());
            }
            if inst.settings.gamemode {
                env_map.insert("GAMEMODERUN".to_string(), "1".to_string());
            }
            if inst.settings.fps_unlock {
                env_map.insert("DXVK_FRAME_RATE".to_string(), "0".to_string());
            } else if inst.settings.target_fps > 0 {
                env_map.insert(
                    "DXVK_FRAME_RATE".to_string(),
                    inst.settings.target_fps.to_string(),
                );
            }
            if inst.settings.xxmi_enabled {
                env_map.insert("XXMI_ENABLE".to_string(), "1".to_string());
                if !inst.settings.xxmi_path.is_empty() {
                    env_map.insert("XXMI_PATH".to_string(), inst.settings.xxmi_path.clone());
                }
            }

            let user_pairs = parse_env_vars(&inst.settings.env_vars)?;
            for (k, v) in user_pairs {
                env_map.insert(k, v);
            }
            let env_pairs: Vec<(String, String)> = env_map.into_iter().collect();

            let args = parse_launch_args(&inst.settings.launch_args)?;
            let executable = PathBuf::from(&inst.executable_path);
            if !executable.exists() {
                return Err(BackendError::NotFound(format!(
                    "Executable not found at {}",
                    executable.display()
                )));
            }

            let working_dir = executable
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf();
            let prefix_dir = PathBuf::from(&inst.settings.prefix_path);
            if prefix_dir.as_os_str().is_empty() {
                return Err(BackendError::Validation(
                    "Prefix directory cannot be empty".to_string(),
                ));
            }
            let wineprefix = resolve_effective_wineprefix(&prefix_dir);

            if !proton_path.join("proton").exists() {
                return Err(BackendError::NotFound(format!(
                    "Proton binary not found in runner directory {}",
                    proton_path.display()
                )));
            }

            let plan = LaunchPlan {
                steamrt_entry_point,
                executable,
                working_dir,
                wineprefix,
                proton_path,
                args,
                env_pairs,
                exit_after_launch,
            };

            let connectivity = *inner
                .connectivity
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            let inner_for_events = Arc::clone(&inner);
            let exited_install_id = inst.id.clone();
            let session_file = inner.config.dirs.active_session_file();
            let handle = spawn_and_track_game(
                inst.id.clone(),
                session_file,
                plan,
                connectivity,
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
                    if running == RunningState::Idle {
                        spawn_refresh_install_size_task(
                            Arc::clone(&inner_for_events),
                            exited_install_id.clone(),
                        );
                    }
                }
                inner_for_events.emit(event);
            })?;
            launch_reset_guard.armed = false;

            *inner
                .active_launch_handle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);

            Ok(())
        })
    }

    fn resolve_game_preflight(
        &self,
        game_id: &str,
        install_dir: &str,
    ) -> BackendFuture<Result<hyperx_domain::GamePreflightInfo, BackendError>> {
        let game_id = game_id.trim().to_string();
        let install_dir = PathBuf::from(install_dir.trim());
        self.bridge(move |inner| async move {
            let repos = {
                inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .repositories
                    .clone()
            };
            let registry = game_manifest::GameManifestRegistry::load_from_dir(
                &inner.config.dirs.manifests_dir(),
                &repos,
            );
            let (available, total) = game_downloader::disk_space_for_path(&install_dir).unwrap_or((0, 0));
            let Some(spec) = registry.get(&game_id).cloned() else {
                return Ok(hyperx_domain::GamePreflightInfo {
                    game_id,
                    latest_version: String::new(),
                    supports_direct_download: false,
                    download_size_bytes: 0,
                    required_disk_bytes: 0,
                    available_disk_bytes: available,
                    total_disk_bytes: total,
                    optional_packages: Vec::new(),
                });
            };
            resolve_preflight_for_spec(&inner.http, &spec, &install_dir).await
        })
    }

    fn check_game_updates(&self) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            if let Ok(updated_files) = game_manifest::sync_manifests_from_github(
                &inner.http,
                &inner.config.dirs.manifests_dir(),
            )
            .await
                && !updated_files.is_empty()
            {
                inner.emit(BackendEvent::info_toast(format!(
                    "Manifest source updated from GitHub: {}",
                    updated_files.join(", ")
                )));
            }
            let (repos, specs_to_sync) = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                let repos = guard.repositories.clone();
                let reg = game_manifest::GameManifestRegistry::load_from_dir(
                    &inner.config.dirs.manifests_dir(),
                    &repos,
                );
                let specs: Vec<_> = reg.all().into_iter().cloned().collect();
                (repos, specs)
            };

            let mut updated_versions = HashMap::new();
            for spec in &specs_to_sync {
                if let Ok(ver) = resolve_latest_version_for_spec(&inner.http, spec).await {
                    updated_versions.insert(spec.game_id.clone(), ver);
                }
                spawn_media_sync_task(Arc::clone(&inner), spec.clone());
            }

            {
                let mut lv = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                lv.extend(updated_versions.clone());
            }

            let (cards, selected_details) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                let lv = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone();
                if guard.latest_versions != lv {
                    guard.latest_versions = lv.clone();
                    let _ = inner.store.save_atomic(&guard);
                }
                let cards: Vec<_> = guard
                    .installs
                    .iter()
                    .map(|i| {
                        let latest = lv
                            .get(&i.game_id)
                            .cloned()
                            .unwrap_or_else(|| i.installed_version.clone());
                        let mut c = i.to_card(&latest);
                        apply_cached_media_to_card(&mut c, &inner.media_cache);
                        c
                    })
                    .collect();
                let sel = guard
                    .selected_install_id
                    .as_deref()
                    .and_then(|aid| guard.installs.iter().find(|i| i.id == aid))
                    .map(|inst| {
                        let latest = lv
                            .get(&inst.game_id)
                            .cloned()
                            .or_else(|| Some(inst.installed_version.clone()));
                        let mut d = inst.to_details(latest);
                        apply_cached_media_to_details(&mut d, &inner.media_cache);
                        d
                    });
                (cards, sel)
            };

            let mut catalog = build_catalog_for_cards_and_repos(&cards, &repos);
            for entry in &mut catalog {
                if let Some(ver) = updated_versions.get(&entry.id) {
                    entry.latest_version = ver.clone();
                }
            }

            inner.emit(BackendEvent::LibrarySynced(cards));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            if let Some(details) = selected_details {
                inner.emit(BackendEvent::InstallSelected(details));
            }
            inner.emit(BackendEvent::info_toast("Checked for game updates"));
            Ok(())
        })
    }

    fn verify_install(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.bridge(move |inner| async move {
            let (inst, repos) = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                let inst = guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .cloned()
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Install '{install_id}' not found"))
                    })?;
                (inst, guard.repositories.clone())
            };
            let registry = game_manifest::GameManifestRegistry::load_from_dir(
                &inner.config.dirs.manifests_dir(),
                &repos,
            );
            let spec = registry.get(&inst.game_id).cloned().ok_or_else(|| {
                BackendError::Validation(format!(
                    "Verification is not supported for '{}'",
                    inst.game_id
                ))
            })?;
            let selected_components = game_downloader::load_managed_manifest(Path::new(&inst.install_path))
                .map(|m| m.selected_components)
                .unwrap_or_default();

            spawn_media_sync_task(Arc::clone(&inner), spec.clone());
            spawn_game_download_task(
                Arc::clone(&inner),
                install_id,
                spec,
                game_downloader::GameDownloadMode::VerifyRepair,
                selected_components,
            );
            inner.emit(BackendEvent::info_toast(format!(
                "Queued verification for {}",
                inst.display_name
            )));
            Ok(())
        })
    }

    fn update_optional_packages(
        &self,
        install_id: &str,
        packages: Vec<String>,
    ) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.bridge(move |inner| async move {
            let (inst, repos, updated_details) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                let inst = guard
                    .installs
                    .iter_mut()
                    .find(|i| i.id == install_id)
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Install '{install_id}' not found"))
                    })?;
                inst.selected_optional_packages = packages.clone();
                let inst_clone = inst.clone();
                let repos = guard.repositories.clone();
                inner.store.save_atomic(&guard)?;
                let latest = inner
                    .latest_versions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get(&inst_clone.game_id)
                    .cloned();
                let mut details = inst_clone.to_details(latest);
                apply_cached_media_to_details(&mut details, &inner.media_cache);
                (inst_clone, repos, details)
            };

            let registry = game_manifest::GameManifestRegistry::load_from_dir(
                &inner.config.dirs.manifests_dir(),
                &repos,
            );
            let spec = registry.get(&inst.game_id).cloned().ok_or_else(|| {
                BackendError::Validation(format!(
                    "Optional pack management is not supported for '{}'",
                    inst.game_id
                ))
            })?;

            inner.emit(BackendEvent::InstallSelected(updated_details));
            spawn_game_download_task(
                Arc::clone(&inner),
                install_id,
                spec,
                game_downloader::GameDownloadMode::VerifyRepair,
                packages,
            );
            inner.emit(BackendEvent::info_toast(format!(
                "Queued optional pack sync for {}",
                inst.display_name
            )));
            Ok(())
        })
    }

    fn queue_command(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            if let QueueCommand::Resume(ref job_id) = cmd
                && let Some(install_id) = job_id.strip_prefix("game:")
            {
                return resume_job_with_preempt(&inner, job_id, install_id);
            }
            let notify_slots = matches!(
                cmd,
                QueueCommand::Pause(_) | QueueCommand::Cancel(_) | QueueCommand::Prioritize(_)
            );
            let res = inner
                .queue
                .handle_command(cmd, &|ev| inner.emit(ev));
            if notify_slots {
                inner.download_slots.notify.notify_waiters();
            }
            res
        })
    }

    fn install_runner(&self, version: &str) -> BackendFuture<Result<(), BackendError>> {
        let version = version.to_string();
        self.bridge(move |inner| install_runner_inner(inner, version))
    }

    fn remove_runner(&self, version: &str) -> BackendFuture<Result<(), BackendError>> {
        let version = version.to_string();
        self.bridge(move |inner| async move {
            // Check active running process
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot remove runner while a game is running".to_string(),
                    ));
                }
            }

            if inner.installer.is_active(&version) {
                return Err(BackendError::Validation(format!(
                    "Cannot remove runner '{version}' while download is in progress"
                )));
            }

            let mut found_group = None;
            for group in &["Proton-GE", "UMU-Proton", "Proton-CachyOS", "DW-Proton"] {
                let dir = inner.config.dirs.runners_dir().join(group).join(&version);
                if dir.exists() {
                    found_group = Some(*group);
                    break;
                }
            }

            let group = found_group.ok_or_else(|| {
                BackendError::NotFound(format!("Runner '{version}' not found on disk"))
            })?;

            inner.installer.remove(group, &version)?;

            inner.emit(BackendEvent::RunnerProgress {
                version: version.clone(),
                progress: 0.0,
                installed: false,
            });
            inner.emit(BackendEvent::info_toast(format!(
                "Removed runner {version}"
            )));
            let (groups, _) = inner.catalog_service.load_cached_with_disk();
            inner.emit(BackendEvent::RunnersSynced(groups));

            Ok(())
        })
    }

    fn install_steam_runtime(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            let inner_notify = Arc::clone(&inner);
            inner
                .runtime_manager
                .install_runtime(id, move |ev| inner_notify.emit(ev))
                .await?;
            let mut dom = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy())
            };
            dom.runtime_ready = matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);
            inner.emit(BackendEvent::GlobalSettingsUpdated(dom));
            inner.emit(BackendEvent::info_toast(format!(
                "Installed {}",
                id.display_name()
            )));
            Ok(())
        })
    }

    fn repair_steam_runtime(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot repair Steam Runtime while a game is running".to_string(),
                    ));
                }
            }
            let inner_notify = Arc::clone(&inner);
            inner
                .runtime_manager
                .repair_runtime(id, move |ev| inner_notify.emit(ev))
                .await?;
            let mut dom = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy())
            };
            dom.runtime_ready = matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);
            inner.emit(BackendEvent::GlobalSettingsUpdated(dom));
            inner.emit(BackendEvent::info_toast(format!(
                "Repaired {}",
                id.display_name()
            )));
            Ok(())
        })
    }

    fn uninstall_steam_runtime(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot uninstall Steam Runtime while a game is running".to_string(),
                    ));
                }
            }
            let inner_notify = Arc::clone(&inner);
            inner
                .runtime_manager
                .uninstall_runtime(id, move |ev| inner_notify.emit(ev))
                .await?;
            let mut dom = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy())
            };
            dom.runtime_ready = matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);
            inner.emit(BackendEvent::GlobalSettingsUpdated(dom));
            inner.emit(BackendEvent::info_toast(format!(
                "Uninstalled {}",
                id.display_name()
            )));
            Ok(())
        })
    }

    fn delete_prefix(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
        let prefix_name = prefix_name.trim().to_string();
        self.bridge(move |inner| async move {
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot delete prefix while a game is running".to_string(),
                    ));
                }
            }

            let prefixes_root = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let custom = guard.global.default_prefix_dir.trim();
                if custom.is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(custom)
                }
            };

            let target = prefixes_root.join(&prefix_name);
            if prefix_name.is_empty()
                || prefix_name.contains('/')
                || prefix_name.contains('\\')
                || prefix_name == "."
                || prefix_name == ".."
                || !is_safe_user_subdir_for_removal(&target)
            {
                return Err(BackendError::Validation(format!(
                    "Invalid prefix name '{prefix_name}'"
                )));
            }

            if !target.exists() {
                return Err(BackendError::NotFound(format!(
                    "Prefix '{prefix_name}' not found"
                )));
            }

            std::fs::remove_dir_all(&target).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to delete prefix {}: {e}",
                    target.display()
                ))
            })?;

            let prefixes = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                list_prefixes_for_schema(&inner.config.dirs, &guard)
            };
            inner.emit(BackendEvent::PrefixesUpdated(prefixes));
            inner.emit(BackendEvent::info_toast(format!(
                "Deleted prefix {prefix_name}"
            )));
            Ok(())
        })
    }

    fn delete_game_data_in_prefix(
        &self,
        prefix_name: &str,
        install_id: &str,
    ) -> BackendFuture<Result<(), BackendError>> {
        let prefix_name = prefix_name.trim().to_string();
        let install_id = install_id.trim().to_string();
        self.bridge(move |inner| async move {
            {
                let state = inner
                    .running_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if *state != RunningState::Idle {
                    return Err(BackendError::Validation(
                        "Cannot delete game prefix data while a game is running".to_string(),
                    ));
                }
            }

            let (prefixes_root, game_id, display_name) = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let custom = guard.global.default_prefix_dir.trim();
                let root = if custom.is_empty() {
                    inner.config.dirs.prefixes_dir()
                } else {
                    PathBuf::from(custom)
                };
                let inst = guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Install '{install_id}' not found"))
                    })?;
                (root, inst.game_id.clone(), inst.display_name.clone())
            };

            let target_prefix = prefixes_root.join(&prefix_name);
            if prefix_name.is_empty()
                || prefix_name.contains('/')
                || prefix_name.contains('\\')
                || prefix_name == "."
                || prefix_name == ".."
                || !is_safe_user_subdir_for_removal(&target_prefix)
            {
                return Err(BackendError::Validation(format!(
                    "Invalid prefix name '{prefix_name}'"
                )));
            }
            if !target_prefix.is_dir() {
                return Err(BackendError::NotFound(format!(
                    "Prefix '{prefix_name}' not found"
                )));
            }

            let user_roots = [
                target_prefix.join("pfx/drive_c/users/steamuser"),
                target_prefix.join("drive_c/users/steamuser"),
            ];
            let mut removed_any = false;
            for user_root in &user_roots {
                if !user_root.is_dir() {
                    continue;
                }
                for rel in game_appdata_subpaths(&game_id) {
                    let sub = user_root.join(rel);
                    if sub.exists() {
                        if sub.is_dir() {
                            std::fs::remove_dir_all(&sub).map_err(|e| {
                                BackendError::Io(format!(
                                    "Failed to remove game prefix data {}: {e}",
                                    sub.display()
                                ))
                            })?;
                        } else {
                            std::fs::remove_file(&sub).map_err(|e| {
                                BackendError::Io(format!(
                                    "Failed to remove game prefix file {}: {e}",
                                    sub.display()
                                ))
                            })?;
                        }
                        removed_any = true;
                    }
                }
            }

            let prefixes = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                list_prefixes_for_schema(&inner.config.dirs, &guard)
            };
            inner.emit(BackendEvent::PrefixesUpdated(prefixes));
            let msg = if removed_any {
                format!("Data {display_name} di prefix '{prefix_name}' dihapus")
            } else {
                format!("Tidak ada data AppData {display_name} di prefix '{prefix_name}'")
            };
            inner.emit(BackendEvent::info_toast(msg));
            Ok(())
        })
    }

    fn add_repository(
        &self,
        req: AddRepoRequest,
    ) -> BackendFuture<Result<RepoInfo, BackendError>> {
        self.bridge(move |inner| async move {
            let (resolved, remote_name, manifests) = game_manifest::fetch_remote_manifest_repo(
                &inner.http,
                &req.url,
                req.branch.as_deref(),
            )
            .await?;

            let repo_id = format!(
                "repo-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            );
            let display_name = req
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .or(remote_name)
                .unwrap_or_else(|| resolved.original_url.clone());

            let entry = game_manifest::PersistedRepoSpec {
                id: repo_id.clone(),
                name: display_name.clone(),
                url: resolved.original_url.clone(),
                branch: resolved.branch.clone(),
                enabled: true,
                manifests,
            };
            let game_count = entry.manifests.len();

            let (repo_entries, catalog) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.repositories.push(entry);
                inner.store.save_atomic(&guard)?;
                let repo_entries: Vec<hyperx_domain::RepoEntry> =
                    guard.repositories.iter().map(|r| r.to_domain()).collect();
                let cards: Vec<_> = guard.installs.iter().map(|i| i.to_card("")).collect();
                let catalog = build_catalog_for_cards_and_repos(&cards, &guard.repositories);
                (repo_entries, catalog)
            };

            inner.emit(BackendEvent::RepositoriesSynced(repo_entries));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            inner.emit(BackendEvent::info_toast(format!(
                "Added repository {display_name} ({game_count} manifests)"
            )));

            Ok(RepoInfo {
                id: repo_id,
                name: display_name,
                url: resolved.original_url,
                branch: resolved.branch,
                game_count,
            })
        })
    }

    fn toggle_manifest(
        &self,
        manifest_id: &str,
        enabled: bool,
    ) -> BackendFuture<Result<(), BackendError>> {
        let manifest_id = manifest_id.to_string();
        self.bridge(move |inner| async move {
            let (repo_entries, catalog) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let target = guard
                    .repositories
                    .iter_mut()
                    .find(|r| r.id == manifest_id)
                    .ok_or_else(|| {
                        BackendError::NotFound(format!("Repository '{manifest_id}' not found"))
                    })?;
                target.enabled = enabled;
                inner.store.save_atomic(&guard)?;
                let repo_entries: Vec<hyperx_domain::RepoEntry> =
                    guard.repositories.iter().map(|r| r.to_domain()).collect();
                let cards: Vec<_> = guard.installs.iter().map(|i| i.to_card("")).collect();
                let catalog = build_catalog_for_cards_and_repos(&cards, &guard.repositories);
                (repo_entries, catalog)
            };

            inner.emit(BackendEvent::RepositoriesSynced(repo_entries));
            inner.emit(BackendEvent::CatalogSynced(catalog));
            Ok(())
        })
    }

    fn update_global_settings(
        &self,
        patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            if patch.max_concurrent_downloads == Some(0) {
                return Err(BackendError::Validation(
                    "Max concurrent downloads must be at least 1".to_string(),
                ));
            }
            if let Some(workers) = patch.download_workers
                && !(1..=8).contains(&workers)
            {
                return Err(BackendError::Validation(
                    "Download workers must be between 1 and 8".to_string(),
                ));
            }
            if let Some(ref dir) = patch.default_install_dir
                && dir.trim().is_empty()
            {
                return Err(BackendError::Validation(
                    "Default install directory cannot be empty".to_string(),
                ));
            }
            if let Some(ref dir) = patch.default_prefix_dir
                && dir.trim().is_empty()
            {
                return Err(BackendError::Validation(
                    "Default prefix directory cannot be empty".to_string(),
                ));
            }

            let (just_completed_setup, domain_global) = {
                let mut guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let prev_setup = guard.global.setup_completed;

                if let Some(locale) = patch.locale {
                    guard.global.locale = locale;
                }
                if let Some(exit_after_launch) = patch.exit_after_launch {
                    guard.global.exit_after_launch = exit_after_launch;
                }
                if let Some(max_concurrent_downloads) = patch.max_concurrent_downloads {
                    guard.global.max_concurrent_downloads = max_concurrent_downloads;
                    inner
                        .download_slots
                        .set_max_concurrent(max_concurrent_downloads);
                }
                if let Some(download_workers) = patch.download_workers {
                    guard.global.download_workers = download_workers;
                    inner.worker_pool.set_total_workers(download_workers);
                }
                if let Some(max_download_speed_kbps) = patch.max_download_speed_kbps {
                    guard.global.max_download_speed_kbps = max_download_speed_kbps;
                    inner
                        .rate_limiter
                        .set_speed_limit_kbps(max_download_speed_kbps);
                }
                if let Some(default_install_dir) = patch.default_install_dir {
                    guard.global.default_install_dir = default_install_dir;
                }
                if let Some(default_prefix_dir) = patch.default_prefix_dir {
                    guard.global.default_prefix_dir = default_prefix_dir;
                }
                if let Some(default_runner) = patch.default_runner {
                    guard.global.default_runner = default_runner;
                }
                if let Some(use_shared_prefix) = patch.use_shared_prefix {
                    guard.global.use_shared_prefix = use_shared_prefix;
                }
                if let Some(setup_completed) = patch.setup_completed {
                    guard.global.setup_completed = setup_completed;
                }
                if let Some(mode) = patch.default_background_mode {
                    guard.global.default_background_mode = media_mode_to_str(mode);
                }

                inner.store.save_atomic(&guard)?;
                let mut dom = guard
                    .global
                    .to_domain(inner.config.dirs.runners_dir().to_string_lossy());
                dom.runtime_ready =
                    matches!(inner.runtime_manager.status(), RuntimeStatus::Ready);
                (!prev_setup && guard.global.setup_completed, dom)
            };

            let runtime_ready = domain_global.runtime_ready;
            inner.emit(BackendEvent::GlobalSettingsUpdated(domain_global));
            inner.emit(BackendEvent::info_toast("Global settings saved"));

            // If setup just completed and Steam Linux Runtime / umu-run is not installed yet,
            // schedule runtime preparation in background (syncs via RuntimeManager mutex).
            if just_completed_setup && !runtime_ready {
                let inner_rt = Arc::clone(&inner);
                inner.handle.spawn(async move {
                    let inner_notify = Arc::clone(&inner_rt);
                    if inner_rt
                        .runtime_manager
                        .ensure_ready(move |ev| inner_notify.emit(ev))
                        .await
                        .is_ok()
                    {
                        let mut dom = {
                            let guard = inner_rt
                                .schema
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            guard
                                .global
                                .to_domain(inner_rt.config.dirs.runners_dir().to_string_lossy())
                        };
                        dom.runtime_ready = true;
                        inner_rt.emit(BackendEvent::GlobalSettingsUpdated(dom));
                    }
                });
            }

            Ok(())
        })
    }

    fn save_env_preset(&self, preset: EnvPreset) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |inner| async move {
            let id = preset.id.trim().to_string();
            if id.is_empty() || preset.name.trim().is_empty() {
                return Err(BackendError::Validation(
                    "Preset ID and name cannot be empty".to_string(),
                ));
            }
            let updated_list = {
                let mut guard = inner
                    .presets
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(existing) = guard.iter_mut().find(|p| p.id == id) {
                    *existing = preset;
                } else {
                    guard.push(preset);
                }
                inner.presets_store.save_atomic(&guard)?;
                guard.clone()
            };
            inner.emit(BackendEvent::PresetsSynced(updated_list));
            inner.emit(BackendEvent::info_toast("Preset saved to presets.json"));
            Ok(())
        })
    }

    fn delete_env_preset(&self, preset_id: &str) -> BackendFuture<Result<(), BackendError>> {
        let preset_id = preset_id.to_string();
        self.bridge(move |inner| async move {
            let updated_list = {
                let mut guard = inner
                    .presets
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let pos = guard.iter().position(|p| p.id == preset_id).ok_or_else(|| {
                    BackendError::NotFound(format!("Preset '{preset_id}' not found"))
                })?;
                if guard[pos].builtin {
                    return Err(BackendError::Validation(
                        "Built-in presets cannot be deleted".to_string(),
                    ));
                }
                guard.remove(pos);
                inner.presets_store.save_atomic(&guard)?;
                guard.clone()
            };
            inner.emit(BackendEvent::PresetsSynced(updated_list));
            inner.emit(BackendEvent::info_toast("Preset deleted from presets.json"));
            Ok(())
        })
    }

    fn copy_authkey(
        &self,
        _install_id: &str,
        _mode: AuthkeyMode,
    ) -> BackendFuture<Result<String, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Authkey export is not supported in Linux backend Phase 1".to_string(),
        ))))
    }

    fn open_external(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(move |_inner| async move {
            let target_str = match &target {
                ExternalTarget::Discord => "https://discord.gg/hyperx".to_string(),
                ExternalTarget::Support => {
                    "https://github.com/Open-Wine-Components".to_string()
                }
                ExternalTarget::Url(u) => {
                    let trimmed = u.trim();
                    if trimmed.is_empty() {
                        return Err(BackendError::Validation("URL cannot be empty".to_string()));
                    }
                    trimmed.to_string()
                }
                ExternalTarget::OpenDir(d) => {
                    let trimmed = d.trim();
                    if trimmed.is_empty() {
                        return Err(BackendError::Validation(
                            "Directory path cannot be empty".to_string(),
                        ));
                    }
                    let p = Path::new(trimmed);
                    if !p.exists() {
                        return Err(BackendError::NotFound(format!(
                            "Directory not found at {trimmed}"
                        )));
                    }
                    trimmed.to_string()
                }
            };

            let _ = tokio::process::Command::new("xdg-open")
                .arg(&target_str)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();

            Ok(())
        })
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

fn build_catalog_for_cards_and_repos(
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

fn build_catalog_for_cards(cards: &[hyperx_domain::InstallCard]) -> Vec<hyperx_domain::GameEntry> {
    build_catalog_for_cards_and_repos(cards, &[])
}

async fn install_runner_inner(
    inner: Arc<LinuxBackendInner>,
    version: String,
) -> Result<(), BackendError> {
    let job_id: JobId = format!("runner:{version}");
    if inner.installer.is_active(&version) || inner.queue.is_active(&job_id) {
        return Err(BackendError::Validation(format!(
            "Runner download for '{version}' is already in progress or queued"
        )));
    }

    let (_, mut meta_map) = inner.catalog_service.load_cached_with_disk();
    let mut meta = meta_map.remove(&version);

    if meta.is_none() {
        let _ = inner.catalog_service.refresh_remote(false).await;
        let (_, mut refreshed_meta) = inner.catalog_service.load_cached_with_disk();
        meta = refreshed_meta.remove(&version);
    }

    let meta = meta.ok_or_else(|| {
        BackendError::NotFound(format!("Runner version '{version}' not found in catalog"))
    })?;

    let control = inner.queue.register_control(&job_id);
    struct ControlCleanup {
        queue: Arc<queue::QueueCoordinator>,
        job_id: JobId,
    }
    impl Drop for ControlCleanup {
        fn drop(&mut self) {
            self.queue.unregister_control(&self.job_id);
        }
    }
    let _control_cleanup = ControlCleanup {
        queue: Arc::clone(&inner.queue),
        job_id: job_id.clone(),
    };

    // Enqueue Proton runner immediately so the user sees it queued behind
    // steamrt3 and steamrt4 in the Downloads progress view.
    let runner_job = QueueJob {
        id: job_id.clone(),
        install_id: format!("runner:{version}"),
        title: format!("Proton: {version}"),
        progress: 0.0,
        bytes_downloaded: 0,
        total_bytes: 0,
        speed_bps: 0,
    };
    inner
        .queue
        .enqueue(vec![runner_job.clone()], &|ev| inner.emit(ev));

    let _runner_guard = loop {
        if !control.wait_if_paused().await {
            inner
                .queue
                .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
            inner.emit(BackendEvent::info_toast(format!(
                "Runner {version} download cancelled"
            )));
            return Ok(());
        }
        let guard = inner.runner_download_lock.lock().await;
        if control.is_cancelled() {
            inner
                .queue
                .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
            inner.emit(BackendEvent::info_toast(format!(
                "Runner {version} download cancelled"
            )));
            return Ok(());
        }
        if !control.is_paused() {
            break guard;
        }
        drop(guard);
    };

    // Ensure steamrt3 and steamrt4 finish before downloading Proton.
    let inner_rt = Arc::clone(&inner);
    if let Err(err) = inner
        .runtime_manager
        .ensure_ready(move |ev| inner_rt.emit(ev))
        .await
    {
        inner
            .queue
            .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
        return Err(err);
    }

    if !control.wait_if_paused().await {
        inner
            .queue
            .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
        inner.emit(BackendEvent::info_toast(format!(
            "Runner {version} download cancelled"
        )));
        return Ok(());
    }

    inner.queue.start(runner_job, &|ev| inner.emit(ev));

    let speed_limit = inner
        .schema
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .global
        .max_download_speed_kbps;

    let inner_notify = Arc::clone(&inner);
    let install_res = inner
        .installer
        .install_with_job_and_control(
            &meta,
            speed_limit,
            Some(&job_id),
            Some(Arc::clone(&control)),
            move |ev| {
                if let BackendEvent::JobProgress(sample) = ev {
                    inner_notify
                        .queue
                        .update_progress(sample, &|e| inner_notify.emit(e));
                } else {
                    inner_notify.emit(ev);
                }
            },
        )
        .await;

    match install_res {
        Ok(Some(_)) => {}
        Ok(None) => {
            inner
                .queue
                .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
            inner.emit(BackendEvent::info_toast(format!(
                "Runner {version} download cancelled"
            )));
            return Ok(());
        }
        Err(err) => {
            inner
                .queue
                .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
            return Err(err);
        }
    }

    inner.queue.complete(&job_id, &|ev| inner.emit(ev));
    inner.emit(BackendEvent::info_toast(format!(
        "Runner {version} installed successfully"
    )));

    let (groups, _) = inner.catalog_service.load_cached_with_disk();

    // Auto-select default_runner if currently empty or pointing to a non-installed runner
    let updated_global = {
        let mut guard = inner
            .schema
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let current_installed = !guard.global.default_runner.trim().is_empty()
            && groups.iter().any(|g| {
                g.versions
                    .iter()
                    .any(|v| v.installed && v.version == guard.global.default_runner)
            });
        if !current_installed {
            guard.global.default_runner = version.clone();
            let _ = inner.store.save_atomic(&guard);
            let mut dom = guard
                .global
                .to_domain(inner.config.dirs.runners_dir().to_string_lossy().to_string());
            dom.runtime_ready = true;
            Some(dom)
        } else {
            None
        }
    };
    if let Some(global) = updated_global {
        inner.emit(BackendEvent::GlobalSettingsUpdated(global));
    }

    inner.emit(BackendEvent::RunnersSynced(groups));

    Ok(())
}

/// Scans configured prefix directory (and any active install prefix paths) to build UI metadata.
pub fn list_prefixes_for_schema(dirs: &LinuxDirs, schema: &ConfigFileSchema) -> Vec<PrefixEntryInfo> {
    let custom_root = schema.global.default_prefix_dir.trim();
    let root = if custom_root.is_empty() {
        dirs.prefixes_dir()
    } else {
        PathBuf::from(custom_root)
    };

    let mut entries = Vec::new();
    if let Ok(read_dir) = std::fs::read_dir(&root) {
        for item in read_dir.flatten() {
            let path = item.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
                continue;
            };
            let path_str = path.to_string_lossy().to_string();
            let configured_installs: Vec<_> = schema
                .installs
                .iter()
                .filter(|inst| Path::new(&inst.settings.prefix_path) == path)
                .collect();
            let is_shared = name.eq_ignore_ascii_case("shared") || configured_installs.len() > 1;
            let used_by_install_ids: Vec<String> = configured_installs
                .into_iter()
                .filter(|inst| !is_shared || has_game_appdata_in_prefix(&path, &inst.game_id))
                .map(|inst| inst.id.clone())
                .collect();
            let size_bytes = calculate_dir_size_bytes(&path);
            entries.push(PrefixEntryInfo {
                name,
                path: path_str,
                size_bytes,
                is_shared,
                used_by_install_ids,
            });
        }
    }
    entries.sort_by(|a, b| b.is_shared.cmp(&a.is_shared).then_with(|| a.name.cmp(&b.name)));
    entries
}

/// Returns `true` if `prefix_dir` currently contains at least one AppData/Temp directory for `game_id`.
pub fn has_game_appdata_in_prefix(prefix_dir: &Path, game_id: &str) -> bool {
    let user_roots = [
        prefix_dir.join("pfx/drive_c/users/steamuser"),
        prefix_dir.join("drive_c/users/steamuser"),
    ];
    user_roots.iter().any(|root| {
        root.is_dir()
            && game_appdata_subpaths(game_id)
                .iter()
                .any(|rel| root.join(rel).exists())
    })
}

/// Relative Wine `users/steamuser` subpaths where per-game AppData/logs live inside a prefix.
pub fn game_appdata_subpaths(game_id: &str) -> &'static [&'static str] {
    match game_id {
        "genshin" => &[
            "AppData/LocalLow/miHoYo/Genshin Impact",
            "AppData/Local/Temp/miHoYo/Genshin Impact",
        ],
        "hsr" => &[
            "AppData/LocalLow/Cognosphere/Star Rail",
            "AppData/Local/Temp/Cognosphere/Star Rail",
        ],
        "zzz" => &[
            "AppData/LocalLow/miHoYo/ZenlessZoneZero",
            "AppData/Local/Temp/miHoYo/ZenlessZoneZero",
        ],
        "wuwa" => &[
            "AppData/Local/Wuthering Waves",
            "AppData/Local/Kuro Games",
        ],
        "endfield" => &[
            "AppData/LocalLow/Gryphline/Endfield",
            "AppData/Local/Temp/Gryphline/Endfield",
        ],
        _ => &[],
    }
}

fn apply_cached_media_to_card(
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

fn apply_cached_media_to_details(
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

fn detect_local_game_version(
    spec: Option<&hyperx_domain::GameManifestSpec>,
    install_dir: &Path,
) -> Option<String> {
    if let Some(mf) = game_downloader::load_managed_manifest(install_dir)
        && !mf.version.trim().is_empty()
    {
        return Some(mf.version);
    }
    match spec.map(|s| s.provider) {
        Some(hyperx_domain::ManifestProviderKind::HoyoverseSophon) => {
            sophon::read_hoyo_config_ini_version(install_dir)
        }
        Some(hyperx_domain::ManifestProviderKind::KuroCdn) => {
            kuro_cdn::detect_kuro_local_version(install_dir)
        }
        None => sophon::read_hoyo_config_ini_version(install_dir)
            .or_else(|| kuro_cdn::detect_kuro_local_version(install_dir)),
    }
}

async fn resolve_preflight_for_spec(
    http: &reqwest::Client,
    spec: &hyperx_domain::GameManifestSpec,
    install_dir: &Path,
) -> Result<hyperx_domain::GamePreflightInfo, BackendError> {
    let (available, total) = game_downloader::disk_space_for_path(install_dir).unwrap_or((0, 0));
    match spec.provider {
        hyperx_domain::ManifestProviderKind::HoyoverseSophon => {
            let meta = sophon::resolve_sophon_preflight(http, spec).await?;
            Ok(hyperx_domain::GamePreflightInfo {
                game_id: spec.game_id.clone(),
                latest_version: meta.latest_version,
                supports_direct_download: true,
                download_size_bytes: meta.download_size_bytes,
                required_disk_bytes: meta.required_disk_bytes,
                available_disk_bytes: available,
                total_disk_bytes: total,
                optional_packages: meta.optional_packages,
            })
        }
        hyperx_domain::ManifestProviderKind::KuroCdn => {
            let meta = kuro_cdn::resolve_kuro_preflight(http, spec).await?;
            Ok(hyperx_domain::GamePreflightInfo {
                game_id: spec.game_id.clone(),
                latest_version: meta.latest_version,
                supports_direct_download: true,
                download_size_bytes: meta.total_size_bytes,
                required_disk_bytes: meta.total_size_bytes,
                available_disk_bytes: available,
                total_disk_bytes: total,
                optional_packages: meta.optional_packages,
            })
        }
    }
}

async fn resolve_latest_version_for_spec(
    http: &reqwest::Client,
    spec: &hyperx_domain::GameManifestSpec,
) -> Result<String, BackendError> {
    match spec.provider {
        hyperx_domain::ManifestProviderKind::HoyoverseSophon => {
            Ok(sophon::resolve_sophon_preflight(http, spec).await?.latest_version)
        }
        hyperx_domain::ManifestProviderKind::KuroCdn => {
            Ok(kuro_cdn::resolve_kuro_preflight(http, spec).await?.latest_version)
        }
    }
}

fn resume_job_with_preempt(
    inner: &Arc<LinuxBackendInner>,
    job_id: &JobId,
    install_id: &str,
) -> Result<(), BackendError> {
    let max_c = inner.download_slots.max_concurrent();
    if inner.queue.active_count() >= max_c {
        inner
            .queue
            .preempt_oldest_active_to_queued(job_id, &|ev| inner.emit(ev));
    }
    inner
        .queue
        .handle_command(QueueCommand::Resume(job_id.clone()), &|ev| inner.emit(ev))?;
    inner.download_slots.notify.notify_waiters();
    resume_game_job_from_state(inner, install_id);
    Ok(())
}

fn spawn_refresh_install_size_task(inner: Arc<LinuxBackendInner>, install_id: String) {
    let handle = inner.handle.clone();
    handle.spawn(async move {
        let install_path = {
            let guard = inner.schema.lock().unwrap_or_else(|p| p.into_inner());
            guard
                .installs
                .iter()
                .find(|i| i.id == install_id)
                .map(|i| PathBuf::from(&i.install_path))
        };
        let Some(path) = install_path else {
            return;
        };
        let size = tokio::task::spawn_blocking(move || calculate_dir_size_bytes(&path))
            .await
            .unwrap_or(0);
        if size == 0 {
            return;
        }
        let (cards, selected_details) = {
            let mut guard = inner.schema.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(inst) = guard.installs.iter_mut().find(|i| i.id == install_id) {
                if inst.installed_size_bytes == size {
                    return;
                }
                inst.installed_size_bytes = size;
            } else {
                return;
            }
            let _ = inner.store.save_atomic(&guard);
            let lv = inner
                .latest_versions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            let cards: Vec<_> = guard
                .installs
                .iter()
                .map(|i| {
                    let latest = lv
                        .get(&i.game_id)
                        .cloned()
                        .unwrap_or_else(|| i.installed_version.clone());
                    let mut c = i.to_card(&latest);
                    apply_cached_media_to_card(&mut c, &inner.media_cache);
                    c
                })
                .collect();
            let selected = guard.selected_install_id.as_ref().and_then(|sid| {
                guard.installs.iter().find(|i| &i.id == sid).map(|i| {
                    let latest = lv
                        .get(&i.game_id)
                        .cloned()
                        .unwrap_or_else(|| i.installed_version.clone());
                    let mut d = i.to_details(Some(latest));
                    apply_cached_media_to_details(&mut d, &inner.media_cache);
                    d
                })
            });
            (cards, selected)
        };
        inner.emit(BackendEvent::LibrarySynced(cards));
        if let Some(d) = selected_details {
            inner.emit(BackendEvent::InstallSelected(d));
        }
    });
}

fn spawn_media_sync_task(
    inner: Arc<LinuxBackendInner>,
    spec: hyperx_domain::GameManifestSpec,
) {
    let handle = inner.handle.clone();
    handle.spawn(async move {
        let inner_cb = Arc::clone(&inner);
        let gid = spec.game_id.clone();
        let _ = inner
            .media_cache
            .sync_media_staged(&inner.http, &spec, move |cached| {
                inner_cb.emit(BackendEvent::MediaCacheUpdated {
                    game_id: gid.clone(),
                    image_path: cached
                        .image_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                    video_path: cached
                        .video_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned()),
                });
            })
            .await;
    });
}

fn resume_game_job_from_state(inner: &Arc<LinuxBackendInner>, install_id: &str) {
    let states = game_downloader::load_incomplete_download_states(
        &inner.config.dirs.downloads_state_dir(),
    );
    let Some(st) = states.into_iter().find(|s| s.install_id == install_id) else {
        return;
    };
    let repos = {
        inner
            .schema
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .repositories
            .clone()
    };
    let registry = game_manifest::GameManifestRegistry::load_from_dir(
        &inner.config.dirs.manifests_dir(),
        &repos,
    );
    if let Some(spec) = registry.get(&st.game_id).cloned() {
        spawn_game_download_task(
            Arc::clone(inner),
            install_id.to_string(),
            spec,
            st.mode,
            st.selected_components,
        );
    }
}

fn spawn_game_download_task(
    inner: Arc<LinuxBackendInner>,
    install_id: String,
    spec: hyperx_domain::GameManifestSpec,
    mode: game_downloader::GameDownloadMode,
    selected_components: Vec<String>,
) {
    let handle = inner.handle.clone();
    handle.spawn(async move {
        let job_id: JobId = format!("game:{install_id}");
        let Some(ctrl) = inner.queue.register_control_if_inactive(&job_id) else {
            return;
        };
        struct CtrlDrop {
            q: Arc<QueueCoordinator>,
            id: JobId,
        }
        impl Drop for CtrlDrop {
            fn drop(&mut self) {
                self.q.unregister_control(&self.id);
            }
        }
        let _ctrl_drop = CtrlDrop {
            q: Arc::clone(&inner.queue),
            id: job_id.clone(),
        };

        let title = format!("{} ({:?})", spec.title, mode);
        let qjob = QueueJob {
            id: job_id.clone(),
            install_id: install_id.clone(),
            title,
            progress: 0.0,
            bytes_downloaded: 0,
            total_bytes: 0,
            speed_bps: 0,
        };
        inner.queue.enqueue(vec![qjob.clone()], &|ev| inner.emit(ev));

        loop {
            if !ctrl.wait_if_paused().await {
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                return;
            }
            loop {
                let notified = inner.download_slots.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if ctrl.is_cancelled() {
                    inner
                        .queue
                        .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                    return;
                }
                if ctrl.is_paused() {
                    break;
                }
                let max_c = inner.download_slots.max_concurrent();
                if inner
                    .queue
                    .try_acquire_slot_for_job(&job_id, &qjob, max_c, &|ev| inner.emit(ev))
                {
                    break;
                }
                notified.await;
            }
            if ctrl.is_paused() {
                continue;
            }

            let install_dir = {
                let guard = inner
                    .schema
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                guard
                    .installs
                    .iter()
                    .find(|i| i.id == install_id)
                    .map(|i| PathBuf::from(&i.install_path))
                    .unwrap_or_else(|| inner.config.dirs.games_dir().join(&spec.game_id))
            };

            let plan_res = match spec.provider {
                hyperx_domain::ManifestProviderKind::HoyoverseSophon => {
                    sophon::resolve_sophon_release(&inner.http, &spec, &selected_components)
                        .await
                        .map(game_downloader::DownloadPlan::Sophon)
                }
                hyperx_domain::ManifestProviderKind::KuroCdn => {
                    kuro_cdn::resolve_kuro_release(&inner.http, &spec, &selected_components)
                        .await
                        .map(game_downloader::DownloadPlan::Kuro)
                }
            };

            let plan = match plan_res {
                Ok(p) => p,
                Err(err) => {
                    inner
                        .queue
                        .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                    inner.download_slots.notify.notify_waiters();
                    inner.emit(BackendEvent::error_toast(
                        format!("Failed resolving download for {}", spec.title),
                        err.to_string(),
                    ));
                    return;
                }
            };

            let inner_ev = Arc::clone(&inner);
            let state_dir = inner.config.dirs.downloads_state_dir();
            let outcome = game_downloader::run_game_download_job_with_shared(
                inner.http.clone(),
                &state_dir,
                plan,
                mode,
                &install_id,
                &spec.game_id,
                &selected_components,
                &install_dir,
                &job_id,
                Arc::clone(&inner.worker_pool),
                Arc::clone(&inner.rate_limiter),
                Arc::clone(&ctrl),
                move |ev| {
                    if let BackendEvent::JobProgress(sample) = ev {
                        inner_ev.queue.update_progress(sample, &|e| inner_ev.emit(e));
                    } else {
                        inner_ev.emit(ev);
                    }
                },
            )
            .await;

            inner.download_slots.notify.notify_waiters();

        match outcome {
            Ok(game_downloader::DownloadJobOutcome::Completed { version, .. }) => {
                if spec.provider == hyperx_domain::ManifestProviderKind::HoyoverseSophon {
                    let _ = sophon::write_hoyo_config_ini_version(&install_dir, &version);
                }
                let size = calculate_dir_size_bytes(&install_dir);
                {
                    let mut lv = inner
                        .latest_versions
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    lv.insert(spec.game_id.clone(), version.clone());
                }
                let (cards, repos, selected_details) = {
                    let mut guard = inner
                        .schema
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    if let Some(inst) = guard.installs.iter_mut().find(|i| i.id == install_id) {
                        inst.installed_version = version.clone();
                        inst.installed_size_bytes = size;
                    }
                    let lv = inner
                        .latest_versions
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .clone();
                    guard.latest_versions = lv.clone();
                    let _ = inner.store.save_atomic(&guard);
                    let cards: Vec<_> = guard
                        .installs
                        .iter()
                        .map(|i| {
                            let latest = lv
                                .get(&i.game_id)
                                .cloned()
                                .unwrap_or_else(|| i.installed_version.clone());
                            let mut c = i.to_card(&latest);
                            apply_cached_media_to_card(&mut c, &inner.media_cache);
                            c
                        })
                        .collect();
                    let sel = guard
                        .selected_install_id
                        .as_deref()
                        .and_then(|aid| guard.installs.iter().find(|i| i.id == aid))
                        .map(|inst| {
                            let latest = lv
                                .get(&inst.game_id)
                                .cloned()
                                .or_else(|| Some(inst.installed_version.clone()));
                            let mut d = inst.to_details(latest);
                            apply_cached_media_to_details(&mut d, &inner.media_cache);
                            d
                        });
                    (cards, guard.repositories.clone(), sel)
                };
                inner.queue.complete(&job_id, &|ev| inner.emit(ev));
                let catalog = build_catalog_for_cards_and_repos(&cards, &repos);
                inner.emit(BackendEvent::LibrarySynced(cards));
                inner.emit(BackendEvent::CatalogSynced(catalog));
                if let Some(d) = selected_details {
                    inner.emit(BackendEvent::InstallSelected(d));
                }
                inner.emit(BackendEvent::info_toast(format!(
                    "{} ({version}) ready",
                    spec.title
                )));
                break;
            }
            Ok(game_downloader::DownloadJobOutcome::Paused) => {
                if inner.queue.take_requeue_on_pause(&job_id) {
                    ctrl.set_paused(false);
                }
                continue;
            }
            Ok(game_downloader::DownloadJobOutcome::Cancelled) => {
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                if mode == game_downloader::GameDownloadMode::FreshInstall {
                    let (cards, repos) = {
                        let mut guard = inner
                            .schema
                            .lock()
                            .unwrap_or_else(|p| p.into_inner());
                        guard.installs.retain(|i| i.id != install_id);
                        if guard.selected_install_id.as_deref() == Some(&install_id) {
                            guard.selected_install_id =
                                guard.installs.first().map(|i| i.id.clone());
                        }
                        let _ = inner.store.save_atomic(&guard);
                        let cards: Vec<_> = guard
                            .installs
                            .iter()
                            .map(|i| i.to_card(&i.installed_version))
                            .collect();
                        (cards, guard.repositories.clone())
                    };
                    let catalog = build_catalog_for_cards_and_repos(&cards, &repos);
                    inner.emit(BackendEvent::LibrarySynced(cards));
                    inner.emit(BackendEvent::CatalogSynced(catalog));
                }
                inner.emit(BackendEvent::info_toast(format!(
                    "Cancelled download for {}",
                    spec.title
                )));
                break;
            }
            Err(err) => {
                inner
                    .queue
                    .fail_or_remove(std::slice::from_ref(&job_id), &|ev| inner.emit(ev));
                inner.emit(BackendEvent::error_toast(
                    format!("Download failed for {}", spec.title),
                    err.to_string(),
                ));
                break;
            }
        }
        }
    });
}
