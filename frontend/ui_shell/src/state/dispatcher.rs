//! Asynchronous backend event subscription dispatcher.

use async_channel::Receiver;
use gpui::{App, Entity, Task};
use hyperx_domain::BackendEvent;

use crate::state::library::{LibraryEntity, LibraryState};
use crate::state::queue::{QueueState, QueueUiEntity};
use crate::state::runners::{RunnersEntity, RunnersState};
use crate::state::session::{SessionEntity, SessionState};

/// Target store identified for notification by an incoming event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchTarget {
    Library,
    Queue,
    Runners,
    Session,
    Exit,
    None,
}

/// Pure synchronous state transition handler for unit testing and deterministic dispatch.
///
/// Updates only the state affected by the incoming [`BackendEvent`] and returns the
/// target category if a UI re-render notification is required.
pub fn dispatch_backend_event_sync(
    event: BackendEvent,
    library: &mut LibraryState,
    queue: &mut QueueState,
    runners: &mut RunnersState,
    session: &mut SessionState,
) -> DispatchTarget {
    match event {
        BackendEvent::LibrarySynced(installs) => {
            library.update_installs(installs);
            DispatchTarget::Library
        }
        BackendEvent::CatalogSynced(catalog) => {
            library.set_catalog(catalog);
            DispatchTarget::Library
        }
        BackendEvent::RepositoriesSynced(repos) => {
            library.set_repositories(repos);
            DispatchTarget::Library
        }
        BackendEvent::InstallSelected(details) => {
            library.select_install(details.id.clone());
            library.set_details(details);
            DispatchTarget::Library
        }
        BackendEvent::InstallSettingsUpdated {
            install_id,
            settings,
        } => {
            library.set_install_settings(install_id, settings);
            DispatchTarget::Library
        }
        BackendEvent::QueueUpdated(snapshot) => {
            queue.update_snapshot(snapshot);
            DispatchTarget::Queue
        }
        BackendEvent::JobProgress(sample) => {
            if queue.record_progress(sample) {
                DispatchTarget::Queue
            } else {
                DispatchTarget::None
            }
        }
        BackendEvent::RunnerProgress {
            version,
            progress,
            installed,
        } => {
            runners.update_progress(&version, progress, installed);
            DispatchTarget::Runners
        }
        BackendEvent::MediaCacheUpdated {
            game_id,
            image_path,
            video_path,
        } => {
            for card in &mut library.installs {
                if card.game_id == game_id {
                    if let Some(ref img) = image_path {
                        card.background_path = Some(img.clone());
                    }
                    if let Some(ref vid) = video_path {
                        card.background_video_path = Some(vid.clone());
                    }
                }
            }
            for details in library.details.values_mut() {
                if details.game_id == game_id {
                    if let Some(ref img) = image_path {
                        details.banner_url = Some(img.clone());
                    }
                    if let Some(ref vid) = video_path {
                        details.background_video_path = Some(vid.clone());
                    }
                }
            }
            for entry in &mut library.catalog {
                if entry.id == game_id {
                    if let Some(ref img) = image_path {
                        entry.banner_url = Some(img.clone());
                    }
                    if let Some(ref vid) = video_path {
                        entry.background_video_path = Some(vid.clone());
                    }
                }
            }
            DispatchTarget::Library
        }
        BackendEvent::SessionChanged {
            connectivity,
            running,
        } => {
            session.update_connectivity(connectivity);
            session.update_running(running);
            DispatchTarget::Session
        }
        BackendEvent::Toast {
            message,
            is_error,
            detail_log,
        } => {
            session.push_notification(message, is_error, detail_log, "backend");
            DispatchTarget::Session
        }
        BackendEvent::RunnersSynced(groups) => {
            runners.set_groups(groups);
            DispatchTarget::Runners
        }
        BackendEvent::GlobalSettingsUpdated(settings) => {
            session.set_global_settings(settings);
            DispatchTarget::Session
        }
        BackendEvent::PresetsSynced(presets) => {
            session.set_env_presets(presets);
            DispatchTarget::Session
        }
        BackendEvent::SteamRuntimesUpdated(runtimes) => {
            session.set_steam_runtimes(runtimes);
            DispatchTarget::Session
        }
        BackendEvent::PrefixesUpdated(prefixes) => {
            session.set_prefixes(prefixes);
            DispatchTarget::Session
        }
        BackendEvent::ExitRequested => DispatchTarget::Exit,
    }
}

/// Spawns a background task consuming events from the backend channel and forwarding
/// updates strictly to affected GPUI entities.
pub fn spawn_event_dispatcher(
    receiver: Receiver<BackendEvent>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    cx: &App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(event) = receiver.recv().await {
            match event {
                BackendEvent::LibrarySynced(installs) => {
                    library.update(cx, |lib, cx| {
                        lib.update_installs(installs);
                        cx.notify();
                    });
                }
                BackendEvent::CatalogSynced(catalog) => {
                    library.update(cx, |lib, cx| {
                        lib.set_catalog(catalog);
                        cx.notify();
                    });
                }
                BackendEvent::RepositoriesSynced(repos) => {
                    library.update(cx, |lib, cx| {
                        lib.set_repositories(repos);
                        cx.notify();
                    });
                }
                BackendEvent::InstallSelected(details) => {
                    library.update(cx, |lib, cx| {
                        lib.select_install(details.id.clone());
                        lib.set_details(details);
                        cx.notify();
                    });
                }
                BackendEvent::InstallSettingsUpdated {
                    install_id,
                    settings,
                } => {
                    library.update(cx, |lib, cx| {
                        lib.set_install_settings(install_id, settings);
                        cx.notify();
                    });
                }
                BackendEvent::QueueUpdated(snapshot) => {
                    queue.update(cx, |q, cx| {
                        q.update_snapshot(snapshot);
                        cx.notify();
                    });
                }
                BackendEvent::JobProgress(sample) => {
                    queue.update(cx, |q, cx| {
                        if q.record_progress(sample) {
                            cx.notify();
                        }
                    });
                }
                BackendEvent::RunnerProgress {
                    version,
                    progress,
                    installed,
                } => {
                    runners.update(cx, |r, cx| {
                        r.update_progress(&version, progress, installed);
                        cx.notify();
                    });
                }
                BackendEvent::MediaCacheUpdated {
                    game_id,
                    image_path,
                    video_path,
                } => {
                    library.update(cx, |lib, cx| {
                        for card in &mut lib.installs {
                            if card.game_id == game_id {
                                if let Some(ref img) = image_path {
                                    card.background_path = Some(img.clone());
                                }
                                if let Some(ref vid) = video_path {
                                    card.background_video_path = Some(vid.clone());
                                }
                            }
                        }
                        for details in lib.details.values_mut() {
                            if details.game_id == game_id {
                                if let Some(ref img) = image_path {
                                    details.banner_url = Some(img.clone());
                                }
                                if let Some(ref vid) = video_path {
                                    details.background_video_path = Some(vid.clone());
                                }
                            }
                        }
                        cx.notify();
                    });
                }
                BackendEvent::SessionChanged {
                    connectivity,
                    running,
                } => {
                    session.update(cx, |s, cx| {
                        s.update_connectivity(connectivity);
                        s.update_running(running);
                        cx.notify();
                    });
                }
                BackendEvent::Toast {
                    message,
                    is_error,
                    detail_log,
                } => {
                    session.update(cx, |s, cx| {
                        s.push_notification(message, is_error, detail_log, "backend");
                        cx.notify();
                    });
                }
                BackendEvent::RunnersSynced(groups) => {
                    runners.update(cx, |r, cx| {
                        r.set_groups(groups);
                        cx.notify();
                    });
                }
                BackendEvent::GlobalSettingsUpdated(settings) => {
                    session.update(cx, |s, cx| {
                        s.set_global_settings(settings);
                        cx.notify();
                    });
                }
                BackendEvent::SteamRuntimesUpdated(runtimes) => {
                    session.update(cx, |s, cx| {
                        s.set_steam_runtimes(runtimes);
                        cx.notify();
                    });
                }
                BackendEvent::PrefixesUpdated(prefixes) => {
                    session.update(cx, |s, cx| {
                        s.set_prefixes(prefixes);
                        cx.notify();
                    });
                }
                BackendEvent::PresetsSynced(presets) => {
                    session.update(cx, |s, cx| {
                        s.set_env_presets(presets);
                        cx.notify();
                    });
                }
                BackendEvent::ExitRequested => {
                    cx.update(|cx| {
                        cx.quit();
                    });
                }
            }
        }
    })
}
