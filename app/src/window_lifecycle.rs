//! GPUI window lifecycle coordinator delegating After Launch state machine and System Tray
//! supervisor handoff to `dolphin_system_tray`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, AppContext, Bounds, Entity, Focusable, Task, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, size,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::{LinuxDirs, load_all_live_sessions};
use dolphin_components::tokens::ThemeExt;
use dolphin_domain::{AfterLaunchAction, RunningState};
use dolphin_gamepad::{GamepadFocusGate, GamepadServiceEvent};
use dolphin_system_tray::{
    AfterLaunchController, AfterLaunchEffect, ENV_SKIP_TRAY_SESSION_TOKEN, EXIT_HIDE_TO_TRAY,
    EXIT_RESTART_FOR_UPDATE, all_active_tokens_skipped, join_session_tokens,
};
use dolphin_ui::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use dolphin_ui::root_shell::RootShell;

/// Dependencies needed to open the launcher GPUI window cleanly.
#[derive(Clone)]
pub struct LauncherWindowDeps {
    pub backend: Arc<dyn LauncherBackend>,
    pub navigation: Entity<NavigationEntity>,
    pub library: Entity<LibraryEntity>,
    pub queue: Entity<QueueUiEntity>,
    pub session: Entity<SessionEntity>,
    pub gamepad_rx: Option<async_channel::Receiver<GamepadServiceEvent>>,
    pub gamepad_gate: Arc<GamepadFocusGate>,
}

/// Grace period before automatic `HideToTray` (`exit(42)`) hands off a freshly launched game
/// session to the tray supervisor, keeping the UI child alive long enough to catch early startup
/// crashes (such as anti-cheat driver initialization failures) and surface their logs in a toast.
const AUTO_HIDE_TO_TRAY_GRACE: Duration = Duration::from_secs(4);

struct SharedLifecycleState {
    controller: AfterLaunchController,
    window: Option<WindowHandle<RootShell>>,
    pending_auto_hide: Option<Task<()>>,
}

fn execute_hide_to_tray(
    sess_entity: &Entity<SessionEntity>,
    shared: &Rc<RefCell<SharedLifecycleState>>,
    cx: &mut App,
) -> ! {
    if let Some(logger) = sess_entity.read(cx).file_logger() {
        logger.flush();
    }
    if let Some(win) = shared.borrow_mut().window.take() {
        let _ = win.update(cx, |_, window, _| {
            window.remove_window();
        });
    }
    // Exit with handoff code 42 without tearing down the detached game session so the
    // lightweight supervisor takes over the tray at 0 MiB VRAM and 0.0% CPU.
    std::process::exit(EXIT_HIDE_TO_TRAY);
}

/// Opens the primary GPUI launcher window and binds its manual close (`X`) quit handler.
fn open_launcher_window(
    deps: &LauncherWindowDeps,
    shared: &Rc<RefCell<SharedLifecycleState>>,
    cx: &mut App,
) -> gpui::Result<WindowHandle<RootShell>> {
    let tokens = *cx.tokens();
    let min_width = tokens.scale.pixels(tokens.scale.window_min_width_px);
    let min_height = tokens.scale.pixels(tokens.scale.window_min_height_px);
    let window_size = size(min_width, min_height);

    let window_options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            window_size,
            cx,
        ))),
        window_min_size: Some(window_size),
        titlebar: Some(TitlebarOptions {
            title: Some("Dolphin Launcher".into()),
            ..Default::default()
        }),
        app_id: Some("dolphin-launcher".to_string()),
        ..Default::default()
    };

    let backend = Arc::clone(&deps.backend);
    let navigation = deps.navigation.clone();
    let library = deps.library.clone();
    let queue = deps.queue.clone();
    let session = deps.session.clone();
    let gamepad_rx = deps.gamepad_rx.clone();
    let gamepad_gate = Arc::clone(&deps.gamepad_gate);

    let allow_startup_video = !dolphin_system_tray::is_tray_reopen();
    let handle = cx.open_window(window_options, move |window, cx| {
        let root_view = cx.new(|cx| {
            RootShell::new_with_startup_policy(
                backend,
                navigation,
                library,
                queue,
                session,
                allow_startup_video,
                cx,
            )
        });
        if let Some(rx) = gamepad_rx {
            root_view.update(cx, |shell, cx| {
                shell.attach_gamepad_channel(rx, gamepad_gate, window, cx);
            });
        }
        let focus_handle = root_view.read(cx).focus_handle(cx);
        window.focus(&focus_handle, cx);
        root_view
    })?;

    let shared_for_close = Rc::clone(shared);
    let _ = handle.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, move |_, cx| {
            let mut st = shared_for_close.borrow_mut();
            st.window = None;
            if st.controller.on_manual_window_close() {
                cx.quit();
            }
            true
        });
    });

    Ok(handle)
}

/// Initializes window opening and the After Launch UI child handoff observer.
pub fn init_after_launch_coordinator(
    deps: LauncherWindowDeps,
    cx: &mut App,
) -> gpui::Result<WindowHandle<RootShell>> {
    let skip_token = std::env::var(ENV_SKIP_TRAY_SESSION_TOKEN)
        .ok()
        .filter(|s| !s.is_empty());
    let dirs = LinuxDirs::resolve_from_env();
    let sessions_dir = dirs.active_sessions_dir();
    let legacy_session_file = dirs.active_session_file();

    let (initial_running_state, initial_action) = {
        let sess = deps.session.read(cx);
        (sess.running_state, sess.global_settings.after_launch)
    };
    let initial_has_downloads = deps.queue.read(cx).has_running_or_queued_downloads();
    let initial_active_token = (initial_running_state == RunningState::Running)
        .then(|| join_session_tokens(&load_all_live_sessions(&sessions_dir, &legacy_session_file)))
        .flatten();

    let mut initial_controller = AfterLaunchController::new_with_skip_token(true, skip_token);
    let initial_effect = initial_controller.sync_session_with_options(
        initial_running_state,
        initial_action,
        initial_active_token.as_deref(),
        initial_has_downloads,
    );
    if initial_effect == AfterLaunchEffect::HideToTray {
        if let Some(logger) = deps.session.read(cx).file_logger() {
            logger.flush();
        }
        std::process::exit(EXIT_HIDE_TO_TRAY);
    }
    if initial_has_downloads
        && initial_action == AfterLaunchAction::SystemTray
        && initial_running_state == RunningState::Running
        && !initial_controller.is_active_token_skipped(initial_active_token.as_deref())
    {
        deps.session.update(cx, |sess, cx| {
            sess.push_toast(
                "Active downloads running in background; keeping launcher open instead of hiding to tray.",
                false,
            );
            cx.notify();
        });
    }

    let shared = Rc::new(RefCell::new(SharedLifecycleState {
        controller: initial_controller,
        window: None,
        pending_auto_hide: None,
    }));

    let initial_window = open_launcher_window(&deps, &shared, cx)?;
    shared.borrow_mut().window = Some(initial_window);

    let shared_obs = Rc::clone(&shared);
    let queue_obs = deps.queue.clone();
    let session_for_toast = deps.session.clone();
    let mut last_manual_hide_nonce = deps.session.read(cx).manual_tray_hide_nonce;
    let mut last_restart_nonce = deps.session.read(cx).restart_for_update_nonce;
    let mut last_observed_running = deps.session.read(cx).running_state;
    cx.observe(&deps.session, move |sess_entity, cx| {
        let (running_state, action, manual_hide_nonce, restart_nonce) = {
            let sess = sess_entity.read(cx);
            (
                sess.running_state,
                sess.global_settings.after_launch,
                sess.manual_tray_hide_nonce,
                sess.restart_for_update_nonce,
            )
        };
        if restart_nonce != last_restart_nonce {
            last_restart_nonce = restart_nonce;
            if let Some(logger) = sess_entity.read(cx).file_logger() {
                logger.flush();
            }
            if let Some(win) = shared_obs.borrow_mut().window.take() {
                let _ = win.update(cx, |_, window, _| {
                    window.remove_window();
                });
            }
            std::process::exit(EXIT_RESTART_FOR_UPDATE);
        }
        let has_active_downloads = queue_obs.read(cx).has_running_or_queued_downloads();
        let active_token = (running_state == RunningState::Running)
            .then(|| {
                join_session_tokens(&load_all_live_sessions(&sessions_dir, &legacy_session_file))
            })
            .flatten();

        let manual_clicked = manual_hide_nonce != last_manual_hide_nonce;
        last_manual_hide_nonce = manual_hide_nonce;
        let entered_running =
            last_observed_running != RunningState::Running && running_state == RunningState::Running;
        last_observed_running = running_state;

        if running_state != RunningState::Running || action != AfterLaunchAction::SystemTray {
            shared_obs.borrow_mut().pending_auto_hide = None;
        }

        let (effect, had_pending_auto_hide) = {
            let mut st = shared_obs.borrow_mut();
            let had_pending = st.pending_auto_hide.is_some();
            let mut eff = st.controller.sync_session_with_options(
                running_state,
                action,
                active_token.as_deref(),
                has_active_downloads,
            );
            if manual_clicked && eff == AfterLaunchEffect::None {
                eff = st.controller.request_manual_hide_to_tray_with_downloads(
                    running_state,
                    action,
                    has_active_downloads,
                );
            }
            (eff, had_pending)
        };

        if manual_clicked
            && (effect == AfterLaunchEffect::HideToTray
                || (had_pending_auto_hide
                    && running_state == RunningState::Running
                    && action == AfterLaunchAction::SystemTray
                    && !has_active_downloads))
        {
            shared_obs.borrow_mut().pending_auto_hide = None;
            execute_hide_to_tray(&sess_entity, &shared_obs, cx);
        }

        if effect == AfterLaunchEffect::HideToTray {
            let shared_timer = Rc::clone(&shared_obs);
            let sess_timer = sess_entity.clone();
            let queue_timer = queue_obs.clone();
            let sessions_dir_timer = sessions_dir.clone();
            let legacy_file_timer = legacy_session_file.clone();
            let expected_token = active_token.clone();
            let timer_task = cx.spawn(async move |cx| {
                cx.background_executor().timer(AUTO_HIDE_TO_TRAY_GRACE).await;
                cx.update(|cx| {
                    let (still_running, current_action) = {
                        let sess = sess_timer.read(cx);
                        (sess.running_state, sess.global_settings.after_launch)
                    };
                    let downloads_active =
                        queue_timer.read(cx).has_running_or_queued_downloads();
                    let current_token = join_session_tokens(&load_all_live_sessions(
                        &sessions_dir_timer,
                        &legacy_file_timer,
                    ));
                    let token_matches = match (expected_token.as_deref(), current_token.as_deref()) {
                        (None, _) => true,
                        (Some(expected), Some(current)) => {
                            all_active_tokens_skipped(current, expected)
                        }
                        (Some(_), None) => false,
                    };

                    if still_running == RunningState::Running
                        && current_action == AfterLaunchAction::SystemTray
                        && !downloads_active
                        && token_matches
                    {
                        execute_hide_to_tray(&sess_timer, &shared_timer, cx);
                    } else {
                        let mut st = shared_timer.borrow_mut();
                        st.pending_auto_hide = None;
                        if downloads_active && still_running == RunningState::Running {
                            let _ = st.controller.on_tray_show_requested();
                            sess_timer.update(cx, |sess, cx| {
                                sess.push_toast(
                                    "Active downloads running in background; keeping launcher open instead of hiding to tray.",
                                    false,
                                );
                                cx.notify();
                            });
                        }
                    }
                });
            });
            shared_obs.borrow_mut().pending_auto_hide = Some(timer_task);
        }

        if has_active_downloads
            && action == AfterLaunchAction::SystemTray
            && running_state == RunningState::Running
            && (manual_clicked
                || (entered_running
                    && !shared_obs
                        .borrow()
                        .controller
                        .is_active_token_skipped(active_token.as_deref())))
        {
            let msg = if manual_clicked {
                "Finish or pause active downloads before hiding to System Tray."
            } else {
                "Active downloads running in background; keeping launcher open instead of hiding to tray."
            };
            let sess_toast = session_for_toast.clone();
            cx.defer(move |cx| {
                sess_toast.update(cx, |sess, cx| {
                    sess.push_toast(msg, false);
                    cx.notify();
                });
            });
        }
    })
    .detach();

    Ok(initial_window)
}
