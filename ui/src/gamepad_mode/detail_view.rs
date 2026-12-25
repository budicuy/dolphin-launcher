use gpui::prelude::FluentBuilder;
use gpui::{
    div, ease_out_quint, img, linear_color_stop, linear_gradient, relative, svg, Animation,
    AnimationExt, AnyElement, ColorExt, ElementId, Entity, ImageSource, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, RenderOnce, StatefulInteractiveElement, Styled,
    StyledImage,
};
use dolphin_components::focus::{
    FocusDirection, FocusEngine, FocusGroup, FocusNode, FocusNodeId, FocusNodeSfx, FocusRole,
    FocusScope, ScopeLayer, SpilloverPolicy, is_node_visually_focused,
};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::{ComponentSfxEvent, LocaleExt};
use dolphin_domain::{ButtonTone, ButtonType, GameAction};
use dolphin_ui_controllers::gamepad_ui::{CardMorphPhase, GamepadDetailTab};
use dolphin_home_stage::PrimaryButtonPresentation;

/// Focus scope identifier for Gamepad Mode's trapped Detail view overlay.
pub const GAMEPAD_DETAIL_SCOPE: &str = "gamepad_detail";

/// Returns the stable focus node ID for a `GamepadDetailTab` pill.
pub fn detail_tab_focus_id(tab: GamepadDetailTab) -> &'static str {
    match tab {
        GamepadDetailTab::Overview => "detail.tab.overview",
        GamepadDetailTab::Launch => "detail.tab.launch",
        GamepadDetailTab::Compatibility => "detail.tab.compatibility",
        GamepadDetailTab::LocalRuntime => "detail.tab.local_runtime",
        GamepadDetailTab::Shader => "detail.tab.shader",
        GamepadDetailTab::Manage => "detail.tab.manage",
        GamepadDetailTab::Appearance => "detail.tab.appearance",
        GamepadDetailTab::Uninstall => "detail.tab.uninstall",
    }
}

#[derive(gpui::IntoElement)]
struct LocalizedText {
    key: &'static str,
}

impl RenderOnce for LocalizedText {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        cx.tr(self.key)
    }
}

fn detail_tab_label_key(tab: GamepadDetailTab) -> &'static str {
    match tab {
        GamepadDetailTab::Overview => "home.detail_tab_overview",
        GamepadDetailTab::Launch => "home.detail_tab_launch",
        GamepadDetailTab::Compatibility => "home.detail_tab_compatibility",
        GamepadDetailTab::LocalRuntime => "home.detail_tab_local_runtime",
        GamepadDetailTab::Shader => "home.detail_tab_shader",
        GamepadDetailTab::Manage => "home.detail_tab_manage",
        GamepadDetailTab::Appearance => "home.detail_tab_appearance",
        GamepadDetailTab::Uninstall => "home.detail_tab_uninstall",
    }
}

use crate::assets::CachedImageHandle;
use crate::popups::game_settings::GameSettingsModal;
use crate::shared_actions::{
    CheckUpdateButtonVariant, HideToTrayButtonVariant, PrimaryActionButtonVariant,
    localize_primary_label, render_check_update_button_with_locale,
    render_hide_to_tray_button_with_locale, render_primary_action_button,
};

use super::home_carousel::CardRect;
use super::overview_tab::{render_overview_tab, OverviewViewModel};

/// Computes Layer B (target hero banner) crossfade opacity from morph progress `p` in `[0.0, 1.0]`
/// using a smoothstep S-curve so the poster-to-banner image transition blends without a sudden snap.
pub fn hero_crossfade_alpha(p: f32) -> f32 {
    let t = ((p - 0.20) / 0.65).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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

pub struct DetailViewProps<'a> {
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
    pub install_label: &'a str,
    pub cta_presentation: PrimaryButtonPresentation,
    pub is_checking_update: bool,
    pub check_update_disabled: bool,
    pub show_hide_to_tray: bool,
    pub version_label: &'a str,
    pub size_label: &'a str,
    pub status_label: &'a str,
    pub active_tab: GamepadDetailTab,
    pub overview_vm: &'a OverviewViewModel,
    pub overview_scroll: &'a gpui::ScrollHandle,
    pub game_settings_modal: &'a Entity<GameSettingsModal>,
    pub show_guide_bar: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn render_detail_view(
    props: DetailViewProps<'_>,
    on_back: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_cycle_tab: impl Fn(i8, &mut gpui::Window, &mut gpui::App) + 'static,
    on_primary_cta: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_check_update: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_import_game: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_hide_to_tray: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_select_tab: impl Fn(GamepadDetailTab, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
    cx: &gpui::App,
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

    let tab_content: AnyElement =
        if !props.is_installed || props.active_tab == GamepadDetailTab::Overview {
            let overview_el = div()
                .id("gamepad-detail-overview-content")
                .w_full()
                .child(render_overview_tab(
                    props.title,
                    props.description,
                    props.overview_vm,
                    t,
                    cx,
                ));
            FocusGroup::new("detail.body", overview_el)
                .spillover(
                    FocusDirection::Up,
                    "detail.tabs",
                    SpilloverPolicy::LastFocusedOrNearest,
                )
                .into_any_element()
        } else {
            // GameSettingsModal in embedded mode already mounts FocusGroup("detail.body").
            div()
                .w_full()
                .child(props.game_settings_modal.clone())
                .into_any_element()
        };

    let origin = props.origin_rect;
    let viewport_w = props.viewport_w.max(origin.width);
    let viewport_h = props.viewport_h.max(origin.height);
    let hero_target_h = viewport_h * 0.46;
    let card_morph_dur = t.motion.card_morph();
    let radius_card = f32::from(t.radius.card_gamepad());

    // Layer B (Target Hero Banner): full-resolution artwork, or non-grayscale poster fallback for catalog games.
    let layer_b = props.hero_image.clone().or_else(|| {
        if !props.is_installed {
            props.poster_image.clone()
        } else {
            None
        }
    });

    // Brand bar inside Hero Banner: unified element tree across Expanding, Open, and Collapsing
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

    let brand_icon_base = div()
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
        ));
    let brand_icon_el: AnyElement = if is_animating {
        brand_icon_base
            .with_animation(
                ("gamepad-morph-brand-icon", props.morph_gen),
                Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                move |this, delta| {
                    let p = if is_collapsing { 1.0 - delta } else { delta };
                    let cur_sz = home_icon_px + (detail_icon_px - home_icon_px) * p;
                    let cur_r = home_icon_radius + (detail_icon_radius - home_icon_radius) * p;
                    this.w(gpui::Pixels::from(cur_sz))
                        .h(gpui::Pixels::from(cur_sz))
                        .rounded(gpui::Pixels::from(cur_r))
                },
            )
            .into_any_element()
    } else {
        brand_icon_base
            .w(t.scale.gamepad_detail_icon())
            .h(t.scale.gamepad_detail_icon())
            .rounded(t.radius.lg)
            .into_any_element()
    };

    let brand_title_base = div()
        .id("gamepad-morph-brand-title")
        .font_weight(gpui::FontWeight::EXTRA_BOLD)
        .text_color(t.colors.text_primary)
        .truncate()
        .child(props.title.to_string());
    let brand_title_el: AnyElement = if is_animating {
        brand_title_base
            .with_animation(
                ("gamepad-morph-brand-title", props.morph_gen),
                Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                move |this, delta| {
                    let p = if is_collapsing { 1.0 - delta } else { delta };
                    let cur_sz = home_title_px + (detail_title_px - home_title_px) * p;
                    this.text_size(gpui::Pixels::from(cur_sz))
                        .line_height(gpui::Pixels::from(cur_sz))
                },
            )
            .into_any_element()
    } else {
        brand_title_base
            .text_size(t.scale.gamepad_hero_title())
            .line_height(t.scale.gamepad_hero_title())
            .into_any_element()
    };

    let hero_brand_base = div()
        .id("gamepad-morph-hero-brand")
        .relative()
        .w_full()
        .flex()
        .items_center()
        .gap(t.scale.space_md())
        .child(brand_icon_el)
        .child(brand_title_el);
    let hero_brand: AnyElement = if is_animating {
        hero_brand_base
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
        hero_brand_base
            .px(t.scale.space_xxl())
            .pb(t.scale.space_lg())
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
        .h(t.scale.gamepad_topbar_height() * 1.4)
        .bg(linear_gradient(
            180.0,
            linear_color_stop(t.colors.bg_overlay_dim.opacity(0.82), 0.0),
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

    let on_back_cb = std::rc::Rc::new(on_back);
    let on_back_btn = std::rc::Rc::clone(&on_back_cb);
    let fixed_back_btn: Option<AnyElement> = (props.phase == CardMorphPhase::Open).then(|| {
        div()
            .id("gamepad-detail-back-btn-wrap")
            .absolute()
            .top_0()
            .left_0()
            .pl(t.scale.space_xl())
            .pt(t.scale.space_md())
            .child(
                div()
                    .id("gamepad-detail-back-btn")
                    .px(t.scale.space_xs())
                    .py(t.scale.space_xs())
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .text_color(t.colors.text_primary)
                    .hover(|s| s.opacity(0.82))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Back);
                        on_back_btn(window, cx);
                    })
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("\u{2190}"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(LocalizedText { key: "common.back" }),
                    ),
            )
            .into_any_element()
    });

    let show_local_default_bg =
        props.is_local_game && poster_layer.is_none() && layer_b.is_none();
    let hero_parallax_el = div()
        .id("gamepad-morph-hero-parallax")
        .absolute()
        .inset_0()
        .overflow_hidden()
        .when(show_local_default_bg, |d| {
            d.child(
                img("backgrounds/setup-wall.jpg")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
        })
        .when_some(poster_layer, |d, handle| {
            d.child(
                img(ImageSource::Render(handle))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .grayscale(!props.is_installed),
            )
        })
        .when_some(layer_b, |d, handle| {
            let layer_b_div = div()
                .id("gamepad-morph-hero-layer-b")
                .absolute()
                .inset_0()
                .child(
                    img(ImageSource::Render(handle))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                );
            d.child(if is_animating {
                layer_b_div
                    .with_animation(
                        ("gamepad-morph-hero-xfade", props.morph_gen),
                        Animation::new(card_morph_dur).with_easing(ease_out_quint()),
                        move |el, delta| {
                            let p = if is_collapsing { 1.0 - delta } else { delta };
                            el.opacity(p.clamp(0.0, 1.0))
                        },
                    )
                    .into_any_element()
            } else {
                layer_b_div.opacity(1.0).into_any_element()
            })
        });

    let hero_banner_base = div()
        .id("gamepad-morph-hero-banner")
        .w_full()
        .when(!is_animating, |this| {
            this.h(gpui::Pixels::from(hero_target_h))
        })
        .flex_shrink_0()
        .relative()
        .overflow_hidden()
        .bg(t.colors.bg_canvas)
        .flex()
        .items_end()
        // 2-Layer Crossfade Hero Banner: Layer A (origin poster) -> Layer B (target hero banner)
        .child(hero_parallax_el)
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

    let primary_node_id = FocusNodeId::from("detail.action.primary");
    let check_node_id = FocusNodeId::from("detail.action.check_update");
    let hide_tray_node_id = FocusNodeId::from("detail.action.hide_tray");
    let import_node_id = FocusNodeId::from("detail.action.import");

    let primary_focused = !is_animating && is_node_visually_focused(cx, &primary_node_id);
    let check_focused = !is_animating && is_node_visually_focused(cx, &check_node_id);
    let hide_tray_focused = !is_animating && is_node_visually_focused(cx, &hide_tray_node_id);
    let import_focused = !is_animating && is_node_visually_focused(cx, &import_node_id);

    let use_cta_presentation = should_render_cta_presentation(props.is_installed, props.button_type);
    let primary_disabled = use_cta_presentation && props.cta_presentation.disabled;
    let primary_sfx = if use_cta_presentation {
        match props.cta_presentation.action {
            Some(GameAction::Launch) => Some(ComponentSfxEvent::Play),
            Some(GameAction::Cancel) => Some(ComponentSfxEvent::Back),
            Some(_) => Some(ComponentSfxEvent::Confirm),
            None => None,
        }
    } else {
        Some(ComponentSfxEvent::Confirm)
    };
    let on_primary_cb = std::rc::Rc::new(on_primary_cta);
    let on_primary_click = std::rc::Rc::clone(&on_primary_cb);
    let primary_click_id = primary_node_id.clone();

    let on_check_cb = std::rc::Rc::new(on_check_update);
    let on_check_click = std::rc::Rc::clone(&on_check_cb);
    let check_click_id = check_node_id.clone();

    let on_hide_cb = std::rc::Rc::new(on_hide_to_tray);
    let on_hide_click = std::rc::Rc::clone(&on_hide_cb);
    let hide_click_id = hide_tray_node_id.clone();

    let on_import_cb = std::rc::Rc::new(on_import_game);
    let on_import_click = std::rc::Rc::clone(&on_import_cb);
    let import_click_id = import_node_id.clone();

    let primary_btn_el = if use_cta_presentation {
        render_primary_action_button(
            Some(ElementId::Name("gamepad-detail-primary-cta".into())),
            localize_primary_label(&props.cta_presentation.label, cx.locale()),
            props.cta_presentation.tone,
            Some(props.cta_presentation.icon_path),
            props.cta_presentation.disabled,
            PrimaryActionButtonVariant::Gamepad {
                focused: primary_focused,
                interactive: !is_animating,
            },
            move |window, cx| {
                if !FocusEngine::activate_from_pointer(primary_click_id.clone(), window, cx) {
                    on_primary_click(window, cx);
                }
            },
            t,
        )
    } else {
        render_primary_action_button(
            Some(ElementId::Name("gamepad-detail-install-cta".into())),
            props.install_label.to_string(),
            ButtonTone::Blue,
            Some("icons/download.svg"),
            false,
            PrimaryActionButtonVariant::Gamepad {
                focused: primary_focused,
                interactive: !is_animating,
            },
            move |window, cx| {
                if !FocusEngine::activate_from_pointer(primary_click_id.clone(), window, cx) {
                    on_primary_click(window, cx);
                }
            },
            t,
        )
    };
    let primary_action_el: AnyElement = if !is_animating && !primary_disabled {
        FocusNode::new(primary_node_id, FocusRole::Action, primary_btn_el)
            .activate_sfx(primary_sfx)
            .on_activate(move |window, cx| on_primary_cb(window, cx))
            .into_any_element()
    } else {
        primary_btn_el
    };

    let actions_row = div()
        .flex()
        .items_center()
        .gap(t.scale.space_sm())
        .child(primary_action_el)
        .when(props.is_installed && !props.is_local_game, |this| {
            let check_btn = render_check_update_button_with_locale(
                "gamepad-detail-check-update-btn",
                props.is_checking_update,
                props.check_update_disabled,
                CheckUpdateButtonVariant::GamepadLabeled {
                    focused: check_focused,
                    interactive: !is_animating,
                },
                move |window, cx| {
                    if !FocusEngine::activate_from_pointer(check_click_id.clone(), window, cx) {
                        on_check_click(window, cx);
                    }
                },
                cx.locale(),
                t,
            );
            let el: AnyElement = if !is_animating && !props.check_update_disabled {
                FocusNode::new(check_node_id.clone(), FocusRole::Action, check_btn)
                    .activate_sfx(Some(ComponentSfxEvent::Confirm))
                    .on_activate(move |window, cx| on_check_cb(window, cx))
                    .into_any_element()
            } else {
                check_btn
            };
            this.child(el)
        })
        .when(props.is_installed && props.show_hide_to_tray, |this| {
            let tray_btn = render_hide_to_tray_button_with_locale(
                "gamepad-detail-hide-to-tray-btn",
                HideToTrayButtonVariant::Gamepad {
                    focused: hide_tray_focused,
                    interactive: !is_animating,
                },
                move |window, cx| {
                    if !FocusEngine::activate_from_pointer(hide_click_id.clone(), window, cx) {
                        on_hide_click(window, cx);
                    }
                },
                cx.locale(),
                t,
            );
            let el: AnyElement = if !is_animating {
                FocusNode::new(hide_tray_node_id.clone(), FocusRole::Action, tray_btn)
                    .activate_sfx(Some(ComponentSfxEvent::Confirm))
                    .on_activate(move |window, cx| on_hide_cb(window, cx))
                    .into_any_element()
            } else {
                tray_btn
            };
            this.child(el)
        })
        .when(
            should_show_import_button(props.is_installed, props.button_type),
            |this| {
                let import_btn = div()
                    .id("gamepad-detail-import-btn")
                    .px(t.scale.space_lg())
                    .py(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface_elevated)
                    .border_2()
                    .border_color(if import_focused {
                        t.colors.border_focus
                    } else {
                        t.colors.border_subtle
                    })
                    .when(import_focused, |d| {
                        d.shadow(crate::gamepad::focus_glow_shadow(t))
                    })
                    .when(!is_animating, |d| {
                        d.cursor_pointer()
                            .hover(|s| {
                                s.bg(t.colors.bg_surface_hover)
                                    .border_color(t.colors.accent_primary)
                            })
                            .on_click(move |_, window, cx| {
                                if !FocusEngine::activate_from_pointer(
                                    import_click_id.clone(),
                                    window,
                                    cx,
                                ) {
                                    on_import_click(window, cx);
                                }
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
                            .text_size(t.typography.body())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(LocalizedText {
                                key: "common.import",
                            }),
                    );
                let el: AnyElement = if !is_animating {
                    FocusNode::new(import_node_id.clone(), FocusRole::Action, import_btn)
                        .activate_sfx(Some(ComponentSfxEvent::Confirm))
                        .on_activate(move |window, cx| on_import_cb(window, cx))
                        .into_any_element()
                } else {
                    import_btn.into_any_element()
                };
                this.child(el)
            },
        );

    // No Up spillover: DetailView traps focus above HomeCarousel and TopBar.
    let actions_group = FocusGroup::new("detail.actions", actions_row).spillover(
        FocusDirection::Down,
        "detail.tabs",
        SpilloverPolicy::LastFocusedOrNearest,
    );

    let tabs_row = div()
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .gap(t.scale.space_xs())
        .children(
            if props.is_installed {
                GamepadDetailTab::tabs_for(props.is_local_game)
            } else {
                &[GamepadDetailTab::Overview]
            }
            .iter()
            .copied()
            .map(|tab| {
                let is_active = !props.is_installed || tab == props.active_tab;
                let tab_node_id = FocusNodeId::from(detail_tab_focus_id(tab));
                let tab_click_id = tab_node_id.clone();
                let is_tab_focused = !is_animating && is_node_visually_focused(cx, &tab_node_id);
                let on_tab_focus = on_select_tab.clone();
                let on_tab_activate = on_select_tab.clone();
                let pill = div()
                    .id(("gamepad-detail-tab", tab as usize))
                    .px(t.scale.space_lg())
                    .py(t.scale.space_xs())
                    .rounded(t.radius.full)
                    .bg(if is_active {
                        t.colors.bg_surface_elevated
                    } else if is_tab_focused {
                        t.colors.bg_surface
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
                            .on_click(move |_, window, cx| {
                                let _ = FocusEngine::activate_from_pointer(
                                    tab_click_id.clone(),
                                    window,
                                    cx,
                                );
                            })
                    })
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(if is_active {
                                t.colors.text_primary
                            } else {
                                t.colors.text_muted
                            })
                            .child(LocalizedText {
                                key: detail_tab_label_key(tab),
                            }),
                    );
                FocusNode::new(tab_node_id, FocusRole::Tab, pill)
                    .active_item(is_active)
                    .enter_content_group("detail.body")
                    .sfx(FocusNodeSfx {
                        focus_enter: Some(ComponentSfxEvent::Move),
                        activate: Some(ComponentSfxEvent::Move),
                        release_grab: None,
                        pointer_reclick_active: None,
                    })
                    .on_focus_change(move |window, cx| on_tab_focus(tab, window, cx))
                    .on_activate(move |window, cx| on_tab_activate(tab, window, cx))
            }),
        );

    let tabs_group = FocusGroup::new("detail.tabs", tabs_row)
        .spillover(
            FocusDirection::Up,
            "detail.actions",
            SpilloverPolicy::LastFocusedOrNearest,
        )
        .spillover(
            FocusDirection::Down,
            "detail.body",
            SpilloverPolicy::LastFocusedOrNearest,
        );

    // Lower ~54% Detail Overlay Sheet INSIDE the same card — 100% solid opaque obsidian (`bg_canvas`)
    let sheet_inner = div()
        .id("gamepad-detail-sheet-body")
        .w_full()
        .when(is_animating, |this| this.flex_1().min_h_0())
        .when(!is_animating, |this| this.flex_shrink_0())
        .bg(t.colors.bg_canvas)
        .border_t_1()
        .border_color(t.colors.border_subtle)
        .px(t.scale.space_xxl())
        .pt(t.scale.space_lg())
        .pb(if props.show_guide_bar {
            t.scale.gamepad_guide_bar_height()
        } else {
            t.scale.space_xxl()
        })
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
                        .child(actions_group)
                        .child(render_inline_meta(
                            "home.detail_version",
                            props.version_label,
                            t.colors.text_primary,
                            t,
                        ))
                        .child(render_inline_meta(
                            "home.detail_install_size",
                            props.size_label,
                            t.colors.text_primary,
                            t,
                        ))
                        .child(render_inline_meta(
                            "home.detail_status",
                            props.status_label,
                            status_color,
                            t,
                        )),
                ),
        )
        // Centered pill tabs (all tabs when installed, OVERVIEW-only when uninstalled)
        .child(tabs_group)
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

    let border_col = t.colors.border_gamepad_card_focus;
    let default_tab_id = FocusNodeId::from(detail_tab_focus_id(props.active_tab));

    let wrap_scope = move |shell: AnyElement| -> AnyElement {
        if is_collapsing {
            return shell;
        }
        FocusScope::new(GAMEPAD_DETAIL_SCOPE, ScopeLayer::Overlay, shell)
            .default_node(default_tab_id)
            .on_cycle_tab(on_cycle_tab)
            .on_dismiss(move |window, cx| on_back_cb(window, cx))
            .into_any_element()
    };

    if !is_animating {
        let unified_scroll = div()
            .id("gamepad-detail-unified-scroll")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(props.overview_scroll)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(hero_banner_el)
                    .child(sheet_el),
            );

        let shell = div()
            .id("gamepad-detail-morph-shell")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .bg(t.colors.bg_canvas)
            .flex()
            .flex_col()
            .child(unified_scroll)
            // Fixed top gradient scrim & Back button pinned above scroll content (aligned with top-right HUD)
            .child(top_scrim_el)
            .children(fixed_back_btn)
            .into_any_element();
        return wrap_scope(shell);
    }

    let shell = div()
        .id("gamepad-detail-morph-shell")
        .absolute()
        .overflow_hidden()
        .bg(t.colors.bg_canvas)
        .flex()
        .flex_col()
        .child(hero_banner_el)
        .child(sheet_el)
        .child(top_scrim_el);

    let animated = shell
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
            },
        )
        .into_any_element();
    wrap_scope(animated)
}

fn render_inline_meta(
    label_key: &'static str,
    value: &str,
    value_color: gpui::Hsla,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .text_size(t.typography.xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.colors.text_muted)
                .child(LocalizedText { key: label_key }),
        )
        .child(
            div()
                .text_size(t.typography.sm())
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(value_color)
                .child(LocalizedMetaValue {
                    value: value.to_string(),
                }),
        )
        .into_any_element()
}

#[derive(gpui::IntoElement)]
struct LocalizedMetaValue {
    value: String,
}

impl RenderOnce for LocalizedMetaValue {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        match self.value.as_str() {
            "Local" => cx.tr("common.local").to_string(),
            "Not Installed" => cx.tr("common.not_installed").to_string(),
            _ => self.value,
        }
    }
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

    #[test]
    fn hero_crossfade_alpha_delays_blend_for_visible_card_morph() {
        assert_eq!(hero_crossfade_alpha(0.0), 0.0);
        assert!(hero_crossfade_alpha(0.20) <= 0.01);
        let mid = hero_crossfade_alpha(0.55);
        assert!(mid > 0.4 && mid < 0.7, "expected 0.4 < mid < 0.7, got {mid}");
        assert_eq!(hero_crossfade_alpha(1.0), 1.0);
    }
}
