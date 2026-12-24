use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_channel::Sender;
use dolphin_backend_api::{BackendFuture, LauncherBackend};
use dolphin_domain::{
    BackendError, BackendEvent, BootstrapSnapshot, ConnectivityStatus,
    CreateInstallRequest, ExternalTarget, GameAction, GamePreflightInfo,
    GlobalSettings, GlobalSettingsPatch, InstallCard, InstallDetails, InstallId,
    InstallSettingPatch, InstallSettings, NativeProtonStatus, QueueCommand, QueueSnapshot,
    RunningState, ShaderCacheInfo, UninstallOptions, builtin_catalog_entries,
};

/// Minimal in-memory `LauncherBackend` stub for `dolphin-ui-shell` integration tests.
pub struct StubBackend {
    subscribers: Mutex<Vec<Sender<BackendEvent>>>,
    install_settings: Mutex<HashMap<InstallId, InstallSettings>>,
    pub proton_checks: AtomicUsize,
    pub proton_updates: AtomicUsize,
    pub proton_repairs: AtomicUsize,
    pub proton_error: Mutex<Option<String>>,
    pub shader_cache_info: Mutex<ShaderCacheInfo>,
    pub shader_open_calls: AtomicUsize,
    pub shader_clear_calls: AtomicUsize,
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
            proton_checks: AtomicUsize::new(0),
            proton_updates: AtomicUsize::new(0),
            proton_repairs: AtomicUsize::new(0),
            proton_error: Mutex::new(None),
            shader_cache_info: Mutex::new(ShaderCacheInfo {
                path: "/tmp/dolphin-shadercache/genshin-impact".to_string(),
                size_bytes: 406_218_342,
                exists: true,
            }),
            shader_open_calls: AtomicUsize::new(0),
            shader_clear_calls: AtomicUsize::new(0),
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
                    background_image_path: None,
                    installed_version: "7.2.0".into(),
                    latest_version: "7.2.0".into(),
                    sort_order: 0,
                    is_local_game: false,
                    has_custom_background: false,
                    last_played_at: None,
                },
                InstallCard {
                    id: "hsr".into(),
                    game_id: "hsr".into(),
                    display_name: "Honkai: Star Rail".into(),
                    icon_path: Some("game_icons/hsr.png".into()),
                    background_image_path: None,
                    installed_version: "4.6.0".into(),
                    latest_version: "4.7.0".into(),
                    sort_order: 1,
                    is_local_game: false,
                    has_custom_background: false,
                    last_played_at: None,
                },
            ],
            active_install_id: Some("genshin".into()),
            install_details: HashMap::new(),
            queue: QueueSnapshot::default(),
            native_proton: NativeProtonStatus {
                installed: true,
                version: Some("dolphin-proton-11.0-test".into()),
                path: Some("/usr/share/dolphin-proton".into()),
                ..Default::default()
            },
            dolphin_hud: dolphin_domain::DolphinHudStatus::default(),
            app_update: dolphin_domain::AppUpdateStatus::default(),
            catalog: builtin_catalog_entries(),
            install_settings: self
                .install_settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone(),
            global_settings: GlobalSettings::default(),
            prefixes: Vec::new(),
            xxmi: dolphin_domain::XxmiOverview::default(),
            connectivity: ConnectivityStatus::Online,
            running_state: RunningState::Idle,
            running_installs: HashMap::new(),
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
            icon_url: None,
            background_image_path: None,
            version_synced: true,
            install_path: String::new(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            has_custom_background: false,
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
            if let Some(v) = patch.wuwa_quality {
                settings.wuwa_quality = v;
            }
            if let Some(v) = patch.graphics_api {
                settings.graphics_api = v;
            }
            if let Some(v) = patch.skip_official_launcher {
                settings.skip_official_launcher = v;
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
            if let Some(v) = patch.shader_cache_size_gb {
                settings.shader_cache_size_gb = v;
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

    fn verify_install(
        &self,
        _install_id: &str,
        _scope: dolphin_domain::VerifyScope,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn manage_optional_package(
        &self,
        _install_id: &str,
        _package_id: &str,
        _action: dolphin_domain::OptionalPackAction,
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

    fn update_global_settings(
        &self,
        _patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn open_external(&self, _target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        ready(Ok(()))
    }

    fn check_proton_update(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.proton_checks.fetch_add(1, Ordering::SeqCst);
        if let Some(err) = self
            .proton_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        {
            return ready(Err(BackendError::Io(err)));
        }
        ready(Ok(NativeProtonStatus {
            installed: true,
            version: Some("dolphin-proton-11.0-test".into()),
            latest_version: Some("dolphin-proton-11.0-next".into()),
            update_available: true,
            health: dolphin_domain::ProtonHealth::Healthy,
            ..Default::default()
        }))
    }

    fn install_or_update_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.proton_updates.fetch_add(1, Ordering::SeqCst);
        if let Some(err) = self
            .proton_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        {
            return ready(Err(BackendError::Io(err)));
        }
        ready(Ok(NativeProtonStatus {
            installed: true,
            version: Some("dolphin-proton-11.0-next".into()),
            latest_version: Some("dolphin-proton-11.0-next".into()),
            update_available: false,
            health: dolphin_domain::ProtonHealth::Healthy,
            ..Default::default()
        }))
    }

    fn repair_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.proton_repairs.fetch_add(1, Ordering::SeqCst);
        if let Some(err) = self
            .proton_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        {
            return ready(Err(BackendError::Io(err)));
        }
        ready(Ok(NativeProtonStatus {
            installed: true,
            version: Some("dolphin-proton-11.0-test".into()),
            health: dolphin_domain::ProtonHealth::Healthy,
            ..Default::default()
        }))
    }

    fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent> {
        let (tx, rx) = async_channel::unbounded();
        self.subscribers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(tx);
        rx
    }

    fn get_shader_cache_info(
        &self,
        _install_id: &str,
    ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
        let info = self
            .shader_cache_info
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        ready(Ok(info))
    }

    fn open_shader_cache_dir(&self, _install_id: &str) -> BackendFuture<Result<(), BackendError>> {
        self.shader_open_calls.fetch_add(1, Ordering::SeqCst);
        ready(Ok(()))
    }

    fn clear_shader_cache(
        &self,
        _install_id: &str,
    ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
        self.shader_clear_calls.fetch_add(1, Ordering::SeqCst);
        let mut info = self
            .shader_cache_info
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        info.size_bytes = 0;
        info.exists = false;
        ready(Ok(info.clone()))
    }
}
