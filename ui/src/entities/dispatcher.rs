//! Asynchronous backend event subscription dispatcher for GPUI entities.

use async_channel::Receiver;
use gpui::{App, Entity, Task};
pub use dolphin_app_state::{DispatchTarget, dispatch_backend_event_sync};
use dolphin_domain::BackendEvent;

use crate::entities::{LibraryEntity, QueueUiEntity, SessionEntity};

/// Spawns a background task consuming events from the backend channel and forwarding
/// updates strictly to affected GPUI entities via [`dispatch_backend_event_sync`].
pub fn spawn_event_dispatcher(
    receiver: Receiver<BackendEvent>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    session: Entity<SessionEntity>,
    cx: &App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(event) = receiver.recv().await {
            match event {
                BackendEvent::LibrarySynced(_)
                | BackendEvent::CatalogSynced(_)
                | BackendEvent::InstallSelected(_)
                | BackendEvent::InstallDetailsUpdated(_)
                | BackendEvent::InstallSettingsUpdated { .. }
                | BackendEvent::MediaCacheUpdated { .. }
                | BackendEvent::GamePatchDateUpdated { .. } => {
                    library.update(cx, |lib, cx| {
                        let mut dummy_q = Default::default();
                        let mut dummy_s = Default::default();
                        if dispatch_backend_event_sync(
                            event,
                            &mut lib.0,
                            &mut dummy_q,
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
                        let mut dummy_s = Default::default();
                        if dispatch_backend_event_sync(
                            event,
                            &mut dummy_l,
                            &mut q.0,
                            &mut dummy_s,
                        ) == DispatchTarget::Queue
                        {
                            cx.notify();
                        }
                    });
                }
                BackendEvent::SessionChanged { .. }
                | BackendEvent::InstallSessionsChanged(_)
                | BackendEvent::Toast { .. }
                | BackendEvent::NativeProtonUpdated(_)
                | BackendEvent::DolphinHudUpdated(_)
                | BackendEvent::AppUpdateUpdated(_)
                | BackendEvent::RestartForUpdateRequested
                | BackendEvent::GlobalSettingsUpdated(_)
                | BackendEvent::PrefixesUpdated(_)
                | BackendEvent::XxmiUpdated(_)
                | BackendEvent::LocalRuntimeUpdated(_) => {
                    session.update(cx, |s, cx| {
                        let mut dummy_l = Default::default();
                        let mut dummy_q = Default::default();
                        if dispatch_backend_event_sync(
                            event,
                            &mut dummy_l,
                            &mut dummy_q,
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
