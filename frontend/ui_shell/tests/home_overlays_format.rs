use hyperx_domain::{
    ButtonType, ConnectivityStatus, GameAction, InstallCard, InstallDetails, JobProgressSample,
    QueueJob, QueueSnapshot, RunningState,
};
use hyperx_components::button::ButtonTone;
use hyperx_ui_shell::state::QueueState;
use hyperx_ui_shell::views::home_overlays::{
    connectivity_banner_info, format_install_version_badge, format_speed_bps, map_button_tone,
    primary_button_presentation, resolve_active_action_state,
};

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
        background_video_path: None,
        installed_version: installed_version.into(),
        latest_version: latest_version.into(),
        sort_order: 0,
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
        active_jobs: Vec::new(),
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

    // Live telemetry tick updates progress & speed beyond initial snapshot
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
        background_video_path: None,
        version_synced: true,
        install_path: "/games/hsr".into(),
        installed_size_bytes: 0,
        selected_optional_packages: Vec::new(),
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

    // Incomplete initial install with no active/queued/paused job shows Download
    let fresh_card = make_card("endfield", "Arknights: Endfield", "0.0.0", "1.6.4");
    let download_state = resolve_active_action_state(&fresh_card, None, None, &empty_queue);
    assert_eq!(download_state.button_type, ButtonType::Download);

    // Pausing install sets is_pausing flag while running
    let mut pausing_queue = live_queue.clone();
    pausing_queue.snapshot.pausing_installs.push("hsr".into());
    let pausing_state = resolve_active_action_state(&card, Some(&details), None, &pausing_queue);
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
    use hyperx_domain::AfterLaunchAction;
    use hyperx_ui_shell::views::home_overlays::should_show_hide_to_tray_button;

    assert!(should_show_hide_to_tray_button(
        ButtonType::Launch,
        RunningState::Running,
        AfterLaunchAction::SystemTray
    ));

    // Must not appear before Running or in other After Launch modes or non-Launch button states.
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
fn home_overlays_has_no_legacy_welcome_screen_and_renders_clean_empty_fallback() {
    use std::path::Path;
    use std::sync::Arc;
    use gpui::{AppContext, QuitMode, WindowOptions};
    use hyperx_backend_api::LauncherBackend;
    use hyperx_components::tokens::DesignTokens;
    use hyperx_ui_shell::assets::HyperxAssetSource;
    use hyperx_ui_shell::state::{LibraryEntity, NavigationEntity, SessionEntity, SessionState};
    use hyperx_ui_shell::views::home_overlays::HomeOverlaysView;

    #[allow(dead_code)]
    #[path = "common/mod.rs"]
    mod test_common;

    let src_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/views/home_overlays/mod.rs");
    let src = std::fs::read_to_string(&src_path).expect("read home_overlays/mod.rs");
    for forbidden in [
        "render_empty_library",
        "Welcome to HyperX",
        "home_empty_library_prompt",
        "empty_library_open_catalog_btn",
    ] {
        assert!(
            !src.contains(forbidden),
            "Legacy welcome artifact `{forbidden}` must be removed from {}",
            src_path.display()
        );
    }

    // Even in extreme fallback (both installs and catalog empty), HomeOverlaysView draws cleanly.
    let app = gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let backend: Arc<dyn LauncherBackend> = Arc::new(test_common::StubBackend::new());
        let nav = cx.new(|_| NavigationEntity::new());
        let lib = cx.new(|_| LibraryEntity::new());
        let queue = cx.new(|_| hyperx_ui_shell::state::QueueUiEntity::new());
        let mut sess_state = SessionState::default();
        sess_state.connectivity = ConnectivityStatus::Offline;
        let sess = cx.new(|_| SessionEntity(sess_state));

        cx.spawn(async move |cx| {
            cx.update(|cx| {
                let win = cx
                    .open_window(WindowOptions::default(), move |_, cx| {
                        cx.new(|cx| HomeOverlaysView::new(backend, nav, lib, queue, sess, cx))
                    })
                    .expect("open headless HomeOverlaysView window");
                let any_win: gpui::AnyWindowHandle = win.into();
                let arena = cx
                    .update_window(any_win, |_, w, app| w.draw(app))
                    .expect("draw clean empty fallback without Welcome card");
                arena.clear(cx);
                cx.quit();
            });
        })
        .detach();
    });
}
