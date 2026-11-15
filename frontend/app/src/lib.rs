//! Application library exposing CLI parsing, font collection, and store hydration helpers.

pub mod cli;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{AppContext, AssetSource, Entity};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{
    BootstrapSnapshot, GameEntry, InstallId, InstallSettings, MockScenarioPreset,
};
use hyperx_ui_shell::assets::HyperxAssetSource;
use hyperx_ui_shell::state::{
    LibraryEntity, LibraryState, QueueState, QueueUiEntity, RunnersEntity, RunnersState,
    SessionEntity, SessionState,
};

use crate::cli::{resolve_initial_install_focus, CliArgs};

/// Initializes runtime session state with a disk file logger and persisted user profile store.
pub fn create_configured_session_state(
    log_dir: std::path::PathBuf,
    profile_dir: std::path::PathBuf,
    backend_label: &str,
) -> SessionState {
    let logger = hyperx_ui_shell::state::SessionFileLogger::init(log_dir, backend_label);
    let profile = hyperx_ui_shell::state::UserProfileStore::new(profile_dir).load();
    SessionState::default()
        .with_file_logger(logger)
        .with_user_profile(profile)
}

/// Loads all embedded `.ttf` fonts under `fonts/` for registration in GPUI's text system.
pub fn collect_embedded_fonts() -> Vec<Cow<'static, [u8]>> {
    let source = HyperxAssetSource;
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

/// Hydrates library store state from a bootstrap snapshot, clearing any prior install details.
pub fn hydrate_library_state(
    library: &mut LibraryState,
    snapshot: &BootstrapSnapshot,
    catalog: Vec<GameEntry>,
    install_settings: HashMap<InstallId, InstallSettings>,
) {
    library.apply_bootstrap(snapshot);
    library.set_catalog(catalog);
    library.settings = install_settings;
    library.details.clear();
}

/// Resets and hydrates queue store state from a bootstrap snapshot so prior telemetry
/// samples and per-job progress caches never leak across preset switches.
pub fn hydrate_queue_state(queue: &mut QueueState, snapshot: &BootstrapSnapshot) {
    *queue = QueueState::default();
    queue.update_snapshot(snapshot.queue.clone());
}

/// Hydrates runner store state from a bootstrap snapshot while clearing invalid category filters.
pub fn hydrate_runners_state(runners: &mut RunnersState, snapshot: &BootstrapSnapshot) {
    let active_still_valid = runners
        .active_category
        .as_ref()
        .is_some_and(|cat| snapshot.runners.iter().any(|group| &group.name == cat));
    if !active_still_valid {
        runners.active_category = None;
    }
    runners.apply_bootstrap(snapshot.runners.clone());
}

/// Hydrates session store state and active preset label from a bootstrap snapshot.
pub fn hydrate_session_state(
    session: &mut SessionState,
    snapshot: &BootstrapSnapshot,
    preset: MockScenarioPreset,
) {
    session.apply_bootstrap(snapshot);
    session.set_preset(preset);
}

/// Applies a fresh [`BootstrapSnapshot`] and auxiliary catalog/settings data to raw store states.
#[allow(clippy::too_many_arguments)]
pub fn hydrate_store_states(
    snapshot: &BootstrapSnapshot,
    catalog: Vec<GameEntry>,
    install_settings: HashMap<InstallId, InstallSettings>,
    preset: MockScenarioPreset,
    library: &mut LibraryState,
    queue: &mut QueueState,
    runners: &mut RunnersState,
    session: &mut SessionState,
) {
    hydrate_library_state(library, snapshot, catalog, install_settings);
    hydrate_queue_state(queue, snapshot);
    hydrate_runners_state(runners, snapshot);
    hydrate_session_state(session, snapshot, preset);
}

/// Applies a fresh [`BootstrapSnapshot`] and auxiliary catalog/settings data into UI stores.
#[allow(clippy::too_many_arguments)]
pub fn hydrate_stores_from_snapshot<C: AppContext>(
    snapshot: &BootstrapSnapshot,
    catalog: Vec<GameEntry>,
    install_settings: HashMap<InstallId, InstallSettings>,
    preset: MockScenarioPreset,
    library: &Entity<LibraryEntity>,
    queue: &Entity<QueueUiEntity>,
    runners: &Entity<RunnersEntity>,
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

    runners.update(cx, |r, cx| {
        hydrate_runners_state(r, snapshot);
        cx.notify();
    });

    session.update(cx, |s, cx| {
        hydrate_session_state(s, snapshot, preset);
        cx.notify();
    });
}

/// Runs `backend.bootstrap()` on GPUI's background executor, hydrates all stores,
/// applies optional CLI `--install` selection, and loads active install details asynchronously.
#[allow(clippy::too_many_arguments)]
pub fn spawn_bootstrap_sync(
    backend: Arc<dyn LauncherBackend>,
    cli_args: Option<CliArgs>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    cx: &mut gpui::App,
) {
    let active_preset = session.read(cx).active_preset;
    let bg_backend = Arc::clone(&backend);
    let bootstrap_task = cx
        .background_executor()
        .spawn(async move { bg_backend.bootstrap().await });

    cx.spawn(async move |cx| match bootstrap_task.await {
        Ok(snapshot) => {
            let target_install_id = match cli_args.as_ref() {
                Some(args) => match resolve_initial_install_focus(args, &snapshot.installs) {
                    Ok(Some(id)) => Some(id),
                    Ok(None) => snapshot.active_install_id.clone(),
                    Err(warning_msg) => {
                        session.update(cx, |sess, cx| {
                            sess.push_notification(
                                warning_msg.clone(),
                                true,
                                Some(warning_msg),
                                "app::bootstrap",
                            );
                            cx.notify();
                        });
                        snapshot.active_install_id.clone()
                    }
                },
                None => snapshot.active_install_id.clone(),
            };

            hydrate_stores_from_snapshot(
                &snapshot,
                snapshot.catalog.clone(),
                snapshot.install_settings.clone(),
                active_preset,
                &library,
                &queue,
                &runners,
                &session,
                cx,
            );

            if let Some(install_id) = target_install_id {
                library.update(cx, |lib, cx| {
                    lib.select_install(install_id.clone());
                    cx.notify();
                });

                let sel_backend = Arc::clone(&backend);
                let sel_task = cx
                    .background_executor()
                    .spawn(async move { sel_backend.select_install(&install_id).await });

                match sel_task.await {
                    Ok(details) => {
                        library.update(cx, |lib, cx| {
                            lib.select_install(details.id.clone());
                            lib.set_details(details);
                            cx.notify();
                        });
                    }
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
                    }
                }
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
    })
    .detach();
}
