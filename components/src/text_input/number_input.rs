use std::ops::Range;

use gpui::{
    App, AppContext, Bounds, Context, Entity, EntityInputHandler, FocusHandle, Focusable,
    IntoElement, ParentElement, Pixels, Point, Render, Styled, UTF16Selection, Window, div,
};

use crate::button::{Button, ButtonTone};
use crate::tokens::ThemeExt;

use super::TextInput;

/// Numerical input with range clamping and step buttons.
pub struct NumberInput {
    pub input: Entity<TextInput>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
}

impl NumberInput {
    /// Creates a `NumberInput` initialized with initial value and optional bounds.
    pub fn new(
        initial_value: f64,
        min: Option<f64>,
        max: Option<f64>,
        step: f64,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.buffer.set_text(format_num(initial_value));
            ti
        });

        Self {
            input,
            min,
            max,
            step,
        }
    }

    /// Reads numeric value parsed from the inner text input.
    pub fn value(&self, cx: &App) -> f64 {
        self.input
            .read(cx)
            .text()
            .trim()
            .parse::<f64>()
            .unwrap_or(0.0)
    }

    /// Sets numeric value, clamping to bounds.
    pub fn set_value(&mut self, val: f64, cx: &mut Context<Self>) {
        let clamped = clamp_num(val, self.min, self.max);
        self.input.update(cx, |ti, cx| {
            ti.set_text(format_num(clamped), cx);
        });
        cx.notify();
    }

    /// Increments by step.
    pub fn step_up(&mut self, cx: &mut Context<Self>) {
        let current = self.input.read(cx).text().parse::<f64>().unwrap_or(0.0);
        self.set_value(current + self.step, cx);
    }

    /// Decrements by step.
    pub fn step_down(&mut self, cx: &mut Context<Self>) {
        let current = self.input.read(cx).text().parse::<f64>().unwrap_or(0.0);
        self.set_value(current - self.step, cx);
    }
}

impl Focusable for NumberInput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl EntityInputHandler for NumberInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.input
            .update(cx, |ti, cx| ti.text_for_range(range, adjusted_range, window, cx))
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.input.update(cx, |ti, cx| {
            ti.selected_text_range(ignore_disabled_input, window, cx)
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |ti, cx| ti.unmark_text(window, cx));
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input
            .update(cx, |ti, cx| ti.replace_text_in_range(range, text, window, cx));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input.update(cx, |ti, cx| {
            ti.replace_and_mark_text_in_range(range, new_text, new_selected_range, window, cx);
        });
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.input
            .update(cx, |ti, cx| ti.bounds_for_range(range, element_bounds, window, cx))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.input
            .update(cx, |ti, cx| ti.character_index_for_point(point, window, cx))
    }
}

impl Render for NumberInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();

        div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(self.input.clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        Button::new("+")
                            .tone(ButtonTone::Secondary)
                            .size(crate::button::ButtonSize::Sm)
                            .navigable(false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.step_up(cx);
                            })),
                    )
                    .child(
                        Button::new("-")
                            .tone(ButtonTone::Secondary)
                            .size(crate::button::ButtonSize::Sm)
                            .navigable(false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.step_down(cx);
                            })),
                    ),
            )
    }
}


fn format_num(val: f64) -> String {
    if val.fract() == 0.0 {
        format!("{val:.0}")
    } else {
        format!("{val}")
    }
}

fn clamp_num(val: f64, min: Option<f64>, max: Option<f64>) -> f64 {
    let mut result = val;
    if let Some(min_val) = min.filter(|&m| result < m) {
        result = min_val;
    }
    if let Some(max_val) = max.filter(|&m| result > m) {
        result = max_val;
    }
    result
}

