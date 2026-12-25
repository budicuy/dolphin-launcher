use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Context, InteractiveElement, IntoElement, MouseDownEvent,
    ParentElement, Render, Styled, Window, div,
};

use crate::focus::{
    FocusNeighbors, FocusNode, FocusNodeId, FocusRole, is_node_visually_focused,
    sync_pointer_focus,
};
use crate::tokens::{ThemeExt, focus_glow_shadow};

/// Toggle callback handler type for `ToggleSwitch`.
pub type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut Context<ToggleSwitch>)>;

/// Animated toggle switch primitive driven by `with_animation` and `DesignTokens`.
pub struct ToggleSwitch {
    pub checked: bool,
    pub disabled: bool,
    focus_id: Option<FocusNodeId>,
    neighbors: FocusNeighbors,
    pub on_toggle: Option<ToggleHandler>,
}

impl ToggleSwitch {
    /// Creates a new `ToggleSwitch` with initial checked state.
    pub fn new(checked: bool) -> Self {
        Self {
            checked,
            disabled: false,
            focus_id: None,
            neighbors: FocusNeighbors::default(),
            on_toggle: None,
        }
    }

    /// Sets an explicit [`FocusNodeId`] used for spatial focus registration.
    pub fn focus_id(mut self, focus_id: impl Into<FocusNodeId>) -> Self {
        self.focus_id = Some(focus_id.into());
        self
    }

    /// Sets explicit directional neighbor overrides.
    pub fn neighbors(mut self, neighbors: FocusNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    /// Sets disabled state.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Attaches on_toggle event listener.
    pub fn on_toggle(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut Context<Self>) + 'static,
    ) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    /// Toggles checked state and triggers callback.
    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        self.checked = !self.checked;
        crate::emit_component_sfx(
            cx,
            if self.checked {
                crate::ComponentSfxEvent::ToggleOn
            } else {
                crate::ComponentSfxEvent::ToggleOff
            },
        );
        if let Some(ref handler) = self.on_toggle.clone() {
            handler(self.checked, window, cx);
        }
        cx.notify();
    }

    /// Sets checked state explicitly.
    pub fn set_checked(&mut self, checked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.checked != checked {
            self.checked = checked;
            if let Some(ref handler) = self.on_toggle.clone() {
                handler(self.checked, window, cx);
            }
            cx.notify();
        }
    }

    /// Sets disabled state explicitly and notifies context.
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }
}

impl Render for ToggleSwitch {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let track_width = t.scale.toggle_track_width_px;
        let track_height = t.scale.toggle_track_height_px;
        let knob_size = t.scale.toggle_knob_size_px;
        let pad = (track_height - knob_size) / 2.0;
        let max_slide = track_width - knob_size - pad;

        let (track_bg, knob_bg) = if self.disabled {
            (t.colors.bg_input_disabled, t.colors.text_muted)
        } else if self.checked {
            (t.colors.accent_primary, t.colors.text_on_accent)
        } else {
            (t.colors.bg_surface_elevated, t.colors.text_secondary)
        };

        let target_x = if self.checked { max_slide } else { pad };
        let anim_duration = Duration::from_millis(t.motion.fast_ms);

        let scale = t.scale;
        let knob = div()
            .w(t.scale.toggle_knob_size())
            .h(t.scale.toggle_knob_size())
            .rounded(t.radius.full)
            .bg(knob_bg)
            .with_animation(
                if self.checked {
                    "toggle_knob_on"
                } else {
                    "toggle_knob_off"
                },
                Animation::new(anim_duration),
                move |knob, delta| {
                    let current_x = if target_x > pad {
                        pad + (target_x - pad) * delta
                    } else {
                        max_slide - (max_slide - pad) * delta
                    };
                    knob.left(scale.pixels(current_x))
                },
            );

        let focus_id = self
            .focus_id
            .clone()
            .unwrap_or_else(|| FocusNodeId::new(format!("toggle_{}", cx.entity_id().as_u64())));
        let visually_focused = !self.disabled && is_node_visually_focused(cx, &focus_id);

        let mut track = div()
            .relative()
            .flex()
            .items_center()
            .w(t.scale.toggle_track_width())
            .h(t.scale.toggle_track_height())
            .rounded(t.radius.full)
            .border(if visually_focused {
                t.scale.border_focus()
            } else {
                t.scale.border_thin()
            })
            .border_color(if visually_focused {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
            .bg(track_bg);

        if visually_focused {
            track = track.shadow(focus_glow_shadow(t));
        }

        if self.disabled {
            track = track.cursor_not_allowed();
            return track.child(knob).into_any_element();
        }

        let click_id = focus_id.clone();
        track = track
            .cursor_pointer()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    let _ = sync_pointer_focus(cx, &click_id);
                    this.toggle(window, cx);
                }),
            )
            .child(knob);

        let weak = cx.entity().downgrade();
        FocusNode::new(focus_id, FocusRole::Toggle, track)
            // `ToggleSwitch::toggle` emits ToggleOn/ToggleOff dynamically from the new state.
            .activate_sfx(None)
            .neighbors(self.neighbors.clone())
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.toggle(window, cx));
            })
            .into_any_element()
    }
}
