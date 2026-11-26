mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, QuitMode, Render, Styled, Window,
    WindowBounds, WindowOptions, bounds, div, point, px, size,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{
    BackendEvent, JobProgressSample, QueueJob, QueueSnapshot, TelemetrySample,
};
use hyperx_components::{DesignTokens, RootPalette};
use hyperx_ui::assets::HyperxAssetSource;
use hyperx_ui::dynamic_island::panels::{IslandDownloadsPanel, IslandSettingsPanel};
use hyperx_ui::entities::{LibraryEntity, QueueUiEntity, SessionEntity};

struct PanelHarness<V: Render + 'static> {
    panel: Entity<V>,
}

impl<V: Render + 'static> Render for PanelHarness<V> {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(620.))
            .h(px(460.))
            .flex()
            .flex_col()
            .child(self.panel.clone())
    }
}

fn draw_window(window: gpui::AnyWindowHandle, cx: &mut gpui::App) {
    let arena = cx
        .update_window(window, |_, win, app| win.draw(app))
        .expect("headless draw succeeds");
    arena.clear(cx);
}

#[test]
fn downloads_panel_renders_chart_and_dispatches_remove_completed_and_reorder() {
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let backend: Arc<dyn LauncherBackend> =
                    Arc::new(common::StubBackend::new());
                let events_rx = backend.subscribe_events();
                let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");
                let first_install_id = snapshot.installs[0].id.clone();

                let (panel, queue, session, window) = cx.update(|cx| {
                    let queue = cx.new(|_| {
                        let mut q = QueueUiEntity::default();
                        q.update_snapshot(QueueSnapshot {
                            running: Some(QueueJob {
                                id: "job-running".into(),
                                install_id: first_install_id.clone(),
                                title: "Genshin Impact".into(),
                                progress: 0.45,
                                bytes_downloaded: 450,
                                total_bytes: 1000,
                                speed_bps: 1024 * 1024,
                            }),
                            active_jobs: Vec::new(),
                            queued: vec![
                                QueueJob {
                                    id: "job-q1".into(),
                                    install_id: first_install_id.clone(),
                                    title: "Queued One".into(),
                                    progress: 0.0,
                                    bytes_downloaded: 0,
                                    total_bytes: 500,
                                    speed_bps: 0,
                                },
                                QueueJob {
                                    id: "job-q2".into(),
                                    install_id: first_install_id.clone(),
                                    title: "Queued Two".into(),
                                    progress: 0.0,
                                    bytes_downloaded: 0,
                                    total_bytes: 500,
                                    speed_bps: 0,
                                },
                            ],
                            paused_jobs: vec![QueueJob {
                                id: "job-paused".into(),
                                install_id: first_install_id.clone(),
                                title: "Paused Job".into(),
                                progress: 0.25,
                                bytes_downloaded: 250,
                                total_bytes: 1000,
                                speed_bps: 0,
                            }],
                            pausing_installs: Vec::new(),
                            completed: vec![QueueJob {
                                id: "job-done".into(),
                                install_id: first_install_id.clone(),
                                title: "Completed Game".into(),
                                progress: 1.0,
                                bytes_downloaded: 1000,
                                total_bytes: 1000,
                                speed_bps: 0,
                            }],
                        });
                        q.push_telemetry(TelemetrySample {
                            net_bps: 2_048_000,
                            disk_bps: 1_024_000,
                        });
                        q.record_progress(JobProgressSample {
                            job_id: "job-running".into(),
                            progress: 0.6,
                            bytes_downloaded: 600,
                            total_bytes: 1000,
                            speed_bps: 3_072_000,
                            net_bps: 3_072_000,
                            disk_bps: 3_072_000,
                        });
                        q
                    });
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.apply_bootstrap(&snapshot);
                        lib
                    });
                    let session = cx.new(|_| SessionEntity::default());
                    let backend_w = Arc::clone(&backend);
                    let queue_w = queue.clone();
                    let library_w = library.clone();
                    let session_w = session.clone();
                    let panel = cx.new(|cx| {
                        IslandDownloadsPanel::new(backend_w, queue_w, library_w, session_w, cx)
                    });
                    let panel_w = panel.clone();
                    let win = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(640.), px(520.)),
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| cx.new(|_| PanelHarness { panel: panel_w }),
                        )
                        .expect("headless downloads panel window opens")
                        .into();
                    (panel, queue, session, win)
                });

                let hits = Rc::new(Cell::new(0usize));
                cx.update(|cx| {
                    let h = hits.clone();
                    cx.observe(&panel, move |_, _| h.set(h.get() + 1)).detach();
                    draw_window(window, cx);
                });

                while events_rx.try_recv().is_ok() {}
                cx.update(|cx| {
                    panel.update(cx, |p, cx| p.remove_completed_job("job-done".to_string(), cx));
                });
                cx.background_executor().timer(Duration::from_millis(25)).await;

                cx.update(|cx| {
                    let details: Vec<String> = session
                        .read(cx)
                        .notification_history()
                        .iter()
                        .filter_map(|t| t.detail_log.clone())
                        .collect();
                    assert!(
                        details.iter().any(|d| d.contains("Completed job 'job-done' not found")),
                        "Expected RemoveCompleted dispatch, got {details:?}"
                    );
                    panel.update(cx, |p, cx| p.send_queue_command(hyperx_domain::QueueCommand::ClearCompleted, cx));
                });
                cx.background_executor().timer(Duration::from_millis(25)).await;

                let mut saw_queue_snapshot = false;
                while let Ok(evt) = events_rx.try_recv() {
                    if let BackendEvent::QueueUpdated(_) = evt {
                        saw_queue_snapshot = true;
                    }
                }
                assert!(saw_queue_snapshot, "ClearCompleted should emit QueueUpdated");

                let before_tokens = hits.get();
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default().with_accent(RootPalette::GREEN_500));
                });
                cx.background_executor().timer(Duration::from_millis(10)).await;
                assert!(hits.get() > before_tokens, "IslandDownloadsPanel must observe DesignTokens");

                let _ = queue;
                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
}

#[test]
fn settings_panel_validates_downloads_and_saves_lifecycle() {
    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let backend: Arc<dyn LauncherBackend> =
                    Arc::new(common::StubBackend::new());
                let _snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

                let (panel, window) = cx.update(|cx| {
                    let session = cx.new(|_| SessionEntity::default());
                    let backend_w = Arc::clone(&backend);
                    let panel = cx.new(|cx| IslandSettingsPanel::new(backend_w, session, cx));
                    let panel_w = panel.clone();
                    let win = cx
                        .open_window(
                            WindowOptions::default(),
                            move |_, cx| cx.new(|_| PanelHarness { panel: panel_w }),
                        )
                        .expect("headless settings panel opens")
                        .into();
                    (panel, win)
                });

                cx.update(|cx| {
                    draw_window(window, cx);

                    let concurrent = panel.read(cx).concurrent_downloads_input().clone();
                    concurrent.update(cx, |ti, cx| ti.set_text("99", cx));
                    panel.update(cx, |p, cx| p.save_download_settings(cx));
                    assert!(
                        panel.read(cx).downloads_error().is_some(),
                        "Out-of-range concurrent downloads must set inline validation error"
                    );

                    concurrent.update(cx, |ti, cx| ti.set_text("4", cx));
                    panel.update(cx, |p, cx| p.save_download_settings(cx));
                    assert!(
                        panel.read(cx).downloads_error().is_none(),
                        "Valid settings must clear inline validation error"
                    );

                    assert_eq!(
                        panel.read(cx).after_launch(),
                        hyperx_domain::AfterLaunchAction::SystemTray
                    );
                    panel.update(cx, |p, cx| {
                        p.set_after_launch(hyperx_domain::AfterLaunchAction::ExitLauncher, cx);
                    });
                    assert_eq!(
                        panel.read(cx).after_launch(),
                        hyperx_domain::AfterLaunchAction::ExitLauncher
                    );

                    panel.update(cx, |p, cx| p.set_use_shared_prefix(true, cx));
                    assert!(panel.read(cx).use_shared_prefix_toggle().read(cx).checked);
                    panel.update(cx, |p, cx| p.set_use_shared_prefix(false, cx));
                    assert!(!panel.read(cx).use_shared_prefix_toggle().read(cx).checked);

                    assert!(
                        panel.read(cx).popup_notifications_enabled(cx),
                        "Popup notifications must default to enabled"
                    );
                    panel.update(cx, |p, cx| p.set_popup_notifications_enabled(false, cx));
                    assert!(!panel.read(cx).popup_notifications_enabled(cx));
                    panel.update(cx, |p, cx| p.set_popup_notifications_enabled(true, cx));
                    assert!(panel.read(cx).popup_notifications_enabled(cx));
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
}

#[test]
fn settings_panel_proton_card_actions_guards_and_island_badge() {
    use std::sync::atomic::Ordering;
    use hyperx_domain::{
        NativeProtonStatus, ProtonHealth, ProtonOperationState, RunningState,
    };
    use hyperx_ui::dynamic_island::{IslandHubDeps, IslandMenuTab, NotificationIsland};
    use hyperx_ui::entities::UserProfileStore;

    let completed = Rc::new(Cell::new(false));
    let completed_ref = Rc::clone(&completed);

    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let stub = Arc::new(common::StubBackend::new());
                let backend: Arc<dyn LauncherBackend> = stub.clone();
                let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");

                let (panel, session, island, window) = cx.update(|cx| {
                    let queue = cx.new(|_| QueueUiEntity::default());
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.apply_bootstrap(&snapshot);
                        lib
                    });
                    let session = cx.new(|_| SessionEntity::default());
                    let backend_w = Arc::clone(&backend);
                    let session_w = session.clone();
                    let panel = cx.new(|cx| IslandSettingsPanel::new(backend_w, session_w, cx));
                    let island = cx.new(|cx| {
                        NotificationIsland::new(
                            session.clone(),
                            UserProfileStore::new(
                                std::env::temp_dir().join("hyperx_island_panel_test"),
                            ),
                            cx,
                        )
                        .with_hub_deps(
                            IslandHubDeps {
                                backend: Arc::clone(&backend),
                                library,
                                queue,
                            },
                            cx,
                        )
                    });
                    let panel_w = panel.clone();
                    let win = cx
                        .open_window(
                            WindowOptions::default(),
                            move |_, cx| cx.new(|_| PanelHarness { panel: panel_w }),
                        )
                        .expect("headless settings panel opens")
                        .into();
                    (panel, session, island, win)
                });

                // 1. Render all HyperX-Proton card states cleanly
                let states = [
                    NativeProtonStatus {
                        installed: false,
                        health: ProtonHealth::NotInstalled,
                        ..Default::default()
                    },
                    NativeProtonStatus {
                        installed: true,
                        version: Some("hyperx-proton-11.0-1".into()),
                        latest_version: Some("hyperx-proton-11.0-2".into()),
                        update_available: true,
                        path: Some("/home/user/.local/share/hyperx-launcher/runners/HyperX-Proton/current".into()),
                        health: ProtonHealth::Healthy,
                        ..Default::default()
                    },
                    NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Healthy,
                        operation: ProtonOperationState::Downloading {
                            bytes_downloaded: 50 * 1024 * 1024,
                            total_bytes: 100 * 1024 * 1024,
                            speed_bps: 5 * 1024 * 1024,
                        },
                        ..Default::default()
                    },
                    NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Healthy,
                        operation: ProtonOperationState::Verifying,
                        ..Default::default()
                    },
                    NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Healthy,
                        operation: ProtonOperationState::Extracting,
                        ..Default::default()
                    },
                    NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Corrupted,
                        issue_detail: Some("File hilang: d3d12core.dll".into()),
                        ..Default::default()
                    },
                    NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Healthy,
                        operation: ProtonOperationState::Failed("Verifikasi SHA256 gagal".into()),
                        ..Default::default()
                    },
                ];

                for st in states {
                    cx.update(|cx| {
                        session.update(cx, |s, cx| {
                            s.native_proton = st;
                            cx.notify();
                        });
                        draw_window(window, cx);
                    });
                }

                // 2. Verify disabled guards
                assert!(!IslandSettingsPanel::proton_actions_disabled(
                    &NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Healthy,
                        ..Default::default()
                    },
                    RunningState::Idle
                ));
                assert!(IslandSettingsPanel::proton_actions_disabled(
                    &NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Healthy,
                        ..Default::default()
                    },
                    RunningState::Running
                ));
                assert!(IslandSettingsPanel::proton_actions_disabled(
                    &NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Healthy,
                        operation: ProtonOperationState::Verifying,
                        ..Default::default()
                    },
                    RunningState::Idle
                ));
                assert!(IslandSettingsPanel::proton_actions_disabled(
                    &NativeProtonStatus {
                        installed: true,
                        path: Some("/custom/proton".into()),
                        externally_managed: true,
                        health: ProtonHealth::Healthy,
                        ..Default::default()
                    },
                    RunningState::Idle
                ));
                // /usr/share/hyperx-proton allows local Install/Update takeover
                assert!(!IslandSettingsPanel::proton_actions_disabled(
                    &NativeProtonStatus {
                        installed: true,
                        path: Some("/usr/share/hyperx-proton".into()),
                        externally_managed: true,
                        health: ProtonHealth::Healthy,
                        ..Default::default()
                    },
                    RunningState::Idle
                ));

                // 3. Verify Dynamic Island Settings tab attention badge helper + menu render
                assert!(!NotificationIsland::settings_tab_needs_attention(
                    &NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Healthy,
                        ..Default::default()
                    }
                ));
                assert!(!NotificationIsland::settings_tab_needs_attention(
                    &NativeProtonStatus {
                        installed: true,
                        update_available: true,
                        health: ProtonHealth::Healthy,
                        ..Default::default()
                    }
                ));
                assert!(NotificationIsland::settings_tab_needs_attention(
                    &NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Corrupted,
                        ..Default::default()
                    }
                ));
                assert!(NotificationIsland::settings_tab_needs_attention(
                    &NativeProtonStatus {
                        installed: true,
                        health: ProtonHealth::Healthy,
                        operation: ProtonOperationState::Failed("err".into()),
                        ..Default::default()
                    }
                ));

                cx.update(|cx| {
                    island.update(cx, |isl, cx| isl.open_menu(Some(IslandMenuTab::Downloads), cx));
                });

                // 4. Verify async action handlers dispatch to backend and update SessionEntity
                cx.update(|cx| {
                    panel.update(cx, |p, cx| p.check_proton_update(cx));
                });
                cx.background_executor().timer(Duration::from_millis(25)).await;
                assert_eq!(stub.proton_checks.load(Ordering::SeqCst), 1);
                cx.update(|cx| {
                    assert!(session.read(cx).native_proton.update_available);
                });

                cx.update(|cx| {
                    panel.update(cx, |p, cx| p.install_or_update_proton(cx));
                });
                cx.background_executor().timer(Duration::from_millis(25)).await;
                assert_eq!(stub.proton_updates.load(Ordering::SeqCst), 1);
                cx.update(|cx| {
                    assert!(!session.read(cx).native_proton.update_available);
                    assert_eq!(
                        session.read(cx).native_proton.version.as_deref(),
                        Some("hyperx-proton-11.0-next")
                    );
                });

                cx.update(|cx| {
                    panel.update(cx, |p, cx| p.repair_proton(cx));
                });
                cx.background_executor().timer(Duration::from_millis(25)).await;
                assert_eq!(stub.proton_repairs.load(Ordering::SeqCst), 1);

                // 5. Verify error notification on backend failure
                *stub.proton_error.lock().unwrap() = Some("network down".into());
                cx.update(|cx| {
                    panel.update(cx, |p, cx| p.repair_proton(cx));
                });
                cx.background_executor().timer(Duration::from_millis(25)).await;
                cx.update(|cx| {
                    let has_err_notif = session
                        .read(cx)
                        .notification_history()
                        .iter()
                        .any(|n| n.is_error && n.message.contains("HyperX-Proton"));
                    assert!(has_err_notif, "Expected error notification on repair failure");
                });

                completed_inner.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(completed.get());
}
