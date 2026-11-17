//! Runtime-agnostic asynchronous backend trait contract for HyperX Gaming Launcher.
//!
//! This crate intentionally has zero dependency on `tokio` or `gpui`. Futures are returned as
//! boxed `Send` trait objects (`BackendFuture<T>`) and reactive events flow through
//! `async_channel::Receiver<BackendEvent>`.

use std::future::Future;
use std::pin::Pin;

use hyperx_domain::{
    AddRepoRequest, AuthkeyMode, BackendError, BackendEvent, BootstrapSnapshot,
    CreateInstallRequest, EnvPreset, ExternalTarget, GameAction, GamePreflightInfo,
    GlobalSettingsPatch, InstallDetails, InstallId, InstallSettingPatch, QueueCommand, RepoInfo,
    SteamRuntimeId, UninstallOptions,
};

/// Runtime-agnostic boxed future returned by all asynchronous [`LauncherBackend`] methods.
pub type BackendFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Primary asynchronous backend boundary consumed by the HyperX Gaming Launcher UI.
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
    fn check_game_updates(&self) -> BackendFuture<Result<(), BackendError>>;
    fn verify_install(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>>;
    fn update_optional_packages(
        &self,
        install_id: &str,
        packages: Vec<String>,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn trigger_game_action(
        &self,
        install_id: &str,
        action: GameAction,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn queue_command(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>>;

    // Runners, Steam Runtime, Prefixes, Repos, Global Settings, & Utility
    fn install_runner(&self, version: &str) -> BackendFuture<Result<(), BackendError>>;
    fn remove_runner(&self, version: &str) -> BackendFuture<Result<(), BackendError>>;
    fn install_steam_runtime(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>>;
    fn repair_steam_runtime(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>>;
    fn uninstall_steam_runtime(&self, id: SteamRuntimeId) -> BackendFuture<Result<(), BackendError>>;
    fn delete_prefix(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>>;
    fn delete_game_data_in_prefix(
        &self,
        prefix_name: &str,
        install_id: &str,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn add_repository(&self, req: AddRepoRequest) -> BackendFuture<Result<RepoInfo, BackendError>>;
    fn toggle_manifest(
        &self,
        manifest_id: &str,
        enabled: bool,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn update_global_settings(
        &self,
        patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>>;
    fn save_env_preset(&self, preset: EnvPreset) -> BackendFuture<Result<(), BackendError>>;
    fn delete_env_preset(&self, preset_id: &str) -> BackendFuture<Result<(), BackendError>>;
    fn copy_authkey(
        &self,
        install_id: &str,
        mode: AuthkeyMode,
    ) -> BackendFuture<Result<String, BackendError>>;
    fn open_external(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>>;

    // Event Stream (Backend -> UI)
    fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent>;
}
