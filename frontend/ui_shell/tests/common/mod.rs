use std::collections::HashMap;
use std::sync::Mutex;

use async_channel::Sender;
use hyperx_backend_api::{BackendFuture, LauncherBackend};
use hyperx_domain::{
    AuthkeyMode, BackendError, BackendEvent, BootstrapSnapshot, ConnectivityStatus,
    CreateInstallRequest, EnvPreset, ExternalTarget, GameAction, GamePreflightInfo,
    GlobalSettings, GlobalSettingsPatch, InstallCard, InstallDetails, InstallId,
    InstallSettingPatch, InstallSettings, QueueCommand, QueueSnapshot, RunnerGroup, RunnerVersion,
    RunningState, SteamRuntimeId, UninstallOptions, builtin_catalog_entries,
};

/// Minimal in-memory `LauncherBackend` stub for `hyperx-ui-shell` integration tests.
pub struct StubBackend {
    subscribers: Mutex<Vec<Sender<BackendEvent>>>,
    install_settings: Mutex<HashMap<InstallId, InstallSettings>>,
}

impl StubBackend {
    pub fn new() -> Self {
        let mut install_settings = HashMap::new();
        install_settings.insert(
            "genshin".to_string(),
            InstallSettings {
                install_id: "genshin".to_string(),
                ..Default::default()
            },
        );
        install_settings.insert(
            "hsr".to_string(),
            InstallSettings {
                install_id: "hsr".to_string(),
                ..Default::default()
            },
        );
        Self {
            subscribers: Mutex::new(Vec::new()),
            install_settings: Mutex::new(install_settings),
        }
    }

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

impl Default for StubBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn ready<T: Send + 'static>(value: T) -> BackendFuture<T> {
    Box::pin(async move { value })
}

impl LauncherBackend for StubBackend {
    fn bootstrap(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
        let snapshot = BootstrapSnapshot {
            installs: vec![
                InstallCard {
                    id: "genshin".into(),
                    game_id: "genshin".into(),
                    display_name: "Genshin Impact".into(),
                    icon_path: Some("game_icons/genshin.png".into()),
                    background_video_path: None,
                    installed_version: "7.2.0".into(),
                    latest_version: "7.2.0".into(),
                    sort_order: 0,
                },
                InstallCard {
                    id: "hsr".into(),
                    game_id: "hsr".into(),
                    display_name: "Honkai: Star Rail".into(),
                    icon_path: Some("game_icons/hsr.png".into()),
                    background_video_path: None,
                    installed_version: "4.6.0".into(),
                    latest_version: "4.7.0".into(),
                    sort_order: 1,
                },
            ],
            active_install_id: Some("genshin".into()),
            queue: QueueSnapshot::default(),
            runners: vec![
                RunnerGroup {
                    name: "Proton-GE".into(),
                    description: "GloriousEggroll Proton builds".into(),
                    versions: vec![RunnerVersion {
                        version: "Proton-GE-9-20".into(),
                        installed: true,
                        downloading: false,
                        progress: 1.0,
                    }],
                },
                RunnerGroup {
                    name: "Proton-CachyOS".into(),
                    description: "CachyOS Proton builds".into(),
                    versions: vec![RunnerVersion {
                        version: "Proton-CachyOS-9-0".into(),
                        installed: false,
                        downloading: false,
                        progress: 0.0,
                    }],
                },
            ],
            catalog: builtin_catalog_entries(),
            install_settings: self
                .install_settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone(),
            global_settings: GlobalSettings::default(),
            presets: Vec::new(),
            steam_runtimes: Vec::new(),
            prefixes: Vec::new(),
            connectivity: ConnectivityStatus::Online,
            running_state: RunningState::Idle,
        };
        ready(Ok(snapshot))
    }

    fn select_install(&self, id: &str) -> BackendFuture<Result<InstallDetails, BackendError>> {
        ready(Ok(InstallDetails {
            id: id.to_string(),
            game_id: id.to_string(),
            display_name: id.to_string(),
            version: "1.0.0".into(),
            latest_version: Some("1.0.0".into()),
            banner_url: None,
            icon_url: None,
            background_video_path: None,
            version_synced: true,
            install_path: String::new(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
        }))
    }

    fn add_install(
        &self,
        req: CreateInstallRequest,
    ) -> BackendFuture<Result<InstallId, BackendError>> {
        ready(Ok(req.game_id))
    }

    fn reorder_installs(
        &self,
        _ordered_ids: Vec<InstallId>,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn update_install_setting(
        &self,
        id: &str,
        patch: InstallSettingPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        let updated = {
            let mut map = self
                .install_settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let settings = map.entry(id.to_string()).or_insert_with(|| InstallSettings {
                install_id: id.to_string(),
                ..Default::default()
            });
            if let Some(v) = patch.executable_path {
                settings.executable_path = v;
            }
            if let Some(v) = patch.launch_args {
                settings.launch_args = v;
            }
            if let Some(v) = patch.env_vars {
                settings.env_vars = v;
            }
            if let Some(v) = patch.runner_version {
                settings.runner_version = v;
            }
            if let Some(v) = patch.prefix_path {
                settings.prefix_path = v;
            }
            if let Some(v) = patch.enable_mangohud {
                settings.enable_mangohud = v;
            }
            if let Some(v) = patch.enable_gamemode {
                settings.enable_gamemode = v;
            }
            if let Some(v) = patch.enable_gamescope {
                settings.enable_gamescope = v;
            }
            if let Some(v) = patch.gamescope_args {
                settings.gamescope_args = v;
            }
            if let Some(v) = patch.fps_unlock {
                settings.fps_unlock = v;
            }
            if let Some(v) = patch.target_fps {
                settings.target_fps = v;
            }
            if let Some(v) = patch.xxmi_enabled {
                settings.xxmi_enabled = v;
            }
            if let Some(v) = patch.xxmi_path {
                settings.xxmi_path = v;
            }
            settings.clone()
        };
        self.emit(BackendEvent::InstallSettingsUpdated {
            install_id: id.to_string(),
            settings: updated,
        });
        ready(Ok(()))
    }

    fn remove_install(
        &self,
        _id: &str,
        _opts: UninstallOptions,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn resolve_game_preflight(
        &self,
        game_id: &str,
        _install_dir: &str,
    ) -> BackendFuture<Result<GamePreflightInfo, BackendError>> {
        ready(Ok(GamePreflightInfo {
            game_id: game_id.to_string(),
            ..Default::default()
        }))
    }

    fn check_game_updates(&self) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn verify_install(&self, _install_id: &str) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn update_optional_packages(
        &self,
        _install_id: &str,
        _packages: Vec<String>,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn trigger_game_action(
        &self,
        _install_id: &str,
        _action: GameAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn queue_command(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
        match cmd {
            QueueCommand::RemoveCompleted(job_id) => ready(Err(BackendError::NotFound(format!(
                "Completed job '{job_id}' not found"
            )))),
            QueueCommand::ClearCompleted => {
                self.emit(BackendEvent::QueueUpdated(QueueSnapshot::default()));
                ready(Ok(()))
            }
            _ => ready(Ok(())),
        }
    }

    fn install_runner(&self, _version: &str) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn remove_runner(&self, _version: &str) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn install_steam_runtime(&self, _id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn repair_steam_runtime(&self, _id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn uninstall_steam_runtime(
        &self,
        _id: SteamRuntimeId,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn delete_prefix(&self, _prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn delete_game_data_in_prefix(
        &self,
        _prefix_name: &str,
        _install_id: &str,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn toggle_manifest(
        &self,
        _manifest_id: &str,
        _enabled: bool,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn update_global_settings(
        &self,
        _patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn save_env_preset(&self, _preset: EnvPreset) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn delete_env_preset(&self, _preset_id: &str) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn copy_authkey(
        &self,
        _install_id: &str,
        _mode: AuthkeyMode,
    ) -> BackendFuture<Result<String, BackendError>> {
        ready(Ok(String::new()))
    }

    fn open_external(&self, _target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent> {
        let (tx, rx) = async_channel::unbounded();
        self.subscribers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(tx);
        rx
    }
}
