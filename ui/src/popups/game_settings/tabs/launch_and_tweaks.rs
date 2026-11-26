use gpui::{Context, ParentElement, Styled, Window, div};
use hyperx_app_state::format_bytes;
use hyperx_components::RadioItem;
use hyperx_components::tokens::DesignTokens;
use hyperx_game_settings_ctrl::resolve_active_wuwa_quality;

use crate::popups::{focusable_toggle, GameSettingsModal};

impl GameSettingsModal {
    pub(crate) fn render_launch_tab(
        &mut self,
        t: &DesignTokens,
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
                    .child(self.executable_path_input.clone()),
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
                    .child(self.launch_args_input.clone()),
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
                    .child(self.env_vars_input.clone()),
            );

        if game_id.eq_ignore_ascii_case("wuwa") {
            let active_tier = resolve_active_wuwa_quality(
                &self.ctrl.active_wuwa_quality,
                &self.ctrl.installed_optional_packages,
            );
            let tiers = [("sd", "SD"), ("hd", "HD"), ("uhd", "UHD")];
            let mut radio_list = div().flex().flex_col().gap(t.scale.space_xs());
            for (tier, label) in tiers {
                let is_installed = self
                    .ctrl
                    .installed_optional_packages
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(tier));
                let (badge_label, badge_color) = if is_installed {
                    ("Installed", t.colors.success)
                } else {
                    ("Not Installed", t.colors.danger)
                };
                let mut item = RadioItem::new(format!("wuwa_quality_{tier}"), label)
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
                    .find(|p| p.id.eq_ignore_ascii_case(tier))
                {
                    item = item.trailing_text(format_bytes(pkg.download_size_bytes));
                }
                radio_list = radio_list.child(item);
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
                                    .child("Graphics Quality (-krqlv)"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Choose active texture quality for Wuthering Waves (-krqlv)."),
                            ),
                    )
                    .child(radio_list),
            );
        }

        container
    }

    pub(crate) fn render_fps_tab(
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
                                    .flex()
                                    .flex_col()
                                    .gap(t.scale.space_xxs())
                                    .child(
                                        div()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_size(t.typography.body())
                                            .text_color(t.colors.text_primary)
                                            .child("Enable Framerate Unlocker"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Unlock native 60 FPS cap to high-refresh monitor rate."),
                                    ),
                            )
                            .child(focusable_toggle(
                                "gs_fps_unlock_toggle",
                                &self.fps_unlock_toggle_focus,
                                self.fps_unlock_toggle.clone(),
                                window,
                                cx,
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
                                    .child("Target Framerate (FPS)"),
                            )
                            .child(self.target_fps_input.clone()),
                    )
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
                            .child(focusable_toggle(
                                "gs_mangohud_toggle",
                                &self.mangohud_toggle_focus,
                                self.mangohud_toggle.clone(),
                                window,
                                cx,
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
                            .child(focusable_toggle(
                                "gs_gamemode_toggle",
                                &self.gamemode_toggle_focus,
                                self.gamemode_toggle.clone(),
                                window,
                                cx,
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
                            .child(focusable_toggle(
                                "gs_gamescope_toggle",
                                &self.gamescope_toggle_focus,
                                self.gamescope_toggle.clone(),
                                window,
                                cx,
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
                            .child(self.gamescope_args_input.clone()),
                    )
    }
}
