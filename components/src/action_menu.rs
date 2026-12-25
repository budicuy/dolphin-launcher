use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, App, Bounds, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, svg,
};

use crate::focus::{
    FocusCallback, FocusCommand, FocusDirection, FocusHandlerOutcome, FocusNeighbors, FocusNode,
    FocusNodeId, FocusRole, FocusScope, FocusScopeId, ScopeLayer,
};
use crate::tokens::ThemeExt;

/// Action callback invoked when an [`ActionMenuItem`] is selected.
pub type ActionMenuCallback = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Dismiss callback invoked when an [`ActionMenu`] or [`ActionMenuPanel`] closes via
/// outside click, Escape, or Tab.
pub type ActionMenuDismissHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Keyboard navigation callback invoked with `-1` (Up) or `+1` (Down), returning
/// `true` only when the highlighted item actually changed.
pub type ActionMenuNavigateHandler = Rc<dyn Fn(isize, &mut Window, &mut App) -> bool + 'static>;

/// A single actionable item inside an [`ActionMenu`] or [`ActionMenuPanel`].
pub struct ActionMenuItem {
    id: Option<ElementId>,
    label: SharedString,
    icon_path: Option<SharedString>,
    icon_color: Option<Hsla>,
    danger: bool,
    muted: bool,
    divider_before: bool,
    on_select: ActionMenuCallback,
}

impl ActionMenuItem {
    /// Creates a new menu item with a label and selection callback.
    pub fn new(
        label: impl Into<SharedString>,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: None,
            label: label.into(),
            icon_path: None,
            icon_color: None,
            danger: false,
            muted: false,
            divider_before: false,
            on_select: Rc::new(on_select),
        }
    }

    /// Sets an explicit GPUI element id for this item.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets an optional leading SVG icon asset path.
    pub fn icon(mut self, icon_path: impl Into<SharedString>) -> Self {
        self.icon_path = Some(icon_path.into());
        self
    }

    /// Overrides the leading icon color.
    pub fn icon_color(mut self, color: Hsla) -> Self {
        self.icon_color = Some(color);
        self
    }

    /// Styles the item as a destructive danger action.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    /// Styles the item with secondary/muted default text that brightens on hover.
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    /// Renders a horizontal divider directly above this item.
    pub fn divider_before(mut self, divider_before: bool) -> Self {
        self.divider_before = divider_before;
        self
    }
}

/// Computes the GPUI [`Anchor`] and screen-space position for a floating [`ActionMenuPanel`].
pub fn compute_menu_anchor(
    trigger_bounds: Bounds<Pixels>,
    open_upward: bool,
    align_right: bool,
    gap: Pixels,
) -> (Anchor, Point<Pixels>) {
    match (open_upward, align_right) {
        (false, true) => (
            Anchor::TopRight,
            point(trigger_bounds.right(), trigger_bounds.bottom() + gap),
        ),
        (true, true) => (
            Anchor::BottomRight,
            point(trigger_bounds.right(), trigger_bounds.origin.y - gap),
        ),
        (false, false) => (
            Anchor::TopLeft,
            point(trigger_bounds.origin.x, trigger_bounds.bottom() + gap),
        ),
        (true, false) => (
            Anchor::BottomLeft,
            point(trigger_bounds.origin.x, trigger_bounds.origin.y - gap),
        ),
    }
}

/// Reusable floating action menu overlay powered by `anchored().snap_to_window()` +
/// `deferred()`, matching [`crate::SelectDropdown`]'s dismissal and input semantics.
#[derive(IntoElement)]
pub struct ActionMenuPanel {
    id: ElementId,
    anchor: Anchor,
    position: Option<Point<Pixels>>,
    trigger_bounds: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
    width: Option<Pixels>,
    header: Option<SharedString>,
    items: Vec<ActionMenuItem>,
    highlighted_index: Option<usize>,
    show_highlight: bool,
    focus_handle: Option<FocusHandle>,
    on_dismiss: Option<ActionMenuDismissHandler>,
    on_navigate: Option<ActionMenuNavigateHandler>,
    on_confirm: Option<ActionMenuCallback>,
}

impl ActionMenuPanel {
    /// Creates a new floating [`ActionMenuPanel`] anchored at `position`.
    pub fn new(id: impl Into<ElementId>, items: Vec<ActionMenuItem>) -> Self {
        Self {
            id: id.into(),
            anchor: Anchor::TopLeft,
            position: None,
            trigger_bounds: None,
            width: None,
            header: None,
            items,
            highlighted_index: None,
            show_highlight: false,
            focus_handle: None,
            on_dismiss: None,
            on_navigate: None,
            on_confirm: None,
        }
    }

    /// Sets explicit anchor corner and viewport position.
    pub fn anchor_at(mut self, anchor: Anchor, position: Point<Pixels>) -> Self {
        self.anchor = anchor;
        self.position = Some(position);
        self
    }

    /// Sets optional trigger bounds ignored by `on_mouse_down_out` so clicking the trigger
    /// cleanly toggles the menu instead of re-opening immediately.
    pub fn trigger_bounds(mut self, bounds: Rc<Cell<Option<Bounds<Pixels>>>>) -> Self {
        self.trigger_bounds = Some(bounds);
        self
    }

    /// Overrides the menu width (defaults to `t.scale.context_menu_width()`).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    /// Sets an optional muted header rendered above the menu items.
    pub fn header(mut self, header: impl Into<SharedString>) -> Self {
        self.header = Some(header.into());
        self
    }

    /// Highlights the item at `index` when `visible` is true.
    pub fn highlighted_index(mut self, index: Option<usize>, visible: bool) -> Self {
        self.highlighted_index = index;
        self.show_highlight = visible;
        self
    }

    /// Attaches a [`FocusHandle`] so Escape, Tab, Up/Down, and Enter/Space work reliably
    /// regardless of where keyboard focus came from.
    pub fn track_focus(mut self, focus_handle: FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle);
        self
    }

    /// Attaches a callback invoked on outside click, Escape, or Tab.
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// Attaches a keyboard Up/Down navigation callback (`-1` or `+1`), returning `true`
    /// when the highlight actually moved (so boundary no-ops stay silent).
    pub fn on_navigate(
        mut self,
        handler: impl Fn(isize, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_navigate = Some(Rc::new(handler));
        self
    }

    /// Attaches an explicit confirm handler invoked on Enter/Space (otherwise invokes the
    /// highlighted item's `on_select` callback directly).
    pub fn on_confirm(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ActionMenuPanel {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let width = self.width.unwrap_or_else(|| t.scale.context_menu_width());
        let on_dismiss = self.on_dismiss;
        let on_dismiss_key = on_dismiss.clone();
        let panel_on_dismiss = on_dismiss.clone();
        let on_navigate = self.on_navigate;
        let panel_on_navigate = on_navigate.clone();
        let on_confirm = self.on_confirm;
        let panel_on_confirm = on_confirm.clone();
        let trigger_bounds = self.trigger_bounds;
        let highlighted_index = self.highlighted_index;
        let show_highlight = self.show_highlight;
        let menu_id_prefix = self.id.clone();

        let item_callbacks: Vec<ActionMenuCallback> =
            self.items.iter().map(|it| Rc::clone(&it.on_select)).collect();
        let panel_item_callbacks = item_callbacks.clone();

        let mut panel = div()
            .id(self.id)
            .w(width)
            .p(t.scale.pixels(4.0))
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(t.scale.pixels(2.0))
            .when_some(self.focus_handle, |el, fh| el.track_focus(&fh))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_scroll_wheel(|_, _, cx: &mut App| {
                cx.stop_propagation();
            })
            .on_mouse_down_out(move |event: &MouseDownEvent, window, cx| {
                if let Some(ref bounds_cell) = trigger_bounds
                    && bounds_cell
                        .get()
                        .is_some_and(|b| b.contains(&event.position))
                {
                    // Let the trigger button's own click handler toggle open -> closed cleanly.
                    return;
                }
                if let Some(ref dismiss) = on_dismiss {
                    crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Back);
                    dismiss(window, cx);
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        if let Some(ref dismiss) = on_dismiss_key {
                            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Back);
                            dismiss(window, cx);
                        }
                        cx.stop_propagation();
                    }
                    "tab" => {
                        if let Some(ref dismiss) = on_dismiss_key {
                            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Back);
                            dismiss(window, cx);
                        }
                        cx.stop_propagation();
                    }
                    "up" => {
                        if let Some(ref nav) = on_navigate
                            && nav(-1, window, cx)
                        {
                            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Focus);
                        }
                        cx.stop_propagation();
                    }
                    "down" => {
                        if let Some(ref nav) = on_navigate
                            && nav(1, window, cx)
                        {
                            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Focus);
                        }
                        cx.stop_propagation();
                    }
                    "enter" | "space" => {
                        if let Some(ref confirm) = on_confirm {
                            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Confirm);
                            confirm(window, cx);
                        } else if let Some(idx) = highlighted_index
                            && let Some(cb) = item_callbacks.get(idx)
                        {
                            crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Confirm);
                            cb(window, cx);
                        }
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            });

        if let Some(header) = self.header {
            panel = panel.child(
                div()
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xs())
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_muted)
                    .truncate()
                    .child(header),
            );
        }

        for (idx, item) in self.items.into_iter().enumerate() {
            if item.divider_before {
                panel = panel.child(
                    div()
                        .h(t.scale.border_thin())
                        .bg(t.colors.border_divider)
                        .w_full()
                        .my(t.scale.space_xxs()),
                );
            }

            let highlighted = show_highlight && highlighted_index == Some(idx);
            let text_col = if item.danger {
                t.colors.danger
            } else if item.muted && !highlighted {
                t.colors.text_secondary
            } else {
                t.colors.text_primary
            };
            let icon_col = item.icon_color.unwrap_or(text_col);
            let base_bg = if highlighted {
                if item.danger {
                    t.colors.danger_soft
                } else {
                    t.colors.bg_surface
                }
            } else {
                t.colors.transparent
            };
            let hover_bg = if item.danger {
                t.colors.danger_soft
            } else {
                t.colors.bg_surface
            };
            let row_id = item
                .id
                .unwrap_or_else(|| ElementId::Name(format!("{menu_id_prefix}_item_{idx}").into()));
            let on_select = item.on_select;
            let is_muted = item.muted;

            panel = panel.child(
                div()
                    .id(row_id)
                    .w_full()
                    .px(t.scale.space_sm())
                    .py(t.scale.pixels(7.0))
                    .rounded(t.radius.sm)
                    .bg(base_bg)
                    .border_1()
                    .border_color(if highlighted {
                        t.colors.border_focus
                    } else {
                        t.colors.transparent
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .cursor_pointer()
                    .hover(move |s| {
                        let s = s.bg(hover_bg);
                        if is_muted {
                            s.text_color(t.colors.text_primary)
                        } else {
                            s
                        }
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        crate::emit_component_sfx(cx, crate::ComponentSfxEvent::Confirm);
                        on_select(window, cx);
                    })
                    .when_some(item.icon_path, |el, path| {
                        el.child(
                            svg()
                                .path(path)
                                .size(t.scale.icon_sm())
                                .text_color(icon_col),
                        )
                    })
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(text_col)
                            .child(item.label),
                    ),
            );
        }

        let panel_highlighted = highlighted_index;
        let popup_scope_id = FocusScopeId::new(format!("action_menu_{menu_id_prefix}"));
        let popup_scope_close = popup_scope_id.clone();

        let wrapped = FocusScope::new(popup_scope_id, ScopeLayer::Popup, panel).popup_handler(
            Rc::new(move |cmd, window, cx| match cmd {
                FocusCommand::Navigate(FocusDirection::Up) => {
                    if let Some(ref nav) = panel_on_navigate
                        && nav(-1, window, cx)
                    {
                        FocusHandlerOutcome::Consumed(crate::ComponentSfxEvent::Focus)
                    } else {
                        FocusHandlerOutcome::ConsumedSilent
                    }
                }
                FocusCommand::Navigate(FocusDirection::Down) => {
                    if let Some(ref nav) = panel_on_navigate
                        && nav(1, window, cx)
                    {
                        FocusHandlerOutcome::Consumed(crate::ComponentSfxEvent::Focus)
                    } else {
                        FocusHandlerOutcome::ConsumedSilent
                    }
                }
                FocusCommand::Navigate(FocusDirection::Left | FocusDirection::Right)
                | FocusCommand::CycleTab(_) => FocusHandlerOutcome::ConsumedSilent,
                FocusCommand::Activate => {
                    let result = if let Some(ref confirm) = panel_on_confirm {
                        confirm(window, cx);
                        FocusHandlerOutcome::Consumed(crate::ComponentSfxEvent::Confirm)
                    } else if let Some(idx) = panel_highlighted
                        && let Some(cb) = panel_item_callbacks.get(idx)
                    {
                        cb(window, cx);
                        FocusHandlerOutcome::Consumed(crate::ComponentSfxEvent::Confirm)
                    } else {
                        FocusHandlerOutcome::ConsumedSilent
                    };
                    if let Some(_engine) = cx.try_global::<crate::focus::FocusEngine>() {
                        cx.global_mut::<crate::focus::FocusEngine>()
                            .unmount_scope(&popup_scope_close);
                    }
                    result
                }
                FocusCommand::Back => {
                    if let Some(ref dismiss) = panel_on_dismiss {
                        dismiss(window, cx);
                    }
                    if let Some(_engine) = cx.try_global::<crate::focus::FocusEngine>() {
                        cx.global_mut::<crate::focus::FocusEngine>()
                            .unmount_scope(&popup_scope_close);
                    }
                    FocusHandlerOutcome::Consumed(crate::ComponentSfxEvent::Back)
                }
            }),
        );

        let mut anchor = anchored().snap_to_window();
        if let Some(pos) = self.position {
            anchor = anchor.anchor(self.anchor).position(pos);
        }

        deferred(anchor.child(wrapped)).priority(20)
    }
}

/// Reusable trigger + anchored popover [`ActionMenuPanel`] container.
///
/// Captures the trigger's exact screen bounds on prepaint and mounts the menu inside
/// `deferred(anchored().snap_to_window()...)` when `open` is `true`.
#[derive(IntoElement)]
pub struct ActionMenu {
    id: ElementId,
    focus_id: Option<FocusNodeId>,
    neighbors: FocusNeighbors,
    trigger: gpui::AnyElement,
    trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    open: bool,
    open_upward: bool,
    align_right: bool,
    width: Option<Pixels>,
    header: Option<SharedString>,
    items: Vec<ActionMenuItem>,
    highlighted_index: Option<usize>,
    show_highlight: bool,
    focus_handle: Option<FocusHandle>,
    on_open: Option<FocusCallback>,
    on_dismiss: Option<ActionMenuDismissHandler>,
    on_navigate: Option<ActionMenuNavigateHandler>,
    on_confirm: Option<ActionMenuCallback>,
}

impl ActionMenu {
    /// Creates a new [`ActionMenu`] wrapping `trigger` and capturing bounds into `trigger_bounds`.
    pub fn new(
        id: impl Into<ElementId>,
        trigger: impl IntoElement,
        trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        items: Vec<ActionMenuItem>,
    ) -> Self {
        Self {
            id: id.into(),
            focus_id: None,
            neighbors: FocusNeighbors::default(),
            trigger: trigger.into_any_element(),
            trigger_bounds,
            open: false,
            open_upward: false,
            align_right: true,
            width: None,
            header: None,
            items,
            highlighted_index: None,
            show_highlight: false,
            focus_handle: None,
            on_open: None,
            on_dismiss: None,
            on_navigate: None,
            on_confirm: None,
        }
    }

    /// Sets an explicit [`FocusNodeId`] for the menu trigger focus stop.
    pub fn focus_id(mut self, focus_id: impl Into<FocusNodeId>) -> Self {
        self.focus_id = Some(focus_id.into());
        self
    }

    /// Sets explicit directional neighbor overrides for the trigger stop.
    pub fn neighbors(mut self, neighbors: FocusNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    /// Attaches a silent callback invoked when keyboard/gamepad activates the trigger to open.
    pub fn on_open(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    /// Controls whether the floating menu panel is currently open.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Opens the menu above the trigger when `true`, or below when `false`.
    pub fn open_upward(mut self, open_upward: bool) -> Self {
        self.open_upward = open_upward;
        self
    }

    /// Aligns the menu's right edge with the trigger's right edge when `true`.
    pub fn align_right(mut self, align_right: bool) -> Self {
        self.align_right = align_right;
        self
    }

    /// Overrides the menu width (defaults to `t.scale.context_menu_width()`).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    /// Sets an optional muted header above the items.
    pub fn header(mut self, header: impl Into<SharedString>) -> Self {
        self.header = Some(header.into());
        self
    }

    /// Highlights the item at `index` when `visible` is true.
    pub fn highlighted_index(mut self, index: Option<usize>, visible: bool) -> Self {
        self.highlighted_index = index;
        self.show_highlight = visible;
        self
    }

    /// Attaches a [`FocusHandle`] so keyboard dismissal and navigation work reliably.
    pub fn track_focus(mut self, focus_handle: FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle);
        self
    }

    /// Attaches a callback invoked on outside click, Escape, or Tab.
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// Attaches a keyboard Up/Down navigation callback (`-1` or `+1`), returning `true`
    /// when the highlight actually moved (so boundary no-ops stay silent).
    pub fn on_navigate(
        mut self,
        handler: impl Fn(isize, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_navigate = Some(Rc::new(handler));
        self
    }

    /// Attaches an explicit confirm handler invoked on Enter/Space.
    pub fn on_confirm(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ActionMenu {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let bounds_cell = Rc::clone(&self.trigger_bounds);

        let wrap_id = ElementId::Name(format!("{}_wrap", self.id).into());
        let trigger_el = if let Some(focus_id) = self.focus_id {
            let sfx = if self.open {
                Some(crate::ComponentSfxEvent::Back)
            } else {
                Some(crate::ComponentSfxEvent::MenuOpen)
            };
            let activate_cb = if self.open {
                self.on_dismiss.clone()
            } else {
                self.on_open.clone()
            };
            FocusNode::new(focus_id, FocusRole::MenuTrigger, self.trigger)
                .activate_sfx(sfx)
                .neighbors(self.neighbors)
                .on_activate_rc(activate_cb)
                .into_any_element()
        } else {
            self.trigger
        };

        let mut wrap = div()
            .id(wrap_id)
            .relative()
            .on_prepaint(move |info, _, _| {
                bounds_cell.set(Some(info.bounds));
            })
            .child(trigger_el);

        if self.open {
            let mut panel = ActionMenuPanel::new(self.id, self.items)
                .trigger_bounds(Rc::clone(&self.trigger_bounds))
                .highlighted_index(self.highlighted_index, self.show_highlight);

            if let Some(b) = self.trigger_bounds.get() {
                let (anchor, pos) =
                    compute_menu_anchor(b, self.open_upward, self.align_right, t.scale.space_xs());
                panel = panel.anchor_at(anchor, pos);
            }
            if let Some(width) = self.width {
                panel = panel.width(width);
            }
            if let Some(header) = self.header {
                panel = panel.header(header);
            }
            if let Some(fh) = self.focus_handle {
                panel = panel.track_focus(fh);
            }
            if let Some(dismiss) = self.on_dismiss {
                panel.on_dismiss = Some(dismiss);
            }
            if let Some(nav) = self.on_navigate {
                panel.on_navigate = Some(nav);
            }
            if let Some(confirm) = self.on_confirm {
                panel.on_confirm = Some(confirm);
            }

            wrap = wrap.child(panel);
        }

        wrap
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, Bounds, Context, Focusable, QuitMode, Render, WindowOptions, size};

    use super::*;
    use crate::tokens::{DesignTokens, init_design_system};

    #[test]
    fn compute_menu_anchor_positions_all_four_corners() {
        let s = DesignTokens::default().scale;
        let b = Bounds {
            origin: point(s.pixels(100.0), s.pixels(200.0)),
            size: size(s.pixels(28.0), s.pixels(28.0)),
        };
        let gap = s.pixels(4.0);

        let (a, p) = compute_menu_anchor(b, false, true, gap);
        assert_eq!(a, Anchor::TopRight);
        assert_eq!(p, point(s.pixels(128.0), s.pixels(232.0)));

        let (a, p) = compute_menu_anchor(b, true, true, gap);
        assert_eq!(a, Anchor::BottomRight);
        assert_eq!(p, point(s.pixels(128.0), s.pixels(196.0)));

        let (a, p) = compute_menu_anchor(b, false, false, gap);
        assert_eq!(a, Anchor::TopLeft);
        assert_eq!(p, point(s.pixels(100.0), s.pixels(232.0)));

        let (a, p) = compute_menu_anchor(b, true, false, gap);
        assert_eq!(a, Anchor::BottomLeft);
        assert_eq!(p, point(s.pixels(100.0), s.pixels(196.0)));
    }

    #[test]
    fn action_menu_dismisses_on_escape_and_outside_click_and_runs_selected_action() {
        struct Host {
            open: bool,
            highlighted: usize,
            executed: Option<&'static str>,
            focus_handle: FocusHandle,
            trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        }

        impl Focusable for Host {
            fn focus_handle(&self, _cx: &App) -> FocusHandle {
                self.focus_handle.clone()
            }
        }

        impl Render for Host {
            fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let entity = cx.entity();
                let entity_dismiss = entity.clone();
                let entity_nav = entity.clone();
                let entity_a = entity.clone();
                let entity_b = entity.clone();
                let s = DesignTokens::default().scale;
                let trigger = div()
                    .id("host_trigger")
                    .w(s.pixels(28.0))
                    .h(s.pixels(28.0))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open = !this.open;
                        if this.open {
                            window.focus(&this.focus_handle, cx);
                        }
                        cx.notify();
                    }));

                let items = vec![
                    ActionMenuItem::new("First", move |_, cx| {
                        entity_a.update(cx, |this, cx| {
                            this.executed = Some("first");
                            this.open = false;
                            cx.notify();
                        });
                    }),
                    ActionMenuItem::new("Second", move |_, cx| {
                        entity_b.update(cx, |this, cx| {
                            this.executed = Some("second");
                            this.open = false;
                            cx.notify();
                        });
                    })
                    .danger(true),
                ];

                div()
                    .size_full()
                    .flex()
                    .items_start()
                    .justify_start()
                    .p(s.pixels(20.0))
                    .child(
                        ActionMenu::new(
                            "host_menu",
                            trigger,
                            Rc::clone(&self.trigger_bounds),
                            items,
                        )
                        .open(self.open)
                        .highlighted_index(Some(self.highlighted), true)
                        .track_focus(self.focus_handle.clone())
                        .on_dismiss(move |_, cx| {
                            entity_dismiss.update(cx, |this, cx| {
                                this.open = false;
                                cx.notify();
                            });
                        })
                        .on_navigate(move |delta, _, cx| {
                            entity_nav.update(cx, |this, cx| {
                                let count = 2usize;
                                let next =
                                    (this.highlighted as isize + delta).rem_euclid(count as isize)
                                        as usize;
                                let changed = next != this.highlighted;
                                this.highlighted = next;
                                cx.notify();
                                changed
                            })
                        }),
                    )
            }
        }

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx: &mut App| {
                init_design_system(cx);
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        let sfx_events = std::sync::Arc::new(std::sync::Mutex::new(
                            Vec::<crate::ComponentSfxEvent>::new(),
                        ));
                        let sink_events = std::sync::Arc::clone(&sfx_events);
                        crate::register_component_sfx(
                            cx,
                            std::sync::Arc::new(move |ev| {
                                sink_events.lock().unwrap().push(ev);
                            }),
                        );
                        let take_sfx = || {
                            let mut guard = sfx_events.lock().unwrap();
                            std::mem::take(&mut *guard)
                        };

                        let s = DesignTokens::default().scale;
                        let options = WindowOptions {
                            window_bounds: Some(gpui::WindowBounds::Windowed(Bounds::centered(
                                None,
                                size(s.pixels(600.0), s.pixels(400.0)),
                                cx,
                            ))),
                            ..Default::default()
                        };
                        let window = cx
                            .open_window(options, |window, cx| {
                                let host = cx.new(|cx| Host {
                                    open: true,
                                    highlighted: 0,
                                    executed: None,
                                    focus_handle: cx.focus_handle(),
                                    trigger_bounds: Rc::new(Cell::new(None)),
                                });
                                let fh = host.read(cx).focus_handle.clone();
                                window.focus(&fh, cx);
                                host
                            })
                            .expect("open window");

                        let dispatch_key = |cx: &mut App, key: &str| {
                            let any_window: gpui::AnyWindowHandle = window.into();
                            any_window
                                .update(cx, |_root, window, cx| {
                                    window.dispatch_keystroke(
                                        gpui::Keystroke {
                                            modifiers: gpui::Modifiers::default(),
                                            key: key.to_string(),
                                            key_char: None,
                                        },
                                        cx,
                                    );
                                })
                                .expect("dispatch keystroke");
                        };

                        let any_window: gpui::AnyWindowHandle = window.into();
                        let draw_window = |cx: &mut App| {
                            any_window
                                .update(cx, |_root, window, cx| {
                                    let _ = window.draw(cx);
                                })
                                .expect("draw window");
                        };

                        // Draw twice so trigger_bounds is captured and menu is positioned/painted.
                        draw_window(cx);
                        draw_window(cx);

                        // Click outside closes menu.
                        any_window
                            .update(cx, |_root, window, cx| {
                                window.dispatch_event(
                                    gpui::PlatformInput::MouseDown(MouseDownEvent {
                                        button: MouseButton::Left,
                                        position: point(s.pixels(500.0), s.pixels(300.0)),
                                        modifiers: gpui::Modifiers::default(),
                                        click_count: 1,
                                        first_mouse: false,
                                    }),
                                    cx,
                                );
                            })
                            .expect("dispatch mouse down");
                        let is_open = window.read(cx).expect("read host").open;
                        assert!(!is_open, "outside click must dismiss ActionMenu");
                        assert_eq!(take_sfx(), vec![crate::ComponentSfxEvent::Back]);

                        // Reopen and press Escape -> closes menu.
                        let _ = window.update(cx, |host, window, cx| {
                            host.open = true;
                            window.focus(&host.focus_handle, cx);
                            cx.notify();
                        });
                        draw_window(cx);
                        dispatch_key(cx, "escape");
                        let is_open = window.read(cx).expect("read host").open;
                        assert!(!is_open, "Escape must dismiss ActionMenu");
                        assert_eq!(take_sfx(), vec![crate::ComponentSfxEvent::Back]);

                        // Reopen, Down -> Second, Enter -> executes Second and closes menu.
                        let _ = window.update(cx, |host, window, cx| {
                            host.open = true;
                            host.highlighted = 0;
                            window.focus(&host.focus_handle, cx);
                            cx.notify();
                        });
                        draw_window(cx);
                        dispatch_key(cx, "down");
                        dispatch_key(cx, "enter");
                        let host = window.read(cx).expect("read host");
                        assert!(!host.open);
                        assert_eq!(host.executed, Some("second"));
                        assert_eq!(
                            take_sfx(),
                            vec![
                                crate::ComponentSfxEvent::Focus,
                                crate::ComponentSfxEvent::Confirm,
                            ]
                        );

                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
