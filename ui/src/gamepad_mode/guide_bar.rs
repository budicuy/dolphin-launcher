use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, div, svg,
};
use dolphin_components::{AppLocale, LocaleExt};
use dolphin_components::tokens::{DesignTokens, csd};
use gpui::prelude::FluentBuilder;
use dolphin_gamepad::InputMode;
use dolphin_ui_controllers::gamepad_ui::GamepadSurface;

/// Strongly-typed input icon identifier for the bottom controller/keyboard guide bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideIcon {
    GpStart,
    GpSelect,
    GpDpad,
    GpDpadLr,
    GpA,
    GpB,
    GpX,
    GpY,
    KeyTab,
    KeyArrowsLr,
    KeyArrows4Way,
    KeyEnter,
    KeyEsc,
    KeyD,
    KeyN,
    KeyL,
}

impl GuideIcon {
    /// Returns the embedded SVG asset path under `assets/`.
    pub const fn svg_path(self) -> &'static str {
        match self {
            Self::GpStart => "icons/input/gp-start.svg",
            Self::GpSelect => "icons/input/gp-back.svg",
            Self::GpDpad => "icons/input/gp-dpad.svg",
            Self::GpDpadLr => "icons/input/gp-dpad-lr.svg",
            Self::GpA => "icons/input/gp-btn-a.svg",
            Self::GpB => "icons/input/gp-btn-b.svg",
            Self::GpX => "icons/input/gp-btn-x.svg",
            Self::GpY => "icons/input/gp-btn-y.svg",
            Self::KeyTab => "icons/input/key-tab.svg",
            Self::KeyArrowsLr => "icons/input/key-arrows-lr.svg",
            Self::KeyArrows4Way => "icons/input/key-arrows-4way.svg",
            Self::KeyEnter => "icons/input/key-enter.svg",
            Self::KeyEsc => "icons/input/key-esc.svg",
            Self::KeyD => "icons/input/key-d.svg",
            Self::KeyN => "icons/input/key-n.svg",
            Self::KeyL => "icons/input/key-l.svg",
        }
    }

    /// Returns the width-to-height aspect ratio multiplier for this guide icon.
    pub const fn width_multiplier(self) -> f32 {
        match self {
            Self::KeyEnter => 2.1,
            Self::KeyTab | Self::KeyEsc | Self::KeyArrowsLr | Self::KeyArrows4Way => 1.55,
            _ => 1.0,
        }
    }
}

/// A single icon + action label entry rendered in the guide bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuidePrompt {
    pub icon: GuideIcon,
    pub label: &'static str,
}

impl GuidePrompt {
    const fn new(icon: GuideIcon, label: &'static str) -> Self {
        Self { icon, label }
    }
}

/// Returns `(left_prompt, right_prompts)` for the given surface and input mode in English.
pub fn guide_prompts(
    surface: GamepadSurface,
    input_mode: InputMode,
) -> (GuidePrompt, Vec<GuidePrompt>) {
    guide_prompts_for_locale(surface, input_mode, AppLocale::EnUs)
}

/// Returns `(left_prompt, right_prompts)` for the given surface, input mode, and locale.
pub fn guide_prompts_for_locale(
    surface: GamepadSurface,
    input_mode: InputMode,
    locale: AppLocale,
) -> (GuidePrompt, Vec<GuidePrompt>) {
    let t = |key: &str| dolphin_i18n::tr(locale, key);
    match input_mode {
        InputMode::Gamepad => {
            let left = GuidePrompt::new(GuideIcon::GpStart, t("nav.guide_settings"));
            let right = match surface {
                GamepadSurface::Home => vec![
                    GuidePrompt::new(GuideIcon::GpDpadLr, t("nav.guide_browse")),
                    GuidePrompt::new(GuideIcon::GpA, t("nav.guide_open_game")),
                    GuidePrompt::new(GuideIcon::GpSelect, t("nav.guide_library")),
                    GuidePrompt::new(GuideIcon::GpY, t("nav.guide_downloads")),
                    GuidePrompt::new(GuideIcon::GpX, t("nav.guide_notifs")),
                ],
                GamepadSurface::Detail => vec![
                    GuidePrompt::new(GuideIcon::GpDpad, t("nav.guide_navigate")),
                    GuidePrompt::new(GuideIcon::GpA, t("nav.guide_select")),
                    GuidePrompt::new(GuideIcon::GpSelect, t("nav.guide_library")),
                    GuidePrompt::new(GuideIcon::GpY, t("nav.guide_downloads")),
                    GuidePrompt::new(GuideIcon::GpX, t("nav.guide_notifs")),
                    GuidePrompt::new(GuideIcon::GpB, t("nav.guide_back")),
                ],
                GamepadSurface::DownloadsDrawer
                | GamepadSurface::SettingsDrawer
                | GamepadSurface::NotificationsDrawer
                | GamepadSurface::LibraryOverlay => vec![
                    GuidePrompt::new(GuideIcon::GpDpad, t("nav.guide_navigate")),
                    GuidePrompt::new(GuideIcon::GpA, t("nav.guide_select")),
                    GuidePrompt::new(GuideIcon::GpB, t("nav.guide_close")),
                ],
            };
            (left, right)
        }
        InputMode::Pointer => {
            let left = GuidePrompt::new(GuideIcon::KeyTab, t("nav.guide_settings"));
            let right = match surface {
                GamepadSurface::Home => vec![
                    GuidePrompt::new(GuideIcon::KeyArrowsLr, t("nav.guide_browse")),
                    GuidePrompt::new(GuideIcon::KeyEnter, t("nav.guide_open_game")),
                    GuidePrompt::new(GuideIcon::KeyL, t("nav.guide_library")),
                    GuidePrompt::new(GuideIcon::KeyD, t("nav.guide_downloads")),
                    GuidePrompt::new(GuideIcon::KeyN, t("nav.guide_notifs")),
                ],
                GamepadSurface::Detail => vec![
                    GuidePrompt::new(GuideIcon::KeyArrows4Way, t("nav.guide_navigate")),
                    GuidePrompt::new(GuideIcon::KeyEnter, t("nav.guide_select")),
                    GuidePrompt::new(GuideIcon::KeyL, t("nav.guide_library")),
                    GuidePrompt::new(GuideIcon::KeyD, t("nav.guide_downloads")),
                    GuidePrompt::new(GuideIcon::KeyN, t("nav.guide_notifs")),
                    GuidePrompt::new(GuideIcon::KeyEsc, t("nav.guide_back")),
                ],
                GamepadSurface::DownloadsDrawer
                | GamepadSurface::SettingsDrawer
                | GamepadSurface::NotificationsDrawer
                | GamepadSurface::LibraryOverlay => vec![
                    GuidePrompt::new(GuideIcon::KeyArrows4Way, t("nav.guide_navigate")),
                    GuidePrompt::new(GuideIcon::KeyEnter, t("nav.guide_select")),
                    GuidePrompt::new(GuideIcon::KeyEsc, t("nav.guide_close")),
                ],
            };
            (left, right)
        }
    }
}

/// Returns `(left_prompt, right_prompts)` for Classic Desktop Home Stage in English.
pub fn classic_home_guide_prompts(input_mode: InputMode) -> (GuidePrompt, Vec<GuidePrompt>) {
    classic_home_guide_prompts_for_locale(input_mode, AppLocale::EnUs)
}

/// Returns `(left_prompt, right_prompts)` for Classic Desktop Home Stage
/// (vertical sidebar game switching + horizontal action button focus).
pub fn classic_home_guide_prompts_for_locale(
    input_mode: InputMode,
    locale: AppLocale,
) -> (GuidePrompt, Vec<GuidePrompt>) {
    let t = |key: &str| dolphin_i18n::tr(locale, key);
    match input_mode {
        InputMode::Gamepad => (
            GuidePrompt::new(GuideIcon::GpStart, t("nav.guide_settings")),
            vec![
                GuidePrompt::new(GuideIcon::GpDpad, t("nav.guide_navigate")),
                GuidePrompt::new(GuideIcon::GpA, t("nav.guide_select")),
                GuidePrompt::new(GuideIcon::GpSelect, t("nav.guide_library")),
                GuidePrompt::new(GuideIcon::GpY, t("nav.guide_downloads")),
                GuidePrompt::new(GuideIcon::GpX, t("nav.guide_notifs")),
            ],
        ),
        InputMode::Pointer => (
            GuidePrompt::new(GuideIcon::KeyTab, t("nav.guide_settings")),
            vec![
                GuidePrompt::new(GuideIcon::KeyArrows4Way, t("nav.guide_navigate")),
                GuidePrompt::new(GuideIcon::KeyEnter, t("nav.guide_select")),
                GuidePrompt::new(GuideIcon::KeyL, t("nav.guide_library")),
                GuidePrompt::new(GuideIcon::KeyD, t("nav.guide_downloads")),
                GuidePrompt::new(GuideIcon::KeyN, t("nav.guide_notifs")),
            ],
        ),
    }
}

#[derive(gpui::IntoElement)]
struct LocalizedGuideBar {
    surface: Option<GamepadSurface>,
    input_mode: InputMode,
    bottom_corners: (bool, bool),
    on_open_settings: Box<dyn Fn(&mut gpui::Window, &mut gpui::App) + 'static>,
    tokens: DesignTokens,
}

impl RenderOnce for LocalizedGuideBar {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let locale = cx.locale();
        let (left_prompt, right_prompts) = match self.surface {
            Some(surface) => guide_prompts_for_locale(surface, self.input_mode, locale),
            None => classic_home_guide_prompts_for_locale(self.input_mode, locale),
        };
        render_guide_bar_layout(
            left_prompt,
            right_prompts,
            self.bottom_corners,
            self.on_open_settings,
            &self.tokens,
        )
    }
}

/// Renders the persistent bottom guide bar for Classic Desktop Home Stage.
pub fn render_classic_home_guide_bar(
    input_mode: InputMode,
    bottom_corners: (bool, bool),
    on_open_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    LocalizedGuideBar {
        surface: None,
        input_mode,
        bottom_corners,
        on_open_settings: Box::new(on_open_settings),
        tokens: t.clone(),
    }
    .into_any_element()
}

/// Renders the persistent bottom console controller/keyboard guide bar.
pub fn render_controller_guide_bar(
    surface: GamepadSurface,
    input_mode: InputMode,
    bottom_corners: (bool, bool),
    on_open_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    LocalizedGuideBar {
        surface: Some(surface),
        input_mode,
        bottom_corners,
        on_open_settings: Box::new(on_open_settings),
        tokens: t.clone(),
    }
    .into_any_element()
}

/// Returns `(left_prompt, right_prompts)` for SetupScreen in English.
pub fn setup_guide_prompts(
    input_mode: InputMode,
    editing_text: bool,
) -> (GuidePrompt, Vec<GuidePrompt>) {
    setup_guide_prompts_for_locale(input_mode, editing_text, AppLocale::EnUs)
}

/// Returns `(left_prompt, right_prompts)` for SetupScreen in the given locale.
pub fn setup_guide_prompts_for_locale(
    input_mode: InputMode,
    editing_text: bool,
    locale: AppLocale,
) -> (GuidePrompt, Vec<GuidePrompt>) {
    let t = |key: &str| dolphin_i18n::tr(locale, key);
    match input_mode {
        InputMode::Gamepad => {
            let left = GuidePrompt::new(GuideIcon::GpStart, t("nav.guide_continue"));
            let right = if editing_text {
                vec![GuidePrompt::new(GuideIcon::GpB, t("nav.guide_done_editing"))]
            } else {
                vec![
                    GuidePrompt::new(GuideIcon::GpDpad, t("nav.guide_navigate")),
                    GuidePrompt::new(GuideIcon::GpA, t("nav.guide_select")),
                ]
            };
            (left, right)
        }
        InputMode::Pointer => {
            let left = GuidePrompt::new(GuideIcon::KeyTab, t("nav.guide_next_field"));
            let right = if editing_text {
                vec![
                    GuidePrompt::new(GuideIcon::KeyEnter, t("nav.guide_done")),
                    GuidePrompt::new(GuideIcon::KeyEsc, t("nav.guide_cancel")),
                ]
            } else {
                vec![
                    GuidePrompt::new(GuideIcon::KeyArrows4Way, t("nav.guide_navigate")),
                    GuidePrompt::new(GuideIcon::KeyEnter, t("nav.guide_select")),
                ]
            };
            (left, right)
        }
    }
}

#[derive(gpui::IntoElement)]
struct SetupGuideBar {
    input_mode: InputMode,
    editing_text: bool,
    bottom_corners: (bool, bool),
    on_continue: Box<dyn Fn(&mut gpui::Window, &mut gpui::App) + 'static>,
    on_next_field: Box<dyn Fn(&mut gpui::Window, &mut gpui::App) + 'static>,
    tokens: DesignTokens,
}

impl RenderOnce for SetupGuideBar {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let locale = cx.locale();
        let (left_prompt, right_prompts) =
            setup_guide_prompts_for_locale(self.input_mode, self.editing_text, locale);
        let on_left_click = match self.input_mode {
            InputMode::Gamepad => self.on_continue,
            InputMode::Pointer => self.on_next_field,
        };
        render_guide_bar_layout(
            left_prompt,
            right_prompts,
            self.bottom_corners,
            on_left_click,
            &self.tokens,
        )
    }
}

/// Renders the persistent bottom guide bar for SetupScreen.
pub fn render_setup_guide_bar(
    input_mode: InputMode,
    editing_text: bool,
    bottom_corners: (bool, bool),
    on_continue: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_next_field: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    SetupGuideBar {
        input_mode,
        editing_text,
        bottom_corners,
        on_continue: Box::new(on_continue),
        on_next_field: Box::new(on_next_field),
        tokens: t.clone(),
    }
    .into_any_element()
}

fn render_guide_bar_layout(
    left_prompt: GuidePrompt,
    right_prompts: Vec<GuidePrompt>,
    (round_bl, round_br): (bool, bool),
    on_open_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {

    let mut right_row = div().flex().items_center().gap(t.scale.space_lg());
    for prompt in right_prompts {
        right_row = right_row.child(render_guide_prompt(prompt, t));
    }

    let left_btn = div()
        .id("gamepad-guide-menu-btn")
        .cursor_pointer()
        .hover(|s| s.opacity(0.9))
        .on_click(move |_, window, cx| on_open_settings(window, cx))
        .child(render_guide_prompt(left_prompt, t));

    let radius = csd::corner_radius(t);
    div()
        .id("gamepad-controller-guide-bar")
        .w_full()
        .h(t.scale.gamepad_guide_bar_height())
        .px(t.scale.space_xxl())
        .bg(t.colors.bg_hud_pill)
        .when(round_bl, |d| d.rounded_bl(radius))
        .when(round_br, |d| d.rounded_br(radius))
        .border_t_1()
        .border_color(t.colors.border_divider)
        .flex()
        .items_center()
        .justify_between()
        .child(left_btn)
        .child(right_row)
        .into_any_element()
}

fn icon_color(icon: GuideIcon, t: &DesignTokens) -> gpui::Hsla {
    match icon {
        GuideIcon::GpA => t.colors.success,
        GuideIcon::GpB => t.colors.danger,
        GuideIcon::GpX => t.colors.info,
        GuideIcon::GpY | GuideIcon::GpStart => t.colors.warning,
        GuideIcon::GpSelect => t.colors.text_secondary,
        GuideIcon::GpDpad
        | GuideIcon::GpDpadLr
        | GuideIcon::KeyTab
        | GuideIcon::KeyArrowsLr
        | GuideIcon::KeyArrows4Way
        | GuideIcon::KeyEnter
        | GuideIcon::KeyEsc
        | GuideIcon::KeyD
        | GuideIcon::KeyN
        | GuideIcon::KeyL => t.colors.text_primary,
    }
}

fn render_guide_prompt(prompt: GuidePrompt, t: &DesignTokens) -> AnyElement {
    let height = t.scale.gamepad_badge_height();
    let width = height * prompt.icon.width_multiplier();

    div()
        .flex()
        .items_center()
        .gap(t.scale.space_xs())
        .child(
            svg()
                .path(prompt.icon.svg_path())
                .w(width)
                .h(height)
                .text_color(icon_color(prompt.icon, t)),
        )
        .child(
            div()
                .text_size(t.typography.xs())
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_secondary)
                .child(prompt.label),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::DolphinAssets;

    #[test]
    fn guide_prompts_cover_all_surfaces_and_modes() {
        let (left, right) = guide_prompts(GamepadSurface::Home, InputMode::Gamepad);
        assert_eq!(left, GuidePrompt::new(GuideIcon::GpStart, "SETTINGS"));
        assert_eq!(
            right,
            vec![
                GuidePrompt::new(GuideIcon::GpDpadLr, "BROWSE"),
                GuidePrompt::new(GuideIcon::GpA, "OPEN GAME"),
                GuidePrompt::new(GuideIcon::GpSelect, "LIBRARY"),
                GuidePrompt::new(GuideIcon::GpY, "DOWNLOADS"),
                GuidePrompt::new(GuideIcon::GpX, "NOTIFS"),
            ]
        );

        let (left, right) = guide_prompts(GamepadSurface::Home, InputMode::Pointer);
        assert_eq!(left, GuidePrompt::new(GuideIcon::KeyTab, "SETTINGS"));
        assert_eq!(
            right,
            vec![
                GuidePrompt::new(GuideIcon::KeyArrowsLr, "BROWSE"),
                GuidePrompt::new(GuideIcon::KeyEnter, "OPEN GAME"),
                GuidePrompt::new(GuideIcon::KeyL, "LIBRARY"),
                GuidePrompt::new(GuideIcon::KeyD, "DOWNLOADS"),
                GuidePrompt::new(GuideIcon::KeyN, "NOTIFS"),
            ]
        );

        let (left, right) = guide_prompts(GamepadSurface::Detail, InputMode::Gamepad);
        assert_eq!(left, GuidePrompt::new(GuideIcon::GpStart, "SETTINGS"));
        assert_eq!(
            right,
            vec![
                GuidePrompt::new(GuideIcon::GpDpad, "NAVIGATE"),
                GuidePrompt::new(GuideIcon::GpA, "SELECT"),
                GuidePrompt::new(GuideIcon::GpSelect, "LIBRARY"),
                GuidePrompt::new(GuideIcon::GpY, "DOWNLOADS"),
                GuidePrompt::new(GuideIcon::GpX, "NOTIFS"),
                GuidePrompt::new(GuideIcon::GpB, "BACK"),
            ]
        );

        let (left, right) = guide_prompts(GamepadSurface::Detail, InputMode::Pointer);
        assert_eq!(left, GuidePrompt::new(GuideIcon::KeyTab, "SETTINGS"));
        assert_eq!(
            right,
            vec![
                GuidePrompt::new(GuideIcon::KeyArrows4Way, "NAVIGATE"),
                GuidePrompt::new(GuideIcon::KeyEnter, "SELECT"),
                GuidePrompt::new(GuideIcon::KeyL, "LIBRARY"),
                GuidePrompt::new(GuideIcon::KeyD, "DOWNLOADS"),
                GuidePrompt::new(GuideIcon::KeyN, "NOTIFS"),
                GuidePrompt::new(GuideIcon::KeyEsc, "BACK"),
            ]
        );

        for drawer in [
            GamepadSurface::DownloadsDrawer,
            GamepadSurface::SettingsDrawer,
            GamepadSurface::NotificationsDrawer,
        ] {
            let (left_gp, right_gp) = guide_prompts(drawer, InputMode::Gamepad);
            assert_eq!(left_gp, GuidePrompt::new(GuideIcon::GpStart, "SETTINGS"));
            assert_eq!(
                right_gp,
                vec![
                    GuidePrompt::new(GuideIcon::GpDpad, "NAVIGATE"),
                    GuidePrompt::new(GuideIcon::GpA, "SELECT"),
                    GuidePrompt::new(GuideIcon::GpB, "CLOSE"),
                ]
            );

            let (left_kb, right_kb) = guide_prompts(drawer, InputMode::Pointer);
            assert_eq!(left_kb, GuidePrompt::new(GuideIcon::KeyTab, "SETTINGS"));
            assert_eq!(
                right_kb,
                vec![
                    GuidePrompt::new(GuideIcon::KeyArrows4Way, "NAVIGATE"),
                    GuidePrompt::new(GuideIcon::KeyEnter, "SELECT"),
                    GuidePrompt::new(GuideIcon::KeyEsc, "CLOSE"),
                ]
            );
        }
    }

    #[test]
    fn library_overlay_guide_prompts_show_navigate_select_close() {
        let (left_gp, right_gp) =
            guide_prompts(GamepadSurface::LibraryOverlay, InputMode::Gamepad);
        assert_eq!(left_gp, GuidePrompt::new(GuideIcon::GpStart, "SETTINGS"));
        assert_eq!(
            right_gp,
            vec![
                GuidePrompt::new(GuideIcon::GpDpad, "NAVIGATE"),
                GuidePrompt::new(GuideIcon::GpA, "SELECT"),
                GuidePrompt::new(GuideIcon::GpB, "CLOSE"),
            ]
        );

        let (left_kb, right_kb) =
            guide_prompts(GamepadSurface::LibraryOverlay, InputMode::Pointer);
        assert_eq!(left_kb, GuidePrompt::new(GuideIcon::KeyTab, "SETTINGS"));
        assert_eq!(
            right_kb,
            vec![
                GuidePrompt::new(GuideIcon::KeyArrows4Way, "NAVIGATE"),
                GuidePrompt::new(GuideIcon::KeyEnter, "SELECT"),
                GuidePrompt::new(GuideIcon::KeyEsc, "CLOSE"),
            ]
        );
    }

    #[test]
    fn setup_guide_prompts_switches_between_gamepad_keyboard_and_editing_states() {
        let (left_gp, right_gp) = setup_guide_prompts(InputMode::Gamepad, false);
        assert_eq!(left_gp, GuidePrompt::new(GuideIcon::GpStart, "CONTINUE"));
        assert_eq!(
            right_gp,
            vec![
                GuidePrompt::new(GuideIcon::GpDpad, "NAVIGATE"),
                GuidePrompt::new(GuideIcon::GpA, "SELECT"),
            ]
        );

        let (left_gp_edit, right_gp_edit) = setup_guide_prompts(InputMode::Gamepad, true);
        assert_eq!(left_gp_edit, GuidePrompt::new(GuideIcon::GpStart, "CONTINUE"));
        assert_eq!(
            right_gp_edit,
            vec![GuidePrompt::new(GuideIcon::GpB, "DONE EDITING")]
        );

        let (left_kb, right_kb) = setup_guide_prompts(InputMode::Pointer, false);
        assert_eq!(left_kb, GuidePrompt::new(GuideIcon::KeyTab, "NEXT FIELD"));
        assert_eq!(
            right_kb,
            vec![
                GuidePrompt::new(GuideIcon::KeyArrows4Way, "NAVIGATE"),
                GuidePrompt::new(GuideIcon::KeyEnter, "SELECT"),
            ]
        );

        let (left_kb_edit, right_kb_edit) = setup_guide_prompts(InputMode::Pointer, true);
        assert_eq!(left_kb_edit, GuidePrompt::new(GuideIcon::KeyTab, "NEXT FIELD"));
        assert_eq!(
            right_kb_edit,
            vec![
                GuidePrompt::new(GuideIcon::KeyEnter, "DONE"),
                GuidePrompt::new(GuideIcon::KeyEsc, "CANCEL"),
            ]
        );

        let (left_id_gp, right_id_gp) =
            setup_guide_prompts_for_locale(InputMode::Gamepad, true, AppLocale::IdId);
        assert_eq!(left_id_gp, GuidePrompt::new(GuideIcon::GpStart, "LANJUTKAN"));
        assert_eq!(
            right_id_gp,
            vec![GuidePrompt::new(GuideIcon::GpB, "SELESAI EDIT")]
        );

        let (left_id_kb, right_id_kb) =
            setup_guide_prompts_for_locale(InputMode::Pointer, true, AppLocale::IdId);
        assert_eq!(
            left_id_kb,
            GuidePrompt::new(GuideIcon::KeyTab, "KOLOM BERIKUTNYA")
        );
        assert_eq!(
            right_id_kb,
            vec![
                GuidePrompt::new(GuideIcon::KeyEnter, "SELESAI"),
                GuidePrompt::new(GuideIcon::KeyEsc, "BATAL"),
            ]
        );
    }

    #[test]
    fn all_input_svgs_are_embedded_valid_and_free_of_text_tags() {
        let expected_svgs = [
            "icons/input/key-arrows-lr.svg",
            "icons/input/key-arrows-4way.svg",
            "icons/input/key-tab.svg",
            "icons/input/key-enter.svg",
            "icons/input/key-esc.svg",
            "icons/input/key-d.svg",
            "icons/input/key-n.svg",
            "icons/input/key-l.svg",
            "icons/input/gp-dpad.svg",
            "icons/input/gp-dpad-lr.svg",
            "icons/input/gp-btn-a.svg",
            "icons/input/gp-btn-b.svg",
            "icons/input/gp-btn-x.svg",
            "icons/input/gp-btn-y.svg",
            "icons/input/gp-start.svg",
            "icons/input/gp-back.svg",
        ];

        for path in expected_svgs {
            let file = DolphinAssets::get(path)
                .unwrap_or_else(|| panic!("missing embedded SVG asset: {path}"));
            let xml = std::str::from_utf8(file.data.as_ref())
                .unwrap_or_else(|e| panic!("non-UTF8 SVG {path}: {e}"));
            assert!(!xml.trim().is_empty(), "empty SVG: {path}");
            assert!(xml.contains("<svg") && xml.contains("</svg>"), "invalid SVG wrapper: {path}");
            assert!(
                !xml.contains("<text") && !xml.contains("<tspan"),
                "SVG must not contain <text> or <tspan>: {path}"
            );
        }
    }

    #[test]
    fn width_multiplier_matches_keycap_proportions() {
        assert!((GuideIcon::KeyEnter.width_multiplier() - 2.1).abs() < f32::EPSILON);
        for wide in [
            GuideIcon::KeyTab,
            GuideIcon::KeyEsc,
            GuideIcon::KeyArrowsLr,
            GuideIcon::KeyArrows4Way,
        ] {
            assert!(
                (wide.width_multiplier() - 1.55).abs() < f32::EPSILON,
                "expected 1.55 for {wide:?}"
            );
        }
        for square in [
            GuideIcon::GpStart,
            GuideIcon::GpSelect,
            GuideIcon::GpDpad,
            GuideIcon::GpDpadLr,
            GuideIcon::GpA,
            GuideIcon::GpB,
            GuideIcon::GpX,
            GuideIcon::GpY,
            GuideIcon::KeyD,
            GuideIcon::KeyN,
            GuideIcon::KeyL,
        ] {
            assert!(
                (square.width_multiplier() - 1.0).abs() < f32::EPSILON,
                "expected 1.0 for {square:?}"
            );
        }
    }
}
