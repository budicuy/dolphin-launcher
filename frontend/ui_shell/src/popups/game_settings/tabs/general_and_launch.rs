use gpui::{Context, ParentElement, Styled, Window, div};
use hyperx_components::button::{Button, ButtonSize, ButtonTone};
use hyperx_components::tokens::DesignTokens;

use crate::popups::{focusable_toggle, GameSettingsModal};

impl GameSettingsModal {
    pub(crate) fn render_general_tab(
        &mut self,
        t: &DesignTokens,
        install_id: &str,
        display_name: &str,
        installed_version: &str,
        _cx: &mut Context<Self>,
    ) -> gpui::Div {
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        // Details Info Box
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
                                            .child(display_name.to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(format!("Install ID: {} | Version: {}", install_id, installed_version)),
                                    ),
                            ),
                    )
                    .child(
                        // Prefix Path
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Wine / Proton Prefix Directory"),
                            )
                            .child(self.prefix_path_input.clone()),
                    )
    }

    pub(crate) fn render_launch_tab(
        &mut self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
                let selected_is_custom = self
                    .preset_dropdown
                    .read(cx)
                    .selected_item()
                    .and_then(|o| o.id.as_ref())
                    .and_then(|id| {
                        self.session
                            .read(cx)
                            .env_presets
                            .iter()
                            .find(|p| &p.id == id)
                            .map(|p| !p.builtin)
                    })
                    .unwrap_or(false);

                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        div()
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
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Environment Preset (presets.json)"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.preset_dropdown.clone()),
                                    )
                                    .child(
                                        div().flex_shrink_0().child(
                                            Button::primary("Terapkan")
                                                .size(ButtonSize::Md)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.apply_selected_preset(cx);
                                                })),
                                        ),
                                    )
                                    .children(selected_is_custom.then(|| {
                                        div().flex_shrink_0().child(
                                            Button::secondary("Hapus")
                                                .tone(ButtonTone::Danger)
                                                .size(ButtonSize::Md)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.delete_selected_preset(cx);
                                                })),
                                        )
                                    }))
                                    .child(
                                        div().flex_shrink_0().child(
                                            Button::secondary("Buka presets.json")
                                                .size(ButtonSize::Md)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.open_presets_file(cx);
                                                })),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.preset_name_input.clone()),
                                    )
                                    .child(
                                        div().flex_shrink_0().child(
                                            Button::secondary("Simpan Preset")
                                                .size(ButtonSize::Sm)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.save_current_as_preset(cx);
                                                })),
                                        ),
                                    ),
                            ),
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
                    )
    }

    pub(crate) fn render_xxmi_tab(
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
                                            .child("Enable XXMI (3DMigoto Mod Loader)"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Inject 3DMigoto mod loader libraries when launching game."),
                                    ),
                            )
                            .child(focusable_toggle(
                                "gs_xxmi_toggle",
                                &self.xxmi_toggle_focus,
                                self.xxmi_toggle.clone(),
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
                                    .child("XXMI Mod Directory"),
                            )
                            .child(self.xxmi_path_input.clone()),
                    )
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
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Compatibility Runner (Linux)"),
                            )
                            .child(self.runner_dropdown.clone()),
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
