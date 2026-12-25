pub mod action_menu;
pub mod button;
pub mod card;
pub mod charts;
pub mod gamepad_hint_bar;
pub mod modal;
pub mod radio;
pub mod select_dropdown;
pub mod slider;
pub mod text_buffer;
pub mod text_input;
pub mod toggle_switch;
pub mod tokens;
pub mod tooltip;

pub use action_menu::{ActionMenu, ActionMenuItem, ActionMenuPanel, compute_menu_anchor};
pub use button::{Button, ButtonSize, ButtonTone};
pub use card::{
    SurfaceBorder, SurfaceCard, SurfaceCardStyle, SurfacePadding, SurfaceRadius, SurfaceTone,
};
pub use charts::{
    ChartGeometry, CircularProgressRing, SpeedChartCanvas, clamp_ring_fraction,
    dispatch_chart_hover, hover_sample_index, MAX_CHART_SAMPLES,
};
pub use gamepad_hint_bar::{GamepadGlyph, GamepadHint, GamepadHintBar};
pub use modal::{ModalBackdrop, PopupFrame};
pub use radio::RadioItem;
pub use select_dropdown::SelectDropdown;
pub use slider::SteppedSlider;
pub use text_buffer::TextBuffer;
pub use text_input::{NumberInput, PathInput, TextInput};
pub use toggle_switch::ToggleSwitch;
pub use tokens::{
    ColorTokens, DesignTokens, MotionTokens, RadiusTokens, RootPalette, ScaleTokens, ThemeEntity,
    ThemeExt, TypographyTokens, init_design_system,
};
pub use tooltip::{TooltipPlacement, TooltipWrapper};

pub use dolphin_i18n::AppLocale;

/// GPUI global storing the active UI locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActiveLocale(pub AppLocale);

impl gpui::Global for ActiveLocale {}

/// Sets the active UI locale in GPUI global state.
pub fn register_active_locale(cx: &mut gpui::App, locale: AppLocale) {
    cx.set_global(ActiveLocale(locale));
}

/// Uniform hook trait for resolving active locale and localized strings via `cx`.
pub trait LocaleExt {
    fn locale(&self) -> AppLocale;
    fn tr(&self, key: &str) -> &'static str;
    fn tr_or_key(&self, key: &str) -> std::borrow::Cow<'static, str>;
    fn tf(&self, key: &str, args: &[(&str, &str)]) -> String;
}

impl LocaleExt for gpui::App {
    fn locale(&self) -> AppLocale {
        self.try_global::<ActiveLocale>()
            .map(|l| l.0)
            .unwrap_or(AppLocale::EnUs)
    }

    fn tr(&self, key: &str) -> &'static str {
        dolphin_i18n::tr(self.locale(), key)
    }

    fn tr_or_key(&self, key: &str) -> std::borrow::Cow<'static, str> {
        dolphin_i18n::tr_or_key(self.locale(), key)
    }

    fn tf(&self, key: &str, args: &[(&str, &str)]) -> String {
        dolphin_i18n::tf(self.locale(), key, args)
    }
}

#[cfg(test)]
mod tests {
    use gpui::QuitMode;

    use super::{AppLocale, LocaleExt, register_active_locale};

    #[test]
    fn locale_ext_falls_back_to_english_when_global_unset() {
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        assert_eq!(cx.locale(), AppLocale::EnUs);
                        assert_eq!(cx.tr("common.cancel"), "Cancel");
                        assert_eq!(cx.tr_or_key("nonexistent.key"), "nonexistent.key");

                        register_active_locale(cx, AppLocale::IdId);
                        assert_eq!(cx.locale(), AppLocale::IdId);
                        assert_eq!(cx.tr("common.cancel"), "Batal");
                        assert_eq!(
                            cx.tf("home.update_ready_badge", &[("version", "1.2.3")]),
                            "Pembaruan v1.2.3 siap"
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
