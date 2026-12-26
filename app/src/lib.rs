//! Application library exposing font collection, window lifecycle, and store hydration helpers.

pub mod window_lifecycle;

use std::borrow::Cow;
use std::collections::HashMap;

use gpui::{AppContext, AssetSource, Entity};
use dolphin_backend_linux::LinuxBackend;
use dolphin_domain::{BootstrapSnapshot, GameEntry, InstallId, InstallSettings, MainView};
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{
    LibraryEntity, LibraryState, NavigationState, QueueState, QueueUiEntity, SessionEntity,
    SessionFileLogger, SessionState,
};

/// Caps glibc malloc arenas for the UI child process without injecting `MALLOC_ARENA_MAX`
/// into the process environment (so spawned Proton/Wine/SteamRT games never inherit it).
///
/// Must be called early while the UI child process is still single-threaded. Respects any
/// explicit `MALLOC_ARENA_MAX` override already provided by the user.
pub fn configure_ui_child_allocator() -> bool {
    if std::env::var_os("MALLOC_ARENA_MAX").is_some() {
        return false;
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        // Safe libc call tuning only the current process's glibc arena cap.
        libc::mallopt(libc::M_ARENA_MAX, 2) != 0
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        false
    }
}

/// Initializes runtime session state with a disk file logger.
pub fn create_configured_session_state(
    log_dir: std::path::PathBuf,
    backend_label: &str,
) -> SessionState {
    let logger = SessionFileLogger::init(log_dir, backend_label);
    SessionState::default().with_file_logger(logger)
}

/// Loads all embedded `.ttf` fonts under `fonts/` for registration in GPUI's text system.
pub fn collect_embedded_fonts() -> Vec<Cow<'static, [u8]>> {
    let source = DolphinAssetSource;
    let Ok(entries) = source.list("fonts") else {
        return Vec::new();
    };

    let mut fonts = Vec::new();
    for path in entries {
        if !path.ends_with(".ttf") {
            continue;
        }
        if let Ok(Some(bytes)) = source.load(path.as_ref()) {
            fonts.push(bytes);
        }
    }
    fonts
}

/// Hydrates library store state from a bootstrap snapshot, replacing prior install details.
pub fn hydrate_library_state(
    library: &mut LibraryState,
    snapshot: &BootstrapSnapshot,
    catalog: Vec<GameEntry>,
    install_settings: HashMap<InstallId, InstallSettings>,
) {
    library.apply_bootstrap(snapshot);
    library.set_catalog(catalog);
    library.settings = install_settings;
}

/// Resets and hydrates queue store state from a bootstrap snapshot so prior telemetry
/// samples and per-job progress caches never leak across bootstrap refreshes.
pub fn hydrate_queue_state(queue: &mut QueueState, snapshot: &BootstrapSnapshot) {
    *queue = QueueState::default();
    queue.update_snapshot(snapshot.queue.clone());
}

/// Hydrates session store state from a bootstrap snapshot.
pub fn hydrate_session_state(session: &mut SessionState, snapshot: &BootstrapSnapshot) {
    session.apply_bootstrap(snapshot);
}

/// Applies a fresh [`BootstrapSnapshot`] and auxiliary catalog/settings data to raw store states.
#[allow(clippy::too_many_arguments)]
pub fn hydrate_store_states(
    snapshot: &BootstrapSnapshot,
    catalog: Vec<GameEntry>,
    install_settings: HashMap<InstallId, InstallSettings>,
    library: &mut LibraryState,
    queue: &mut QueueState,
    session: &mut SessionState,
) {
    hydrate_library_state(library, snapshot, catalog, install_settings);
    hydrate_queue_state(queue, snapshot);
    hydrate_session_state(session, snapshot);
}

/// Applies a fresh [`BootstrapSnapshot`] and auxiliary catalog/settings data into UI stores.
#[allow(clippy::too_many_arguments)]
pub fn hydrate_stores_from_snapshot<C: AppContext>(
    snapshot: &BootstrapSnapshot,
    catalog: Vec<GameEntry>,
    install_settings: HashMap<InstallId, InstallSettings>,
    library: &Entity<LibraryEntity>,
    queue: &Entity<QueueUiEntity>,
    session: &Entity<SessionEntity>,
    cx: &mut C,
) {
    library.update(cx, |lib, cx| {
        hydrate_library_state(lib, snapshot, catalog, install_settings);
        cx.notify();
    });

    queue.update(cx, |q, cx| {
        hydrate_queue_state(q, snapshot);
        cx.notify();
    });

    session.update(cx, |s, cx| {
        hydrate_session_state(s, snapshot);
        cx.notify();
    });
}

/// Synchronously executes local initial bootstrap and active-install hydration before opening
/// the main GPUI window so Frame 1 renders directly without an empty-library flash.
pub fn hydrate_initial_bootstrap_blocking(
    backend: &LinuxBackend,
    library: &Entity<LibraryEntity>,
    queue: &Entity<QueueUiEntity>,
    session: &Entity<SessionEntity>,
    cx: &mut gpui::App,
) {
    match backend.bootstrap_initial_snapshot_blocking() {
        Ok((snapshot, details_result)) => {
            let target_install_id = snapshot.active_install_id.clone();

            hydrate_stores_from_snapshot(
                &snapshot,
                snapshot.catalog.clone(),
                snapshot.install_settings.clone(),
                library,
                queue,
                session,
                cx,
            );

            if let Some(install_id) = target_install_id {
                let details_opt = match details_result {
                    Ok(details) => details,
                    Err(err) => {
                        let detail = format!("Failed to fetch initial install details: {err:?}");
                        session.update(cx, |sess, cx| {
                            sess.push_notification(
                                err.to_string(),
                                true,
                                Some(detail),
                                "app::bootstrap",
                            );
                            cx.notify();
                        });
                        None
                    }
                };
                library.update(cx, |lib, cx| {
                    lib.select_install(install_id);
                    if let Some(details) = details_opt {
                        lib.select_install(details.id.clone());
                        lib.set_details(details);
                    }
                    cx.notify();
                });
            }
        }
        Err(err) => {
            let summary = format!("Failed to bootstrap launcher: {err}");
            let detail = format!("bootstrap error: {err:?}");
            session.update(cx, |sess, cx| {
                sess.push_notification(summary, true, Some(detail), "app::bootstrap");
                cx.notify();
            });
        }
    }
}

/// Synchronizes initial [`MainView`] from the hydrated library state: opens `MainView::Library`
/// when no games are installed yet, or `MainView::GameStage` when at least one install exists.
pub fn sync_initial_main_view(library: &LibraryState, navigation: &mut NavigationState) {
    if library.installs.is_empty() {
        navigation.set_main_view(MainView::Library);
    } else {
        navigation.set_main_view(MainView::GameStage);
    }
}

#[cfg(test)]
mod tests {
    use dolphin_domain::InstallCard;

    use super::*;

    #[test]
    fn sync_initial_main_view_opens_library_when_installs_empty() {
        let empty = LibraryState::default();
        let mut nav = NavigationState::default();
        sync_initial_main_view(&empty, &mut nav);
        assert_eq!(nav.main_view, MainView::Library);

        let with_install = LibraryState {
            installs: vec![InstallCard {
                id: "local-test".into(),
                game_id: "local-test".into(),
                display_name: "Test".into(),
                icon_path: None,
                background_image_path: None,
                installed_version: "Local".into(),
                latest_version: String::new(),
                sort_order: 0,
                is_local_game: true,
                has_custom_background: false,
                last_played_at: None,
            }],
            ..Default::default()
        };
        sync_initial_main_view(&with_install, &mut nav);
        assert_eq!(nav.main_view, MainView::GameStage);
    }
}
