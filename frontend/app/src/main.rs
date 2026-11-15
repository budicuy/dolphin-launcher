//! Clean-room Linux GPUI binary entrypoint for HyperX Gaming Launcher.

use std::sync::{Arc, Mutex};

use gpui::{
    App, AppContext, Bounds, Entity, Focusable, QuitMode, TitlebarOptions, WindowBounds,
    WindowOptions, size,
};
#[cfg(feature = "dev-mock")]
use hyperx_app::cli::next_mock_preset;
use hyperx_app::cli::{parse_cli_command, usage_text, CliArgs, CliCommand};
use hyperx_app::{collect_embedded_fonts, spawn_bootstrap_sync};
use hyperx_backend_api::LauncherBackend;
use hyperx_backend_linux::LinuxBackend;
#[cfg(feature = "dev-mock")]
use hyperx_backend_mock::MockBackend;
use hyperx_ui_kit::tokens::{init_design_system, ThemeExt};
use hyperx_ui_shell::assets::{BackgroundCache, HyperxAssetSource};
use hyperx_ui_shell::state::{
    spawn_event_dispatcher, LibraryEntity, NavigationEntity, QueueUiEntity, RunnersEntity,
    SessionEntity,
};
use hyperx_ui_shell::views::RootShell;

fn main() {
    let raw_args: Vec<String> = std::env::args().collect();

    let mode = match parse_cli_mode(&raw_args) {
        Ok(LaunchBackendMode::Help) => {
            println!("{}", usage_text());
            return;
        }
        Ok(mode) => mode,
        Err(err) => {
            eprintln!("Error: {err}\n\n{}", usage_text());
            std::process::exit(2);
        }
    };

    let cli = match parse_cli_command(raw_args) {
        Ok(CliCommand::Help) => {
            println!("{}", usage_text());
            return;
        }
        Ok(CliCommand::Run(cli)) => cli,
        Err(err) => {
            eprintln!("Error: {err}\n\n{}", usage_text());
            std::process::exit(2);
        }
    };

    gpui_platform::application()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| launch_application(mode, cli, cx));
}

fn launch_application(mode: LaunchBackendMode, args: CliArgs, cx: &mut App) {
    register_embedded_fonts(cx);
    init_design_system(cx);

    #[cfg(feature = "dev-mock")]
    let mut dev_mock_backend: Option<Arc<MockBackend>> = None;

    let (backend, backend_label): (Arc<dyn LauncherBackend>, &str) = match &mode {
        LaunchBackendMode::LinuxReal => {
            let linux = match LinuxBackend::new() {
                Ok(b) => b,
                Err(err) => {
                    eprintln!("Failed to initialize LinuxBackend: {err}");
                    std::process::exit(1);
                }
            };
            (Arc::new(linux), "LinuxBackend")
        }
        #[cfg(feature = "dev-mock")]
        LaunchBackendMode::Mock(preset) => {
            let mock = Arc::new(MockBackend::new(*preset));
            dev_mock_backend = Some(Arc::clone(&mock));
            (mock, "MockBackend")
        }
        #[cfg(not(feature = "dev-mock"))]
        LaunchBackendMode::Mock(_) => {
            eprintln!("Error: Mock mode requires compiling with --features dev-mock");
            std::process::exit(2);
        }
        LaunchBackendMode::Help => {
            println!("{}", usage_text());
            cx.quit();
            return;
        }
    };

    let background_cache = Arc::new(Mutex::new(BackgroundCache::new(4)));

    let event_rx = backend.subscribe_events();
    let navigation = cx.new(|_| NavigationEntity::new());
    let library = cx.new(|_| LibraryEntity::new());
    let queue = cx.new(|_| QueueUiEntity::new());
    let runners = cx.new(|_| RunnersEntity::new());
    let mut configured_session = hyperx_app::create_configured_session_state(
        hyperx_ui_shell::state::resolve_log_dir(),
        hyperx_ui_shell::state::resolve_profile_dir(),
        backend_label,
    );
    if let LaunchBackendMode::Mock(preset) = mode {
        configured_session.set_preset(preset);
    }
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

    spawn_bootstrap_sync(
        Arc::clone(&backend),
        Some(args),
        library.clone(),
        queue.clone(),
        runners.clone(),
        session.clone(),
        cx,
    );

    if let Err(err) = open_launcher_window(
        Arc::clone(&backend),
        navigation.clone(),
        library.clone(),
        queue.clone(),
        runners.clone(),
        session.clone(),
        Arc::clone(&background_cache),
        cx,
    ) {
        eprintln!("Failed to open HyperX Gaming Launcher window: {err}");
        cx.quit();
        return;
    }

    register_global_shortcuts(
        navigation,
        backend,
        #[cfg(feature = "dev-mock")]
        dev_mock_backend,
        library,
        queue,
        runners,
        session,
        cx,
    );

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

#[allow(clippy::too_many_arguments)]
fn open_launcher_window(
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    background_cache: Arc<Mutex<BackgroundCache>>,
    cx: &mut App,
) -> gpui::Result<gpui::WindowHandle<RootShell>> {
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
            title: Some("HyperX Gaming Launcher".into()),
            ..Default::default()
        }),
        app_id: Some("hyperx-launcher".to_string()),
        ..Default::default()
    };

    cx.open_window(window_options, move |window, cx| {
        let root_view = cx.new(|cx| {
            RootShell::new(
                backend,
                navigation,
                library,
                queue,
                runners,
                session,
                background_cache,
                cx,
            )
        });
        let focus_handle = root_view.read(cx).focus_handle(cx);
        window.focus(&focus_handle, cx);
        root_view
    })
}

#[allow(clippy::too_many_arguments, unused_variables)]
fn register_global_shortcuts(
    navigation: Entity<NavigationEntity>,
    backend: Arc<dyn LauncherBackend>,
    #[cfg(feature = "dev-mock")] mock_backend: Option<Arc<MockBackend>>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    cx: &mut App,
) {
    #[cfg(feature = "dev-mock")]
    let nav_for_preset = navigation.clone();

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

    #[cfg(feature = "dev-mock")]
    if let Some(mock_backend) = mock_backend {
        cx.intercept_keystrokes(move |event, _window, cx| {
            let m = event.keystroke.modifiers;
            let is_ctrl_shift_b = m.control
                && m.shift
                && !m.alt
                && !m.platform
                && event.keystroke.key.eq_ignore_ascii_case("b");

            if !is_ctrl_shift_b {
                return;
            }

            cx.stop_propagation();

            nav_for_preset.update(cx, |nav, cx| {
                nav.dialog_queue.clear();
                nav.set_context_menu(false);
                nav.close_popup();
                cx.notify();
            });

            let next = next_mock_preset(mock_backend.current_preset());
            session.update(cx, |sess, cx| {
                sess.set_preset(next);
                cx.notify();
            });
            mock_backend.switch_preset(next);

            spawn_bootstrap_sync(
                Arc::clone(&backend),
                None,
                library.clone(),
                queue.clone(),
                runners.clone(),
                session.clone(),
                cx,
            );
        })
        .detach();
    }
}

/// Mode backend yang akan dijalankan aplikasi HyperX Launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchBackendMode {
    /// Backend Proton native Linux riil (default produksi).
    LinuxReal,
    /// Backend mock in-memory untuk pengembangan UI.
    Mock(hyperx_domain::MockScenarioPreset),
    /// Permintaan bantuan pemakaian CLI (--help / -h).
    Help,
}

/// Menentukan mode backend berdasarkan argumen baris perintah.
pub fn parse_cli_mode<I, T>(args: I) -> Result<LaunchBackendMode, String>
where
    I: IntoIterator<Item = T>,
    T: AsRef<str>,
{
    let mut iter = args.into_iter();
    let _program_name = iter.next();

    let mut mock_preset_str = None;
    let mut is_help = false;

    while let Some(arg) = iter.next() {
        let s = arg.as_ref();
        match s {
            "-h" | "--help" => is_help = true,
            "--mock-preset" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "Missing value for --mock-preset".to_string())?;
                mock_preset_str = Some(val.as_ref().to_string());
            }
            "--real" => {}
            "--install" => {
                let _ = iter.next();
            }
            _ => {
                if let Some(val) = s.strip_prefix("--mock-preset=") {
                    mock_preset_str = Some(val.to_string());
                } else if s.starts_with("--install=") {
                    // Allowed flag with equals syntax
                } else if s.starts_with('-') {
                    return Err(format!("Unknown flag '{s}'"));
                } else {
                    return Err(format!("Unexpected positional argument '{s}'"));
                }
            }
        }
    }

    if is_help {
        return Ok(LaunchBackendMode::Help);
    }

    if let Some(preset_raw) = mock_preset_str {
        #[cfg(feature = "dev-mock")]
        {
            let preset = hyperx_app::cli::parse_mock_preset(&preset_raw)?;
            Ok(LaunchBackendMode::Mock(preset))
        }
        #[cfg(not(feature = "dev-mock"))]
        {
            let _ = preset_raw;
            Err("The --mock-preset flag requires compiling with --features dev-mock".to_string())
        }
    } else {
        Ok(LaunchBackendMode::LinuxReal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "dev-mock")]
    use hyperx_domain::MockScenarioPreset;

    #[test]
    fn parse_cli_mode_no_args_selects_linux_real() {
        let mode = parse_cli_mode(["hyperx-launcher"]).expect("parse without args");
        assert_eq!(mode, LaunchBackendMode::LinuxReal);
    }

    #[cfg(feature = "dev-mock")]
    #[test]
    fn parse_cli_mode_mock_preset_selects_mock() {
        let mode = parse_cli_mode(["hyperx-launcher", "--mock-preset", "populated"])
            .expect("parse mock-preset");
        assert_eq!(
            mode,
            LaunchBackendMode::Mock(MockScenarioPreset::PopulatedIdle)
        );
    }

    #[cfg(not(feature = "dev-mock"))]
    #[test]
    fn parse_cli_mode_mock_preset_without_dev_mock_fails() {
        let err = parse_cli_mode(["hyperx-launcher", "--mock-preset", "populated"]).unwrap_err();
        assert!(err.contains("dev-mock"));
    }

    #[test]
    fn parse_cli_mode_help_flag_selects_help() {
        let mode = parse_cli_mode(["hyperx-launcher", "--help"]).expect("parse help");
        assert_eq!(mode, LaunchBackendMode::Help);
        let mode_short = parse_cli_mode(["hyperx-launcher", "-h"]).expect("parse short help");
        assert_eq!(mode_short, LaunchBackendMode::Help);
    }
}

