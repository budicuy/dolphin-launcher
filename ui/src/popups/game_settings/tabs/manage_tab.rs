use gpui::prelude::FluentBuilder;
use gpui::{Context, InteractiveElement, MouseButton, ParentElement, Styled, Window, div};
use hyperx_domain::AuthkeyMode;
use hyperx_components::button::{Button, ButtonSize, ButtonTone};
use hyperx_components::tokens::DesignTokens;

use hyperx_app_state::format_bytes;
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
                let prefix_dir = self.shared_prefix_dir(cx).to_string_lossy().to_string();
                let install_dir = lib_read
                    .details
                    .get(&install_id)
                    .map(|d| d.install_path.clone())
                    .unwrap_or_else(|| format!("/home/games/{install_id}"));

                let entity_install_dir = cx.entity().clone();
                let entity_prefix_dir = cx.entity().clone();
                let entity_check_updates = cx.entity().clone();
                let entity_verify_files = cx.entity().clone();
                let entity_apply_packs = cx.entity().clone();
                let entity_copy_url = cx.entity().clone();
                let entity_copy_raw = cx.entity().clone();
                let entity_copy_clip = cx.entity().clone();

                let optional_packs_card = if self.ctrl.is_loading_packs
                    || !self.ctrl.available_optional_packages.is_empty()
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
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_size(t.typography.body())
                                                .text_color(t.colors.text_primary)
                                                .child("Optional Packs (Audio / Quality)"),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .text_color(t.colors.text_muted)
                                                .child("Install, remove, or switch optional audio & quality packs."),
                                        ),
                                )
                                .child(
                                    Button::primary("Apply & Sync Packs")
                                        .size(ButtonSize::Sm)
                                        .on_click(move |_, _, cx| {
                                            entity_apply_packs.update(cx, |this, cx| {
                                                this.apply_optional_packages(cx);
                                            });
                                        }),
                                ),
                        );

                    if self.ctrl.is_loading_packs {
                        packs_card = packs_card.child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child("Loading optional packs..."),
                        );
                    } else {
                        for pkg in &self.ctrl.available_optional_packages {
                            let pkg_id = pkg.id.clone();
                            let is_selected = self.ctrl.selected_optional_packages.contains(&pkg.id);
                            let is_installed = self.ctrl.installed_optional_packages.contains(&pkg.id);
                            packs_card = packs_card.child(
                                div()
                                    .px(t.scale.space_sm())
                                    .py(t.scale.space_xs())
                                    .rounded(t.radius.sm)
                                    .bg(if is_selected {
                                        t.colors.bg_surface_elevated
                                    } else {
                                        t.colors.transparent
                                    })
                                    .border_1()
                                    .border_color(if is_selected {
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
                                            .flex()
                                            .items_center()
                                            .gap(t.scale.space_xs())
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
                                            .when(is_installed, |d| {
                                                d.child(
                                                    div()
                                                        .px(t.scale.space_xs())
                                                        .py(t.scale.space_xxs())
                                                        .rounded(t.radius.sm)
                                                        .bg(t.colors.bg_surface_elevated)
                                                        .text_size(t.typography.xs())
                                                        .text_color(t.colors.success)
                                                        .child("Installed"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(format_bytes(pkg.download_size_bytes)),
                                    ),
                            );
                        }
                    }

                    Some(packs_card)
                } else {
                    None
                };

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
                                            .child("Updates & Integrity"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Check latest version/media or verify & repair game files."),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        Button::secondary("Check Updates")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Primary)
                                            .on_click(move |_, _, cx| {
                                                entity_check_updates.update(cx, |this, cx| {
                                                    this.check_updates(cx);
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::secondary("Verify / Repair Files")
                                            .size(ButtonSize::Sm)
                                            .tone(ButtonTone::Blue)
                                            .on_click(move |_, _, cx| {
                                                entity_verify_files.update(cx, |this, cx| {
                                                    this.verify_files(cx);
                                                });
                                            }),
                                    ),
                            ),
                    )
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
                                            .child("Open Game Installation Directory"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(install_dir.clone()),
                                    ),
                            )
                            .child(focusable_button(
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
                                    .flex()
                                    .flex_col()
                                    .gap(t.scale.space_xxs())
                                    .child(
                                        div()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_size(t.typography.body())
                                            .text_color(t.colors.text_primary)
                                            .child("Open Wine Prefix Directory"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(prefix_dir.clone()),
                                    ),
                            )
                            .child(focusable_button(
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
                            .flex_col()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Export Game Wish / Gacha Authkey"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Export game authkey for wish counter tools like Paimon.moe or Star Rail Station."),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_sm())
                                    .child(focusable_button(
                                        "gs_copy_authkey_url_btn",
                                        &self.copy_url_focus,
                                        Button::secondary("Copy URL").size(ButtonSize::Sm),
                                        window,
                                        cx,
                                        move |_window, cx| {
                                            entity_copy_url.update(cx, |this, cx| {
                                                this.copy_authkey(AuthkeyMode::Url, cx);
                                            });
                                        },
                                    ))
                                    .child(focusable_button(
                                        "gs_copy_authkey_raw_btn",
                                        &self.copy_raw_focus,
                                        Button::secondary("Copy Raw Key").size(ButtonSize::Sm),
                                        window,
                                        cx,
                                        move |_window, cx| {
                                            entity_copy_raw.update(cx, |this, cx| {
                                                this.copy_authkey(AuthkeyMode::Raw, cx);
                                            });
                                        },
                                    ))
                                    .child(focusable_button(
                                        "gs_copy_authkey_clip_btn",
                                        &self.copy_clipboard_focus,
                                        Button::secondary("Direct Clipboard").size(ButtonSize::Sm),
                                        window,
                                        cx,
                                        move |_window, cx| {
                                            entity_copy_clip.update(cx, |this, cx| {
                                                this.copy_authkey(AuthkeyMode::Clipboard, cx);
                                            });
                                        },
                                    )),
                            ),
                    )
    }
}
