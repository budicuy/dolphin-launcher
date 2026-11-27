use gpui::{
    Animation, AnimationExt, AnyElement, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, ease_out_quint, relative, svg,
};
use hyperx_components::tokens::DesignTokens;
use hyperx_domain::ButtonType;
use hyperx_gamepad_ui_ctrl::{CardMorphPhase, GamepadDetailTab};

use crate::popups::game_settings::GameSettingsModal;
use crate::render_game_icon_badge;

use super::home_carousel::CardRect;
use super::overview_tab::{OverviewViewModel, render_overview_tab};

pub struct DetailMorphProps<'a> {
    pub phase: CardMorphPhase,
    pub morph_gen: usize,
    pub origin_rect: CardRect,
    pub title: &'a str,
    pub description: &'a str,
    pub icon_path: Option<&'a str>,
    pub button_type: ButtonType,
    pub version_label: &'a str,
    pub size_label: &'a str,
    pub status_label: &'a str,
    pub active_tab: GamepadDetailTab,
    pub overview_vm: &'a OverviewViewModel,
    pub game_settings_modal: &'a Entity<GameSettingsModal>,
}

pub fn render_detail_morph(
    props: DetailMorphProps<'_>,
    on_primary_cta: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_verify_repair: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_open_folder: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_open_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    on_select_tab: impl Fn(GamepadDetailTab, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let is_collapsing = props.phase == CardMorphPhase::Collapsing;
    let is_animating = matches!(
        props.phase,
        CardMorphPhase::Expanding | CardMorphPhase::Collapsing
    );

    let cta_label = match props.button_type {
        ButtonType::Launch => "Play",
        ButtonType::Update => "Update Game",
        ButtonType::Download => "Download",
        ButtonType::Resume => "Resume",
        ButtonType::Pause => "Pause",
        ButtonType::Queued => "Queued",
    };
    let cta_icon = match props.button_type {
        ButtonType::Launch => "icons/play.svg",
        ButtonType::Update => "icons/refresh.svg",
        ButtonType::Download | ButtonType::Resume => "icons/download.svg",
        ButtonType::Pause => "icons/pause.svg",
        ButtonType::Queued => "icons/clock.svg",
    };

    let tab_content: AnyElement = if props.active_tab == GamepadDetailTab::Overview {
        div()
            .id("gamepad-detail-overview-scroll")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(render_overview_tab(props.description, props.overview_vm, t))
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
    let card_morph_dur = t.motion.card_morph();
    let radius_card = f32::from(t.radius.card_gamepad());

    let shell = div()
        .id("gamepad-detail-morph-shell")
        .absolute()
        .inset_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        // Top ~46% Hero Banner (transparent so Layer 0 BackgroundStage live video/artwork shines through)
        .child(
            div()
                .w_full()
                .h(relative(0.46))
                .relative()
                .flex()
                .items_end()
                .p(t.scale.space_xl())
                .bg(t.colors.bg_gamepad_scrim_bottom)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_md())
                        .child(render_game_icon_badge(
                            props.icon_path,
                            t.scale.gamepad_detail_icon(),
                            t.radius.card_gamepad(),
                            t.scale.icon_lg(),
                            t.colors.bg_surface_elevated,
                            t,
                        ))
                        .child(
                            div()
                                .text_3xl()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.colors.text_primary)
                                .child(props.title.to_uppercase()),
                        ),
                ),
        )
        // Bottom ~54% Detail Overlay Sheet
        .child(
            div()
                .w_full()
                .flex_1()
                .min_h_0()
                .bg(t.colors.bg_gamepad_sheet)
                .border_t_1()
                .border_color(t.colors.border_subtle)
                .px(t.scale.space_xl())
                .py(t.scale.space_lg())
                .flex()
                .flex_col()
                .gap(t.scale.space_lg())
                // Top Action Bar
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_md())
                        // Left: Big CTA + inline metadata (Version, Install Size, Status)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_lg())
                                .child(
                                    div()
                                        .id("gamepad-detail-primary-cta")
                                        .cursor_pointer()
                                        .px(t.scale.space_xl())
                                        .py(t.scale.space_sm())
                                        .rounded(t.radius.full)
                                        .bg(t.colors.accent_primary)
                                        .hover(|s| s.bg(t.colors.accent_hover))
                                        .flex()
                                        .items_center()
                                        .gap(t.scale.space_xs())
                                        .on_click(move |_, window, cx| on_primary_cta(window, cx))
                                        .child(
                                            svg()
                                                .path(cta_icon)
                                                .size(t.scale.icon_sm())
                                                .text_color(t.colors.text_on_accent),
                                        )
                                        .child(
                                            div()
                                                .text_base()
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(t.colors.text_on_accent)
                                                .child(cta_label),
                                        ),
                                )
                                .child(render_inline_meta("Version", props.version_label, t))
                                .child(render_inline_meta("Install Size", props.size_label, t))
                                .child(render_inline_meta("Status", props.status_label, t)),
                        )
                        // Right: 3 square SVG icon buttons
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .child(render_square_icon_btn(
                                    "gamepad-detail-verify-btn",
                                    "icons/shield-check.svg",
                                    on_verify_repair,
                                    t,
                                ))
                                .child(render_square_icon_btn(
                                    "gamepad-detail-folder-btn",
                                    "icons/folder.svg",
                                    on_open_folder,
                                    t,
                                ))
                                .child(render_square_icon_btn(
                                    "gamepad-detail-settings-btn",
                                    "icons/sliders.svg",
                                    on_open_settings,
                                    t,
                                )),
                        ),
                )
                // Centered 6 pill tabs
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(t.scale.space_xs())
                        .children(GamepadDetailTab::ALL.into_iter().map(|tab| {
                            let is_active = tab == props.active_tab;
                            let on_tab = on_select_tab.clone();
                            div()
                                .id(("gamepad-detail-tab", tab as usize))
                                .cursor_pointer()
                                .px(t.scale.space_md())
                                .py(t.scale.space_xs())
                                .rounded(t.radius.full)
                                .bg(if is_active {
                                    t.colors.accent_primary
                                } else {
                                    t.colors.bg_surface_elevated
                                })
                                .border_1()
                                .border_color(if is_active {
                                    t.colors.accent_primary
                                } else {
                                    t.colors.border_subtle
                                })
                                .on_click(move |_, window, cx| on_tab(tab, window, cx))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(if is_active {
                                            t.colors.text_on_accent
                                        } else {
                                            t.colors.text_secondary
                                        })
                                        .child(tab.label()),
                                )
                        })),
                )
                // Tab Content
                .child(tab_content),
        );

    if !is_animating {
        return shell.into_any_element();
    }

    shell
        .with_animation(
            ("gamepad-card-morph", props.morph_gen),
            Animation::new(card_morph_dur).with_easing(ease_out_quint()),
            move |this, delta| {
                let progress = if is_collapsing { 1.0 - delta } else { delta };
                let inv = (1.0 - progress).clamp(0.0, 1.0);
                this.opacity(progress.clamp(0.0, 1.0))
                    .left(gpui::Pixels::from(origin.x * inv))
                    .top(gpui::Pixels::from(origin.y * inv))
                    .rounded(gpui::Pixels::from(radius_card * inv))
            },
        )
        .into_any_element()
}

fn render_inline_meta(label: &'static str, value: &str, t: &DesignTokens) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .text_xs()
                .text_color(t.colors.text_muted)
                .child(label),
        )
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.colors.text_primary)
                .child(value.to_string()),
        )
        .into_any_element()
}

fn render_square_icon_btn(
    id: &'static str,
    icon_path: &'static str,
    on_click: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .id(id)
        .cursor_pointer()
        .size(t.scale.gamepad_action_icon_btn())
        .rounded(t.radius.card_gamepad())
        .bg(t.colors.bg_surface_elevated)
        .border_1()
        .border_color(t.colors.border_subtle)
        .hover(|s| {
            s.bg(t.colors.bg_surface_hover)
                .border_color(t.colors.accent_primary)
        })
        .flex()
        .items_center()
        .justify_center()
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(
            svg()
                .path(icon_path)
                .size(t.scale.icon_sm())
                .text_color(t.colors.text_primary),
        )
        .into_any_element()
}
