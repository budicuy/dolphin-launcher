use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, CursorStyle, DispatchPhase, ElementId, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, RenderOnce, ScrollHandle, StatefulInteractiveElement,
    Styled, Window, div, point,
};

use crate::tokens::ThemeExt;

/// Shared pointer-drag state used across frames by `GrabScrollContainer`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GrabDragState {
    pub pressed: bool,
    pub dragging: bool,
    pub anchor_y: f32,
    pub start_offset_y: f32,
}

/// Clamps a vertical GPUI scroll offset to `[-max_offset_y, 0.0]`.
pub fn clamp_scroll_y(offset_y: f32, max_offset_y: f32) -> f32 {
    if !max_offset_y.is_finite() || !offset_y.is_finite() || max_offset_y <= 0.0 {
        return 0.0;
    }
    offset_y.clamp(-max_offset_y, 0.0)
}

/// Returns `true` when vertical pointer movement reaches the grab-drag threshold.
pub fn exceeds_drag_threshold(delta_y: f32, threshold_px: f32) -> bool {
    delta_y.is_finite() && threshold_px.is_finite() && delta_y.abs() >= threshold_px.max(0.0)
}

/// Vertically scrollable container supporting mouse wheel and grab-drag without any scrollbar.
#[derive(IntoElement)]
pub struct GrabScrollContainer {
    id: ElementId,
    handle: ScrollHandle,
    drag_state: Rc<RefCell<GrabDragState>>,
    max_height: Option<Pixels>,
    children: Vec<AnyElement>,
}

impl GrabScrollContainer {
    /// Creates a new scrollbar-free container bound to an external `ScrollHandle` and `GrabDragState`.
    pub fn new(
        id: impl Into<ElementId>,
        handle: ScrollHandle,
        drag_state: Rc<RefCell<GrabDragState>>,
    ) -> Self {
        Self {
            id: id.into(),
            handle,
            drag_state,
            max_height: None,
            children: Vec::new(),
        }
    }

    /// Limits the container height so overflowing content becomes wheel- and drag-scrollable.
    pub fn max_height(mut self, height: Pixels) -> Self {
        self.max_height = Some(height);
        self
    }

    /// Appends a single child element inside the scroll container.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    /// Appends multiple child elements inside the scroll container.
    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        for child in children {
            self.children.push(child.into_any_element());
        }
        self
    }
}

impl RenderOnce for GrabScrollContainer {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = cx.tokens().scale;
        let threshold_px = scale.toast_drag_threshold_px;

        let is_scrollable = self.handle.max_offset().y > Pixels::ZERO;
        let is_dragging = self.drag_state.borrow().dragging;

        let mut container = div()
            .id(self.id)
            .w_full()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.handle);

        if let Some(max_h) = self.max_height {
            container = container.max_h(max_h);
        }

        if is_dragging {
            container = container.cursor(CursorStyle::ClosedHand);
        } else if is_scrollable {
            container = container.cursor(CursorStyle::OpenHand);
        }

        let down_handle = self.handle.clone();
        let down_state = Rc::clone(&self.drag_state);
        container = container.on_mouse_down(MouseButton::Left, move |event, _, _| {
            let mut state = down_state.borrow_mut();
            state.pressed = true;
            state.dragging = false;
            state.anchor_y = f32::from(event.position.y);
            state.start_offset_y = f32::from(down_handle.offset().y);
        });

        let move_handle = self.handle.clone();
        let move_state = Rc::clone(&self.drag_state);
        container = container.on_mouse_move_all(move |event, phase, _, window, _| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let mut state = move_state.borrow_mut();
            if !state.pressed {
                return;
            }
            if event.pressed_button != Some(MouseButton::Left) {
                state.pressed = false;
                state.dragging = false;
                return;
            }

            let delta_y = f32::from(event.position.y) - state.anchor_y;
            if !state.dragging {
                if !exceeds_drag_threshold(delta_y, threshold_px) {
                    return;
                }
                state.dragging = true;
            }

            let max_offset_y = f32::from(move_handle.max_offset().y);
            let clamped = clamp_scroll_y(state.start_offset_y + delta_y, max_offset_y);
            let current_x = move_handle.offset().x;
            move_handle.set_offset(point(current_x, scale.pixels(clamped)));
            window.refresh();
        });

        let up_state = Rc::clone(&self.drag_state);
        container = container.on_mouse_up_all(move |event, phase, _, _, _| {
            if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                return;
            }
            let mut state = up_state.borrow_mut();
            state.pressed = false;
            state.dragging = false;
        });

        container.children(self.children)
    }
}
