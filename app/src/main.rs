//! Clean-room Linux GPUI binary entrypoint for Dolphin Launcher.

use std::sync::Arc;

use gpui::{App, AppContext, Entity, QuitMode};
use dolphin_app::window_lifecycle::{LauncherWindowDeps, init_after_launch_coordinator};
use dolphin_app::{collect_embedded_fonts, hydrate_initial_bootstrap_blocking};
use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::LinuxBackend;
use dolphin_components::tokens::init_design_system;
use dolphin_components::{DesignTokens, register_active_locale};
use dolphin_gamepad::{GamepadConfig, GamepadService, GamepadServiceHandle};
use dolphin_i18n::AppLocale;
use dolphin_system_tray::{is_ui_child_process, run_tray_supervisor};
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{
    LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity, resolve_log_dir,
    spawn_event_dispatcher,
};

struct GamepadServiceGlobal(#[allow(dead_code)] GamepadServiceHandle);

impl gpui::Global for GamepadServiceGlobal {}

fn resolve_xdg_base(var: &str, fallback_subpath: &str) -> std::path::PathBuf {
    if let Some(val) = std::env::var_os(var).filter(|v| !v.is_empty()) {
        return std::path::PathBuf::from(val);
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return std::path::PathBuf::from(home).join(fallback_subpath);
    }
    std::path::PathBuf::from("/tmp/dolphin-launcher")
}

fn handle_cli_flags() -> Option<i32> {
    if let Some(code) = dolphin_backend_linux::ops::nte_autoplay::maybe_run_cli_helper() {
        return Some(code);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        let info = dolphin_self_updater::BuildInfo::current();
        println!("{}", info.format_cli_version());
        return Some(0);
    }
    if args.iter().any(|a| a == "--uninstall") {
        let purge_data = args.iter().any(|a| a == "--purge-data");
        let layout = dolphin_self_updater::InstallLayout::resolve_from_env();
        let config_home = resolve_xdg_base("XDG_CONFIG_HOME", ".config");
        let cache_home = resolve_xdg_base("XDG_CACHE_HOME", ".cache");
        let state_home = resolve_xdg_base("XDG_STATE_HOME", ".local/state");
        match dolphin_self_updater::perform_uninstall(
            &layout,
            &config_home,
            &cache_home,
            &state_home,
            purge_data,
        ) {
            Ok(report) => {
                println!(
                    "Dolphin Launcher uninstalled ({} item(s) removed).",
                    report.removed_paths.len()
                );
                if let Some(games_dir) = report.preserved_games_dir {
                    println!("Preserved games directory: {}", games_dir.display());
                }
                if let Some(prefixes_dir) = report.preserved_prefixes_dir {
                    println!("Preserved prefixes directory: {}", prefixes_dir.display());
                }
                return Some(0);
            }
            Err(err) => {
                eprintln!("Uninstall failed: {err}");
                return Some(1);
            }
        }
    }
    None
}

fn main() {
    if let Some(code) = handle_cli_flags() {
        std::process::exit(code);
    }

    if !is_ui_child_process() {
        dolphin_notifications::init_tracing(&resolve_log_dir(), "dolphin-tray");
        std::process::exit(run_tray_supervisor());
    }

    // Cap glibc arenas before tracing/GPUI spawn worker threads without leaking env vars to games.
    let _ = dolphin_app::configure_ui_child_allocator();
    dolphin_notifications::init_tracing(&resolve_log_dir(), "dolphin");
    // No-op in release builds; logs `/proc/self/smaps` and thread snapshots in debug builds.
    dolphin_debugging::init_debug_profiler(
        &resolve_xdg_base("XDG_CACHE_HOME", ".cache").join("dolphin-launcher"),
    );

    gpui_platform::application()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(launch_application);
}

fn launch_application(cx: &mut App) {
    register_embedded_fonts(cx);
    init_design_system(cx);
    dolphin_components::focus::init_focus_engine(cx);

    let (gamepad_handle, gamepad_rx, gamepad_gate) = GamepadService::start(GamepadConfig::default());
    cx.set_global(GamepadServiceGlobal(gamepad_handle));

    let linux = match LinuxBackend::new() {
        Ok(b) => b,
        Err(err) => {
            tracing::error!("Failed to initialize LinuxBackend: {err}");
            std::process::exit(1);
        }
    };
    let backend_label = "LinuxBackend";

    let event_rx = linux.subscribe_events();
    let navigation = cx.new(|_| NavigationEntity::new());
    let library = cx.new(|_| LibraryEntity::new());
    let queue = cx.new(|_| QueueUiEntity::new());
    let configured_session =
        dolphin_app::create_configured_session_state(resolve_log_dir(), backend_label);
    let session = cx.new(|_| SessionEntity(configured_session));

    hydrate_initial_bootstrap_blocking(&linux, &library, &queue, &session, cx);
    dolphin_debugging::record_snapshot("after_bootstrap_hydrate");

    {
        let (ui_scale, font_size, locale) = {
            let settings = &session.read(cx).global_settings;
            (
                settings.ui_scale.factor(),
                settings.font_size.factor(),
                settings.locale.clone(),
            )
        };
        cx.set_global(DesignTokens::with_display_scale(ui_scale, font_size));
        register_active_locale(cx, AppLocale::from_code(&locale));
    }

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
        tracing::error!("Failed to open Dolphin Launcher window: {err}");
        cx.quit();
        return;
    }

    register_global_shortcuts(navigation, cx);

    cx.activate(true);
}

fn register_embedded_fonts(cx: &mut App) {
    let fonts = collect_embedded_fonts();
    if fonts.is_empty() {
        tracing::warn!("No embedded .ttf fonts found under fonts/");
        return;
    }

    if let Err(err) = cx.text_system().add_fonts(fonts) {
        tracing::warn!("Failed to register embedded fonts: {err}");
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
