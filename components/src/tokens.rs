use std::time::Duration;

use gpui::{App, Context, Global, Hsla, Pixels, px};

/// Layer 1: Root CSS-like primitive design variables.
///
/// Every semantic color, border opacity, radius, scale, and animation timing
/// in HyperX Gaming Launcher derives from constants in `RootPalette`.
pub struct RootPalette;

impl RootPalette {
    // Deep Obsidian Neutral Surfaces
    pub const SURFACE_950: Hsla = gpui::hsla(0.66, 0.24, 0.05, 1.0);
    pub const SURFACE_900: Hsla = gpui::hsla(0.66, 0.20, 0.08, 0.94);
    pub const SURFACE_850: Hsla = gpui::hsla(0.66, 0.18, 0.11, 0.88);
    pub const SURFACE_800: Hsla = gpui::hsla(0.66, 0.16, 0.15, 0.92);
    pub const SURFACE_750: Hsla = gpui::hsla(0.66, 0.14, 0.19, 0.96);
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

    // Brand & Semantic Action Accents
    pub const ACCENT_PRIMARY: Hsla = gpui::hsla(0.73, 0.85, 0.64, 1.0);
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
    pub const ANIM_ISLAND_MORPH_MS: u64 = 720;
    pub const ANIM_TOAST_AUTO_HIDE_MS: u64 = 3000;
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

    // Semantic Button / Action Colors
    pub action_play: Hsla,
    pub action_play_hover: Hsla,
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
            bg_input: with_alpha(RootPalette::SURFACE_950, 0.85),
            bg_input_disabled: with_alpha(RootPalette::SURFACE_900, 0.55),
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
            border_focus: with_alpha(accent, 0.88),
            border_divider: RootPalette::HAIRLINE_DIVIDER,

            accent_primary: accent,
            accent_hover,
            accent_active,
            accent_soft: with_alpha(accent, 0.16),
            accent_glow: with_alpha(accent, 0.35),
            selection_bg: with_alpha(accent, 0.28),

            action_play: accent,
            action_play_hover: accent_hover,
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
    pub island_idle_width_px: f32,
    pub island_idle_badge_slot_px: f32,
    pub island_idle_ring_size_px: f32,
    pub island_pill_height_px: f32,
    pub island_expanded_width_px: f32,
    pub island_menu_width_px: f32,
    pub island_history_max_height_px: f32,
    pub island_menu_max_height_px: f32,
    pub island_chart_height_px: f32,
    pub toast_card_max_height_px: f32,
    pub island_backdrop_blur_px: f32,
    pub drawer_backdrop_blur_px: f32,
    pub detail_backdrop_blur_px: f32,
    pub toast_drag_threshold_px: f32,
    pub avatar_sm_px: f32,
    pub avatar_preset_px: f32,
    pub avatar_lg_px: f32,
    pub hud_info_max_width_px: f32,
    pub hud_banner_max_width_px: f32,
    pub hud_action_btn_min_width_px: f32,
    pub hud_telemetry_min_width_px: f32,
    pub hud_progress_bar_height_px: f32,
    pub hud_game_icon_size_px: f32,
    pub list_item_height_sm_px: f32,
    pub list_item_height_md_px: f32,
    pub list_item_height_lg_px: f32,
    pub color_swatch_size_px: f32,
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
            island_idle_width_px: 316.0,
            island_idle_badge_slot_px: 36.0,
            island_idle_ring_size_px: 24.0,
            island_pill_height_px: 38.0,
            island_expanded_width_px: 500.0,
            island_menu_width_px: 620.0,
            island_history_max_height_px: 420.0,
            island_menu_max_height_px: 520.0,
            island_chart_height_px: 112.0,
            toast_card_max_height_px: 96.0,
            island_backdrop_blur_px: 16.0,
            drawer_backdrop_blur_px: 16.0,
            detail_backdrop_blur_px: 16.0,
            toast_drag_threshold_px: 4.0,
            avatar_sm_px: 26.0,
            avatar_preset_px: 36.0,
            avatar_lg_px: 88.0,
            hud_info_max_width_px: 540.0,
            hud_banner_max_width_px: 520.0,
            hud_action_btn_min_width_px: 168.0,
            hud_telemetry_min_width_px: 290.0,
            hud_progress_bar_height_px: 6.0,
            hud_game_icon_size_px: 48.0,
            list_item_height_sm_px: 40.0,
            list_item_height_md_px: 56.0,
            list_item_height_lg_px: 72.0,
            color_swatch_size_px: 28.0,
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
            gamepad_settings_drawer_width_px: 760.0,
            gamepad_settings_rail_width_px: 205.0,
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
            home_brand_logo_width_px: 352.0,
            home_brand_logo_height_px: 132.0,
        }
    }
}

impl ScaleTokens {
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

    pub const fn island_idle_width(&self) -> Pixels {
        px(self.island_idle_width_px)
    }

    pub const fn island_idle_badge_slot(&self) -> Pixels {
        px(self.island_idle_badge_slot_px)
    }

    pub const fn island_idle_ring_size(&self) -> Pixels {
        px(self.island_idle_ring_size_px)
    }

    pub const fn island_pill_height(&self) -> Pixels {
        px(self.island_pill_height_px)
    }

    pub const fn island_expanded_width(&self) -> Pixels {
        px(self.island_expanded_width_px)
    }

    pub const fn island_menu_width(&self) -> Pixels {
        px(self.island_menu_width_px)
    }

    pub const fn island_history_max_height(&self) -> Pixels {
        px(self.island_history_max_height_px)
    }

    pub const fn island_menu_max_height(&self) -> Pixels {
        px(self.island_menu_max_height_px)
    }

    pub const fn island_chart_height(&self) -> Pixels {
        px(self.island_chart_height_px)
    }

    pub const fn toast_card_max_height(&self) -> Pixels {
        px(self.toast_card_max_height_px)
    }

    pub const fn island_backdrop_blur(&self) -> Pixels {
        px(self.island_backdrop_blur_px)
    }

    pub const fn drawer_backdrop_blur(&self) -> Pixels {
        px(self.drawer_backdrop_blur_px)
    }

    pub const fn detail_backdrop_blur(&self) -> Pixels {
        px(self.detail_backdrop_blur_px)
    }

    pub const fn toast_drag_threshold(&self) -> Pixels {
        px(self.toast_drag_threshold_px)
    }

    pub const fn avatar_sm(&self) -> Pixels {
        px(self.avatar_sm_px)
    }

    pub const fn avatar_preset(&self) -> Pixels {
        px(self.avatar_preset_px)
    }

    pub const fn avatar_lg(&self) -> Pixels {
        px(self.avatar_lg_px)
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

    pub const fn color_swatch_size(&self) -> Pixels {
        px(self.color_swatch_size_px)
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
    pub island_morph_ms: u64,
    pub toast_auto_hide_ms: u64,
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
            island_morph_ms: RootPalette::ANIM_ISLAND_MORPH_MS,
            toast_auto_hide_ms: RootPalette::ANIM_TOAST_AUTO_HIDE_MS,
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

    pub const fn island_morph(&self) -> Duration {
        Duration::from_millis(self.island_morph_ms)
    }

    pub const fn toast_auto_hide(&self) -> Duration {
        Duration::from_millis(self.toast_auto_hide_ms)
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
    /// Curated set of brand and theme preset accents for live previewing.
    pub const PRESET_ACCENTS: &'static [(&'static str, Hsla)] = &[
        ("HyperX Purple", RootPalette::ACCENT_PRIMARY),
        ("Neon Blue", RootPalette::BLUE_500),
        ("Emerald Green", RootPalette::GREEN_500),
        ("Solar Amber", RootPalette::AMBER_500),
        ("Crimson Red", RootPalette::RED_500),
    ];

    /// Returns a copy of these tokens with a custom accent color propagated across
    /// all accent-dependent semantic slots (`accent_primary`, `accent_hover`,
    /// `accent_active`, `accent_soft`, `accent_glow`, `border_focus`, `action_play`,
    /// `chart_disk_*`, and `ring_fill`).
    pub const fn with_accent(mut self, accent: Hsla) -> Self {
        let hover = derive_hover(accent);
        self.colors.accent_primary = accent;
        self.colors.accent_hover = hover;
        self.colors.accent_active = derive_active(accent);
        self.colors.accent_soft = with_alpha(accent, 0.16);
        self.colors.accent_glow = with_alpha(accent, 0.35);
        self.colors.selection_bg = with_alpha(accent, 0.28);
        self.colors.border_focus = with_alpha(accent, 0.88);
        self.colors.action_play = accent;
        self.colors.action_play_hover = hover;
        self.colors.chart_disk_stroke = accent;
        self.colors.chart_disk_fill = with_alpha(accent, 0.18);
        self.colors.ring_fill = accent;
        self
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

    /// Convenience helper to update only the brand accent while preserving scale/typography.
    pub fn set_accent(&mut self, accent: Hsla, cx: &mut Context<Self>) {
        self.set_tokens(self.active.with_accent(accent), cx);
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

/// Returns a theme-colored glowing `BoxShadow` stack for active D-Pad / keyboard focus rings.
pub fn focus_glow_shadow(t: &DesignTokens) -> Vec<gpui::BoxShadow> {
    vec![
        gpui::BoxShadow {
            color: t.colors.border_focus.into(),
            offset: gpui::point(t.scale.pixels(0.0), t.scale.pixels(0.0)),
            blur_radius: t.scale.space_sm(),
            spread_radius: t.scale.border_thin(),
            inset: false,
        },
        gpui::BoxShadow {
            color: t.colors.accent_glow.into(),
            offset: gpui::point(t.scale.pixels(0.0), t.scale.pixels(0.0)),
            blur_radius: t.scale.space_xl(),
            spread_radius: t.scale.border_focus(),
            inset: false,
        },
    ]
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
    fn custom_accent_override_updates_all_dependent_accent_tokens() {
        let base = DesignTokens::default();
        let red_accent = gpui::hsla(0.98, 0.85, 0.55, 1.0);
        let themed = base.with_accent(red_accent);
        assert_eq!(themed.colors.accent_primary, red_accent);
        assert_ne!(themed.colors.accent_hover, base.colors.accent_hover);
        assert_eq!(themed.colors.action_play, red_accent);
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
        assert!(t.motion.slow_ms < t.motion.island_morph_ms);
        assert_eq!(
            t.motion.island_morph(),
            Duration::from_millis(t.motion.island_morph_ms)
        );
        assert_eq!(t.scale.sidebar_width(), px(64.0));
        assert_eq!(t.scale.window_min_width_px, 1280.0);
        assert_eq!(t.scale.window_min_height_px, 720.0);
        assert!(t.scale.hud_info_max_width_px > 0.0);
        assert!(t.scale.hud_action_btn_min_width_px > 0.0);
        assert_eq!(t.scale.island_idle_width_px, 316.0);
        assert_eq!(t.scale.island_idle_badge_slot_px, 36.0);
        assert_eq!(t.scale.island_idle_ring_size_px, 24.0);
        assert_eq!(t.scale.island_pill_height_px, 38.0);
        assert_eq!(t.scale.island_expanded_width_px, 500.0);
        assert_eq!(t.scale.island_menu_width_px, 620.0);
        assert_eq!(t.scale.island_menu_max_height_px, 520.0);
        assert_eq!(t.scale.island_chart_height_px, 112.0);
        assert!(
            t.scale.island_idle_width_px + 2.0 * t.scale.island_idle_badge_slot_px
                < t.scale.island_expanded_width_px
        );
        assert!(t.scale.island_expanded_width_px < t.scale.island_menu_width_px);
        assert_eq!(t.scale.island_history_max_height_px, 420.0);
        assert_eq!(t.scale.toast_card_max_height_px, 96.0);
        assert_eq!(t.scale.island_backdrop_blur_px, 16.0);
        assert_eq!(t.scale.toast_drag_threshold_px, 4.0);
        assert_eq!(t.scale.avatar_sm_px, 26.0);
        assert_eq!(t.scale.avatar_preset_px, 36.0);
        assert_eq!(t.scale.avatar_lg_px, 88.0);
        assert_eq!(t.scale.island_idle_width(), px(316.0));
        assert_eq!(t.scale.island_idle_badge_slot(), px(36.0));
        assert_eq!(t.scale.island_idle_ring_size(), px(24.0));
        assert_eq!(t.scale.island_menu_width(), px(620.0));
        assert_eq!(t.scale.island_menu_max_height(), px(520.0));
        assert_eq!(t.scale.island_chart_height(), px(112.0));
        assert_eq!(t.scale.island_backdrop_blur(), px(16.0));
        assert_eq!(t.scale.avatar_sm(), px(26.0));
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
        assert_eq!(t.scale.gamepad_settings_drawer_width_px, 760.0);
        assert_eq!(t.scale.gamepad_settings_rail_width_px, 205.0);
        assert_eq!(t.scale.gamepad_settings_rail_width(), px(205.0));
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
        assert_eq!(focus_glow_shadow(&t).len(), 2);
    }
}
