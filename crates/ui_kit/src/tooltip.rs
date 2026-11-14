use std::time::Duration;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseExitEvent, MouseMoveEvent,
    ParentElement, Render, SharedString, Styled, Task, Window, anchored, deferred, div,
};

use crate::tokens::ThemeExt;

/// Reusable content builder callback for `TooltipWrapper`.
pub type TooltipContentBuilder =
    Box<dyn Fn(&mut Window, &mut Context<TooltipWrapper>) -> AnyElement + 'static>;

/// Floating tooltip container with hover debounce delay and `.anchored().deferred()` rendering.
pub struct TooltipWrapper {
    content_builder: TooltipContentBuilder,
    tooltip_text: SharedString,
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
            is_hovered: false,
            is_visible: false,
            debounce_task: None,
        }
    }

    /// Convenience constructor when wrapping a cloneable element.
    pub fn for_element<E: IntoElement + Clone + 'static>(
        element: E,
        tooltip_text: impl Into<SharedString>,
    ) -> Self {
        Self::new(move |_window, _cx| element.clone(), tooltip_text)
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

    /// Sets tooltip text.
    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.tooltip_text = text.into();
        cx.notify();
    }

    /// Returns whether the tooltip bubble is currently visible.
    pub fn is_visible(&self) -> bool {
        self.is_visible
    }

    /// Returns whether the wrapped element is currently hovered.
    pub fn is_hovered(&self) -> bool {
        self.is_hovered
    }
}

impl Render for TooltipWrapper {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let debounce_ms = t.motion.fast_ms;
        let is_visible = self.is_visible;
        let text = self.tooltip_text.clone();

        let mut root = div()
            .id("tooltip_wrapper")
            .relative()
            .on_mouse_move(cx.listener(move |this, _event: &MouseMoveEvent, _, cx| {
                if !this.is_hovered {
                    this.is_hovered = true;
                    this.debounce_task = Some(cx.spawn(async move |entity, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(debounce_ms))
                            .await;
                        let _ = entity.update(cx, |view, cx| {
                            if view.is_hovered {
                                view.is_visible = true;
                                cx.notify();
                            }
                        });
                    }));
                }
            }))
            .on_mouse_exit(cx.listener(|this, _event: &MouseExitEvent, _, cx| {
                this.is_hovered = false;
                this.is_visible = false;
                this.debounce_task = None;
                cx.notify();
            }));

        // Render content via reusable builder so child is never lost on subsequent re-renders
        let child = (self.content_builder)(window, cx);
        root = root.child(child);

        if is_visible && !text.is_empty() {
            let tooltip_bubble = deferred(
                anchored()
                    .snap_to_window()
                    .child(
                        div()
                            .mt(t.scale.tooltip_offset())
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
                            .child(text),
                    ),
            );

            root = root.child(tooltip_bubble);
        }

        root
    }
}
