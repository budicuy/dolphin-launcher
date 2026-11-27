use std::ops::Range;

use gpui::{
    App, AppContext, Bounds, Context, Entity, EntityInputHandler, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, PathPromptOptions, Pixels, Point,
    Render, Styled, UTF16Selection, Window, div,
};

use crate::button::{Button, ButtonTone};
use crate::tokens::ThemeExt;

use super::TextInput;

/// Path input picker composed of text input and native file dialog prompt.
pub struct PathInput {
    pub input: Entity<TextInput>,
    pub pick_directories: bool,
    browse_focus_handle: FocusHandle,
}

impl PathInput {
    /// Creates a new `PathInput`.
    pub fn new(directories_only: bool, cx: &mut Context<Self>) -> Self {
        let input = cx.new(TextInput::new);
        let browse_focus_handle = cx.focus_handle();
        Self {
            input,
            pick_directories: directories_only,
            browse_focus_handle,
        }
    }

    /// Returns the focus handle for the `Browse` button.
    pub fn browse_focus_handle(&self) -> &FocusHandle {
        &self.browse_focus_handle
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let browse_focused = self.browse_focus_handle.is_focused(window);

        div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .w_full()
            .child(div().flex_1().min_w_0().overflow_hidden().child(self.input.clone()))
            .child(
                div()
                    .id("path-input-browse")
                    .flex_shrink_0()
                    .track_focus(&self.browse_focus_handle)
                    .rounded(t.radius.md)
                    .border(t.scale.border_focus())
                    .border_color(if browse_focused {
                        t.colors.border_focus
                    } else {
                        t.colors.transparent
                    })
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                        let key = event.keystroke.key.as_str();
                        if key == "enter" || key == "space" {
                            this.browse(cx);
                        }
                    }))
                    .child(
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

