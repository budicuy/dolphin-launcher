use hyperx_domain::{determine_button_type, ButtonDetermineInput, ButtonType};

#[test]
fn button_priority_respects_pause_queued_update_resume_and_launch() {
    let base = ButtonDetermineInput {
        has_install: true,
        installed_version: Some("1.0.0"),
        latest_version: Some("1.1.0"),
        ignore_updates: false,
        has_resume_state: true,
        is_updating_resume: false,
        is_downloading: true,
        is_queued: true,
    };
    assert_eq!(determine_button_type(base.clone()), ButtonType::Pause);

    let mut queued = base.clone();
    queued.is_downloading = false;
    assert_eq!(determine_button_type(queued), ButtonType::Queued);

    let mut update_wins = base;
    update_wins.is_downloading = false;
    update_wins.is_queued = false;
    assert_eq!(determine_button_type(update_wins), ButtonType::Update);
}

#[test]
fn ignored_updates_falls_back_to_resume_or_launch() {
    let ignored = ButtonDetermineInput {
        has_install: true,
        installed_version: Some("1.0.0"),
        latest_version: Some("1.1.0"),
        ignore_updates: true,
        has_resume_state: false,
        is_updating_resume: false,
        is_downloading: false,
        is_queued: false,
    };
    assert_eq!(determine_button_type(ignored), ButtonType::Launch);

    let resume_fallback = ButtonDetermineInput {
        has_install: true,
        installed_version: Some("1.0.0"),
        latest_version: Some("1.1.0"),
        ignore_updates: true,
        has_resume_state: true,
        is_updating_resume: false,
        is_downloading: false,
        is_queued: false,
    };
    assert_eq!(determine_button_type(resume_fallback), ButtonType::Resume);
}

#[test]
fn missing_installation_returns_download() {
    let no_install = ButtonDetermineInput {
        has_install: false,
        installed_version: None,
        latest_version: Some("1.0.0"),
        ignore_updates: false,
        has_resume_state: false,
        is_updating_resume: false,
        is_downloading: false,
        is_queued: false,
    };
    assert_eq!(determine_button_type(no_install), ButtonType::Download);
}

#[test]
fn updating_resume_returns_resume_when_update_available() {
    let update_paused = ButtonDetermineInput {
        has_install: true,
        installed_version: Some("1.0.0"),
        latest_version: Some("1.1.0"),
        ignore_updates: false,
        has_resume_state: false,
        is_updating_resume: true,
        is_downloading: false,
        is_queued: false,
    };
    assert_eq!(determine_button_type(update_paused), ButtonType::Resume);
}
