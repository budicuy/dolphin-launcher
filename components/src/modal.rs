use std::rc::Rc;

use gpui::{
    Animation, AnimationExt, AnyElement, App, ElementId, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, Window, div, ease_out_quint, svg,
};

use crate::focus::FocusScrollArea;
use crate::tokens::ThemeExt;

/// Close callback handler type for modals.
pub type ModalCloseHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Full-screen backdrop overlay providing click-outside dismiss, pointer blocking, and Esc key capture.
#[derive(IntoElement)]
pub struct ModalBackdrop {
    id: Option<ElementId>,
    child: AnyElement,
    on_close: Option<ModalCloseHandler>,
}

impl ModalBackdrop {
    /// Creates a new `ModalBackdrop` enclosing modal content.
    pub fn new(child: impl IntoElement) -> Self {
        Self {
            id: None,
            child: child.into_any_element(),
            on_close: None,
        }
    }

    /// Sets explicit element id.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Attaches close callback triggered by click-outside or fallback Esc key press when no
    /// `FocusEngine` modal/dialog/popup scope is active above the backdrop.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ModalBackdrop {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = *cx.tokens();
        let scale = t.scale;

        let backdrop_id = self.id.unwrap_or_else(|| ElementId::Name("modal_backdrop".into()));
        let mut backdrop = div()
            .id(backdrop_id)
            .absolute()
            .inset_0()
            .size_full()
            .pt(t.scale.control_height_lg() + t.scale.space_lg())
            .pb(t.scale.space_lg())
            .px(t.scale.space_lg())
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.colors.bg_overlay_dim)
            // Block all mouse interactions from penetrating underlying views
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            });

        if let Some(on_close) = self.on_close {
            let on_close_click = on_close.clone();
            let on_close_esc = on_close;

            backdrop = backdrop
                .on_click(move |_, window, cx| {
                    on_close_click(window, cx);
                })
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    // Defer Escape to FocusEngine whenever a Modal or higher scope is mounted so
                    // nested confirmation dialogs, dropdowns, and scoped dismiss handlers run first.
                    let handled_by_focus_engine = cx
                        .try_global::<crate::focus::FocusEngine>()
                        .and_then(|e| e.top_scope_layer())
                        .is_some_and(|layer| layer >= crate::focus::ScopeLayer::Modal);
                    if event.keystroke.key == "escape" && !handled_by_focus_engine {
                        on_close_esc(window, cx);
                        cx.stop_propagation();
                    }
                });
        }

        // Inner modal container: intercepts clicks so only clicks on outer backdrop trigger dismiss
        let inner_shield = div()
            .id("modal_inner_shield")
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(self.child)
            .with_animation(
                "modal_card_enter",
                Animation::new(t.motion.normal()).with_easing(ease_out_quint()),
                move |el, delta| {
                    el.opacity(delta)
                        .mt(scale.pixels((1.0 - delta) * scale.space_lg_px))
                },
            );

        backdrop.child(inner_shield).with_animation(
            "modal_backdrop_enter",
            Animation::new(t.motion.normal()).with_easing(ease_out_quint()),
            |el, delta| el.opacity(delta),
        )
    }
}

/// Standardized framed modal card with header, close button, body, and optional footer.
#[derive(IntoElement)]
pub struct PopupFrame {
    title: SharedString,
    custom_header: Option<AnyElement>,
    body: AnyElement,
    footer: Option<AnyElement>,
    on_close: Option<ModalCloseHandler>,
    max_width: Option<Pixels>,
    body_scroll: Option<gpui::ScrollHandle>,
}

impl PopupFrame {
    /// Creates a new `PopupFrame` with title and body element.
    pub fn new(title: impl Into<SharedString>, body: impl IntoElement) -> Self {
        Self {
            title: title.into(),
            custom_header: None,
            body: body.into_any_element(),
            footer: None,
            on_close: None,
            max_width: None,
            body_scroll: None,
        }
    }

    /// Replaces the default plain title bar with a custom header element (e.g. hero banner).
    /// When `on_close` is also set, the close button is rendered cleanly in the top-right corner.
    pub fn custom_header(mut self, header: impl IntoElement) -> Self {
        self.custom_header = Some(header.into_any_element());
        self
    }

    /// Attaches an external `ScrollHandle` to the scrollable body container.
    pub fn body_scroll(mut self, handle: gpui::ScrollHandle) -> Self {
        self.body_scroll = Some(handle);
        self
    }

    /// Sets optional modal footer action row.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    /// Attaches close callback triggered by the header close button.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Overrides maximum width of the modal card.
    pub fn max_width(mut self, max_width: Pixels) -> Self {
        self.max_width = Some(max_width);
        self
    }
}

impl RenderOnce for PopupFrame {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let max_w = self.max_width.unwrap_or(t.scale.modal_max_width());

        let header = if let Some(custom_header) = self.custom_header {
            let mut wrapper = div()
                .relative()
                .w_full()
                .flex_shrink_0()
                .child(custom_header);
            if let Some(on_close) = self.on_close {
                wrapper = wrapper.child(
                    div()
                        .absolute()
                        .top(t.scale.space_md())
                        .right(t.scale.space_md())
                        .child(
                            div()
                                .id("popup_frame_close_btn")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(t.scale.control_height_sm())
                                .rounded(t.radius.sm)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.colors.bg_surface_hover))
                                .on_click(move |_, window, cx| {
                                    on_close(window, cx);
                                })
                                .child(
                                    svg()
                                        .path("icons/x.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_primary),
                                ),
                        ),
                );
            }
            wrapper
        } else {
            let mut header = div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .h(t.scale.modal_header_height())
                .px(t.scale.space_lg())
                .border_b_1()
                .border_color(t.colors.border_divider)
                .child(
                    div()
                        .font_family(t.typography.font_sans)
                        .text_size(t.typography.title())
                        .text_color(t.colors.text_primary)
                        .child(self.title),
                );

            if let Some(on_close) = self.on_close {
                header = header.child(
                    div()
                        .id("popup_frame_close_btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(t.scale.control_height_sm())
                        .rounded(t.radius.sm)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.colors.bg_surface_hover))
                        .on_click(move |_, window, cx| {
                            on_close(window, cx);
                        })
                        .child(
                            svg()
                                .path("icons/x.svg")
                                .size(t.scale.icon_sm())
                                .text_color(t.colors.text_secondary),
                        ),
                );
            }
            header
        };

        let body_container = if let Some(handle) = self.body_scroll {
            FocusScrollArea::new("popup_frame_body", handle)
                .p(t.scale.space_lg())
                .min_h_0()
                .flex_shrink(1.0)
                .child(self.body)
                .into_any_element()
        } else {
            div()
                .id("popup_frame_body")
                .p(t.scale.space_lg())
                .min_h_0()
                .flex_shrink(1.0)
                .overflow_y_scroll()
                .child(self.body)
                .into_any_element()
        };

        let mut frame = div()
            .w(max_w)
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(t.colors.bg_modal)
            .border_1()
            .border_color(t.colors.border_strong)
            .rounded(t.radius.lg)
            .shadow_xl()
            .child(header)
            .child(body_container);

        if let Some(footer) = self.footer {
            let footer_row = div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_end()
                .gap(t.scale.space_sm())
                .px(t.scale.space_lg())
                .py(t.scale.space_md())
                .border_t_1()
                .border_color(t.colors.border_divider)
                .child(footer);

            frame = frame.child(footer_row);
        }

        frame
    }
}
