use hyperx_domain::{
    AfterLaunchAction, ButtonDetermineInput, ButtonType, ConnectivityStatus, GameAction,
    InstallCard, InstallDetails, InstallSettings, JobId, RunningState, determine_button_type,
};
use hyperx_components::button::ButtonTone;
use crate::state::queue::QueueState;

pub(super) fn clamped_percent(fraction: f32) -> u32 {
    if fraction.is_nan() {
        return 0;
    }
    (fraction.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// Formats the installation version badge string, omitting the 'v' prefix for non-numeric labels such as "Imported".
pub fn format_install_version_badge(ver: &str) -> String {
    let trimmed = ver.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.eq_ignore_ascii_case("imported") {
        "Imported".to_string()
    } else if trimmed.starts_with('v') || trimmed.starts_with('V') {
        trimmed.to_string()
    } else {
        format!("v{trimmed}")
    }
}

/// Maps domain [`ButtonType`] to its semantic [`ButtonTone`] from `DesignTokens`.
pub fn map_button_tone(button_type: ButtonType) -> ButtonTone {
    match button_type {
        ButtonType::Launch => ButtonTone::Primary,
        ButtonType::Download => ButtonTone::Blue,
        ButtonType::Update => ButtonTone::Green,
        ButtonType::Resume => ButtonTone::Amber,
        ButtonType::Pause => ButtonTone::Yellow,
        ButtonType::Queued => ButtonTone::Muted,
    }
}

/// Resolved visual state and click action for the primary HUD action button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimaryButtonPresentation {
    pub label: String,
    pub tone: ButtonTone,
    pub icon_path: &'static str,
    pub disabled: bool,
    pub action: Option<GameAction>,
}

/// Computes label, tone, icon, disabled state, and backend action for the primary button.
pub fn primary_button_presentation(
    button_type: ButtonType,
    running_state: RunningState,
    is_pausing: bool,
    progress: Option<f32>,
) -> PrimaryButtonPresentation {
    let tone = map_button_tone(button_type);
    match button_type {
        ButtonType::Launch => match running_state {
            RunningState::Idle => PrimaryButtonPresentation {
                label: "Play".to_string(),
                tone,
                icon_path: "icons/play.svg",
                disabled: false,
                action: Some(GameAction::Launch),
            },
            RunningState::Preparing => PrimaryButtonPresentation {
                label: "Preparing...".to_string(),
                tone,
                icon_path: "icons/play.svg",
                disabled: true,
                action: None,
            },
            RunningState::Launching => PrimaryButtonPresentation {
                label: "Launching...".to_string(),
                tone,
                icon_path: "icons/play.svg",
                disabled: true,
                action: None,
            },
            RunningState::Running => PrimaryButtonPresentation {
                label: "End Session".to_string(),
                tone: ButtonTone::Danger,
                icon_path: "icons/x.svg",
                disabled: false,
                action: Some(GameAction::Cancel),
            },
        },
        ButtonType::Download => PrimaryButtonPresentation {
            label: "Download".to_string(),
            tone,
            icon_path: "icons/download.svg",
            disabled: false,
            action: Some(GameAction::Download),
        },
        ButtonType::Update => PrimaryButtonPresentation {
            label: "Update".to_string(),
            tone,
            icon_path: "icons/refresh.svg",
            disabled: false,
            action: Some(GameAction::Update),
        },
        ButtonType::Resume => {
            let label = match progress {
                Some(p) => format!("Resume ({}%)", clamped_percent(p)),
                None => "Resume".to_string(),
            };
            PrimaryButtonPresentation {
                label,
                tone,
                icon_path: "icons/play.svg",
                disabled: false,
                action: Some(GameAction::Resume),
            }
        }
        ButtonType::Pause => {
            if is_pausing {
                PrimaryButtonPresentation {
                    label: "Pausing...".to_string(),
                    tone,
                    icon_path: "icons/pause.svg",
                    disabled: true,
                    action: None,
                }
            } else {
                let label = match progress {
                    Some(p) => format!("Pause ({}%)", clamped_percent(p)),
                    None => "Pause".to_string(),
                };
                PrimaryButtonPresentation {
                    label,
                    tone,
                    icon_path: "icons/pause.svg",
                    disabled: false,
                    action: Some(GameAction::Pause),
                }
            }
        }
        ButtonType::Queued => PrimaryButtonPresentation {
            label: "Queued".to_string(),
            tone,
            icon_path: "icons/download.svg",
            disabled: true,
            action: None,
        },
    }
}

/// Returns `true` when the single "Hide to Tray" action bar button should appear beside "End Session".
pub fn should_show_hide_to_tray_button(
    button_type: ButtonType,
    running_state: RunningState,
    after_launch: AfterLaunchAction,
) -> bool {
    button_type == ButtonType::Launch
        && running_state == RunningState::Running
        && after_launch.uses_system_tray()
}

/// Banner metadata displayed for non-online connectivity conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectivityBannerInfo {
    pub title: &'static str,
    pub message: &'static str,
    pub is_critical: bool,
}

/// Returns tailored banner metadata when connectivity is degraded or offline.
pub fn connectivity_banner_info(status: ConnectivityStatus) -> Option<ConnectivityBannerInfo> {
    match status {
        ConnectivityStatus::Online => None,
        ConnectivityStatus::Slow => Some(ConnectivityBannerInfo {
            title: "Slow Connection",
            message: "Network throughput is degraded. Downloads and updates may take longer than usual.",
            is_critical: false,
        }),
        ConnectivityStatus::Limited => Some(ConnectivityBannerInfo {
            title: "Limited Connectivity",
            message: "Connection is restricted. Background downloads are throttled until full access returns.",
            is_critical: false,
        }),
        ConnectivityStatus::Offline => Some(ConnectivityBannerInfo {
            title: "Offline Mode",
            message: "No network connection detected. Active downloads are paused; installed games can still be launched.",
            is_critical: true,
        }),
    }
}

/// Resolved live queue and button state for the active installation on HomeStage.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveActionState {
    pub button_type: ButtonType,
    pub active_job_id: Option<JobId>,
    pub active_job_title: Option<String>,
    pub progress: Option<f32>,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub speed_bps: Option<u64>,
    pub is_pausing: bool,
}

/// Combines install metadata, user settings, and live queue telemetry into button and progress state.
pub fn resolve_active_action_state(
    card: &InstallCard,
    details: Option<&InstallDetails>,
    _settings: Option<&InstallSettings>,
    queue: &QueueState,
) -> ActiveActionState {
    let install_id = &card.id;
    let running_job = queue
        .snapshot
        .active_jobs
        .iter()
        .find(|job| &job.install_id == install_id)
        .or_else(|| {
            queue
                .snapshot
                .running
                .as_ref()
                .filter(|job| &job.install_id == install_id)
        });
    let queued_job = queue
        .snapshot
        .queued
        .iter()
        .find(|job| &job.install_id == install_id);
    let paused_job = queue
        .snapshot
        .paused_jobs
        .iter()
        .find(|job| &job.install_id == install_id);

    let is_downloading = running_job.is_some();
    let is_queued = queued_job.is_some();
    let has_paused = paused_job.is_some();
    let is_pausing = queue
        .snapshot
        .pausing_installs
        .iter()
        .any(|id| id == install_id);

    let (active_job_id, active_job_title, progress, bytes_downloaded, total_bytes, speed_bps) =
        if let Some(job) = running_job {
            let (prog, dl, total, speed) = queue.live_stats_for(job);
            (
                Some(job.id.clone()),
                Some(job.title.clone()),
                Some(prog),
                dl,
                total,
                Some(speed),
            )
        } else if let Some(job) = queued_job {
            (
                Some(job.id.clone()),
                Some(job.title.clone()),
                Some(job.progress),
                job.bytes_downloaded,
                job.total_bytes,
                None,
            )
        } else if let Some(job) = paused_job {
            (
                Some(job.id.clone()),
                Some(job.title.clone()),
                Some(job.progress),
                job.bytes_downloaded,
                job.total_bytes,
                None,
            )
        } else {
            (None, None, None, 0, 0, None)
        };

    let installed_ver = details
        .map(|d| d.version.as_str())
        .unwrap_or(card.installed_version.as_str());
    let latest_ver = details
        .and_then(|d| d.latest_version.as_deref())
        .unwrap_or(card.latest_version.as_str());

    let has_install = installed_ver != "0.0.0" || has_paused;

    let button_type = determine_button_type(ButtonDetermineInput {
        has_install,
        installed_version: Some(installed_ver),
        latest_version: Some(latest_ver),
        has_resume_state: has_paused,
        is_updating_resume: has_paused,
        is_downloading,
        is_queued,
    });

    ActiveActionState {
        button_type,
        active_job_id,
        active_job_title,
        progress,
        bytes_downloaded,
        total_bytes,
        speed_bps,
        is_pausing,
    }
}

