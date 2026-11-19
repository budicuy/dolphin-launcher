//! Clean-room Linux GPUI binary entrypoint for HyperX Gaming Launcher.

use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, Entity, Focusable, QuitMode, TitlebarOptions, WindowBounds,
    WindowOptions, size,
};
use hyperx_app::cli::{parse_cli_command, usage_text, CliArgs, CliCommand};
use hyperx_app::fresh::reset_launcher_state;
use hyperx_app::{collect_embedded_fonts, spawn_bootstrap_sync};
use hyperx_backend_api::LauncherBackend;
use hyperx_backend_linux::LinuxBackend;
use hyperx_ui_kit::tokens::{init_design_system, ThemeExt};
use hyperx_ui_shell::assets::HyperxAssetSource;
use hyperx_ui_shell::state::{
    spawn_event_dispatcher, LibraryEntity, NavigationEntity, QueueUiEntity, RunnersEntity,
    SessionEntity,
};
use hyperx_ui_shell::views::RootShell;

fn main() {
    let raw_args: Vec<String> = std::env::args().collect();

    let cli = match parse_cli_command(raw_args.iter().cloned()) {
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

    if cli.fresh {
        match reset_launcher_state() {
            Ok(()) => {
                eprintln!("Fresh reset complete: cleared launcher XDG and UMU runtime state.");
            }
            Err(err) => {
                eprintln!("Warning: failed to reset launcher state (--fresh): {err}");
            }
        }
    }

    #[cfg(debug_assertions)]
    {
        let workspace_root = hyperx_app::watch::resolve_workspace_root();
        let no_watch_env = std::env::var("HYPERX_NO_WATCH").ok();
        if let Some(ws_root) = workspace_root.as_deref()
            && hyperx_app::watch::should_enter_watch_mode(
                true,
                &cli,
                no_watch_env.as_deref(),
                Some(ws_root),
            )
        {
            let child_args = hyperx_app::watch::build_child_args(&raw_args);
            std::process::exit(hyperx_app::watch::run_watch_supervisor(
                ws_root,
                &child_args,
            ));
        }
    }

    gpui_platform::application()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| launch_application(cli, cx));
}

fn launch_application(args: CliArgs, cx: &mut App) {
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

    if let Err(err) = open_launcher_window(
        Arc::clone(&backend),
        navigation.clone(),
        library.clone(),
        queue.clone(),
        runners.clone(),
        session.clone(),
        cx,
    ) {
        eprintln!("Failed to open HyperX Gaming Launcher window: {err}");
        cx.quit();
        return;
    }

    spawn_bootstrap_sync(
        Arc::clone(&backend),
        Some(args),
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

fn open_launcher_window(
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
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
                cx,
            )
        });
        let focus_handle = root_view.read(cx).focus_handle(cx);
        window.focus(&focus_handle, cx);
        root_view
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_command_no_args_selects_default_run() {
        let cmd = parse_cli_command(["hyperx-launcher".to_string()]).expect("parse without args");
        assert_eq!(cmd, CliCommand::Run(CliArgs::default()));
    }

    #[test]
    fn cli_command_fresh_and_no_watch_set_flags() {
        let cmd = parse_cli_command([
            "hyperx-launcher".to_string(),
            "--fresh".to_string(),
            "--no-watch".to_string(),
            "--install".to_string(),
            "wuwa".to_string(),
        ])
        .expect("parse fresh and no-watch");
        assert_eq!(
            cmd,
            CliCommand::Run(CliArgs {
                install_id: Some("wuwa".to_string()),
                fresh: true,
                no_watch: true,
            })
        );
    }

    #[test]
    fn cli_command_help_short_circuits_even_with_fresh() {
        assert_eq!(
            parse_cli_command(["hyperx-launcher".to_string(), "--help".to_string()])
                .expect("parse --help"),
            CliCommand::Help
        );
        assert_eq!(
            parse_cli_command(["hyperx-launcher".to_string(), "-h".to_string()])
                .expect("parse -h"),
            CliCommand::Help
        );
        assert_eq!(
            parse_cli_command([
                "hyperx-launcher".to_string(),
                "--fresh".to_string(),
                "--help".to_string(),
            ])
            .expect("parse --fresh --help"),
            CliCommand::Help
        );
    }

    #[test]
    fn cli_command_rejects_legacy_mock_flags() {
        assert!(parse_cli_command([
            "hyperx-launcher".to_string(),
            "--mock-preset".to_string(),
            "populated".to_string(),
        ])
        .is_err());
        assert!(parse_cli_command(["hyperx-launcher".to_string(), "--real".to_string()]).is_err());
    }
}
