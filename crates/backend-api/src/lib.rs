//! Runtime-agnostic asynchronous backend trait contract for Dolphin Launcher.
//!
//! This crate intentionally has zero dependency on `tokio` or `gpui`. Futures are returned as
//! boxed `Send` trait objects (`BackendFuture<T>`) and reactive events flow through
//! `async_channel::Receiver<BackendEvent>`.

use std::future::Future;
use std::pin::Pin;

use dolphin_domain::{
    AppUpdateStatus, ArtworkCandidate, ArtworkImageOption, ArtworkProviderKind, ArtworkSearchKind,
    BackendError, BackendEvent, BootstrapSnapshot, CreateInstallRequest, DolphinHudStatus,
    ExternalTarget, GameAction, GamePreflightInfo, GlobalSettingsPatch, InstallDetails, InstallId,
    InstallSettingPatch, InstallStorageSummary, LocalRuntimeOverview, LocalRuntimeSettings,
    NativeProtonStatus, OptionalPackAction, PrefixRelocateMode, ProtonVariant, QueueCommand,
    ShaderCacheInfo, SteamRtVariant, UninstallOptions, VerifyScope, XxmiDeleteMode, XxmiOverview,
    XxmiPackageId,
};

/// Runtime-agnostic boxed future returned by all asynchronous [`LauncherBackend`] methods.
pub type BackendFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Primary asynchronous backend boundary consumed by the Dolphin Launcher UI.
pub trait LauncherBackend: Send + Sync {
    /// Loads the initial launcher state snapshot on startup.
    fn bootstrap(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>>;

    // Library & UI Operations
    fn select_install(&self, id: &str) -> BackendFuture<Result<InstallDetails, BackendError>>;
    fn add_install(
        &self,
        req: CreateInstallRequest,
    ) -> BackendFuture<Result<InstallId, BackendError>>;
    fn reorder_installs(
        &self,
        ordered_ids: Vec<InstallId>,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn update_install_setting(
        &self,
        id: &str,
        patch: InstallSettingPatch,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn remove_install(
        &self,
        id: &str,
        opts: UninstallOptions,
    ) -> BackendFuture<Result<(), BackendError>>;

    // Actions & Queue
    fn resolve_game_preflight(
        &self,
        game_id: &str,
        install_dir: &str,
    ) -> BackendFuture<Result<GamePreflightInfo, BackendError>>;
    fn verify_install(
        &self,
        install_id: &str,
        scope: VerifyScope,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn manage_optional_package(
        &self,
        install_id: &str,
        package_id: &str,
        action: OptionalPackAction,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn trigger_game_action(
        &self,
        install_id: &str,
        action: GameAction,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn queue_command(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>>;

    // Prefixes, Repos, Global Settings, & Utility
    fn delete_prefix(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>>;
    /// Returns the last-known cached install storage summaries synchronously from memory.
    fn cached_storage_summary(&self) -> Vec<InstallStorageSummary> {
        Vec::new()
    }
    /// Recomputes live installed game sizes and refreshes Wine prefix sizes.
    fn refresh_storage_summary(
        &self,
    ) -> BackendFuture<Result<Vec<InstallStorageSummary>, BackendError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
    fn relocate_game_prefix(
        &self,
        _install_id: &str,
        _new_prefix_dir: &str,
        _mode: PrefixRelocateMode,
    ) -> BackendFuture<Result<InstallDetails, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Runtime(
            "relocate_game_prefix is not implemented".to_string(),
        ))))
    }
    /// Re-points an installation directory path (without moving game files on disk) and
    /// optionally updates the executable path in lockstep.
    fn update_install_path(
        &self,
        _install_id: &str,
        _new_install_dir: &str,
        _new_executable_path: Option<&str>,
    ) -> BackendFuture<Result<InstallDetails, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Runtime(
            "update_install_path is not implemented".to_string(),
        ))))
    }
    fn delete_game_data_in_prefix(
        &self,
        prefix_name: &str,
        install_id: &str,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn update_global_settings(
        &self,
        patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn open_external(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>>;

    // Per-Game Shader Cache
    fn get_shader_cache_info(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>>;
    fn open_shader_cache_dir(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>>;
    fn clear_shader_cache(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>>;

    // Dolphin Proton Management
    fn check_proton_update(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>>;
    fn install_or_update_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>>;
    fn repair_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>>;

    // Dolphin HUD Management
    fn check_dolphin_hud_update(&self) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
        Box::pin(std::future::ready(Ok(DolphinHudStatus::default())))
    }
    fn install_or_update_dolphin_hud(
        &self,
    ) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
        Box::pin(std::future::ready(Ok(DolphinHudStatus::default())))
    }
    fn repair_dolphin_hud(&self) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
        Box::pin(std::future::ready(Ok(DolphinHudStatus::default())))
    }
    fn delete_dolphin_hud(&self) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
        Box::pin(std::future::ready(Ok(DolphinHudStatus::default())))
    }

    // Launcher Self-Updater
    fn check_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
        Box::pin(std::future::ready(Ok(AppUpdateStatus::default())))
    }
    fn install_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
        Box::pin(std::future::ready(Ok(AppUpdateStatus::default())))
    }
    fn repair_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
        Box::pin(std::future::ready(Ok(AppUpdateStatus::default())))
    }
    fn request_restart_for_update(&self) -> BackendFuture<Result<(), BackendError>> {
        Box::pin(std::future::ready(Ok(())))
    }

    // Artwork Search & Preview (Local Games & Appearance Customization)
    fn search_game_artwork(
        &self,
        _query: &str,
    ) -> BackendFuture<Result<Vec<ArtworkCandidate>, BackendError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
    fn search_artwork_images(
        &self,
        _query: &str,
        _kind: ArtworkSearchKind,
    ) -> BackendFuture<Result<Vec<ArtworkImageOption>, BackendError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
    fn search_artwork_images_with_provider(
        &self,
        query: &str,
        kind: ArtworkSearchKind,
        provider: Option<ArtworkProviderKind>,
    ) -> BackendFuture<Result<Vec<ArtworkImageOption>, BackendError>> {
        let _ = provider;
        self.search_artwork_images(query, kind)
    }
    fn fetch_artwork_preview(&self, _url: &str) -> BackendFuture<Result<String, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Runtime(
            "Artwork preview not supported by this backend".into(),
        ))))
    }

    // XXMI Mod Loader Management (Global Settings)
    fn get_xxmi_overview(&self) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(XxmiOverview::default())))
    }
    fn set_xxmi_enabled(
        &self,
        _enabled: bool,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(XxmiOverview::default())))
    }
    fn set_xxmi_game_enabled(
        &self,
        _game_id: &str,
        _enabled: bool,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(XxmiOverview::default())))
    }
    fn check_xxmi_updates(&self) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(XxmiOverview::default())))
    }
    fn download_or_update_xxmi_package(
        &self,
        _pkg: XxmiPackageId,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(XxmiOverview::default())))
    }
    fn download_or_update_xxmi_package_with_options(
        &self,
        pkg: XxmiPackageId,
        _clean_existing_user_data: bool,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        self.download_or_update_xxmi_package(pkg)
    }
    fn delete_xxmi(
        &self,
        _mode: XxmiDeleteMode,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(XxmiOverview::default())))
    }
    fn delete_xxmi_package(
        &self,
        _pkg: XxmiPackageId,
        _mode: XxmiDeleteMode,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(XxmiOverview::default())))
    }
    fn open_xxmi_mods_dir(&self, _game_id: &str) -> BackendFuture<Result<(), BackendError>> {
        Box::pin(std::future::ready(Ok(())))
    }
    fn download_or_update_nrmm(&self) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(XxmiOverview::default())))
    }
    fn launch_nrmm(&self) -> BackendFuture<Result<(), BackendError>> {
        Box::pin(std::future::ready(Ok(())))
    }
    fn set_nrmm_auto_launch(
        &self,
        _enabled: bool,
    ) -> BackendFuture<Result<XxmiOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(XxmiOverview::default())))
    }

    // Local Game Runtime Management (isolated umu-run / SteamRT / Proton)
    fn get_local_runtime_overview(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Ok(LocalRuntimeOverview::default())))
    }
    fn refresh_local_runtime_releases(
        &self,
        _variant: Option<ProtonVariant>,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn install_or_update_umu(&self) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn remove_umu(&self) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn install_or_update_steamrt(
        &self,
        _variant: SteamRtVariant,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn remove_steamrt(
        &self,
        _variant: SteamRtVariant,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn install_proton_release(
        &self,
        _variant: ProtonVariant,
        _tag: String,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn remove_proton(
        &self,
        _folder_name: String,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn install_or_update_anticheat(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn remove_anticheat(&self) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn install_or_update_voices(&self) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn remove_voices(&self) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn cancel_local_runtime_operation(&self) -> BackendFuture<Result<(), BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn open_local_runtime_dir(&self) -> BackendFuture<Result<(), BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }
    fn update_local_runtime_settings(
        &self,
        _settings: LocalRuntimeSettings,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        Box::pin(std::future::ready(Err(BackendError::Validation(
            "Local runtime not supported by this backend".into(),
        ))))
    }

    // Event Stream (Backend -> UI)
    fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent>;
}
