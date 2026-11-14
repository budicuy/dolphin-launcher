//! Backend events, errors, and bootstrap models.

use crate::library::{InstallCard, InstallDetails};
use crate::navigation::InstallId;
use crate::queue::{JobProgressSample, QueueSnapshot};
use crate::settings::{GlobalSettings, RepoEntry, RunnerGroup};

/// Initial launcher snapshot returned by bootstrap.
#[derive(Debug, Clone, PartialEq)]
pub struct BootstrapSnapshot {
    pub installs: Vec<InstallCard>,
    pub active_install_id: Option<InstallId>,
    pub queue: QueueSnapshot,
    pub runners: Vec<RunnerGroup>,
    pub repositories: Vec<RepoEntry>,
    pub global_settings: GlobalSettings,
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
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Validation(msg) => write!(f, "Validation error: {msg}"),
            Self::NotFound(msg) => write!(f, "Not found: {msg}"),
            Self::MockFailure(msg) => write!(f, "Mock failure: {msg}"),
        }
    }
}

impl std::error::Error for BackendError {}

/// Reactive events emitted from backend to UI.
#[derive(Debug, Clone, PartialEq)]
pub enum BackendEvent {
    LibrarySynced(Vec<InstallCard>),
    InstallSelected(InstallDetails),
    QueueUpdated(QueueSnapshot),
    JobProgress(JobProgressSample),
    RunnerProgress {
        version: String,
        progress: f32,
        installed: bool,
    },
    SessionChanged {
        connectivity: ConnectivityStatus,
        running: RunningState,
    },
    Toast {
        message: String,
        is_error: bool,
    },
}
