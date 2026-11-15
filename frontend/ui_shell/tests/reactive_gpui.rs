//! Headless GPUI reactive integration tests covering focus handoff,
//! store notifications, toggle observations, global DesignTokens reactivity,
//! and settings save/discard behavior using `gpui_platform::headless()`.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, ElementId, Focusable, InteractiveElement,
    IntoElement, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement,
    Pixels, PlatformInput, QuitMode, Render, StatefulInteractiveElement, Styled, Window,
    WindowBounds, WindowOptions, bounds, div, point, px, size, uniform_list,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_backend_mock::MockBackend;
use hyperx_domain::{
    ActivePopup, BackendEvent, DialogRequest, GameSettingTab, JobProgressSample, MockScenarioPreset,
    QueueJob, QueueSnapshot,
};
use hyperx_ui_kit::modal::{ModalBackdrop, PopupFrame};
use hyperx_ui_kit::select_dropdown::SelectDropdown;
use hyperx_ui_kit::tokens::{DesignTokens, RootPalette, ThemeExt};
use hyperx_ui_kit::tooltip::TooltipWrapper;
use hyperx_ui_shell::assets::{BackgroundCache, HyperxAssetSource};
use hyperx_ui_shell::state::runners::{runner_family_directory, runner_version_directory};
use hyperx_ui_shell::views::IslandMenuTab;
use hyperx_ui_shell::popups::add_repo::AddRepoModal;
use hyperx_ui_shell::state::library::LibraryEntity;
use hyperx_ui_shell::state::navigation::NavigationEntity;
use hyperx_ui_shell::state::queue::QueueUiEntity;
use hyperx_ui_shell::state::runners::RunnersEntity;
use hyperx_ui_shell::state::session::SessionEntity;
use hyperx_ui_shell::views::{inner_corner_radius, render_game_icon, root_shell::RootShell};

fn draw_window(window: AnyWindowHandle, cx: &mut App) {
    let arena = cx
        .update_window(window, |_, win, app| win.draw(app))
        .expect("headless window draw succeeds");
    arena.clear(cx);
}

struct AddRepoHarness {
    modal: gpui::Entity<AddRepoModal>,
}

impl Render for AddRepoHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.modal.clone())
    }
}

struct CenteredModalHarness {
    body_height: Pixels,
    root_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    body_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    footer_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Render for CenteredModalHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let root_bounds = Rc::clone(&self.root_bounds);
        let body_bounds = Rc::clone(&self.body_bounds);
        let footer_bounds = Rc::clone(&self.footer_bounds);
        let body_height = self.body_height;

        div().size_full().relative().child(
            div()
                .id("harness_modal_root")
                .absolute()
                .inset_0()
                .size_full()
                .on_prepaint(move |info, _, _| root_bounds.set(Some(info.bounds)))
                .child(ModalBackdrop::new(
                    PopupFrame::new(
                        "Settings Check",
                        div()
                            .id("harness_body_marker")
                            .h(body_height)
                            .on_prepaint(move |info, _, _| body_bounds.set(Some(info.bounds)))
                            .child("Body"),
                    )
                    .footer(
                        div()
                            .id("harness_footer_marker")
                            .h(px(32.))
                            .on_prepaint(move |info, _, _| {
                                footer_bounds.set(Some(info.bounds))
                            })
                            .child("Footer"),
                    ),
                )),
        )
    }
}

struct TooltipHarness {
    tooltip: gpui::Entity<TooltipWrapper>,
}

impl Render for TooltipHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("h_pane")
            .size_full()
            .p(px(20.))
            .child(div().size(px(44.)).child(self.tooltip.clone()))
    }
}

struct UniformListRowHarness {
    pane_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    row0_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    row1_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Render for UniformListRowHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let pane_bounds = Rc::clone(&self.pane_bounds);
        let row0_bounds = Rc::clone(&self.row0_bounds);
        let row1_bounds = Rc::clone(&self.row1_bounds);

        div()
            .id("h_pane")
            .size_full()
            .flex()
            .flex_col()
            .p(t.scale.space_xl())
            .on_prepaint(move |info, _, _| pane_bounds.set(Some(info.bounds)))
            .child(
                uniform_list("harness_uniform_rows", 2, move |range, _window, cx| {
                    let t = *cx.tokens();
                    let row0_b = Rc::clone(&row0_bounds);
                    let row1_b = Rc::clone(&row1_bounds);
                    range
                        .map(|i| {
                            let b_slot = if i == 0 {
                                Rc::clone(&row0_b)
                            } else {
                                Rc::clone(&row1_b)
                            };
                            let label = if i == 0 {
                                "Proton-GE-9-20 (longer label)"
                            } else {
                                "Wine-8"
                            };
                            div()
                                .w_full()
                                .pb(t.scale.space_sm())
                                .child(
                                    div()
                                        .id(ElementId::NamedInteger("h_row".into(), i as u64))
                                        .w_full()
                                        .px(t.scale.space_md())
                                        .py(t.scale.space_sm())
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .on_prepaint(move |info, _, _| b_slot.set(Some(info.bounds)))
                                        .child(label)
                                        .child(div().h(t.scale.control_height_md()).child("Action")),
                                )
                        })
                        .collect()
                })
                .w_full()
                .flex_1(),
            )
    }
}

#[test]
fn headless_gpui_reactivity_focus_and_theme_suite() {
    gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.set_global(DesignTokens::default());

            let backend_concrete = Arc::new(MockBackend::new(MockScenarioPreset::PopulatedIdle));
            let backend: Arc<dyn LauncherBackend> = backend_concrete;
            let events_rx = backend.subscribe_events();

            cx.spawn(async move |cx| {
                let snapshot = backend
                    .bootstrap()
                    .await
                    .expect("mock backend bootstraps cleanly");
                let first_install_id = snapshot.installs[0].id.clone();
                let alt_install_id = snapshot
                    .installs
                    .get(1)
                    .map(|c| c.id.clone())
                    .unwrap_or_else(|| first_install_id.clone());

                let (
                    navigation,
                    library,
                    queue,
                    runners,
                    session,
                    root_window,
                    root_entity,
                    sidebar,
                    drawer,
                    settings_panel,
                    downloads_panel,
                    runners_panel,
                    dialog_overlay,
                    dl_modal,
                    gs_modal,
                    add_repo_modal,
                    sidebar_hits,
                    drawer_hits,
                    root_hits,
                    settings_panel_hits,
                    downloads_panel_hits,
                    runners_panel_hits,
                    dialog_hits,
                    dl_modal_hits,
                    gs_modal_hits,
                ) = cx.update(|cx| {
                    let navigation = cx.new(|_| NavigationEntity::default());
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.apply_bootstrap(&snapshot);
                        lib
                    });
                    let queue = cx.new(|_| QueueUiEntity::default());
                    let runners = cx.new(|_| RunnersEntity::default());
                    let session = cx.new(|_| SessionEntity::default());
                    let bg_cache = Arc::new(Mutex::new(BackgroundCache::new(4)));

                    let nav_w = navigation.clone();
                    let lib_w = library.clone();
                    let queue_w = queue.clone();
                    let runners_w = runners.clone();
                    let sess_w = session.clone();
                    let backend_w = Arc::clone(&backend);
                    let bg_cache_w = Arc::clone(&bg_cache);

                    let root_window = cx
                        .open_window(WindowOptions::default(), move |_window, cx| {
                            cx.new(|cx| {
                                RootShell::new(
                                    backend_w,
                                    nav_w,
                                    lib_w,
                                    queue_w,
                                    runners_w,
                                    sess_w,
                                    bg_cache_w,
                                    cx,
                                )
                            })
                        })
                        .expect("headless RootShell window opens");

                    let root_entity = root_window.entity(cx).expect("root entity exists");

                    let sidebar_hits = Rc::new(Cell::new(0usize));
                    let drawer_hits = Rc::new(Cell::new(0usize));
                    let root_hits = Rc::new(Cell::new(0usize));
                    let settings_panel_hits = Rc::new(Cell::new(0usize));
                    let downloads_panel_hits = Rc::new(Cell::new(0usize));
                    let runners_panel_hits = Rc::new(Cell::new(0usize));
                    let dialog_hits = Rc::new(Cell::new(0usize));
                    let dl_modal_hits = Rc::new(Cell::new(0usize));
                    let gs_modal_hits = Rc::new(Cell::new(0usize));

                    let root_read = root_entity.read(cx);
                    let sidebar = root_read.sidebar().clone();
                    let drawer = root_read.manifests_drawer().clone();
                    let island_read = root_read.notification_island().read(cx);
                    let settings_panel = island_read.settings_panel().expect("settings panel").clone();
                    let downloads_panel = island_read.downloads_panel().expect("downloads panel").clone();
                    let runners_panel = island_read.runners_panel().expect("runners panel").clone();
                    let dialog_overlay = root_read.dialog_overlay().clone();
                    let dl_modal = root_read.download_game_modal().clone();
                    let gs_modal = root_read.game_settings_modal().clone();
                    let add_repo_modal = root_read.add_repo_modal().clone();

                    {
                        let h = sidebar_hits.clone();
                        cx.observe(&sidebar, move |_, _| h.set(h.get() + 1)).detach();
                    }
                    {
                        let h = drawer_hits.clone();
                        cx.observe(&drawer, move |_, _| h.set(h.get() + 1)).detach();
                    }
                    {
                        let h = root_hits.clone();
                        cx.observe(&root_entity, move |_, _| h.set(h.get() + 1))
                            .detach();
                    }
                    {
                        let h = settings_panel_hits.clone();
                        cx.observe(&settings_panel, move |_, _| h.set(h.get() + 1))
                            .detach();
                    }
                    {
                        let h = downloads_panel_hits.clone();
                        cx.observe(&downloads_panel, move |_, _| h.set(h.get() + 1))
                            .detach();
                    }
                    {
                        let h = runners_panel_hits.clone();
                        cx.observe(&runners_panel, move |_, _| h.set(h.get() + 1))
                            .detach();
                    }
                    {
                        let h = dialog_hits.clone();
                        cx.observe(&dialog_overlay, move |_, _| h.set(h.get() + 1))
                            .detach();
                    }
                    {
                        let h = dl_modal_hits.clone();
                        cx.observe(&dl_modal, move |_, _| h.set(h.get() + 1))
                            .detach();
                    }
                    {
                        let h = gs_modal_hits.clone();
                        cx.observe(&gs_modal, move |_, _| h.set(h.get() + 1))
                            .detach();
                    }

                    (
                        navigation,
                        library,
                        queue,
                        runners,
                        session,
                        root_window,
                        root_entity,
                        sidebar,
                        drawer,
                        settings_panel,
                        downloads_panel,
                        runners_panel,
                        dialog_overlay,
                        dl_modal,
                        gs_modal,
                        add_repo_modal,
                        sidebar_hits,
                        drawer_hits,
                        root_hits,
                        settings_panel_hits,
                        downloads_panel_hits,
                        runners_panel_hits,
                        dialog_hits,
                        dl_modal_hits,
                        gs_modal_hits,
                    )
                });

                let _keep_alive = (
                    &sidebar,
                    &drawer,
                    &settings_panel,
                    &downloads_panel,
                    &runners_panel,
                );
                let any_root: AnyWindowHandle = root_window.into();

                // Initial draw
                cx.update(|cx| {
                    draw_window(any_root, cx);
                });

                // 1. Critical #1 & #2: Navigation/Library notifications reach Sidebar & Drawer
                let s0 = sidebar_hits.get();
                let d0 = drawer_hits.get();
                let r0 = root_hits.get();
                cx.update(|cx| {
                    NavigationEntity::update_and_notify(&navigation, cx, |state| {
                        state.toggle_manifests_drawer();
                    });
                });
                cx.background_executor().timer(Duration::from_millis(10)).await;
                assert!(sidebar_hits.get() > s0, "Sidebar must observe NavigationEntity");
                assert!(
                    root_hits.get() > r0,
                    "RootShell must receive notify from NavigationEntity::update_and_notify"
                );

                let s1 = sidebar_hits.get();
                cx.update(|cx| {
                    library.update(cx, |state, cx| {
                        state.select_install(alt_install_id.clone());
                        cx.notify();
                    });
                });
                cx.background_executor().timer(Duration::from_millis(10)).await;
                assert!(
                    sidebar_hits.get() > s1,
                    "Sidebar must observe LibraryEntity"
                );
                assert!(
                    drawer_hits.get() > d0,
                    "ManifestsDrawer must observe LibraryEntity & NavigationEntity"
                );

                cx.update(|cx| {
                    NavigationEntity::update_and_notify(&navigation, cx, |state| {
                        state.toggle_manifests_drawer();
                    });
                    draw_window(any_root, cx);
                });

                // 2. Important #1: DownloadGameModal & GameSettingsModal observe child ToggleSwitch entities
                let dl0 = dl_modal_hits.get();
                cx.update(|cx| {
                    let toggle = dl_modal.read(cx).existing_install_toggle().clone();
                    cx.update_window(any_root, |_, win, app| {
                        toggle.update(app, |sw, cx| sw.toggle(win, cx));
                    })
                    .unwrap();
                });
                cx.background_executor().timer(Duration::from_millis(10)).await;
                assert!(
                    dl_modal_hits.get() > dl0,
                    "DownloadGameModal must observe existing_install_toggle"
                );

                let gs0 = gs_modal_hits.get();
                cx.update(|cx| {
                    let toggle = gs_modal.read(cx).ack_toggle().clone();
                    cx.update_window(any_root, |_, win, app| {
                        toggle.update(app, |sw, cx| sw.toggle(win, cx));
                    })
                    .unwrap();
                });
                cx.background_executor().timer(Duration::from_millis(10)).await;
                assert!(
                    gs_modal_hits.get() > gs0,
                    "GameSettingsModal must observe ack_toggle"
                );

                // 3. Important #2: RootShell hands focus into AddRepoModal on open, Tab advances to branch_input, close returns focus to RootShell
                cx.update(|cx| {
                    NavigationEntity::update_and_notify(&navigation, cx, |state| {
                        state.open_popup(ActivePopup::AddRepo);
                    });
                    draw_window(any_root, cx);
                    draw_window(any_root, cx);
                });
                cx.update(|cx| {
                    cx.update_window(any_root, |_, win, app| {
                        let url_focus = add_repo_modal.read(app).url_input_focus(app);
                        assert!(
                            url_focus.is_focused(win),
                            "RootShell must call focus_initial moving focus to url_input on AddRepo open"
                        );
                    })
                    .unwrap();
                });

                cx.update(|cx| {
                    cx.update_window(any_root, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse("tab").unwrap(), app);
                    })
                    .unwrap();
                    draw_window(any_root, cx);
                    cx.update_window(any_root, |_, win, app| {
                        let branch_focus = add_repo_modal.read(app).branch_input_focus(app);
                        assert!(
                            branch_focus.is_focused(win),
                            "Tab from url_input must advance focus cleanly to branch_input"
                        );
                    })
                    .unwrap();
                });

                // Close back to None -> RootShell focus restores
                cx.update(|cx| {
                    NavigationEntity::update_and_notify(&navigation, cx, |state| {
                        state.close_popup();
                    });
                    draw_window(any_root, cx);
                });
                cx.update(|cx| {
                    cx.update_window(any_root, |_, win, app| {
                        assert!(
                            root_entity.read(app).focus_handle(app).is_focused(win),
                            "Closing modal must return focus to RootShell"
                        );
                    })
                    .unwrap();
                });

                // 4. Important #2: Standalone unfocused AddRepoModal Tab enters url_input at index 0 (never skips!)
                cx.update(|cx| {
                    let harness_win = cx
                        .open_window(WindowOptions::default(), |_w, cx| {
                            let nav_c = navigation.clone();
                            let sess_c = session.clone();
                            let lib_c = library.clone();
                            let be_c = Arc::clone(&backend);
                            let modal = cx.new(|cx| AddRepoModal::new(be_c, nav_c, sess_c, lib_c, cx));
                            cx.new(|_| AddRepoHarness { modal })
                        })
                        .expect("standalone AddRepo harness window opens");
                    let any_h: AnyWindowHandle = harness_win.into();
                    draw_window(any_h, cx);
                    let harness_entity = harness_win.entity(cx).unwrap();
                    let modal = harness_entity.read(cx).modal.clone();
                    assert_eq!(modal.read(cx).focused_control_idx(), None);

                    cx.update_window(any_h, |_, win, app| {
                        modal.update(app, |m, cx| m.cycle_focus(false, win, cx));
                        assert_eq!(modal.read(app).focused_control_idx(), Some(0));
                        assert!(
                            modal.read(app).url_input_focus(app).is_focused(win),
                            "First Tab on unfocused AddRepoModal must focus url_input (idx 0)"
                        );
                    })
                    .unwrap();
                    cx.update_window(any_h, |_, win, _| win.remove_window())
                        .unwrap();
                });

                // 5. Important #2: DialogOverlay destructive focus -> Cancel, and Enter never silently confirms when unfocused
                cx.update(|cx| {
                    NavigationEntity::update_and_notify(&navigation, cx, |state| {
                        state.push_dialog(DialogRequest::destructive(
                            "Confirm Delete",
                            "This removes files.",
                        ));
                    });
                    draw_window(any_root, cx);
                    draw_window(any_root, cx);
                });
                cx.update(|cx| {
                    cx.update_window(any_root, |_, win, app| {
                        assert!(
                            dialog_overlay
                                .read(app)
                                .cancel_button_focus()
                                .is_focused(win),
                            "Destructive DialogOverlay must default focus to Cancel button"
                        );
                        // Unfocus Cancel onto backdrop root & press Enter -> must NOT confirm!
                        dialog_overlay.read(app).focus_handle(app).focus(win, app);
                        win.dispatch_keystroke(Keystroke::parse("enter").unwrap(), app);
                    })
                    .unwrap();
                    assert_eq!(
                        navigation.read(cx).dialog_queue.len(),
                        1,
                        "Pressing Enter while Cancel/Confirm is NOT focused must not bypass DialogOverlay"
                    );
                    cx.update_window(any_root, |_, win, app| {
                        let cancel_focus = dialog_overlay.read(app).cancel_button_focus().clone();
                        cancel_focus.focus(win, app);
                        win.dispatch_keystroke(Keystroke::parse("enter").unwrap(), app);
                    })
                    .unwrap();
                    assert_eq!(
                        navigation.read(cx).dialog_queue.len(),
                        0,
                        "Enter with Cancel focused triggers Cancel cleanly"
                    );
                    draw_window(any_root, cx);
                });

                // 6. Important #4: Global DesignTokens update notifies all views/pages/dialogs
                let r_before = root_hits.get();
                let s_before = sidebar_hits.get();
                let sp_before = settings_panel_hits.get();
                let dp_before = downloads_panel_hits.get();
                let rp_before = runners_panel_hits.get();
                let dlg_before = dialog_hits.get();
                let gs_before = gs_modal_hits.get();

                cx.update(|cx| {
                    cx.set_global(DesignTokens::default().with_accent(RootPalette::GREEN_500));
                });
                cx.background_executor().timer(Duration::from_millis(10)).await;
                assert!(root_hits.get() > r_before, "RootShell must observe DesignTokens");
                assert!(sidebar_hits.get() > s_before, "Sidebar must observe DesignTokens");
                assert!(
                    settings_panel_hits.get() > sp_before,
                    "IslandSettingsPanel must observe DesignTokens"
                );
                assert!(
                    downloads_panel_hits.get() > dp_before,
                    "IslandDownloadsPanel must observe DesignTokens"
                );
                assert!(
                    runners_panel_hits.get() > rp_before,
                    "IslandRunnersPanel must observe DesignTokens"
                );
                assert!(
                    dialog_hits.get() > dlg_before,
                    "DialogOverlay must observe DesignTokens"
                );
                assert!(
                    gs_modal_hits.get() > gs_before,
                    "GameSettingsModal must observe DesignTokens"
                );

                // 7. Important #7: GameSettingsModal::close discards unsaved edits, save_settings trims target_fps
                let orig_launch = cx.update(|cx| {
                    library
                        .read(cx)
                        .settings
                        .get(&first_install_id)
                        .map(|s| s.launch_args.clone())
                        .unwrap_or_default()
                });
                cx.update(|cx| {
                    gs_modal.update(cx, |m, cx| {
                        m.sync_for_install(&first_install_id, GameSettingTab::Launch, cx);
                    });
                    let launch_input = gs_modal.read(cx).launch_args_input().clone();
                    launch_input.update(cx, |ti, cx| ti.set_text("-unsaved-discard", cx));
                    gs_modal.update(cx, |m, cx| m.close(cx));
                });
                cx.background_executor().timer(Duration::from_millis(20)).await;
                let after_close_launch = cx.update(|cx| {
                    library
                        .read(cx)
                        .settings
                        .get(&first_install_id)
                        .map(|s| s.launch_args.clone())
                        .unwrap_or_default()
                });
                assert_eq!(
                    after_close_launch, orig_launch,
                    "GameSettingsModal::close must discard unsaved edits without persisting"
                );

                // Now set target_fps with whitespace and explicitly save_settings
                cx.update(|cx| {
                    gs_modal.update(cx, |m, cx| {
                        m.sync_for_install(&first_install_id, GameSettingTab::Fps, cx);
                    });
                    let fps_input = gs_modal.read(cx).target_fps_input().clone();
                    fps_input.update(cx, |ti, cx| ti.set_text(" 144 ", cx));
                    gs_modal.update(cx, |m, cx| m.save_settings(cx));
                });
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let saved_fps = cx.update(|cx| {
                    library
                        .read(cx)
                        .settings
                        .get(&first_install_id)
                        .map(|s| s.target_fps)
                });
                assert_eq!(
                    saved_fps,
                    Some(144),
                    "save_settings must trim target_fps before parsing u32"
                );

                // 8. SelectDropdown sanity inside GPUI app context
                cx.update(|cx| {
                    let dd = cx.new(|cx| {
                        SelectDropdown::new(
                            vec!["Proton-GE-9-20".to_string(), "Wine-GE-8-26".to_string()],
                            |v: &String| v.clone().into(),
                            cx,
                        )
                    });
                    dd.update(cx, |d, cx| {
                        d.toggle_open(cx);
                        assert!(d.open);
                        d.close(cx);
                        assert!(!d.open);
                    });
                });

                // 9. Popup modal root fills full viewport and keeps short & tall modals inside [0, 720]
                for body_height in [px(260.), px(900.)] {
                    let root_bounds = Rc::new(Cell::new(None));
                    let body_bounds = Rc::new(Cell::new(None));
                    let footer_bounds = Rc::new(Cell::new(None));
                    let modal_win: AnyWindowHandle = cx
                        .update(|cx| {
                            let rb = Rc::clone(&root_bounds);
                            let bb = Rc::clone(&body_bounds);
                            let fb = Rc::clone(&footer_bounds);
                            cx.open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(bounds(
                                        point(px(0.), px(0.)),
                                        size(px(1280.), px(720.)),
                                    ))),
                                    ..WindowOptions::default()
                                },
                                move |_, cx| {
                                    cx.new(|_| CenteredModalHarness {
                                        body_height,
                                        root_bounds: rb,
                                        body_bounds: bb,
                                        footer_bounds: fb,
                                    })
                                },
                            )
                            .expect("modal bounds test window opens")
                            .into()
                        });
                    cx.update(|cx| draw_window(modal_win, cx));

                    let r = root_bounds.get().expect("modal root bounds recorded");
                    let b = body_bounds.get().expect("modal body bounds recorded");
                    let f = footer_bounds.get().expect("modal footer bounds recorded");
                    assert_eq!(f32::from(r.size.height), 720.0, "modal root must span full window height");
                    assert!(
                        f32::from(b.top()) > 16.0,
                        "modal top clipped off-screen: body_top={:?} for height={body_height:?}",
                        b.top()
                    );
                    assert!(
                        f32::from(f.bottom()) <= 704.0,
                        "modal footer pushed past viewport bottom: footer_bottom={:?} for height={body_height:?}",
                        f.bottom()
                    );
                }

                // 10. GameSettingsModal opens inside RootShell without clipping or panicking
                cx.update(|cx| {
                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.open_popup(ActivePopup::GameSettings {
                            install_id: first_install_id.clone(),
                            initial_tab: GameSettingTab::Launch,
                        });
                    });
                    draw_window(any_root, cx);
                });

                // 11. TooltipWrapper shows after hover debounce and hides immediately on pointer exit or click
                let (tooltip_entity, tooltip_win) = cx.update(|cx| {
                    let tooltip = cx.new(|_| {
                        TooltipWrapper::new(
                            |_, _| div().size(px(44.)).child("Game"),
                            "Genshin Impact",
                        )
                    });
                    let tt = tooltip.clone();
                    let win: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(300.), px(200.)),
                                ))),
                                ..WindowOptions::default()
                            },
                            move |_, cx| cx.new(|_| TooltipHarness { tooltip: tt }),
                        )
                        .expect("tooltip test window opens")
                        .into();
                    draw_window(win, cx);
                    (tooltip, win)
                });

                assert!(!cx.update(|cx| tooltip_entity.read(cx).is_hovered()));
                assert!(!cx.update(|cx| tooltip_entity.read(cx).is_visible()));

                cx.update(|cx| {
                    cx.update_window(tooltip_win, |_, win, app| {
                        win.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: point(px(36.), px(36.)),
                                modifiers: Modifiers::default(),
                                pressed_button: None,
                            }),
                            app,
                        );
                        win.draw(app).clear(app);
                    })
                    .unwrap();
                });
                assert!(
                    cx.update(|cx| tooltip_entity.read(cx).is_hovered()),
                    "tooltip wrapper must track hover enter"
                );

                cx.background_executor()
                    .timer(Duration::from_millis(220))
                    .await;
                cx.update(|cx| draw_window(tooltip_win, cx));
                assert!(
                    cx.update(|cx| tooltip_entity.read(cx).is_visible()),
                    "tooltip bubble must appear after debounce while still hovered"
                );

                cx.update(|cx| {
                    cx.update_window(tooltip_win, |_, win, app| {
                        win.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: point(px(220.), px(160.)),
                                modifiers: Modifiers::default(),
                                pressed_button: None,
                            }),
                            app,
                        );
                        win.draw(app).clear(app);
                    })
                    .unwrap();
                });
                assert!(
                    !cx.update(|cx| tooltip_entity.read(cx).is_hovered()),
                    "tooltip wrapper must clear hover immediately when mouse moves off target"
                );
                assert!(
                    !cx.update(|cx| tooltip_entity.read(cx).is_visible()),
                    "tooltip bubble must vanish immediately when mouse moves off target"
                );

                // Hover again, wait until visible, then click to verify immediate dismissal
                cx.update(|cx| {
                    cx.update_window(tooltip_win, |_, win, app| {
                        win.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: point(px(36.), px(36.)),
                                modifiers: Modifiers::default(),
                                pressed_button: None,
                            }),
                            app,
                        );
                        win.draw(app).clear(app);
                    })
                    .unwrap();
                });
                cx.background_executor()
                    .timer(Duration::from_millis(220))
                    .await;
                cx.update(|cx| draw_window(tooltip_win, cx));
                assert!(cx.update(|cx| tooltip_entity.read(cx).is_visible()));

                cx.update(|cx| {
                    cx.update_window(tooltip_win, |_, win, app| {
                        win.dispatch_event(
                            PlatformInput::MouseDown(MouseDownEvent {
                                button: MouseButton::Left,
                                position: point(px(36.), px(36.)),
                                modifiers: Modifiers::default(),
                                click_count: 1,
                                first_mouse: false,
                            }),
                            app,
                        );
                        win.draw(app).clear(app);
                    })
                    .unwrap();
                });
                assert!(
                    !cx.update(|cx| tooltip_entity.read(cx).is_visible()),
                    "tooltip bubble must dismiss immediately on mouse click"
                );

                let dp_dl_before = downloads_panel_hits.get();
                cx.update(|cx| {
                    queue.update(cx, |q, cx| {
                        q.update_snapshot(QueueSnapshot {
                            running: Some(QueueJob {
                                id: "job-dl-1".to_string(),
                                install_id: "inst-1".to_string(),
                                title: "Downloading Genshin Impact".to_string(),
                                progress: 0.25,
                                bytes_downloaded: 250,
                                total_bytes: 1000,
                                speed_bps: 100,
                            }),
                            queued: vec![QueueJob {
                                id: "job-dl-2".to_string(),
                                install_id: "inst-2".to_string(),
                                title: "Downloading Honkai: Star Rail".to_string(),
                                progress: 0.0,
                                bytes_downloaded: 0,
                                total_bytes: 500,
                                speed_bps: 0,
                            }],
                            ..Default::default()
                        });
                        q.record_progress(JobProgressSample {
                            job_id: "job-dl-1".to_string(),
                            progress: 0.72,
                            bytes_downloaded: 720,
                            total_bytes: 1000,
                            speed_bps: 256,
                        });
                        cx.notify();
                    });
                });
                cx.update(|cx| draw_window(any_root, cx));
                assert!(
                    downloads_panel_hits.get() > dp_dl_before,
                    "IslandDownloadsPanel must observe active download queue and progress updates"
                );
                assert_eq!(
                    cx.update(|cx| queue.read(cx).live_progress_for("job-dl-1", 0.25)),
                    0.72,
                    "live_progress_for must return latest JobProgressSample progress"
                );

                // Exercise raster game icon rendering with concentric inner rounding
                let icon_win: AnyWindowHandle = cx
                    .update(|cx| {
                        cx.open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(120.), px(120.)),
                                ))),
                                ..Default::default()
                            },
                            |_win, cx| {
                                cx.new(|_| {
                                    struct GameIconPreview;
                                    impl Render for GameIconPreview {
                                        fn render(
                                            &mut self,
                                            _win: &mut Window,
                                            _cx: &mut Context<Self>,
                                        ) -> impl IntoElement {
                                            let t = DesignTokens::default();
                                            div()
                                                .size(t.scale.sidebar_item_size())
                                                .rounded(t.radius.md)
                                                .border_2()
                                                .border_color(t.colors.accent_primary)
                                                .overflow_hidden()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(render_game_icon(
                                                    Some("game_icons/genshin.png"),
                                                    t.scale.icon_lg(),
                                                    inner_corner_radius(
                                                        t.radius.md,
                                                        t.scale.border_focus(),
                                                    ),
                                                    &t,
                                                ))
                                        }
                                    }
                                    GameIconPreview
                                })
                            },
                        )
                        .expect("headless icon preview window opens")
                        .into()
                    });
                cx.update(|cx| draw_window(icon_win, cx));

                // Render IslandDownloadsPanel inside MenuExpanded(Downloads) with active/queued/paused/completed jobs + icons + history actions
                let dp_lib_before = downloads_panel_hits.get();
                let island = cx.update(|cx| root_entity.read(cx).notification_island().clone());
                cx.update(|cx| {
                    queue.update(cx, |q, cx| {
                        q.update_snapshot(QueueSnapshot {
                            running: Some(QueueJob {
                                id: "job-dl-1".to_string(),
                                install_id: first_install_id.clone(),
                                title: "Downloading Genshin Impact".to_string(),
                                progress: 0.25,
                                bytes_downloaded: 250,
                                total_bytes: 1000,
                                speed_bps: 100,
                            }),
                            queued: vec![QueueJob {
                                id: "job-dl-2".to_string(),
                                install_id: alt_install_id.clone(),
                                title: "Queued Honkai: Star Rail".to_string(),
                                progress: 0.0,
                                bytes_downloaded: 0,
                                total_bytes: 500,
                                speed_bps: 0,
                            }],
                            paused_jobs: vec![QueueJob {
                                id: "job-dl-3".to_string(),
                                install_id: first_install_id.clone(),
                                title: "Paused Job".to_string(),
                                progress: 0.4,
                                bytes_downloaded: 400,
                                total_bytes: 1000,
                                speed_bps: 0,
                            }],
                            pausing_installs: Vec::new(),
                            completed: vec![QueueJob {
                                id: "job-dl-4".to_string(),
                                install_id: alt_install_id.clone(),
                                title: "Completed Zenless Zone Zero".to_string(),
                                progress: 1.0,
                                bytes_downloaded: 1000,
                                total_bytes: 1000,
                                speed_bps: 0,
                            }],
                        });
                        q.record_progress(JobProgressSample {
                            job_id: "job-dl-1".to_string(),
                            progress: 0.72,
                            bytes_downloaded: 720,
                            total_bytes: 1000,
                            speed_bps: 256,
                        });
                        cx.notify();
                    });
                    island.update(cx, |i, cx| i.open_menu(Some(IslandMenuTab::Downloads), cx));
                    session.update(cx, |sess, cx| {
                        sess.push_toast("Completed test job", false);
                        cx.notify();
                    });
                    library.update(cx, |_, cx| {
                        cx.notify();
                    });
                });
                cx.update(|cx| draw_window(any_root, cx));
                assert!(
                    downloads_panel_hits.get() > dp_lib_before,
                    "IslandDownloadsPanel must observe QueueUiEntity and LibraryEntity"
                );

                // Render IslandRunnersPanel inside MenuExpanded(Runners) across runner groups, filtered states, and open directory actions
                cx.update(|cx| {
                    runners.update(cx, |r, cx| {
                        r.apply_bootstrap(snapshot.runners.clone());
                        cx.notify();
                    });
                    island.update(cx, |i, cx| i.select_menu_tab(IslandMenuTab::Runners, cx));
                });
                cx.update(|cx| draw_window(any_root, cx));

                // Filter to an installed runner version, draw, then test empty filter state and group switch
                cx.update(|cx| {
                    let filter_input = runners_panel.read(cx).filter_input().clone();
                    filter_input.update(cx, |ti, cx| ti.set_text("Proton-GE-9-20", cx));
                });
                cx.update(|cx| draw_window(any_root, cx));

                cx.update(|cx| {
                    let filter_input = runners_panel.read(cx).filter_input().clone();
                    filter_input.update(cx, |ti, cx| ti.set_text("no-such-runner", cx));
                });
                cx.update(|cx| draw_window(any_root, cx));

                cx.update(|cx| {
                    let filter_input = runners_panel.read(cx).filter_input().clone();
                    filter_input.update(cx, |ti, cx| ti.set_text("", cx));
                    runners_panel.update(cx, |p, cx| p.select_group(1, cx));
                });
                cx.update(|cx| draw_window(any_root, cx));

                while events_rx.try_recv().is_ok() {}
                let default_install_dir = cx.update(|cx| {
                    session
                        .read(cx)
                        .global_settings
                        .default_install_dir
                        .clone()
                });
                let expected_family_dir = runner_family_directory(&default_install_dir, "Proton-GE");
                let expected_version_dir = runner_version_directory(
                    &default_install_dir,
                    "Proton-GE",
                    "Proton-GE-9-20",
                );
                cx.update(|cx| {
                    runners_panel.update(cx, |p, cx| {
                        p.open_runner_directory(expected_family_dir.clone(), cx);
                        p.open_runner_directory(expected_version_dir.clone(), cx);
                    });
                });
                cx.background_executor().timer(Duration::from_millis(25)).await;

                let mut opened_messages = Vec::new();
                while let Ok(evt) = events_rx.try_recv() {
                    if let BackendEvent::Toast {
                        message,
                        is_error,
                        detail_log: _,
                    } = evt
                    {
                        assert!(!is_error, "open_runner_directory should not error: {message}");
                        opened_messages.push(message);
                    }
                }
                assert!(
                    opened_messages
                        .iter()
                        .any(|m| m.contains(&expected_family_dir)),
                    "Expected OpenDir event for family dir '{expected_family_dir}', got {opened_messages:?}"
                );
                assert!(
                    opened_messages
                        .iter()
                        .any(|m| m.contains(&expected_version_dir)),
                    "Expected OpenDir event for version dir '{expected_version_dir}', got {opened_messages:?}"
                );

                // Verify Layer 7 Dynamic Island mount, error detail propagation, and Esc priority over open modal
                cx.update(|cx| {
                    island.update(cx, |i, cx| {
                        i.collapse_if_expanded(cx);
                    });
                    session.update(cx, |sess, cx| {
                        sess.clear_active_toasts();
                        sess.mark_all_read();
                        cx.notify();
                    });
                    draw_window(any_root, cx);
                    assert_eq!(
                        island.read(cx).mode(cx),
                        hyperx_ui_shell::views::IslandMode::IdlePill
                    );
                });

                cx.update(|cx| {
                    session.update(cx, |sess, cx| {
                        let (mut lib, mut q, mut r) = Default::default();
                        hyperx_ui_shell::state::dispatcher::dispatch_backend_event_sync(
                            BackendEvent::Toast {
                                message: "Backend launch error".to_string(),
                                is_error: true,
                                detail_log: Some("stacktrace: wine exit code 1".to_string()),
                            },
                            &mut lib,
                            &mut q,
                            &mut r,
                            sess,
                        );
                        cx.notify();
                    });
                    draw_window(any_root, cx);
                    assert_eq!(
                        island.read(cx).mode(cx),
                        hyperx_ui_shell::views::IslandMode::ActiveToasts
                    );
                    let sess = session.read(cx);
                    assert_eq!(
                        sess.active_toasts[0].detail_log.as_deref(),
                        Some("stacktrace: wine exit code 1")
                    );
                    assert!(sess.unread_has_error());
                });

                cx.update(|cx| {
                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.open_popup(ActivePopup::GameSettings {
                            install_id: first_install_id.clone(),
                            initial_tab: GameSettingTab::Launch,
                        });
                    });
                    draw_window(any_root, cx);
                    island.update(cx, |island, cx| island.open_history(cx));
                    draw_window(any_root, cx);
                    assert_eq!(
                        island.read(cx).mode(cx),
                        hyperx_ui_shell::views::IslandMode::HistoryExpanded
                    );
                    assert!(matches!(
                        navigation.read(cx).popup,
                        ActivePopup::GameSettings { .. }
                    ));

                    cx.update_window(any_root, |_, win, app| {
                        assert!(
                            win.focused(app).is_some(),
                            "Window must keep focus inside RootShell while modal + island are open"
                        );
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .unwrap();
                    draw_window(any_root, cx);
                    assert_ne!(
                        island.read(cx).mode(cx),
                        hyperx_ui_shell::views::IslandMode::HistoryExpanded,
                        "First Esc must collapse expanded Dynamic Island panel"
                    );
                    assert!(
                        matches!(
                            navigation.read(cx).popup,
                            ActivePopup::GameSettings { .. }
                        ),
                        "First Esc must NOT dismiss underlying GameSettings modal"
                    );

                    cx.update_window(any_root, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .unwrap();
                    draw_window(any_root, cx);
                    assert_eq!(
                        navigation.read(cx).popup,
                        ActivePopup::None,
                        "Second Esc must dismiss underlying GameSettings modal"
                    );

                    // Even when ProfileExpanded's TextInput owns focus, closing via Esc must restore focus cleanly
                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.open_popup(ActivePopup::GameSettings {
                            install_id: first_install_id.clone(),
                            initial_tab: GameSettingTab::Launch,
                        });
                    });
                    draw_window(any_root, cx);
                    island.update(cx, |island, cx| island.open_profile(cx));
                    draw_window(any_root, cx);
                    let name_input = island.read(cx).profile_name_input().clone();
                    cx.update_window(any_root, |_, win, app| {
                        name_input.focus_handle(app).focus(win, app);
                        assert!(name_input.focus_handle(app).is_focused(win));
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .unwrap();
                    draw_window(any_root, cx);
                    assert_ne!(
                        island.read(cx).mode(cx),
                        hyperx_ui_shell::views::IslandMode::ProfileExpanded,
                        "Esc inside ProfileExpanded input must collapse ProfileExpanded first"
                    );
                    cx.update_window(any_root, |_, win, app| {
                        assert!(
                            win.focused(app).is_some(),
                            "Collapsing ProfileExpanded must restore window focus rather than dropping to None"
                        );
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .unwrap();
                    draw_window(any_root, cx);
                    assert_eq!(
                        navigation.read(cx).popup,
                        ActivePopup::None,
                        "Subsequent Esc after ProfileExpanded collapse must dismiss GameSettings modal"
                    );

                    // Layered Esc inside MenuExpanded(Runners) with open Default Proton SelectDropdown + underlying GameSettings modal
                    NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                        nav.open_popup(ActivePopup::GameSettings {
                            install_id: first_install_id.clone(),
                            initial_tab: GameSettingTab::Launch,
                        });
                    });
                    island.update(cx, |i, cx| i.open_menu(Some(IslandMenuTab::Runners), cx));
                    draw_window(any_root, cx);
                    let dd = runners_panel.read(cx).default_runner_dropdown().clone();
                    dd.update(cx, |d, cx| d.toggle_open(cx));
                    draw_window(any_root, cx);
                    assert!(dd.read(cx).is_open());

                    cx.update_window(any_root, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .unwrap();
                    draw_window(any_root, cx);
                    assert!(!dd.read(cx).is_open(), "First Esc closes Default Proton dropdown");
                    assert_eq!(
                        island.read(cx).mode(cx),
                        hyperx_ui_shell::views::IslandMode::MenuExpanded(IslandMenuTab::Runners),
                        "First Esc must keep MenuExpanded open"
                    );

                    cx.update_window(any_root, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .unwrap();
                    draw_window(any_root, cx);
                    assert_ne!(
                        island.read(cx).mode(cx),
                        hyperx_ui_shell::views::IslandMode::MenuExpanded(IslandMenuTab::Runners),
                        "Second Esc must collapse MenuExpanded"
                    );
                    assert!(
                        matches!(navigation.read(cx).popup, ActivePopup::GameSettings { .. }),
                        "Second Esc must NOT dismiss underlying GameSettings modal"
                    );

                    cx.update_window(any_root, |_, win, app| {
                        win.dispatch_keystroke(Keystroke::parse("escape").unwrap(), app);
                    })
                    .unwrap();
                    draw_window(any_root, cx);
                    assert_eq!(
                        navigation.read(cx).popup,
                        ActivePopup::None,
                        "Third Esc must dismiss underlying GameSettings modal"
                    );

                    session.update(cx, |sess, cx| {
                        sess.clear_active_toasts();
                        cx.notify();
                    });
                    draw_window(any_root, cx);
                    assert_eq!(
                        island.read(cx).mode(cx),
                        hyperx_ui_shell::views::IslandMode::IdlePill
                    );
                });

                // Verify full-width stretching and inter-row gap in uniform_list layout
                let pane_bounds = Rc::new(Cell::new(None));
                let row0_bounds = Rc::new(Cell::new(None));
                let row1_bounds = Rc::new(Cell::new(None));
                let ul_win: AnyWindowHandle = cx.update(|cx| {
                    let pb = Rc::clone(&pane_bounds);
                    let r0 = Rc::clone(&row0_bounds);
                    let r1 = Rc::clone(&row1_bounds);
                    cx.open_window(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(bounds(
                                point(px(0.), px(0.)),
                                size(px(800.), px(400.)),
                            ))),
                            ..Default::default()
                        },
                        move |_, cx| {
                            cx.new(|_| UniformListRowHarness {
                                pane_bounds: pb,
                                row0_bounds: r0,
                                row1_bounds: r1,
                            })
                        },
                    )
                    .expect("headless uniform_list row harness opens")
                    .into()
                });
                cx.update(|cx| draw_window(ul_win, cx));
                let p_rect = pane_bounds.get().expect("pane bounds recorded");
                let r0_rect = row0_bounds.get().expect("row0 bounds recorded");
                let r1_rect = row1_bounds.get().expect("row1 bounds recorded");
                let expected_inner_w = p_rect.size.width - DesignTokens::default().scale.space_xl() * 2.0;
                assert!(
                    (r0_rect.size.width - expected_inner_w).abs() < px(2.0),
                    "Row 0 width {:?} should stretch to full pane inner width {:?}",
                    r0_rect.size.width,
                    expected_inner_w
                );
                assert!(
                    (r1_rect.size.width - r0_rect.size.width).abs() < px(1.0),
                    "Rows with different text lengths must share equal full width: r0={:?}, r1={:?}",
                    r0_rect.size.width,
                    r1_rect.size.width
                );
                let vertical_gap = r1_rect.origin.y - r0_rect.bottom();
                assert!(
                    vertical_gap >= DesignTokens::default().scale.space_sm() - px(1.0),
                    "Vertical gap between rows {:?} must include pb(space_sm) padding",
                    vertical_gap
                );

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
