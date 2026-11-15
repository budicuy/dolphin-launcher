use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AppContext, Context, IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, PlatformInput, QuitMode, Render, ScrollHandle, Styled, Window,
    WindowBounds, WindowOptions, bounds, div, point, px, size,
};
use hyperx_ui_kit::{
    DesignTokens, GrabDragState, GrabScrollContainer, clamp_scroll_y, exceeds_drag_threshold,
};

#[test]
fn clamp_scroll_y_enforces_top_zero_and_negative_max_bounds() {
    assert_eq!(clamp_scroll_y(15.0, 120.0), 0.0);
    assert_eq!(clamp_scroll_y(0.0, 120.0), 0.0);
    assert_eq!(clamp_scroll_y(-45.0, 120.0), -45.0);
    assert_eq!(clamp_scroll_y(-200.0, 120.0), -120.0);
    assert_eq!(clamp_scroll_y(-20.0, 0.0), 0.0);
    assert_eq!(clamp_scroll_y(-20.0, -5.0), 0.0);
}

#[test]
fn exceeds_drag_threshold_respects_boundary() {
    assert!(!exceeds_drag_threshold(0.0, 4.0));
    assert!(!exceeds_drag_threshold(3.9, 4.0));
    assert!(!exceeds_drag_threshold(-3.9, 4.0));
    assert!(exceeds_drag_threshold(4.0, 4.0));
    assert!(exceeds_drag_threshold(-4.0, 4.0));
    assert!(exceeds_drag_threshold(4.5, 4.0));
}

struct GrabScrollHarness {
    handle: ScrollHandle,
    drag_state: Rc<RefCell<GrabDragState>>,
}

impl Render for GrabScrollHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut container =
            GrabScrollContainer::new("grab_scroll_harness", self.handle.clone(), self.drag_state.clone())
                .max_height(px(80.0));

        for idx in 0..10 {
            container = container.child(
                div()
                    .h(px(28.0))
                    .w_full()
                    .child(format!("Notification row {idx}")),
            );
        }

        div().size_full().child(div().w(px(320.0)).child(container))
    }
}

#[test]
fn headless_gpui_grab_scroll_drags_after_threshold_and_releases_outside() {
    let completed = Rc::new(RefCell::new(false));
    let completed_ref = Rc::clone(&completed);

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.set_global(DesignTokens::default());
            let completed_inner = Rc::clone(&completed_ref);

            cx.spawn(async move |cx| {
                let handle = ScrollHandle::new();
                let drag_state = Rc::new(RefCell::new(GrabDragState::default()));

                let window: gpui::AnyWindowHandle = cx
                    .update(|cx| {
                        let handle_w = handle.clone();
                        let drag_w = drag_state.clone();
                        cx.open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(bounds(
                                    point(px(0.), px(0.)),
                                    size(px(480.), px(320.)),
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| {
                                cx.new(|_| GrabScrollHarness {
                                    handle: handle_w,
                                    drag_state: drag_w,
                                })
                            },
                        )
                        .expect("headless window opens cleanly")
                        .into()
                    });

                // Draw twice so ScrollHandle populates layout max_offset.
                for _ in 0..2 {
                    cx.update(|cx| {
                        let arena = cx
                            .update_window(window, |_, win, app| win.draw(app))
                            .expect("draw succeeds");
                        arena.clear(cx);
                    });
                }

                let max_offset = f32::from(handle.max_offset().y);
                assert!(
                    max_offset > 40.0,
                    "Expected scrollable overflow, got max_offset={max_offset}"
                );

                // 1. Mouse down -> small move (2px < 4px threshold) must NOT start dragging or scroll.
                cx.update(|cx| {
                    cx.update_window(window, |_, win, app| {
                        win.dispatch_event(
                            PlatformInput::MouseDown(MouseDownEvent {
                                button: MouseButton::Left,
                                position: point(px(40.), px(40.)),
                                modifiers: Modifiers::default(),
                                click_count: 1,
                                first_mouse: false,
                            }),
                            app,
                        );
                        win.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: point(px(40.), px(38.)),
                                modifiers: Modifiers::default(),
                                pressed_button: Some(MouseButton::Left),
                            }),
                            app,
                        );
                    })
                    .expect("small move dispatch succeeds");
                });

                assert!(drag_state.borrow().pressed);
                assert!(!drag_state.borrow().dragging);
                assert_eq!(f32::from(handle.offset().y), 0.0);

                // Release small press cleanly.
                cx.update(|cx| {
                    cx.update_window(window, |_, win, app| {
                        win.dispatch_event(
                            PlatformInput::MouseUp(MouseUpEvent {
                                button: MouseButton::Left,
                                position: point(px(40.), px(38.)),
                                modifiers: Modifiers::default(),
                                click_count: 1,
                            }),
                            app,
                        );
                    })
                    .expect("mouse up succeeds");
                });
                assert!(!drag_state.borrow().pressed);

                // 2. Mouse down -> drag vertical -40px, then release outside element bounds.
                cx.update(|cx| {
                    cx.update_window(window, |_, win, app| {
                        win.dispatch_event(
                            PlatformInput::MouseDown(MouseDownEvent {
                                button: MouseButton::Left,
                                position: point(px(40.), px(60.)),
                                modifiers: Modifiers::default(),
                                click_count: 1,
                                first_mouse: false,
                            }),
                            app,
                        );
                        win.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: point(px(40.), px(20.)),
                                modifiers: Modifiers::default(),
                                pressed_button: Some(MouseButton::Left),
                            }),
                            app,
                        );
                    })
                    .expect("drag move dispatch succeeds");
                });

                assert!(drag_state.borrow().dragging);
                let scrolled_y = f32::from(handle.offset().y);
                assert!(
                    scrolled_y < -10.0 && scrolled_y >= -max_offset,
                    "Expected negative offset within [-{max_offset}, 0], got {scrolled_y}"
                );

                // Mouse up outside element bounds (x = 420.0, y = 280.0) must reset pressed & dragging.
                cx.update(|cx| {
                    cx.update_window(window, |_, win, app| {
                        win.dispatch_event(
                            PlatformInput::MouseUp(MouseUpEvent {
                                button: MouseButton::Left,
                                position: point(px(420.), px(280.)),
                                modifiers: Modifiers::default(),
                                click_count: 1,
                            }),
                            app,
                        );
                    })
                    .expect("mouse up outside succeeds");
                });

                assert!(!drag_state.borrow().pressed);
                assert!(!drag_state.borrow().dragging);

                *completed_inner.borrow_mut() = true;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(
        *completed.borrow(),
        "Headless GPUI test exited before completing assertions"
    );
}
