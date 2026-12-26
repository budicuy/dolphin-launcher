use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Anchor, AnchoredPositionMode, AnyElement, Bounds, Context, ElementId, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Task, Window, anchored, deferred, div, point,
};

use crate::tokens::ThemeExt;

/// Reusable content builder callback for `TooltipWrapper`.
pub type TooltipContentBuilder =
    Box<dyn Fn(&mut Window, &mut Context<TooltipWrapper>) -> AnyElement + 'static>;

/// Side on which a [`TooltipWrapper`] displays its floating bubble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TooltipPlacement {
    #[default]
    Bottom,
    Right,
    Top,
}

/// Floating tooltip container with hover debounce delay and `.anchored().deferred()` rendering.
pub struct TooltipWrapper {
    content_builder: TooltipContentBuilder,
    tooltip_text: SharedString,
    placement: TooltipPlacement,
    target_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    is_hovered: bool,
    is_visible: bool,
    debounce_task: Option<Task<()>>,
}

impl TooltipWrapper {
    /// Creates a new `TooltipWrapper` with a reusable content builder closure.
    pub fn new<F, E>(content_builder: F, tooltip_text: impl Into<SharedString>) -> Self
    where
        F: Fn(&mut Window, &mut Context<Self>) -> E + 'static,
        E: IntoElement,
    {
        Self {
            content_builder: Box::new(move |window, cx| {
                content_builder(window, cx).into_any_element()
            }),
            tooltip_text: tooltip_text.into(),
            placement: TooltipPlacement::default(),
            target_bounds: Rc::new(Cell::new(None)),
            is_hovered: false,
            is_visible: false,
            debounce_task: None,
        }
    }

    /// Sets the tooltip placement side cleanly via builder pattern.
    pub fn placement(mut self, placement: TooltipPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Returns the configured tooltip placement side.
    pub fn placement_mode(&self) -> TooltipPlacement {
        self.placement
    }

    /// Sets inner content builder.
    pub fn set_content_builder<F, E>(&mut self, content_builder: F, cx: &mut Context<Self>)
    where
        F: Fn(&mut Window, &mut Context<Self>) -> E + 'static,
        E: IntoElement,
    {
        self.content_builder =
            Box::new(move |window, cx| content_builder(window, cx).into_any_element());
        cx.notify();
    }

    /// Sets tooltip text when changed.
    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let next = text.into();
        if self.tooltip_text != next {
            self.tooltip_text = next;
            cx.notify();
        }
    }

    /// Returns whether the tooltip bubble is currently visible.
    pub fn is_visible(&self) -> bool {
        self.is_visible
    }

    /// Returns whether the wrapped element is currently hovered.
    pub fn is_hovered(&self) -> bool {
        self.is_hovered
    }

    /// Cancels any pending hover debounce timer and hides the tooltip immediately.
    ///
    /// Call when a cached `TooltipWrapper` entity is unmounted while the pointer may still rest
    /// over it so the bubble does not reappear on remount.
    pub fn clear_hover(&mut self, cx: &mut Context<Self>) {
        self.set_hovered(false, 0, cx);
    }

    /// Transitions hover/visibility state cleanly and cancels pending debounce on exit.
    fn set_hovered(&mut self, hovered: bool, debounce_ms: u64, cx: &mut Context<Self>) {
        if hovered {
            if !self.is_hovered {
                self.is_hovered = true;
                self.debounce_task = Some(cx.spawn(async move |entity, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(debounce_ms))
                        .await;
                    let _ = entity.update(cx, |view, cx| {
                        if view.is_hovered && !view.is_visible {
                            view.is_visible = true;
                            cx.notify();
                        }
                    });
                }));
            }
        } else {
            let changed = self.is_hovered || self.is_visible;
            self.is_hovered = false;
            self.is_visible = false;
            self.debounce_task = None;
            if changed {
                cx.notify();
            }
        }
    }
}

impl Render for TooltipWrapper {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let debounce_ms = t.motion.fast_ms;
        let is_visible = self.is_visible;
        let text = self.tooltip_text.clone();

        let target_bounds = Rc::clone(&self.target_bounds);
        let wrapper_id = ElementId::NamedInteger("tooltip_wrapper".into(), cx.entity_id().as_u64());

        let mut root = div()
            .id(wrapper_id)
            .relative()
            .on_prepaint(move |info, _window, _cx| {
                target_bounds.set(Some(info.bounds));
            })
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_hovered(*hovered, debounce_ms, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseDownEvent, _, cx| {
                    this.set_hovered(false, 0, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event: &MouseDownEvent, _, cx| {
                    this.set_hovered(false, 0, cx);
                }),
            );

        // Render content via reusable builder so child is never lost on subsequent re-renders
        let child = (self.content_builder)(window, cx);
        root = root.child(child);

        if is_visible && !text.is_empty() {
            let mut bubble = div()
                .max_w(t.scale.tooltip_max_width())
                .px(t.scale.space_sm())
                .py(t.scale.space_xs())
                .bg(t.colors.bg_tooltip)
                .border_1()
                .border_color(t.colors.border_subtle)
                .rounded(t.radius.sm)
                .text_color(t.colors.text_primary)
                .text_size(t.typography.sm())
                .font_family(t.typography.font_sans)
                .shadow_md()
                .child(text);

            let positioned = match self.placement {
                TooltipPlacement::Bottom => {
                    bubble = bubble.mt(t.scale.tooltip_offset());
                    anchored().snap_to_window().child(bubble)
                }
                TooltipPlacement::Right => {
                    if let Some(bounds) = self.target_bounds.get() {
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .position(point(
                                bounds.right() + t.scale.tooltip_offset(),
                                bounds.top() + t.scale.space_xxs(),
                            ))
                            .snap_to_window()
                            .child(bubble)
                    } else {
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .position_mode(AnchoredPositionMode::Local)
                            .offset(point(
                                t.scale.sidebar_item_size() + t.scale.tooltip_offset(),
                                t.scale.space_xxs(),
                            ))
                            .snap_to_window()
                            .child(bubble)
                    }
                }
                TooltipPlacement::Top => {
                    if let Some(bounds) = self.target_bounds.get() {
                        anchored()
                            .anchor(Anchor::BottomLeft)
                            .position(point(
                                bounds.left(),
                                bounds.top() - t.scale.tooltip_offset(),
                            ))
                            .snap_to_window()
                            .child(bubble)
                    } else {
                        anchored()
                            .anchor(Anchor::BottomLeft)
                            .position_mode(AnchoredPositionMode::Local)
                            .offset(point(Pixels::ZERO, -t.scale.tooltip_offset()))
                            .snap_to_window()
                            .child(bubble)
                    }
                }
            };

            let tooltip_bubble = deferred(positioned);
            root = root.child(tooltip_bubble);
        }

        root
    }
}
