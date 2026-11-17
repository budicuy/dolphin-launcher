//! Thread-safe 5-scenario mock backend implementing [`LauncherBackend`] for Phase 1 UI-first development.

mod fixtures;

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use async_channel::{Receiver, Sender};
use hyperx_backend_api::{BackendFuture, LauncherBackend};
use hyperx_domain::{
    AddRepoRequest, AuthkeyMode, BackendError, BackendEvent, BootstrapSnapshot,
    CreateInstallRequest, EnvPreset, ExternalTarget, GameAction, GameEntry, GlobalSettingsPatch,
    InstallCard, InstallDetails, InstallId, InstallSettingPatch, InstallSettings, JobId,
    JobProgressSample, MockScenarioPreset, QueueCommand, QueueJob, QueueSnapshot, RepoEntry,
    RepoInfo, RunningState, UninstallOptions,
};

use crate::fixtures::{DEFAULT_MOCK_SPEED_BPS, LaunchProgress, MockState};

const TICK_INTERVAL: Duration = Duration::from_millis(100);

type SubscriberList = Arc<Mutex<Vec<Sender<BackendEvent>>>>;

/// Interactive mock implementation of [`LauncherBackend`] supporting 5 scenario presets
/// and a 100ms background simulation ticker that shuts down cleanly on [`Drop`].
pub struct MockBackend {
    state: Arc<Mutex<MockState>>,
    subscribers: SubscriberList,
    shutdown_tx: Option<mpsc::Sender<()>>,
    ticker_handle: Option<JoinHandle<()>>,
}

impl MockBackend {
    /// Creates a new [`MockBackend`] initialized to `initial` and spawns its lightweight
    /// 100ms simulation ticker thread.
    pub fn new(initial: MockScenarioPreset) -> Self {
        let state = Arc::new(Mutex::new(MockState::from_preset(initial)));
        let subscribers: SubscriberList = Arc::new(Mutex::new(Vec::new()));
        let (shutdown_tx, shutdown_rx) = mpsc::channel();

        let ticker_state = Arc::clone(&state);
        let ticker_subs = Arc::clone(&subscribers);
        let ticker_handle = thread::Builder::new()
            .name("hyperx-mock-ticker".to_string())
            .spawn(move || {
                loop {
                    match shutdown_rx.recv_timeout(TICK_INTERVAL) {
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => {
                            let events = {
                                let mut guard = ticker_state
                                    .lock()
                                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                                advance_simulation_tick(&mut guard)
                            };
                            broadcast_events(&ticker_subs, events);
                        }
                    }
                }
            })
            .expect("failed to spawn hyperx mock ticker thread");

        Self {
            state,
            subscribers,
            shutdown_tx: Some(shutdown_tx),
            ticker_handle: Some(ticker_handle),
        }
    }

    /// Switches the active mock scenario preset immediately and broadcasts updated snapshots.
    pub fn switch_preset(&self, preset: MockScenarioPreset) {
        let events = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = MockState::from_preset(preset);

            let mut events = vec![
                BackendEvent::SessionChanged {
                    connectivity: guard.connectivity,
                    running: guard.running_state,
                },
                BackendEvent::LibrarySynced(guard.installs.clone()),
                BackendEvent::CatalogSynced(guard.catalog.clone()),
                BackendEvent::RepositoriesSynced(guard.repositories.clone()),
                BackendEvent::QueueUpdated(guard.queue.clone()),
            ];

            for (install_id, settings) in &guard.install_settings {
                events.push(BackendEvent::InstallSettingsUpdated {
                    install_id: install_id.clone(),
                    settings: settings.clone(),
                });
            }

            if let Some(active_id) = &guard.active_install_id
                && let Some(details) = guard.details.get(active_id)
            {
                events.push(BackendEvent::InstallSelected(details.clone()));
            }

            for group in &guard.runners {
                for rv in &group.versions {
                    if rv.downloading {
                        events.push(BackendEvent::RunnerProgress {
                            version: rv.version.clone(),
                            progress: rv.progress,
                            installed: rv.installed,
                        });
                    }
                }
            }

            events.push(BackendEvent::info_toast(format!(
                "Switched mock scenario to {preset:?}"
            )));
            events
        };

        broadcast_events(&self.subscribers, events);
    }

    /// Returns a current point-in-time snapshot of the download queue.
    pub fn current_queue_snapshot(&self) -> QueueSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .queue
            .clone()
    }

    /// Returns the currently loaded scenario preset.
    pub fn current_preset(&self) -> MockScenarioPreset {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .preset
    }

    /// Returns a snapshot of available game entries in the mock catalog.
    pub fn catalog_games(&self) -> Vec<GameEntry> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .catalog
            .clone()
    }

    /// Returns a snapshot of per-install Linux settings if the install exists.
    pub fn install_settings(&self, install_id: &str) -> Option<InstallSettings> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .install_settings
            .get(install_id)
            .cloned()
    }

    fn mutate<T, F>(&self, op: F) -> BackendFuture<Result<T, BackendError>>
    where
        T: Send + 'static,
        F: FnOnce(&mut MockState) -> Result<(T, Vec<BackendEvent>), BackendError>,
    {
        let result = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            op(&mut guard)
        };

        match result {
            Ok((value, events)) => {
                broadcast_events(&self.subscribers, events);
                ready(Ok(value))
            }
            Err(err) => ready(Err(err)),
        }
    }
}

impl Drop for MockBackend {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.ticker_handle.take() {
            let _ = handle.join();
        }
    }
}

impl LauncherBackend for MockBackend {
    fn bootstrap(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
        let snap = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .bootstrap_snapshot();
        ready(Ok(snap))
    }

    fn select_install(&self, id: &str) -> BackendFuture<Result<InstallDetails, BackendError>> {
        let id = id.to_string();
        self.mutate(move |state| {
            let details = state
                .details
                .get(&id)
                .cloned()
                .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;
            state.active_install_id = Some(id);
            Ok((
                details.clone(),
                vec![BackendEvent::InstallSelected(details)],
            ))
        })
    }

    fn add_install(
        &self,
        req: CreateInstallRequest,
    ) -> BackendFuture<Result<InstallId, BackendError>> {
        self.mutate(move |state| {
            let game_id = req.game_id.trim();
            if game_id.is_empty() {
                return Err(BackendError::Validation(
                    "Game ID cannot be empty".to_string(),
                ));
            }
            let install_dir = req.install_dir.trim();
            if install_dir.is_empty() {
                return Err(BackendError::Validation(
                    "Install directory cannot be empty".to_string(),
                ));
            }
            let prefix_dir = req.prefix_dir.trim();
            if prefix_dir.is_empty() {
                return Err(BackendError::Validation(
                    "Prefix directory cannot be empty".to_string(),
                ));
            }

            let install_id = allocate_install_id(state, game_id);
            let catalog_entry = state.catalog.iter_mut().find(|entry| entry.id == game_id);
            let (title, latest_version, banner_url, icon_url, download_size_bytes, installed_size_bytes) =
                match catalog_entry {
                    Some(entry) => {
                        entry.installed = true;
                        (
                            entry.title.clone(),
                            entry.latest_version.clone(),
                            entry.banner_url.clone(),
                            entry.icon_url.clone(),
                            entry.download_size_bytes,
                            entry.installed_size_bytes,
                        )
                    }
                    None => (
                        title_from_id(game_id),
                        "1.0.0".to_string(),
                        Some("dev_bg/preview_01.webp".to_string()),
                        Some("icons/hyperx-logo.svg".to_string()),
                        45 * 1024 * 1024 * 1024,
                        62 * 1024 * 1024 * 1024,
                    ),
                };

            let installed_version = if req.existing_install {
                latest_version.clone()
            } else {
                "0.0.0".to_string()
            };

            let card = InstallCard {
                id: install_id.clone(),
                game_id: game_id.to_string(),
                display_name: title.clone(),
                icon_path: icon_url.clone(),
                background_path: banner_url.clone(),
                background_video_path: None,
                installed_version: installed_version.clone(),
                latest_version: latest_version.clone(),
                sort_order: state.installs.len(),
            };
            let details = InstallDetails {
                id: install_id.clone(),
                game_id: game_id.to_string(),
                display_name: title.clone(),
                version: installed_version,
                latest_version: Some(latest_version.clone()),
                banner_url,
                icon_url,
                background_video_path: None,
                media_mode: hyperx_domain::BackgroundMediaMode::Video,
                version_synced: req.existing_install,
                install_path: install_dir.to_string(),
                installed_size_bytes,
                selected_optional_packages: req.selected_optional_packages.clone(),
            };
            let runner_version = req
                .runner_version
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| state.global_settings.default_runner.clone());

            let executable_path = if req.executable_path.trim().is_empty() {
                format!("{install_dir}/{game_id}.exe")
            } else {
                req.executable_path.trim().to_string()
            };

            let (preset_env, preset_args) = req
                .preset_id
                .as_deref()
                .and_then(|pid| state.presets.iter().find(|p| p.id == pid))
                .or_else(|| {
                    state
                        .presets
                        .iter()
                        .find(|p| p.game_id.as_deref() == Some(game_id))
                })
                .or_else(|| state.presets.iter().find(|p| p.id == "universal-default"))
                .map(|p| (p.env_vars.clone(), p.launch_args.clone()))
                .unwrap_or_default();

            let settings = InstallSettings {
                install_id: install_id.clone(),
                executable_path,
                launch_args: preset_args,
                env_vars: preset_env,
                runner_version,
                prefix_path: prefix_dir.to_string(),
                enable_gamemode: true,
                target_fps: 120,
                ..InstallSettings::default()
            };

            state.installs.push(card);
            state.details.insert(install_id.clone(), details.clone());
            state
                .install_settings
                .insert(install_id.clone(), settings.clone());
            state.active_install_id = Some(install_id.clone());

            let mut events = vec![
                BackendEvent::LibrarySynced(state.installs.clone()),
                BackendEvent::CatalogSynced(state.catalog.clone()),
                BackendEvent::InstallSettingsUpdated {
                    install_id: install_id.clone(),
                    settings,
                },
                BackendEvent::InstallSelected(details),
            ];

            if req.existing_install {
                events.push(BackendEvent::info_toast(format!(
                    "Imported existing installation for {title}"
                )));
            } else {
                let job_id = next_id(state, "job-install");
                let job = QueueJob {
                    id: job_id,
                    install_id: install_id.clone(),
                    title: format!("{title} {latest_version} Install"),
                    progress: 0.0,
                    bytes_downloaded: 0,
                    total_bytes: download_size_bytes,
                    speed_bps: 0,
                };
                enqueue_job(&mut state.queue, job);
                events.push(BackendEvent::QueueUpdated(state.queue.clone()));
                events.push(BackendEvent::info_toast(format!(
                    "Queued installation for {title}"
                )));
            }

            Ok((install_id, events))
        })
    }

    fn reorder_installs(
        &self,
        ordered_ids: Vec<InstallId>,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.mutate(move |state| {
            let reordered = reorder_by_ids(&state.installs, &ordered_ids, |c| c.id.as_str())?;
            state.installs = reordered
                .into_iter()
                .enumerate()
                .map(|(idx, mut card)| {
                    card.sort_order = idx;
                    card
                })
                .collect();

            Ok((
                (),
                vec![BackendEvent::LibrarySynced(state.installs.clone())],
            ))
        })
    }

    fn update_install_setting(
        &self,
        id: &str,
        patch: InstallSettingPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        let id = id.to_string();
        self.mutate(move |state| {
            let settings = state
                .install_settings
                .get_mut(&id)
                .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

            apply_install_setting_patch(settings, &patch);
            let updated_settings = settings.clone();

            let mut events = vec![BackendEvent::InstallSettingsUpdated {
                install_id: id.clone(),
                settings: updated_settings,
            }];

            events.push(BackendEvent::info_toast("Installation settings saved"));
            Ok(((), events))
        })
    }

    fn remove_install(
        &self,
        id: &str,
        opts: UninstallOptions,
    ) -> BackendFuture<Result<(), BackendError>> {
        let id = id.to_string();
        self.mutate(move |state| {
            if !opts.acknowledged {
                return Err(BackendError::Validation(
                    "Uninstall confirmation must be acknowledged".to_string(),
                ));
            }

            let pos = state
                .installs
                .iter()
                .position(|card| card.id == id)
                .ok_or_else(|| BackendError::NotFound(format!("Install '{id}' not found")))?;

            let removed = state.installs.remove(pos);
            for (idx, card) in state.installs.iter_mut().enumerate() {
                card.sort_order = idx;
            }
            state.details.remove(&id);
            state.install_settings.remove(&id);

            let still_installed = state
                .installs
                .iter()
                .any(|card| card.game_id == removed.game_id);
            if !still_installed
                && let Some(entry) = state
                    .catalog
                    .iter_mut()
                    .find(|entry| entry.id == removed.game_id)
            {
                entry.installed = false;
            }

            let queue_changed = remove_jobs_for_install(&mut state.queue, &id);
            let mut events = vec![
                BackendEvent::LibrarySynced(state.installs.clone()),
                BackendEvent::CatalogSynced(state.catalog.clone()),
            ];

            if state
                .active_launch
                .as_ref()
                .is_some_and(|launch| launch.install_id == id)
            {
                state.active_launch = None;
                state.running_state = RunningState::Idle;
                events.push(BackendEvent::SessionChanged {
                    connectivity: state.connectivity,
                    running: state.running_state,
                });
            }

            if state.active_install_id.as_deref() == Some(id.as_str()) {
                state.active_install_id = state.installs.first().map(|c| c.id.clone());
                if let Some(next_id) = &state.active_install_id
                    && let Some(details) = state.details.get(next_id)
                {
                    events.push(BackendEvent::InstallSelected(details.clone()));
                }
            }

            if queue_changed {
                events.push(BackendEvent::QueueUpdated(state.queue.clone()));
            }

            let suffix = match (opts.delete_game_files, opts.delete_prefix) {
                (true, true) => " (removed game files and Linux prefix)",
                (true, false) => " (removed game files)",
                (false, true) => " (removed Linux prefix)",
                (false, false) => " (kept files on disk)",
            };
            events.push(BackendEvent::info_toast(format!(
                "Uninstalled {}{}",
                removed.display_name, suffix
            )));
            Ok(((), events))
        })
    }

    fn resolve_game_preflight(
        &self,
        game_id: &str,
        _install_dir: &str,
    ) -> BackendFuture<Result<hyperx_domain::GamePreflightInfo, BackendError>> {
        let game_id = game_id.to_string();
        let state_arc = Arc::clone(&self.state);
        Box::pin(async move {
            let guard = state_arc.lock().expect("mock state lock");
            let entry = guard
                .catalog
                .iter()
                .find(|g| g.id == game_id)
                .ok_or_else(|| BackendError::NotFound(format!("Game '{game_id}' not found")))?;
            let supports_direct_download = matches!(
                game_id.as_str(),
                "genshin" | "hsr" | "zzz" | "wuwa"
            );
            let optional_packages = if matches!(game_id.as_str(), "genshin" | "hsr" | "zzz") {
                vec![
                    hyperx_domain::OptionalPackageInfo {
                        id: "en-us".into(),
                        label: "English (US)".into(),
                        download_size_bytes: 5 * 1024 * 1024 * 1024,
                        required_disk_bytes: 5 * 1024 * 1024 * 1024,
                    },
                    hyperx_domain::OptionalPackageInfo {
                        id: "ja-jp".into(),
                        label: "Japanese".into(),
                        download_size_bytes: 5 * 1024 * 1024 * 1024,
                        required_disk_bytes: 5 * 1024 * 1024 * 1024,
                    },
                ]
            } else {
                Vec::new()
            };
            Ok(hyperx_domain::GamePreflightInfo {
                game_id: entry.id.clone(),
                latest_version: entry.latest_version.clone(),
                supports_direct_download,
                download_size_bytes: entry.download_size_bytes,
                required_disk_bytes: entry.installed_size_bytes,
                available_disk_bytes: 500 * 1024 * 1024 * 1024,
                total_disk_bytes: 1000 * 1024 * 1024 * 1024,
                optional_packages,
            })
        })
    }

    fn check_game_updates(&self) -> BackendFuture<Result<(), BackendError>> {
        self.mutate(move |state| {
            let events = vec![
                BackendEvent::CatalogSynced(state.catalog.clone()),
                BackendEvent::LibrarySynced(state.installs.clone()),
                BackendEvent::info_toast("Checked for game updates (mock)"),
            ];
            Ok(((), events))
        })
    }

    fn verify_install(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.mutate(move |state| {
            let details = state.details.get(&install_id).cloned().ok_or_else(|| {
                BackendError::NotFound(format!("Install '{install_id}' not found"))
            })?;
            Ok((
                (),
                vec![BackendEvent::info_toast(format!(
                    "Verified files for {}",
                    details.display_name
                ))],
            ))
        })
    }

    fn update_optional_packages(
        &self,
        install_id: &str,
        packages: Vec<String>,
    ) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.mutate(move |state| {
            let details = state.details.get_mut(&install_id).ok_or_else(|| {
                BackendError::NotFound(format!("Install '{install_id}' not found"))
            })?;
            details.selected_optional_packages = packages;
            let updated = details.clone();
            Ok((
                (),
                vec![
                    BackendEvent::InstallSelected(updated.clone()),
                    BackendEvent::info_toast(format!(
                        "Updated optional packs for {}",
                        updated.display_name
                    )),
                ],
            ))
        })
    }

    fn trigger_game_action(
        &self,
        install_id: &str,
        action: GameAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        let install_id = install_id.to_string();
        self.mutate(move |state| {
            let details = state.details.get(&install_id).cloned().ok_or_else(|| {
                BackendError::NotFound(format!("Install '{install_id}' not found"))
            })?;

            match action {
                GameAction::Launch => {
                    if state.running_state != RunningState::Idle {
                        return Err(BackendError::Validation(
                            "Another game session is already active".to_string(),
                        ));
                    }
                    if state
                        .queue
                        .running
                        .as_ref()
                        .is_some_and(|job| job.install_id == install_id)
                    {
                        return Err(BackendError::Validation(
                            "Cannot launch while a download or update is running".to_string(),
                        ));
                    }

                    state.running_state = RunningState::Preparing;
                    state.active_launch = Some(LaunchProgress {
                        install_id,
                        ticks_elapsed: 0,
                    });

                    Ok((
                        (),
                        vec![
                            BackendEvent::SessionChanged {
                                connectivity: state.connectivity,
                                running: state.running_state,
                            },
                            BackendEvent::info_toast(format!(
                                "Preparing {}...",
                                details.display_name
                            )),
                        ],
                    ))
                }
                GameAction::Download | GameAction::Update => {
                    let already_active = state
                        .queue
                        .running
                        .as_ref()
                        .is_some_and(|j| j.install_id == install_id)
                        || state
                            .queue
                            .queued
                            .iter()
                            .any(|j| j.install_id == install_id);
                    if already_active {
                        return Ok(((), Vec::new()));
                    }

                    if let Some(pos) = state
                        .queue
                        .paused_jobs
                        .iter()
                        .position(|j| j.install_id == install_id)
                    {
                        let job = state.queue.paused_jobs.remove(pos);
                        enqueue_job(&mut state.queue, job);
                    } else {
                        let version = details
                            .latest_version
                            .clone()
                            .unwrap_or_else(|| details.version.clone());
                        let label = match action {
                            GameAction::Update => "Update",
                            _ => "Download",
                        };
                        let job = QueueJob {
                            id: next_id(state, "job"),
                            install_id,
                            title: format!("{} {version} {label}", details.display_name),
                            progress: 0.0,
                            bytes_downloaded: 0,
                            total_bytes: 8_000_000_000,
                            speed_bps: 0,
                        };
                        enqueue_job(&mut state.queue, job);
                    }

                    Ok(((), vec![BackendEvent::QueueUpdated(state.queue.clone())]))
                }
                GameAction::Pause => {
                    if let Some(running) = state.queue.running.as_ref()
                        && running.install_id == install_id
                    {
                        let job_id = running.id.clone();
                        pause_job_by_id(&mut state.queue, &job_id)?;
                        return Ok(((), vec![BackendEvent::QueueUpdated(state.queue.clone())]));
                    }
                    if let Some(pos) = state
                        .queue
                        .queued
                        .iter()
                        .position(|j| j.install_id == install_id)
                    {
                        let mut job = state.queue.queued.remove(pos);
                        job.speed_bps = 0;
                        state.queue.paused_jobs.push(job);
                        return Ok(((), vec![BackendEvent::QueueUpdated(state.queue.clone())]));
                    }
                    Err(BackendError::NotFound(format!(
                        "No active or queued job for install '{install_id}'"
                    )))
                }
                GameAction::Resume => {
                    let pos = state
                        .queue
                        .paused_jobs
                        .iter()
                        .position(|j| j.install_id == install_id)
                        .ok_or_else(|| {
                            BackendError::NotFound(format!(
                                "No paused job for install '{install_id}'"
                            ))
                        })?;
                    let job = state.queue.paused_jobs.remove(pos);
                    enqueue_job(&mut state.queue, job);
                    Ok(((), vec![BackendEvent::QueueUpdated(state.queue.clone())]))
                }
                GameAction::Cancel => {
                    if state.running_state != RunningState::Idle {
                        state.running_state = RunningState::Idle;
                        state.active_launch = None;
                        return Ok((
                            (),
                            vec![
                                BackendEvent::SessionChanged {
                                    connectivity: state.connectivity,
                                    running: RunningState::Idle,
                                },
                                BackendEvent::info_toast("Game session ended"),
                            ],
                        ));
                    }
                    if !remove_jobs_for_install(&mut state.queue, &install_id) {
                        return Err(BackendError::NotFound(format!(
                            "No queue job found for install '{install_id}'"
                        )));
                    }
                    Ok(((), vec![BackendEvent::QueueUpdated(state.queue.clone())]))
                }
            }
        })
    }

    fn queue_command(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
        self.mutate(move |state| {
            apply_queue_command(&mut state.queue, cmd)?;
            Ok(((), vec![BackendEvent::QueueUpdated(state.queue.clone())]))
        })
    }

    fn install_runner(&self, version: &str) -> BackendFuture<Result<(), BackendError>> {
        let version = version.to_string();
        self.mutate(move |state| {
            let rv = find_runner_mut(&mut state.runners, &version)
                .ok_or_else(|| BackendError::NotFound(format!("Runner '{version}' not found")))?;

            if rv.installed {
                return Ok((
                    (),
                    vec![BackendEvent::info_toast(format!(
                        "Runner {version} is already installed"
                    ))],
                ));
            }

            rv.downloading = true;
            if rv.progress <= 0.0 {
                rv.progress = 0.05;
            }
            let progress = rv.progress;
            Ok((
                (),
                vec![BackendEvent::RunnerProgress {
                    version: version.clone(),
                    progress,
                    installed: false,
                }],
            ))
        })
    }

    fn remove_runner(&self, version: &str) -> BackendFuture<Result<(), BackendError>> {
        let version = version.to_string();
        self.mutate(move |state| {
            let rv = find_runner_mut(&mut state.runners, &version)
                .ok_or_else(|| BackendError::NotFound(format!("Runner '{version}' not found")))?;
            rv.installed = false;
            rv.downloading = false;
            rv.progress = 0.0;

            Ok((
                (),
                vec![
                    BackendEvent::RunnerProgress {
                        version: version.clone(),
                        progress: 0.0,
                        installed: false,
                    },
                    BackendEvent::info_toast(format!("Removed runner {version}")),
                ],
            ))
        })
    }

    fn install_steam_runtime(
        &self,
        id: hyperx_domain::SteamRuntimeId,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.mutate(move |state| {
            if let Some(rt) = state.steam_runtimes.iter_mut().find(|r| r.id == id) {
                rt.installed = true;
                rt.entry_point_ok = true;
                rt.size_bytes = 320_000_000;
            }
            let runtimes = state.steam_runtimes.clone();
            Ok((
                (),
                vec![
                    BackendEvent::SteamRuntimesUpdated(runtimes),
                    BackendEvent::info_toast(format!("Installed {}", id.display_name())),
                ],
            ))
        })
    }

    fn repair_steam_runtime(
        &self,
        id: hyperx_domain::SteamRuntimeId,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.mutate(move |state| {
            if let Some(rt) = state.steam_runtimes.iter_mut().find(|r| r.id == id) {
                rt.installed = true;
                rt.entry_point_ok = true;
            }
            let runtimes = state.steam_runtimes.clone();
            Ok((
                (),
                vec![
                    BackendEvent::SteamRuntimesUpdated(runtimes),
                    BackendEvent::info_toast(format!("Repaired {}", id.display_name())),
                ],
            ))
        })
    }

    fn uninstall_steam_runtime(
        &self,
        id: hyperx_domain::SteamRuntimeId,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.mutate(move |state| {
            if state.running_state != RunningState::Idle {
                return Err(BackendError::Validation(
                    "Cannot uninstall Steam Runtime while a game is running".to_string(),
                ));
            }
            if let Some(rt) = state.steam_runtimes.iter_mut().find(|r| r.id == id) {
                rt.installed = false;
                rt.entry_point_ok = false;
                rt.size_bytes = 0;
            }
            let runtimes = state.steam_runtimes.clone();
            Ok((
                (),
                vec![
                    BackendEvent::SteamRuntimesUpdated(runtimes),
                    BackendEvent::info_toast(format!("Uninstalled {}", id.display_name())),
                ],
            ))
        })
    }

    fn delete_prefix(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
        let prefix_name = prefix_name.to_string();
        self.mutate(move |state| {
            if state.running_state != RunningState::Idle {
                return Err(BackendError::Validation(
                    "Cannot delete prefix while a game is running".to_string(),
                ));
            }
            let before = state.prefixes.len();
            state.prefixes.retain(|p| p.name != prefix_name);
            if state.prefixes.len() == before {
                return Err(BackendError::NotFound(format!(
                    "Prefix '{prefix_name}' not found"
                )));
            }
            let prefixes = state.prefixes.clone();
            Ok((
                (),
                vec![
                    BackendEvent::PrefixesUpdated(prefixes),
                    BackendEvent::info_toast(format!("Deleted prefix {prefix_name}")),
                ],
            ))
        })
    }

    fn delete_game_data_in_prefix(
        &self,
        prefix_name: &str,
        install_id: &str,
    ) -> BackendFuture<Result<(), BackendError>> {
        let prefix_name = prefix_name.to_string();
        let install_id = install_id.to_string();
        self.mutate(move |state| {
            if state.running_state != RunningState::Idle {
                return Err(BackendError::Validation(
                    "Cannot delete game prefix data while a game is running".to_string(),
                ));
            }
            if !state.prefixes.iter().any(|p| p.name == prefix_name) {
                return Err(BackendError::NotFound(format!(
                    "Prefix '{prefix_name}' not found"
                )));
            }
            let prefixes = state.prefixes.clone();
            Ok((
                (),
                vec![
                    BackendEvent::PrefixesUpdated(prefixes),
                    BackendEvent::info_toast(format!(
                        "Cleaned prefix data for {install_id} in {prefix_name}"
                    )),
                ],
            ))
        })
    }

    fn add_repository(&self, req: AddRepoRequest) -> BackendFuture<Result<RepoInfo, BackendError>> {
        self.mutate(move |state| {
            let url = validate_repo_url(&req.url)?;
            if state.repositories.iter().any(|repo| repo.url == url) {
                return Err(BackendError::Validation(format!(
                    "Repository '{url}' is already registered"
                )));
            }

            let branch = req
                .branch
                .as_deref()
                .map(str::trim)
                .filter(|b| !b.is_empty())
                .unwrap_or("main")
                .to_string();

            let name = req
                .name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| derive_repo_name(url));

            let id = next_id(state, "repo");
            let entry = RepoEntry {
                id: id.clone(),
                name: name.clone(),
                url: url.to_string(),
                branch: branch.clone(),
                enabled: true,
                game_count: 2,
            };
            state.repositories.push(entry);

            let info = RepoInfo {
                id,
                name: name.clone(),
                url: url.to_string(),
                branch,
                game_count: 2,
            };

            Ok((
                info,
                vec![
                    BackendEvent::RepositoriesSynced(state.repositories.clone()),
                    BackendEvent::info_toast(format!("Added repository '{name}'")),
                ],
            ))
        })
    }

    fn toggle_manifest(
        &self,
        manifest_id: &str,
        enabled: bool,
    ) -> BackendFuture<Result<(), BackendError>> {
        let manifest_id = manifest_id.to_string();
        self.mutate(move |state| {
            let repo = state
                .repositories
                .iter_mut()
                .find(|r| r.id == manifest_id)
                .ok_or_else(|| {
                    BackendError::NotFound(format!("Manifest repository '{manifest_id}' not found"))
                })?;
            repo.enabled = enabled;
            let label = if enabled { "Enabled" } else { "Disabled" };
            let name = repo.name.clone();
            Ok((
                (),
                vec![
                    BackendEvent::RepositoriesSynced(state.repositories.clone()),
                    BackendEvent::info_toast(format!("{label} repository '{name}'")),
                ],
            ))
        })
    }

    fn update_global_settings(
        &self,
        patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.mutate(move |state| {
            if patch.max_concurrent_downloads == Some(0) {
                return Err(BackendError::Validation(
                    "Max concurrent downloads must be at least 1".to_string(),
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

            if let Some(locale) = patch.locale {
                state.global_settings.locale = locale;
            }
            if let Some(exit_after_launch) = patch.exit_after_launch {
                state.global_settings.exit_after_launch = exit_after_launch;
            }
            if let Some(max_concurrent_downloads) = patch.max_concurrent_downloads {
                state.global_settings.max_concurrent_downloads = max_concurrent_downloads;
            }
            if let Some(download_workers) = patch.download_workers {
                if !(1..=8).contains(&download_workers) {
                    return Err(BackendError::Validation(
                        "Download workers must be between 1 and 8".to_string(),
                    ));
                }
                state.global_settings.download_workers = download_workers;
            }
            if let Some(max_download_speed_kbps) = patch.max_download_speed_kbps {
                state.global_settings.max_download_speed_kbps = max_download_speed_kbps;
            }
            if let Some(default_install_dir) = patch.default_install_dir {
                state.global_settings.default_install_dir = default_install_dir;
            }
            if let Some(default_prefix_dir) = patch.default_prefix_dir {
                state.global_settings.default_prefix_dir = default_prefix_dir;
            }
            if let Some(default_runner) = patch.default_runner {
                state.global_settings.default_runner = default_runner;
            }
            if let Some(use_shared_prefix) = patch.use_shared_prefix {
                state.global_settings.use_shared_prefix = use_shared_prefix;
            }

            Ok((
                (),
                vec![
                    BackendEvent::GlobalSettingsUpdated(state.global_settings.clone()),
                    BackendEvent::info_toast("Global settings saved"),
                ],
            ))
        })
    }

    fn save_env_preset(&self, preset: EnvPreset) -> BackendFuture<Result<(), BackendError>> {
        self.mutate(move |state| {
            let id = preset.id.trim();
            if id.is_empty() || preset.name.trim().is_empty() {
                return Err(BackendError::Validation(
                    "Preset ID and name cannot be empty".to_string(),
                ));
            }
            if let Some(existing) = state.presets.iter_mut().find(|p| p.id == id) {
                *existing = preset;
            } else {
                state.presets.push(preset);
            }
            Ok((
                (),
                vec![
                    BackendEvent::PresetsSynced(state.presets.clone()),
                    BackendEvent::info_toast("Environment preset saved"),
                ],
            ))
        })
    }

    fn delete_env_preset(&self, preset_id: &str) -> BackendFuture<Result<(), BackendError>> {
        let preset_id = preset_id.to_string();
        self.mutate(move |state| {
            let pos = state
                .presets
                .iter()
                .position(|p| p.id == preset_id)
                .ok_or_else(|| {
                    BackendError::NotFound(format!("Preset '{preset_id}' not found"))
                })?;
            if state.presets[pos].builtin {
                return Err(BackendError::Validation(
                    "Built-in presets cannot be deleted".to_string(),
                ));
            }
            state.presets.remove(pos);
            Ok((
                (),
                vec![
                    BackendEvent::PresetsSynced(state.presets.clone()),
                    BackendEvent::info_toast("Environment preset deleted"),
                ],
            ))
        })
    }

    fn copy_authkey(
        &self,
        install_id: &str,
        mode: AuthkeyMode,
    ) -> BackendFuture<Result<String, BackendError>> {
        let install_id = install_id.to_string();
        self.mutate(move |state| {
            if !state.details.contains_key(&install_id) {
                return Err(BackendError::NotFound(format!(
                    "Install '{install_id}' not found"
                )));
            }

            let key = match mode {
                AuthkeyMode::Url => format!(
                    "https://auth.hyperx-launcher.example/redeem?install={install_id}&token=hx_mock_token_01"
                ),
                AuthkeyMode::Raw | AuthkeyMode::Clipboard => {
                    format!("hx_mock_authkey_{install_id}_9f42c1a8")
                }
            };

            let message = match mode {
                AuthkeyMode::Clipboard => "Authkey copied to clipboard (mock)",
                AuthkeyMode::Url => "Authkey URL generated (mock)",
                AuthkeyMode::Raw => "Authkey token exported (mock)",
            };

            Ok((key, vec![BackendEvent::info_toast(message)]))
        })
    }

    fn open_external(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        let message = match &target {
            ExternalTarget::Discord => Some("Opened HyperX Discord invite (mock)".to_string()),
            ExternalTarget::Support => Some("Opened HyperX Support portal (mock)".to_string()),
            ExternalTarget::OpenDir(path) => {
                if path.trim().is_empty() {
                    return ready(Err(BackendError::Validation(
                        "Directory path cannot be empty".to_string(),
                    )));
                }
                None
            }
            ExternalTarget::Url(url) => {
                if let Err(err) = validate_repo_url(url) {
                    return ready(Err(err));
                }
                Some(format!("Opened URL '{url}' (mock)"))
            }
        };

        if let Some(message) = message {
            broadcast_events(&self.subscribers, vec![BackendEvent::info_toast(message)]);
        }
        ready(Ok(()))
    }

    fn subscribe_events(&self) -> Receiver<BackendEvent> {
        let (tx, rx) = async_channel::unbounded();
        self.subscribers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(tx);
        rx
    }
}

fn ready<T: Send + 'static>(value: T) -> BackendFuture<T> {
    Box::pin(std::future::ready(value))
}

fn broadcast_events(subscribers: &SubscriberList, events: Vec<BackendEvent>) {
    if events.is_empty() {
        return;
    }

    let mut guard = subscribers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for event in events {
        guard.retain(|tx| tx.try_send(event.clone()).is_ok());
    }
}

fn advance_simulation_tick(state: &mut MockState) -> Vec<BackendEvent> {
    state.tick_counter = state.tick_counter.saturating_add(1);
    let mut events = Vec::new();

    if state.connectivity != hyperx_domain::ConnectivityStatus::Offline {
        advance_running_job_tick(state, &mut events);
    }
    advance_runners_tick(state, &mut events);
    advance_launch_tick(state, &mut events);

    events
}

fn advance_running_job_tick(state: &mut MockState, events: &mut Vec<BackendEvent>) {
    let Some(mut job) = state.queue.running.take() else {
        return;
    };

    // Always derive speed from nominal baseline rather than compounding previous modulated ticks.
    let base_speed = DEFAULT_MOCK_SPEED_BPS;
    let speed_factor = match state.connectivity {
        hyperx_domain::ConnectivityStatus::Limited | hyperx_domain::ConnectivityStatus::Slow => {
            0.25
        }
        hyperx_domain::ConnectivityStatus::Online => 1.0,
        hyperx_domain::ConnectivityStatus::Offline => 0.0,
    };

    // Deterministic gentle oscillation around base speed (+/- ~6%) for realistic chart telemetry.
    let wave = ((state.tick_counter % 13) as i64 - 6) * 900_000;
    let modulated = ((base_speed as i64 + wave).max(5_000_000) as f64 * speed_factor) as u64;
    let delta_bytes = (modulated / 10).max(1);

    job.speed_bps = modulated.max(1);
    job.bytes_downloaded = job
        .bytes_downloaded
        .saturating_add(delta_bytes)
        .min(job.total_bytes);
    job.progress = if job.total_bytes == 0 {
        1.0
    } else {
        (job.bytes_downloaded as f32 / job.total_bytes as f32).clamp(0.0, 1.0)
    };

    events.push(BackendEvent::JobProgress(JobProgressSample {
        job_id: job.id.clone(),
        progress: job.progress,
        bytes_downloaded: job.bytes_downloaded,
        total_bytes: job.total_bytes,
        speed_bps: job.speed_bps,
    }));

    if job.bytes_downloaded >= job.total_bytes {
        let install_id = job.install_id.clone();
        let job_title = job.title.clone();
        job.progress = 1.0;
        job.speed_bps = 0;
        state.queue.completed.push(job);
        promote_next_queued(&mut state.queue);

        let mut synced = false;
        if let Some(card) = state.installs.iter_mut().find(|c| c.id == install_id) {
            card.installed_version = card.latest_version.clone();
            synced = true;
        }
        if let Some(details) = state.details.get_mut(&install_id)
            && let Some(latest) = details.latest_version.clone()
        {
            details.version = latest;
            if state.active_install_id.as_deref() == Some(install_id.as_str()) {
                events.push(BackendEvent::InstallSelected(details.clone()));
            }
        }

        events.push(BackendEvent::QueueUpdated(state.queue.clone()));
        if synced {
            events.push(BackendEvent::LibrarySynced(state.installs.clone()));
        }
        events.push(BackendEvent::info_toast(format!("Completed {job_title}")));
    } else {
        state.queue.running = Some(job);
    }
}

fn advance_runners_tick(state: &mut MockState, events: &mut Vec<BackendEvent>) {
    for group in &mut state.runners {
        for rv in &mut group.versions {
            if !rv.downloading {
                continue;
            }

            rv.progress = (rv.progress + 0.025).min(1.0);
            if rv.progress >= 1.0 {
                rv.progress = 1.0;
                rv.downloading = false;
                rv.installed = true;
                events.push(BackendEvent::RunnerProgress {
                    version: rv.version.clone(),
                    progress: 1.0,
                    installed: true,
                });
                events.push(BackendEvent::info_toast(format!(
                    "Runner {} installed",
                    rv.version
                )));
            } else {
                events.push(BackendEvent::RunnerProgress {
                    version: rv.version.clone(),
                    progress: rv.progress,
                    installed: false,
                });
            }
        }
    }
}

fn advance_launch_tick(state: &mut MockState, events: &mut Vec<BackendEvent>) {
    let Some(mut launch) = state.active_launch.take() else {
        return;
    };
    launch.ticks_elapsed = launch.ticks_elapsed.saturating_add(1);

    let next_state = match launch.ticks_elapsed {
        5 => Some(RunningState::Launching),
        10 => Some(RunningState::Running),
        40 => Some(RunningState::Idle),
        _ => None,
    };

    if let Some(new_running) = next_state {
        state.running_state = new_running;
        events.push(BackendEvent::SessionChanged {
            connectivity: state.connectivity,
            running: state.running_state,
        });

        if new_running == RunningState::Idle {
            return;
        }
    }

    state.active_launch = Some(launch);
}

fn apply_queue_command(queue: &mut QueueSnapshot, cmd: QueueCommand) -> Result<(), BackendError> {
    match cmd {
        QueueCommand::Pause(job_id) => pause_job_by_id(queue, &job_id),
        QueueCommand::Resume(job_id) => {
            let pos = queue
                .paused_jobs
                .iter()
                .position(|j| j.id == job_id)
                .ok_or_else(|| {
                    BackendError::NotFound(format!("Paused job '{job_id}' not found"))
                })?;
            let job = queue.paused_jobs.remove(pos);
            enqueue_job(queue, job);
            Ok(())
        }
        QueueCommand::Cancel(job_id) => cancel_job_by_id(queue, &job_id),
        QueueCommand::Prioritize(job_id) => {
            if queue.running.as_ref().is_some_and(|j| j.id == job_id) {
                return Ok(());
            }

            let mut target = if let Some(pos) = queue.queued.iter().position(|j| j.id == job_id) {
                queue.queued.remove(pos)
            } else if let Some(pos) = queue.paused_jobs.iter().position(|j| j.id == job_id) {
                queue.paused_jobs.remove(pos)
            } else {
                return Err(BackendError::NotFound(format!("Job '{job_id}' not found")));
            };

            if let Some(mut previous) = queue.running.take() {
                previous.speed_bps = 0;
                queue.queued.insert(0, previous);
            }

            if target.speed_bps == 0 {
                target.speed_bps = DEFAULT_MOCK_SPEED_BPS;
            }
            queue.running = Some(target);
            Ok(())
        }
        QueueCommand::Reorder(ordered_ids) => {
            queue.queued = reorder_by_ids(&queue.queued, &ordered_ids, |j| j.id.as_str())?;
            Ok(())
        }
        QueueCommand::RemoveCompleted(job_id) => {
            let before = queue.completed.len();
            queue.completed.retain(|j| j.id != job_id);
            if queue.completed.len() == before {
                return Err(BackendError::NotFound(format!(
                    "Completed job '{job_id}' not found"
                )));
            }
            Ok(())
        }
        QueueCommand::ClearCompleted => {
            queue.completed.clear();
            Ok(())
        }
    }
}

fn enqueue_job(queue: &mut QueueSnapshot, mut job: QueueJob) {
    if queue.running.is_none() {
        if job.speed_bps == 0 {
            job.speed_bps = DEFAULT_MOCK_SPEED_BPS;
        }
        queue.running = Some(job);
    } else {
        job.speed_bps = 0;
        queue.queued.push(job);
    }
}

fn pause_job_by_id(queue: &mut QueueSnapshot, job_id: &str) -> Result<(), BackendError> {
    if let Some(mut running) = queue.running.take_if(|j| j.id == job_id) {
        running.speed_bps = 0;
        queue.paused_jobs.push(running);
        promote_next_queued(queue);
        return Ok(());
    }
    if let Some(pos) = queue.queued.iter().position(|j| j.id == job_id) {
        let mut job = queue.queued.remove(pos);
        job.speed_bps = 0;
        queue.paused_jobs.push(job);
        return Ok(());
    }
    Err(BackendError::NotFound(format!("Job '{job_id}' not found")))
}

fn cancel_job_by_id(queue: &mut QueueSnapshot, job_id: &str) -> Result<(), BackendError> {
    if queue.running.take_if(|j| j.id == job_id).is_some() {
        promote_next_queued(queue);
        return Ok(());
    }
    if let Some(pos) = queue.queued.iter().position(|j| j.id == job_id) {
        queue.queued.remove(pos);
        return Ok(());
    }
    if let Some(pos) = queue.paused_jobs.iter().position(|j| j.id == job_id) {
        queue.paused_jobs.remove(pos);
        return Ok(());
    }
    Err(BackendError::NotFound(format!("Job '{job_id}' not found")))
}

fn remove_jobs_for_install(queue: &mut QueueSnapshot, install_id: &str) -> bool {
    let prev_queued = queue.queued.len();
    queue.queued.retain(|j| j.install_id != install_id);
    let mut changed = queue.queued.len() != prev_queued;

    let prev_paused = queue.paused_jobs.len();
    queue.paused_jobs.retain(|j| j.install_id != install_id);
    changed |= queue.paused_jobs.len() != prev_paused;

    if queue
        .running
        .take_if(|j| j.install_id == install_id)
        .is_some()
    {
        changed = true;
        promote_next_queued(queue);
    }

    changed
}

fn promote_next_queued(queue: &mut QueueSnapshot) {
    if queue.running.is_none() && !queue.queued.is_empty() {
        let mut next = queue.queued.remove(0);
        if next.speed_bps == 0 {
            next.speed_bps = DEFAULT_MOCK_SPEED_BPS;
        }
        queue.running = Some(next);
    }
}

fn reorder_by_ids<T, F>(
    items: &[T],
    ordered_ids: &[String],
    id_of: F,
) -> Result<Vec<T>, BackendError>
where
    T: Clone,
    F: Fn(&T) -> &str,
{
    if ordered_ids.len() != items.len() {
        return Err(BackendError::Validation(format!(
            "Expected {} IDs for reorder, received {}",
            items.len(),
            ordered_ids.len()
        )));
    }

    let mut seen = HashSet::with_capacity(ordered_ids.len());
    let mut by_id: HashMap<&str, &T> = HashMap::with_capacity(items.len());
    for item in items {
        by_id.insert(id_of(item), item);
    }

    let mut reordered = Vec::with_capacity(items.len());
    for id in ordered_ids {
        if !seen.insert(id.as_str()) {
            return Err(BackendError::Validation(format!(
                "Duplicate ID '{id}' in reorder request"
            )));
        }
        let item = by_id.get(id.as_str()).ok_or_else(|| {
            BackendError::NotFound(format!("Unknown ID '{id}' in reorder request"))
        })?;
        reordered.push((*item).clone());
    }
    Ok(reordered)
}

fn apply_install_setting_patch(settings: &mut InstallSettings, patch: &InstallSettingPatch) {
    if let Some(ref executable_path) = patch.executable_path {
        settings.executable_path = executable_path.clone();
    }
    if let Some(ref launch_args) = patch.launch_args {
        settings.launch_args = launch_args.clone();
    }
    if let Some(ref env_vars) = patch.env_vars {
        settings.env_vars = env_vars.clone();
    }
    if let Some(ref runner_version) = patch.runner_version {
        settings.runner_version = runner_version.clone();
    }
    if let Some(ref prefix_path) = patch.prefix_path {
        settings.prefix_path = prefix_path.clone();
    }
    if let Some(enable_mangohud) = patch.enable_mangohud {
        settings.enable_mangohud = enable_mangohud;
    }
    if let Some(enable_gamemode) = patch.enable_gamemode {
        settings.enable_gamemode = enable_gamemode;
    }
    if let Some(enable_gamescope) = patch.enable_gamescope {
        settings.enable_gamescope = enable_gamescope;
    }
    if let Some(ref gamescope_args) = patch.gamescope_args {
        settings.gamescope_args = gamescope_args.clone();
    }
    if let Some(fps_unlock) = patch.fps_unlock {
        settings.fps_unlock = fps_unlock;
    }
    if let Some(target_fps) = patch.target_fps {
        settings.target_fps = target_fps;
    }
    if let Some(xxmi_enabled) = patch.xxmi_enabled {
        settings.xxmi_enabled = xxmi_enabled;
    }
    if let Some(ref xxmi_path) = patch.xxmi_path {
        settings.xxmi_path = xxmi_path.clone();
    }
}

fn find_runner_mut<'a>(
    groups: &'a mut [hyperx_domain::RunnerGroup],
    version: &str,
) -> Option<&'a mut hyperx_domain::RunnerVersion> {
    groups
        .iter_mut()
        .flat_map(|group| group.versions.iter_mut())
        .find(|rv| rv.version == version)
}

fn validate_repo_url(raw: &str) -> Result<&str, BackendError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(BackendError::Validation(
            "Repository URL cannot be empty".to_string(),
        ));
    }
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| {
            BackendError::Validation(
                "Repository URL must start with http:// or https://".to_string(),
            )
        })?;

    let host = after_scheme.split('/').next().unwrap_or("");
    if host.is_empty() || trimmed.contains(char::is_whitespace) {
        return Err(BackendError::Validation(
            "Repository URL must contain a valid host without whitespace".to_string(),
        ));
    }
    Ok(trimmed)
}

fn derive_repo_name(url: &str) -> String {
    let candidate = url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("Custom Repository")
        .trim_end_matches(".git");
    if candidate.is_empty() {
        "Custom Repository".to_string()
    } else {
        title_from_id(candidate)
    }
}

fn title_from_id(raw: &str) -> String {
    raw.split(['_', '-'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn allocate_install_id(state: &mut MockState, game_id: &str) -> InstallId {
    if !state.details.contains_key(game_id) {
        return game_id.to_string();
    }
    loop {
        let candidate = next_id(state, game_id);
        if !state.details.contains_key(&candidate) {
            return candidate;
        }
    }
}

fn next_id(state: &mut MockState, prefix: &str) -> JobId {
    let seq = state.next_seq;
    state.next_seq = state.next_seq.saturating_add(1);
    format!("{prefix}-{seq}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_jobs_for_install_prunes_queued_before_promoting_next_job() {
        let mut queue = QueueSnapshot {
            running: Some(QueueJob {
                id: "job-running-genshin".into(),
                install_id: "genshin".into(),
                title: "Genshin Running".into(),
                progress: 0.2,
                bytes_downloaded: 200,
                total_bytes: 1000,
                speed_bps: 92_000_000,
            }),
            active_jobs: Vec::new(),
            queued: vec![
                QueueJob {
                    id: "job-queued-genshin".into(),
                    install_id: "genshin".into(),
                    title: "Genshin Second Job".into(),
                    progress: 0.0,
                    bytes_downloaded: 0,
                    total_bytes: 500,
                    speed_bps: 0,
                },
                QueueJob {
                    id: "job-queued-hsr".into(),
                    install_id: "hsr".into(),
                    title: "HSR Next".into(),
                    progress: 0.0,
                    bytes_downloaded: 0,
                    total_bytes: 800,
                    speed_bps: 0,
                },
            ],
            paused_jobs: vec![QueueJob {
                id: "job-paused-genshin".into(),
                install_id: "genshin".into(),
                title: "Genshin Paused".into(),
                progress: 0.5,
                bytes_downloaded: 500,
                total_bytes: 1000,
                speed_bps: 0,
            }],
            pausing_installs: Vec::new(),
            completed: Vec::new(),
        };

        let changed = remove_jobs_for_install(&mut queue, "genshin");
        assert!(changed);
        assert_eq!(
            queue.running.as_ref().map(|j| j.install_id.as_str()),
            Some("hsr"),
            "removed install's queued job must never be promoted into running"
        );
        assert!(queue.queued.is_empty());
        assert!(queue.paused_jobs.is_empty());
    }
}
