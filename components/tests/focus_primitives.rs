//! Headless GPUI integration tests for auto-registered `FocusNode` primitives,
//! `ActionCard`, `TabItem`, Option B `SteppedSlider`, popup trapping, and single-SFX parity.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use dolphin_components::focus::{
    FocusCommand, FocusDirection, FocusDispatchResult, FocusEngine, FocusGroup, FocusInputMode,
    FocusNodeId, FocusScope, FocusScopeId, ScopeLayer, init_focus_engine,
};
use dolphin_components::{
    ActionCard, ActionMenu, ActionMenuItem, Button, ComponentSfxEvent, DesignTokens,
    FocusScrollArea, SelectDropdown, SettingsRow, SettingsSection, SteppedSlider,
    TabActivationMode, TabItem, TabItemVariant, TextInput, ToggleSwitch, init_design_system,
    register_component_sfx,
};
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, IntoElement, MouseButton,
    MouseDownEvent, MouseUpEvent, ParentElement, PlatformInput, QuitMode, Render, Styled, Window,
    WindowBounds, WindowOptions, div, point, size,
};

fn take_events(events: &Arc<Mutex<Vec<ComponentSfxEvent>>>) -> Vec<ComponentSfxEvent> {
    std::mem::take(&mut *events.lock().unwrap())
}

fn click_at(window: AnyWindowHandle, cx: &mut App, rect: dolphin_components::focus::FocusRect) {
    let center = point(
        gpui::Pixels::from(rect.center_x()),
        gpui::Pixels::from(rect.center_y()),
    );
    window
        .update(cx, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: center,
                    modifiers: gpui::Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: center,
                    modifiers: gpui::Modifiers::default(),
                    click_count: 1,
                }),
                cx,
            );
        })
        .expect("dispatch click");
}

fn find_rect(
    cx: &App,
    scope: &str,
    node_id: &str,
) -> Option<dolphin_components::focus::FocusRect> {
    cx.global::<FocusEngine>()
        .scope_nodes(&FocusScopeId::from(scope.to_string()))
        .iter()
        .find(|n| n.id.as_str() == node_id)
        .map(|n| n.rect)
}

#[test]
fn button_and_action_card_unify_mouse_and_keyboard_activation_with_single_sfx() {
    struct Host {
        btn_hits: Arc<Mutex<usize>>,
        card_hits: Arc<Mutex<usize>>,
        dis_hits: Arc<Mutex<usize>>,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let s = DesignTokens::default().scale;
            let bh = Arc::clone(&self.btn_hits);
            let ch = Arc::clone(&self.card_hits);
            let dh = Arc::clone(&self.dis_hits);
            FocusScope::new(
                "s",
                ScopeLayer::Base,
                div()
                    .flex()
                    .flex_col()
                    .gap(s.pixels(12.0))
                    .child(
                        Button::new("Save")
                            .id("save")
                            .focus_id("btn_save")
                            .on_activate(move |_, _| *bh.lock().unwrap() += 1),
                    )
                    .child(
                        Button::new("Disabled")
                            .id("dis")
                            .focus_id("btn_dis")
                            .disabled(true)
                            .on_activate(move |_, _| *dh.lock().unwrap() += 1),
                    )
                    .child(
                        ActionCard::new("card_1")
                            .on_activate(move |_, _| *ch.lock().unwrap() += 1)
                            .child(div().h(s.pixels(40.0)).w(s.pixels(160.0)).child("Card")),
                    ),
            )
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let btn_hits = Arc::new(Mutex::new(0usize));
                let card_hits = Arc::new(Mutex::new(0usize));
                let dis_hits = Arc::new(Mutex::new(0usize));
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));

                let (window, btn_hits, card_hits, dis_hits, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let s = DesignTokens::default().scale;
                    let bh = Arc::clone(&btn_hits);
                    let ch = Arc::clone(&card_hits);
                    let dh = Arc::clone(&dis_hits);
                    let w: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(400.0), s.pixels(300.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|_| Host {
                                    btn_hits: bh,
                                    card_hits: ch,
                                    dis_hits: dh,
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    w.update(cx, |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .expect("draw");
                    (w, btn_hits, card_hits, dis_hits, events)
                });

                cx.update(|cx| {
                    // Disabled button must NOT register as navigable.
                    assert!(find_rect(cx, "s", "btn_dis").is_none());
                    let card_rect = find_rect(cx, "s", "card_1").expect("card_1 rect");
                    click_at(window, cx, card_rect);
                });
                cx.update(|cx| {
                    assert_eq!(*card_hits.lock().unwrap(), 1);
                    assert_eq!(take_events(&events), vec![ComponentSfxEvent::Confirm]);
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("s")),
                        Some(&FocusNodeId::from("card_1"))
                    );
                    // Keyboard Up skips disabled button and lands on btn_save.
                    window
                        .update(cx, |_, window, cx| {
                            let res = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Up),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                res,
                                FocusDispatchResult::with_sfx(ComponentSfxEvent::Focus)
                            );
                            let act = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                act,
                                FocusDispatchResult::with_sfx(ComponentSfxEvent::Confirm)
                            );
                        })
                        .expect("nav and activate");
                });
                cx.update(|cx| {
                    assert_eq!(*btn_hits.lock().unwrap(), 1);
                    assert_eq!(*dis_hits.lock().unwrap(), 0);
                    assert_eq!(
                        take_events(&events),
                        vec![ComponentSfxEvent::Focus, ComponentSfxEvent::Confirm]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn toggle_switch_emits_toggle_on_off_once_across_mouse_and_focus_engine() {
    struct Host {
        toggle: Entity<ToggleSwitch>,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            FocusScope::new("s", ScopeLayer::Base, div().child(self.toggle.clone()))
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let (window, toggle, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let s = DesignTokens::default().scale;
                    let toggle_slot = Rc::new(std::cell::RefCell::new(None));
                    let slot_w = Rc::clone(&toggle_slot);
                    let w: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(300.0), s.pixels(200.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let t = cx.new(|_| ToggleSwitch::new(false).focus_id("toggle_a"));
                                *slot_w.borrow_mut() = Some(t.clone());
                                cx.new(|_| Host { toggle: t })
                            },
                        )
                        .expect("open window")
                        .into();
                    w.update(cx, |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .expect("draw");
                    let t = toggle_slot.borrow().clone().unwrap();
                    (w, t, events)
                });

                cx.update(|cx| {
                    let rect = find_rect(cx, "s", "toggle_a").expect("toggle_a rect");
                    click_at(window, cx, rect);
                });
                cx.update(|cx| {
                    assert!(toggle.read(cx).checked);
                    window
                        .update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("activate");
                });
                cx.update(|cx| {
                    assert!(!toggle.read(cx).checked);
                    assert_eq!(
                        take_events(&events),
                        vec![ComponentSfxEvent::ToggleOn, ComponentSfxEvent::ToggleOff]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn tab_item_immediate_vs_confirm_modes_and_enter_content_jump() {
    struct Host {
        active_rail: Arc<Mutex<usize>>,
        active_filter: Arc<Mutex<usize>>,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let s = DesignTokens::default().scale;
            let cur_rail = *self.active_rail.lock().unwrap();
            let cur_flt = *self.active_filter.lock().unwrap();
            let ra = Arc::clone(&self.active_rail);
            let rb = Arc::clone(&self.active_rail);
            let fa = Arc::clone(&self.active_filter);
            let fb = Arc::clone(&self.active_filter);

            FocusScope::new(
                "s",
                ScopeLayer::Drawer,
                div()
                    .flex()
                    .flex_row()
                    .gap(s.pixels(20.0))
                    .child(FocusGroup::new(
                        "rail",
                        div()
                            .flex()
                            .flex_col()
                            .gap(s.pixels(8.0))
                            .child(
                                TabItem::new("rail_a", "A")
                                    .active(cur_rail == 0)
                                    .activation_mode(TabActivationMode::ImmediateOnFocus)
                                    .sfx(ComponentSfxEvent::Focus)
                                    .enter_content_group("content")
                                    .on_select(move |_, _| *ra.lock().unwrap() = 0),
                            )
                            .child(
                                TabItem::new("rail_b", "B")
                                    .active(cur_rail == 1)
                                    .activation_mode(TabActivationMode::ImmediateOnFocus)
                                    .sfx(ComponentSfxEvent::Focus)
                                    .enter_content_group("content")
                                    .on_select(move |_, _| *rb.lock().unwrap() = 1),
                            ),
                    ))
                    .child(FocusGroup::new(
                        "content",
                        div()
                            .flex()
                            .flex_row()
                            .gap(s.pixels(8.0))
                            .child(
                                TabItem::new("flt_all", "All")
                                    .active(cur_flt == 0)
                                    .activation_mode(TabActivationMode::ConfirmToActivate)
                                    .sfx(ComponentSfxEvent::Move)
                                    .on_select(move |_, _| *fa.lock().unwrap() = 0),
                            )
                            .child(
                                TabItem::new("flt_inst", "Installed")
                                    .active(cur_flt == 1)
                                    .activation_mode(TabActivationMode::ConfirmToActivate)
                                    .sfx(ComponentSfxEvent::Move)
                                    .on_select(move |_, _| *fb.lock().unwrap() = 1),
                            ),
                    )),
            )
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let active_rail = Arc::new(Mutex::new(0usize));
                let active_filter = Arc::new(Mutex::new(0usize));
                let (window, active_rail, active_filter, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let s = DesignTokens::default().scale;
                    let ar = Arc::clone(&active_rail);
                    let af = Arc::clone(&active_filter);
                    let w: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(500.0), s.pixels(300.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|_| Host {
                                    active_rail: ar,
                                    active_filter: af,
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    w.update(cx, |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .expect("draw");
                    (w, active_rail, active_filter, events)
                });

                cx.update(|cx| {
                    // Mouse re-click on already-active rail_a must be silent.
                    let ra_rect = find_rect(cx, "s", "rail_a").expect("rail_a rect");
                    click_at(window, cx, ra_rect);
                });
                cx.update(|cx| {
                    assert!(take_events(&events).is_empty());
                    // Down moves to rail_b -> ImmediateOnFocus activates rail_b with Focus SFX.
                    window
                        .update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("down");
                });
                cx.update(|cx| {
                    assert_eq!(*active_rail.lock().unwrap(), 1);
                    assert_eq!(take_events(&events), vec![ComponentSfxEvent::Focus]);
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            // Activate on active rail_b jumps to content group (flt_all) with Focus.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            // Right onto flt_inst (ConfirmToActivate): focus moves, filter does NOT change!
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("jump and move");
                });
                cx.update(|cx| {
                    assert_eq!(*active_filter.lock().unwrap(), 0);
                    assert_eq!(
                        take_events(&events),
                        vec![ComponentSfxEvent::Focus, ComponentSfxEvent::Focus]
                    );
                    window
                        .update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("confirm filter");
                });
                cx.update(|cx| {
                    assert_eq!(*active_filter.lock().unwrap(), 1);
                    assert_eq!(take_events(&events), vec![ComponentSfxEvent::Move]);
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn select_dropdown_and_action_menu_mount_popup_scope_and_trap_escape() {
    struct Host {
        dropdown: Entity<SelectDropdown<String>>,
        menu_open: bool,
        menu_highlight: usize,
        trigger_bounds: Rc<Cell<Option<Bounds<gpui::Pixels>>>>,
        drawer_dismissed: Arc<Mutex<bool>>,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let s = DesignTokens::default().scale;
            let dd_dismiss = Arc::clone(&self.drawer_dismissed);
            let menu_open_entity = cx.entity().downgrade();
            let menu_nav_entity = cx.entity().downgrade();
            let menu_dismiss_entity = cx.entity().downgrade();
            let menu = ActionMenu::new(
                "row_menu",
                Button::new("...")
                    .id("row_menu_btn_inner")
                    .navigable(false),
                Rc::clone(&self.trigger_bounds),
                vec![
                    ActionMenuItem::new("Open", |_, _| {}),
                    ActionMenuItem::new("Remove", |_, _| {}),
                ],
            )
            .focus_id("row_menu_btn")
            .open(self.menu_open)
            .highlighted_index(Some(self.menu_highlight), true)
            .on_open(move |_, cx| {
                let _ = menu_open_entity.update(cx, |this, cx| {
                    this.menu_open = true;
                    this.menu_highlight = 0;
                    cx.notify();
                });
            })
            .on_navigate(move |delta, _, cx| {
                menu_nav_entity
                    .update(cx, |this, cx| {
                        let next = (this.menu_highlight as isize + delta).clamp(0, 1) as usize;
                        let changed = next != this.menu_highlight;
                        this.menu_highlight = next;
                        if changed {
                            cx.notify();
                        }
                        changed
                    })
                    .unwrap_or(false)
            })
            .on_dismiss(move |_, cx| {
                let _ = menu_dismiss_entity.update(cx, |this, cx| {
                    this.menu_open = false;
                    cx.notify();
                });
            });

            FocusScope::new(
                "drawer",
                ScopeLayer::Drawer,
                div()
                    .flex()
                    .flex_col()
                    .gap(s.pixels(16.0))
                    .child(self.dropdown.clone())
                    .child(menu),
            )
            .on_dismiss(move |_, _| *dd_dismiss.lock().unwrap() = true)
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let drawer_dismissed = Arc::new(Mutex::new(false));
                let (window, dropdown, host, drawer_dismissed, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let s = DesignTokens::default().scale;
                    let dd_slot = Rc::new(std::cell::RefCell::new(None));
                    let host_slot = Rc::new(std::cell::RefCell::new(None));
                    let dd_w = Rc::clone(&dd_slot);
                    let host_w = Rc::clone(&host_slot);
                    let dismiss = Arc::clone(&drawer_dismissed);
                    let w: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(500.0), s.pixels(400.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let dd = cx.new(|cx| {
                                    SelectDropdown::new(
                                        vec!["English".to_string(), "Indonesian".to_string()],
                                        |v| v.clone().into(),
                                        cx,
                                    )
                                    .focus_id("dd_lang")
                                });
                                *dd_w.borrow_mut() = Some(dd.clone());
                                let h = cx.new(|_| Host {
                                    dropdown: dd,
                                    menu_open: false,
                                    menu_highlight: 0,
                                    trigger_bounds: Rc::new(Cell::new(None)),
                                    drawer_dismissed: dismiss,
                                });
                                *host_w.borrow_mut() = Some(h.clone());
                                h
                            },
                        )
                        .expect("open window")
                        .into();
                    w.update(cx, |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .expect("draw");
                    (
                        w,
                        dd_slot.borrow().clone().unwrap(),
                        host_slot.borrow().clone().unwrap(),
                        drawer_dismissed,
                        events,
                    )
                });

                // Open SelectDropdown via Activate, draw popup scope, Down, then Back.
                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("open dropdown");
                });
                cx.update(|cx| {
                    assert!(dropdown.read(cx).is_open());
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            assert_eq!(
                                cx.global::<FocusEngine>().top_scope_layer(),
                                Some(ScopeLayer::Popup)
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("nav and back dropdown");
                });
                cx.update(|cx| {
                    assert!(!dropdown.read(cx).is_open());
                    assert!(!*drawer_dismissed.lock().unwrap());
                    assert_eq!(
                        take_events(&events),
                        vec![
                            ComponentSfxEvent::MenuOpen,
                            ComponentSfxEvent::Focus,
                            ComponentSfxEvent::Back,
                        ]
                    );
                    // Now navigate down to ActionMenu trigger, open it, navigate, and Back.
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("open action menu");
                });
                cx.update(|cx| {
                    assert!(host.read(cx).menu_open);
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("nav and back menu");
                });
                cx.update(|cx| {
                    assert!(!host.read(cx).menu_open);
                    assert!(!*drawer_dismissed.lock().unwrap());
                    assert_eq!(host.read(cx).menu_highlight, 1);
                    assert_eq!(
                        take_events(&events),
                        vec![
                            ComponentSfxEvent::Focus,
                            ComponentSfxEvent::MenuOpen,
                            ComponentSfxEvent::Focus,
                            ComponentSfxEvent::Back,
                        ]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn stepped_slider_option_b_grab_and_reset_sibling_navigation() {
    struct Host {
        slider: Entity<SteppedSlider>,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            FocusScope::new("s", ScopeLayer::Drawer, div().child(self.slider.clone()))
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let (window, slider, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let s = DesignTokens::default().scale;
                    let slot = Rc::new(std::cell::RefCell::new(None));
                    let slot_w = Rc::clone(&slot);
                    let w: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(500.0), s.pixels(200.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let sl = cx.new(|_| {
                                    SteppedSlider::new("ui_scale", 80, 120, 10, 100, 110)
                                        .focus_id("sl_ui")
                                });
                                *slot_w.borrow_mut() = Some(sl.clone());
                                cx.new(|_| Host { slider: sl })
                            },
                        )
                        .expect("open window")
                        .into();
                    w.update(cx, |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .expect("draw");
                    (w, slot.borrow().clone().unwrap(), events)
                });

                cx.update(|cx| {
                    // Internal -/+ buttons must NOT be registered as spatial focus stops.
                    assert!(find_rect(cx, "s", "ui_scale_dec").is_none());
                    assert!(find_rect(cx, "s", "ui_scale_inc").is_none());
                    window
                        .update(cx, |_, window, cx| {
                            // Ungrabbed Right goes straight to Reset sibling button.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>()
                                    .active_node(&FocusScopeId::from("s")),
                                Some(&FocusNodeId::from("ui_scale_reset"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            // Grab, step 110 -> 120 (Focus), step clamped (silent), release Back keeping 120.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("slider flow");
                });
                cx.update(|cx| {
                    assert_eq!(slider.read(cx).value(), 120);
                    assert_eq!(
                        take_events(&events),
                        vec![
                            ComponentSfxEvent::Focus,
                            ComponentSfxEvent::Focus,
                            ComponentSfxEvent::Confirm,
                            ComponentSfxEvent::Focus,
                            ComponentSfxEvent::Back,
                        ]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn text_input_enters_edit_captures_keys_and_exits_on_back() {
    struct Host {
        input: Entity<TextInput>,
        dismissed: Arc<Mutex<bool>>,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let d = Arc::clone(&self.dismissed);
            FocusScope::new("overlay", ScopeLayer::Overlay, div().child(self.input.clone()))
                .on_dismiss(move |_, _| *d.lock().unwrap() = true)
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let dismissed = Arc::new(Mutex::new(false));
                let (window, dismissed, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let s = DesignTokens::default().scale;
                    let d = Arc::clone(&dismissed);
                    let w: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(400.0), s.pixels(200.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let ti = cx.new(|cx| TextInput::new(cx).focus_id("ti_search"));
                                cx.new(|_| Host {
                                    input: ti,
                                    dismissed: d,
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    w.update(cx, |_, window, cx| {
                        let _ = window.draw(cx);
                    })
                    .expect("draw");
                    (w, dismissed, events)
                });

                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert!(cx.global::<FocusEngine>().is_capturing_text());
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert!(!cx.global::<FocusEngine>().is_capturing_text());
                        })
                        .expect("edit flow");
                });
                cx.update(|cx| {
                    assert!(!*dismissed.lock().unwrap());
                    assert_eq!(
                        take_events(&events),
                        vec![ComponentSfxEvent::Confirm, ComponentSfxEvent::Back]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn tab_item_underline_registers_tab_node_and_preserves_pill_default() {
    assert_eq!(TabItemVariant::default(), TabItemVariant::Pill);

    struct Host {
        selected: Arc<Mutex<String>>,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let s = DesignTokens::default().scale;
            let sel_b = Arc::clone(&self.selected);
            let body = div()
                .size_full()
                .flex()
                .flex_row()
                .gap(s.space_md())
                .child(
                    TabItem::new("underline_tab_a", "General")
                        .variant(TabItemVariant::Underline)
                        .active(true),
                )
                .child(
                    TabItem::new("underline_tab_b", "Proton")
                        .variant(TabItemVariant::Underline)
                        .active(false)
                        .activation_mode(TabActivationMode::ImmediateOnFocus)
                        .on_select(move |_, _| {
                            *sel_b.lock().unwrap() = "proton".to_string();
                        }),
                );
            FocusScope::new(
                "underline_scope",
                ScopeLayer::Base,
                FocusGroup::new("underline_tabs", body),
            )
            .default_node("underline_tab_a")
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            let selected = Arc::new(Mutex::new(String::new()));
            let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let sel = Arc::clone(&selected);
                    let win: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(gpui::Pixels::from(600.0), gpui::Pixels::from(160.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| cx.new(|_| Host { selected: sel }),
                        )
                        .expect("open window")
                        .into();
                    let _ = cx.update_window(win, |_, window, cx| window.draw(cx));
                    win
                });

                cx.update(|cx| {
                    let nodes = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from("underline_scope"));
                    let a = nodes
                        .iter()
                        .find(|n| n.id.as_str() == "underline_tab_a")
                        .expect("underline_tab_a registered");
                    assert_eq!(a.role, dolphin_components::focus::FocusRole::Tab);
                    assert!(a.is_active_item);

                    let b = nodes
                        .iter()
                        .find(|n| n.id.as_str() == "underline_tab_b")
                        .expect("underline_tab_b registered");
                    assert_eq!(b.role, dolphin_components::focus::FocusRole::Tab);
                    assert!(!b.is_active_item);

                    win.update(cx, |_, window, cx| {
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Right),
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    })
                    .expect("move right");
                });
                cx.update(|cx| {
                    assert_eq!(selected.lock().unwrap().as_str(), "proton");
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("underline_scope")),
                        Some(&FocusNodeId::from("underline_tab_b"))
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn focus_scroll_area_scrolls_immediately_on_navigate_and_isolates_nested_scope() {
    struct Host {
        scroll_handle: gpui::ScrollHandle,
        show_dialog: bool,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let mut list = FocusScrollArea::new("test_scroll", self.scroll_handle.clone())
                .w_full()
                .h(gpui::Pixels::from(160.0))
                .flex()
                .flex_col()
                .gap(gpui::Pixels::from(8.0));

            for i in 0..12 {
                let id = format!("scroll_btn_{i}");
                list = list.child(
                    Button::new(format!("Item {i}"))
                        .id(gpui::SharedString::from(id.clone()))
                        .focus_id(id),
                );
            }

            if self.show_dialog {
                let nested_dialog = FocusScope::new(
                    "nested_dialog",
                    ScopeLayer::Dialog,
                    Button::new("Dialog OK")
                        .id("nested_dialog_ok")
                        .focus_id("nested_dialog_ok"),
                );
                list = list.child(nested_dialog);
            }

            FocusScope::new(
                "scroll_scope",
                ScopeLayer::Drawer,
                FocusGroup::new("scroll_group", list),
            )
            .default_node("scroll_btn_0")
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            let scroll_handle = gpui::ScrollHandle::new();
            let handle_for_host = scroll_handle.clone();
            cx.spawn(async move |cx| {
                let (win, host) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let host_slot = Rc::new(std::cell::RefCell::new(None));
                    let host_w = Rc::clone(&host_slot);
                    let win: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(gpui::Pixels::from(400.0), gpui::Pixels::from(240.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let h = cx.new(|_| Host {
                                    scroll_handle: handle_for_host,
                                    show_dialog: true,
                                });
                                *host_w.borrow_mut() = Some(h.clone());
                                h
                            },
                        )
                        .expect("open window")
                        .into();
                    let _ = cx.update_window(win, |_, window, cx| window.draw(cx));
                    (win, host_slot.borrow().clone().unwrap())
                });

                cx.update(|cx| {
                    // Nested dialog node must NOT inherit the enclosing FocusScrollArea's handle.
                    let dialog_nodes = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from("nested_dialog"));
                    let ok_node = dialog_nodes
                        .iter()
                        .find(|n| n.id.as_str() == "nested_dialog_ok")
                        .expect("nested_dialog_ok registered");
                    assert!(
                        ok_node.scroll_handle.is_none(),
                        "nested Dialog FocusScope must not inherit outer FocusScrollArea handle"
                    );

                    // Outer nodes must inherit the scroll handle.
                    let outer_nodes = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from("scroll_scope"));
                    assert!(outer_nodes.len() >= 12);
                    assert!(outer_nodes.iter().all(|n| n.scroll_handle.is_some()));

                    // Hide nested dialog so scroll_scope is topmost, then step Down repeatedly.
                    host.update(cx, |this, cx| {
                        this.show_dialog = false;
                        cx.notify();
                    });
                    let _ = cx.update_window(win, |_, window, cx| window.draw(cx));
                    cx.global_mut::<FocusEngine>().prune_unmounted_scopes();
                    let prev_y = f32::from(scroll_handle.offset().y);
                    assert_eq!(prev_y, 0.0);

                    let mut saw_scroll_before_draw = false;
                    for step in 0..8 {
                        let offset_before = f32::from(scroll_handle.offset().y);
                        win.update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("navigate down");
                        let offset_after = f32::from(scroll_handle.offset().y);
                        if step >= 4 {
                            // By item 5+ inside a 160px viewport, offset MUST decrease immediately
                            // before window.draw(cx) runs (zero 1-frame lag).
                            assert!(
                                offset_after < offset_before,
                                "expected immediate scroll before draw at step {step}: before={offset_before}, after={offset_after}"
                            );
                            saw_scroll_before_draw = true;
                        }
                        let _ = cx.update_window(win, |_, window, cx| window.draw(cx));
                        let active_id = cx
                            .global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("scroll_scope"))
                            .expect("active node")
                            .clone();
                        let active_rect = find_rect(cx, "scroll_scope", active_id.as_str())
                            .expect("active rect");
                        let vp = scroll_handle.bounds();
                        let vp_top = f32::from(vp.origin.y);
                        let vp_bottom = vp_top + f32::from(vp.size.height);
                        assert!(
                            active_rect.y >= vp_top - 1.0 && active_rect.bottom() <= vp_bottom + 1.0,
                            "active node {} ({:?}) must stay inside viewport [{vp_top}, {vp_bottom}]",
                            active_id.as_str(),
                            active_rect
                        );
                    }
                    assert!(saw_scroll_before_draw);
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn rapid_consecutive_navigates_without_draw_do_not_overshoot_or_reverse_scroll() {
    struct Host {
        scroll_handle: gpui::ScrollHandle,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let mut list = FocusScrollArea::new("rapid_scroll", self.scroll_handle.clone())
                .w_full()
                .h(gpui::Pixels::from(160.0))
                .flex()
                .flex_col()
                .gap(gpui::Pixels::from(8.0));

            for i in 0..12 {
                let id = format!("rapid_btn_{i}");
                list = list.child(
                    Button::new(format!("Item {i}"))
                        .id(gpui::SharedString::from(id.clone()))
                        .focus_id(id),
                );
            }

            FocusScope::new(
                "rapid_scope",
                ScopeLayer::Drawer,
                FocusGroup::new("rapid_group", list),
            )
            .default_node("rapid_btn_0")
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            let scroll_handle = gpui::ScrollHandle::new();
            let handle_for_host = scroll_handle.clone();
            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let win: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(gpui::Pixels::from(400.0), gpui::Pixels::from(240.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|_| Host {
                                    scroll_handle: handle_for_host,
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    let _ = cx.update_window(win, |_, window, cx| window.draw(cx));
                    win
                });

                cx.update(|cx| {
                    // Snapshot button 6's prepainted rect at offset 0 before issuing rapid commands.
                    let rect_btn_6 = find_rect(cx, "rapid_scope", "rapid_btn_6").expect("btn_6");
                    let vp = scroll_handle.bounds();
                    let vp_top = f32::from(vp.origin.y);
                    let vp_h = f32::from(vp.size.height);
                    let max_y = f32::from(scroll_handle.max_offset().y);
                    let expected_y_at_6 = dolphin_components::focus::engine::compute_scroll_offset_for_rect(
                        0.0,
                        max_y,
                        vp_top,
                        vp_h,
                        rect_btn_6,
                        false,
                        false,
                        24.0,
                    )
                    .expect("expected offset");

                    // Fire 6 consecutive Down commands WITHOUT calling window.draw() in between.
                    win.update(cx, |_, window, cx| {
                        for _ in 0..6 {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        }
                    })
                    .expect("rapid down");

                    let after_6_down = f32::from(scroll_handle.offset().y);
                    assert!(
                        (after_6_down - expected_y_at_6).abs() <= 1.0,
                        "rapid Down x6 without draw must not overshoot: expected={expected_y_at_6}, got={after_6_down}"
                    );

                    // Immediately press Up without drawing: offset must NOT scroll further down.
                    win.update(cx, |_, window, cx| {
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Up),
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    })
                    .expect("rapid up");

                    let after_up = f32::from(scroll_handle.offset().y);
                    assert!(
                        after_up >= after_6_down - 0.5,
                        "Up after rapid Down without draw must not scroll further down: before={after_6_down}, after={after_up}"
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn settings_section_and_row_are_passive_and_button_icon_only_registers_directly() {
    struct Host;

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            FocusScope::new(
                "sec_scope",
                ScopeLayer::Drawer,
                SettingsSection::new()
                    .id("sec")
                    .header("Header", None)
                    .child(
                        SettingsRow::new("Row A").controls(
                            Button::new("Save")
                                .id("sec_btn_save")
                                .focus_id("sec_btn_save"),
                        ),
                    )
                    .child(
                        SettingsRow::new("Row B").divider(true).controls(
                            Button::new("Delete")
                                .id("sec_btn_del")
                                .focus_id("sec_btn_del")
                                .icon_only(true),
                        ),
                    ),
            )
            .default_node("sec_btn_save")
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let win: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(gpui::Pixels::from(520.0), gpui::Pixels::from(240.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| cx.new(|_| Host),
                        )
                        .expect("open window")
                        .into();
                    let _ = cx.update_window(win, |_, window, cx| window.draw(cx));
                    win
                });

                let _ = win;
                cx.update(|cx| {
                    let nodes = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&FocusScopeId::from("sec_scope"));
                    let ids: Vec<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
                    assert_eq!(ids, vec!["sec_btn_save", "sec_btn_del"]);

                    let del_rect = find_rect(cx, "sec_scope", "sec_btn_del").expect("del rect");
                    assert!(
                        (del_rect.w - del_rect.h).abs() <= 1.0,
                        "icon_only button must be square, got {del_rect:?}"
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn tooltip_clear_hover_cancels_debounce_and_resets_visibility() {
    use dolphin_components::TooltipWrapper;
    use gpui::{MouseMoveEvent};

    struct Host {
        tip: Entity<TooltipWrapper>,
    }

    impl Render for Host {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().p(gpui::Pixels::from(20.0)).child(self.tip.clone())
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, tip) = cx.update(|cx| {
                    init_design_system(cx);
                    let slot = Rc::new(std::cell::RefCell::new(None));
                    let slot_w = Rc::clone(&slot);
                    let win: AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(gpui::Pixels::from(300.0), gpui::Pixels::from(200.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let t = cx.new(|_| {
                                    TooltipWrapper::new(
                                        |_, _| div().w(gpui::Pixels::from(40.0)).h(gpui::Pixels::from(40.0)),
                                        "Delete",
                                    )
                                });
                                *slot_w.borrow_mut() = Some(t.clone());
                                cx.new(|_| Host { tip: t })
                            },
                        )
                        .expect("open window")
                        .into();
                    let _ = cx.update_window(win, |_, window, cx| window.draw(cx));
                    (win, slot.borrow().clone().unwrap())
                });

                // Hover inside tooltip bounds to start debounce task.
                cx.update(|cx| {
                    win.update(cx, |_, window, cx| {
                        window.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: point(gpui::Pixels::from(40.0), gpui::Pixels::from(40.0)),
                                pressed_button: None,
                                modifiers: gpui::Modifiers::default(),
                            }),
                            cx,
                        );
                    })
                    .expect("mouse move");
                    assert!(tip.read(cx).is_hovered(), "hover must arm tooltip");
                    tip.update(cx, |tw, cx| tw.clear_hover(cx));
                    assert!(!tip.read(cx).is_hovered());
                    assert!(!tip.read(cx).is_visible());
                });
                let wait_ms = DesignTokens::default().motion.fast_ms + 50;
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(wait_ms))
                    .await;
                cx.update(|cx| {
                    assert!(
                        !tip.read(cx).is_visible(),
                        "debounce timer must not pop tooltip after clear_hover"
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}
