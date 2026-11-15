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
use hyperx_backend_mock::MockBackend;
use hyperx_ui_kit::tokens::{init_design_system, ThemeExt};
use hyperx_ui_shell::assets::{BackgroundCache, HyperxAssetSource};
use hyperx_ui_shell::state::{
    spawn_event_dispatcher, LibraryEntity, NavigationEntity, QueueUiEntity, RunnersEntity,
    SessionEntity,
};
use hyperx_ui_shell::views::RootShell;

fn main() {
    let args = match parse_cli_command(std::env::args()) {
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
        .run(move |cx| launch_application(args, cx));
}

fn launch_application(args: CliArgs, cx: &mut App) {
    register_embedded_fonts(cx);
    init_design_system(cx);

    let mock_backend = Arc::new(MockBackend::new(args.mock_preset));
    let backend: Arc<dyn LauncherBackend> = Arc::clone(&mock_backend) as Arc<dyn LauncherBackend>;
    let background_cache = Arc::new(Mutex::new(BackgroundCache::new(4)));

    let event_rx = backend.subscribe_events();
    let navigation = cx.new(|_| NavigationEntity::new());
    let library = cx.new(|_| LibraryEntity::new());
    let queue = cx.new(|_| QueueUiEntity::new());
    let runners = cx.new(|_| RunnersEntity::new());
    let mut configured_session = hyperx_app::create_configured_session_state(
        hyperx_ui_shell::state::resolve_log_dir(),
        hyperx_ui_shell::state::resolve_profile_dir(),
        "MockBackend",
    );
    configured_session.set_preset(args.mock_preset);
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
        mock_backend,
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
    #[cfg(feature = "dev-mock")] mock_backend: Arc<MockBackend>,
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
    {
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
