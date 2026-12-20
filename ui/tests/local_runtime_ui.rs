//! Headless GPUI integration tests for Local Game Runtime prerequisite gating
//! modal, settings redirect flag, and gamepad navigation.

use dolphin_app_state::{LibraryState, QueueState, SessionState};
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{
    ActivePopup, BackendEvent, InstalledProtonInfo, LocalRuntimeOverview, LocalRuntimeStatus,
    ProtonVariant,
};
use dolphin_gamepad::GamepadCommand;
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{
    DispatchTarget, NavigationEntity, SessionEntity, dispatch_backend_event_sync,
};
use dolphin_ui::popups::{LocalRuntimeRequiredModal, open_add_local_game_or_gate};
use gpui::{App, AppContext, QuitMode, WindowOptions};

fn ready_overview() -> LocalRuntimeOverview {
    let mut status = LocalRuntimeStatus {
        has_python3: true,
        umu_installed: true,
        umu_version: Some("1.4.4-patch".to_string()),
        steamrt4_installed: true,
        installed_protons: vec![InstalledProtonInfo {
            folder_name: "GE-Proton9-25".to_string(),
            variant: Some(ProtonVariant::Ge),
            version: Some("GE-Proton9-25".to_string()),
            path: "/tmp/local-runtime/Steam/compatibilitytools.d/GE-Proton9-25".to_string(),
            size_bytes: 1_024_000,
        }],
        ..Default::default()
    };
    status.recompute_readiness();
    assert!(status.is_ready);
    LocalRuntimeOverview {
        status,
        ..Default::default()
    }
}

fn incomplete_overview() -> LocalRuntimeOverview {
    let mut status = LocalRuntimeStatus {
        has_python3: true,
        umu_installed: false,
        steamrt4_installed: false,
        steamrt3_installed: false,
        installed_protons: Vec::new(),
        ..Default::default()
    };
    status.recompute_readiness();
    assert!(!status.is_ready);
    LocalRuntimeOverview {
        status,
        ..Default::default()
    }
}

#[test]
fn add_local_game_opens_required_modal_when_runtime_not_ready_and_redirects_to_settings() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(incomplete_overview());
                        s
                    });

                    open_add_local_game_or_gate(&nav, &session, cx);
                    assert_eq!(nav.read(cx).popup, ActivePopup::LocalRuntimeRequired);
                    assert!(!nav.update(cx, |n, _| n.take_open_local_game_settings()));

                    let modal = cx.new(|cx| {
                        LocalRuntimeRequiredModal::new(nav.clone(), session.clone(), cx)
                    });
                    modal.update(cx, |m, cx| {
                        m.go_to_setup(cx);
                    });

                    assert_eq!(nav.read(cx).popup, ActivePopup::None);
                    assert!(nav.update(cx, |n, _| n.take_open_local_game_settings()));
                    // Flag must be one-shot.
                    assert!(!nav.update(cx, |n, _| n.take_open_local_game_settings()));
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn add_local_game_opens_add_modal_when_runtime_ready() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ready_overview());
                        s
                    });

                    open_add_local_game_or_gate(&nav, &session, cx);
                    assert_eq!(nav.read(cx).popup, ActivePopup::AddLocalGame);
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn gamepad_back_closes_local_runtime_required_modal() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let nav = cx.new(|_| {
                        let mut n = NavigationEntity::new();
                        n.open_popup(ActivePopup::LocalRuntimeRequired);
                        n
                    });
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(incomplete_overview());
                        s
                    });

                    let nav_for_win = nav.clone();
                    let session_for_win = session.clone();
                    let window = cx
                        .open_window(WindowOptions::default(), move |_window, cx| {
                            cx.new(|cx| {
                                LocalRuntimeRequiredModal::new(nav_for_win, session_for_win, cx)
                            })
                        })
                        .expect("open LocalRuntimeRequiredModal window");

                    window
                        .update(cx, |modal, window, cx| {
                            modal.focus_initial(window, cx);
                            let handled =
                                modal.handle_gamepad_command(GamepadCommand::Back, window, cx);
                            assert!(handled);
                        })
                        .expect("window update back");
                    assert_eq!(nav.read(cx).popup, ActivePopup::None);

                    // Confirm triggers redirect to Setup Local Game settings when focused on primary button.
                    nav.update(cx, |n, _| n.open_popup(ActivePopup::LocalRuntimeRequired));
                    window
                        .update(cx, |modal, window, cx| {
                            modal.focus_initial(window, cx);
                            let handled =
                                modal.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                            assert!(handled);
                        })
                        .expect("window update confirm");

                    assert_eq!(nav.read(cx).popup, ActivePopup::None);
                    assert!(nav.update(cx, |n, _| n.take_open_local_game_settings()));
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn dispatcher_updates_local_runtime_session_state() {
    let mut library = LibraryState::default();
    let mut queue = QueueState::default();
    let mut session = SessionState::default();

    assert!(!session.local_runtime.status.is_ready);
    let overview = ready_overview();
    let target = dispatch_backend_event_sync(
        BackendEvent::LocalRuntimeUpdated(overview.clone()),
        &mut library,
        &mut queue,
        &mut session,
    );
    assert_eq!(target, DispatchTarget::Session);
    assert_eq!(session.local_runtime, overview);
    assert!(session.local_runtime.status.is_ready);
}
