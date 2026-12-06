//! Runtime-agnostic asynchronous backend trait contract for Dolphin Launcher.
//!
//! This crate intentionally has zero dependency on `tokio` or `gpui`. Futures are returned as
//! boxed `Send` trait objects (`BackendFuture<T>`) and reactive events flow through
//! `async_channel::Receiver<BackendEvent>`.

use std::future::Future;
use std::pin::Pin;

use dolphin_domain::{
    AppUpdateStatus, ArtworkCandidate, ArtworkImageOption, ArtworkProviderKind, ArtworkSearchKind,
    BackendError, BackendEvent, BootstrapSnapshot, CreateInstallRequest, ExternalTarget,
    GameAction, GamePreflightInfo, GlobalSettingsPatch, InstallDetails, InstallId,
    InstallSettingPatch, NativeProtonStatus, OptionalPackAction, QueueCommand, ShaderCacheInfo,
    UninstallOptions, VerifyScope,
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

    // Launcher Self-Updater
    fn check_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
        Box::pin(std::future::ready(Ok(AppUpdateStatus::default())))
    }
    fn install_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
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

    // Event Stream (Backend -> UI)
    fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent>;
}
