use std::rc::Rc;

use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, relative,
};
use dolphin_app_state::format_bytes_compact;
use dolphin_components::{Button, ButtonSize, ButtonTone, DesignTokens, ThemeExt};
use dolphin_domain::{
    AppUpdateOperationState, ProtonHealth, ProtonOperationState, RunningState, UpdateChannel,
};
use dolphin_launcher_settings::{delete_game_in_prefix_warning_message, delete_prefix_warning_message};

use crate::gamepad::{FocusBoundsMap, record_focus_bounds};

use super::{IslandSettingsPanel, SettingsPanelFocusTarget};

fn focus_ring_wrap(
    id: impl Into<ElementId>,
    target: SettingsPanelFocusTarget,
    el: impl IntoElement,
    focused: bool,
    bounds_map: &FocusBoundsMap<SettingsPanelFocusTarget>,
    t: &DesignTokens,
) -> gpui::Stateful<gpui::Div> {
    let map = Rc::clone(bounds_map);
    let mut wrap = div()
        .id(id)
        .rounded(t.radius.sm)
        .border_2()
        .border_color(if focused {
            t.colors.border_focus
        } else {
            t.colors.transparent
        });
    if focused {
        wrap = wrap.shadow(crate::gamepad::focus_glow_shadow(t));
    }
    wrap.on_prepaint(move |info, _, _| {
        record_focus_bounds(&map, target.clone(), info.bounds);
    })
    .child(el)
}

impl Render for IslandSettingsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pending_scroll_to_focus {
            if let Some(target) = self.focused_target.clone() {
                let _ = self.ensure_focused_visible(&target, cx);
            } else {
                self.pending_scroll_to_focus = false;
            }
        }
        let t = *cx.tokens();
        self.focus_bounds.borrow_mut().clear();

        // 1. Appearance & Lifecycle
        let mut swatches = div().flex().items_center().gap(t.scale.space_sm());
        for (idx, &(_name, accent)) in DesignTokens::PRESET_ACCENTS.iter().enumerate() {
            let is_active = t.colors.accent_primary == accent;
            let target = SettingsPanelFocusTarget::AccentSwatch(idx);
            let is_focused = self.is_target_focused(&target, cx);
            let swatch_map = Rc::clone(&self.focus_bounds);
            let mut swatch_el = div()
                .id(ElementId::NamedInteger("island_accent_swatch".into(), idx as u64))
                .w(t.scale.color_swatch_size())
                .h(t.scale.color_swatch_size())
                .rounded(t.radius.full)
                .bg(accent)
                .border_2()
                .border_color(if is_focused {
                    t.colors.border_focus
                } else if is_active {
                    t.colors.text_primary
                } else {
                    t.colors.border_strong
                })
                .cursor_pointer()
                .hover(move |s| s.opacity(t.opacity.hover_muted));
            if is_focused {
                swatch_el = swatch_el.shadow(crate::gamepad::focus_glow_shadow(&t));
            }
            swatches = swatches.child(
                swatch_el
                    .on_prepaint(move |info, _, _| {
                        record_focus_bounds(&swatch_map, target.clone(), info.bounds);
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let new_tokens = cx.tokens().with_accent(accent);
                        cx.set_global(new_tokens);
                    })),
            );
        }

        let popup_notif_enabled = self.popup_notifications_enabled(cx);
        let popup_notif_pill = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs())
            .child(focus_ring_wrap(
                "focus_popup_notif_on",
                SettingsPanelFocusTarget::PopupNotifOn,
                Button::new("On")
                    .id("settings_popup_notif_on")
                    .tone(if popup_notif_enabled {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_popup_notifications_enabled(true, cx);
                    })),
                self.is_target_focused(&SettingsPanelFocusTarget::PopupNotifOn, cx),
                &self.focus_bounds,
                &t,
            ))
            .child(focus_ring_wrap(
                "focus_popup_notif_off",
                SettingsPanelFocusTarget::PopupNotifOff,
                Button::new("Off")
                    .id("settings_popup_notif_off")
                    .tone(if !popup_notif_enabled {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_popup_notifications_enabled(false, cx);
                    })),
                self.is_target_focused(&SettingsPanelFocusTarget::PopupNotifOff, cx),
                &self.focus_bounds,
                &t,
            ));

        let appearance_card = div()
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
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Accent Theme"),
                    )
                    .child(swatches),
            )
            .child(self.render_after_launch_row(&t, cx))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Popup Notif"),
                    )
                    .child(popup_notif_pill),
            );

        // 2. Downloads
        let mut downloads_card = div()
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
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Downloads"),
                    )
                    .child(focus_ring_wrap(
                        "focus_save_downloads",
                        SettingsPanelFocusTarget::SaveDownloads,
                        Button::new("Save")
                            .id("island_settings_save_downloads")
                            .tone(ButtonTone::Primary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_download_settings(cx);
                            })),
                        self.is_target_focused(&SettingsPanelFocusTarget::SaveDownloads, cx),
                        &self.focus_bounds,
                        &t,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Workers (1-8)"),
                            )
                            .child(focus_ring_wrap(
                                "focus_workers_text",
                                SettingsPanelFocusTarget::WorkersText,
                                self.download_workers_input.clone(),
                                self.is_target_focused(&SettingsPanelFocusTarget::WorkersText, cx),
                                &self.focus_bounds,
                                &t,
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Speed Limit (KB/s, 0 = Unlimited)"),
                            )
                            .child(focus_ring_wrap(
                                "focus_speed_limit_text",
                                SettingsPanelFocusTarget::SpeedLimitText,
                                self.speed_limit_input.clone(),
                                self.is_target_focused(
                                    &SettingsPanelFocusTarget::SpeedLimitText,
                                    cx,
                                ),
                                &self.focus_bounds,
                                &t,
                            )),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .pt(t.scale.space_xs())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Download while playing"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Keep background downloads running while a game is active (off by default to save CPU/RAM)."),
                            ),
                    )
                    .child(focus_ring_wrap(
                        "focus_allow_while_playing",
                        SettingsPanelFocusTarget::AllowWhilePlayingToggle,
                        self.allow_downloads_while_playing_toggle.clone(),
                        self.is_target_focused(
                            &SettingsPanelFocusTarget::AllowWhilePlayingToggle,
                            cx,
                        ),
                        &self.focus_bounds,
                        &t,
                    )),
            );

        if let Some(err) = self.state.downloads_error() {
            downloads_card = downloads_card.child(
                div()
                    .id("island_settings_downloads_error")
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err.to_string()),
            );
        }

        // 3. Folders / Paths & Storage
        let folders_card = div()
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
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Paths & Storage"),
                    )
                    .child(focus_ring_wrap(
                        "focus_save_paths",
                        SettingsPanelFocusTarget::SavePaths,
                        Button::new("Save Paths")
                            .id("island_settings_save_paths")
                            .tone(ButtonTone::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_file_paths(cx);
                            })),
                        self.is_target_focused(&SettingsPanelFocusTarget::SavePaths, cx),
                        &self.focus_bounds,
                        &t,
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
                            .text_color(t.colors.text_muted)
                            .child("Default Install Directory"),
                    )
                    .child({
                        let text_focused =
                            self.is_target_focused(&SettingsPanelFocusTarget::InstallDirText, cx);
                        let browse_focused =
                            self.is_target_focused(&SettingsPanelFocusTarget::InstallDirBrowse, cx);
                        self.default_install_dir_input
                            .read(cx)
                            .set_focus_rings(text_focused, browse_focused);
                        self.default_install_dir_input.clone()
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
                            .text_color(t.colors.text_muted)
                            .child("Default Prefix Directory"),
                    )
                    .child({
                        let text_focused =
                            self.is_target_focused(&SettingsPanelFocusTarget::PrefixDirText, cx);
                        let browse_focused =
                            self.is_target_focused(&SettingsPanelFocusTarget::PrefixDirBrowse, cx);
                        self.default_prefix_dir_input
                            .read(cx)
                            .set_focus_rings(text_focused, browse_focused);
                        self.default_prefix_dir_input.clone()
                    }),
            );

        // 4. Dolphin Proton Status & Auto-Updater
        let (native_proton, running_state) = {
            let sess = self.session.read(cx);
            (sess.native_proton.clone(), sess.running_state)
        };
        let op_active = matches!(
            native_proton.operation,
            ProtonOperationState::Checking
                | ProtonOperationState::Downloading { .. }
                | ProtonOperationState::Verifying
                | ProtonOperationState::Extracting
        );
        let actions_disabled = Self::proton_actions_disabled(&native_proton, running_state);
        let is_env_managed = native_proton.externally_managed
            && native_proton.path.as_deref() != Some("/usr/share/dolphin-proton");
        let is_system_managed = native_proton.externally_managed
            && native_proton.path.as_deref() == Some("/usr/share/dolphin-proton");

        let (proton_badge_text, proton_badge_color) = match &native_proton.operation {
            ProtonOperationState::Checking => ("Checking", t.colors.accent_primary),
            ProtonOperationState::Downloading { .. } => ("Downloading", t.colors.accent_primary),
            ProtonOperationState::Verifying => ("Verifying", t.colors.accent_primary),
            ProtonOperationState::Extracting => ("Extracting", t.colors.accent_primary),
            ProtonOperationState::Failed(_) => ("Failed", t.colors.danger),
            ProtonOperationState::Idle => match native_proton.health {
                ProtonHealth::Corrupted => ("Needs Repair", t.colors.danger),
                ProtonHealth::NotInstalled => ("Not Installed", t.colors.warning),
                ProtonHealth::Healthy if native_proton.update_available => {
                    ("Update Available", t.colors.accent_primary)
                }
                ProtonHealth::Healthy => ("Active", t.colors.success),
            },
        };

        let mut runtime_card = div()
            .id("island_settings_native_proton_card")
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
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Dolphin Proton"),
                    )
                    .child(
                        div()
                            .id("island_settings_native_proton_badge")
                            .px(t.scale.space_xs())
                            .py(t.scale.space_xxs())
                            .rounded(t.radius.sm)
                            .bg(t.colors.bg_surface_elevated)
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(proton_badge_color)
                            .child(proton_badge_text),
                    ),
            );

        // Installed / latest version & path details
        let version_line = match (
            native_proton.version.as_deref(),
            native_proton.latest_version.as_deref(),
        ) {
            (Some(installed), Some(latest)) if native_proton.update_available => {
                format!("Installed: {installed} · Latest: {latest}")
            }
            (Some(installed), Some(latest)) => {
                format!("Version: {installed} (Latest: {latest})")
            }
            (Some(installed), None) => format!("Version: {installed}"),
            (None, Some(latest)) => format!("Latest version available: {latest}"),
            (None, None) => "No version installed yet".to_string(),
        };
        runtime_card = runtime_card.child(
            div()
                .text_size(t.typography.xs())
                .text_color(t.colors.text_secondary)
                .child(version_line),
        );

        if let Some(ref path) = native_proton.path {
            runtime_card = runtime_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(format!("Location: {path}")),
            );
        }

        if is_env_managed {
            runtime_card = runtime_card.child(
                div()
                    .id("island_settings_proton_env_note")
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child("Manually managed via DOLPHIN_PROTON_PATH (read-only)."),
            );
        } else if is_system_managed {
            runtime_card = runtime_card.child(
                div()
                    .id("island_settings_proton_system_note")
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Using system package (/usr/share/dolphin-proton). Click Install/Update for a local version."),
            );
        }

        // Progress bar during active download / verification / extraction
        match &native_proton.operation {
            ProtonOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                speed_bps,
            } => {
                let ratio = if *total_bytes > 0 {
                    (*bytes_downloaded as f64 / *total_bytes as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let pct = (ratio * 100.0).round() as u8;
                let mb_done = *bytes_downloaded as f64 / (1024.0 * 1024.0);
                let mb_total = *total_bytes as f64 / (1024.0 * 1024.0);
                let mb_speed = *speed_bps as f64 / (1024.0 * 1024.0);
                let progress_label = if *total_bytes > 0 {
                    format!("{pct}% · {mb_done:.1} MB / {mb_total:.1} MB · {mb_speed:.1} MB/s")
                } else {
                    format!("{mb_done:.1} MB · {mb_speed:.1} MB/s")
                };
                runtime_card = runtime_card.child(
                    div()
                        .id("island_settings_proton_progress")
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child(progress_label),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(t.scale.space_xs())
                                .rounded(t.radius.full)
                                .bg(t.colors.bg_input)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(ratio))
                                        .rounded(t.radius.full)
                                        .bg(t.colors.accent_primary),
                                ),
                        ),
                );
            }
            ProtonOperationState::Verifying => {
                runtime_card = runtime_card.child(
                    div()
                        .id("island_settings_proton_progress")
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child("Memverifikasi checksum SHA256..."),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(t.scale.space_xs())
                                .rounded(t.radius.full)
                                .bg(t.colors.bg_input)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w_full()
                                        .rounded(t.radius.full)
                                        .bg(t.colors.accent_primary),
                                ),
                        ),
                );
            }
            ProtonOperationState::Extracting => {
                runtime_card = runtime_card.child(
                    div()
                        .id("island_settings_proton_progress")
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child("Extracting Dolphin Proton atomically..."),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(t.scale.space_xs())
                                .rounded(t.radius.full)
                                .bg(t.colors.bg_input)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w_full()
                                        .rounded(t.radius.full)
                                        .bg(t.colors.accent_primary),
                                ),
                        ),
                );
            }
            _ => {}
        }

        // Error / Corrupted detail banner
        let error_detail = match &native_proton.operation {
            ProtonOperationState::Failed(msg) => Some(msg.clone()),
            _ if native_proton.health == ProtonHealth::Corrupted => native_proton
                .issue_detail
                .clone()
                .or_else(|| Some("Dolphin Proton runtime files are incomplete or corrupted.".to_string())),
            _ => None,
        };
        if let Some(detail) = error_detail {
            runtime_card = runtime_card.child(
                div()
                    .id("island_settings_proton_error_banner")
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.danger)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(detail),
            );
        }

        // Action buttons
        let show_repair = native_proton.installed
            || native_proton.health == ProtonHealth::Corrupted
            || matches!(native_proton.operation, ProtonOperationState::Failed(_));
        let install_or_update_label = if !native_proton.installed {
            "Install"
        } else {
            "Update"
        };
        let highlight_primary =
            !native_proton.installed || native_proton.update_available;
        let repair_tone = if native_proton.health == ProtonHealth::Corrupted
            || matches!(native_proton.operation, ProtonOperationState::Failed(_))
        {
            ButtonTone::Danger
        } else {
            ButtonTone::Secondary
        };

        let mut action_row = div()
            .w_full()
            .pt(t.scale.space_xxs())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.scale.space_xs())
            .child(focus_ring_wrap(
                "focus_proton_check_update",
                SettingsPanelFocusTarget::ProtonCheckUpdate,
                Button::new("Cek Update")
                    .id("island_settings_proton_check_btn")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.check_proton_update(cx);
                    })),
                self.is_target_focused(&SettingsPanelFocusTarget::ProtonCheckUpdate, cx),
                &self.focus_bounds,
                &t,
            ))
            .child(focus_ring_wrap(
                "focus_proton_install_update",
                SettingsPanelFocusTarget::ProtonInstallOrUpdate,
                Button::new(install_or_update_label)
                    .id("island_settings_proton_update_btn")
                    .tone(if highlight_primary {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Secondary
                    })
                    .size(ButtonSize::Sm)
                    .disabled(actions_disabled)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.install_or_update_proton(cx);
                    })),
                self.is_target_focused(&SettingsPanelFocusTarget::ProtonInstallOrUpdate, cx),
                &self.focus_bounds,
                &t,
            ));

        if show_repair {
            action_row = action_row.child(focus_ring_wrap(
                "focus_proton_repair",
                SettingsPanelFocusTarget::ProtonRepair,
                Button::new("Repair")
                    .id("island_settings_proton_repair_btn")
                    .tone(repair_tone)
                    .size(ButtonSize::Sm)
                    .disabled(actions_disabled)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.repair_proton(cx);
                    })),
                self.is_target_focused(&SettingsPanelFocusTarget::ProtonRepair, cx),
                &self.focus_bounds,
                &t,
            ));
        }

        if running_state != RunningState::Idle {
            action_row = action_row.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Close the game to Install/Update/Repair."),
            );
        }

        runtime_card = runtime_card.child(action_row);

        // 4b. Launcher Updates
        let app_update = self.session.read(cx).app_update.clone();
        let active_channel = self.state.update_channel();
        let app_op_active = Self::app_update_operation_active(&app_update.operation);
        let app_install_disabled = Self::app_update_install_disabled(&app_update);
        let app_action_label = Self::app_update_action_label(&app_update);

        let (app_badge_text, app_badge_color): (String, _) = match &app_update.operation {
            AppUpdateOperationState::Checking => ("Checking".into(), t.colors.accent_primary),
            AppUpdateOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                ..
            } => {
                let pct = if *total_bytes > 0 {
                    ((*bytes_downloaded as f64 / *total_bytes as f64) * 100.0).round() as u8
                } else {
                    0
                };
                (format!("Downloading {pct}%"), t.colors.accent_primary)
            }
            AppUpdateOperationState::Verifying => ("Verifying".into(), t.colors.accent_primary),
            AppUpdateOperationState::Applying => ("Applying".into(), t.colors.accent_primary),
            AppUpdateOperationState::ReadyToRestart => ("Ready to Restart".into(), t.colors.success),
            AppUpdateOperationState::Failed(_) => ("Failed".into(), t.colors.danger),
            AppUpdateOperationState::Idle => {
                if !app_update.managed_install {
                    ("Managed Externally".into(), t.colors.warning)
                } else if app_update.update_available {
                    ("Update Available".into(), t.colors.accent_primary)
                } else {
                    ("Up to Date".into(), t.colors.success)
                }
            }
        };

        let version_display = if app_update.current_version.is_empty() {
            "v0.0.0".to_string()
        } else {
            format!("v{}", app_update.current_version)
        };
        let commit_display = if app_update.current_commit.is_empty() {
            "dev"
        } else {
            app_update.current_commit.as_str()
        };

        let channel_segmented = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs())
            .child(focus_ring_wrap(
                "focus_update_channel_stable",
                SettingsPanelFocusTarget::UpdateChannelStable,
                Button::new("Stable")
                    .id("settings_update_channel_stable")
                    .tone(if active_channel == UpdateChannel::Stable {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_update_channel(UpdateChannel::Stable, cx);
                    })),
                self.is_target_focused(&SettingsPanelFocusTarget::UpdateChannelStable, cx),
                &self.focus_bounds,
                &t,
            ))
            .child(focus_ring_wrap(
                "focus_update_channel_rolling",
                SettingsPanelFocusTarget::UpdateChannelRolling,
                Button::new("Rolling")
                    .id("settings_update_channel_rolling")
                    .tone(if active_channel == UpdateChannel::Rolling {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_update_channel(UpdateChannel::Rolling, cx);
                    })),
                self.is_target_focused(&SettingsPanelFocusTarget::UpdateChannelRolling, cx),
                &self.focus_bounds,
                &t,
            ));

        let mut launcher_updates_card = div()
            .id("island_settings_launcher_updates_card")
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
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Launcher Updates"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(format!("{version_display} · {commit_display}")),
                            ),
                    )
                    .child(
                        div()
                            .id("island_settings_launcher_update_badge")
                            .px(t.scale.space_xs())
                            .py(t.scale.space_xxs())
                            .rounded(t.radius.sm)
                            .bg(t.colors.bg_surface_elevated)
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(app_badge_color)
                            .child(app_badge_text),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child("Update Channel"),
                    )
                    .child(channel_segmented),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Check on Startup"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Automatically check for updates in background"),
                            ),
                    )
                    .child(focus_ring_wrap(
                        "focus_auto_check_updates",
                        SettingsPanelFocusTarget::AutoCheckUpdatesToggle,
                        self.auto_check_updates_toggle.clone(),
                        self.is_target_focused(&SettingsPanelFocusTarget::AutoCheckUpdatesToggle, cx),
                        &self.focus_bounds,
                        &t,
                    )),
            );

        if app_update.update_available {
            let target_ver = app_update
                .latest_version
                .as_deref()
                .filter(|v| !v.is_empty())
                .unwrap_or("latest");
            let target_commit = app_update
                .latest_commit
                .as_deref()
                .filter(|c| !c.is_empty())
                .map(|c| format!(" ({c})"))
                .unwrap_or_default();
            launcher_updates_card = launcher_updates_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_secondary)
                    .child(format!("Available: v{target_ver}{target_commit}")),
            );
            if let Some(notes) = app_update.release_notes.as_deref().filter(|n| !n.trim().is_empty()) {
                let preview = notes
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("\n");
                launcher_updates_card = launcher_updates_card.child(
                    div()
                        .p(t.scale.space_xs())
                        .rounded(t.radius.sm)
                        .bg(t.colors.bg_surface_elevated)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(preview),
                );
            }
        }

        match &app_update.operation {
            AppUpdateOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                speed_bps,
            } => {
                let ratio = if *total_bytes > 0 {
                    (*bytes_downloaded as f64 / *total_bytes as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let pct = (ratio * 100.0).round() as u8;
                let mb_done = *bytes_downloaded as f64 / (1024.0 * 1024.0);
                let mb_total = *total_bytes as f64 / (1024.0 * 1024.0);
                let mb_speed = *speed_bps as f64 / (1024.0 * 1024.0);
                let progress_label = if *total_bytes > 0 {
                    format!("{pct}% · {mb_done:.1} MB / {mb_total:.1} MB · {mb_speed:.1} MB/s")
                } else {
                    format!("{mb_done:.1} MB · {mb_speed:.1} MB/s")
                };
                launcher_updates_card = launcher_updates_card.child(
                    div()
                        .id("island_settings_app_update_progress")
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child(progress_label),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(t.scale.space_xs())
                                .rounded(t.radius.full)
                                .bg(t.colors.bg_input)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(ratio))
                                        .rounded(t.radius.full)
                                        .bg(t.colors.accent_primary),
                                ),
                        ),
                );
            }
            AppUpdateOperationState::Verifying => {
                launcher_updates_card = launcher_updates_card.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child("Verifying SHA-256 checksum..."),
                );
            }
            AppUpdateOperationState::Applying => {
                launcher_updates_card = launcher_updates_card.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child("Applying update atomically..."),
                );
            }
            AppUpdateOperationState::Failed(msg) => {
                launcher_updates_card = launcher_updates_card.child(
                    div()
                        .id("island_settings_app_update_error")
                        .p(t.scale.space_xs())
                        .rounded(t.radius.sm)
                        .bg(t.colors.bg_surface_elevated)
                        .border_1()
                        .border_color(t.colors.danger)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.danger)
                        .child(msg.clone()),
                );
            }
            _ => {}
        }

        if !app_update.managed_install {
            let reason = app_update
                .unmanaged_reason
                .clone()
                .unwrap_or_else(|| "Updates are managed externally for this installation.".into());
            launcher_updates_card = launcher_updates_card.child(
                div()
                    .id("island_settings_app_update_unmanaged")
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(reason),
            );
        }

        let app_highlight_primary = app_update.managed_install
            && (app_update.update_available
                || matches!(app_update.operation, AppUpdateOperationState::ReadyToRestart));
        launcher_updates_card = launcher_updates_card.child(
            div()
                .w_full()
                .pt(t.scale.space_xxs())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(t.scale.space_xs())
                .child(focus_ring_wrap(
                    "focus_app_check_update",
                    SettingsPanelFocusTarget::AppCheckUpdate,
                    Button::new("Check for Updates")
                        .id("island_settings_app_check_btn")
                        .tone(ButtonTone::Secondary)
                        .size(ButtonSize::Sm)
                        .disabled(app_op_active)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.check_app_update(cx);
                        })),
                    self.is_target_focused(&SettingsPanelFocusTarget::AppCheckUpdate, cx),
                    &self.focus_bounds,
                    &t,
                ))
                .child(focus_ring_wrap(
                    "focus_app_install_restart",
                    SettingsPanelFocusTarget::AppInstallOrRestart,
                    Button::new(app_action_label)
                        .id("island_settings_app_install_btn")
                        .tone(if app_highlight_primary {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Secondary
                        })
                        .size(ButtonSize::Sm)
                        .disabled(app_install_disabled)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.install_or_restart_app_update(cx);
                        })),
                    self.is_target_focused(&SettingsPanelFocusTarget::AppInstallOrRestart, cx),
                    &self.focus_bounds,
                    &t,
                )),
        );

        // 5. Prefix Management
        let prefixes = self.session.read(cx).prefixes.clone();
        let mut prefixes_card = div()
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
                    .child("Prefix Management"),
            );

        if prefixes.is_empty() {
            prefixes_card = prefixes_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("No prefix directories yet."),
            );
        } else {
            for pfx in prefixes {
                let pfx_for_btn = pfx.clone();
                let badge = if pfx.is_shared {
                    format!("Shared ({} games)", pfx.used_by_install_ids.len())
                } else if !pfx.used_by_install_ids.is_empty() {
                    format!("Used by ({})", pfx.used_by_install_ids.join(", "))
                } else {
                    "Unused".to_string()
                };
                prefixes_card = prefixes_card.child(
                    div()
                        .w_full()
                        .p(t.scale.space_xs())
                        .rounded(t.radius.sm)
                        .bg(t.colors.bg_surface_elevated)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(t.scale.space_xxs())
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(pfx.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .child(format!(
                                            "{badge} · {}",
                                            format_bytes_compact(pfx.size_bytes)
                                        )),
                                ),
                        )
                        .child(focus_ring_wrap(
                            SharedString::from(format!("focus_delete_prefix_{}", pfx.name)),
                            SettingsPanelFocusTarget::DeletePrefix(pfx.name.clone()),
                            Button::new("Delete")
                                .id(format!("delete_prefix_{}", pfx.name))
                                .tone(ButtonTone::Danger)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.request_delete_prefix(pfx_for_btn.clone());
                                    cx.notify();
                                })),
                            self.is_target_focused(
                                &SettingsPanelFocusTarget::DeletePrefix(pfx.name.clone()),
                                cx,
                            ),
                            &self.focus_bounds,
                            &t,
                        )),
                );

                if pfx.is_shared && !pfx.used_by_install_ids.is_empty() {
                    let mut per_game_row = div()
                        .pl(t.scale.space_sm())
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs());
                    for install_id in &pfx.used_by_install_ids {
                        let pfx_name = pfx.name.clone();
                        let iid = install_id.clone();
                        let game_del_focused = self.is_target_focused(
                            &SettingsPanelFocusTarget::DeleteGameInPrefix(
                                pfx.name.clone(),
                                install_id.clone(),
                            ),
                            cx,
                        );
                        per_game_row = per_game_row.child(
                            div()
                                .w_full()
                                .px(t.scale.space_xs())
                                .py(t.scale.space_xxs())
                                .rounded(t.radius.sm)
                                .bg(t.colors.bg_surface)
                                .border_1()
                                .border_color(t.colors.border_subtle)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(t.scale.space_xs())
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_secondary)
                                        .child(format!("Game data: {install_id}")),
                                )
                                .child(focus_ring_wrap(
                                    SharedString::from(format!(
                                        "focus_delete_game_pfx_{}_{}",
                                        pfx.name, install_id
                                    )),
                                    SettingsPanelFocusTarget::DeleteGameInPrefix(
                                        pfx.name.clone(),
                                        install_id.clone(),
                                    ),
                                    Button::new("Delete Data")
                                        .id(format!("delete_game_pfx_{}_{}", pfx.name, install_id))
                                        .tone(ButtonTone::Secondary)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.state.request_delete_game_in_prefix(
                                                pfx_name.clone(),
                                                iid.clone(),
                                            );
                                            cx.notify();
                                        })),
                                    game_del_focused,
                                    &self.focus_bounds,
                                    &t,
                                )),
                        );
                    }
                    prefixes_card = prefixes_card.child(per_game_row);
                }
            }
        }

        if let Some((pfx_name, install_id)) = self.state.confirm_delete_game_in_prefix().cloned() {
            let pfx_clone = pfx_name.clone();
            let iid_clone = install_id.clone();
            let warning_msg = delete_game_in_prefix_warning_message(&pfx_name, &install_id);
            prefixes_card = prefixes_card.child(
                div()
                    .id("confirm_delete_game_in_prefix_banner")
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.warning)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.warning)
                            .child(warning_msg),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(t.scale.space_xs())
                            .child(focus_ring_wrap(
                                "focus_cancel_delete_game_pfx",
                                SettingsPanelFocusTarget::ConfirmBannerCancel,
                                Button::new("Cancel")
                                    .id("cancel_delete_game_pfx")
                                    .tone(ButtonTone::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.cancel_delete_game_in_prefix();
                                        cx.notify();
                                    })),
                                self.is_target_focused(
                                    &SettingsPanelFocusTarget::ConfirmBannerCancel,
                                    cx,
                                ),
                                &self.focus_bounds,
                                &t,
                            ))
                            .child(focus_ring_wrap(
                                "focus_confirm_delete_game_pfx",
                                SettingsPanelFocusTarget::ConfirmBannerConfirm,
                                Button::new("Yes, Delete Game Data")
                                    .id("confirm_delete_game_pfx_btn")
                                    .tone(ButtonTone::Danger)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_game_data_in_prefix_confirmed(
                                            pfx_clone.clone(),
                                            iid_clone.clone(),
                                            cx,
                                        );
                                    })),
                                self.is_target_focused(
                                    &SettingsPanelFocusTarget::ConfirmBannerConfirm,
                                    cx,
                                ),
                                &self.focus_bounds,
                                &t,
                            )),
                    ),
            );
        }

        if let Some(target) = self.state.confirm_delete_prefix().cloned() {
            let pfx_name = target.name.clone();
            let warning_msg = delete_prefix_warning_message(&target);
            prefixes_card = prefixes_card.child(
                div()
                    .id("confirm_delete_prefix_banner")
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.danger)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.danger)
                            .child(warning_msg),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(t.scale.space_xs())
                            .child(focus_ring_wrap(
                                "focus_cancel_delete_prefix",
                                SettingsPanelFocusTarget::ConfirmBannerCancel,
                                Button::new("Cancel")
                                    .id("cancel_delete_prefix")
                                    .tone(ButtonTone::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.cancel_delete_prefix();
                                        cx.notify();
                                    })),
                                self.is_target_focused(
                                    &SettingsPanelFocusTarget::ConfirmBannerCancel,
                                    cx,
                                ),
                                &self.focus_bounds,
                                &t,
                            ))
                            .child(focus_ring_wrap(
                                "focus_confirm_delete_prefix",
                                SettingsPanelFocusTarget::ConfirmBannerConfirm,
                                Button::new("Yes, Delete Prefix")
                                    .id("confirm_delete_prefix_btn")
                                    .tone(ButtonTone::Danger)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_prefix_confirmed(pfx_name.clone(), cx);
                                    })),
                                self.is_target_focused(
                                    &SettingsPanelFocusTarget::ConfirmBannerConfirm,
                                    cx,
                                ),
                                &self.focus_bounds,
                                &t,
                            )),
                    ),
            );
        }

        let interface_audio_card = div()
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
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_muted)
                    .child("INTERFACE & AUDIO"),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Gamepad Mode UI"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Full-screen console carousel layout"),
                            ),
                    )
                    .child(focus_ring_wrap(
                        "focus_gamepad_mode_ui",
                        SettingsPanelFocusTarget::GamepadModeUi,
                        self.gamepad_mode_ui_toggle.clone(),
                        self.is_target_focused(&SettingsPanelFocusTarget::GamepadModeUi, cx),
                        &self.focus_bounds,
                        &t,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("UI Sound Effects"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Navigation and confirmation audio cues"),
                            ),
                    )
                    .child(focus_ring_wrap(
                        "focus_ui_sound_effects",
                        SettingsPanelFocusTarget::UiSoundEffects,
                        self.ui_sound_effects_toggle.clone(),
                        self.is_target_focused(&SettingsPanelFocusTarget::UiSoundEffects, cx),
                        &self.focus_bounds,
                        &t,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Startup Video"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Play intro animation when launching"),
                            ),
                    )
                    .child(focus_ring_wrap(
                        "focus_startup_video",
                        SettingsPanelFocusTarget::StartupVideo,
                        self.startup_video_toggle.clone(),
                        self.is_target_focused(&SettingsPanelFocusTarget::StartupVideo, cx),
                        &self.focus_bounds,
                        &t,
                    )),
            );

        let artwork_search_card = div()
            .id("island_settings_steamgriddb_card")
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
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("SteamGridDB API Key (Optional)"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xxs())
                            .child(
                                Button::new("Clear")
                                    .id("island_settings_sgdb_clear")
                                    .tone(ButtonTone::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_steamgriddb_api_key(true, cx);
                                    })),
                            )
                            .child(
                                Button::new("Save")
                                    .id("island_settings_sgdb_save")
                                    .tone(ButtonTone::Secondary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_steamgriddb_api_key(false, cx);
                                    })),
                            ),
                    ),
            )
            .child(self.steamgriddb_api_key_input.clone())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Stored locally in config.json. Leave blank to use Steam Store search without a key."),
            );

        div()
            .id("island_settings_panel")
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(interface_audio_card)
            .child(appearance_card)
            .child(downloads_card)
            .child(folders_card)
            .child(artwork_search_card)
            .child(runtime_card)
            .child(launcher_updates_card)
            .child(prefixes_card)
    }
}
