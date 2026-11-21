//! Asynchronous backend event subscription dispatcher for GPUI entities.

use async_channel::Receiver;
use gpui::{App, Entity, Task};
pub use hyperx_app_state::{DispatchTarget, dispatch_backend_event_sync};
use hyperx_domain::BackendEvent;

use crate::entities::{LibraryEntity, QueueUiEntity, RunnersEntity, SessionEntity};

/// Spawns a background task consuming events from the backend channel and forwarding
/// updates strictly to affected GPUI entities via [`dispatch_backend_event_sync`].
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
                BackendEvent::LibrarySynced(_)
                | BackendEvent::CatalogSynced(_)
                | BackendEvent::InstallSelected(_)
                | BackendEvent::InstallSettingsUpdated { .. }
                | BackendEvent::MediaCacheUpdated { .. } => {
                    library.update(cx, |lib, cx| {
                        let mut dummy_q = Default::default();
                        let mut dummy_r = Default::default();
                        let mut dummy_s = Default::default();
                        if dispatch_backend_event_sync(
                            event,
                            &mut lib.0,
                            &mut dummy_q,
                            &mut dummy_r,
                            &mut dummy_s,
                        ) == DispatchTarget::Library
                        {
                            cx.notify();
                        }
                    });
                }
                BackendEvent::QueueUpdated(_) | BackendEvent::JobProgress(_) => {
                    queue.update(cx, |q, cx| {
                        let mut dummy_l = Default::default();
                        let mut dummy_r = Default::default();
                        let mut dummy_s = Default::default();
                        if dispatch_backend_event_sync(
                            event,
                            &mut dummy_l,
                            &mut q.0,
                            &mut dummy_r,
                            &mut dummy_s,
                        ) == DispatchTarget::Queue
                        {
                            cx.notify();
                        }
                    });
                }
                BackendEvent::RunnerProgress { .. } | BackendEvent::RunnersSynced(_) => {
                    runners.update(cx, |r, cx| {
                        let mut dummy_l = Default::default();
                        let mut dummy_q = Default::default();
                        let mut dummy_s = Default::default();
                        if dispatch_backend_event_sync(
                            event,
                            &mut dummy_l,
                            &mut dummy_q,
                            &mut r.0,
                            &mut dummy_s,
                        ) == DispatchTarget::Runners
                        {
                            cx.notify();
                        }
                    });
                }
                BackendEvent::SessionChanged { .. }
                | BackendEvent::Toast { .. }
                | BackendEvent::GlobalSettingsUpdated(_)
                | BackendEvent::SteamRuntimesUpdated(_)
                | BackendEvent::PrefixesUpdated(_)
                | BackendEvent::PresetsSynced(_) => {
                    session.update(cx, |s, cx| {
                        let mut dummy_l = Default::default();
                        let mut dummy_q = Default::default();
                        let mut dummy_r = Default::default();
                        if dispatch_backend_event_sync(
                            event,
                            &mut dummy_l,
                            &mut dummy_q,
                            &mut dummy_r,
                            &mut s.0,
                        ) == DispatchTarget::Session
                        {
                            cx.notify();
                        }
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
