use gpui::{
    Context, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, relative,
};
use hyperx_components::button::{Button, ButtonSize, ButtonTone};
use hyperx_components::modal::{ModalBackdrop, PopupFrame};
use hyperx_components::tokens::ThemeExt;

use hyperx_app_state::format_bytes;
use hyperx_gamepad::InputMode;

use crate::gamepad::current_input_mode;
use crate::popups::{focusable_button, focusable_toggle};

use super::{DownloadFocusTarget, DownloadGameModal};

impl Render for DownloadGameModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let gamepad_active = current_input_mode(cx) == InputMode::Gamepad;
        let gp_focus = self.gamepad_focus;
        let is_gp_focused = |target: DownloadFocusTarget| gamepad_active && gp_focus == Some(target);

        let existing_install = self.existing_install_toggle.read(cx).checked;
        let is_submitting = self.is_submitting;

        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .w_full();

        // 1. Import Existing toggle card
        let existing_card = div()
            .p(t.scale.space_md())
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(if is_gp_focused(DownloadFocusTarget::ExistingInstallToggle) {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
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
                            .child("Import Existing Installation"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Point to your existing game folder to skip downloading game archives."),
                    ),
            )
            .child(focusable_toggle(
                "download_existing_install_toggle",
                &self.existing_install_toggle_focus,
                self.existing_install_toggle.clone(),
                window,
                cx,
            ));

        body = body.child(existing_card);

        // 2. Installation Path (always primary for both Direct Download and Folder-First Import)
        let install_path_row = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(if existing_install {
                        "Existing Game Directory *"
                    } else {
                        "Target Installation Directory *"
                    }),
            )
            .child(
                div()
                    .rounded(t.radius.md)
                    .border_1()
                    .border_color(
                        if is_gp_focused(DownloadFocusTarget::InstallDirText)
                            || is_gp_focused(DownloadFocusTarget::InstallDirBrowse)
                        {
                            t.colors.border_focus
                        } else {
                            t.colors.transparent
                        },
                    )
                    .child(self.install_dir_input.clone()),
            );

        body = body.child(install_path_row);

        // 3. Prefix Path (read-only shared prefix)
        let shared_prefix_display = hyperx_download_wizard::resolve_default_prefix_path(
            &self.session.read(cx).global_settings.default_prefix_dir,
        );
        let shared_prefix_for_btn = shared_prefix_display.clone();
        let prefix_path_row = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child("Wine / Proton Prefix Directory (Managed in Settings)"),
            )
            .child(
                div()
                    .p(t.scale.space_sm())
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.md)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex_1()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_primary)
                            .child(shared_prefix_display),
                    )
                    .child(
                        div()
                            .rounded(t.radius.md)
                            .border_1()
                            .border_color(if is_gp_focused(DownloadFocusTarget::OpenPrefixFolder) {
                                t.colors.border_focus
                            } else {
                                t.colors.transparent
                            })
                            .child(
                                Button::secondary("Open Folder")
                                    .id("dl_wizard_open_prefix_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Primary)
                                    .on_click(move |_, _, _cx| {
                                        let dir = shared_prefix_for_btn.clone();
                                        let _ = std::fs::create_dir_all(&dir);
                                        let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
                                    }),
                            ),
                    ),
            );

        body = body.child(prefix_path_row);

        // 4. Verify Toggle (when existing_install is true)
        if existing_install {
            body = body.child(
                div()
                    .p(t.scale.space_sm())
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(if is_gp_focused(DownloadFocusTarget::VerifyOnImportToggle) {
                        t.colors.border_focus
                    } else {
                        t.colors.border_subtle
                    })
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
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Verify & Sync Version Now"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Verify files and sync the latest version (including selected optional packs) right after import."),
                            ),
                    )
                    .child(focusable_toggle(
                        "download_verify_on_import_toggle",
                        &self.verify_on_import_toggle_focus,
                        self.verify_on_import_toggle.clone(),
                        window,
                        cx,
                    )),
            );

            let show_override = self.import_state.show_executable_override();
            let toggle_override_entity = cx.entity().clone();
            let override_label = if show_override {
                "Hide Executable Override"
            } else {
                "Override Executable (.exe)"
            };
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Main executable is auto-detected from the game folder."),
                    )
                    .child(
                        div()
                            .rounded(t.radius.md)
                            .border_1()
                            .border_color(if is_gp_focused(DownloadFocusTarget::ExeOverrideToggle) {
                                t.colors.border_focus
                            } else {
                                t.colors.transparent
                            })
                            .child(
                                Button::secondary(override_label)
                                    .id("download_toggle_exe_override_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Ghost)
                                    .on_click(move |_ev, _window, cx| {
                                        toggle_override_entity.update(cx, |this, cx| {
                                            this.toggle_executable_override(cx);
                                        });
                                    }),
                            ),
                    ),
            );

            if show_override {
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_secondary)
                                .child("Executable Override (.exe, optional)"),
                        )
                        .child(
                            div()
                                .rounded(t.radius.md)
                                .border_1()
                                .border_color(
                                    if is_gp_focused(DownloadFocusTarget::ExePathText)
                                        || is_gp_focused(DownloadFocusTarget::ExePathBrowse)
                                    {
                                        t.colors.border_focus
                                    } else {
                                        t.colors.transparent
                                    },
                                )
                                .child(self.executable_path_input.clone()),
                        ),
                );
            }

            if let Some(err_msg) = self.import_state.error_message() {
                body = body.child(
                    div()
                        .p(t.scale.space_sm())
                        .bg(t.colors.danger_soft)
                        .border_1()
                        .border_color(t.colors.danger)
                        .rounded(t.radius.md)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.danger)
                        .child(err_msg.to_string()),
                );
            }
        }

        // 5. Preflight status & Optional Packs (Audio / Quality)
        let is_catalog_game = !self.game_id.is_empty()
            && self
                .library
                .read(cx)
                .catalog
                .iter()
                .any(|entry| entry.id == self.game_id);

        if self.is_loading_preflight {
            if !existing_install {
                body = body.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child("Fetching game manifest & sizing..."),
                );
            } else if is_catalog_game {
                body = body.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child("Loading optional packs..."),
                );
            }
        } else if let Some(err) = &self.preflight_error {
            let entity_retry = cx.entity().clone();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex_1()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.warning)
                            .child(format!("Preflight check unavailable: {err}")),
                    )
                    .child(
                        div()
                            .rounded(t.radius.md)
                            .border_1()
                            .border_color(if is_gp_focused(DownloadFocusTarget::PreflightRetry) {
                                t.colors.border_focus
                            } else {
                                t.colors.transparent
                            })
                            .child(
                                Button::secondary("Retry")
                                    .id("dl_preflight_retry")
                                    .size(ButtonSize::Sm)
                                    .on_click(move |_, _, cx| {
                                        entity_retry.update(cx, |this, cx| {
                                            this.fetch_preflight(cx);
                                        });
                                    }),
                            ),
                    ),
            );
        } else if let Some(pf) = &self.preflight {
            if !existing_install && !pf.supports_direct_download {
                body = body.child(
                    div()
                        .p(t.scale.space_sm())
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.warning)
                        .rounded(t.radius.md)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.warning)
                        .child("Direct download is not supported for this game yet. Please enable 'Import Existing Installation' above."),
                );
            }

            if !pf.optional_packages.is_empty() {
                let mut packs_box = div()
                    .p(t.scale.space_sm())
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.md)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_secondary)
                            .child("Optional Packs (Audio / Quality)"),
                    );

                if existing_install {
                    packs_box = packs_box.child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Selected packs will be synced when verifying or updating this installation."),
                    );
                }

                for (idx, pkg) in pf.optional_packages.iter().enumerate() {
                    let pkg_id = pkg.id.clone();
                    let is_selected = self.selected_optional_packages.contains(&pkg_id);
                    packs_box = packs_box.child(
                        div()
                            .id(("optional_audio_pack", idx))
                            .px(t.scale.space_sm())
                            .py(t.scale.space_xs())
                            .rounded(t.radius.sm)
                            .bg(if is_selected {
                                t.colors.bg_surface_elevated
                            } else {
                                t.colors.transparent
                            })
                            .border_1()
                            .border_color(if is_gp_focused(DownloadFocusTarget::OptionalPack(idx)) {
                                t.colors.border_focus
                            } else if is_selected {
                                t.colors.accent_primary
                            } else {
                                t.colors.border_subtle
                            })
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.toggle_optional_package(&pkg_id, cx);
                                }),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_primary)
                                    .child(format!(
                                        "{} {}",
                                        if is_selected { "[x]" } else { "[ ]" },
                                        pkg.label
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(format_bytes(pkg.download_size_bytes)),
                            ),
                    );
                }

                body = body.child(packs_box);
            }
        }

        // 6. Skip Hash Verification and Disk space estimate (Fresh Install mode only)
        if !existing_install {

            let flags_row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_sm())
                        .child(focusable_toggle(
                            "download_skip_hash_toggle",
                            &self.skip_hash_toggle_focus,
                            self.skip_hash_toggle.clone(),
                            window,
                            cx,
                        ))
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child("Skip Hash Verification"),
                        ),
                );

            body = body.child(flags_row);

            let req_bytes = self.effective_required_bytes();
            let dl_bytes = self.effective_download_bytes();
            let free_bytes = self.disk_estimate.free_bytes;
            let used_bytes = self.disk_estimate.used_bytes;
            let insufficient_space = req_bytes > free_bytes;
            let deficit_bytes = req_bytes.saturating_sub(free_bytes);

            let req_label = if dl_bytes > 0 {
                format!(
                    "Required: {} (Download: {})",
                    format_bytes(req_bytes),
                    format_bytes(dl_bytes)
                )
            } else {
                format!("Required: {}", format_bytes(req_bytes))
            };

            let bar_element = if insufficient_space {
                div()
                    .w_full()
                    .h(t.scale.disk_bar_height())
                    .bg(t.colors.danger)
                    .rounded(t.radius.xs)
                    .overflow_hidden()
            } else {
                let total_disk = if used_bytes > 0 {
                    used_bytes.saturating_add(free_bytes).max(req_bytes).max(1)
                } else {
                    req_bytes.saturating_add(free_bytes).max(1)
                };
                let used_ratio = (used_bytes as f64 / total_disk as f64).clamp(0.0, 1.0) as f32;
                let game_ratio = ((req_bytes as f64 / total_disk as f64) as f32)
                    .clamp(0.02, (1.0 - used_ratio).max(0.02));

                div()
                    .w_full()
                    .h(t.scale.disk_bar_height())
                    .bg(t.colors.bg_surface_elevated)
                    .rounded(t.radius.xs)
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .when(used_bytes > 0, |el| {
                        el.child(
                            div()
                                .h_full()
                                .w(relative(used_ratio))
                                .bg(t.colors.info),
                        )
                    })
                    .child(
                        div()
                            .h_full()
                            .w(relative(game_ratio))
                            .bg(t.colors.success),
                    )
            };

            let mut disk_section = div()
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(if insufficient_space {
                    t.colors.danger
                } else {
                    t.colors.border_subtle
                })
                .rounded(t.radius.md)
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .when(insufficient_space, |el| {
                                    el.child(
                                        div()
                                            .px(t.scale.space_xxs())
                                            .rounded(t.radius.xs)
                                            .bg(t.colors.danger)
                                            .text_size(t.typography.xs())
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.colors.text_on_accent)
                                            .child("!"),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(if insufficient_space {
                                            t.colors.danger
                                        } else {
                                            t.colors.text_secondary
                                        })
                                        .child(req_label),
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(if insufficient_space {
                                    t.colors.danger
                                } else {
                                    t.colors.text_muted
                                })
                                .child(format!("Available: {}", format_bytes(free_bytes))),
                        ),
                )
                .child(bar_element);

            if insufficient_space {
                disk_section = disk_section.child(
                    div()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.danger)
                        .child(format!(
                            "! Insufficient disk space: need {} more to install.",
                            format_bytes(deficit_bytes)
                        )),
                );
            } else {
                let remaining_free = free_bytes.saturating_sub(req_bytes);
                disk_section = disk_section.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .when(used_bytes > 0, |el| {
                                    el.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(t.scale.space_xxs())
                                            .child(
                                                div()
                                                    .size(t.scale.space_xs())
                                                    .rounded(t.radius.xs)
                                                    .bg(t.colors.info),
                                            )
                                            .child(
                                                div()
                                                    .text_size(t.typography.xs())
                                                    .text_color(t.colors.text_muted)
                                                    .child(format!("Used: {}", format_bytes(used_bytes))),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(t.scale.space_xxs())
                                        .child(
                                            div()
                                                .size(t.scale.space_xs())
                                                .rounded(t.radius.xs)
                                                .bg(t.colors.success),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .text_color(t.colors.text_muted)
                                                .child(format!("Game: {}", format_bytes(req_bytes))),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(format!("After install: {} free", format_bytes(remaining_free))),
                        ),
                );
            }

            body = body.child(disk_section);
        }

        // Footer buttons
        let submit_label = if is_submitting {
            "Processing..."
        } else if existing_install {
            "Import Game"
        } else {
            "Start Download"
        };

        let entity_cancel = cx.entity().clone();
        let cancel_btn = focusable_button(
            "download_game_cancel_btn",
            &self.cancel_button_focus,
            Button::secondary("Cancel")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost),
            window,
            cx,
            move |_window, cx| {
                entity_cancel.update(cx, |this, cx| {
                    this.close(cx);
                });
            },
        );

        let direct_unsupported = !existing_install
            && self
                .preflight
                .as_ref()
                .is_some_and(|p| !p.supports_direct_download);
        let insufficient_space =
            !existing_install && self.effective_required_bytes() > self.disk_estimate.free_bytes;

        let entity = cx.entity().clone();
        let submit_btn = focusable_button(
            "download_game_submit_btn",
            &self.submit_button_focus,
            Button::primary(submit_label)
                .size(ButtonSize::Sm)
                .disabled(is_submitting || direct_unsupported || insufficient_space)
                .tone(if existing_install {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Blue
                }),
            window,
            cx,
            move |_window, cx| {
                if direct_unsupported || insufficient_space {
                    return;
                }
                entity.update(cx, |this, cx| {
                    this.submit(cx);
                });
            },
        );

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_sm())
            .w_full()
            .child(
                div()
                    .rounded(t.radius.md)
                    .border_1()
                    .border_color(if is_gp_focused(DownloadFocusTarget::Cancel) {
                        t.colors.border_focus
                    } else {
                        t.colors.transparent
                    })
                    .child(cancel_btn),
            )
            .child(
                div()
                    .rounded(t.radius.md)
                    .border_1()
                    .border_color(if is_gp_focused(DownloadFocusTarget::Submit) {
                        t.colors.border_focus
                    } else {
                        t.colors.transparent
                    })
                    .child(submit_btn),
            );

        let title = if self.game_id.is_empty() {
            "Install Game".to_string()
        } else {
            let catalog_entry = self
                .library
                .read(cx)
                .catalog
                .iter()
                .find(|entry| entry.id == self.game_id);
            let game_title = catalog_entry
                .map(|entry| entry.title.as_str())
                .filter(|title| !title.is_empty())
                .unwrap_or(&self.game_id);
            let version = self
                .preflight
                .as_ref()
                .map(|info| info.latest_version.as_str())
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    catalog_entry
                        .map(|entry| entry.latest_version.as_str())
                        .filter(|v| !v.is_empty())
                });
            match version {
                Some(v) => format!("Install {game_title} - {v}"),
                None => format!("Install {game_title}"),
            }
        };

        let entity_for_close = cx.entity().clone();
        let entity_for_backdrop = cx.entity().clone();

        let scrollable_body = div()
            .id("download_modal_body_scroll")
            .overflow_y_scroll()
            .track_scroll(&self.body_scroll)
            .max_h(t.scale.island_history_max_height())
            .w_full()
            .child(body);

        let frame = PopupFrame::new(title, scrollable_body)
            .footer(footer)
            .max_width(t.scale.modal_max_width())
            .on_close(move |_window, cx| {
                entity_for_close.update(cx, |this, cx| {
                    this.close(cx);
                });
            });

        div()
            .id("download_game_modal_root")
            .absolute()
            .inset_0()
            .size_full()
            .track_focus(&self.focus_handle)
            .key_context("download_game_modal")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "tab" {
                    this.cycle_focus(event.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "enter" {
                    let cancel_focused = this.cancel_button_focus.is_focused(window);
                    let input_focused = this
                        .install_dir_input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                        || this
                            .prefix_dir_input
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                    let existing = this.existing_install_toggle.read(cx).checked;
                    let direct_unsupported = !existing
                        && this
                            .preflight
                            .as_ref()
                            .is_some_and(|p| !p.supports_direct_download);
                    let insufficient_space =
                        !existing && this.effective_required_bytes() > this.disk_estimate.free_bytes;
                    if input_focused
                        && !cancel_focused
                        && !this.is_submitting
                        && !direct_unsupported
                        && !insufficient_space
                    {
                        this.submit(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(
                ModalBackdrop::new(frame).on_close(move |_window, cx| {
                    entity_for_backdrop.update(cx, |this, cx| {
                        this.close(cx);
                    });
                }),
            )
    }
}
