use std::time::Duration;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseExitEvent, MouseMoveEvent,
    ParentElement, Render, SharedString, Styled, Task, Window, anchored, deferred, div,
};

use crate::tokens::ThemeExt;

/// Floating tooltip container with hover debounce delay and `.anchored().deferred()` rendering.
pub struct TooltipWrapper {
    content: Option<AnyElement>,
    tooltip_text: SharedString,
    is_hovered: bool,
    is_visible: bool,
    debounce_task: Option<Task<()>>,
}

impl TooltipWrapper {
    /// Creates a new `TooltipWrapper` wrapping an element.
    pub fn new(content: impl IntoElement, tooltip_text: impl Into<SharedString>) -> Self {
        Self {
            content: Some(content.into_any_element()),
            tooltip_text: tooltip_text.into(),
            is_hovered: false,
            is_visible: false,
            debounce_task: None,
        }
    }

    /// Sets inner content.
    pub fn set_content(&mut self, content: impl IntoElement, cx: &mut Context<Self>) {
        self.content = Some(content.into_any_element());
        cx.notify();
    }

    /// Sets tooltip text.
    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.tooltip_text = text.into();
        cx.notify();
    }
}

impl Render for TooltipWrapper {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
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

        if let Some(content) = self.content.take() {
            root = root.child(content);
        }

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
