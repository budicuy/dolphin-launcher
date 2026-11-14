use hyperx_domain::{
    ButtonType, ConnectivityStatus, GameAction, InstallCard, InstallDetails, InstallSettings,
    JobProgressSample, QueueJob, QueueSnapshot, RunningState,
};
use hyperx_ui_kit::button::ButtonTone;
use hyperx_ui_shell::state::QueueState;
use hyperx_ui_shell::views::home_overlays::{
    connectivity_banner_info, format_last_played, format_playtime, format_speed_bps,
    map_button_tone, primary_button_presentation, resolve_active_action_state,
};

#[test]
fn play_stats_formatting_handles_zero_plural_today_yesterday_and_never() {
    assert_eq!(format_playtime(0), "0 minutes");
    assert_eq!(format_playtime(59), "0 minutes");
    assert_eq!(format_playtime(60), "1 minute");
    assert_eq!(format_playtime(120), "2 minutes");
    assert_eq!(format_playtime(3600), "1 hour");
    assert_eq!(format_playtime(7200), "2 hours");
    assert_eq!(format_playtime(3660), "1 hour 1 minute");
    assert_eq!(format_playtime(7320), "2 hours 2 minutes");

    let now = 1_763_126_400; // 2025-11-14 12:00:00 UTC
    assert_eq!(format_last_played(None, now), "Never");
    assert_eq!(format_last_played(Some(now - 3600), now), "Today");
    assert_eq!(format_last_played(Some(now), now), "Today");
    assert_eq!(format_last_played(Some(now - 86_400), now), "Yesterday");
}

#[test]
fn last_played_formats_older_dates_and_leap_years_in_pure_std() {
    let now = 1_763_126_400; // 2025-11-14 12:00:00 UTC
    assert_eq!(
        format_last_played(Some(now - 2 * 86_400), now),
        "Nov 12, 2025"
    );
    assert_eq!(
        format_last_played(Some(now - 5 * 86_400), now),
        "Nov 09, 2025"
    );
    assert_eq!(format_last_played(Some(0), now), "Jan 01, 1970");
    assert_eq!(format_last_played(Some(-86_400), now), "Dec 31, 1969");
    // 2024-02-29 12:00:00 UTC
    assert_eq!(
        format_last_played(Some(1_709_208_000), now),
        "Feb 29, 2024"
    );
}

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
    assert_eq!(running.label, "Running");
    assert!(running.disabled);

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

    let queued = primary_button_presentation(ButtonType::Queued, RunningState::Idle, false, None);
    assert_eq!(queued.label, "Queued");
    assert_eq!(queued.tone, ButtonTone::Muted);
    assert!(queued.disabled);
    assert_eq!(queued.action, None);
}

#[test]
fn connectivity_banner_visibility_matches_non_online_statuses() {
    assert!(connectivity_banner_info(ConnectivityStatus::Online).is_none());

    let slow = connectivity_banner_info(ConnectivityStatus::Slow).expect("Slow must show banner");
    assert!(!slow.is_critical);
    assert!(!slow.title.is_empty());
    assert!(!slow.message.is_empty());

    let limited =
        connectivity_banner_info(ConnectivityStatus::Limited).expect("Limited must show banner");
    assert!(!limited.is_critical);
    assert!(!limited.title.is_empty());
    assert!(!limited.message.is_empty());

    let offline =
        connectivity_banner_info(ConnectivityStatus::Offline).expect("Offline must show banner");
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
        background_path: None,
        installed_version: installed_version.into(),
        latest_version: latest_version.into(),
        sort_order: 0,
    }
}

#[test]
fn resolve_active_action_state_reflects_live_queue_progress_and_missing_details() {
    let card = make_card("aether", "Aether Vanguard", "1.8.0", "1.9.0");

    let empty_queue = QueueState::default();
    let update_state = resolve_active_action_state(&card, None, None, &empty_queue);
    assert_eq!(update_state.button_type, ButtonType::Update);
    assert_eq!(update_state.progress, None);
    assert!(!update_state.is_pausing);

    let ignored_settings = InstallSettings {
        install_id: "aether".into(),
        ignore_updates: true,
        ..InstallSettings::default()
    };
    let launch_when_ignored =
        resolve_active_action_state(&card, None, Some(&ignored_settings), &empty_queue);
    assert_eq!(launch_when_ignored.button_type, ButtonType::Launch);

    let mut live_queue = QueueState::default();
    live_queue.update_snapshot(QueueSnapshot {
        running: Some(QueueJob {
            id: "job-1".into(),
            install_id: "aether".into(),
            title: "Aether Vanguard 1.9.0 Update".into(),
            progress: 0.20,
            bytes_downloaded: 2_000_000_000,
            total_bytes: 10_000_000_000,
            speed_bps: 50_000_000,
        }),
        queued: vec![QueueJob {
            id: "job-2".into(),
            install_id: "chrono".into(),
            title: "Chrono Drift Preload".into(),
            progress: 0.0,
            bytes_downloaded: 0,
            total_bytes: 5_000_000_000,
            speed_bps: 0,
        }],
        paused_jobs: vec![QueueJob {
            id: "job-3".into(),
            install_id: "starfall".into(),
            title: "Starfall Update".into(),
            progress: 0.61,
            bytes_downloaded: 610,
            total_bytes: 1000,
            speed_bps: 0,
        }],
        pausing_installs: Vec::new(),
        completed: Vec::new(),
    });

    // Live telemetry tick updates progress & speed beyond initial snapshot
    live_queue.record_progress(JobProgressSample {
        job_id: "job-1".into(),
        progress: 0.45,
        bytes_downloaded: 4_500_000_000,
        total_bytes: 10_000_000_000,
        speed_bps: 85_000_000,
    });

    let details = InstallDetails {
        id: "aether".into(),
        game_id: "aether".into(),
        display_name: "Aether Vanguard".into(),
        version: "1.8.0".into(),
        latest_version: Some("1.9.0".into()),
        banner_url: None,
        icon_url: None,
        playtime_seconds: 42_300,
        last_played_timestamp: None,
        preload_available: true,
        ignore_updates: false,
        install_path: "/games/aether".into(),
    };

    let active = resolve_active_action_state(&card, Some(&details), None, &live_queue);
    assert_eq!(active.button_type, ButtonType::Pause);
    assert_eq!(active.progress, Some(0.45));
    assert_eq!(active.speed_bps, Some(85_000_000));
    assert_eq!(format_speed_bps(85_000_000), "81.06 MB/s");
    assert_eq!(format_speed_bps(0), "0 B/s");

    let queued_card = make_card("chrono", "Chrono Drift", "3.1.0", "3.2.0");
    let queued_state = resolve_active_action_state(&queued_card, None, None, &live_queue);
    assert_eq!(queued_state.button_type, ButtonType::Queued);

    let paused_card = make_card("starfall", "Starfall Chronicles", "2.4.0", "2.5.0");
    let paused_state = resolve_active_action_state(&paused_card, None, None, &live_queue);
    assert_eq!(paused_state.button_type, ButtonType::Resume);
    assert_eq!(paused_state.progress, Some(0.61));

    // Incomplete initial install with no active/queued/paused job shows Download
    let fresh_card = make_card("nebula", "Nebula Protocol", "0.0.0", "1.0.0");
    let download_state = resolve_active_action_state(&fresh_card, None, None, &empty_queue);
    assert_eq!(download_state.button_type, ButtonType::Download);

    // Pausing install sets is_pausing flag while running
    let mut pausing_queue = live_queue.clone();
    pausing_queue.snapshot.pausing_installs.push("aether".into());
    let pausing_state = resolve_active_action_state(&card, Some(&details), None, &pausing_queue);
    assert_eq!(pausing_state.button_type, ButtonType::Pause);
    assert!(pausing_state.is_pausing);
}
