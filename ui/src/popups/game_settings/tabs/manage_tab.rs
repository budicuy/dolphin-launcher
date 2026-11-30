use gpui::prelude::FluentBuilder;
use gpui::{Context, ParentElement, Styled, Window, div};
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::tokens::DesignTokens;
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
                                        .child("Optional Packs (Audio / Quality)"),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .child("Install, repair, or remove optional audio & quality packs."),
                                ),
                        );

                    if self.ctrl.is_loading_packs {
                        packs_card = packs_card.child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child("Loading optional packs..."),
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
                                    Button::secondary("Retry")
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
                                        Button::secondary("Repair")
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
                                        Button::secondary("Remove")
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
                                        Button::primary("Install")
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
                                                        "Installed"
                                                    } else {
                                                        "Not Installed"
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
                                            .child("File Integrity"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Verify and repair local game files."),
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
                                        Button::secondary("Repair Game Files Only")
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
                                        Button::secondary("Repair Game + Audio/Quality")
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
                                        .child("Install at least one audio or quality pack to enable full pack repair."),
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
                                            .child("Open Game Installation Directory"),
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
                                div().flex_shrink_0().child(self.gamepad_focus_ring(
                                    SettingsFocusTarget::OpenInstallDir,
                                    t,
                                    cx,
                                    focusable_button(
                                        "gs_open_install_dir_btn",
                                        &self.open_install_dir_focus,
                                        Button::secondary("Open Folder")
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
                                            .child("Game Prefix Data Location"),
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
                                            .child("Prefix location is managed globally in Settings"),
                                    ),
                            )
                            .child(
                                div().flex_shrink_0().child(self.gamepad_focus_ring(
                                    SettingsFocusTarget::OpenPrefixDir,
                                    t,
                                    cx,
                                    focusable_button(
                                        "gs_open_prefix_dir_btn",
                                        &self.open_prefix_dir_focus,
                                        Button::secondary("Open Folder")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Primary),
                                        window,
                                        cx,
                                        move |_window, cx| {
                                            let dir = prefix_dir.clone();
                                            entity_prefix_dir.update(cx, |this, cx| {
                                                this.open_directory(dir, cx);
                                            });
                                        },
                                    ),
                                )),
                            ),
                    )
    }
}
