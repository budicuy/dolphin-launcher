use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::modal::{ModalBackdrop, PopupFrame};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::{ToggleSwitch, TooltipPlacement, TooltipWrapper};

#[test]
fn button_builder_tones_and_sizes_construct_cleanly() {
    let btn_primary = Button::primary("Play Game")
        .size(ButtonSize::Lg)
        .full_width(true);
    let _ = btn_primary;

    let btn_secondary = Button::secondary("Settings").size(ButtonSize::Md);
    let _ = btn_secondary;

    let tones = [
        ButtonTone::Primary,
        ButtonTone::Secondary,
        ButtonTone::Blue,
        ButtonTone::Green,
        ButtonTone::Amber,
        ButtonTone::Yellow,
        ButtonTone::Muted,
        ButtonTone::Danger,
        ButtonTone::Ghost,
    ];

    for tone in tones {
        let btn = Button::new("Action").tone(tone).disabled(true);
        let _ = btn;
    }
}

#[test]
fn toggle_switch_state_and_disable() {
    let toggle = ToggleSwitch::new(false);
    assert!(!toggle.checked);
    assert!(!toggle.disabled);

    let active_toggle = ToggleSwitch::new(true).disabled(true);
    assert!(active_toggle.checked);
    assert!(active_toggle.disabled);
}

#[test]
fn modal_backdrop_and_popup_frame_construct_cleanly() {
    let frame = PopupFrame::new("Install Game", gpui::div())
        .footer(gpui::div())
        .max_width(gpui::px(600.0));
    let _ = frame;

    let backdrop = ModalBackdrop::new(gpui::div()).on_close(|_window, _cx| {});
    let _ = backdrop;
}

#[test]
fn design_tokens_initialized_properly() {
    let tokens = DesignTokens::default();
    assert!(tokens.scale.toggle_track_width_px > 0.0);
    assert!(tokens.scale.toggle_track_height_px > 0.0);
    assert!(tokens.scale.toggle_knob_size_px > 0.0);
    assert!(tokens.scale.modal_max_width_px > 0.0);
    assert!(tokens.scale.modal_header_height_px > 0.0);
    assert!(tokens.scale.dropdown_menu_max_height_px > 0.0);
    assert!(tokens.scale.tooltip_offset_px > 0.0);
}

#[test]
fn tooltip_wrapper_builder_and_state() {
    let wrapper = TooltipWrapper::new(|_, _| Button::primary("Download"), "Click to start download");
    assert!(!wrapper.is_hovered());
    assert!(!wrapper.is_visible());
    assert_eq!(wrapper.placement_mode(), TooltipPlacement::Bottom);

    let right_wrapper =
        TooltipWrapper::new(|_, _| gpui::div(), "Sidebar item").placement(TooltipPlacement::Right);
    assert!(!right_wrapper.is_hovered());
    assert!(!right_wrapper.is_visible());
    assert_eq!(right_wrapper.placement_mode(), TooltipPlacement::Right);

    let top_wrapper =
        TooltipWrapper::new(|_, _| gpui::div(), "Check Update").placement(TooltipPlacement::Top);
    assert!(!top_wrapper.is_hovered());
    assert!(!top_wrapper.is_visible());
    assert_eq!(top_wrapper.placement_mode(), TooltipPlacement::Top);
}

#[test]
fn radio_tokens_and_item_builder_state() {
    let tokens = DesignTokens::default();
    assert!(tokens.scale.radio_size() > tokens.scale.radio_dot_size());
    assert!(tokens.scale.radio_dot_size() > gpui::Pixels::ZERO);

    let item = dolphin_components::RadioItem::new("quality-high", "High")
        .selected(true)
        .disabled(false)
        .status_badge("Recommended", tokens.colors.accent_primary)
        .trailing_text("1080p")
        .on_click(|_ev, _window, _cx| {});

    assert!(item.is_selected());
    assert!(!item.is_disabled());
    assert_eq!(item.label().as_ref(), "High");

    let disabled_item = dolphin_components::RadioItem::new("quality-low", "Low").disabled(true);
    assert!(!disabled_item.is_selected());
    assert!(disabled_item.is_disabled());
    assert_eq!(disabled_item.label().as_ref(), "Low");
}
