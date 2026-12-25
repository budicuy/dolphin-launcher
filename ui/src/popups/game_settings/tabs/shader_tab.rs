use gpui::prelude::FluentBuilder;
use gpui::{Context, IntoElement, ParentElement, SharedString, Styled, Window, div};
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::LocaleExt;
use dolphin_domain::RunningState;
use dolphin_ui_controllers::game_settings::format_shader_cache_size_mb;

use super::super::super::focusable_button;
use super::super::{GameSettingsModal, SettingsFocusTarget};

/// Returns the button tone used by the Shader tab's Open Shader Folder action.
pub(in crate::popups::game_settings) fn shader_open_folder_button_tone() -> ButtonTone {
    ButtonTone::Secondary
}

impl GameSettingsModal {
    pub fn render_shader_tab(
        &self,
        t: &DesignTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_game_running = !matches!(
            self.session.read(cx).running_state,
            RunningState::Idle
        );

        let (size_readout, path_subtitle, is_error) = if self.ctrl.is_loading_shader_info {
            (cx.tr("game_settings.shader_size_calculating").to_string(), None, false)
        } else if let Some(err) = &self.ctrl.shader_info_error {
            (
                cx.tf("game_settings.shader_failed_to_load", &[("err", err)]),
                None,
                true,
            )
        } else if let Some(info) = &self.ctrl.shader_cache_info {
            (
                format_shader_cache_size_mb(info.size_bytes),
                Some(shorten_home_path(&info.path)),
                false,
            )
        } else {
            ("0.0 MB".to_string(), None, false)
        };

        let entity_open = cx.entity().clone();
        let open_btn = focusable_button(
            "game_settings_shader_open_folder_btn",
            &self.shader_open_folder_focus,
            Button::secondary(cx.tr("game_settings.shader_open_folder"))
                .size(ButtonSize::Sm)
                .tone(shader_open_folder_button_tone()),
            window,
            cx,
            move |_window, cx| {
                entity_open.update(cx, |this, cx| {
                    this.open_shader_cache_folder(cx);
                });
            },
        );

        let clear_disabled = self.ctrl.is_clearing_shader_cache || is_game_running;
        let entity_clear = cx.entity().clone();
        let clear_label = if self.ctrl.is_clearing_shader_cache {
            cx.tr("game_settings.shader_clearing_ellipsis")
        } else {
            cx.tr("game_settings.shader_clear_btn")
        };
        let clear_btn = focusable_button(
            "game_settings_shader_clear_btn",
            &self.shader_clear_cache_focus,
            Button::secondary(clear_label)
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Danger)
                .disabled(clear_disabled),
            window,
            cx,
            move |_window, cx| {
                entity_clear.update(cx, |this, cx| {
                    this.request_clear_shader_cache(cx);
                });
            },
        );

        div()
            .flex()
            .flex_col()
            .gap(t.scale.space_lg())
            // Overview Card
            .child(
                div()
                    .w_full()
                    .p(t.scale.space_md())
                    .rounded(t.radius.lg)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .px(t.scale.space_xs())
                                    .py(t.scale.space_xs())
                                    .rounded(t.radius.sm)
                                    .bg(t.colors.info_soft)
                                    .text_color(t.colors.info)
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(cx.tr("game_settings.shader_isolated_badge")),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("game_settings.shader_isolated_title")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child(cx.tr("game_settings.shader_isolated_desc")),
                    ),
            )
            // STORAGE & LIMIT section
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("game_settings.shader_storage_header")),
                    )
                    // Shader Cache Size Limit row
                    .child(
                        self.gamepad_focus_ring(
                            SettingsFocusTarget::ShaderSizeDropdown,
                            t,
                            cx,
                            div()
                                .w_full()
                                .p(t.scale.space_sm())
                                .rounded(t.radius.md)
                                .bg(t.colors.bg_surface)
                                .border_1()
                                .border_color(t.colors.border_subtle)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(t.scale.space_xs())
                                        .child(
                                            div()
                                                .text_size(t.typography.sm())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.colors.text_primary)
                                                .truncate()
                                                .child(cx.tr("game_settings.shader_cache_limit")),
                                        )
                                        .child(self.shader_size_tooltip.clone()),
                                )
                                .child(
                                    div()
                                        .w(t.scale.control_height_lg() * 4.5)
                                        .flex_shrink_0()
                                        .child(self.shader_cache_size_dropdown.clone()),
                                ),
                        ),
                    )
                    // Current Cache Usage row (with 1-row inline Open Folder + Clear Cache actions)
                    .child(
                        div()
                            .w_full()
                            .p(t.scale.space_sm())
                            .rounded(t.radius.md)
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(t.scale.space_sm())
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(t.scale.space_xxs())
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(t.scale.space_xs())
                                                    .child(
                                                        div()
                                                            .text_size(t.typography.sm())
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(t.colors.text_primary)
                                                            .child(cx.tr("game_settings.shader_current_usage")),
                                                    )
                                                    .child(self.shader_usage_tooltip.clone())
                                                    .child(
                                                        div()
                                                            .text_size(t.typography.sm())
                                                            .font_weight(
                                                                gpui::FontWeight::SEMIBOLD,
                                                            )
                                                            .text_color(if is_error {
                                                                t.colors.danger
                                                            } else {
                                                                t.colors.accent_primary
                                                            })
                                                            .child(SharedString::from(
                                                                size_readout,
                                                            )),
                                                    ),
                                            )
                                            .when_some(path_subtitle, |el, path| {
                                                el.child(
                                                    div()
                                                        .text_size(t.typography.xs())
                                                        .text_color(t.colors.text_muted)
                                                        .truncate()
                                                        .child(SharedString::from(path)),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(t.scale.space_xs())
                                            .child(self.gamepad_focus_ring(
                                                SettingsFocusTarget::ShaderOpenFolder,
                                                t,
                                                cx,
                                                open_btn,
                                            ))
                                            .child(self.gamepad_focus_ring(
                                                SettingsFocusTarget::ShaderClearCache,
                                                t,
                                                cx,
                                                clear_btn,
                                            )),
                                    ),
                            )
                            .when(is_game_running, |el| {
                                el.child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.warning)
                                        .child(cx.tr("game_settings.shader_stop_running_hint")),
                                )
                            }),
                    ),
            )
    }
}

fn shorten_home_path(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Some(rest) = path.strip_prefix(&home)
    {
        return format!("~{rest}");
    }
    path.to_string()
}
