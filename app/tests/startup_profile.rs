use std::sync::Arc;
use std::time::Instant;

use gpui::{AppContext, QuitMode, WindowOptions};
use hyperx_app::{collect_embedded_fonts, create_configured_session_state};
use hyperx_backend_api::LauncherBackend;
use hyperx_backend_linux::LinuxBackend;
use hyperx_components::tokens::DesignTokens;
use hyperx_ui::assets::HyperxAssetSource;
use hyperx_ui::entities::{
    LibraryEntity, NavigationEntity, QueueUiEntity, RunnersEntity, SessionEntity, resolve_log_dir,
    resolve_profile_dir,
};
use hyperx_ui::root_shell::RootShell;

#[test]
fn profile_frontend_startup_baseline() {
    let t_total = Instant::now();
    let app = gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit);

    app.run(move |cx| {
        let t_fonts_0 = Instant::now();
        let fonts = collect_embedded_fonts();
        let font_count = fonts.len();
        let _ = cx.text_system().add_fonts(fonts);
        let t_fonts = t_fonts_0.elapsed();

        let t_ds_0 = Instant::now();
        cx.set_global(DesignTokens::default());
        let t_ds = t_ds_0.elapsed();

        let t_be_0 = Instant::now();
        let backend: Arc<dyn LauncherBackend> = Arc::new(LinuxBackend::new().unwrap());
        let t_be = t_be_0.elapsed();

        let t_entities_0 = Instant::now();
        let navigation = cx.new(|_| NavigationEntity::new());
        let library = cx.new(|_| LibraryEntity::new());
        let queue = cx.new(|_| QueueUiEntity::new());
        let runners = cx.new(|_| RunnersEntity::new());
        let session_state = create_configured_session_state(
            resolve_log_dir(),
            resolve_profile_dir(),
            "LinuxBackend",
        );
        let session = cx.new(|_| SessionEntity(session_state));
        let t_entities = t_entities_0.elapsed();

        let t_win_0 = Instant::now();
        let root_window = cx
            .open_window(WindowOptions::default(), move |_window, cx| {
                cx.new(|cx| {
                    RootShell::new(
                        backend,
                        navigation,
                        library,
                        queue,
                        runners,
                        session,
                        cx,
                    )
                })
            })
            .unwrap();
        let t_open_window = t_win_0.elapsed();

        let t_draw_0 = Instant::now();
        let _ = root_window.update(cx, |_, window, cx| {
            window.refresh();
            cx.notify();
        });
        let t_first_refresh = t_draw_0.elapsed();

        eprintln!("=== BASELINE FRONTUP STARTUP PROFILE ===");
        eprintln!(
            "register_embedded_fonts ({} fonts): {:.2} ms",
            font_count,
            t_fonts.as_secs_f64() * 1000.0
        );
        eprintln!(
            "init_design_system:                 {:.2} ms",
            t_ds.as_secs_f64() * 1000.0
        );
        eprintln!(
            "LinuxBackend::new():                {:.2} ms",
            t_be.as_secs_f64() * 1000.0
        );
        eprintln!(
            "GPUI entities init:                 {:.2} ms",
            t_entities.as_secs_f64() * 1000.0
        );
        eprintln!(
            "open_window + RootShell::new:       {:.2} ms",
            t_open_window.as_secs_f64() * 1000.0
        );
        eprintln!(
            "first window refresh:               {:.2} ms",
            t_first_refresh.as_secs_f64() * 1000.0
        );
        eprintln!(
            "TOTAL to first window:              {:.2} ms",
            t_total.elapsed().as_secs_f64() * 1000.0
        );

        cx.spawn(async move |cx| {
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
