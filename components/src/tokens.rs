use std::time::Duration;

use gpui::{App, Context, Global, Hsla, Pixels, px};

/// Layer 1: Root CSS-like primitive design variables.
///
/// Every semantic color, border opacity, radius, scale, and animation timing
/// in Dolphin Launcher derives from constants in `RootPalette`.
pub struct RootPalette;

impl RootPalette {
    // Deep Obsidian Neutral Surfaces
    pub const SURFACE_950: Hsla = gpui::hsla(0.66, 0.24, 0.05, 1.0);
    pub const SURFACE_900: Hsla = gpui::hsla(0.66, 0.20, 0.08, 1.0);
    pub const SURFACE_850: Hsla = gpui::hsla(0.66, 0.18, 0.11, 1.0);
    pub const SURFACE_800: Hsla = gpui::hsla(0.66, 0.16, 0.15, 1.0);
    pub const SURFACE_750: Hsla = gpui::hsla(0.66, 0.14, 0.19, 1.0);
    pub const SURFACE_700: Hsla = gpui::hsla(0.66, 0.13, 0.25, 1.0);

    // Ink / Text Neutrals
    pub const INK_50: Hsla = gpui::hsla(0.64, 0.18, 0.96, 1.0);
    pub const INK_300: Hsla = gpui::hsla(0.64, 0.12, 0.74, 1.0);
    pub const INK_500: Hsla = gpui::hsla(0.64, 0.10, 0.54, 1.0);
    pub const INK_950: Hsla = gpui::hsla(0.66, 0.28, 0.07, 1.0);

    // Translucent White Hairline Borders
    pub const HAIRLINE_SUBTLE: Hsla = gpui::hsla(0.0, 0.0, 1.0, 0.09);
    pub const HAIRLINE_STRONG: Hsla = gpui::hsla(0.0, 0.0, 1.0, 0.18);
    pub const HAIRLINE_DIVIDER: Hsla = gpui::hsla(0.0, 0.0, 1.0, 0.06);

    // Translucent Backdrop & Scrim Overlays
    pub const OVERLAY_DIM: Hsla = gpui::hsla(0.66, 0.28, 0.03, 0.74);
    pub const OVERLAY_DRAWER_BACKDROP: Hsla = gpui::hsla(0.66, 0.28, 0.03, 0.56);
    pub const OVERLAY_HERO_SCRIM: Hsla = gpui::hsla(0.66, 0.26, 0.04, 0.48);
    pub const OVERLAY_GAMEPAD_SCRIM_BOTTOM: Hsla = gpui::hsla(0.66, 0.26, 0.04, 0.88);
    pub const OVERLAY_DETAIL_FOCUS_DIM: Hsla = gpui::hsla(225.0 / 360.0, 0.45, 0.03, 0.48);
    pub const SURFACE_GAMEPAD_SHEET: Hsla = gpui::hsla(0.66, 0.22, 0.07, 0.94);
    pub const SURFACE_GAMEPAD_DRAWER: Hsla = gpui::hsla(0.66, 0.20, 0.09, 0.96);
    pub const SURFACE_GAMEPAD_CARD: Hsla = gpui::hsla(0.66, 0.18, 0.12, 0.92);
    pub const TRANSPARENT: Hsla = gpui::hsla(0.0, 0.0, 0.0, 0.0);

    // Brand & Semantic Action Accents (Single Brand Accent #F038E8 from logo-horizontal.png)
    pub const ACCENT_PRIMARY: Hsla = gpui::hsla(0.841, 0.86, 0.58, 1.0);
    pub const WHATS_NEW_GRADIENT_START: Hsla = gpui::hsla(270.7 / 360.0, 0.84, 0.44, 1.0);
    pub const WHATS_NEW_DISCORD_INK: Hsla = gpui::hsla(270.7 / 360.0, 0.78, 0.32, 1.0);
    pub const BLUE_500: Hsla = gpui::hsla(0.59, 0.88, 0.58, 1.0);
    pub const GREEN_500: Hsla = gpui::hsla(0.41, 0.76, 0.48, 1.0);
    pub const AMBER_500: Hsla = gpui::hsla(0.09, 0.90, 0.54, 1.0);
    pub const YELLOW_500: Hsla = gpui::hsla(0.13, 0.90, 0.55, 1.0);
    pub const RED_500: Hsla = gpui::hsla(0.98, 0.82, 0.56, 1.0);

    // Structural Scales & Radii
    pub const SIDEBAR_WIDTH_PX: f32 = 64.0;
    pub const RADIUS_XS_PX: f32 = 4.0;
    pub const RADIUS_SM_PX: f32 = 6.0;
    pub const RADIUS_MD_PX: f32 = 10.0;
    pub const RADIUS_LG_PX: f32 = 14.0;
    pub const RADIUS_XL_PX: f32 = 20.0;
    pub const RADIUS_CARD_GAMEPAD_PX: f32 = 16.0;
    pub const RADIUS_FULL_PX: f32 = 9999.0;

    // Motion Timings
    pub const ANIM_FAST_MS: u64 = 150;
    pub const ANIM_NORMAL_MS: u64 = 250;
    pub const ANIM_SLOW_MS: u64 = 350;
    pub const ANIM_CARD_FOCUS_MS: u64 = 380;
    pub const ANIM_CARD_MORPH_MS: u64 = 480;
    pub const ANIM_DRAWER_SLIDE_MS: u64 = 420;
    pub const ANIM_DOWNLOAD_PEEK_MS: u64 = 2000;
    pub const ANIM_COPIED_FEEDBACK_MS: u64 = 1500;
    pub const ANIM_CARET_BLINK_MS: u64 = 500;
    pub const ANIM_PROGRESS_THROTTLE_MS: u64 = 80;
    pub const ANIM_BG_CROSSFADE_MS: u64 = 520;
    pub const ANIM_BG_AMBIENT_CYCLE_MS: u64 = 24_000;

    // Opacity Constants
    pub const OPACITY_HOVER_SUBTLE: f32 = 0.90;
    pub const OPACITY_HOVER_MUTED: f32 = 0.85;
    pub const OPACITY_RING_PULSE_MIN: f32 = 0.15;
    pub const OPACITY_RING_PULSE_RANGE: f32 = 0.85;
}

/// Semantic chart/accent colors for the unified Storage breakdown cards.
pub struct StoragePalette;

impl StoragePalette {
    pub const GAME_BLUE: Hsla = gpui::hsla(217.2 / 360.0, 0.91, 0.60, 1.0);
    pub const GAME_CYAN: Hsla = gpui::hsla(188.7 / 360.0, 0.94, 0.43, 1.0);
    pub const GAME_PURPLE: Hsla = gpui::hsla(270.7 / 360.0, 0.91, 0.65, 1.0);
    pub const GAME_AMBER: Hsla = gpui::hsla(37.7 / 360.0, 0.92, 0.50, 1.0);
    pub const GAME_EMERALD: Hsla = gpui::hsla(160.1 / 360.0, 0.84, 0.39, 1.0);
    pub const LOCAL_SLATE: Hsla = gpui::hsla(215.4 / 360.0, 0.16, 0.47, 1.0);

    pub const PREFIX_MAGENTA: Hsla = gpui::hsla(292.2 / 360.0, 0.84, 0.61, 1.0);
    pub const PREFIX_PURPLE: Hsla = gpui::hsla(270.7 / 360.0, 0.91, 0.65, 1.0);
    pub const PREFIX_PINK: Hsla = gpui::hsla(330.4 / 360.0, 0.81, 0.60, 1.0);
    pub const PREFIX_INDIGO: Hsla = gpui::hsla(238.7 / 360.0, 0.84, 0.67, 1.0);
    pub const PREFIX_CYAN: Hsla = gpui::hsla(188.7 / 360.0, 0.94, 0.43, 1.0);
    pub const LEGACY_AMBER: Hsla = gpui::hsla(37.7 / 360.0, 0.92, 0.50, 1.0);

    pub const GAME_SEGMENTS: [Hsla; 5] = [
        Self::GAME_BLUE,
        Self::GAME_CYAN,
        Self::GAME_PURPLE,
        Self::GAME_AMBER,
        Self::GAME_EMERALD,
    ];

    pub const PREFIX_SEGMENTS: [Hsla; 5] = [
        Self::PREFIX_MAGENTA,
        Self::PREFIX_PURPLE,
        Self::PREFIX_PINK,
        Self::PREFIX_INDIGO,
        Self::PREFIX_CYAN,
    ];
}

const fn shift_lightness(mut color: Hsla, delta: f32) -> Hsla {
    color.color.lightness = (color.color.lightness + delta).clamp(0.0, 1.0);
    color
}

const fn derive_hover(color: Hsla) -> Hsla {
    let delta = if color.color.lightness > 0.82 {
        -0.08
    } else {
        0.07
    };
    shift_lightness(color, delta)
}

const fn derive_active(color: Hsla) -> Hsla {
    let delta = if color.color.lightness < 0.18 {
        0.08
    } else {
        -0.06
    };
    shift_lightness(color, delta)
}

const fn with_alpha(mut color: Hsla, alpha: f32) -> Hsla {
    color.alpha = alpha.clamp(0.0, 1.0);
    color
}

/// Layer 2: Semantic color tokens consumed by all UI primitives and shell views.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorTokens {
    // Surfaces & Overlays
    pub bg_canvas: Hsla,
    pub bg_sidebar: Hsla,
    pub bg_surface: Hsla,
    pub bg_surface_hover: Hsla,
    pub bg_surface_elevated: Hsla,
    pub bg_modal: Hsla,
    pub bg_tooltip: Hsla,
    pub bg_input: Hsla,
    pub bg_input_disabled: Hsla,
    pub bg_overlay_dim: Hsla,
    pub bg_drawer_backdrop: Hsla,
    pub bg_hero_scrim: Hsla,
    pub bg_detail_focus_dim: Hsla,
    pub bg_hud_pill: Hsla,
    pub bg_fallback_start: Hsla,
    pub bg_fallback_end: Hsla,
    pub transparent: Hsla,

    // Typography Ink
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_on_accent: Hsla,
    pub text_on_bright: Hsla,

    // Borders & Dividers
    pub border_subtle: Hsla,
    pub border_strong: Hsla,
    pub border_focus: Hsla,
    pub border_divider: Hsla,

    // Brand Accent & Derived States
    pub accent_primary: Hsla,
    pub accent_hover: Hsla,
    pub accent_active: Hsla,
    pub accent_soft: Hsla,
    pub accent_glow: Hsla,
    pub selection_bg: Hsla,

    // Semantic Button / Action Colors (Static)
    pub action_download: Hsla,
    pub action_download_hover: Hsla,
    pub action_update: Hsla,
    pub action_update_hover: Hsla,
    pub action_resume: Hsla,
    pub action_resume_hover: Hsla,
    pub action_pause: Hsla,
    pub action_pause_hover: Hsla,
    pub action_queued: Hsla,
    pub action_queued_hover: Hsla,

    // Status & Feedback
    pub danger: Hsla,
    pub danger_hover: Hsla,
    pub danger_soft: Hsla,
    pub success: Hsla,
    pub success_soft: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub info: Hsla,
    pub info_soft: Hsla,

    // Charts & Telemetry
    pub chart_network_stroke: Hsla,
    pub chart_network_fill: Hsla,
    pub chart_disk_stroke: Hsla,
    pub chart_disk_fill: Hsla,
    pub chart_grid_line: Hsla,
    pub ring_track: Hsla,
    pub ring_fill: Hsla,

    // Gamepad Mode Surfaces & Borders
    pub bg_gamepad_sheet: Hsla,
    pub bg_gamepad_drawer: Hsla,
    pub bg_gamepad_card: Hsla,
    pub bg_gamepad_scrim_bottom: Hsla,
    pub border_gamepad_card_focus: Hsla,
}

impl Default for ColorTokens {
    fn default() -> Self {
        Self::from_accent(RootPalette::ACCENT_PRIMARY)
    }
}

impl ColorTokens {
    /// Builds the semantic color palette anchored to a primary brand accent.
    pub const fn from_accent(accent: Hsla) -> Self {
        let accent_hover = derive_hover(accent);
        let accent_active = derive_active(accent);

        Self {
            bg_canvas: RootPalette::SURFACE_950,
            bg_sidebar: RootPalette::SURFACE_900,
            bg_surface: RootPalette::SURFACE_850,
            bg_surface_hover: RootPalette::SURFACE_800,
            bg_surface_elevated: RootPalette::SURFACE_750,
            bg_modal: RootPalette::SURFACE_900,
            bg_tooltip: RootPalette::SURFACE_750,
            bg_input: RootPalette::SURFACE_950,
            bg_input_disabled: RootPalette::SURFACE_900,
            bg_overlay_dim: RootPalette::OVERLAY_DIM,
            bg_drawer_backdrop: RootPalette::OVERLAY_DRAWER_BACKDROP,
            bg_hero_scrim: RootPalette::OVERLAY_HERO_SCRIM,
            bg_detail_focus_dim: RootPalette::OVERLAY_DETAIL_FOCUS_DIM,
            bg_hud_pill: with_alpha(RootPalette::SURFACE_950, 0.68),
            bg_fallback_start: shift_lightness(RootPalette::SURFACE_950, 0.04),
            bg_fallback_end: RootPalette::SURFACE_950,
            transparent: RootPalette::TRANSPARENT,

            text_primary: RootPalette::INK_50,
            text_secondary: RootPalette::INK_300,
            text_muted: RootPalette::INK_500,
            text_on_accent: RootPalette::INK_50,
            text_on_bright: RootPalette::INK_950,

            border_subtle: RootPalette::HAIRLINE_SUBTLE,
            border_strong: RootPalette::HAIRLINE_STRONG,
            border_focus: RootPalette::INK_50,
            border_divider: RootPalette::HAIRLINE_DIVIDER,

            accent_primary: accent,
            accent_hover,
            accent_active,
            accent_soft: with_alpha(accent, 0.16),
            accent_glow: with_alpha(accent, 0.35),
            selection_bg: with_alpha(accent, 0.28),

            action_download: RootPalette::BLUE_500,
            action_download_hover: derive_hover(RootPalette::BLUE_500),
            action_update: RootPalette::GREEN_500,
            action_update_hover: derive_hover(RootPalette::GREEN_500),
            action_resume: RootPalette::AMBER_500,
            action_resume_hover: derive_hover(RootPalette::AMBER_500),
            action_pause: RootPalette::YELLOW_500,
            action_pause_hover: derive_hover(RootPalette::YELLOW_500),
            action_queued: RootPalette::SURFACE_700,
            action_queued_hover: derive_hover(RootPalette::SURFACE_700),

            danger: RootPalette::RED_500,
            danger_hover: derive_hover(RootPalette::RED_500),
            danger_soft: with_alpha(RootPalette::RED_500, 0.16),
            success: RootPalette::GREEN_500,
            success_soft: with_alpha(RootPalette::GREEN_500, 0.16),
            warning: RootPalette::AMBER_500,
            warning_soft: with_alpha(RootPalette::AMBER_500, 0.16),
            info: RootPalette::BLUE_500,
            info_soft: with_alpha(RootPalette::BLUE_500, 0.16),

            chart_network_stroke: RootPalette::BLUE_500,
            chart_network_fill: with_alpha(RootPalette::BLUE_500, 0.20),
            chart_disk_stroke: accent,
            chart_disk_fill: with_alpha(accent, 0.18),
            chart_grid_line: RootPalette::HAIRLINE_DIVIDER,
            ring_track: RootPalette::HAIRLINE_STRONG,
            ring_fill: accent,

            bg_gamepad_sheet: RootPalette::SURFACE_GAMEPAD_SHEET,
            bg_gamepad_drawer: RootPalette::SURFACE_GAMEPAD_DRAWER,
            bg_gamepad_card: RootPalette::SURFACE_GAMEPAD_CARD,
            bg_gamepad_scrim_bottom: RootPalette::OVERLAY_GAMEPAD_SCRIM_BOTTOM,
            border_gamepad_card_focus: with_alpha(accent, 0.90),
        }
    }
}

/// Layout spacing, sizing, and structural dimensions in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleTokens {
    pub sidebar_width_px: f32,
    pub space_xxs_px: f32,
    pub space_xs_px: f32,
    pub space_sm_px: f32,
    pub space_md_px: f32,
    pub space_lg_px: f32,
    pub space_xl_px: f32,
    pub space_xxl_px: f32,
    pub border_thin_px: f32,
    pub border_focus_px: f32,
    pub icon_sm_px: f32,
    pub icon_md_px: f32,
    pub icon_lg_px: f32,
    pub control_height_sm_px: f32,
    pub control_height_md_px: f32,
    pub control_height_lg_px: f32,
    pub toggle_track_width_px: f32,
    pub toggle_track_height_px: f32,
    pub toggle_knob_size_px: f32,
    pub radio_size_px: f32,
    pub radio_dot_size_px: f32,
    pub modal_max_width_px: f32,
    pub modal_wide_max_width_px: f32,
    pub modal_header_height_px: f32,
    pub dialog_max_width_px: f32,
    pub tab_bar_height_px: f32,
    pub disk_bar_height_px: f32,
    pub dropdown_menu_max_height_px: f32,
    pub tooltip_offset_px: f32,
    pub tooltip_max_width_px: f32,
    pub chart_stroke_px: f32,
    pub chart_dot_size_px: f32,
    pub ring_stroke_px: f32,
    pub ring_size_px: f32,
    pub drawer_width_px: f32,
    pub context_menu_width_px: f32,
    pub context_menu_height_px: f32,
    pub sidebar_item_size_px: f32,
    pub badge_size_px: f32,
    pub pulsing_dot_size_px: f32,
    pub top_bar_ring_size_px: f32,
    pub modal_scroll_max_height_px: f32,
    pub downloads_chart_height_px: f32,
    pub drawer_backdrop_blur_px: f32,
    pub detail_backdrop_blur_px: f32,
    pub hud_info_max_width_px: f32,
    pub hud_banner_max_width_px: f32,
    pub hud_action_btn_min_width_px: f32,
    pub hud_telemetry_min_width_px: f32,
    pub hud_progress_bar_height_px: f32,
    pub hud_game_icon_size_px: f32,
    pub list_item_height_sm_px: f32,
    pub list_item_height_md_px: f32,
    pub list_item_height_lg_px: f32,
    pub window_min_width_px: f32,
    pub window_min_height_px: f32,
    pub gamepad_badge_height_px: f32,
    pub gamepad_badge_min_width_px: f32,
    pub gamepad_hint_bar_bottom_px: f32,
    pub gamepad_scroll_step_px: f32,
    pub gamepad_pointer_move_threshold_px: f32,
    pub gamepad_card_width_px: f32,
    pub gamepad_card_height_px: f32,
    pub gamepad_card_focused_width_px: f32,
    pub gamepad_card_focused_height_px: f32,
    pub gamepad_card_gap_px: f32,
    pub gamepad_hero_icon_px: f32,
    pub gamepad_detail_icon_px: f32,
    pub gamepad_settings_drawer_width_px: f32,
    pub gamepad_settings_rail_width_px: f32,
    pub gamepad_notifications_drawer_width_px: f32,
    pub gamepad_notifications_drawer_max_height_px: f32,
    pub gamepad_overview_audio_card_width_px: f32,
    pub gamepad_downloads_drawer_max_height_px: f32,
    pub gamepad_topbar_height_px: f32,
    pub gamepad_detail_sheet_min_height_px: f32,
    pub gamepad_hero_title_px: f32,
    pub gamepad_hero_caption_max_w_px: f32,
    pub gamepad_card_icon_px: f32,
    pub gamepad_card_icon_focused_px: f32,
    pub gamepad_add_icon_box_px: f32,
    pub gamepad_guide_bar_height_px: f32,
    pub gamepad_top_scrim_height_px: f32,
    pub gamepad_handle_width_px: f32,
    pub gamepad_downloads_full_max_height_px: f32,
    pub home_brand_logo_width_px: f32,
    pub home_brand_logo_height_px: f32,
    pub slider_track_height_px: f32,
    pub slider_thumb_size_px: f32,
    pub slider_hit_height_px: f32,
    pub slider_tick_width_px: f32,
    pub slider_tick_height_px: f32,
    pub slider_value_min_width_px: f32,
}

impl Default for ScaleTokens {
    fn default() -> Self {
        Self {
            sidebar_width_px: RootPalette::SIDEBAR_WIDTH_PX,
            space_xxs_px: 4.0,
            space_xs_px: 6.0,
            space_sm_px: 8.0,
            space_md_px: 12.0,
            space_lg_px: 16.0,
            space_xl_px: 24.0,
            space_xxl_px: 32.0,
            border_thin_px: 1.0,
            border_focus_px: 2.0,
            icon_sm_px: 16.0,
            icon_md_px: 20.0,
            icon_lg_px: 24.0,
            control_height_sm_px: 32.0,
            control_height_md_px: 38.0,
            control_height_lg_px: 44.0,
            toggle_track_width_px: 40.0,
            toggle_track_height_px: 22.0,
            toggle_knob_size_px: 16.0,
            radio_size_px: 18.0,
            radio_dot_size_px: 8.0,
            modal_max_width_px: 560.0,
            modal_wide_max_width_px: 760.0,
            modal_header_height_px: 52.0,
            dialog_max_width_px: 440.0,
            tab_bar_height_px: 42.0,
            disk_bar_height_px: 12.0,
            dropdown_menu_max_height_px: 280.0,
            tooltip_offset_px: 6.0,
            tooltip_max_width_px: 280.0,
            chart_stroke_px: 2.0,
            chart_dot_size_px: 6.0,
            ring_stroke_px: 2.5,
            ring_size_px: 32.0,
            drawer_width_px: 360.0,
            context_menu_width_px: 190.0,
            context_menu_height_px: 260.0,
            sidebar_item_size_px: 44.0,
            badge_size_px: 18.0,
            pulsing_dot_size_px: 8.0,
            top_bar_ring_size_px: 24.0,
            modal_scroll_max_height_px: 420.0,
            downloads_chart_height_px: 112.0,
            drawer_backdrop_blur_px: 16.0,
            detail_backdrop_blur_px: 16.0,
            hud_info_max_width_px: 540.0,
            hud_banner_max_width_px: 520.0,
            hud_action_btn_min_width_px: 168.0,
            hud_telemetry_min_width_px: 290.0,
            hud_progress_bar_height_px: 6.0,
            hud_game_icon_size_px: 48.0,
            list_item_height_sm_px: 40.0,
            list_item_height_md_px: 56.0,
            list_item_height_lg_px: 72.0,
            window_min_width_px: 1280.0,
            window_min_height_px: 720.0,
            gamepad_badge_height_px: 22.0,
            gamepad_badge_min_width_px: 22.0,
            gamepad_hint_bar_bottom_px: 14.0,
            gamepad_scroll_step_px: 56.0,
            gamepad_pointer_move_threshold_px: 8.0,
            gamepad_card_width_px: 248.0,
            gamepad_card_height_px: 155.0,
            gamepad_card_focused_width_px: 356.0,
            gamepad_card_focused_height_px: 222.0,
            gamepad_card_gap_px: 18.0,
            gamepad_hero_icon_px: 64.0,
            gamepad_detail_icon_px: 52.0,
            gamepad_settings_drawer_width_px: 900.0,
            gamepad_settings_rail_width_px: 250.0,
            gamepad_notifications_drawer_width_px: 440.0,
            gamepad_notifications_drawer_max_height_px: 480.0,
            gamepad_overview_audio_card_width_px: 420.0,
            gamepad_downloads_drawer_max_height_px: 460.0,
            gamepad_topbar_height_px: 56.0,
            gamepad_detail_sheet_min_height_px: 380.0,
            gamepad_hero_title_px: 38.0,
            gamepad_hero_caption_max_w_px: 580.0,
            gamepad_card_icon_px: 26.0,
            gamepad_card_icon_focused_px: 32.0,
            gamepad_add_icon_box_px: 46.0,
            gamepad_guide_bar_height_px: 42.0,
            gamepad_top_scrim_height_px: 120.0,
            gamepad_handle_width_px: 44.0,
            gamepad_downloads_full_max_height_px: 580.0,
            home_brand_logo_width_px: 304.0,
            home_brand_logo_height_px: 114.0,
            slider_track_height_px: 6.0,
            slider_thumb_size_px: 16.0,
            slider_hit_height_px: 28.0,
            slider_tick_width_px: 2.0,
            slider_tick_height_px: 12.0,
            slider_value_min_width_px: 48.0,
        }
    }
}

impl ScaleTokens {
    /// Builds scaled layout dimensions from `ui_scale` and `effective_font_scale`.
    pub fn scaled(ui_scale: f32, effective_font_scale: f32) -> Self {
        let base = Self::default();
        Self {
            sidebar_width_px: base.sidebar_width_px * ui_scale,
            space_xxs_px: base.space_xxs_px * ui_scale,
            space_xs_px: base.space_xs_px * ui_scale,
            space_sm_px: base.space_sm_px * ui_scale,
            space_md_px: base.space_md_px * ui_scale,
            space_lg_px: base.space_lg_px * ui_scale,
            space_xl_px: base.space_xl_px * ui_scale,
            space_xxl_px: base.space_xxl_px * ui_scale,
            border_thin_px: (base.border_thin_px * ui_scale).max(1.0),
            border_focus_px: (base.border_focus_px * ui_scale).max(1.5),
            icon_sm_px: base.icon_sm_px * ui_scale,
            icon_md_px: base.icon_md_px * ui_scale,
            icon_lg_px: base.icon_lg_px * ui_scale,
            control_height_sm_px: base.control_height_sm_px * ui_scale,
            control_height_md_px: base.control_height_md_px * ui_scale,
            control_height_lg_px: base.control_height_lg_px * ui_scale,
            toggle_track_width_px: base.toggle_track_width_px * ui_scale,
            toggle_track_height_px: base.toggle_track_height_px * ui_scale,
            toggle_knob_size_px: base.toggle_knob_size_px * ui_scale,
            radio_size_px: base.radio_size_px * ui_scale,
            radio_dot_size_px: base.radio_dot_size_px * ui_scale,
            modal_max_width_px: base.modal_max_width_px * ui_scale,
            modal_wide_max_width_px: base.modal_wide_max_width_px * ui_scale,
            modal_header_height_px: base.modal_header_height_px * ui_scale,
            dialog_max_width_px: base.dialog_max_width_px * ui_scale,
            tab_bar_height_px: base.tab_bar_height_px * ui_scale,
            disk_bar_height_px: base.disk_bar_height_px * ui_scale,
            dropdown_menu_max_height_px: base.dropdown_menu_max_height_px * ui_scale,
            tooltip_offset_px: base.tooltip_offset_px * ui_scale,
            tooltip_max_width_px: base.tooltip_max_width_px * ui_scale,
            chart_stroke_px: (base.chart_stroke_px * ui_scale).max(1.0),
            chart_dot_size_px: base.chart_dot_size_px * ui_scale,
            ring_stroke_px: (base.ring_stroke_px * ui_scale).max(1.0),
            ring_size_px: base.ring_size_px * ui_scale,
            drawer_width_px: base.drawer_width_px * ui_scale,
            context_menu_width_px: base.context_menu_width_px * ui_scale,
            context_menu_height_px: base.context_menu_height_px * ui_scale,
            sidebar_item_size_px: base.sidebar_item_size_px * ui_scale,
            badge_size_px: base.badge_size_px * ui_scale,
            pulsing_dot_size_px: base.pulsing_dot_size_px * ui_scale,
            top_bar_ring_size_px: base.top_bar_ring_size_px * ui_scale,
            modal_scroll_max_height_px: (base.modal_scroll_max_height_px * ui_scale).min(520.0),
            downloads_chart_height_px: base.downloads_chart_height_px * ui_scale,
            drawer_backdrop_blur_px: (base.drawer_backdrop_blur_px * ui_scale).clamp(8.0, 24.0),
            detail_backdrop_blur_px: (base.detail_backdrop_blur_px * ui_scale).clamp(8.0, 24.0),
            hud_info_max_width_px: base.hud_info_max_width_px * ui_scale,
            hud_banner_max_width_px: base.hud_banner_max_width_px * ui_scale,
            hud_action_btn_min_width_px: base.hud_action_btn_min_width_px * ui_scale,
            hud_telemetry_min_width_px: base.hud_telemetry_min_width_px * ui_scale,
            hud_progress_bar_height_px: base.hud_progress_bar_height_px * ui_scale,
            hud_game_icon_size_px: base.hud_game_icon_size_px * ui_scale,
            list_item_height_sm_px: base.list_item_height_sm_px * ui_scale,
            list_item_height_md_px: base.list_item_height_md_px * ui_scale,
            list_item_height_lg_px: base.list_item_height_lg_px * ui_scale,
            window_min_width_px: base.window_min_width_px,
            window_min_height_px: base.window_min_height_px,
            gamepad_badge_height_px: base.gamepad_badge_height_px * ui_scale,
            gamepad_badge_min_width_px: base.gamepad_badge_min_width_px * ui_scale,
            gamepad_hint_bar_bottom_px: base.gamepad_hint_bar_bottom_px * ui_scale,
            gamepad_scroll_step_px: base.gamepad_scroll_step_px * ui_scale,
            gamepad_pointer_move_threshold_px: base.gamepad_pointer_move_threshold_px,
            gamepad_card_width_px: base.gamepad_card_width_px * ui_scale,
            gamepad_card_height_px: base.gamepad_card_height_px * ui_scale,
            gamepad_card_focused_width_px: base.gamepad_card_focused_width_px * ui_scale,
            gamepad_card_focused_height_px: base.gamepad_card_focused_height_px * ui_scale,
            gamepad_card_gap_px: base.gamepad_card_gap_px * ui_scale,
            gamepad_hero_icon_px: base.gamepad_hero_icon_px * ui_scale,
            gamepad_detail_icon_px: base.gamepad_detail_icon_px * ui_scale,
            gamepad_settings_drawer_width_px: (base.gamepad_settings_drawer_width_px * ui_scale)
                .min(1160.0),
            gamepad_settings_rail_width_px: (base.gamepad_settings_rail_width_px * ui_scale)
                .min(340.0),
            gamepad_notifications_drawer_width_px: (base.gamepad_notifications_drawer_width_px
                * ui_scale)
                .min(560.0),
            gamepad_notifications_drawer_max_height_px:
                (base.gamepad_notifications_drawer_max_height_px * ui_scale).min(580.0),
            gamepad_overview_audio_card_width_px: base.gamepad_overview_audio_card_width_px
                * ui_scale,
            gamepad_downloads_drawer_max_height_px: (base.gamepad_downloads_drawer_max_height_px
                * ui_scale)
                .min(580.0),
            gamepad_topbar_height_px: base.gamepad_topbar_height_px * ui_scale,
            gamepad_detail_sheet_min_height_px: base.gamepad_detail_sheet_min_height_px * ui_scale,
            gamepad_hero_title_px: base.gamepad_hero_title_px * effective_font_scale,
            gamepad_hero_caption_max_w_px: base.gamepad_hero_caption_max_w_px * ui_scale,
            gamepad_card_icon_px: base.gamepad_card_icon_px * ui_scale,
            gamepad_card_icon_focused_px: base.gamepad_card_icon_focused_px * ui_scale,
            gamepad_add_icon_box_px: base.gamepad_add_icon_box_px * ui_scale,
            gamepad_guide_bar_height_px: base.gamepad_guide_bar_height_px * ui_scale,
            gamepad_top_scrim_height_px: base.gamepad_top_scrim_height_px * ui_scale,
            gamepad_handle_width_px: base.gamepad_handle_width_px * ui_scale,
            gamepad_downloads_full_max_height_px: (base.gamepad_downloads_full_max_height_px
                * ui_scale)
                .min(640.0),
            home_brand_logo_width_px: base.home_brand_logo_width_px * ui_scale,
            home_brand_logo_height_px: base.home_brand_logo_height_px * ui_scale,
            slider_track_height_px: (base.slider_track_height_px * ui_scale).max(4.0),
            slider_thumb_size_px: (base.slider_thumb_size_px * ui_scale).max(12.0),
            slider_hit_height_px: (base.slider_hit_height_px * ui_scale).max(20.0),
            slider_tick_width_px: (base.slider_tick_width_px * ui_scale).max(1.5),
            slider_tick_height_px: (base.slider_tick_height_px * ui_scale).max(8.0),
            slider_value_min_width_px: base.slider_value_min_width_px * effective_font_scale,
        }
    }

    pub const fn sidebar_width(&self) -> Pixels {
        px(self.sidebar_width_px)
    }

    pub const fn space_xxs(&self) -> Pixels {
        px(self.space_xxs_px)
    }

    pub const fn space_xs(&self) -> Pixels {
        px(self.space_xs_px)
    }

    pub const fn space_sm(&self) -> Pixels {
        px(self.space_sm_px)
    }

    pub const fn space_md(&self) -> Pixels {
        px(self.space_md_px)
    }

    pub const fn space_lg(&self) -> Pixels {
        px(self.space_lg_px)
    }

    pub const fn space_xl(&self) -> Pixels {
        px(self.space_xl_px)
    }

    pub const fn space_xxl(&self) -> Pixels {
        px(self.space_xxl_px)
    }

    pub const fn border_thin(&self) -> Pixels {
        px(self.border_thin_px)
    }

    pub const fn border_focus(&self) -> Pixels {
        px(self.border_focus_px)
    }

    pub const fn gamepad_badge_height(&self) -> Pixels {
        px(self.gamepad_badge_height_px)
    }

    pub const fn gamepad_badge_min_width(&self) -> Pixels {
        px(self.gamepad_badge_min_width_px)
    }

    pub const fn gamepad_hint_bar_bottom(&self) -> Pixels {
        px(self.gamepad_hint_bar_bottom_px)
    }

    pub const fn gamepad_scroll_step(&self) -> Pixels {
        px(self.gamepad_scroll_step_px)
    }

    pub const fn gamepad_card_width(&self) -> Pixels {
        px(self.gamepad_card_width_px)
    }

    pub const fn gamepad_card_height(&self) -> Pixels {
        px(self.gamepad_card_height_px)
    }

    pub const fn gamepad_card_focused_width(&self) -> Pixels {
        px(self.gamepad_card_focused_width_px)
    }

    pub const fn gamepad_card_focused_height(&self) -> Pixels {
        px(self.gamepad_card_focused_height_px)
    }

    pub const fn gamepad_card_gap(&self) -> Pixels {
        px(self.gamepad_card_gap_px)
    }

    pub const fn gamepad_hero_icon(&self) -> Pixels {
        px(self.gamepad_hero_icon_px)
    }

    pub const fn gamepad_detail_icon(&self) -> Pixels {
        px(self.gamepad_detail_icon_px)
    }

    pub const fn gamepad_settings_drawer_width(&self) -> Pixels {
        px(self.gamepad_settings_drawer_width_px)
    }

    pub const fn gamepad_settings_rail_width(&self) -> Pixels {
        px(self.gamepad_settings_rail_width_px)
    }

    pub const fn gamepad_notifications_drawer_width(&self) -> Pixels {
        px(self.gamepad_notifications_drawer_width_px)
    }

    pub const fn gamepad_notifications_drawer_max_height(&self) -> Pixels {
        px(self.gamepad_notifications_drawer_max_height_px)
    }

    pub const fn gamepad_overview_audio_card_width(&self) -> Pixels {
        px(self.gamepad_overview_audio_card_width_px)
    }

    pub const fn gamepad_downloads_drawer_max_height(&self) -> Pixels {
        px(self.gamepad_downloads_drawer_max_height_px)
    }

    pub const fn gamepad_topbar_height(&self) -> Pixels {
        px(self.gamepad_topbar_height_px)
    }

    pub const fn home_brand_logo_width(&self) -> Pixels {
        px(self.home_brand_logo_width_px)
    }

    pub const fn home_brand_logo_height(&self) -> Pixels {
        px(self.home_brand_logo_height_px)
    }

    pub const fn slider_track_height(&self) -> Pixels {
        px(self.slider_track_height_px)
    }

    pub const fn slider_thumb_size(&self) -> Pixels {
        px(self.slider_thumb_size_px)
    }

    pub const fn slider_hit_height(&self) -> Pixels {
        px(self.slider_hit_height_px)
    }

    pub const fn slider_tick_width(&self) -> Pixels {
        px(self.slider_tick_width_px)
    }

    pub const fn slider_tick_height(&self) -> Pixels {
        px(self.slider_tick_height_px)
    }

    pub const fn slider_value_min_width(&self) -> Pixels {
        px(self.slider_value_min_width_px)
    }

    pub const fn gamepad_detail_sheet_min_height(&self) -> Pixels {
        px(self.gamepad_detail_sheet_min_height_px)
    }

    pub const fn gamepad_hero_title(&self) -> Pixels {
        px(self.gamepad_hero_title_px)
    }

    pub const fn gamepad_hero_caption_max_w(&self) -> Pixels {
        px(self.gamepad_hero_caption_max_w_px)
    }

    pub const fn gamepad_card_icon(&self) -> Pixels {
        px(self.gamepad_card_icon_px)
    }

    pub const fn gamepad_card_icon_focused(&self) -> Pixels {
        px(self.gamepad_card_icon_focused_px)
    }

    pub const fn gamepad_add_icon_box(&self) -> Pixels {
        px(self.gamepad_add_icon_box_px)
    }

    pub const fn gamepad_guide_bar_height(&self) -> Pixels {
        px(self.gamepad_guide_bar_height_px)
    }

    pub const fn gamepad_top_scrim_height(&self) -> Pixels {
        px(self.gamepad_top_scrim_height_px)
    }

    pub const fn gamepad_handle_width(&self) -> Pixels {
        px(self.gamepad_handle_width_px)
    }

    pub const fn gamepad_downloads_full_max_height(&self) -> Pixels {
        px(self.gamepad_downloads_full_max_height_px)
    }

    pub const fn icon_sm(&self) -> Pixels {
        px(self.icon_sm_px)
    }

    pub const fn icon_md(&self) -> Pixels {
        px(self.icon_md_px)
    }

    pub const fn icon_lg(&self) -> Pixels {
        px(self.icon_lg_px)
    }

    pub const fn control_height_sm(&self) -> Pixels {
        px(self.control_height_sm_px)
    }

    pub const fn control_height_md(&self) -> Pixels {
        px(self.control_height_md_px)
    }

    pub const fn control_height_lg(&self) -> Pixels {
        px(self.control_height_lg_px)
    }

    pub const fn toggle_track_width(&self) -> Pixels {
        px(self.toggle_track_width_px)
    }

    pub const fn toggle_track_height(&self) -> Pixels {
        px(self.toggle_track_height_px)
    }

    pub const fn toggle_knob_size(&self) -> Pixels {
        px(self.toggle_knob_size_px)
    }

    pub const fn radio_size(&self) -> Pixels {
        px(self.radio_size_px)
    }

    pub const fn radio_dot_size(&self) -> Pixels {
        px(self.radio_dot_size_px)
    }

    pub const fn modal_max_width(&self) -> Pixels {
        px(self.modal_max_width_px)
    }

    pub const fn modal_wide_max_width(&self) -> Pixels {
        px(self.modal_wide_max_width_px)
    }

    pub const fn modal_header_height(&self) -> Pixels {
        px(self.modal_header_height_px)
    }

    pub const fn dialog_max_width(&self) -> Pixels {
        px(self.dialog_max_width_px)
    }

    pub const fn tab_bar_height(&self) -> Pixels {
        px(self.tab_bar_height_px)
    }

    pub const fn disk_bar_height(&self) -> Pixels {
        px(self.disk_bar_height_px)
    }

    pub const fn dropdown_menu_max_height(&self) -> Pixels {
        px(self.dropdown_menu_max_height_px)
    }

    pub const fn tooltip_offset(&self) -> Pixels {
        px(self.tooltip_offset_px)
    }

    pub const fn tooltip_max_width(&self) -> Pixels {
        px(self.tooltip_max_width_px)
    }

    pub const fn chart_stroke(&self) -> Pixels {
        px(self.chart_stroke_px)
    }

    pub const fn chart_dot_size(&self) -> Pixels {
        px(self.chart_dot_size_px)
    }

    pub const fn ring_stroke(&self) -> Pixels {
        px(self.ring_stroke_px)
    }

    pub const fn ring_size(&self) -> Pixels {
        px(self.ring_size_px)
    }

    pub const fn drawer_width(&self) -> Pixels {
        px(self.drawer_width_px)
    }

    pub const fn context_menu_width(&self) -> Pixels {
        px(self.context_menu_width_px)
    }

    pub const fn context_menu_height(&self) -> Pixels {
        px(self.context_menu_height_px)
    }

    pub const fn sidebar_item_size(&self) -> Pixels {
        px(self.sidebar_item_size_px)
    }

    pub const fn badge_size(&self) -> Pixels {
        px(self.badge_size_px)
    }

    pub const fn pulsing_dot_size(&self) -> Pixels {
        px(self.pulsing_dot_size_px)
    }

    pub const fn top_bar_ring_size(&self) -> Pixels {
        px(self.top_bar_ring_size_px)
    }

    pub const fn modal_scroll_max_height(&self) -> Pixels {
        px(self.modal_scroll_max_height_px)
    }

    pub const fn downloads_chart_height(&self) -> Pixels {
        px(self.downloads_chart_height_px)
    }

    pub const fn drawer_backdrop_blur(&self) -> Pixels {
        px(self.drawer_backdrop_blur_px)
    }

    pub const fn detail_backdrop_blur(&self) -> Pixels {
        px(self.detail_backdrop_blur_px)
    }

    pub const fn hud_info_max_width(&self) -> Pixels {
        px(self.hud_info_max_width_px)
    }

    pub const fn hud_banner_max_width(&self) -> Pixels {
        px(self.hud_banner_max_width_px)
    }

    pub const fn hud_action_btn_min_width(&self) -> Pixels {
        px(self.hud_action_btn_min_width_px)
    }

    pub const fn hud_telemetry_min_width(&self) -> Pixels {
        px(self.hud_telemetry_min_width_px)
    }

    pub const fn hud_progress_bar_height(&self) -> Pixels {
        px(self.hud_progress_bar_height_px)
    }

    pub const fn hud_game_icon_size(&self) -> Pixels {
        px(self.hud_game_icon_size_px)
    }

    pub const fn list_item_height_sm(&self) -> Pixels {
        px(self.list_item_height_sm_px)
    }

    pub const fn list_item_height_md(&self) -> Pixels {
        px(self.list_item_height_md_px)
    }

    pub const fn list_item_height_lg(&self) -> Pixels {
        px(self.list_item_height_lg_px)
    }

    /// Converts raw pixel values dynamically derived from animation interpolations
    /// into logical GPUI `Pixels` without raw literals in widget files.
    pub const fn pixels(&self, val: f32) -> Pixels {
        px(val)
    }
}

/// Corner radius tokens as GPUI `Pixels`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadiusTokens {
    pub xs: Pixels,
    pub sm: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
    pub xl: Pixels,
    pub card_gamepad_px: f32,
    pub full: Pixels,
}

impl Default for RadiusTokens {
    fn default() -> Self {
        Self {
            xs: px(RootPalette::RADIUS_XS_PX),
            sm: px(RootPalette::RADIUS_SM_PX),
            md: px(RootPalette::RADIUS_MD_PX),
            lg: px(RootPalette::RADIUS_LG_PX),
            xl: px(RootPalette::RADIUS_XL_PX),
            card_gamepad_px: RootPalette::RADIUS_CARD_GAMEPAD_PX,
            full: px(RootPalette::RADIUS_FULL_PX),
        }
    }
}

impl RadiusTokens {
    /// Builds corner radii scaled by `ui_scale` while preserving pill `full`.
    pub fn scaled(ui_scale: f32) -> Self {
        let base = Self::default();
        Self {
            xs: px(RootPalette::RADIUS_XS_PX * ui_scale),
            sm: px(RootPalette::RADIUS_SM_PX * ui_scale),
            md: px(RootPalette::RADIUS_MD_PX * ui_scale),
            lg: px(RootPalette::RADIUS_LG_PX * ui_scale),
            xl: px(RootPalette::RADIUS_XL_PX * ui_scale),
            card_gamepad_px: RootPalette::RADIUS_CARD_GAMEPAD_PX * ui_scale,
            full: base.full,
        }
    }

    pub const fn card_gamepad(&self) -> Pixels {
        px(self.card_gamepad_px)
    }
}

/// Font family names and type scale sizes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypographyTokens {
    pub font_sans: &'static str,
    pub font_mono: &'static str,
    pub xs_px: f32,
    pub sm_px: f32,
    pub body_px: f32,
    pub lg_px: f32,
    pub title_px: f32,
    pub heading_px: f32,
    pub hero_px: f32,
}

impl Default for TypographyTokens {
    fn default() -> Self {
        Self {
            font_sans: "Inter",
            font_mono: "JetBrains Mono",
            xs_px: 11.0,
            sm_px: 12.0,
            body_px: 14.0,
            lg_px: 16.0,
            title_px: 20.0,
            heading_px: 24.0,
            hero_px: 34.0,
        }
    }
}

impl TypographyTokens {
    /// Builds typography sizes scaled by `effective_font_scale`.
    pub fn scaled(effective_font_scale: f32) -> Self {
        let base = Self::default();
        Self {
            font_sans: base.font_sans,
            font_mono: base.font_mono,
            xs_px: base.xs_px * effective_font_scale,
            sm_px: base.sm_px * effective_font_scale,
            body_px: base.body_px * effective_font_scale,
            lg_px: base.lg_px * effective_font_scale,
            title_px: base.title_px * effective_font_scale,
            heading_px: base.heading_px * effective_font_scale,
            hero_px: base.hero_px * effective_font_scale,
        }
    }

    pub const fn xs(&self) -> Pixels {
        px(self.xs_px)
    }

    pub const fn sm(&self) -> Pixels {
        px(self.sm_px)
    }

    pub const fn body(&self) -> Pixels {
        px(self.body_px)
    }

    pub const fn lg(&self) -> Pixels {
        px(self.lg_px)
    }

    pub const fn title(&self) -> Pixels {
        px(self.title_px)
    }

    pub const fn heading(&self) -> Pixels {
        px(self.heading_px)
    }

    pub const fn hero(&self) -> Pixels {
        px(self.hero_px)
    }
}

/// Animation duration tokens in milliseconds and `std::time::Duration`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotionTokens {
    pub fast_ms: u64,
    pub normal_ms: u64,
    pub slow_ms: u64,
    pub card_focus_ms: u64,
    pub card_morph_ms: u64,
    pub drawer_slide_ms: u64,
    pub download_peek_ms: u64,
    pub copied_feedback_ms: u64,
    pub caret_blink_ms: u64,
    pub progress_throttle_ms: u64,
    pub bg_crossfade_ms: u64,
    pub bg_ambient_cycle_ms: u64,
}

impl Default for MotionTokens {
    fn default() -> Self {
        Self {
            fast_ms: RootPalette::ANIM_FAST_MS,
            normal_ms: RootPalette::ANIM_NORMAL_MS,
            slow_ms: RootPalette::ANIM_SLOW_MS,
            card_focus_ms: RootPalette::ANIM_CARD_FOCUS_MS,
            card_morph_ms: RootPalette::ANIM_CARD_MORPH_MS,
            drawer_slide_ms: RootPalette::ANIM_DRAWER_SLIDE_MS,
            download_peek_ms: RootPalette::ANIM_DOWNLOAD_PEEK_MS,
            copied_feedback_ms: RootPalette::ANIM_COPIED_FEEDBACK_MS,
            caret_blink_ms: RootPalette::ANIM_CARET_BLINK_MS,
            progress_throttle_ms: RootPalette::ANIM_PROGRESS_THROTTLE_MS,
            bg_crossfade_ms: RootPalette::ANIM_BG_CROSSFADE_MS,
            bg_ambient_cycle_ms: RootPalette::ANIM_BG_AMBIENT_CYCLE_MS,
        }
    }
}

impl MotionTokens {
    pub const fn fast(&self) -> Duration {
        Duration::from_millis(self.fast_ms)
    }

    pub const fn normal(&self) -> Duration {
        Duration::from_millis(self.normal_ms)
    }

    pub const fn slow(&self) -> Duration {
        Duration::from_millis(self.slow_ms)
    }

    pub const fn card_focus(&self) -> Duration {
        Duration::from_millis(self.card_focus_ms)
    }

    pub const fn card_morph(&self) -> Duration {
        Duration::from_millis(self.card_morph_ms)
    }

    pub const fn bg_crossfade(&self) -> Duration {
        Duration::from_millis(self.bg_crossfade_ms)
    }

    pub const fn bg_ambient_cycle(&self) -> Duration {
        Duration::from_millis(self.bg_ambient_cycle_ms)
    }

    pub const fn drawer_slide(&self) -> Duration {
        Duration::from_millis(self.drawer_slide_ms)
    }

    pub const fn download_peek(&self) -> Duration {
        Duration::from_millis(self.download_peek_ms)
    }

    pub const fn copied_feedback(&self) -> Duration {
        Duration::from_millis(self.copied_feedback_ms)
    }

    pub const fn caret_blink(&self) -> Duration {
        Duration::from_millis(self.caret_blink_ms)
    }

    pub const fn progress_throttle(&self) -> Duration {
        Duration::from_millis(self.progress_throttle_ms)
    }
}

/// Interactive and animated opacity tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpacityTokens {
    pub hover_subtle: f32,
    pub hover_muted: f32,
    pub ring_pulse_min: f32,
    pub ring_pulse_range: f32,
}

impl Default for OpacityTokens {
    fn default() -> Self {
        Self {
            hover_subtle: RootPalette::OPACITY_HOVER_SUBTLE,
            hover_muted: RootPalette::OPACITY_HOVER_MUTED,
            ring_pulse_min: RootPalette::OPACITY_RING_PULSE_MIN,
            ring_pulse_range: RootPalette::OPACITY_RING_PULSE_RANGE,
        }
    }
}

/// Complete single-source design token bundle registered as a GPUI `Global`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DesignTokens {
    pub colors: ColorTokens,
    pub scale: ScaleTokens,
    pub radius: RadiusTokens,
    pub typography: TypographyTokens,
    pub motion: MotionTokens,
    pub opacity: OpacityTokens,
}

impl Global for DesignTokens {}

impl DesignTokens {
    /// Builds a display-scaled `DesignTokens` bundle from `ui_scale` and `font_scale`.
    ///
    /// Short-circuits to `Self::default()` at exact `(1.0, 1.0)` to avoid floating-point drift.
    pub fn with_display_scale(ui_scale: f32, font_scale: f32) -> Self {
        if (ui_scale - 1.0).abs() < f32::EPSILON && (font_scale - 1.0).abs() < f32::EPSILON {
            return Self::default();
        }
        let ui_scale = if ui_scale.is_finite() && ui_scale > 0.0 {
            ui_scale.clamp(0.50, 2.00)
        } else {
            1.0
        };
        let font_scale = if font_scale.is_finite() && font_scale > 0.0 {
            font_scale.clamp(0.50, 2.00)
        } else {
            1.0
        };
        let effective_font_scale = (ui_scale * font_scale).clamp(0.50, 2.25);
        Self {
            colors: ColorTokens::default(),
            scale: ScaleTokens::scaled(ui_scale, effective_font_scale),
            radius: RadiusTokens::scaled(ui_scale),
            typography: TypographyTokens::scaled(effective_font_scale),
            motion: MotionTokens::default(),
            opacity: OpacityTokens::default(),
        }
    }
}

/// Observable theme entity that keeps the active `DesignTokens` global synchronized.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ThemeEntity {
    pub active: DesignTokens,
}

impl ThemeEntity {
    pub const fn new(active: DesignTokens) -> Self {
        Self { active }
    }

    /// Replaces the active design tokens, syncs the GPUI global, and notifies observers.
    pub fn set_tokens(&mut self, tokens: DesignTokens, cx: &mut Context<Self>) {
        self.active = tokens;
        cx.set_global(tokens);
        cx.notify();
    }
}

/// Uniform hook trait for reading active design tokens via `cx.tokens()`.
pub trait ThemeExt {
    fn tokens(&self) -> &DesignTokens;
}

impl ThemeExt for App {
    fn tokens(&self) -> &DesignTokens {
        self.global::<DesignTokens>()
    }
}

/// Registers default `DesignTokens` in GPUI global state during app startup.
pub fn init_design_system(cx: &mut App) {
    if !cx.has_global::<DesignTokens>() {
        cx.set_global(DesignTokens::default());
    }
}

/// Returns a magenta outer-glow `BoxShadow` stack for active D-Pad / keyboard focus rings
/// (paired with high-contrast white `border_focus` so focus stands out on all button colors).
pub fn focus_glow_shadow(t: &DesignTokens) -> Vec<gpui::BoxShadow> {
    vec![
        gpui::BoxShadow {
            color: with_alpha(t.colors.accent_primary, 0.55).into(),
            offset: gpui::point(gpui::px(0.0), gpui::px(0.0)),
            blur_radius: t.scale.pixels(12.0),
            spread_radius: t.scale.pixels(2.0),
            inset: false,
        },
        gpui::BoxShadow {
            color: with_alpha(t.colors.accent_primary, 0.35).into(),
            offset: gpui::point(gpui::px(0.0), gpui::px(0.0)),
            blur_radius: t.scale.pixels(4.0),
            spread_radius: t.scale.pixels(1.0),
            inset: false,
        },
    ]
}

/// Client-side window decoration geometry constants (Wayland & X11 CSD).
pub mod csd {
    use super::*;

    pub const SHADOW_INSET_PX: f32 = 10.0;
    pub const CORNER_RADIUS_PX: f32 = 12.0;
    pub const RESIZE_BORDER_PX: f32 = 8.0;
    pub const RESIZE_CORNER_PX: f32 = 16.0;
    pub const DRAG_BAR_HEIGHT_PX: f32 = 44.0;
    pub const DRAG_HOTSPOT_WIDTH_PX: f32 = 180.0;
    pub const DRAG_PILL_WIDTH_PX: f32 = 16.0;
    pub const DRAG_PILL_HEIGHT_PX: f32 = 2.5;
    pub const DRAG_PILL_TOP_PX: f32 = 6.0;
    pub const DRAG_HINT_SLIDE_PX: f32 = 30.0;
    pub const DIVIDER_HEIGHT_PX: f32 = 16.0;
    pub const DIVIDER_WIDTH_PX: f32 = 1.0;

    pub fn shadow_inset(t: &DesignTokens) -> Pixels {
        t.scale.pixels(SHADOW_INSET_PX)
    }

    pub fn corner_radius(t: &DesignTokens) -> Pixels {
        t.scale.pixels(CORNER_RADIUS_PX)
    }

    pub fn resize_border(t: &DesignTokens) -> Pixels {
        t.scale.pixels(RESIZE_BORDER_PX)
    }

    pub fn resize_corner(t: &DesignTokens) -> Pixels {
        t.scale.pixels(RESIZE_CORNER_PX)
    }

    pub fn drag_bar_height(t: &DesignTokens) -> Pixels {
        t.scale.pixels(DRAG_BAR_HEIGHT_PX)
    }

    pub fn drag_hotspot_width(t: &DesignTokens) -> Pixels {
        t.scale.pixels(DRAG_HOTSPOT_WIDTH_PX)
    }

    pub fn drag_pill_width(t: &DesignTokens) -> Pixels {
        t.scale.pixels(DRAG_PILL_WIDTH_PX)
    }

    pub fn drag_pill_height(t: &DesignTokens) -> Pixels {
        t.scale.pixels(DRAG_PILL_HEIGHT_PX)
    }

    pub fn drag_pill_top(t: &DesignTokens) -> Pixels {
        t.scale.pixels(DRAG_PILL_TOP_PX)
    }

    pub fn drag_hint_slide(t: &DesignTokens) -> Pixels {
        t.scale.pixels(DRAG_HINT_SLIDE_PX)
    }

    pub fn divider_height(t: &DesignTokens) -> Pixels {
        t.scale.pixels(DIVIDER_HEIGHT_PX)
    }

    pub fn divider_width(t: &DesignTokens) -> Pixels {
        t.scale.pixels(DIVIDER_WIDTH_PX)
    }

    /// Soft floating window drop shadow rendered inside `shadow_inset` when floating in CSD mode.
    pub fn floating_window_shadow(t: &DesignTokens) -> Vec<gpui::BoxShadow> {
        vec![
            gpui::BoxShadow {
                color: gpui::hsla(0.0, 0.0, 0.0, 0.42).into(),
                offset: gpui::point(gpui::px(0.0), t.scale.pixels(3.0)),
                blur_radius: t.scale.pixels(10.0),
                spread_radius: gpui::px(0.0),
                inset: false,
            },
            gpui::BoxShadow {
                color: gpui::hsla(0.0, 0.0, 0.0, 0.24).into(),
                offset: gpui::point(gpui::px(0.0), gpui::px(0.0)),
                blur_radius: t.scale.pixels(3.0),
                spread_radius: gpui::px(0.0),
                inset: false,
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_tokens_derive_from_root_palette_without_zero_dimensions() {
        let t = DesignTokens::default();
        assert_eq!(t.colors.accent_primary, RootPalette::ACCENT_PRIMARY);
        assert_eq!(t.colors.bg_canvas, RootPalette::SURFACE_950);
        assert_eq!(t.scale.sidebar_width_px, 64.0);
        assert!(t.typography.body_px > 0.0);
        assert!(t.motion.fast_ms < t.motion.normal_ms);
    }

    #[test]
    fn motion_tokens_exposes_bg_crossfade_duration() {
        assert_eq!(
            DesignTokens::default().motion.bg_crossfade(),
            Duration::from_millis(520)
        );
    }

    #[test]
    fn scale_tokens_exposes_tooltip_max_width() {
        let scale = ScaleTokens::default();
        assert_eq!(scale.tooltip_max_width_px, 280.0);
        assert_eq!(scale.tooltip_max_width(), gpui::px(280.0));
    }

    #[test]
    fn focus_glow_shadow_returns_magenta_outer_glow_stack() {
        let t = DesignTokens::default();
        let shadows = focus_glow_shadow(&t);
        assert_eq!(shadows.len(), 2);
        assert!(shadows[0].blur_radius > gpui::px(0.0));
        assert!(!shadows[0].inset);
        assert_eq!(t.colors.border_focus, RootPalette::INK_50);
    }

    #[test]
    fn core_surface_and_input_tokens_are_opaque_for_focus_glow() {
        let t = DesignTokens::default();
        assert_eq!(t.colors.bg_canvas.alpha, 1.0);
        assert_eq!(t.colors.bg_sidebar.alpha, 1.0);
        assert_eq!(t.colors.bg_surface.alpha, 1.0);
        assert_eq!(t.colors.bg_surface_hover.alpha, 1.0);
        assert_eq!(t.colors.bg_surface_elevated.alpha, 1.0);
        assert_eq!(t.colors.bg_modal.alpha, 1.0);
        assert_eq!(t.colors.bg_tooltip.alpha, 1.0);
        assert_eq!(t.colors.bg_input.alpha, 1.0);
        assert_eq!(t.colors.bg_input_disabled.alpha, 1.0);
    }

    #[test]
    fn gamepad_tokens_define_positive_scales_and_soft_semantic_colors() {
        let t = DesignTokens::default();
        assert!(t.colors.success_soft.alpha > 0.0 && t.colors.success_soft.alpha < 1.0);
        assert!(t.colors.info_soft.alpha > 0.0 && t.colors.info_soft.alpha < 1.0);
        assert!(t.scale.gamepad_badge_height_px > 0.0);
        assert!(t.scale.gamepad_badge_min_width_px > 0.0);
        assert!(t.scale.gamepad_hint_bar_bottom_px > 0.0);
        assert!(t.scale.gamepad_scroll_step_px >= 48.0);
        assert_eq!(t.scale.gamepad_pointer_move_threshold_px, 8.0);
        assert_eq!(
            t.scale.gamepad_badge_height(),
            px(t.scale.gamepad_badge_height_px)
        );
        assert_eq!(
            t.scale.gamepad_badge_min_width(),
            px(t.scale.gamepad_badge_min_width_px)
        );
        assert_eq!(
            t.scale.gamepad_hint_bar_bottom(),
            px(t.scale.gamepad_hint_bar_bottom_px)
        );
        assert_eq!(
            t.scale.gamepad_scroll_step(),
            px(t.scale.gamepad_scroll_step_px)
        );
    }

    #[test]
    fn derived_scales_radii_and_motion_durations_are_consistent() {
        let t = DesignTokens::default();
        assert!(t.radius.xs < t.radius.sm);
        assert!(t.radius.sm < t.radius.md);
        assert!(t.radius.md < t.radius.lg);
        assert!(t.radius.lg < t.radius.xl);
        assert!(t.radius.xl < t.radius.full);
        assert!(t.typography.xs_px < t.typography.body_px);
        assert!(t.typography.body_px < t.typography.hero_px);
        assert_eq!(t.motion.fast(), Duration::from_millis(t.motion.fast_ms));
        assert_eq!(t.scale.sidebar_width(), px(64.0));
        assert_eq!(t.scale.window_min_width_px, 1280.0);
        assert_eq!(t.scale.window_min_height_px, 720.0);
        assert!(t.scale.hud_info_max_width_px > 0.0);
        assert!(t.scale.hud_action_btn_min_width_px > 0.0);
        assert_eq!(t.scale.top_bar_ring_size_px, 24.0);
        assert_eq!(t.scale.downloads_chart_height_px, 112.0);
        assert_eq!(t.scale.modal_scroll_max_height_px, 420.0);
        assert_eq!(t.scale.top_bar_ring_size(), px(24.0));
        assert_eq!(t.scale.downloads_chart_height(), px(112.0));
        assert_eq!(t.scale.modal_scroll_max_height(), px(420.0));
    }

    #[test]
    fn gamepad_mode_tokens_expose_expected_geometry_and_motion() {
        let t = DesignTokens::default();
        assert_eq!(t.radius.card_gamepad_px, 16.0);
        assert_eq!(t.radius.card_gamepad(), px(16.0));
        assert_eq!(t.scale.gamepad_card_width_px, 248.0);
        assert_eq!(t.scale.gamepad_card_focused_width_px, 356.0);
        assert_eq!(t.scale.gamepad_card_height_px, 155.0);
        assert_eq!(t.scale.gamepad_card_focused_height_px, 222.0);
        assert_eq!(t.scale.gamepad_settings_drawer_width_px, 900.0);
        assert_eq!(t.scale.gamepad_settings_rail_width_px, 250.0);
        assert_eq!(t.scale.gamepad_settings_rail_width(), px(250.0));
        assert_eq!(t.scale.gamepad_notifications_drawer_width_px, 440.0);
        assert_eq!(t.scale.gamepad_notifications_drawer_width(), px(440.0));
        assert_eq!(t.scale.gamepad_notifications_drawer_max_height_px, 480.0);
        assert_eq!(t.scale.gamepad_notifications_drawer_max_height(), px(480.0));
        assert_eq!(t.scale.gamepad_overview_audio_card_width_px, 420.0);
        assert_eq!(t.scale.gamepad_overview_audio_card_width(), px(420.0));
        assert_eq!(t.motion.card_focus(), Duration::from_millis(380));
        assert_eq!(t.motion.card_morph(), Duration::from_millis(480));
        assert_eq!(t.motion.drawer_slide(), Duration::from_millis(420));
    }

    #[test]
    fn color_tokens_exposes_detail_focus_dim_overlay() {
        assert!((DesignTokens::default().colors.bg_detail_focus_dim.alpha - 0.48).abs() < 1e-4);
    }

    #[test]
    fn backdrop_and_ambient_tokens_expose_expected_values() {
        let t = DesignTokens::default();
        assert!((t.colors.bg_drawer_backdrop.alpha - 0.56).abs() < 1e-4);
        assert!(t.colors.bg_drawer_backdrop.alpha < t.colors.bg_overlay_dim.alpha);
        assert_eq!(t.scale.drawer_backdrop_blur(), px(16.0));
        assert_eq!(t.scale.detail_backdrop_blur(), px(16.0));
        assert_eq!(t.motion.bg_ambient_cycle(), Duration::from_secs(24));
        assert!(!focus_glow_shadow(&t).is_empty());
    }

    #[test]
    fn with_display_scale_identity_matches_default_exactly() {
        assert_eq!(
            DesignTokens::with_display_scale(1.0, 1.0),
            DesignTokens::default()
        );
    }

    #[test]
    fn with_display_scale_scales_monotonically_and_preserves_structural_floors() {
        let small = DesignTokens::with_display_scale(0.85, 0.90);
        let base = DesignTokens::with_display_scale(1.0, 1.0);
        let large = DesignTokens::with_display_scale(1.10, 1.12);
        let xlarge = DesignTokens::with_display_scale(1.25, 1.25);

        // Monotonic scaling for general layout & typography dimensions
        assert!(small.scale.space_md_px < base.scale.space_md_px);
        assert!(base.scale.space_md_px < large.scale.space_md_px);
        assert!(large.scale.space_md_px < xlarge.scale.space_md_px);

        assert!(small.scale.control_height_md_px < base.scale.control_height_md_px);
        assert!(base.scale.control_height_md_px < large.scale.control_height_md_px);
        assert!(large.scale.control_height_md_px < xlarge.scale.control_height_md_px);

        assert!(small.typography.body_px < base.typography.body_px);
        assert!(base.typography.body_px < large.typography.body_px);
        assert!(large.typography.body_px < xlarge.typography.body_px);

        // gamepad_hero_title_px scales by effective_font_scale
        assert!(small.scale.gamepad_hero_title_px < base.scale.gamepad_hero_title_px);
        assert!(base.scale.gamepad_hero_title_px < large.scale.gamepad_hero_title_px);
        assert!(large.scale.gamepad_hero_title_px < xlarge.scale.gamepad_hero_title_px);
        let font_only = DesignTokens::with_display_scale(1.0, 1.25);
        assert!((font_only.scale.gamepad_hero_title_px - base.scale.gamepad_hero_title_px * 1.25).abs() < 1e-4);

        // Structural floors & fixed window invariants
        let tiny = DesignTokens::with_display_scale(0.50, 0.50);
        assert!(tiny.scale.border_thin_px >= 1.0);
        assert!(tiny.scale.border_focus_px >= 1.5);
        assert!(tiny.scale.chart_stroke_px >= 1.0);
        assert!(tiny.scale.ring_stroke_px >= 1.0);
        assert_eq!(tiny.scale.window_min_width_px, 1280.0);
        assert_eq!(tiny.scale.window_min_height_px, 720.0);
        assert_eq!(xlarge.scale.window_min_width_px, 1280.0);
        assert_eq!(xlarge.scale.window_min_height_px, 720.0);
        assert_eq!(tiny.scale.gamepad_pointer_move_threshold_px, 8.0);
        assert_eq!(xlarge.scale.gamepad_pointer_move_threshold_px, 8.0);

        // Blur clamps (8.0..=24.0)
        assert!(tiny.scale.drawer_backdrop_blur_px >= 8.0);
        assert!(tiny.scale.detail_backdrop_blur_px >= 8.0);
        let huge = DesignTokens::with_display_scale(2.0, 1.0);
        assert!(huge.scale.drawer_backdrop_blur_px <= 24.0);
        assert!(huge.scale.detail_backdrop_blur_px <= 24.0);

        // Viewport clamp on 720p for 125% downloads sheet
        assert!(
            xlarge.scale.gamepad_downloads_full_max_height_px
                + xlarge.scale.gamepad_guide_bar_height_px
                <= 720.0
        );

        // Radius scaling & full pill preservation
        assert!(small.radius.md < base.radius.md);
        assert!(base.radius.md < xlarge.radius.md);
        assert_eq!(small.radius.full, px(9999.0));
        assert_eq!(xlarge.radius.full, px(9999.0));

        // effective_font_scale clamped to [0.50, 2.25] for 50%..=200% sliders
        assert!((tiny.typography.body_px - base.typography.body_px * 0.50).abs() < 1e-4);
        assert!((huge.typography.body_px - base.typography.body_px * 2.00).abs() < 1e-4);
        let max_both = DesignTokens::with_display_scale(2.0, 2.0);
        assert!((max_both.typography.body_px - base.typography.body_px * 2.25).abs() < 1e-4);
    }
}
