//! Backend events, errors, and bootstrap models.

use std::collections::HashMap;

use crate::library::{GameEntry, InstallCard, InstallDetails};
use crate::navigation::InstallId;
use crate::queue::{JobProgressSample, QueueSnapshot};
use crate::settings::{EnvPreset, GlobalSettings, InstallSettings, RepoEntry, RunnerGroup};

/// Identifier for supported Steam Linux Runtime container versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SteamRuntimeId {
    SteamRt3,
    SteamRt4,
}

impl SteamRuntimeId {
    /// Directory / canonical identifier string (`"steamrt3"` or `"steamrt4"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SteamRt3 => "steamrt3",
            Self::SteamRt4 => "steamrt4",
        }
    }

    /// Human-friendly display name.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::SteamRt3 => "Steam Runtime 3 (Sniper)",
            Self::SteamRt4 => "Steam Runtime 4",
        }
    }
}

/// Status and metadata of a Steam Linux Runtime container installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamRuntimeInfo {
    pub id: SteamRuntimeId,
    pub name: String,
    pub installed: bool,
    pub entry_point_ok: bool,
    pub size_bytes: u64,
    pub version: Option<String>,
}

/// Metadata for a Wine/Proton prefix directory on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixEntryInfo {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub is_shared: bool,
    pub used_by_install_ids: Vec<InstallId>,
}

/// Initial launcher snapshot returned by bootstrap.
#[derive(Debug, Clone, PartialEq)]
pub struct BootstrapSnapshot {
    pub installs: Vec<InstallCard>,
    pub active_install_id: Option<InstallId>,
    pub queue: QueueSnapshot,
    pub runners: Vec<RunnerGroup>,
    pub repositories: Vec<RepoEntry>,
    pub catalog: Vec<GameEntry>,
    pub install_settings: HashMap<InstallId, InstallSettings>,
    pub global_settings: GlobalSettings,
    pub presets: Vec<EnvPreset>,
    pub steam_runtimes: Vec<SteamRuntimeInfo>,
    pub prefixes: Vec<PrefixEntryInfo>,
    pub connectivity: ConnectivityStatus,
    pub running_state: RunningState,
}

/// Network connectivity status of the launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectivityStatus {
    #[default]
    Online,
    Slow,
    Limited,
    Offline,
}

/// State of a launched game process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunningState {
    #[default]
    Idle,
    Preparing,
    Launching,
    Running,
}

/// Preset scenarios for testing UI-first flows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MockScenarioPreset {
    #[default]
    PopulatedIdle,
    EmptyLibrary,
    DownloadingAndQueued,
    RunnerInstalling,
    LimitedOffline,
}

/// Domain errors produced by launcher operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendError {
    Validation(String),
    NotFound(String),
    MockFailure(String),
    Io(String),
    Network(String),
    Runtime(String),
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Validation(msg) => write!(f, "Validation error: {msg}"),
            Self::NotFound(msg) => write!(f, "Not found: {msg}"),
            Self::MockFailure(msg) => write!(f, "Mock failure: {msg}"),
            Self::Io(msg) => write!(f, "IO error: {msg}"),
            Self::Network(msg) => write!(f, "Network error: {msg}"),
            Self::Runtime(msg) => write!(f, "Runtime error: {msg}"),
        }
    }
}

impl std::error::Error for BackendError {}

/// Reactive events emitted from backend to UI.
#[derive(Debug, Clone, PartialEq)]
pub enum BackendEvent {
    LibrarySynced(Vec<InstallCard>),
    CatalogSynced(Vec<GameEntry>),
    RepositoriesSynced(Vec<RepoEntry>),
    RunnersSynced(Vec<RunnerGroup>),
    InstallSelected(InstallDetails),
    InstallSettingsUpdated {
        install_id: InstallId,
        settings: InstallSettings,
    },
    GlobalSettingsUpdated(GlobalSettings),
    PresetsSynced(Vec<EnvPreset>),
    SteamRuntimesUpdated(Vec<SteamRuntimeInfo>),
    PrefixesUpdated(Vec<PrefixEntryInfo>),
    QueueUpdated(QueueSnapshot),
    JobProgress(JobProgressSample),
    RunnerProgress {
        version: String,
        progress: f32,
        installed: bool,
    },
    MediaCacheUpdated {
        game_id: String,
        image_path: Option<String>,
        video_path: Option<String>,
    },
    SessionChanged {
        connectivity: ConnectivityStatus,
        running: RunningState,
    },
    ExitRequested,
    Toast {
        message: String,
        is_error: bool,
        detail_log: Option<String>,
    },
}

impl BackendEvent {
    /// Creates a non-error informational toast event without extra audit detail.
    pub fn info_toast(message: impl Into<String>) -> Self {
        Self::Toast {
            message: message.into(),
            is_error: false,
            detail_log: None,
        }
    }

    /// Creates an error toast event paired with a technical audit detail log.
    pub fn error_toast(message: impl Into<String>, detail_log: impl Into<String>) -> Self {
        Self::Toast {
            message: message.into(),
            is_error: true,
            detail_log: Some(detail_log.into()),
        }
    }
}
