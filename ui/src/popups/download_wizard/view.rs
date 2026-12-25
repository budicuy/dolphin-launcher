use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder, relative,
};
use dolphin_components::action_card::ActionCard;
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::card::SurfaceRadius;
use dolphin_components::focus::{
    FocusDirection, FocusGroup, FocusScope, ScopeLayer, SpilloverPolicy,
};
use dolphin_components::modal::{ModalBackdrop, PopupFrame};
use dolphin_components::tokens::ThemeExt;
use dolphin_components::{ComponentSfxEvent, LocaleExt};

use dolphin_app_state::format_bytes;

use super::{DOWNLOAD_WIZARD_SCOPE_ID, DownloadGameModal};

impl Render for DownloadGameModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let existing_install = self.existing_install_toggle.read(cx).checked;
        let is_submitting = self.is_submitting;

        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .w_full();

        // 1. Import Existing toggle card (passive container; focus lands directly on toggle)
        let existing_card = div()
            .p(t.scale.space_md())
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.md)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_size(t.typography.body())
                            .text_color(t.colors.text_primary)
                            .child(cx.tr("download_wizard.import_existing_title")),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("download_wizard.import_existing_desc")),
                    ),
            )
            .child(div().flex_shrink_0().child(self.existing_install_toggle.clone()));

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
                        cx.tr("download_wizard.existing_dir_label")
                    } else {
                        cx.tr("download_wizard.target_dir_label")
                    }),
            )
            .child(self.install_dir_input.clone());

        body = body.child(install_path_row);

        // 3. Verify Toggle (when existing_install is true)
        if existing_install {
            body = body.child(
                div()
                    .p(t.scale.space_sm())
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.md)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("download_wizard.verify_on_import_title")),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(cx.tr("download_wizard.verify_on_import_desc")),
                            ),
                    )
                    .child(div().flex_shrink_0().child(self.verify_on_import_toggle.clone())),
            );

            let show_override = self.import_state.show_executable_override();
            let toggle_override_entity = cx.entity().clone();
            let override_label = if show_override {
                cx.tr("download_wizard.exe_override_hide")
            } else {
                cx.tr("download_wizard.exe_override_show")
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
                            .child(cx.tr("download_wizard.exe_override_auto_hint")),
                    )
                    .child(
                        Button::secondary(override_label)
                            .id("download_toggle_exe_override_btn")
                            .focus_id("dl_exe_override_btn")
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Ghost)
                            .on_activate(move |_window, cx| {
                                toggle_override_entity.update(cx, |this, cx| {
                                    this.toggle_executable_override_silent(cx);
                                });
                            }),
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
                                .child(cx.tr("download_wizard.exe_override_label")),
                        )
                        .child(self.executable_path_input.clone()),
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

        // 4b. Prefix & Shader Location (optional custom combined directory)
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
                        .child(cx.tr("prefix_location.label")),
                )
                .child(self.prefix_dir_input.clone())
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(cx.tr("prefix_location.helper")),
                ),
        );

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
                        .child(cx.tr("download_wizard.fetching_manifest")),
                );
            } else if is_catalog_game {
                body = body.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(cx.tr("download_wizard.loading_packs")),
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
                            .child(cx.tf("download_wizard.preflight_unavailable", &[("err", err)])),
                    )
                    .child(
                        Button::secondary(cx.tr("common.retry"))
                            .id("dl_preflight_retry")
                            .focus_id("dl_preflight_retry_btn")
                            .size(ButtonSize::Sm)
                            .on_activate(move |_, cx| {
                                entity_retry.update(cx, |this, cx| {
                                    this.fetch_preflight(cx);
                                });
                            }),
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
                        .child(cx.tr("download_wizard.direct_unsupported")),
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
                            .child(cx.tr("download_wizard.optional_packs_title")),
                    );

                if existing_install {
                    packs_box = packs_box.child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("download_wizard.optional_packs_desc")),
                    );
                }

                for (idx, pkg) in pf.optional_packages.iter().enumerate() {
                    let pkg_id = pkg.id.clone();
                    let is_selected = self.selected_optional_packages.contains(&pkg_id);
                    let weak_self = cx.entity().downgrade();
                    packs_box = packs_box.child(
                        ActionCard::new(format!("dl_pack_{idx}"))
                            .selected(is_selected)
                            .radius(SurfaceRadius::Sm)
                            .full_width(true)
                            .sfx(Some(ComponentSfxEvent::Confirm))
                            .on_activate(move |_, cx| {
                                let _ = weak_self.update(cx, |this, cx| {
                                    this.toggle_optional_package_silent(&pkg_id, cx);
                                });
                            })
                            .child(
                                div()
                                    .id(("optional_audio_pack", idx))
                                    .w_full()
                                    .px(t.scale.space_sm())
                                    .py(t.scale.space_xs())
                                    .flex()
                                    .items_center()
                                    .justify_between()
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
                        .child(self.skip_hash_toggle.clone())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child(cx.tr("download_wizard.skip_hash")),
                        ),
                );

            body = body.child(flags_row);

            let req_bytes = self.effective_required_bytes();
            let dl_bytes = self.effective_download_bytes();
            let free_bytes = self.disk_estimate.free_bytes;
            let used_bytes = self.disk_estimate.used_bytes;
            let insufficient_space = req_bytes > free_bytes;
            let deficit_bytes = req_bytes.saturating_sub(free_bytes);

            let req_size_str = format_bytes(req_bytes);
            let dl_size_str = format_bytes(dl_bytes);
            let req_label = if dl_bytes > 0 {
                cx.tf(
                    "download_wizard.required_size_with_dl",
                    &[("req", &req_size_str), ("dl", &dl_size_str)],
                )
            } else {
                cx.tf("download_wizard.required_size", &[("size", &req_size_str)])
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
                                .child(cx.tf(
                                    "download_wizard.available_size",
                                    &[("size", &format_bytes(free_bytes))],
                                )),
                        ),
                )
                .child(bar_element);

            if insufficient_space {
                disk_section = disk_section.child(
                    div()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.danger)
                        .child(cx.tf(
                            "download_wizard.insufficient_space",
                            &[("need", &format_bytes(deficit_bytes))],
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
                                                    .child(cx.tf(
                                                        "download_wizard.used_size",
                                                        &[("size", &format_bytes(used_bytes))],
                                                    )),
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
                                                .child(cx.tf(
                                                    "download_wizard.game_size",
                                                    &[("size", &req_size_str)],
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(cx.tf(
                                    "download_wizard.after_install_free",
                                    &[("size", &format_bytes(remaining_free))],
                                )),
                        ),
                );
            }

            body = body.child(disk_section);
        }

        // Footer buttons
        let submit_label = if is_submitting {
            cx.tr("common.processing_ellipsis")
        } else if existing_install {
            cx.tr("download_wizard.import_game_btn")
        } else {
            cx.tr("download_wizard.start_download_btn")
        };

        let entity_cancel = cx.entity().clone();
        let cancel_btn = Button::secondary(cx.tr("common.cancel"))
            .id("download_game_cancel_btn")
            .focus_id("dl_cancel_btn")
            .size(ButtonSize::Sm)
            .tone(ButtonTone::Ghost)
            .sfx(Some(ComponentSfxEvent::Back))
            .on_activate(move |_window, cx| {
                entity_cancel.update(cx, |this, cx| {
                    this.close_silent(cx);
                });
            });

        let direct_unsupported = !existing_install
            && self
                .preflight
                .as_ref()
                .is_some_and(|p| !p.supports_direct_download);
        let insufficient_space =
            !existing_install && self.effective_required_bytes() > self.disk_estimate.free_bytes;

        let entity = cx.entity().clone();
        let submit_btn = Button::primary(submit_label)
            .id("download_game_submit_btn")
            .focus_id("dl_submit_btn")
            .size(ButtonSize::Sm)
            .disabled(is_submitting || direct_unsupported || insufficient_space)
            .tone(if existing_install {
                ButtonTone::Primary
            } else {
                ButtonTone::Blue
            })
            .sfx(Some(ComponentSfxEvent::Confirm))
            .on_activate(move |_window, cx| {
                if direct_unsupported || insufficient_space {
                    return;
                }
                entity.update(cx, |this, cx| {
                    this.submit_silent(cx);
                });
            });

        let footer_row = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_sm())
            .w_full()
            .child(cancel_btn)
            .child(submit_btn);
        let footer = FocusGroup::new("download_wizard.footer", footer_row).spillover(
            FocusDirection::Up,
            "download_wizard.body",
            SpilloverPolicy::LastFocusedOrNearest,
        );

        let (game_title, bg_path, icon_path, version_opt, dl_size_bytes) = if self.game_id.is_empty()
        {
            (
                cx.tr("download_wizard.install_game_title").to_string(),
                None,
                None,
                None,
                0u64,
            )
        } else {
            let lib = self.library.read(cx);
            let catalog_entry = lib.catalog.iter().find(|entry| entry.id == self.game_id);
            let title_str = catalog_entry
                .map(|entry| entry.title.as_str())
                .filter(|title| !title.is_empty())
                .unwrap_or(&self.game_id)
                .to_string();
            let bg = catalog_entry
                .and_then(|entry| entry.background_image_path.clone())
                .filter(|p| !p.trim().is_empty());
            let icon = catalog_entry
                .and_then(|entry| entry.icon_url.clone())
                .filter(|p| !p.trim().is_empty());
            let version = self
                .preflight
                .as_ref()
                .map(|info| info.latest_version.as_str())
                .filter(|v| !v.is_empty() && *v != "0.0.0")
                .or_else(|| {
                    catalog_entry
                        .map(|entry| entry.latest_version.as_str())
                        .filter(|v| !v.is_empty() && *v != "0.0.0")
                })
                .map(str::to_string);
            let dl_bytes = if self.effective_download_bytes() > 0 {
                self.effective_download_bytes()
            } else {
                catalog_entry.map(|e| e.download_size_bytes).unwrap_or(0)
            };
            (title_str, bg, icon, version, dl_bytes)
        };

        let mut header_meta: Vec<(String, bool)> = vec![(
            if existing_install {
                cx.tr("download_wizard.header_import_existing").to_string()
            } else {
                cx.tr("download_wizard.header_install").to_string()
            },
            false,
        )];
        if let Some(ver) = version_opt {
            header_meta.push((
                dolphin_home_stage::overlays::format_install_version_badge(&ver),
                true,
            ));
        }
        if !existing_install && dl_size_bytes > 0 {
            header_meta.push((dolphin_app_state::format_bytes(dl_size_bytes), true));
        }

        let hero_header = crate::popups::render_modal_hero_header(
            bg_path.as_deref(),
            icon_path.as_deref(),
            &game_title,
            &header_meta,
            &t,
        );

        let entity_for_close = cx.entity().clone();
        let entity_for_backdrop = cx.entity().clone();
        let entity_for_dismiss = cx.entity().clone();

        let body_group = FocusGroup::new("download_wizard.body", body)
            .scroll_handle(self.body_scroll.clone())
            .spillover(
                FocusDirection::Down,
                "download_wizard.footer",
                SpilloverPolicy::LastFocusedOrNearest,
            );

        let scrollable_body = div()
            .id("download_modal_body_scroll")
            .overflow_y_scroll()
            .track_scroll(&self.body_scroll)
            .max_h(t.scale.modal_scroll_max_height())
            .w_full()
            .child(body_group);

        let frame = PopupFrame::new(game_title, scrollable_body)
            .custom_header(hero_header)
            .footer(footer)
            .max_width(t.scale.modal_max_width())
            .on_close(move |_window, cx| {
                entity_for_close.update(cx, |this, cx| {
                    this.close(cx);
                });
            });

        let root = div()
            .id("download_game_modal_root")
            .absolute()
            .inset_0()
            .size_full()
            .track_focus(&self.focus_handle)
            .key_context("download_game_modal")
            .child(
                ModalBackdrop::new(frame).on_close(move |_window, cx| {
                    entity_for_backdrop.update(cx, |this, cx| {
                        this.close(cx);
                    });
                }),
            );

        FocusScope::new(DOWNLOAD_WIZARD_SCOPE_ID, ScopeLayer::Modal, root)
            .default_node("dl_existing_toggle")
            .on_dismiss(move |_window, cx| {
                entity_for_dismiss.update(cx, |this, cx| {
                    this.close_silent(cx);
                });
            })
    }
}
