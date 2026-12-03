//! Pure presentation helpers for HomeStage overlay controls, version badges,
//! connectivity banners, and active action state resolution.

use dolphin_app_state::QueueState;
use dolphin_domain::{
    AfterLaunchAction, ButtonTone, ButtonType, ConnectivityStatus, GameAction, InstallCard,
    InstallDetails, InstallSettings, JobId, RunningState,
};

/// Clamps a normalized progress fraction to integer percentage `0..=100`.
pub fn clamped_percent(fraction: f32) -> u8 {
    if fraction.is_nan() {
        return 0;
    }
    (fraction.clamp(0.0, 1.0) * 100.0).round() as u8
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

/// Maps domain [`ButtonType`] to its semantic [`ButtonTone`].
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

/// Transient visual overlay applied to the primary CTA button during manual/pre-launch version checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryActionOverlay {
    Normal,
    CheckingUpdate,
    UpToDate,
}

/// Applies a transient update-check presentation overlay (`Checking Update...` or `Up to Date`)
/// on top of a base [`PrimaryButtonPresentation`].
pub fn apply_primary_action_overlay(
    base: PrimaryButtonPresentation,
    overlay: PrimaryActionOverlay,
) -> PrimaryButtonPresentation {
    match overlay {
        PrimaryActionOverlay::Normal => base,
        PrimaryActionOverlay::CheckingUpdate => PrimaryButtonPresentation {
            label: "Checking Update...".to_string(),
            tone: ButtonTone::Muted,
            icon_path: "icons/refresh.svg",
            disabled: true,
            action: None,
        },
        PrimaryActionOverlay::UpToDate => PrimaryButtonPresentation {
            label: "Up to Date".to_string(),
            tone: ButtonTone::Green,
            icon_path: "icons/check.svg",
            disabled: true,
            action: None,
        },
    }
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

fn job_matches_card_fallback(job: &dolphin_domain::QueueJob, card: &InstallCard) -> bool {
    if card.installed_version != "0.0.0" {
        return false;
    }
    if job.install_id == card.game_id {
        return true;
    }
    job.install_id
        .strip_prefix(card.game_id.as_str())
        .is_some_and(|rest| rest.starts_with('-'))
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
        .running
        .as_ref()
        .filter(|job| &job.install_id == install_id)
        .or_else(|| {
            queue
                .snapshot
                .running
                .as_ref()
                .filter(|job| job_matches_card_fallback(job, card))
        });
    let queued_job = queue
        .snapshot
        .queued
        .iter()
        .find(|job| &job.install_id == install_id)
        .or_else(|| {
            queue
                .snapshot
                .queued
                .iter()
                .find(|job| job_matches_card_fallback(job, card))
        });
    let paused_job = queue
        .snapshot
        .paused_jobs
        .iter()
        .find(|job| &job.install_id == install_id)
        .or_else(|| {
            queue
                .snapshot
                .paused_jobs
                .iter()
                .find(|job| job_matches_card_fallback(job, card))
        });

    let is_downloading = running_job.is_some();
    let is_queued = queued_job.is_some();
    let has_paused = paused_job.is_some();
    let matched_install_id = running_job
        .or(queued_job)
        .or(paused_job)
        .map(|j| j.install_id.as_str())
        .unwrap_or(install_id.as_str());
    let is_pausing = queue
        .snapshot
        .pausing_installs
        .iter()
        .any(|id| id == matched_install_id || id == install_id);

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

    let button_type = dolphin_domain::determine_button_type(dolphin_domain::ButtonDetermineInput {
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

#[cfg(test)]
mod tests {
    use dolphin_app_state::format_speed_bps;
    use dolphin_domain::{JobProgressSample, QueueJob, QueueSnapshot};

    use super::*;

    #[test]
    fn primary_button_tone_and_presentation_cover_all_states() {
        assert_eq!(map_button_tone(ButtonType::Launch), ButtonTone::Primary);
        assert_eq!(map_button_tone(ButtonType::Download), ButtonTone::Blue);
        assert_eq!(map_button_tone(ButtonType::Update), ButtonTone::Green);
        assert_eq!(map_button_tone(ButtonType::Resume), ButtonTone::Amber);
        assert_eq!(map_button_tone(ButtonType::Pause), ButtonTone::Yellow);
        assert_eq!(map_button_tone(ButtonType::Queued), ButtonTone::Muted);

        let play = primary_button_presentation(ButtonType::Launch, RunningState::Idle, false, None);
        assert_eq!(play.label, "Play");
        assert_eq!(play.tone, ButtonTone::Primary);
        assert!(!play.disabled);
        assert_eq!(play.action, Some(GameAction::Launch));

        let prep =
            primary_button_presentation(ButtonType::Launch, RunningState::Preparing, false, None);
        assert_eq!(prep.label, "Preparing...");
        assert!(prep.disabled);
        assert_eq!(prep.action, None);

        let launching =
            primary_button_presentation(ButtonType::Launch, RunningState::Launching, false, None);
        assert_eq!(launching.label, "Launching...");
        assert!(launching.disabled);

        let running =
            primary_button_presentation(ButtonType::Launch, RunningState::Running, false, None);
        assert_eq!(running.label, "End Session");
        assert_eq!(running.tone, ButtonTone::Danger);
        assert!(!running.disabled);
        assert_eq!(running.action, Some(GameAction::Cancel));

        let dl = primary_button_presentation(ButtonType::Download, RunningState::Idle, false, None);
        assert_eq!(dl.label, "Download");
        assert_eq!(dl.tone, ButtonTone::Blue);
        assert!(!dl.disabled);
        assert_eq!(dl.action, Some(GameAction::Download));

        let upd = primary_button_presentation(ButtonType::Update, RunningState::Idle, false, None);
        assert_eq!(upd.label, "Update");
        assert_eq!(upd.tone, ButtonTone::Green);
        assert!(!upd.disabled);
        assert_eq!(upd.action, Some(GameAction::Update));

        let checking =
            apply_primary_action_overlay(play.clone(), PrimaryActionOverlay::CheckingUpdate);
        assert_eq!(checking.label, "Checking Update...");
        assert!(checking.disabled);
        assert_eq!(checking.action, None);
        assert_eq!(checking.icon_path, "icons/refresh.svg");

        let up_to_date =
            apply_primary_action_overlay(play.clone(), PrimaryActionOverlay::UpToDate);
        assert_eq!(up_to_date.label, "Up to Date");
        assert_eq!(up_to_date.tone, ButtonTone::Green);
        assert!(up_to_date.disabled);
        assert_eq!(up_to_date.action, None);
        assert_eq!(up_to_date.icon_path, "icons/check.svg");

        let normal = apply_primary_action_overlay(upd.clone(), PrimaryActionOverlay::Normal);
        assert_eq!(normal, upd);

        let pause =
            primary_button_presentation(ButtonType::Pause, RunningState::Idle, false, Some(0.34));
        assert_eq!(pause.label, "Pause (34%)");
        assert_eq!(pause.tone, ButtonTone::Yellow);
        assert!(!pause.disabled);
        assert_eq!(pause.action, Some(GameAction::Pause));

        let pausing =
            primary_button_presentation(ButtonType::Pause, RunningState::Idle, true, Some(0.34));
        assert_eq!(pausing.label, "Pausing...");
        assert_eq!(pausing.tone, ButtonTone::Yellow);
        assert!(pausing.disabled);
        assert_eq!(pausing.action, None);

        let resume =
            primary_button_presentation(ButtonType::Resume, RunningState::Idle, false, Some(0.52));
        assert_eq!(resume.label, "Resume (52%)");
        assert_eq!(resume.tone, ButtonTone::Amber);
        assert!(!resume.disabled);
        assert_eq!(resume.action, Some(GameAction::Resume));

        let queued =
            primary_button_presentation(ButtonType::Queued, RunningState::Idle, false, None);
        assert_eq!(queued.label, "Queued");
        assert_eq!(queued.tone, ButtonTone::Muted);
        assert!(queued.disabled);
        assert_eq!(queued.action, None);
    }

    #[test]
    fn clamped_percent_handles_nan_and_out_of_range() {
        assert_eq!(clamped_percent(f32::NAN), 0);
        assert_eq!(clamped_percent(-0.2), 0);
        assert_eq!(clamped_percent(0.0), 0);
        assert_eq!(clamped_percent(0.346), 35);
        assert_eq!(clamped_percent(0.996), 100);
        assert_eq!(clamped_percent(1.0), 100);
        assert_eq!(clamped_percent(1.8), 100);
    }

    #[test]
    fn connectivity_banner_visibility_matches_non_online_statuses() {
        assert!(connectivity_banner_info(ConnectivityStatus::Online).is_none());

        let slow =
            connectivity_banner_info(ConnectivityStatus::Slow).expect("Slow must show banner");
        assert!(!slow.is_critical);
        assert!(!slow.title.is_empty());
        assert!(!slow.message.is_empty());

        let limited = connectivity_banner_info(ConnectivityStatus::Limited)
            .expect("Limited must show banner");
        assert!(!limited.is_critical);
        assert!(!limited.title.is_empty());
        assert!(!limited.message.is_empty());

        let offline = connectivity_banner_info(ConnectivityStatus::Offline)
            .expect("Offline must show banner");
        assert!(offline.is_critical);
        assert!(!offline.title.is_empty());
        assert!(!offline.message.is_empty());
    }

    fn make_card(id: &str, name: &str, installed_version: &str, latest_version: &str) -> InstallCard {
        InstallCard {
            id: id.into(),
            game_id: id.into(),
            display_name: name.into(),
            icon_path: None,
            background_image_path: None,
            installed_version: installed_version.into(),
            latest_version: latest_version.into(),
            sort_order: 0,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        }
    }

    #[test]
    fn resolve_active_action_state_reflects_live_queue_progress_and_missing_details() {
        let card = make_card("hsr", "Honkai: Star Rail", "4.6.0", "4.7.0");

        let empty_queue = QueueState::default();
        let update_state = resolve_active_action_state(&card, None, None, &empty_queue);
        assert_eq!(update_state.button_type, ButtonType::Update);
        assert_eq!(update_state.progress, None);
        assert!(!update_state.is_pausing);

        let mut live_queue = QueueState::default();
        live_queue.update_snapshot(QueueSnapshot {
            running: Some(QueueJob {
                id: "job-1".into(),
                install_id: "hsr".into(),
                title: "Honkai: Star Rail 4.7.0 Update".into(),
                progress: 0.20,
                bytes_downloaded: 2_000_000_000,
                total_bytes: 10_000_000_000,
                speed_bps: 50_000_000,
            }),
            queued: vec![QueueJob {
                id: "job-2".into(),
                install_id: "zzz".into(),
                title: "Zenless Zone Zero Preload".into(),
                progress: 0.0,
                bytes_downloaded: 0,
                total_bytes: 5_000_000_000,
                speed_bps: 0,
            }],
            paused_jobs: vec![QueueJob {
                id: "job-3".into(),
                install_id: "genshin".into(),
                title: "Genshin Impact Update".into(),
                progress: 0.61,
                bytes_downloaded: 610,
                total_bytes: 1000,
                speed_bps: 0,
            }],
            pausing_installs: Vec::new(),
            completed: Vec::new(),
        });

        live_queue.record_progress(JobProgressSample {
            job_id: "job-1".into(),
            progress: 0.45,
            bytes_downloaded: 4_500_000_000,
            total_bytes: 10_000_000_000,
            speed_bps: 85_000_000,
            net_bps: 85_000_000,
            disk_bps: 85_000_000,
        });

        let details = InstallDetails {
            id: "hsr".into(),
            game_id: "hsr".into(),
            display_name: "Honkai: Star Rail".into(),
            version: "4.6.0".into(),
            latest_version: Some("4.7.0".into()),
            icon_url: None,
            background_image_path: None,
            version_synced: true,
            install_path: "/games/hsr".into(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            has_custom_background: false,
        };

        let active = resolve_active_action_state(&card, Some(&details), None, &live_queue);
        assert_eq!(active.button_type, ButtonType::Pause);
        assert_eq!(active.progress, Some(0.45));
        assert_eq!(active.speed_bps, Some(85_000_000));
        assert_eq!(
            live_queue.live_stats_for(live_queue.snapshot.running.as_ref().unwrap()),
            (0.45, 4_500_000_000, 10_000_000_000, 85_000_000)
        );
        assert_eq!(
            live_queue.live_stats_for(&live_queue.snapshot.queued[0]),
            (0.0, 0, 5_000_000_000, 0)
        );
        assert_eq!(format_speed_bps(85_000_000), "81.06 MB/s");
        assert_eq!(format_speed_bps(0), "0 B/s");

        let queued_card = make_card("zzz", "Zenless Zone Zero", "3.2.0", "3.3.0");
        let queued_state = resolve_active_action_state(&queued_card, None, None, &live_queue);
        assert_eq!(queued_state.button_type, ButtonType::Queued);

        let paused_card = make_card("genshin", "Genshin Impact", "7.2.0", "7.3.0");
        let paused_state = resolve_active_action_state(&paused_card, None, None, &live_queue);
        assert_eq!(paused_state.button_type, ButtonType::Resume);
        assert_eq!(paused_state.progress, Some(0.61));

        let fresh_card = make_card("endfield", "Arknights: Endfield", "0.0.0", "1.6.4");
        let download_state = resolve_active_action_state(&fresh_card, None, None, &empty_queue);
        assert_eq!(download_state.button_type, ButtonType::Download);

        let mut pausing_queue = live_queue.clone();
        pausing_queue.snapshot.pausing_installs.push("hsr".into());
        let pausing_state =
            resolve_active_action_state(&card, Some(&details), None, &pausing_queue);
        assert_eq!(pausing_state.button_type, ButtonType::Pause);
        assert!(pausing_state.is_pausing);
    }

    #[test]
    fn format_install_version_badge_handles_imported_and_semver() {
        assert_eq!(format_install_version_badge("Imported"), "Imported");
        assert_eq!(format_install_version_badge("imported"), "Imported");
        assert_eq!(format_install_version_badge("7.2.0"), "v7.2.0");
        assert_eq!(format_install_version_badge("v1.0.0"), "v1.0.0");
        assert_eq!(format_install_version_badge(""), "");
    }

    #[test]
    fn hide_to_tray_button_visibility_strictly_matches_running_system_tray_state() {
        assert!(should_show_hide_to_tray_button(
            ButtonType::Launch,
            RunningState::Running,
            AfterLaunchAction::SystemTray
        ));

        for state in [
            RunningState::Idle,
            RunningState::Preparing,
            RunningState::Launching,
        ] {
            assert!(!should_show_hide_to_tray_button(
                ButtonType::Launch,
                state,
                AfterLaunchAction::SystemTray
            ));
        }
        for action in [AfterLaunchAction::KeepOpen, AfterLaunchAction::ExitLauncher] {
            assert!(!should_show_hide_to_tray_button(
                ButtonType::Launch,
                RunningState::Running,
                action
            ));
        }
        for btype in [
            ButtonType::Download,
            ButtonType::Update,
            ButtonType::Resume,
            ButtonType::Pause,
            ButtonType::Queued,
        ] {
            assert!(!should_show_hide_to_tray_button(
                btype,
                RunningState::Running,
                AfterLaunchAction::SystemTray
            ));
        }
    }

    #[test]
    fn resolve_active_action_state_matches_fallback_install_ids_for_uninstalled_cards() {
        let mut queue = QueueState::default();
        queue.snapshot = QueueSnapshot {
            running: Some(QueueJob {
                id: "job-pgr".into(),
                install_id: "pgr-1".into(),
                title: "Punishing: Gray Raven 3.0.0".into(),
                progress: 0.25,
                bytes_downloaded: 250,
                total_bytes: 1000,
                speed_bps: 100,
            }),
            queued: vec![QueueJob {
                id: "job-wuwa".into(),
                install_id: "wuwa-2".into(),
                title: "Wuthering Waves".into(),
                progress: 0.0,
                bytes_downloaded: 0,
                total_bytes: 1000,
                speed_bps: 0,
            }],
            paused_jobs: vec![QueueJob {
                id: "job-zzz".into(),
                install_id: "zzz".into(),
                title: "Zenless Zone Zero".into(),
                progress: 0.5,
                bytes_downloaded: 500,
                total_bytes: 1000,
                speed_bps: 0,
            }],
            pausing_installs: vec!["pgr-1".into()],
            completed: Vec::new(),
        };

        let synthetic_pgr = make_card("pgr", "Punishing: Gray Raven", "0.0.0", "3.0.0");
        let pgr_state = resolve_active_action_state(&synthetic_pgr, None, None, &queue);
        assert_eq!(pgr_state.button_type, ButtonType::Pause);
        assert_eq!(pgr_state.active_job_id.as_deref(), Some("job-pgr"));
        assert!(pgr_state.is_pausing);

        let synthetic_wuwa = make_card("wuwa", "Wuthering Waves", "0.0.0", "2.0.0");
        let wuwa_state = resolve_active_action_state(&synthetic_wuwa, None, None, &queue);
        assert_eq!(wuwa_state.button_type, ButtonType::Queued);
        assert_eq!(wuwa_state.active_job_id.as_deref(), Some("job-wuwa"));

        let orphan_zzz = InstallCard {
            id: "zzz-orphan".into(),
            game_id: "zzz".into(),
            display_name: "Zenless Zone Zero".into(),
            icon_path: None,
            background_image_path: None,
            installed_version: "0.0.0".into(),
            latest_version: "1.0.0".into(),
            sort_order: 0,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        };
        let zzz_state = resolve_active_action_state(&orphan_zzz, None, None, &queue);
        assert_eq!(zzz_state.button_type, ButtonType::Resume);
        assert_eq!(zzz_state.active_job_id.as_deref(), Some("job-zzz"));

        // An already-installed card with a different install_id must NOT match another instance's job.
        let installed_pgr = make_card("pgr", "Punishing: Gray Raven", "2.9.0", "3.0.0");
        let installed_state = resolve_active_action_state(&installed_pgr, None, None, &queue);
        assert_eq!(installed_state.button_type, ButtonType::Update);
        assert_eq!(installed_state.active_job_id, None);
    }

    #[test]
    fn resolve_active_action_state_returns_update_after_library_sync_updates_details() {
        let mut library = dolphin_app_state::LibraryState::default();
        library.set_details(InstallDetails {
            id: "zzz".into(),
            game_id: "zzz".into(),
            display_name: "Zenless Zone Zero".into(),
            version: "3.3.0".into(),
            latest_version: Some("3.3.0".into()),
            icon_url: None,
            background_image_path: None,
            version_synced: true,
            install_path: "/games/zzz".into(),
            installed_size_bytes: 100,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            has_custom_background: false,
        });
        let updated_card = make_card("zzz", "Zenless Zone Zero", "3.3.0", "3.4.0");
        library.update_installs(vec![updated_card.clone()]);

        let details = library.details.get("zzz");
        let queue = QueueState::default();
        let state = resolve_active_action_state(&updated_card, details, None, &queue);
        assert_eq!(state.button_type, ButtonType::Update);
    }

}
