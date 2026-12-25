use gpui::prelude::FluentBuilder;
use gpui::{Context, ParentElement, Styled, Window, div};
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::LocaleExt;
use dolphin_domain::VerifyScope;

use dolphin_app_state::format_bytes;
use crate::popups::game_settings::SettingsFocusTarget;
use crate::popups::{focusable_button, GameSettingsModal};

impl GameSettingsModal {
    pub(crate) fn render_manage_tab(
        &mut self,
        t: &DesignTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let install_id = self.ctrl.install_id.clone();
        let lib_read = self.library.read(cx);
                let is_local_game = lib_read
                    .details
                    .get(&install_id)
                    .map(|d| d.is_local_game)
                    .or_else(|| {
                        lib_read
                            .installs
                            .iter()
                            .find(|c| c.id == install_id)
                            .map(|c| c.is_local_game)
                    })
                    .unwrap_or(false);
                let prefix_dir = self.game_prefix_data_dir(cx).to_string_lossy().to_string();
                let install_dir = lib_read
                    .details
                    .get(&install_id)
                    .map(|d| d.install_path.clone())
                    .unwrap_or_else(|| format!("/home/games/{install_id}"));

                let entity_install_dir = cx.entity().clone();
                let entity_prefix_dir = cx.entity().clone();
                let entity_verify_only = cx.entity().clone();
                let entity_verify_packs = cx.entity().clone();
                let can_verify_packs = self.ctrl.can_verify_with_optional_packs();

                let optional_packs_card = if !is_local_game
                    && (self.ctrl.is_loading_packs
                        || !self.ctrl.available_optional_packages.is_empty()
                        || self.ctrl.packs_error.is_some())
                {
                    let mut packs_card = div()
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
                                        .child(cx.tr("game_settings.manage_optional_packs")),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .child(cx.tr("game_settings.manage_optional_packs_desc")),
                                ),
                        );

                    if self.ctrl.is_loading_packs {
                        packs_card = packs_card.child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(cx.tr("game_settings.manage_optional_packs_loading")),
                        );
                    } else if let Some(err) = &self.ctrl.packs_error {
                        let entity_retry = cx.entity().clone();
                        packs_card = packs_card.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.danger)
                                        .child(err.clone()),
                                )
                                .child(self.gamepad_focus_ring(
                                    SettingsFocusTarget::PreflightRetry,
                                    t,
                                    cx,
                                    Button::secondary(cx.tr("common.retry"))
                                        .id("gs_packs_retry")
                                        .size(ButtonSize::Sm)
                                        .on_click(move |_, _, cx| {
                                            entity_retry.update(cx, |this, cx| {
                                                this.retry_optional_packs(cx);
                                            });
                                        }),
                                )),
                        );
                    } else {
                        for (pack_idx, pkg) in self.ctrl.available_optional_packages.iter().enumerate() {
                            let pkg_id = pkg.id.clone();
                            let pkg_label = pkg.label.clone();
                            let is_installed = self
                                .ctrl
                                .installed_optional_packages
                                .iter()
                                .any(|p| p.eq_ignore_ascii_case(&pkg.id));
                            let entity_pack = cx.entity().clone();

                            let right_actions = if is_installed {
                                let pkg_id_repair = pkg_id.clone();
                                let pkg_id_remove = pkg_id.clone();
                                let pkg_label_remove = pkg_label.clone();
                                let entity_repair = entity_pack.clone();
                                let entity_remove = entity_pack;
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(self.gamepad_focus_ring(
                                        SettingsFocusTarget::PackRepair(pack_idx),
                                        t,
                                        cx,
                                        Button::secondary(cx.tr("common.repair"))
                                            .id(format!("gs_pack_repair_{}", pkg.id))
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Blue)
                                            .on_click(move |_, _, cx| {
                                                let id = pkg_id_repair.clone();
                                                entity_repair.update(cx, |this, cx| {
                                                    this.repair_optional_pack(&id, cx);
                                                });
                                            }),
                                    ))
                                    .child(self.gamepad_focus_ring(
                                        SettingsFocusTarget::PackRemove(pack_idx),
                                        t,
                                        cx,
                                        Button::secondary(cx.tr("common.remove"))
                                            .id(format!("gs_pack_remove_{}", pkg.id))
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Danger)
                                            .on_click(move |_, _, cx| {
                                                let id = pkg_id_remove.clone();
                                                let label = pkg_label_remove.clone();
                                                entity_remove.update(cx, |this, cx| {
                                                    this.request_remove_optional_pack(&id, &label, cx);
                                                });
                                            }),
                                    ))
                            } else {
                                let pkg_id_install = pkg_id.clone();
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(self.gamepad_focus_ring(
                                        SettingsFocusTarget::PackInstall(pack_idx),
                                        t,
                                        cx,
                                        Button::primary(cx.tr("common.install"))
                                            .id(format!("gs_pack_install_{}", pkg.id))
                                            .size(ButtonSize::Sm)
                                            .on_click(move |_, _, cx| {
                                                let id = pkg_id_install.clone();
                                                entity_pack.update(cx, |this, cx| {
                                                    this.install_optional_pack(&id, cx);
                                                });
                                            }),
                                    ))
                            };

                            packs_card = packs_card.child(
                                div()
                                    .px(t.scale.space_sm())
                                    .py(t.scale.space_xs())
                                    .rounded(t.radius.sm)
                                    .bg(t.colors.transparent)
                                    .border_1()
                                    .border_color(t.colors.border_subtle)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(t.scale.space_sm())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(t.scale.space_xs())
                                            .child(
                                                div()
                                                    .text_size(t.typography.sm())
                                                    .text_color(t.colors.text_primary)
                                                    .child(pkg.label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px(t.scale.space_xs())
                                                    .py(t.scale.space_xxs())
                                                    .rounded(t.radius.sm)
                                                    .bg(t.colors.bg_surface_elevated)
                                                    .text_size(t.typography.xs())
                                                    .text_color(if is_installed {
                                                        t.colors.success
                                                    } else {
                                                        t.colors.danger
                                                    })
                                                    .child(if is_installed {
                                                        cx.tr("common.installed")
                                                    } else {
                                                        cx.tr("common.not_installed")
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(t.typography.xs())
                                                    .text_color(t.colors.text_muted)
                                                    .child(format_bytes(pkg.download_size_bytes)),
                                            ),
                                    )
                                    .child(right_actions),
                            );
                        }
                    }

                    Some(packs_card)
                } else {
                    None
                };

                let file_integrity_card = if !is_local_game {
                    Some(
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
                                            .child(cx.tr("game_settings.manage_file_integrity")),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(cx.tr("game_settings.manage_file_integrity_desc")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(self.gamepad_focus_ring(
                                        SettingsFocusTarget::RepairCoreOnly,
                                        t,
                                        cx,
                                        Button::secondary(cx.tr("game_settings.manage_repair_core_only"))
                                            .id("gs_repair_game_only_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Blue)
                                            .on_click(move |_, _, cx| {
                                                entity_verify_only.update(cx, |this, cx| {
                                                    this.verify_files(VerifyScope::GameFilesOnly, cx);
                                                });
                                            }),
                                    ))
                                    .child(self.gamepad_focus_ring(
                                        SettingsFocusTarget::RepairAll,
                                        t,
                                        cx,
                                        Button::secondary(cx.tr("game_settings.manage_repair_all"))
                                            .id("gs_repair_game_and_packs_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Primary)
                                            .disabled(!can_verify_packs)
                                            .on_click(move |_, _, cx| {
                                                entity_verify_packs.update(cx, |this, cx| {
                                                    this.verify_files(
                                                        VerifyScope::GameAndOptionalPacks,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )),
                            )
                            .when(!can_verify_packs, |d| {
                                d.child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .child(cx.tr("game_settings.manage_repair_need_pack_hint")),
                                )
                            }),
                    )
                } else {
                    None
                };

                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .when_some(file_integrity_card, |d, card| d.child(card))
                    .when_some(optional_packs_card, |d, card| d.child(card))
                    .child(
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
                                            .child(cx.tr("game_settings.manage_exe_title")),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(cx.tr("game_settings.manage_exe_desc")),
                                    ),
                            )
                            .child({
                                let text_focused = self.is_gamepad_target_focused(
                                    SettingsFocusTarget::ExecutableText,
                                    cx,
                                );
                                let browse_focused = self.is_gamepad_target_focused(
                                    SettingsFocusTarget::ExecutableBrowse,
                                    cx,
                                );
                                if self.executable_path_input.read(cx).focus_rings()
                                    != (text_focused, browse_focused)
                                {
                                    self.executable_path_input
                                        .read(cx)
                                        .set_focus_rings(text_focused, browse_focused);
                                    let path_input = self.executable_path_input.clone();
                                    cx.defer(move |cx| {
                                        path_input.update(cx, |_, cx| cx.notify());
                                    });
                                }
                                self.executable_path_input.clone()
                            }),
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
                            .gap(t.scale.space_md())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .gap(t.scale.space_xxs())
                                    .child(
                                        div()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_size(t.typography.body())
                                            .text_color(t.colors.text_primary)
                                            .child(cx.tr("game_settings.manage_open_install_dir")),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(install_dir.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .flex_shrink_0()
                                    .child(self.gamepad_focus_ring(
                                        SettingsFocusTarget::ChangeInstallDir,
                                        t,
                                        cx,
                                        Button::secondary(cx.tr("settings.storage_change"))
                                            .id("gs_change_install_dir_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Secondary)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.browse_install_dir(cx);
                                                this.restore_modal_focus(window, cx);
                                            })),
                                    ))
                                    .child(self.gamepad_focus_ring(
                                        SettingsFocusTarget::OpenInstallDir,
                                        t,
                                        cx,
                                        focusable_button(
                                            "gs_open_install_dir_btn",
                                            &self.open_install_dir_focus,
                                            Button::secondary(cx.tr("common.open_folder"))
                                                .size(ButtonSize::Sm)
                                                .tone(ButtonTone::Primary),
                                            window,
                                            cx,
                                            move |_window, cx| {
                                                let dir = install_dir.clone();
                                                entity_install_dir.update(cx, |this, cx| {
                                                    this.open_directory(dir, cx);
                                                });
                                            },
                                        ),
                                    )),
                            ),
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
                            .gap(t.scale.space_md())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .gap(t.scale.space_xxs())
                                    .child(
                                        div()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_size(t.typography.body())
                                            .text_color(t.colors.text_primary)
                                            .child(cx.tr("game_settings.manage_open_prefix_dir")),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(prefix_dir.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(cx.tr("game_settings.manage_prefix_global_hint")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .flex_shrink_0()
                                    .child(self.gamepad_focus_ring(
                                        SettingsFocusTarget::ChangePrefixDir,
                                        t,
                                        cx,
                                        Button::secondary(cx.tr("settings.storage_change"))
                                            .id("gs_catalog_prefix_browse_btn")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Secondary)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.browse_catalog_prefix_dir(cx);
                                                this.restore_modal_focus(window, cx);
                                            })),
                                    ))
                                    .child(self.gamepad_focus_ring(
                                        SettingsFocusTarget::OpenPrefixDir,
                                        t,
                                        cx,
                                        focusable_button(
                                            "gs_open_prefix_dir_btn",
                                            &self.open_prefix_dir_focus,
                                            Button::secondary(cx.tr("common.open_folder"))
                                                .size(ButtonSize::Sm)
                                                .tone(ButtonTone::Primary),
                                            window,
                                            cx,
                                            move |_window, cx| {
                                                let dir = prefix_dir.clone();
                                                entity_prefix_dir.update(cx, |this, cx| {
                                                    if !std::path::Path::new(&dir).exists() {
                                                        this.session.update(cx, |sess, cx| {
                                                            sess.push_toast(
                                                                cx.tr("game_settings.prefix_not_created_yet"),
                                                                false,
                                                            );
                                                            cx.notify();
                                                        });
                                                    } else {
                                                        this.open_directory(dir, cx);
                                                    }
                                                });
                                            },
                                        ),
                                    )),
                            ),
                    )
    }
}
