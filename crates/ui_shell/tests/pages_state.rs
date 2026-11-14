use hyperx_domain::{QueueJob, RunnerVersion};
use hyperx_ui_shell::pages::{
    SettingsCategory, format_bytes, format_eta, format_speed, move_job_down, move_job_up,
    reorder_queue_jobs, runner_filter_matches, validate_concurrent_downloads,
    validate_speed_limit_kbps,
};

#[test]
fn settings_categories_match_linux_ui_without_tray_and_runner_filter_works() {
    let cats = SettingsCategory::all();
    assert_eq!(
        cats,
        &[
            SettingsCategory::General,
            SettingsCategory::Downloads,
            SettingsCategory::Files,
            SettingsCategory::Compatibility,
            SettingsCategory::About,
        ]
    );

    for cat in cats {
        assert!(!cat.label().is_empty());
    }

    let v = RunnerVersion {
        version: "Proton-GE-9-20".into(),
        installed: true,
        downloading: false,
        progress: 1.0,
    };
    assert!(runner_filter_matches(&v, "ge-9"));
    assert!(runner_filter_matches(&v, "PROTON"));
    assert!(runner_filter_matches(&v, ""));
    assert!(runner_filter_matches(&v, "   "));
    assert!(!runner_filter_matches(&v, "wine-10"));
}

#[test]
fn download_formatting_and_queue_reorder_helpers() {
    // 1. Format bytes
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(1023), "1023 B");
    assert_eq!(format_bytes(1024), "1.00 KB");
    assert_eq!(format_bytes(1024 * 1024 * 5 + 512 * 1024), "5.50 MB");
    assert_eq!(format_bytes(1024 * 1024 * 1024 * 2), "2.00 GB");

    // 2. Format speed
    assert_eq!(format_speed(0), "0 B/s");
    assert_eq!(format_speed(500 * 1024), "500.00 KB/s");
    assert_eq!(format_speed(12 * 1024 * 1024), "12.00 MB/s");

    // 3. Format ETA
    assert_eq!(format_eta(0, 100), "Complete");
    assert_eq!(format_eta(1000, 0), "--");
    assert_eq!(format_eta(45, 1), "45s");
    assert_eq!(format_eta(125, 1), "2m 5s");
    assert_eq!(format_eta(3665, 1), "1h 1m");

    // 4. Queue reorder helpers
    let make_job = |id: &str| QueueJob {
        id: id.to_string(),
        install_id: id.to_string(),
        title: id.into(),
        progress: 0.0,
        bytes_downloaded: 0,
        total_bytes: 1000,
        speed_bps: 0,
    };

    let jobs = vec![make_job("A"), make_job("B"), make_job("C")];

    // Move up
    let up_b = move_job_up(&jobs, 1);
    assert_eq!(
        up_b,
        vec!["B".to_string(), "A".to_string(), "C".to_string()]
    );
    // Moving top element up should be a no-op
    assert_eq!(
        move_job_up(&jobs, 0),
        vec!["A".to_string(), "B".to_string(), "C".to_string()]
    );

    // Move down
    let down_b = move_job_down(&jobs, 1);
    assert_eq!(
        down_b,
        vec!["A".to_string(), "C".to_string(), "B".to_string()]
    );
    // Moving bottom element down should be a no-op
    assert_eq!(
        move_job_down(&jobs, 2),
        vec!["A".to_string(), "B".to_string(), "C".to_string()]
    );

    // Reorder arbitrary
    let reordered = reorder_queue_jobs(&jobs, 0, 2);
    assert_eq!(
        reordered,
        vec!["B".to_string(), "C".to_string(), "A".to_string()]
    );
}

#[test]
fn settings_input_validation_and_patch_helpers() {
    // Concurrent downloads: 1..=10
    assert_eq!(validate_concurrent_downloads("3"), Ok(3));
    assert_eq!(validate_concurrent_downloads("1"), Ok(1));
    assert_eq!(validate_concurrent_downloads("10"), Ok(10));
    assert!(validate_concurrent_downloads("0").is_err());
    assert!(validate_concurrent_downloads("11").is_err());
    assert!(validate_concurrent_downloads("abc").is_err());

    // Speed limit (KB/s): 0 = unlimited, otherwise positive integer
    assert_eq!(validate_speed_limit_kbps("0"), Ok(0));
    assert_eq!(validate_speed_limit_kbps("5000"), Ok(5000));
    assert_eq!(validate_speed_limit_kbps(""), Ok(0));
    assert!(validate_speed_limit_kbps("-5").is_err());
    assert!(validate_speed_limit_kbps("fast").is_err());
}

#[test]
fn design_tokens_page_scales_and_preset_accents_are_consistent() {
    use hyperx_ui_kit::tokens::DesignTokens;

    let t = DesignTokens::default();
    assert!(t.scale.page_sidebar_width_px > 0.0);
    assert!(t.scale.chart_height_px > 0.0);
    assert!(t.scale.color_swatch_size_px > 0.0);
    assert!(t.scale.list_item_height_sm_px > 0.0);
    assert!(t.scale.list_item_height_md_px > 0.0);

    assert_eq!(DesignTokens::PRESET_ACCENTS.len(), 5);
    for (name, accent) in DesignTokens::PRESET_ACCENTS {
        assert!(!name.is_empty());
        assert!(accent.alpha > 0.0);
        let themed = t.with_accent(*accent);
        assert_eq!(themed.colors.accent_primary, *accent);
    }
}

