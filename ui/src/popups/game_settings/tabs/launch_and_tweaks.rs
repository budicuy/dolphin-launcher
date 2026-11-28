use gpui::prelude::FluentBuilder;
use gpui::{Context, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Window, div};
use hyperx_app_state::format_bytes;
use hyperx_components::RadioItem;
use hyperx_components::tokens::DesignTokens;
use hyperx_game_settings_ctrl::resolve_active_wuwa_quality;

use crate::popups::game_settings::SettingsFocusTarget;
use crate::popups::{focusable_toggle, GameSettingsModal};

impl GameSettingsModal {
    pub(crate) fn render_launch_tab(
        &mut self,
        t: &DesignTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let game_id = {
            let lib_read = self.library.read(cx);
            lib_read
                .details
                .get(&self.ctrl.install_id)
                .map(|d| d.game_id.clone())
                .or_else(|| {
                    lib_read
                        .installs
                        .iter()
                        .find(|c| c.id == self.ctrl.install_id)
                        .map(|c| c.game_id.clone())
                })
                .unwrap_or_default()
        };

        let mut container = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_secondary)
                            .child("Game Executable Path (.exe)"),
                    )
                    .child({
                        let bounds_map = std::rc::Rc::clone(&self.focus_bounds);
                        let exec_focused = self
                            .is_gamepad_target_focused(SettingsFocusTarget::ExecutableText, cx)
                            || self.is_gamepad_target_focused(
                                SettingsFocusTarget::ExecutableBrowse,
                                cx,
                            );
                        div()
                            .id("gs_exec_path_focus_ring")
                            .rounded(t.radius.md)
                            .border_2()
                            .border_color(if exec_focused {
                                t.colors.border_focus
                            } else {
                                t.colors.transparent
                            })
                            .when(exec_focused, |d| {
                                d.shadow(crate::gamepad::focus_glow_shadow(t))
                            })
                            .on_prepaint(move |info, _window, _cx| {
                                let bounds = info.bounds;
                                let mut left_bounds = bounds;
                                left_bounds.size.width = bounds.size.width * 0.75;
                                let mut right_bounds = bounds;
                                right_bounds.origin.x =
                                    bounds.origin.x + left_bounds.size.width;
                                right_bounds.size.width = bounds.size.width * 0.25;
                                crate::gamepad::record_focus_bounds(
                                    &bounds_map,
                                    SettingsFocusTarget::ExecutableText,
                                    left_bounds,
                                );
                                crate::gamepad::record_focus_bounds(
                                    &bounds_map,
                                    SettingsFocusTarget::ExecutableBrowse,
                                    right_bounds,
                                );
                            })
                            .child(self.executable_path_input.clone())
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_secondary)
                            .child("Custom Launch Arguments"),
                    )
                    .child(self.gamepad_focus_ring(
                        SettingsFocusTarget::LaunchArgs,
                        t,
                        cx,
                        self.launch_args_input.clone(),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_secondary)
                            .child("Environment Variables"),
                    )
                    .child(self.gamepad_focus_ring(
                        SettingsFocusTarget::EnvVars,
                        t,
                        cx,
                        self.env_vars_input.clone(),
                    )),
            );

        if self.embedded_mode {
            container = container.child(self.render_embedded_save_row(t, window, cx));
        }

        if game_id.eq_ignore_ascii_case("wuwa") {
            let active_tier = resolve_active_wuwa_quality(
                self.ctrl.active_wuwa_quality,
                &self.ctrl.installed_optional_packages,
            );
            let mut radio_list = div().flex().flex_col().gap(t.scale.space_xs());
            for (idx, tier) in hyperx_domain::WuwaQualityTier::ALL.into_iter().enumerate() {
                let tier_str = tier.as_str();
                let is_installed = self
                    .ctrl
                    .installed_optional_packages
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(tier_str));
                let (badge_label, badge_color) = if is_installed {
                    ("Installed", t.colors.success)
                } else {
                    ("Not Installed", t.colors.danger)
                };
                let mut item = RadioItem::new(format!("wuwa_quality_{tier_str}"), tier.label())
                    .selected(active_tier == Some(tier))
                    .status_badge(badge_label, badge_color)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_installed {
                            this.select_installed_wuwa_quality(tier, cx);
                        } else {
                            this.request_wuwa_quality_download(tier, cx);
                        }
                    }));
                if let Some(pkg) = self
                    .ctrl
                    .available_optional_packages
                    .iter()
                    .find(|p| p.id.eq_ignore_ascii_case(tier_str))
                {
                    item = item.trailing_text(format_bytes(pkg.download_size_bytes));
                }
                radio_list = radio_list.child(self.gamepad_focus_ring(
                    SettingsFocusTarget::WuwaQuality(idx),
                    t,
                    cx,
                    item,
                ));
            }

            container = container.child(
                div()
                    .p(t.scale.space_md())
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.md)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Graphics Quality"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Choose active texture quality for Wuthering Waves."),
                            ),
                    )
                    .child(radio_list),
            );
        }

        container
    }

    pub(crate) fn render_compat_tab(
        &mut self,
        t: &DesignTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .rounded(t.radius.md)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Enable MangoHud Overlay"),
                            )
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::Mangohud,
                                t,
                                cx,
                                focusable_toggle(
                                    "gs_mangohud_toggle",
                                    &self.mangohud_toggle_focus,
                                    self.mangohud_toggle.clone(),
                                    window,
                                    cx,
                                ),
                            )),
                    )
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .rounded(t.radius.md)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Enable GameMode (Feral)"),
                            )
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::Gamemode,
                                t,
                                cx,
                                focusable_toggle(
                                    "gs_gamemode_toggle",
                                    &self.gamemode_toggle_focus,
                                    self.gamemode_toggle.clone(),
                                    window,
                                    cx,
                                ),
                            )),
                    )
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .rounded(t.radius.md)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Enable Gamescope Micro-Compositor"),
                            )
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::Gamescope,
                                t,
                                cx,
                                focusable_toggle(
                                    "gs_gamescope_toggle",
                                    &self.gamescope_toggle_focus,
                                    self.gamescope_toggle.clone(),
                                    window,
                                    cx,
                                ),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Gamescope Arguments"),
                            )
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::GamescopeArgs,
                                t,
                                cx,
                                self.gamescope_args_input.clone(),
                            )),
                    )
                    .when(self.embedded_mode, |this| {
                        this.child(self.render_embedded_save_row(t, window, cx))
                    })
    }
}
