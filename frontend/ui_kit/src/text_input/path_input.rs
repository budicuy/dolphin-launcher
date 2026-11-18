use std::ops::Range;

use gpui::{
    App, AppContext, Bounds, Context, Entity, EntityInputHandler, FocusHandle, Focusable,
    IntoElement, ParentElement, PathPromptOptions, Pixels, Point, Render, Styled, UTF16Selection,
    Window, div,
};

use crate::button::{Button, ButtonTone};
use crate::tokens::ThemeExt;

use super::TextInput;

/// Path input picker composed of text input and native file dialog prompt.
pub struct PathInput {
    pub input: Entity<TextInput>,
    pub pick_directories: bool,
}

impl PathInput {
    /// Creates a new `PathInput`.
    pub fn new(directories_only: bool, cx: &mut Context<Self>) -> Self {
        let input = cx.new(TextInput::new);
        Self {
            input,
            pick_directories: directories_only,
        }
    }

    /// Reads path string.
    pub fn path<'a>(&'a self, cx: &'a App) -> &'a str {
        self.input.read(cx).text()
    }

    /// Sets path string.
    pub fn set_path(&mut self, path: impl Into<String>, cx: &mut Context<Self>) {
        self.input.update(cx, |ti, cx| {
            ti.set_text(path, cx);
        });
        cx.notify();
    }

    /// Triggers native path prompt dialog via `cx.prompt_for_paths`.
    pub fn browse(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !self.pick_directories,
            directories: self.pick_directories,
            multiple: false,
            prompt: Some("Select Path".into()),
        });

        let input_entity = self.input.clone();
        cx.spawn(async move |_this, cx| {
            if let Some(path_str) = rx
                .await
                .ok()
                .and_then(|res| res.ok())
                .flatten()
                .and_then(|paths| paths.first().map(|p| p.to_string_lossy().to_string()))
            {
                input_entity.update(cx, |ti, cx| {
                    ti.set_text(path_str, cx);
                });
            }
        })
        .detach();
    }
}

impl Focusable for PathInput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl EntityInputHandler for PathInput {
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

impl Render for PathInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();

        div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .w_full()
            .child(div().flex_1().min_w_0().overflow_hidden().child(self.input.clone()))
            .child(
                div().flex_shrink_0().child(
                    Button::new("Browse")
                        .tone(ButtonTone::Secondary)
                        .size(crate::button::ButtonSize::Md)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.browse(cx);
                        })),
                ),
            )
    }
}

