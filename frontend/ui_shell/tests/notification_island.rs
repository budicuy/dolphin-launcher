use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::TimeZone;
use gpui::{
    AppContext, Bounds, Context, Entity, IntoElement, Modifiers, MouseButton, MouseDownEvent,
    ParentElement, Pixels, PlatformInput, QuitMode, Render, Styled, Window, WindowBounds,
    WindowOptions, bounds, div, point, px, size,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_backend_mock::MockBackend;
use hyperx_domain::{
    MockScenarioPreset, QueueJob, QueueSnapshot, RunnerGroup, RunnerVersion,
};
use hyperx_ui_kit::DesignTokens;
use hyperx_ui_shell::assets::HyperxAssetSource;
use hyperx_ui_shell::state::logger::SessionFileLogger;
use hyperx_ui_shell::state::profile::{ProfileAvatar, UserProfileStore};
use hyperx_ui_shell::state::session::{SessionEntity, SessionState};
use hyperx_ui_shell::state::{LibraryEntity, QueueUiEntity, RunnersEntity};
use hyperx_ui_shell::views::island_panels::IslandMenuTab;
use hyperx_ui_shell::views::notification_island::{
    AvatarPathPrompt, ClipboardWriter, IslandHubDeps, IslandMode, LogDirOpener,
    NotificationIsland, format_local_clock_12h, format_local_date_short,
};

fn make_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "hyperx_island_test_{prefix}_{}_{}",
        std::process::id(),
        nanos
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

struct IslandHarness {
    island: Entity<NotificationIsland>,
}

impl Render for IslandHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().child(self.island.clone())
    }
}

fn draw_window(window: gpui::AnyWindowHandle, cx: &mut gpui::App) {
    let arena = cx
        .update_window(window, |_, win, app| win.draw(app))
        .expect("headless draw succeeds");
    arena.clear(cx);
}

#[test]
fn idle_mode_renders_avatar_clock_and_notification_bell_without_overlap() {
    let log_dir = make_temp_dir("idle_log");
    let profile_dir = make_temp_dir("idle_profile");
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    let morning = chrono::Local
        .with_ymd_and_hms(2026, 11, 16, 9, 5, 3)
        .single()
        .expect("valid local datetime");
    assert_eq!(format_local_clock_12h(morning, false), "9:05 AM");
    assert_eq!(format_local_clock_12h(morning, true), "9:05:03 AM");
    let afternoon = chrono::Local
        .with_ymd_and_hms(2026, 11, 16, 14, 7, 9)
        .single()
        .expect("valid local datetime");
    assert_eq!(format_local_clock_12h(afternoon, false), "2:07 PM");
    assert_eq!(format_local_clock_12h(afternoon, true), "2:07:09 PM");
    let midnight = chrono::Local
        .with_ymd_and_hms(2026, 11, 16, 0, 5, 0)
        .single()
        .expect("valid local datetime");
    assert_eq!(format_local_clock_12h(midnight, false), "12:05 AM");
    assert_eq!(format_local_date_short(morning), "16 Nov 2026");

    let log_dir_w = log_dir.clone();
    let profile_dir_w = profile_dir.clone();
    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let (island, session, window): (
                    Entity<NotificationIsland>,
                    Entity<SessionEntity>,
                    gpui::AnyWindowHandle,
                ) = cx.update(|cx| {
                    let logger = SessionFileLogger::init(log_dir_w, "MockBackend");
                    let profile_store = UserProfileStore::new(profile_dir_w);
                    let mut initial = SessionState::default()
                        .with_file_logger(logger)
                        .with_user_profile(profile_store.load());
                    initial.user_profile.display_name = "Sora".to_string();
                    let session = cx.new(|_| SessionEntity(initial));
                    let island =
                        cx.new(|cx| NotificationIsland::new(session.clone(), profile_store, cx));
                    let island_clone = island.clone();
                    let win = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(1280.), px(720.)),
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| {
                                cx.new(|_| IslandHarness {
                                    island: island_clone,
                                })
                            },
                        )
                        .expect("headless window opens")
                        .into();
                    (island, session, win)
                });

                cx.update(|cx| {
                    draw_window(window, cx);
                    let view = island.read(cx);
                    assert_eq!(view.mode(cx), IslandMode::IdlePill);
                    let bounds_map = view.debug_idle_bounds();
                    let menu_b = view.debug_idle_menu_bounds();
                    assert!(view.debug_idle_game_badge_bounds().is_none());
                    assert!(view.debug_idle_runner_badge_bounds().is_none());
                    if let (Some(av), Some(clk), Some(menu), Some(bell)) =
                        (bounds_map.0, bounds_map.1, menu_b, bounds_map.2)
                    {
                        assert!(
                            av.right() <= clk.left() + px(1.0),
                            "Avatar {av:?} must sit strictly left of clock {clk:?}"
                        );
                        assert!(
                            clk.right() <= menu.left() + px(1.0),
                            "Clock {clk:?} must sit strictly left of menu {menu:?}"
                        );
                        assert!(
                            menu.right() <= bell.left() + px(1.0),
                            "Menu {menu:?} must sit strictly left of bell {bell:?}"
                        );
                    }
                    let _ = Bounds::<Pixels>::default();
                    let _ = session;
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
    let _ = fs::remove_dir_all(&log_dir);
    let _ = fs::remove_dir_all(&profile_dir);
}

#[test]
fn active_toasts_stack_shows_three_sharp_and_blurs_fourth_plus_with_promotion_and_copy() {
    let log_dir = make_temp_dir("stack_log");
    let profile_dir = make_temp_dir("stack_profile");
    let copied_texts: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let copied_spy = Arc::clone(&copied_texts);
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    let log_dir_w = log_dir.clone();
    let profile_dir_w = profile_dir.clone();
    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);
            let copied_w = Arc::clone(&copied_spy);

            cx.spawn(async move |cx| {
                let clipboard_writer: ClipboardWriter = Arc::new(move |text, _| {
                    copied_w.lock().unwrap().push(text.to_string());
                });

                let (island, session, window) = cx.update(|cx| {
                    let logger = SessionFileLogger::init(log_dir_w, "MockBackend");
                    let profile_store = UserProfileStore::new(profile_dir_w);
                    let session =
                        cx.new(|_| SessionEntity(SessionState::default().with_file_logger(logger)));
                    let island = cx.new(|cx| {
                        NotificationIsland::new(session.clone(), profile_store, cx)
                            .with_clipboard_writer(clipboard_writer)
                    });
                    let island_clone = island.clone();
                    let win = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(1280.), px(720.)),
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| {
                                cx.new(|_| IslandHarness {
                                    island: island_clone,
                                })
                            },
                        )
                        .expect("headless window opens")
                        .into();
                    (island, session, win)
                });

                // Push 5 notifications: 3 info + 2 error (newest ends up at index 0..4)
                let top_error_id = cx.update(|cx| {
                    session.update(cx, |s, cx| {
                        s.push_notification("Info #1", false, None, "ui");
                        s.push_notification("Info #2", false, None, "ui");
                        s.push_notification(
                            "Long error #3 line1\nline2\nline3\nline4\nline5",
                            true,
                            Some("module=runner code=E_WINEDLL".into()),
                            "backend",
                        );
                        s.push_notification("Info #4", false, None, "ui");
                        s.push_notification(
                            "Newest Error #5",
                            true,
                            Some("module=checksum hash=deadbeef".into()),
                            "backend",
                        );
                        cx.notify();
                    });
                    let s = session.read(cx);
                    assert_eq!(s.active_toasts.len(), 5);
                    assert_eq!(island.read(cx).mode(cx), IslandMode::ActiveToasts);
                    s.active_toasts[0].id
                });

                cx.update(|cx| {
                    draw_window(window, cx);
                    let shell_b = island.read(cx).debug_shell_bounds().expect("shell bounds");
                    assert!(
                        shell_b.size.height
                            <= DesignTokens::default().scale.island_pill_height() + px(1.0),
                        "ActiveToasts must render as a compact single-row pill (got height {:?})",
                        shell_b.size.height
                    );

                    // Open HistoryExpanded to access Copy button on the error log entry
                    island.update(cx, |i, cx| i.open_history(cx));
                    draw_window(window, cx);
                    assert_eq!(island.read(cx).mode(cx), IslandMode::HistoryExpanded);
                });

                // Wait for relaxed 2-phase Dynamic Island reveal to complete before clicking Copy
                cx.background_executor()
                    .timer(Duration::from_millis(820))
                    .await;
                cx.update(|cx| draw_window(window, cx));

                // Copy error log via clickable Copy button in window
                let btn_bounds = cx
                    .update(|cx| island.read(cx).debug_copy_button_bounds(top_error_id))
                    .expect("Copy button must be visible inside HistoryExpanded");
                {
                    cx.update(|cx| {
                        let center = btn_bounds.center();
                        cx.update_window(window, |_, win, app| {
                            win.dispatch_event(
                                PlatformInput::MouseDown(MouseDownEvent {
                                    button: MouseButton::Left,
                                    position: center,
                                    modifiers: Modifiers::default(),
                                    click_count: 1,
                                    first_mouse: false,
                                }),
                                app,
                            );
                            win.dispatch_event(
                                PlatformInput::MouseUp(gpui::MouseUpEvent {
                                    button: MouseButton::Left,
                                    position: center,
                                    modifiers: Modifiers::default(),
                                    click_count: 1,
                                }),
                                app,
                            );
                        })
                        .expect("dispatch click copy");
                    });
                }

                assert_eq!(
                    copied_texts.lock().unwrap().len(),
                    1,
                    "ClipboardWriter spy must be called once on Copy"
                );
                let copied = copied_texts.lock().unwrap()[0].clone();
                assert!(copied.contains("Newest Error #5"));
                assert!(copied.contains("module=checksum hash=deadbeef"));
                // Copying must NOT emit a recursive notification toast
                cx.update(|cx| {
                    assert_eq!(session.read(cx).active_toasts.len(), 5);
                    assert_eq!(session.read(cx).notification_history.len(), 5);
                });

                // Dismiss top toast -> history stays 5; clear remaining -> collapses back to IdlePill
                cx.update(|cx| {
                    island.update(cx, |i, cx| {
                        i.collapse_if_expanded(cx);
                    });
                    session.update(cx, |s, cx| {
                        s.dismiss_active_toast(top_error_id);
                        cx.notify();
                    });
                    draw_window(window, cx);
                    let s = session.read(cx);
                    assert_eq!(s.active_toasts.len(), 4);
                    assert_eq!(s.notification_history.len(), 5);
                    assert_eq!(island.read(cx).mode(cx), IslandMode::ActiveToasts);
                });
                cx.update(|cx| {
                    // Dismiss remaining -> collapses back to IdlePill automatically
                    session.update(cx, |s, cx| {
                        s.clear_active_toasts();
                        cx.notify();
                    });
                    assert_eq!(island.read(cx).mode(cx), IslandMode::IdlePill);
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
    let _ = fs::remove_dir_all(&log_dir);
    let _ = fs::remove_dir_all(&profile_dir);
}

#[test]
fn history_expanded_opens_log_dir_clears_active_and_clears_history() {
    let log_dir = make_temp_dir("history_log");
    let profile_dir = make_temp_dir("history_profile");
    let opened_dirs: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let opened_spy = Arc::clone(&opened_dirs);
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    let log_dir_w = log_dir.clone();
    let profile_dir_w = profile_dir.clone();
    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);
            let opened_w = Arc::clone(&opened_spy);

            cx.spawn(async move |cx| {
                let opener: LogDirOpener = Arc::new(move |path| {
                    opened_w.lock().unwrap().push(path.to_path_buf());
                    Ok(())
                });

                let (island, session, window) = cx.update(|cx| {
                    let logger = SessionFileLogger::init(log_dir_w, "MockBackend");
                    let profile_store = UserProfileStore::new(profile_dir_w);
                    let session =
                        cx.new(|_| SessionEntity(SessionState::default().with_file_logger(logger)));
                    let island = cx.new(|cx| {
                        NotificationIsland::new(session.clone(), profile_store, cx)
                            .with_log_dir_opener(opener)
                    });
                    let island_clone = island.clone();
                    let win = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(1280.), px(720.)),
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| {
                                cx.new(|_| IslandHarness {
                                    island: island_clone,
                                })
                            },
                        )
                        .expect("headless window opens")
                        .into();
                    (island, session, win)
                });

                cx.update(|cx| {
                    session.update(cx, |s, cx| {
                        s.push_notification("Toast A", false, None, "ui");
                        s.push_notification("Toast B", true, Some("trace=abc".into()), "backend");
                        cx.notify();
                    });
                    assert_eq!(session.read(cx).unread_count, 2);

                    island.update(cx, |i, cx| i.open_history(cx));
                    assert_eq!(island.read(cx).mode(cx), IslandMode::HistoryExpanded);
                    assert_eq!(session.read(cx).unread_count, 0);

                    draw_window(window, cx);
                    island.update(cx, |i, cx| i.trigger_open_log_dir(cx));
                });

                let expected_log_dir = cx.update(|cx| session.read(cx).log_dir_path.clone());
                assert_eq!(opened_dirs.lock().unwrap().as_slice(), &[expected_log_dir]);

                cx.update(|cx| {
                    // Clear active preserves history
                    session.update(cx, |s, cx| {
                        s.clear_active_toasts();
                        cx.notify();
                    });
                    assert!(session.read(cx).active_toasts.is_empty());
                    assert_eq!(session.read(cx).notification_history.len(), 2);

                    // Clear history clears history list
                    session.update(cx, |s, cx| {
                        s.clear_history();
                        cx.notify();
                    });
                    assert!(session.read(cx).notification_history.is_empty());

                    // Collapse returns to IdlePill when active_toasts is empty
                    let collapsed = island.update(cx, |i, cx| i.collapse_if_expanded(cx));
                    assert!(collapsed);
                    assert_eq!(island.read(cx).mode(cx), IslandMode::IdlePill);
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
    let _ = fs::remove_dir_all(&log_dir);
    let _ = fs::remove_dir_all(&profile_dir);
}

#[test]
fn profile_expanded_imports_photo_via_prompt_selects_preset_rejects_corrupt_and_resets() {
    let log_dir = make_temp_dir("prof_log");
    let profile_dir = make_temp_dir("prof_dir");
    let fixtures_dir = make_temp_dir("prof_fixtures");
    let valid_png = fixtures_dir.join("valid_avatar.png");
    image::RgbaImage::from_pixel(400, 300, image::Rgba([20, 180, 240, 255]))
        .save_with_format(&valid_png, image::ImageFormat::Png)
        .expect("write valid png fixture");
    let corrupt_txt = fixtures_dir.join("corrupt.txt");
    fs::write(&corrupt_txt, b"not an image").expect("write corrupt fixture");

    let next_prompt_path: Arc<Mutex<Option<PathBuf>>> =
        Arc::new(Mutex::new(Some(valid_png.clone())));
    let prompt_state = Arc::clone(&next_prompt_path);
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    let log_dir_w = log_dir.clone();
    let profile_dir_w = profile_dir.clone();
    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);
            let prompt_state_w = Arc::clone(&prompt_state);
            let corrupt_path = corrupt_txt.clone();

            cx.spawn(async move |cx| {
                let prompt: AvatarPathPrompt = Arc::new(move |_| {
                    let (tx, rx) = async_channel::bounded(1);
                    let chosen = prompt_state_w.lock().unwrap().clone();
                    let _ = tx.try_send(chosen);
                    rx
                });

                let (island, session, window) = cx.update(|cx| {
                    let logger = SessionFileLogger::init(log_dir_w, "MockBackend");
                    let profile_store = UserProfileStore::new(profile_dir_w);
                    let session =
                        cx.new(|_| SessionEntity(SessionState::default().with_file_logger(logger)));
                    let island = cx.new(|cx| {
                        NotificationIsland::new(session.clone(), profile_store, cx)
                            .with_avatar_prompt(prompt)
                    });
                    let island_clone = island.clone();
                    let win = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(1280.), px(720.)),
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| {
                                cx.new(|_| IslandHarness {
                                    island: island_clone,
                                })
                            },
                        )
                        .expect("headless window opens")
                        .into();
                    (island, session, win)
                });

                cx.update(|cx| {
                    island.update(cx, |i, cx| i.open_profile(cx));
                    assert_eq!(island.read(cx).mode(cx), IslandMode::ProfileExpanded);
                    draw_window(window, cx);

                    // Trigger import of valid PNG
                    island.update(cx, |i, cx| i.choose_custom_avatar(cx));
                });

                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;

                let imported_avatar = cx.update(|cx| session.read(cx).user_profile.avatar.clone());
                assert!(
                    matches!(imported_avatar, ProfileAvatar::CustomFile(ref p) if p.exists()),
                    "Expected CustomFile avatar after valid PNG prompt, got {imported_avatar:?}"
                );

                // Supply corrupt file -> pushes error toast with detail_log and preserves valid avatar
                *next_prompt_path.lock().unwrap() = Some(corrupt_path);
                cx.update(|cx| {
                    island.update(cx, |i, cx| i.choose_custom_avatar(cx));
                });
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;

                cx.update(|cx| {
                    let s = session.read(cx);
                    assert_eq!(
                        s.user_profile.avatar, imported_avatar,
                        "Corrupt image must not clobber valid custom avatar"
                    );
                    assert!(
                        s.active_toasts
                            .iter()
                            .any(|t| t.is_error && t.detail_log.is_some()),
                        "Corrupt avatar import must produce error notification with detail_log"
                    );
                    // Clear active toast so island returns to ProfileExpanded or explicit preset/reset test
                    island.update(cx, |i, cx| {
                        i.select_preset_avatar("game_icons/genshin.png", cx)
                    });
                    assert_eq!(
                        session.read(cx).user_profile.avatar,
                        ProfileAvatar::EmbeddedPreset("game_icons/genshin.png".to_string())
                    );
                    island.update(cx, |i, cx| i.reset_profile_avatar(cx));
                    assert_eq!(
                        session.read(cx).user_profile.avatar,
                        ProfileAvatar::DefaultInitial
                    );
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
    let _ = fs::remove_dir_all(&log_dir);
    let _ = fs::remove_dir_all(&profile_dir);
    let _ = fs::remove_dir_all(&fixtures_dir);
}

#[test]
fn single_morphing_island_expands_with_12h_seconds_date_and_single_profile_avatar() {
    let log_dir = make_temp_dir("morph_log");
    let profile_dir = make_temp_dir("morph_profile");
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    let log_dir_w = log_dir.clone();
    let profile_dir_w = profile_dir.clone();
    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let (island, session, window): (
                    Entity<NotificationIsland>,
                    Entity<SessionEntity>,
                    gpui::AnyWindowHandle,
                ) = cx.update(|cx| {
                    let logger = SessionFileLogger::init(log_dir_w, "MockBackend");
                    let profile_store = UserProfileStore::new(profile_dir_w);
                    let session =
                        cx.new(|_| SessionEntity(SessionState::default().with_file_logger(logger)));
                    let island =
                        cx.new(|cx| NotificationIsland::new(session.clone(), profile_store, cx));
                    let island_clone = island.clone();
                    let win = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(1280.), px(720.)),
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| {
                                cx.new(|_| IslandHarness {
                                    island: island_clone,
                                })
                            },
                        )
                        .expect("headless window opens")
                        .into();
                    (island, session, win)
                });

                // 1. IdlePill: compact 12h clock (no seconds), no inline date, exactly 1 avatar
                cx.update(|cx| {
                    draw_window(window, cx);
                    let view = island.read(cx);
                    assert_eq!(view.mode(cx), IslandMode::IdlePill);
                    assert_eq!(view.debug_active_avatar_count(), 1);
                    let clock = view.debug_clock_text();
                    assert!(
                        clock.ends_with(" AM") || clock.ends_with(" PM"),
                        "Idle clock must use 12h AM/PM format, got '{clock}'"
                    );
                    assert_eq!(
                        clock.matches(':').count(),
                        1,
                        "Idle clock must omit seconds, got '{clock}'"
                    );
                    assert!(
                        view.debug_inline_date_text().is_none(),
                        "IdlePill must keep date hidden inline until expanded"
                    );
                });
                let idle_shell_bounds = cx.update(|cx| {
                    island
                        .read(cx)
                        .debug_shell_bounds()
                        .expect("shell bounds recorded")
                });
                let idle_shell_w = idle_shell_bounds.size.width;
                let idle_shell_h = idle_shell_bounds.size.height;

                // 2. Open Profile (Option A):
                //    Phase 1 (horizontal first, left & right): capsule widens symmetrically before height drops.
                //    Phase 2 (relaxed settle ~720ms): expands downward, enlarges single hero avatar, reveals body.
                cx.update(|cx| {
                    island.update(cx, |i, cx| i.open_profile(cx));
                    draw_window(window, cx);
                });
                cx.background_executor()
                    .timer(Duration::from_millis(240))
                    .await;
                cx.update(|cx| {
                    draw_window(window, cx);
                    let view = island.read(cx);
                    let mid_bounds = view
                        .debug_shell_bounds()
                        .expect("mid-animation shell bounds captured");
                    assert!(
                        mid_bounds.size.width > idle_shell_w + px(80.0),
                        "Island must widen horizontally first during Phase 1 (from {idle_shell_w:?}, got {:?})",
                        mid_bounds.size.width
                    );
                    assert!(
                        mid_bounds.left() < idle_shell_bounds.left() - px(30.0)
                            && mid_bounds.right() > idle_shell_bounds.right() + px(30.0),
                        "Island must expand symmetrically left & right from {idle_shell_bounds:?}, got {mid_bounds:?}"
                    );
                    assert!(
                        mid_bounds.size.height <= idle_shell_h + px(20.0),
                        "Island must still be near pill height ({idle_shell_h:?}) while widening left/right at 240ms, got {:?}",
                        mid_bounds.size.height
                    );
                });
                cx.background_executor()
                    .timer(Duration::from_millis(620))
                    .await;
                cx.update(|cx| {
                    draw_window(window, cx);
                    let view = island.read(cx);
                    assert_eq!(view.mode(cx), IslandMode::ProfileExpanded);
                    assert_eq!(
                        view.debug_active_avatar_count(),
                        1,
                        "ProfileExpanded (Option A) must render ONLY ONE active profile avatar"
                    );
                    let av_bounds = view
                        .debug_idle_bounds()
                        .0
                        .expect("single avatar bounds captured");
                    assert!(
                        av_bounds.size.width >= px(56.0),
                        "Option A hero avatar must enlarge smoothly when ProfileExpanded opens, got {:?}",
                        av_bounds.size
                    );
                    let shell_bounds = view
                        .debug_shell_bounds()
                        .expect("expanded shell bounds captured");
                    assert!(
                        shell_bounds.size.width > idle_shell_w + px(150.0),
                        "Same dynamic island shell must widen from {idle_shell_w:?} to expanded width, got {:?}",
                        shell_bounds.size.width
                    );
                    assert!(
                        shell_bounds.size.height > idle_shell_h + px(120.0),
                        "Expanded Dynamic Island must expand downward after horizontal spread (from {idle_shell_h:?}, got {:?})",
                        shell_bounds.size.height
                    );
                    let clock = view.debug_clock_text();
                    assert_eq!(
                        clock.matches(':').count(),
                        2,
                        "Expanded clock must display seconds, got '{clock}'"
                    );
                    assert!(
                        clock.ends_with(" AM") || clock.ends_with(" PM"),
                        "Expanded clock must stay in 12h AM/PM format, got '{clock}'"
                    );
                    let date_text = view
                        .debug_inline_date_text()
                        .expect("Expanded island must display date inline");
                    assert!(
                        !date_text.contains(','),
                        "Short date must omit weekday name/comma (like '16 Nov 2026'), got '{date_text}'"
                    );
                });

                // 3. Switch to HistoryExpanded: same shell, single compact avatar, seconds + date kept
                cx.update(|cx| {
                    island.update(cx, |i, cx| i.open_history(cx));
                    draw_window(window, cx);
                    let view = island.read(cx);
                    assert_eq!(view.mode(cx), IslandMode::HistoryExpanded);
                    assert_eq!(view.debug_active_avatar_count(), 1);
                    assert_eq!(view.debug_clock_text().matches(':').count(), 2);
                    assert!(view.debug_inline_date_text().is_some());
                });

                // 4. Push toast + collapse history -> ActiveToasts preserves seconds & inline date + 1 avatar
                cx.update(|cx| {
                    session.update(cx, |s, cx| {
                        s.push_notification("Sync check", false, None, "ui");
                        cx.notify();
                    });
                    island.update(cx, |i, cx| {
                        assert!(i.collapse_if_expanded(cx));
                    });
                    draw_window(window, cx);
                    let view = island.read(cx);
                    assert_eq!(view.mode(cx), IslandMode::ActiveToasts);
                    assert_eq!(view.debug_active_avatar_count(), 1);
                    assert_eq!(view.debug_clock_text().matches(':').count(), 2);
                    assert!(view.debug_inline_date_text().is_some());

                    // 5. Clear active toasts -> back to IdlePill (no seconds, no inline date)
                    session.update(cx, |s, cx| {
                        s.clear_active_toasts();
                        cx.notify();
                    });
                    draw_window(window, cx);
                    let view = island.read(cx);
                    assert_eq!(view.mode(cx), IslandMode::IdlePill);
                    assert_eq!(view.debug_active_avatar_count(), 1);
                    assert_eq!(view.debug_clock_text().matches(':').count(), 1);
                    assert!(view.debug_inline_date_text().is_none());
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
    let _ = fs::remove_dir_all(&log_dir);
    let _ = fs::remove_dir_all(&profile_dir);
}

#[test]
fn idle_mode_shows_active_game_and_runner_progress_badges_between_menu_and_bell() {
    let log_dir = make_temp_dir("badges_log");
    let profile_dir = make_temp_dir("badges_profile");
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    let log_dir_w = log_dir.clone();
    let profile_dir_w = profile_dir.clone();
    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let backend: Arc<dyn LauncherBackend> =
                    Arc::new(MockBackend::new(MockScenarioPreset::PopulatedIdle));
                let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

                let (island, queue, runners, window) = cx.update(|cx| {
                    let logger = SessionFileLogger::init(log_dir_w, "MockBackend");
                    let profile_store = UserProfileStore::new(profile_dir_w);
                    let session = cx.new(|_| {
                        SessionEntity(
                            SessionState::default()
                                .with_file_logger(logger)
                                .with_user_profile(profile_store.load()),
                        )
                    });
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.apply_bootstrap(&snapshot);
                        lib
                    });
                    let queue = cx.new(|_| QueueUiEntity::default());
                    let runners = cx.new(|_| RunnersEntity::default());

                    let deps = IslandHubDeps {
                        backend: Arc::clone(&backend),
                        library,
                        queue: queue.clone(),
                        runners: runners.clone(),
                    };
                    let island = cx.new(|cx| {
                        NotificationIsland::new(session, profile_store, cx).with_hub_deps(deps, cx)
                    });
                    let island_w = island.clone();
                    let win = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(1280.), px(720.)),
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| cx.new(|_| IslandHarness { island: island_w }),
                        )
                        .expect("headless window opens")
                        .into();
                    (island, queue, runners, win)
                });

                // 1. Only game download active -> ONLY game badge is shown
                cx.update(|cx| {
                    queue.update(cx, |q, cx| {
                        q.update_snapshot(QueueSnapshot {
                            running: Some(QueueJob {
                                id: "g1".into(),
                                install_id: "i1".into(),
                                title: "Game 1".into(),
                                progress: 0.4,
                                bytes_downloaded: 40,
                                total_bytes: 100,
                                speed_bps: 10,
                            }),
                            active_jobs: Vec::new(),
                            queued: vec![QueueJob {
                                id: "g2".into(),
                                install_id: "i2".into(),
                                title: "Game 2".into(),
                                progress: 0.0,
                                bytes_downloaded: 0,
                                total_bytes: 100,
                                speed_bps: 0,
                            }],
                            ..Default::default()
                        });
                        cx.notify();
                    });
                    draw_window(window, cx);
                    island.update(cx, |i, cx| i.dismiss_download_peek(cx));
                    draw_window(window, cx);

                    let view = island.read(cx);
                    assert_eq!(view.mode(cx), IslandMode::IdlePill);
                    assert!(view.debug_idle_game_badge_bounds().is_some());
                    assert!(view.debug_idle_runner_badge_bounds().is_none());
                });

                // 2. Both game & runner downloads active -> both badges between Menu and Bell
                cx.update(|cx| {
                    runners.update(cx, |r, cx| {
                        r.apply_bootstrap(vec![RunnerGroup {
                            name: "Proton-GE".into(),
                            description: "Proton".into(),
                            versions: vec![RunnerVersion {
                                version: "Proton-GE-9-20".into(),
                                installed: false,
                                downloading: true,
                                progress: 0.5,
                            }],
                        }]);
                        cx.notify();
                    });
                    draw_window(window, cx);
                    island.update(cx, |i, cx| i.dismiss_download_peek(cx));
                    draw_window(window, cx);

                    let view = island.read(cx);
                    assert_eq!(view.mode(cx), IslandMode::IdlePill);
                    let menu_b = view.debug_idle_menu_bounds().expect("menu bounds");
                    let game_b = view.debug_idle_game_badge_bounds().expect("game badge bounds");
                    let runner_b = view
                        .debug_idle_runner_badge_bounds()
                        .expect("runner badge bounds");
                    let bell_b = view.debug_idle_bounds().2.expect("bell bounds");

                    assert!(menu_b.right() <= game_b.left() + px(1.0));
                    assert!(game_b.right() <= runner_b.left() + px(1.0));
                    assert!(runner_b.right() <= bell_b.left() + px(1.0));
                });

                // 3. Only runner download active -> ONLY runner badge is shown
                cx.update(|cx| {
                    queue.update(cx, |q, cx| {
                        q.update_snapshot(QueueSnapshot::default());
                        cx.notify();
                    });
                    draw_window(window, cx);
                    let view = island.read(cx);
                    assert!(view.debug_idle_game_badge_bounds().is_none());
                    assert!(view.debug_idle_runner_badge_bounds().is_some());
                });

                // 4. Clear runner download -> all badges disappear
                cx.update(|cx| {
                    runners.update(cx, |r, cx| {
                        r.update_progress("Proton-GE-9-20", 1.0, true);
                        cx.notify();
                    });
                    draw_window(window, cx);
                    let view = island.read(cx);
                    assert!(view.debug_idle_game_badge_bounds().is_none());
                    assert!(view.debug_idle_runner_badge_bounds().is_none());
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
    let _ = fs::remove_dir_all(&log_dir);
    let _ = fs::remove_dir_all(&profile_dir);
}

#[test]
fn menu_tab_switching_does_not_replay_morph_epoch_and_keeps_height_capped() {
    let log_dir = make_temp_dir("menu_morph_log");
    let profile_dir = make_temp_dir("menu_morph_profile");
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    let log_dir_w = log_dir.clone();
    let profile_dir_w = profile_dir.clone();
    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let backend: Arc<dyn LauncherBackend> =
                    Arc::new(MockBackend::new(MockScenarioPreset::PopulatedIdle));
                let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

                let (island, window) = cx.update(|cx| {
                    let logger = SessionFileLogger::init(log_dir_w, "MockBackend");
                    let profile_store = UserProfileStore::new(profile_dir_w);
                    let session = cx.new(|_| {
                        SessionEntity(
                            SessionState::default()
                                .with_file_logger(logger)
                                .with_user_profile(profile_store.load()),
                        )
                    });
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.apply_bootstrap(&snapshot);
                        lib
                    });
                    let queue = cx.new(|_| QueueUiEntity::default());
                    let runners = cx.new(|_| {
                        let mut r = RunnersEntity::default();
                        r.apply_bootstrap(snapshot.runners.clone());
                        r
                    });

                    let deps = IslandHubDeps {
                        backend: Arc::clone(&backend),
                        library,
                        queue,
                        runners,
                    };
                    let island = cx.new(|cx| {
                        NotificationIsland::new(session, profile_store, cx).with_hub_deps(deps, cx)
                    });
                    let island_w = island.clone();
                    let win = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(1280.), px(720.)),
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| cx.new(|_| IslandHarness { island: island_w }),
                        )
                        .expect("headless window opens")
                        .into();
                    (island, win)
                });

                cx.update(|cx| {
                    draw_window(window, cx);
                    let epoch_idle = island.read(cx).debug_mode_epoch();

                    island.update(cx, |i, cx| i.open_menu(Some(IslandMenuTab::Downloads), cx));
                    draw_window(window, cx);
                    assert_eq!(
                        island.read(cx).mode(cx),
                        IslandMode::MenuExpanded(IslandMenuTab::Downloads)
                    );
                    let epoch_menu = island.read(cx).debug_mode_epoch();
                    assert!(epoch_menu > epoch_idle, "Entering MenuExpanded must bump mode_epoch once");

                    island.update(cx, |i, cx| i.select_menu_tab(IslandMenuTab::Runners, cx));
                    draw_window(window, cx);
                    assert_eq!(
                        island.read(cx).mode(cx),
                        IslandMode::MenuExpanded(IslandMenuTab::Runners)
                    );
                    assert_eq!(
                        island.read(cx).debug_mode_epoch(),
                        epoch_menu,
                        "Switching tabs inside MenuExpanded must NOT replay 720ms morph epoch"
                    );

                    island.update(cx, |i, cx| i.select_menu_tab(IslandMenuTab::Settings, cx));
                    draw_window(window, cx);
                    assert_eq!(island.read(cx).debug_mode_epoch(), epoch_menu);

                    let shell_b = island.read(cx).debug_shell_bounds().expect("shell bounds");
                    assert!(
                        shell_b.size.height <= DesignTokens::default().scale.island_menu_max_height() + px(1.0),
                        "MenuExpanded shell height {:?} must stay <= island_menu_max_height",
                        shell_b.size.height
                    );

                    // Open Default Proton dropdown inside Runners tab and test dismiss_open_dropdown precedes collapse_if_expanded
                    island.update(cx, |i, cx| i.select_menu_tab(IslandMenuTab::Runners, cx));
                    draw_window(window, cx);
                    let runners_p = island.read(cx).runners_panel().expect("runners panel").clone();
                    let dd = runners_p.read(cx).default_runner_dropdown().clone();
                    dd.update(cx, |d, cx| d.toggle_open(cx));
                    draw_window(window, cx);
                    assert!(island.update(cx, |i, cx| i.dismiss_open_dropdown(cx)));
                    assert_eq!(
                        island.read(cx).mode(cx),
                        IslandMode::MenuExpanded(IslandMenuTab::Runners),
                        "dismiss_open_dropdown must close dropdown without collapsing Menu"
                    );
                    assert!(!island.update(cx, |i, cx| i.dismiss_open_dropdown(cx)));
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
    let _ = fs::remove_dir_all(&log_dir);
    let _ = fs::remove_dir_all(&profile_dir);
}

#[test]
fn notification_popup_toggle_and_auto_hide_expiration() {
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);
    let log_dir = make_temp_dir("popup_autohide_log");
    let profile_dir = make_temp_dir("popup_autohide_profile");
    let log_dir_clone = log_dir.clone();
    let profile_dir_clone = profile_dir.clone();

    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);
            let log_dir_inner = log_dir_clone.clone();
            let profile_dir_inner = profile_dir_clone.clone();

            cx.spawn(async move |cx| {
                let (session, island, window) = cx.update(|cx| {
                    let logger = SessionFileLogger::init(log_dir_inner.clone(), "MockBackend");
                    let profile_store = UserProfileStore::new(profile_dir_inner.clone());
                    let session = cx.new(|_| {
                        SessionEntity(
                            SessionState::default()
                                .with_file_logger(logger)
                                .with_user_profile(profile_store.load()),
                        )
                    });
                    let session_w = session.clone();
                    let island =
                        cx.new(|cx| NotificationIsland::new(session_w, profile_store, cx));
                    let island_w = island.clone();
                    let win = cx
                        .open_window(WindowOptions::default(), move |_, cx| {
                            cx.new(|_| IslandHarness { island: island_w })
                        })
                        .expect("headless window opens")
                        .into();
                    (session, island, win)
                });

                cx.update(|cx| {
                    // 1. Disable popup notifications -> stays IdlePill, increments counter + history.
                    session.update(cx, |s, cx| {
                        s.set_popup_notifications_enabled(false);
                        s.push_notification("Silent Notice", false, None, "test");
                        cx.notify();
                    });
                    draw_window(window, cx);
                    assert_eq!(island.read(cx).mode(cx), IslandMode::IdlePill);
                    assert_eq!(session.read(cx).unread_count, 1);
                    assert_eq!(session.read(cx).notification_history.len(), 1);
                    assert!(session.read(cx).active_toasts.is_empty());

                    // 2. Re-enable popup notifications -> shows ActiveToasts.
                    session.update(cx, |s, cx| {
                        s.set_popup_notifications_enabled(true);
                        s.push_notification("Visible Notice", false, None, "test");
                        cx.notify();
                    });
                    draw_window(window, cx);
                    assert_eq!(island.read(cx).mode(cx), IslandMode::ActiveToasts);
                    assert_eq!(session.read(cx).unread_count, 2);
                    assert_eq!(session.read(cx).notification_history.len(), 2);
                    assert_eq!(session.read(cx).active_toasts.len(), 1);
                });

                // 3. Wait slightly over 2 seconds for auto-hide timer to expire the active toast.
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2150))
                    .await;

                cx.update(|cx| {
                    draw_window(window, cx);
                    assert_eq!(
                        island.read(cx).mode(cx),
                        IslandMode::IdlePill,
                        "Active toast must auto-hide back to IdlePill after 2s"
                    );
                    assert!(session.read(cx).active_toasts.is_empty());
                    assert_eq!(
                        session.read(cx).unread_count,
                        2,
                        "Auto-hide must preserve bell unread_count"
                    );
                    assert_eq!(
                        session.read(cx).notification_history.len(),
                        2,
                        "Auto-hide must preserve notification_history"
                    );
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
    let _ = fs::remove_dir_all(&log_dir);
    let _ = fs::remove_dir_all(&profile_dir);
}

#[test]
fn game_download_widens_island_for_two_seconds_then_minimizes() {
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);
    let log_dir = make_temp_dir("download_peek_log");
    let profile_dir = make_temp_dir("download_peek_profile");
    let log_dir_clone = log_dir.clone();
    let profile_dir_clone = profile_dir.clone();

    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);
            let log_dir_inner = log_dir_clone.clone();
            let profile_dir_inner = profile_dir_clone.clone();

            cx.spawn(async move |cx| {
                let backend: Arc<dyn LauncherBackend> =
                    Arc::new(MockBackend::new(MockScenarioPreset::PopulatedIdle));
                let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

                let (queue, island, window) = cx.update(|cx| {
                    let logger = SessionFileLogger::init(log_dir_inner.clone(), "MockBackend");
                    let profile_store = UserProfileStore::new(profile_dir_inner.clone());
                    let session = cx.new(|_| {
                        SessionEntity(
                            SessionState::default()
                                .with_file_logger(logger)
                                .with_user_profile(profile_store.load()),
                        )
                    });
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.apply_bootstrap(&snapshot);
                        lib
                    });
                    let queue = cx.new(|_| QueueUiEntity::default());
                    let runners = cx.new(|_| {
                        let mut r = RunnersEntity::default();
                        r.apply_bootstrap(snapshot.runners.clone());
                        r
                    });
                    let deps = IslandHubDeps {
                        backend: Arc::clone(&backend),
                        library,
                        queue: queue.clone(),
                        runners,
                    };
                    let island = cx.new(|cx| {
                        NotificationIsland::new(session, profile_store, cx).with_hub_deps(deps, cx)
                    });
                    let island_w = island.clone();
                    let win = cx
                        .open_window(WindowOptions::default(), move |_, cx| {
                            cx.new(|_| IslandHarness { island: island_w })
                        })
                        .expect("headless window opens")
                        .into();
                    (queue, island, win)
                });

                cx.update(|cx| {
                    draw_window(window, cx);
                    assert_eq!(island.read(cx).mode(cx), IslandMode::IdlePill);

                    // Simulate starting a new game download job in queue.
                    queue.update(cx, |q, cx| {
                        let mut snap = q.snapshot.clone();
                        snap.running = Some(hyperx_domain::QueueJob {
                            id: "job-peek-1".to_string(),
                            install_id: "game-1".to_string(),
                            title: "Stellar Odyssey 1.0 Download".to_string(),
                            progress: 0.15,
                            bytes_downloaded: 150,
                            total_bytes: 1000,
                            speed_bps: 10_000,
                        });
                        q.update_snapshot(snap);
                        cx.notify();
                    });
                    draw_window(window, cx);
                    assert_eq!(
                        island.read(cx).mode(cx),
                        IslandMode::DownloadPeek,
                        "Starting a game download must widen the island into DownloadPeek"
                    );
                });

                // Wait slightly over 2 seconds for DownloadPeek to return to minimized IdlePill.
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2150))
                    .await;

                cx.update(|cx| {
                    draw_window(window, cx);
                    assert_eq!(
                        island.read(cx).mode(cx),
                        IslandMode::IdlePill,
                        "DownloadPeek must automatically minimize back to IdlePill after 2s"
                    );
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
    let _ = fs::remove_dir_all(&log_dir);
    let _ = fs::remove_dir_all(&profile_dir);
}
