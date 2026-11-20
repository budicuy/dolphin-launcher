//! Clean-room Linux GPUI binary entrypoint for HyperX Gaming Launcher.

use std::sync::Arc;

use gpui::{App, AppContext, Entity, QuitMode};
use hyperx_app::after_launch::{
    init_after_launch_coordinator, is_ui_child_process, run_tray_supervisor, LauncherWindowDeps,
};
use hyperx_app::{collect_embedded_fonts, spawn_bootstrap_sync};
use hyperx_backend_api::LauncherBackend;
use hyperx_backend_linux::LinuxBackend;
use hyperx_ui_kit::tokens::init_design_system;
use hyperx_ui_shell::assets::HyperxAssetSource;
use hyperx_ui_shell::state::{
    spawn_event_dispatcher, LibraryEntity, NavigationEntity, QueueUiEntity, RunnersEntity,
    SessionEntity,
};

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

    let linux = match LinuxBackend::new() {
        Ok(b) => b,
        Err(err) => {
            eprintln!("Failed to initialize LinuxBackend: {err}");
            std::process::exit(1);
        }
    };
    let backend: Arc<dyn LauncherBackend> = Arc::new(linux);
    let backend_label = "LinuxBackend";

    let event_rx = backend.subscribe_events();
    let navigation = cx.new(|_| NavigationEntity::new());
    let library = cx.new(|_| LibraryEntity::new());
    let queue = cx.new(|_| QueueUiEntity::new());
    let runners = cx.new(|_| RunnersEntity::new());
    let configured_session = hyperx_app::create_configured_session_state(
        hyperx_ui_shell::state::resolve_log_dir(),
        hyperx_ui_shell::state::resolve_profile_dir(),
        backend_label,
    );
    let session = cx.new(|_| SessionEntity(configured_session));

    spawn_event_dispatcher(
        event_rx,
        library.clone(),
        queue.clone(),
        runners.clone(),
        session.clone(),
        cx,
    )
    .detach();

    let window_deps = LauncherWindowDeps {
        backend: Arc::clone(&backend),
        navigation: navigation.clone(),
        library: library.clone(),
        queue: queue.clone(),
        runners: runners.clone(),
        session: session.clone(),
    };

    if let Err(err) = init_after_launch_coordinator(window_deps, cx) {
        eprintln!("Failed to open HyperX Gaming Launcher window: {err}");
        cx.quit();
        return;
    }

    spawn_bootstrap_sync(
        Arc::clone(&backend),
        library,
        queue,
        runners,
        session,
        cx,
    );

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
