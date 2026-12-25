use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Bounds, Context, Entity, EntityInputHandler, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, PathPromptOptions, Pixels, Point,
    Render, StatefulInteractiveElement, Styled, UTF16Selection, Window, div,
};

use crate::button::{Button, ButtonTone};
use crate::tokens::{ThemeExt, focus_glow_shadow};
use crate::LocaleExt;

use super::TextInput;

type BoundsCallback = Rc<dyn Fn(Bounds<Pixels>)>;

#[derive(Default)]
struct PathFocusRings {
    text: Cell<bool>,
    browse: Cell<bool>,
}

impl PathFocusRings {
    fn set(&self, text_focused: bool, browse_focused: bool) {
        self.text.set(text_focused);
        self.browse.set(browse_focused);
    }
}

/// Path input picker composed of text input and native file dialog prompt.
pub struct PathInput {
    pub input: Entity<TextInput>,
    pub pick_directories: bool,
    browse_label_key: &'static str,
    browse_tone: ButtonTone,
    browse_focus_handle: FocusHandle,
    browse_focus_id: Option<crate::focus::FocusNodeId>,
    focus_rings: PathFocusRings,
    on_text_bounds: Option<BoundsCallback>,
    on_browse_bounds: Option<BoundsCallback>,
}

impl PathInput {
    /// Creates a new `PathInput`.
    pub fn new(directories_only: bool, cx: &mut Context<Self>) -> Self {
        let input = cx.new(TextInput::new);
        let browse_focus_handle = cx.focus_handle();
        Self {
            input,
            pick_directories: directories_only,
            browse_label_key: "common.browse",
            browse_tone: ButtonTone::Secondary,
            browse_focus_handle,
            browse_focus_id: None,
            focus_rings: PathFocusRings::default(),
            on_text_bounds: None,
            on_browse_bounds: None,
        }
    }

    /// Sets explicit [`crate::focus::FocusNodeId`]s for the text field and `Browse`/`Change` button.
    pub fn set_focus_ids(
        &mut self,
        text_id: impl Into<crate::focus::FocusNodeId>,
        browse_id: impl Into<crate::focus::FocusNodeId>,
        cx: &mut Context<Self>,
    ) {
        let tid = text_id.into();
        self.input.update(cx, |ti, _| {
            ti.set_focus_id(tid);
        });
        self.browse_focus_id = Some(browse_id.into());
    }

    /// Sets the i18n label key and tone of the action button (defaults to `"common.browse"` / `Secondary`).
    pub fn set_browse_button(&mut self, label_key: &'static str, tone: ButtonTone) {
        self.browse_label_key = label_key;
        self.browse_tone = tone;
    }

    /// Updates independent focus ring flags for the text field and `Browse` button.
    ///
    /// Uses interior mutability (`Cell::set`) so parents can update ring state inside `render()`
    /// without triggering re-entrant entity updates or `cx.notify()`.
    pub fn set_focus_rings(&self, text_focused: bool, browse_focused: bool) {
        self.focus_rings.set(text_focused, browse_focused);
    }

    /// Returns `(text_focused, browse_focused)` currently stored for focus ring rendering.
    pub fn focus_rings(&self) -> (bool, bool) {
        (self.focus_rings.text.get(), self.focus_rings.browse.get())
    }

    /// Registers callbacks invoked during prepaint with the actual bounds of the text field and `Browse` button.
    pub fn set_bounds_callbacks(
        &mut self,
        on_text: impl Fn(Bounds<Pixels>) + 'static,
        on_browse: impl Fn(Bounds<Pixels>) + 'static,
    ) {
        self.on_text_bounds = Some(Rc::new(on_text));
        self.on_browse_bounds = Some(Rc::new(on_browse));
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
            prompt: Some(cx.tr("common.select_path").into()),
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
        let text_ring = self.focus_rings.text.get();
        let browse_ring =
            self.focus_rings.browse.get() || self.browse_focus_handle.is_focused(window);
        let on_text_bounds = self.on_text_bounds.clone();
        let on_browse_bounds = self.on_browse_bounds.clone();

        div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .w_full()
            .child(
                div()
                    .id("path-input-text")
                    .flex_1()
                    .min_w_0()
                    .rounded(t.radius.md)
                    .border_2()
                    .border_color(if text_ring {
                        t.colors.border_focus
                    } else {
                        t.colors.transparent
                    })
                    .when(text_ring, |d| {
                        d.bg(t.colors.bg_surface).shadow(focus_glow_shadow(t))
                    })
                    .when_some(on_text_bounds, |d, cb| {
                        d.on_prepaint(move |info, _window, _cx| {
                            cb(info.bounds);
                        })
                    })
                    .child(self.input.clone()),
            )
            .child(
                div()
                    .id("path-input-browse")
                    .flex_shrink_0()
                    .track_focus(&self.browse_focus_handle)
                    .rounded(t.radius.md)
                    .border_2()
                    .border_color(if browse_ring {
                        t.colors.border_focus
                    } else {
                        t.colors.transparent
                    })
                    .when(browse_ring, |d| {
                        d.bg(t.colors.bg_surface).shadow(focus_glow_shadow(t))
                    })
                    .when_some(on_browse_bounds, |d, cb| {
                        d.on_prepaint(move |info, _window, _cx| {
                            cb(info.bounds);
                        })
                    })
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                        let key = event.keystroke.key.as_str();
                        if key == "enter" || key == "space" {
                            this.browse(cx);
                        }
                    }))
                    .child(
                        {
                            let browse_fid = self.browse_focus_id.clone().unwrap_or_else(|| {
                                crate::focus::FocusNodeId::new(format!(
                                    "path_browse_{}",
                                    cx.entity_id().as_u64()
                                ))
                            });
                            let weak_browse = cx.entity().downgrade();
                            Button::new(cx.tr(self.browse_label_key))
                                .focus_id(browse_fid)
                                .tone(self.browse_tone)
                                .size(crate::button::ButtonSize::Md)
                                .on_activate(move |_, cx| {
                                    let _ = weak_browse.update(cx, |this, cx| {
                                        this.browse(cx);
                                    });
                                })
                        },
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::PathFocusRings;

    #[test]
    fn path_focus_rings_updates_text_and_browse_independently() {
        let rings = PathFocusRings::default();
        assert!(!rings.text.get());
        assert!(!rings.browse.get());

        rings.set(true, false);
        assert!(rings.text.get());
        assert!(!rings.browse.get());

        rings.set(false, true);
        assert!(!rings.text.get());
        assert!(rings.browse.get());

        rings.set(false, false);
        assert!(!rings.text.get());
        assert!(!rings.browse.get());
    }
}

