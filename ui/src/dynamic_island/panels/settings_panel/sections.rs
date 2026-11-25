use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, relative,
};
use hyperx_app_state::format_bytes_compact;
use hyperx_components::{Button, ButtonSize, ButtonTone, DesignTokens, ThemeExt};
use hyperx_domain::{ProtonHealth, ProtonOperationState, RunningState};
use hyperx_launcher_settings::{delete_game_in_prefix_warning_message, delete_prefix_warning_message};

use super::IslandSettingsPanel;

impl Render for IslandSettingsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        // 1. Appearance & Lifecycle
        let mut swatches = div().flex().items_center().gap(t.scale.space_sm());
        for (idx, &(_name, accent)) in DesignTokens::PRESET_ACCENTS.iter().enumerate() {
            let is_active = t.colors.accent_primary == accent;
            swatches = swatches.child(
                div()
                    .id(ElementId::NamedInteger("island_accent_swatch".into(), idx as u64))
                    .w(t.scale.color_swatch_size())
                    .h(t.scale.color_swatch_size())
                    .rounded(t.radius.full)
                    .bg(accent)
                    .border_1()
                    .border_color(if is_active {
                        t.colors.text_primary
                    } else {
                        t.colors.border_strong
                    })
                    .cursor_pointer()
                    .hover(move |s| s.opacity(t.opacity.hover_muted))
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
            .child(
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
            )
            .child(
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
            );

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
                    .child(
                        Button::new("Save")
                            .id("island_settings_save_downloads")
                            .tone(ButtonTone::Primary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_download_settings(cx);
                            })),
                    ),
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
                                    .child("Max Concurrent (1-10)"),
                            )
                            .child(self.concurrent_downloads_input.clone()),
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
                                    .child("Workers (1-8)"),
                            )
                            .child(self.download_workers_input.clone()),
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
                            .child(self.speed_limit_input.clone()),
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
                    .child(self.allow_downloads_while_playing_toggle.clone()),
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
        let is_shared_prefix = self.use_shared_prefix_toggle.read(cx).checked;
        let mut folders_card = div()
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
                    .child(
                        Button::new("Save Paths")
                            .id("island_settings_save_paths")
                            .tone(ButtonTone::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_file_paths(cx);
                            })),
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
                            .text_color(t.colors.text_muted)
                            .child("Default Install Directory"),
                    )
                    .child(self.default_install_dir_input.clone()),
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
                    .child(self.default_prefix_dir_input.clone()),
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
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Shared Wine Prefix"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Use a single common prefix across all Windows games to save disk space."),
                            ),
                    )
                    .child(self.use_shared_prefix_toggle.clone()),
            );

        if is_shared_prefix {
            folders_card = folders_card.child(
                div()
                    .id("island_settings_shared_prefix_warning")
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.warning)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.warning)
                            .child("Shared Prefix Active"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child("All games share a common prefix directory. Uninstalling individual games will not delete the shared prefix to protect other installations. Registry and DLL overrides will be shared."),
                    ),
            );
        }

        folders_card = folders_card.child({
            let entity_check = cx.entity().clone();
            div()
                .pt(t.scale.space_xs())
                .border_t_1()
                .border_color(t.colors.border_subtle)
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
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
                                .child("Updates & Video Cache"),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child("Check for game updates and sync official background videos."),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .child(
                            Button::secondary("Check Updates")
                                .size(ButtonSize::Sm)
                                .tone(ButtonTone::Primary)
                                .on_click(move |_, _, cx| {
                                    entity_check.update(cx, |this, cx| {
                                        this.check_all_game_updates(cx);
                                    });
                                }),
                        ),
                )
        });

        // 4. HyperX-Proton Status & Auto-Updater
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
            && native_proton.path.as_deref() != Some("/usr/share/hyperx-proton");
        let is_system_managed = native_proton.externally_managed
            && native_proton.path.as_deref() == Some("/usr/share/hyperx-proton");

        let (proton_badge_text, proton_badge_color) = match &native_proton.operation {
            ProtonOperationState::Checking => ("Memeriksa", t.colors.accent_primary),
            ProtonOperationState::Downloading { .. } => ("Mengunduh", t.colors.accent_primary),
            ProtonOperationState::Verifying => ("Memverifikasi", t.colors.accent_primary),
            ProtonOperationState::Extracting => ("Mengekstrak", t.colors.accent_primary),
            ProtonOperationState::Failed(_) => ("Gagal", t.colors.danger),
            ProtonOperationState::Idle => match native_proton.health {
                ProtonHealth::Corrupted => ("Perlu Repair", t.colors.danger),
                ProtonHealth::NotInstalled => ("Belum Terpasang", t.colors.warning),
                ProtonHealth::Healthy if native_proton.update_available => {
                    ("Update Tersedia", t.colors.accent_primary)
                }
                ProtonHealth::Healthy => ("Aktif", t.colors.success),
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
                            .child("HyperX-Proton"),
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
                format!("Terpasang: {installed} · Terbaru: {latest}")
            }
            (Some(installed), Some(latest)) => {
                format!("Versi: {installed} (Terbaru: {latest})")
            }
            (Some(installed), None) => format!("Versi: {installed}"),
            (None, Some(latest)) => format!("Versi terbaru tersedia: {latest}"),
            (None, None) => "Belum ada versi terpasang".to_string(),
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
                    .child(format!("Lokasi: {path}")),
            );
        }

        if is_env_managed {
            runtime_card = runtime_card.child(
                div()
                    .id("island_settings_proton_env_note")
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child("Dikelola manual via HYPERX_PROTON_PATH (read-only)."),
            );
        } else if is_system_managed {
            runtime_card = runtime_card.child(
                div()
                    .id("island_settings_proton_system_note")
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Menggunakan paket sistem (/usr/share/hyperx-proton). Klik Install/Update untuk versi lokal."),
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
                    (*bytes_downloaded as f32 / *total_bytes as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let pct = (ratio * 100.0).round() as u32;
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
                                .child("Mengekstrak HyperX-Proton secara atomik..."),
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
                .or_else(|| Some("File runtime HyperX-Proton tidak lengkap atau rusak.".to_string())),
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
            .child(
                Button::new("Cek Update")
                    .id("island_settings_proton_check_btn")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.check_proton_update(cx);
                    })),
            )
            .child(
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
            );

        if show_repair {
            action_row = action_row.child(
                Button::new("Repair")
                    .id("island_settings_proton_repair_btn")
                    .tone(repair_tone)
                    .size(ButtonSize::Sm)
                    .disabled(actions_disabled)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.repair_proton(cx);
                    })),
            );
        }

        if running_state != RunningState::Idle {
            action_row = action_row.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Tutup game untuk Install/Update/Repair."),
            );
        }

        runtime_card = runtime_card.child(action_row);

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
                    .child("Manajemen Prefix"),
            );

        if prefixes.is_empty() {
            prefixes_card = prefixes_card.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Belum ada direktori prefix."),
            );
        } else {
            for pfx in prefixes {
                let pfx_for_btn = pfx.clone();
                let badge = if pfx.is_shared {
                    format!("Shared ({} game)", pfx.used_by_install_ids.len())
                } else if !pfx.used_by_install_ids.is_empty() {
                    format!("Digunakan ({})", pfx.used_by_install_ids.join(", "))
                } else {
                    "Tidak terpakai".to_string()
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
                        .child(
                            Button::new("Hapus")
                                .id(format!("delete_prefix_{}", pfx.name))
                                .tone(ButtonTone::Danger)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.request_delete_prefix(pfx_for_btn.clone());
                                    cx.notify();
                                })),
                        ),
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
                                        .child(format!("Data game: {install_id}")),
                                )
                                .child(
                                    Button::new("Hapus Data")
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
                                ),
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
                            .child(
                                Button::new("Batal")
                                    .id("cancel_delete_game_pfx")
                                    .tone(ButtonTone::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.cancel_delete_game_in_prefix();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("Ya, Hapus Data Game")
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
                            ),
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
                            .child(
                                Button::new("Batal")
                                    .id("cancel_delete_prefix")
                                    .tone(ButtonTone::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.cancel_delete_prefix();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("Ya, Hapus Prefix")
                                    .id("confirm_delete_prefix_btn")
                                    .tone(ButtonTone::Danger)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_prefix_confirmed(pfx_name.clone(), cx);
                                    })),
                            ),
                    ),
            );
        }

        div()
            .id("island_settings_panel")
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(appearance_card)
            .child(downloads_card)
            .child(folders_card)
            .child(runtime_card)
            .child(prefixes_card)
    }
}
