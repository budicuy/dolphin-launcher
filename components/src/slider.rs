use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Bounds, ColorExt, Context, DispatchPhase, FontWeight, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render,
    SharedString, StatefulInteractiveElement, Styled, TouchDragEvent, TouchPhase, Window, canvas,
    div, relative,
};

use crate::focus::{
    FocusEngine, FocusNeighbors, FocusNode, FocusNodeId, FocusRole, is_node_grabbed,
    is_node_visually_focused, sync_pointer_focus,
};
use crate::tokens::focus_glow_shadow;
use crate::{Button, ButtonSize, ButtonTone, ComponentSfxEvent, LocaleExt, ThemeExt};

const SLIDER_STEP_SFX_COOLDOWN: Duration = Duration::from_millis(65);

type SliderChangeHandler = Rc<dyn Fn(u16, &mut Context<SteppedSlider>)>;

/// Reusable stepped slider with `-`/`+` buttons, smooth click/drag track,
/// default tick indicator, percentage readout, and optional reset button.
pub struct SteppedSlider {
    id_prefix: SharedString,
    focus_id: Option<FocusNodeId>,
    neighbors: FocusNeighbors,
    min: u16,
    max: u16,
    step: u16,
    default_value: u16,
    value: u16,
    preview_value: Option<u16>,
    dragging: bool,
    last_step_sfx_at: Option<Instant>,
    track_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub on_change: Option<SliderChangeHandler>,
}

impl SteppedSlider {
    /// Creates a new `SteppedSlider` with clamped, step-snapped initial value.
    pub fn new(
        id_prefix: impl Into<SharedString>,
        min: u16,
        max: u16,
        step: u16,
        default_value: u16,
        initial_value: u16,
    ) -> Self {
        let step = step.max(1);
        let max = max.max(min);
        let snapped_default = Self::snap_for(min, max, step, default_value);
        let snapped_initial = Self::snap_for(min, max, step, initial_value);
        Self {
            id_prefix: id_prefix.into(),
            focus_id: None,
            neighbors: FocusNeighbors::default(),
            min,
            max,
            step,
            default_value: snapped_default,
            value: snapped_initial,
            preview_value: None,
            dragging: false,
            last_step_sfx_at: None,
            track_bounds: Rc::new(Cell::new(None)),
            on_change: None,
        }
    }

    /// Sets an explicit [`FocusNodeId`] for the slider track focus stop.
    pub fn focus_id(mut self, focus_id: impl Into<FocusNodeId>) -> Self {
        self.focus_id = Some(focus_id.into());
        self
    }

    /// Sets explicit directional neighbor overrides.
    pub fn neighbors(mut self, neighbors: FocusNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    /// Returns `true` and records `now` if at least `65ms` passed since the last slider step SFX.
    pub fn can_emit_step_sfx(&mut self, now: Instant) -> bool {
        if self
            .last_step_sfx_at
            .is_some_and(|prev| now.saturating_duration_since(prev) < SLIDER_STEP_SFX_COOLDOWN)
        {
            return false;
        }
        self.last_step_sfx_at = Some(now);
        true
    }

    fn emit_step_sfx_throttled(&mut self, cx: &gpui::App) {
        if self.can_emit_step_sfx(Instant::now()) {
            crate::emit_component_sfx(cx, ComponentSfxEvent::Focus);
        }
    }

    /// Attaches a callback invoked whenever the user commits a new stepped value.
    pub fn on_change(mut self, handler: impl Fn(u16, &mut Context<Self>) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Snaps `raw` into `[min, max]` aligned to `step`.
    pub const fn snap_for(min: u16, max: u16, step: u16, raw: u16) -> u16 {
        let step = if step == 0 { 1 } else { step };
        let clamped = if raw < min {
            min
        } else if raw > max {
            max
        } else {
            raw
        };
        let offset = clamped - min;
        let steps = (offset + step / 2) / step;
        let snapped = min.saturating_add(steps.saturating_mul(step));
        if snapped > max { max } else { snapped }
    }

    /// Computes a stepped value from a normalized `0.0..=1.0` ratio along the track.
    pub fn value_from_ratio(&self, ratio: f32) -> u16 {
        let clamped_ratio = ratio.clamp(0.0, 1.0);
        let span = f32::from(self.max.saturating_sub(self.min));
        let raw = f32::from(self.min) + clamped_ratio * span;
        Self::snap_for(self.min, self.max, self.step, raw.round() as u16)
    }

    /// Normalized `0.0..=1.0` position for a given value.
    pub fn ratio_for_value(&self, val: u16) -> f32 {
        let span = self.max.saturating_sub(self.min);
        if span == 0 {
            return 0.0;
        }
        let clamped = val.clamp(self.min, self.max);
        f32::from(clamped - self.min) / f32::from(span)
    }

    /// Currently displayed value (live drag preview if dragging, else committed value).
    pub const fn display_value(&self) -> u16 {
        match self.preview_value {
            Some(v) => v,
            None => self.value,
        }
    }

    /// Committed value.
    pub const fn value(&self) -> u16 {
        self.value
    }

    /// Programmatically syncs the slider's value without invoking `on_change`.
    pub fn set_value(&mut self, value: u16, cx: &mut Context<Self>) {
        let snapped = Self::snap_for(self.min, self.max, self.step, value);
        if self.value != snapped || (!self.dragging && self.preview_value.is_some()) {
            self.value = snapped;
            if !self.dragging {
                self.preview_value = None;
            }
            cx.notify();
        }
    }

    /// Steps the committed value by `delta_steps` and notifies `on_change`.
    pub fn step_by(&mut self, delta_steps: i16, cx: &mut Context<Self>) {
        let next_i32 =
            i32::from(self.value) + i32::from(delta_steps) * i32::from(self.step);
        let clamped = next_i32.clamp(i32::from(self.min), i32::from(self.max)) as u16;
        self.commit_value(clamped, cx);
    }

    /// Resets the committed value back to `default_value` and notifies `on_change`.
    pub fn reset_to_default(&mut self, cx: &mut Context<Self>) {
        self.commit_value(self.default_value, cx);
    }

    fn value_at_position(&self, x: Pixels) -> Option<u16> {
        let bounds = self.track_bounds.get()?;
        let width: f32 = bounds.size.width.into();
        if width <= 1.0 {
            return None;
        }
        let origin_x: f32 = bounds.origin.x.into();
        let cursor_x: f32 = x.into();
        let ratio = ((cursor_x - origin_x) / width).clamp(0.0, 1.0);
        Some(self.value_from_ratio(ratio))
    }

    fn commit_value(&mut self, raw: u16, cx: &mut Context<Self>) {
        let snapped = Self::snap_for(self.min, self.max, self.step, raw);
        let changed = self.value != snapped;
        self.value = snapped;
        self.preview_value = None;
        self.dragging = false;
        if changed && let Some(handler) = self.on_change.clone() {
            handler(snapped, cx);
        }
        cx.notify();
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        let target = self.preview_value.unwrap_or(self.value);
        self.commit_value(target, cx);
    }

    fn cancel_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging || self.preview_value.is_some() {
            self.dragging = false;
            self.preview_value = None;
            cx.notify();
        }
    }

    /// Handles a GPUI `TouchDragEvent` claimed on the slider track so touchscreen users can
    /// smoothly scrub the slider without the parent scroll container hijacking horizontal drags.
    fn handle_touch_drag(
        &mut self,
        event: &TouchDragEvent,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.phase {
            TouchPhase::Started => {
                if !bounds.contains(&event.position) {
                    return;
                }
                window.prevent_default();
                self.track_bounds.set(Some(bounds));
                self.dragging = true;
                if let Some(v) = self.value_at_position(event.position.x) {
                    let changed = self.display_value() != v;
                    self.preview_value = Some(v);
                    if changed {
                        self.emit_step_sfx_throttled(cx);
                    }
                }
                cx.notify();
            }
            TouchPhase::Moved => {
                if !self.dragging {
                    return;
                }
                self.track_bounds.set(Some(bounds));
                if let Some(v) = self.value_at_position(event.position.x)
                    && self.preview_value != Some(v)
                {
                    self.preview_value = Some(v);
                    self.emit_step_sfx_throttled(cx);
                    cx.notify();
                }
            }
            TouchPhase::Ended => {
                if !self.dragging {
                    return;
                }
                self.track_bounds.set(Some(bounds));
                if let Some(v) = self.value_at_position(event.position.x) {
                    self.preview_value = Some(v);
                }
                self.finish_drag(cx);
            }
            TouchPhase::Cancelled => {
                self.cancel_drag(cx);
            }
        }
    }
}

impl Render for SteppedSlider {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let shown = self.display_value();
        let fill_ratio = self.ratio_for_value(shown);
        let default_ratio = self.ratio_for_value(self.default_value);
        let can_dec = shown > self.min;
        let can_inc = shown < self.max;
        let show_reset = shown != self.default_value;
        let bounds_cell = Rc::clone(&self.track_bounds);
        let thumb_size = t.scale.slider_thumb_size();
        let half_thumb = thumb_size * 0.5;
        let tick_w = t.scale.slider_tick_width();
        let half_tick_w = tick_w * 0.5;

        let track_id = SharedString::from(format!("{}_track", self.id_prefix));
        let focus_id = self
            .focus_id
            .clone()
            .unwrap_or_else(|| FocusNodeId::new(track_id.clone()));
        let visually_focused = is_node_visually_focused(cx, &focus_id);
        let grabbed = is_node_grabbed(cx, &focus_id);
        let dec_id = SharedString::from(format!("{}_dec", self.id_prefix));
        let inc_id = SharedString::from(format!("{}_inc", self.id_prefix));
        let reset_id = SharedString::from(format!("{}_reset", self.id_prefix));

        let slider_weak = cx.entity().downgrade();
        let touch_drag_layer = canvas(
            |_, _, _| {},
            move |bounds, _, window, _cx| {
                let slider_weak = slider_weak.clone();
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let _ = slider_weak.update(cx, |this, cx| {
                        this.handle_touch_drag(event, bounds, window, cx);
                    });
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full();

        let track_click_id = focus_id.clone();
        let mut track = div()
            .id(track_id)
            .flex_1()
            .min_w_0()
            .h(t.scale.slider_hit_height())
            .px(t.scale.space_xs())
            .rounded(t.radius.md)
            .flex()
            .items_center()
            .relative()
            .cursor_pointer()
            .on_prepaint(move |info, _window, _cx| {
                bounds_cell.set(Some(info.bounds));
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    let _ = sync_pointer_focus(cx, &track_click_id);
                    this.dragging = true;
                    if let Some(v) = this.value_at_position(event.position.x) {
                        let changed = this.display_value() != v;
                        this.preview_value = Some(v);
                        if changed {
                            this.emit_step_sfx_throttled(cx);
                        }
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                if !this.dragging {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    this.finish_drag(cx);
                    return;
                }
                if let Some(v) = this.value_at_position(event.position.x)
                    && this.preview_value != Some(v)
                {
                    this.preview_value = Some(v);
                    this.emit_step_sfx_throttled(cx);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _window, cx| {
                    if let Some(v) = this.value_at_position(event.position.x) {
                        this.preview_value = Some(v);
                    }
                    this.finish_drag(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    this.finish_drag(cx);
                }),
            )
            .child(touch_drag_layer)
            // Track rail background
            .child(
                div()
                    .w_full()
                    .h(t.scale.slider_track_height())
                    .rounded(t.radius.full)
                    .bg(t.colors.bg_input)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(fill_ratio))
                            .rounded(t.radius.full)
                            .bg(t.colors.accent_primary),
                    ),
            )
            // Subtle 100% default tick mark
            .child(
                div()
                    .absolute()
                    .left(relative(default_ratio))
                    .ml(-half_tick_w)
                    .w(tick_w)
                    .h(t.scale.slider_tick_height())
                    .rounded(t.radius.full)
                    .bg(t.colors.text_muted.opacity(0.45)),
            )
            // Circular thumb knob
            .child(
                div()
                    .absolute()
                    .left(relative(fill_ratio))
                    .ml(-half_thumb)
                    .size(thumb_size)
                    .rounded(t.radius.full)
                    .bg(if self.dragging || grabbed {
                        t.colors.accent_hover
                    } else {
                        t.colors.accent_primary
                    })
                    .border_2()
                    .border_color(t.colors.text_on_accent),
            );

        if grabbed {
            track = track
                .bg(t.colors.bg_surface_elevated)
                .border(t.scale.border_focus())
                .border_color(t.colors.accent_primary)
                .shadow(focus_glow_shadow(&t));
        } else if visually_focused {
            track = track
                .bg(t.colors.bg_surface)
                .border(t.scale.border_focus())
                .border_color(t.colors.border_focus)
                .shadow(focus_glow_shadow(&t));
        }

        let slider_weak_adjust = cx.entity().downgrade();
        let track_node = FocusNode::new(focus_id, FocusRole::Slider, track)
            .neighbors(self.neighbors.clone())
            .on_adjust(Rc::new(move |delta, _window, cx| {
                slider_weak_adjust
                    .update(cx, |this, cx| {
                        let prev = this.value();
                        this.step_by(i16::from(delta), cx);
                        this.value() != prev
                    })
                    .unwrap_or(false)
            }));

        let _ = FocusEngine::new;
        let mut row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .child(
                Button::new("−")
                    .id(dec_id)
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .navigable(false)
                    .disabled(!can_dec)
                    .sfx(Some(ComponentSfxEvent::Focus))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.step_by(-1, cx);
                    })),
            )
            .child(track_node)
            .child(
                Button::new("+")
                    .id(inc_id)
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .navigable(false)
                    .disabled(!can_inc)
                    .sfx(Some(ComponentSfxEvent::Focus))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.step_by(1, cx);
                    })),
            )
            .child(
                div()
                    .min_w(t.scale.slider_value_min_width())
                    .flex_shrink_0()
                    .text_size(t.typography.sm())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if self.dragging || grabbed {
                        t.colors.accent_primary
                    } else {
                        t.colors.text_primary
                    })
                    .flex()
                    .justify_end()
                    .child(format!("{shown}%")),
            );

        if show_reset {
            let weak_reset = cx.entity().downgrade();
            row = row.child(
                Button::new(cx.tr("common.reset"))
                    .id(reset_id.clone())
                    .focus_id(reset_id)
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .on_activate(move |_, cx| {
                        let _ = weak_reset.update(cx, |this, cx| {
                            this.reset_to_default(cx);
                        });
                    }),
            );
        }

        row
    }
}

#[cfg(test)]
mod tests {
    use super::SteppedSlider;

    #[test]
    fn snap_and_ratio_cover_full_50_to_200_range_in_5_percent_steps() {
        let slider = SteppedSlider::new("test", 50, 200, 5, 100, 100);
        assert_eq!(slider.value(), 100);
        assert_eq!(slider.value_from_ratio(0.0), 50);
        assert_eq!(slider.value_from_ratio(1.0), 200);
        assert_eq!(slider.value_from_ratio(1.0 / 3.0), 100);
        assert_eq!(slider.value_from_ratio(-0.5), 50);
        assert_eq!(slider.value_from_ratio(1.5), 200);
        assert!((slider.ratio_for_value(50) - 0.0).abs() < 1e-4);
        assert!((slider.ratio_for_value(100) - (1.0 / 3.0)).abs() < 1e-4);
        assert!((slider.ratio_for_value(200) - 1.0).abs() < 1e-4);
        assert_eq!(SteppedSlider::snap_for(50, 200, 5, 102), 100);
        assert_eq!(SteppedSlider::snap_for(50, 200, 5, 103), 105);
        assert_eq!(SteppedSlider::snap_for(50, 200, 5, 10), 50);
        assert_eq!(SteppedSlider::snap_for(50, 200, 5, 250), 200);
    }
}
