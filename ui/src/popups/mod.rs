//! Modal popups, dialog overlay, and GPUI focus-scoping helpers.

pub mod add_local_game;
pub mod dialog_overlay;
pub mod download_wizard;
pub mod game_settings;
pub mod local_runtime_required;
pub mod whats_new;

use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ColorExt, ElementId, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ObjectFit, ParentElement, Styled, StyledImage, Window, div, img,
    linear_color_stop, linear_gradient,
};
use dolphin_components::button::Button;
use dolphin_components::toggle_switch::ToggleSwitch;
use dolphin_components::tokens::{DesignTokens, ThemeExt};

pub use add_local_game::AddLocalGameModal;
pub use dialog_overlay::DialogOverlay;
pub use download_wizard::DownloadGameModal;
pub use game_settings::GameSettingsModal;
pub use local_runtime_required::{LocalRuntimeRequiredModal, open_add_local_game_or_gate};
pub use whats_new::WhatsNewModal;
pub use dolphin_ui_controllers::download_wizard::build_download_request;
pub use dolphin_ui_controllers::game_settings::{GAME_SETTING_TABS, can_confirm_uninstall, next_focus_index};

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

/// Renders a minimalist hero-banner modal header with the game's background artwork blended
/// seamlessly into the modal surface, paired with the game icon, title, and compact inline metadata.
pub fn render_modal_hero_header(
    background_path: Option<&str>,
    icon_path: Option<&str>,
    title: &str,
    meta_items: &[(String, bool)],
    t: &DesignTokens,
) -> AnyElement {
    let resolved_bg = background_path
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .filter(|p| !std::path::Path::new(p).is_absolute() || std::path::Path::new(p).exists());

    let mut meta_row = div().flex().items_center().gap(t.scale.space_xs());
    for (idx, (text, is_mono)) in meta_items.iter().enumerate() {
        if idx > 0 {
            meta_row = meta_row.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("\u{00b7}"),
            );
        }
        let mut seg = div()
            .text_size(t.typography.xs())
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(t.colors.text_secondary);
        if *is_mono {
            seg = seg.font_family(t.typography.font_mono);
        }
        meta_row = meta_row.child(seg.child(text.clone()));
    }

    div()
        .relative()
        .w_full()
        .overflow_hidden()
        .rounded_t(t.radius.lg)
        .border_b_1()
        .border_color(t.colors.border_divider)
        // Layer 1: Hero artwork background blended into the modal
        .when_some(resolved_bg, |d, bg_path| {
            let bg_img = if std::path::Path::new(bg_path).is_absolute() {
                img(std::path::PathBuf::from(bg_path))
            } else {
                img(bg_path.to_string())
            };
            d.child(
                bg_img
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded_t(t.radius.lg)
                    .object_fit(ObjectFit::Cover)
                    .opacity(0.42),
            )
        })
        // Layer 2: Soft vertical + left gradient scrim melting seamlessly into bg_modal
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded_t(t.radius.lg)
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(t.colors.bg_modal.opacity(0.28), 0.0),
                    linear_color_stop(t.colors.bg_modal, 1.0),
                )),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded_t(t.radius.lg)
                .bg(linear_gradient(
                    90.0,
                    linear_color_stop(t.colors.bg_modal.opacity(0.78), 0.0),
                    linear_color_stop(t.colors.transparent, 0.72),
                )),
        )
        // Layer 3: Icon + Title + Minimalist inline metadata
        .child(
            div()
                .relative()
                .w_full()
                .pt(t.scale.space_lg())
                .pb(t.scale.space_md())
                .pl(t.scale.space_lg())
                .pr(t.scale.space_xxl())
                .flex()
                .items_center()
                .gap(t.scale.space_md())
                .child(crate::render_game_icon_badge(
                    icon_path,
                    t.scale.hud_game_icon_size(),
                    t.radius.lg,
                    t.scale.icon_lg(),
                    t.colors.bg_surface_elevated,
                    t,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .font_family(t.typography.font_sans)
                                .text_size(t.typography.title())
                                .line_height(gpui::relative(1.1))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.colors.text_primary)
                                .truncate()
                                .child(title.to_string()),
                        )
                        .when(!meta_items.is_empty(), |d| d.child(meta_row)),
                ),
        )
        .into_any_element()
}
