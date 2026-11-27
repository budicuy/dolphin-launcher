//! Clean-room Linux GPUI binary entrypoint for HyperX Gaming Launcher.

use std::sync::Arc;

use gpui::{App, AppContext, Entity, QuitMode};
use hyperx_app::window_lifecycle::{LauncherWindowDeps, init_after_launch_coordinator};
use hyperx_app::{collect_embedded_fonts, hydrate_initial_bootstrap_blocking};
use hyperx_backend_api::LauncherBackend;
use hyperx_backend_linux::LinuxBackend;
use hyperx_components::tokens::init_design_system;
use hyperx_gamepad::{GamepadConfig, GamepadService, GamepadServiceHandle};
use hyperx_system_tray::{is_ui_child_process, run_tray_supervisor};
use hyperx_ui::assets::HyperxAssetSource;
use hyperx_ui::entities::{
    LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity, resolve_log_dir,
    resolve_profile_dir, spawn_event_dispatcher,
};
use hyperx_ui::gamepad::init_gamepad_input_mode;

struct GamepadServiceGlobal(#[allow(dead_code)] GamepadServiceHandle);

impl gpui::Global for GamepadServiceGlobal {}

fn main() {
    if !is_ui_child_process() {
        std::process::exit(run_tray_supervisor());
    }

    gpui_platform::application()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(launch_application);
}

fn launch_application(cx: &mut App) {
    register_embedded_fonts(cx);
    init_design_system(cx);
    init_gamepad_input_mode(cx);

    let (gamepad_handle, gamepad_rx, gamepad_gate) = GamepadService::start(GamepadConfig::default());
    cx.set_global(GamepadServiceGlobal(gamepad_handle));

    let linux = match LinuxBackend::new() {
        Ok(b) => b,
        Err(err) => {
            eprintln!("Failed to initialize LinuxBackend: {err}");
            std::process::exit(1);
        }
    };
    let backend_label = "LinuxBackend";

    let event_rx = linux.subscribe_events();
    let navigation = cx.new(|_| NavigationEntity::new());
    let library = cx.new(|_| LibraryEntity::new());
    let queue = cx.new(|_| QueueUiEntity::new());
    let configured_session = hyperx_app::create_configured_session_state(
        resolve_log_dir(),
        resolve_profile_dir(),
        backend_label,
    );
    let session = cx.new(|_| SessionEntity(configured_session));

    hydrate_initial_bootstrap_blocking(&linux, &library, &queue, &session, cx);

    let backend: Arc<dyn LauncherBackend> = Arc::new(linux);

    spawn_event_dispatcher(
        event_rx,
        library.clone(),
        queue.clone(),
        session.clone(),
        cx,
    )
    .detach();

    let window_deps = LauncherWindowDeps {
        backend: Arc::clone(&backend),
        navigation: navigation.clone(),
        library: library.clone(),
        queue: queue.clone(),
        session: session.clone(),
        gamepad_rx: Some(gamepad_rx),
        gamepad_gate,
    };

    if let Err(err) = init_after_launch_coordinator(window_deps, cx) {
        eprintln!("Failed to open HyperX Gaming Launcher window: {err}");
        cx.quit();
        return;
    }

    register_global_shortcuts(navigation, cx);

    cx.activate(true);
}

fn register_embedded_fonts(cx: &mut App) {
    let fonts = collect_embedded_fonts();
    if fonts.is_empty() {
        eprintln!("Warning: no embedded .ttf fonts found under fonts/");
        return;
    }

    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("Warning: failed to register embedded fonts: {err}");
    }
}

fn register_global_shortcuts(navigation: Entity<NavigationEntity>, cx: &mut App) {
    // Fallback Escape handler in case focus sits outside RootShell's dispatch path.
    cx.observe_keystrokes(move |event, _window, cx| {
        let handled_by_root_shell = event
            .context_stack
            .iter()
            .any(|kctx| kctx.contains("root_shell"));
        if event.keystroke.key == "escape" && !handled_by_root_shell {
            navigation.update(cx, |nav, cx| {
                if nav.dismiss_top_layer() {
                    cx.notify();
                }
            });
        }
    })
    .detach();
}
