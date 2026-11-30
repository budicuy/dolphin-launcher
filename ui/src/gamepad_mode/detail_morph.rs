use gpui::prelude::FluentBuilder;
use gpui::{
    div, ease_out_quint, img, linear_color_stop, linear_gradient, point, relative, svg, Animation,
    AnimationExt, AnyElement, BoxShadow, ColorExt, Entity, ImageSource, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, StatefulInteractiveElement, Styled, StyledImage,
};
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{ButtonTone, ButtonType};
use dolphin_gamepad_ui_ctrl::{CardMorphPhase, GamepadDetailTab};
use dolphin_home_stage::PrimaryButtonPresentation;

use crate::assets::CachedImageHandle;
use crate::popups::game_settings::GameSettingsModal;
use crate::render_game_icon_badge;

use super::home_carousel::CardRect;
use super::overview_tab::{render_overview_tab, OverviewViewModel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailFocusZone {
    ActionPrimary,
    ActionCheckUpdate,
    ActionSecondary,
    Tab(GamepadDetailTab),
    OverviewLink(usize),
    EmbeddedTabContent,
}

/// Computes Layer B (target hero banner) crossfade opacity from morph progress `p` in `[0.0, 1.0]`.
pub fn hero_crossfade_alpha(p: f32) -> f32 {
    ((p - 0.12) / 0.58).clamp(0.0, 1.0)
}

pub(crate) fn has_active_queue_job(button_type: ButtonType) -> bool {
    matches!(
        button_type,
        ButtonType::Pause | ButtonType::Resume | ButtonType::Queued
    )
}

pub(crate) fn should_render_cta_presentation(is_installed: bool, button_type: ButtonType) -> bool {
    is_installed || has_active_queue_job(button_type)
}

pub(crate) fn should_show_import_button(is_installed: bool, button_type: ButtonType) -> bool {
    !is_installed && !has_active_queue_job(button_type)
}

pub struct DetailMorphProps<'a> {
    pub phase: CardMorphPhase,
    pub morph_gen: usize,
    pub origin_rect: CardRect,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub title: &'a str,
    pub description: &'a str,
    pub icon_path: Option<&'a str>,
    /// Full-resolution artwork handle from `BackgroundStage` (rendered inside the morphing card's Hero Banner).
    pub hero_image: Option<CachedImageHandle>,
    /// Static card poster fallback when full-resolution artwork hasn't arrived yet.
    pub poster_image: Option<CachedImageHandle>,
    pub button_type: ButtonType,
    pub is_installed: bool,
    pub is_local_game: bool,
    pub cta_presentation: PrimaryButtonPresentation,
    pub is_checking_update: bool,
    pub check_update_disabled: bool,
    pub show_hide_to_tray: bool,
    pub version_label: &'a str,
    pub size_label: &'a str,
    pub status_label: &'a str,
    pub active_tab: GamepadDetailTab,
    pub focused_zone: Option<DetailFocusZone>,
    pub show_focus_ring: bool,
    pub overview_vm: &'a OverviewViewModel,
    pub overview_scroll: &'a gpui::ScrollHandle,
    pub game_settings_modal: &'a Entity<GameSettingsModal>,
}

#[allow(clippy::too_many_arguments)]
pub fn render_detail_morph(
    props: DetailMorphProps<'_>,
    on_primary_cta: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_check_update: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_import_game: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_hide_to_tray: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_select_tab: impl Fn(GamepadDetailTab, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let is_collapsing = props.phase == CardMorphPhase::Collapsing;
    let is_animating = matches!(
        props.phase,
        CardMorphPhase::Expanding | CardMorphPhase::Collapsing
    );

    let status_color = match props.button_type {
        ButtonType::Launch => t.colors.success,
        ButtonType::Update | ButtonType::Resume => t.colors.warning,
        ButtonType::Pause => t.colors.info,
        ButtonType::Download | ButtonType::Queued => t.colors.text_secondary,
    };

    let focused_link_idx = if props.show_focus_ring {
        match props.focused_zone {
            Some(DetailFocusZone::OverviewLink(idx)) => Some(idx),
            _ => None,
        }
    } else {
        None
    };

    let tab_content: AnyElement =
        if !props.is_installed || props.active_tab == GamepadDetailTab::Overview {
            div()
                .id("gamepad-detail-overview-scroll")
                .w_full()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(props.overview_scroll)
                .child(render_overview_tab(
                    props.title,
                    props.description,
                    props.overview_vm,
                    focused_link_idx,
                    t,
                ))
                .into_any_element()
        } else {
            div()
                .size_full()
                .flex_1()
                .min_h_0()
                .child(props.game_settings_modal.clone())
                .into_any_element()
        };

    let origin = props.origin_rect;
    let viewport_w = props.viewport_w.max(origin.width);
    let viewport_h = props.viewport_h.max(origin.height);
    let hero_target_h = viewport_h * 0.46;
    let card_morph_dur = t.motion.card_morph();
    let radius_card = f32::from(t.radius.card_gamepad());

    let cta_glow = vec![BoxShadow {
        color: t.colors.accent_glow.into(),
        offset: point(t.scale.pixels(0.0), t.scale.space_xxs()),
        blur_radius: t.scale.space_lg(),
        spread_radius: t.scale.pixels(0.0),
        inset: false,
    }];

    // Layer B (Target Hero Banner): full-resolution artwork, or non-grayscale poster fallback for catalog games.
    let layer_b = props.hero_image.clone().or_else(|| {
        if !props.is_installed {
            props.poster_image.clone()
        } else {
            None
        }
    });

    // Brand bar inside Hero Banner: morphs smoothly from card bottom-left -> Hero Banner bottom-left
    let hero_brand: AnyElement = if is_animating {
        let home_icon_px = f32::from(t.scale.gamepad_card_icon_focused());
        let detail_icon_px = f32::from(t.scale.gamepad_detail_icon());
        let home_icon_radius = f32::from(t.radius.md);
        let detail_icon_radius = f32::from(t.radius.lg);
        let home_title_px = f32::from(t.typography.body());
        let detail_title_px = f32::from(t.scale.gamepad_hero_title());
        let home_pad_x = f32::from(t.scale.space_md());
        let detail_pad_x = f32::from(t.scale.space_xxl());
        let home_pad_b = f32::from(t.scale.space_md());
        let detail_pad_b = f32::from(t.scale.space_lg());

        div()
            .id("gamepad-morph-hero-brand")
            .relative()
            .w_full()
            .flex()
            .items_center()
            .gap(t.scale.space_md())
            .child(
                div()
                    .id("gamepad-morph-brand-icon")
                    .flex_shrink_0()
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::render_game_icon_with_grayscale(
                        props.icon_path,
                        t.scale.icon_lg(),
                        crate::inner_corner_radius(t.radius.lg, t.scale.border_thin()),
                        false,
                        t,
                    ))
                    .with_animation(
                        ("gamepad-morph-brand-icon", props.morph_gen),
                        Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                        move |this, delta| {
                            let p = if is_collapsing { 1.0 - delta } else { delta };
                            let cur_sz = home_icon_px + (detail_icon_px - home_icon_px) * p;
                            let cur_r =
                                home_icon_radius + (detail_icon_radius - home_icon_radius) * p;
                            this.w(gpui::Pixels::from(cur_sz))
                                .h(gpui::Pixels::from(cur_sz))
                                .rounded(gpui::Pixels::from(cur_r))
                        },
                    ),
            )
            .child(
                div()
                    .id("gamepad-morph-brand-title")
                    .font_weight(gpui::FontWeight::EXTRA_BOLD)
                    .text_color(t.colors.text_primary)
                    .truncate()
                    .child(props.title.to_string())
                    .with_animation(
                        ("gamepad-morph-brand-title", props.morph_gen),
                        Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                        move |this, delta| {
                            let p = if is_collapsing { 1.0 - delta } else { delta };
                            let cur_sz = home_title_px + (detail_title_px - home_title_px) * p;
                            this.text_size(gpui::Pixels::from(cur_sz))
                                .line_height(gpui::Pixels::from(cur_sz))
                        },
                    ),
            )
            .with_animation(
                ("gamepad-morph-brand-pad", props.morph_gen),
                Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                move |this, delta| {
                    let p = if is_collapsing { 1.0 - delta } else { delta };
                    let cur_px = home_pad_x + (detail_pad_x - home_pad_x) * p;
                    let cur_pb = home_pad_b + (detail_pad_b - home_pad_b) * p;
                    this.px(gpui::Pixels::from(cur_px))
                        .pb(gpui::Pixels::from(cur_pb))
                },
            )
            .into_any_element()
    } else {
        div()
            .id("gamepad-morph-hero-brand")
            .relative()
            .w_full()
            .px(t.scale.space_xxl())
            .pb(t.scale.space_lg())
            .flex()
            .items_center()
            .gap(t.scale.space_md())
            .child(render_game_icon_badge(
                props.icon_path,
                t.scale.gamepad_detail_icon(),
                t.radius.lg,
                t.scale.icon_lg(),
                t.colors.bg_surface_elevated,
                t,
            ))
            .child(
                div()
                    .text_size(t.scale.gamepad_hero_title())
                    .line_height(t.scale.gamepad_hero_title())
                    .font_weight(gpui::FontWeight::EXTRA_BOLD)
                    .text_color(t.colors.text_primary)
                    .truncate()
                    .child(props.title.to_string()),
            )
            .into_any_element()
    };

    // Top Hero Banner inside the SAME morphing card:
    // Height glides smoothly from 100% of card (origin.height) -> 46% of viewport (hero_target_h)
    let poster_layer = props.poster_image.clone();
    let top_scrim = div()
        .id("gamepad-morph-top-scrim")
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(t.scale.gamepad_topbar_height())
        .bg(linear_gradient(
            180.0,
            linear_color_stop(t.colors.bg_hero_scrim, 0.0),
            linear_color_stop(t.colors.transparent, 1.0),
        ));
    let top_scrim_el: AnyElement = if is_animating {
        top_scrim
            .with_animation(
                ("gamepad-morph-top-scrim", props.morph_gen),
                Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                move |el, delta| {
                    let p = if is_collapsing { 1.0 - delta } else { delta };
                    el.opacity(p.clamp(0.0, 1.0))
                },
            )
            .into_any_element()
    } else {
        top_scrim.into_any_element()
    };

    let hero_banner_base = div()
        .id("gamepad-morph-hero-banner")
        .w_full()
        .when(!is_animating, |this| this.h(relative(0.46)))
        .flex_shrink_0()
        .relative()
        .overflow_hidden()
        .bg(t.colors.bg_canvas)
        .flex()
        .items_end()
        // 2-Layer Crossfade Hero Banner: Layer A (origin poster) -> Layer B (target hero banner)
        .when(is_animating, |this| {
            this.child(
                div()
                    .id("gamepad-morph-hero-parallax")
                    .absolute()
                    .when_some(poster_layer.clone(), |d, handle| {
                        d.child(
                            img(ImageSource::Render(handle))
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .grayscale(!props.is_installed),
                        )
                    })
                    .when_some(layer_b.clone(), |d, handle| {
                        d.child(
                            div()
                                .id("gamepad-morph-hero-layer-b")
                                .absolute()
                                .inset_0()
                                .child(
                                    img(ImageSource::Render(handle))
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                                .with_animation(
                                    ("gamepad-morph-hero-xfade", props.morph_gen),
                                    Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                                    move |el, delta| {
                                        let p = if is_collapsing { 1.0 - delta } else { delta };
                                        el.opacity(hero_crossfade_alpha(p))
                                    },
                                ),
                        )
                    })
                    .with_animation(
                        ("gamepad-morph-hero-img", props.morph_gen),
                        Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                        move |el, delta| {
                            let p = if is_collapsing { 1.0 - delta } else { delta };
                            let breath = -(p * std::f32::consts::PI).sin() * 0.015;
                            el.left(relative(breath))
                                .right(relative(breath))
                                .top(relative(breath))
                                .bottom(relative(breath))
                        },
                    ),
            )
        })
        .when(!is_animating, |this| {
            this.when(layer_b.is_none(), |d| {
                d.when_some(poster_layer, |d, handle| {
                    d.child(
                        img(ImageSource::Render(handle))
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .grayscale(!props.is_installed),
                    )
                })
            })
            .when_some(layer_b, |d, handle| {
                d.child(
                    img(ImageSource::Render(handle))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
            })
        })
        // Gentle top scrim only so top-right status chips stay crisp without darkening artwork
        .child(top_scrim_el)
        // Smooth bottom gradient blending cleanly into the solid obsidian Detail Sheet
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(relative(0.42))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(t.colors.transparent, 0.0),
                    linear_color_stop(t.colors.bg_canvas, 1.0),
                )),
        )
        .child(hero_brand);

    let hero_banner_el: AnyElement = if is_animating {
        hero_banner_base
            .with_animation(
                ("gamepad-morph-hero-h", props.morph_gen),
                Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                move |this, delta| {
                    let p = if is_collapsing { 1.0 - delta } else { delta };
                    let cur_h = origin.height + (hero_target_h - origin.height) * p;
                    this.h(gpui::Pixels::from(cur_h))
                },
            )
            .into_any_element()
    } else {
        hero_banner_base.into_any_element()
    };

    let primary_focused =
        props.show_focus_ring && props.focused_zone == Some(DetailFocusZone::ActionPrimary);
    let secondary_focused =
        props.show_focus_ring && props.focused_zone == Some(DetailFocusZone::ActionSecondary);

    // Lower ~54% Detail Overlay Sheet INSIDE the same card — 100% solid opaque obsidian (`bg_canvas`)
    let sheet_inner = div()
        .id("gamepad-detail-sheet-body")
        .w_full()
        .flex_1()
        .min_h_0()
        .bg(t.colors.bg_canvas)
        .border_t_1()
        .border_color(t.colors.border_subtle)
        .px(t.scale.space_xxl())
        .pt(t.scale.space_lg())
        .pb(t.scale.gamepad_guide_bar_height())
        .flex()
        .flex_col()
        .gap(t.scale.space_md())
        // Top Action Bar
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                // Left: Primary CTA (+ optional Hide to Tray or Import) + inline metadata
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xl())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .child(if should_render_cta_presentation(
                                    props.is_installed,
                                    props.button_type,
                                ) {
                                    let (cta_bg, cta_hover, cta_fg, use_glow) =
                                        match props.cta_presentation.tone {
                                            ButtonTone::Danger => (
                                                t.colors.danger,
                                                t.colors.danger_hover,
                                                t.colors.text_on_accent,
                                                false,
                                            ),
                                            ButtonTone::Green => (
                                                t.colors.action_update,
                                                t.colors.action_update,
                                                t.colors.text_on_accent,
                                                false,
                                            ),
                                            ButtonTone::Blue => (
                                                t.colors.action_download,
                                                t.colors.action_download,
                                                t.colors.text_on_accent,
                                                false,
                                            ),
                                            ButtonTone::Amber => (
                                                t.colors.action_resume,
                                                t.colors.action_resume,
                                                t.colors.text_on_accent,
                                                false,
                                            ),
                                            ButtonTone::Yellow => (
                                                t.colors.action_pause,
                                                t.colors.action_pause,
                                                t.colors.text_on_bright,
                                                false,
                                            ),
                                            ButtonTone::Muted => (
                                                t.colors.action_queued,
                                                t.colors.action_queued,
                                                t.colors.text_on_accent,
                                                false,
                                            ),
                                            ButtonTone::Primary
                                            | ButtonTone::Secondary
                                            | ButtonTone::Ghost => (
                                                t.colors.accent_primary,
                                                t.colors.accent_hover,
                                                t.colors.text_on_accent,
                                                true,
                                            ),
                                        };
                                    div()
                                        .id("gamepad-detail-primary-cta")
                                        .min_w(t.scale.hud_action_btn_min_width())
                                        .px(t.scale.space_xl())
                                        .py(t.scale.space_md())
                                        .rounded(t.radius.md)
                                        .border_2()
                                        .border_color(if primary_focused {
                                            t.colors.border_focus
                                        } else {
                                            t.colors.transparent
                                        })
                                        .bg(cta_bg)
                                        .when(use_glow, |d| d.shadow(cta_glow.clone()))
                                        .when(primary_focused, |d| {
                                            d.shadow(crate::gamepad::focus_glow_shadow(t))
                                        })
                                        .when(!props.cta_presentation.disabled && !is_animating, |d| {
                                            d.cursor_pointer()
                                                .hover(move |s| s.bg(cta_hover))
                                                .on_click(move |_, window, cx| {
                                                    on_primary_cta(window, cx)
                                                })
                                        })
                                        .when(props.cta_presentation.disabled, |d| d.opacity(0.65))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(t.scale.space_sm())
                                        .child(
                                            svg()
                                                .path(props.cta_presentation.icon_path)
                                                .size(t.scale.icon_sm())
                                                .text_color(cta_fg),
                                        )
                                        .child(
                                            div()
                                                .text_base()
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(cta_fg)
                                                .child(props.cta_presentation.label.clone()),
                                        )
                                        .into_any_element()
                                } else {
                                    div()
                                        .id("gamepad-detail-install-cta")
                                        .min_w(t.scale.hud_action_btn_min_width())
                                        .px(t.scale.space_xl())
                                        .py(t.scale.space_md())
                                        .rounded(t.radius.md)
                                        .border_2()
                                        .border_color(if primary_focused {
                                            t.colors.border_focus
                                        } else {
                                            t.colors.transparent
                                        })
                                        .bg(t.colors.accent_primary)
                                        .shadow(cta_glow)
                                        .when(primary_focused, |d| {
                                            d.shadow(crate::gamepad::focus_glow_shadow(t))
                                        })
                                        .when(!is_animating, |d| {
                                            d.cursor_pointer()
                                                .hover(|s| s.bg(t.colors.accent_hover))
                                                .on_click(move |_, window, cx| {
                                                    on_primary_cta(window, cx)
                                                })
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(t.scale.space_sm())
                                        .child(
                                            svg()
                                                .path("icons/download.svg")
                                                .size(t.scale.icon_sm())
                                                .text_color(t.colors.text_on_accent),
                                        )
                                        .child(
                                            div()
                                                .text_base()
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(t.colors.text_on_accent)
                                                .child("Install"),
                                        )
                                        .into_any_element()
                                })
                                .when(props.is_installed && !props.is_local_game, |this| {
                                    let check_focused = props.show_focus_ring
                                        && props.focused_zone
                                            == Some(DetailFocusZone::ActionCheckUpdate);
                                    let check_label = if props.is_checking_update {
                                        "Checking..."
                                    } else {
                                        "Check Update"
                                    };
                                    this.child(
                                        div()
                                            .id("gamepad-detail-check-update-btn")
                                            .px(t.scale.space_lg())
                                            .py(t.scale.space_md())
                                            .rounded(t.radius.md)
                                            .bg(t.colors.bg_surface_elevated)
                                            .border_2()
                                            .border_color(if check_focused {
                                                t.colors.border_focus
                                            } else {
                                                t.colors.border_subtle
                                            })
                                            .when(check_focused, |d| {
                                                d.shadow(crate::gamepad::focus_glow_shadow(t))
                                            })
                                            .when(props.check_update_disabled, |d| d.opacity(0.55))
                                            .when(
                                                !props.check_update_disabled && !is_animating,
                                                |d| {
                                                    d.cursor_pointer()
                                                        .hover(|s| {
                                                            s.bg(t.colors.bg_surface_hover)
                                                                .border_color(
                                                                    t.colors.accent_primary,
                                                                )
                                                        })
                                                        .on_click(move |_, window, cx| {
                                                            on_check_update(window, cx)
                                                        })
                                                },
                                            )
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(t.scale.space_sm())
                                            .child(
                                                svg()
                                                    .path("icons/refresh.svg")
                                                    .size(t.scale.icon_sm())
                                                    .text_color(t.colors.text_primary),
                                            )
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.colors.text_primary)
                                                    .child(check_label),
                                            ),
                                    )
                                })
                                .when(props.is_installed && props.show_hide_to_tray, |this| {
                                    this.child(
                                        div()
                                            .id("gamepad-detail-hide-to-tray-btn")
                                            .px(t.scale.space_lg())
                                            .py(t.scale.space_md())
                                            .rounded(t.radius.md)
                                            .bg(t.colors.bg_surface_elevated)
                                            .border_2()
                                            .border_color(if secondary_focused {
                                                t.colors.border_focus
                                            } else {
                                                t.colors.border_subtle
                                            })
                                            .when(secondary_focused, |d| {
                                                d.shadow(crate::gamepad::focus_glow_shadow(t))
                                            })
                                            .when(!is_animating, |d| {
                                                d.cursor_pointer()
                                                    .hover(|s| {
                                                        s.bg(t.colors.bg_surface_hover)
                                                            .border_color(t.colors.accent_primary)
                                                    })
                                                    .on_click(move |_, window, cx| {
                                                        on_hide_to_tray(window, cx)
                                                    })
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(t.scale.space_sm())
                                            .child(
                                                svg()
                                                    .path("icons/tray.svg")
                                                    .size(t.scale.icon_sm())
                                                    .text_color(t.colors.text_primary),
                                            )
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.colors.text_primary)
                                                    .child("Hide to Tray"),
                                            ),
                                    )
                                })
                                .when(
                                    should_show_import_button(
                                        props.is_installed,
                                        props.button_type,
                                    ),
                                    |this| {
                                    this.child(
                                        div()
                                            .id("gamepad-detail-import-btn")
                                            .px(t.scale.space_lg())
                                            .py(t.scale.space_md())
                                            .rounded(t.radius.md)
                                            .bg(t.colors.bg_surface_elevated)
                                            .border_2()
                                            .border_color(if secondary_focused {
                                                t.colors.border_focus
                                            } else {
                                                t.colors.border_subtle
                                            })
                                            .when(secondary_focused, |d| {
                                                d.shadow(crate::gamepad::focus_glow_shadow(t))
                                            })
                                            .when(!is_animating, |d| {
                                                d.cursor_pointer()
                                                    .hover(|s| {
                                                        s.bg(t.colors.bg_surface_hover)
                                                            .border_color(t.colors.accent_primary)
                                                    })
                                                    .on_click(move |_, window, cx| {
                                                        on_import_game(window, cx)
                                                    })
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(t.scale.space_sm())
                                            .child(
                                                svg()
                                                    .path("icons/folder.svg")
                                                    .size(t.scale.icon_sm())
                                                    .text_color(t.colors.text_primary),
                                            )
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.colors.text_primary)
                                                    .child("Import"),
                                            ),
                                    )
                                }),
                        )
                        .child(render_inline_meta(
                            "VERSION",
                            props.version_label,
                            t.colors.text_primary,
                            t,
                        ))
                        .child(render_inline_meta(
                            "INSTALL SIZE",
                            props.size_label,
                            t.colors.text_primary,
                            t,
                        ))
                        .child(render_inline_meta(
                            "STATUS",
                            props.status_label,
                            status_color,
                            t,
                        )),
                ),
        )
        // Centered pill tabs (all 6 when installed, OVERVIEW-only when uninstalled)
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(t.scale.space_xs())
                .children(
                    if props.is_installed {
                        GamepadDetailTab::ALL.as_slice()
                    } else {
                        &[GamepadDetailTab::Overview]
                    }
                    .iter()
                    .copied()
                    .map(|tab| {
                        let is_active = !props.is_installed || tab == props.active_tab;
                        let is_tab_focused = props.show_focus_ring
                            && props.focused_zone == Some(DetailFocusZone::Tab(tab));
                        let on_tab = on_select_tab.clone();
                        div()
                            .id(("gamepad-detail-tab", tab as usize))
                            .px(t.scale.space_lg())
                            .py(t.scale.space_xs())
                            .rounded(t.radius.full)
                            .bg(if is_active {
                                t.colors.bg_surface_elevated
                            } else {
                                t.colors.transparent
                            })
                            .border_2()
                            .border_color(if is_tab_focused {
                                t.colors.border_focus
                            } else if is_active {
                                t.colors.border_strong
                            } else {
                                t.colors.transparent
                            })
                            .when(is_tab_focused, |d| {
                                d.shadow(crate::gamepad::focus_glow_shadow(t))
                            })
                            .when(!is_animating, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.bg(t.colors.bg_surface_hover))
                                    .on_click(move |_, window, cx| on_tab(tab, window, cx))
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(if is_active {
                                        t.colors.text_primary
                                    } else {
                                        t.colors.text_muted
                                    })
                                    .child(tab.label()),
                            )
                    }),
                ),
        )
        // Tab Content
        .child(tab_content);

    let sheet_el: AnyElement = if is_animating {
        sheet_inner
            .with_animation(
                ("gamepad-detail-sheet-reveal", props.morph_gen),
                Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                move |this, delta| {
                    let p = if is_collapsing { 1.0 - delta } else { delta };
                    let alpha = ((p - 0.16) / 0.84).clamp(0.0, 1.0);
                    let slide = (1.0 - alpha) * 20.0;
                    this.opacity(alpha).mt(gpui::Pixels::from(slide))
                },
            )
            .into_any_element()
    } else {
        sheet_inner.into_any_element()
    };

    let glow_color = t.colors.accent_glow;
    let border_col = t.colors.border_gamepad_card_focus;
    let glow_offset_x = t.scale.pixels(0.0);
    let glow_offset_y = t.scale.space_sm();
    let glow_blur = t.scale.space_xxl();
    let glow_spread = t.scale.border_focus();

    let shell = div()
        .id("gamepad-detail-morph-shell")
        .absolute()
        .overflow_hidden()
        .bg(t.colors.bg_canvas)
        .flex()
        .flex_col()
        .when(!is_animating, |this| this.inset_0())
        .child(hero_banner_el)
        .child(sheet_el);

    if !is_animating {
        return shell.into_any_element();
    }

    shell
        .with_animation(
            ("gamepad-card-morph", props.morph_gen),
            Animation::new(card_morph_dur).with_easing(ease_out_quint()),
            move |this, delta| {
                let p = if is_collapsing { 1.0 - delta } else { delta };
                let inv = (1.0 - p).clamp(0.0, 1.0);
                let cur_x = origin.x * inv;
                let cur_y = origin.y * inv;
                let cur_w = origin.width + (viewport_w - origin.width) * p;
                let cur_h = origin.height + (viewport_h - origin.height) * p;
                let cur_r = radius_card * inv;
                this.left(gpui::Pixels::from(cur_x))
                    .top(gpui::Pixels::from(cur_y))
                    .w(gpui::Pixels::from(cur_w))
                    .h(gpui::Pixels::from(cur_h))
                    .rounded(gpui::Pixels::from(cur_r))
                    .border_2()
                    .border_color(border_col.opacity(inv))
                    .shadow(vec![BoxShadow {
                        color: glow_color.opacity(inv).into(),
                        offset: point(glow_offset_x, glow_offset_y),
                        blur_radius: glow_blur,
                        spread_radius: glow_spread,
                        inset: false,
                    }])
            },
        )
        .into_any_element()
}

fn render_inline_meta(
    label: &'static str,
    value: &str,
    value_color: gpui::Hsla,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.colors.text_muted)
                .child(label),
        )
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(value_color)
                .child(value.to_string()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_paused_and_downloading_fresh_installs_render_live_cta_and_hide_import() {
        for btn in [ButtonType::Queued, ButtonType::Pause, ButtonType::Resume] {
            assert!(
                should_render_cta_presentation(false, btn),
                "fresh install with {btn:?} must render live CTA presentation instead of Install"
            );
            assert!(
                !should_show_import_button(false, btn),
                "fresh install with {btn:?} must hide Import while job is active/queued/paused"
            );
        }
    }

    #[test]
    fn idle_uninstalled_game_renders_install_and_import() {
        assert!(!should_render_cta_presentation(false, ButtonType::Download));
        assert!(should_show_import_button(false, ButtonType::Download));
    }

    #[test]
    fn installed_game_always_renders_cta_presentation_and_hides_import() {
        for btn in [
            ButtonType::Launch,
            ButtonType::Update,
            ButtonType::Pause,
            ButtonType::Resume,
            ButtonType::Queued,
            ButtonType::Download,
        ] {
            assert!(should_render_cta_presentation(true, btn));
            assert!(!should_show_import_button(true, btn));
        }
    }
}
