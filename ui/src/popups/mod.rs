//! Modal popups, dialog overlay, and GPUI focus-scoping helpers.

pub mod dialog_overlay;
pub mod download_wizard;
pub mod game_settings;

use std::rc::Rc;

use gpui::{
    App, ElementId, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Styled, Window, div,
};
use hyperx_components::button::Button;
use hyperx_components::toggle_switch::ToggleSwitch;
use hyperx_components::tokens::ThemeExt;

pub use dialog_overlay::DialogOverlay;
pub use download_wizard::DownloadGameModal;
pub use game_settings::GameSettingsModal;
pub use hyperx_app_state::{extract_runner_options, sync_runner_selection_index};
pub use hyperx_download_wizard::build_download_request;
pub use hyperx_game_settings_ctrl::{GAME_SETTING_TABS, can_confirm_uninstall, next_focus_index};
pub use hyperx_presets::{EnvPresetOption, build_preset_dropdown_options};

/// Helper to cycle focus across an ordered slice of [`FocusHandle`]s in a modal.
pub fn cycle_modal_focus(
    current: &mut Option<usize>,
    handles: &[FocusHandle],
    reverse: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    if handles.is_empty() {
        *current = None;
        return None;
    }
    if let Some(active_pos) = handles.iter().position(|h| h.is_focused(window)) {
        *current = Some(active_pos);
    }
    let next = next_focus_index(*current, handles.len(), reverse)?;
    *current = Some(next);
    if let Some(handle) = handles.get(next) {
        handle.focus(window, cx);
    }
    Some(next)
}

/// Wraps a [`ToggleSwitch`] entity so it participates in modal Tab focus cycling,
/// renders a visible focus ring when active, and toggles on Enter or Space.
pub fn focusable_toggle(
    id: impl Into<ElementId>,
    handle: &FocusHandle,
    toggle: Entity<ToggleSwitch>,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let t = cx.tokens();
    let is_focused = handle.is_focused(window);
    let toggle_for_key = toggle.clone();

    div()
        .id(id)
        .track_focus(handle)
        .rounded(t.radius.full)
        .border_2()
        .border_color(if is_focused {
            t.colors.border_focus
        } else {
            t.colors.transparent
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                toggle_for_key.update(cx, |sw, cx| {
                    sw.toggle(window, cx);
                });
                cx.stop_propagation();
            }
        })
        .child(toggle)
}

/// Wraps an action button to bind its focus handle to the render tree,
/// render a visible focus ring when active, and trigger the action on Enter or Space.
pub fn focusable_button(
    id: impl Into<ElementId>,
    handle: &FocusHandle,
    button: Button,
    window: &Window,
    cx: &App,
    on_trigger: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let t = cx.tokens();
    let is_focused = handle.is_focused(window);
    let trigger = Rc::new(on_trigger);
    let trigger_click = trigger.clone();
    let trigger_key = trigger;

    let button_with_click = button.on_click(move |_event, window, cx| {
        trigger_click(window, cx);
    });

    div()
        .id(id)
        .track_focus(handle)
        .rounded(t.radius.sm)
        .border_2()
        .border_color(if is_focused {
            t.colors.border_focus
        } else {
            t.colors.transparent
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                trigger_key(window, cx);
                cx.stop_propagation();
            }
        })
        .child(button_with_click)
}
