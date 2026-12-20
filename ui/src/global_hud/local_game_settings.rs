//! Isolated `Setup Local Game` settings category view (`SettingsCategory::LocalGame`).
//!
//! Kept in a dedicated module so `settings_panel.rs` remains compact.

use std::sync::Arc;

use dolphin_app_state::format_bytes_compact;
use dolphin_components::{
    Button, ButtonSize, ButtonTone, DesignTokens, LocaleExt,
};
use dolphin_domain::{
    LocalRuntimeOpState, LocalRuntimeOverview, LocalRuntimeSettings, ProtonVariant,
    SteamRtVariant,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, Pixels, Styled, div, relative, svg,
};

use super::settings_panel::{SettingsCategory, SettingsFocusZone, SettingsPanel, SettingsRow};

fn proton_tab_label(variant: ProtonVariant, cx: &App) -> &'static str {
    match variant {
        ProtonVariant::Ge => cx.tr("local_runtime.proton_tab_ge"),
        ProtonVariant::CachyOs => cx.tr("local_runtime.proton_tab_cachyos"),
        ProtonVariant::Dw => cx.tr("local_runtime.proton_tab_dw"),
        ProtonVariant::Wineland => cx.tr("local_runtime.proton_tab_wineland"),
    }
}

fn is_op_active(op: &LocalRuntimeOpState) -> bool {
    !matches!(op, LocalRuntimeOpState::Idle | LocalRuntimeOpState::Failed { .. })
}

fn checklist_row(label: &'static str, ok: bool, t: &DesignTokens) -> AnyElement {
    let color = if ok {
        t.colors.accent_primary
    } else {
        t.colors.danger
    };
    let icon = if ok {
        "icons/check.svg"
    } else {
        "icons/x.svg"
    };
    div()
        .flex()
        .items_center()
        .gap(t.scale.space_xs())
        .child(svg().path(icon).size(t.scale.icon_sm()).text_color(color))
        .child(
            div()
                .text_size(t.typography.xs())
                .text_color(if ok {
                    t.colors.text_primary
                } else {
                    t.colors.text_secondary
                })
                .child(label),
        )
        .into_any_element()
}

fn section_heading(label: &'static str, t: &DesignTokens) -> AnyElement {
    div()
        .pt(t.scale.space_xs())
        .text_size(t.typography.sm())
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(t.colors.text_primary)
        .child(label)
        .into_any_element()
}

impl SettingsPanel {
    /// Switches directly to the `Setup Local Game` category, focuses its content zone,
    /// and fetches the latest local runtime overview from the backend.
    pub fn focus_local_game(&mut self, cx: &mut Context<Self>) {
        self.active_category = SettingsCategory::LocalGame;
        self.active_zone = SettingsFocusZone::Content;
        self.focused_row = self.focus_rows(cx).into_iter().next();
        self.inline_prompt_choice = 0;
        self.text_edit.reset();
        self.state.clear_all_delete_prompts();
        self.pending_scroll_to_focus = true;
        self.refresh_local_runtime_overview_async(cx);
        cx.notify();
    }

    pub(super) fn refresh_local_runtime_overview_async(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.get_local_runtime_overview().await });
        cx.spawn(async move |_weak, cx| {
            if let Ok(overview) = task.await {
                session.update(cx, |s, cx| {
                    s.set_local_runtime(overview);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn apply_local_runtime_overview_result(
        &self,
        res: Result<(), dolphin_domain::BackendError>,
        cx: &mut Context<Self>,
    ) {
        if let Err(err) = res {
            let msg = err.to_string();
            self.session.update(cx, |s, cx| {
                s.push_toast(msg, true);
                cx.notify();
            });
        }
        self.refresh_local_runtime_overview_async(cx);
    }

    fn spawn_local_runtime_action<F>(&self, fut: F, cx: &mut Context<Self>)
    where
        F: std::future::Future<Output = Result<LocalRuntimeOverview, dolphin_domain::BackendError>>
            + Send
            + 'static,
    {
        let session = self.session.clone();
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |_weak, cx| match task.await {
            Ok(overview) => {
                session.update(cx, |s, cx| {
                    s.set_local_runtime(overview);
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |s, cx| {
                    s.push_toast(err.to_string(), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn spawn_local_runtime_unit_action<F>(&self, fut: F, cx: &mut Context<Self>)
    where
        F: std::future::Future<Output = Result<(), dolphin_domain::BackendError>> + Send + 'static,
    {
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |this, cx| {
                this.apply_local_runtime_overview_result(res, cx);
            });
        })
        .detach();
    }

    fn update_local_runtime_settings(
        &self,
        next: LocalRuntimeSettings,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let next_for_backend = next.clone();
        session.update(cx, |s, cx| {
            s.local_runtime.settings = next;
            cx.notify();
        });
        let task = cx
            .background_executor()
            .spawn(async move { backend.update_local_runtime_settings(next_for_backend).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |this, cx| {
                if let Err(err) = res {
                    this.session.update(cx, |s, cx| {
                        s.push_toast(err.to_string(), true);
                        cx.notify();
                    });
                    this.refresh_local_runtime_overview_async(cx);
                }
            });
        })
        .detach();
    }

    fn cycle_default_proton(&self, cx: &mut Context<Self>) {
        let overview = self.session.read(cx).local_runtime.clone();
        let mut options: Vec<Option<String>> = vec![None];
        for p in &overview.status.installed_protons {
            options.push(Some(p.folder_name.clone()));
        }
        let idx = options
            .iter()
            .position(|opt| opt == &overview.settings.default_proton_name)
            .unwrap_or(0);
        let next_name = options[(idx + 1) % options.len()].clone();
        let mut next = overview.settings;
        next.default_proton_name = next_name;
        self.update_local_runtime_settings(next, cx);
    }

    fn cycle_default_steamrt(&self, cx: &mut Context<Self>) {
        let mut next = self.session.read(cx).local_runtime.settings.clone();
        next.default_steamrt = match next.default_steamrt {
            SteamRtVariant::SteamRt4 => SteamRtVariant::SteamRt3,
            SteamRtVariant::SteamRt3 => SteamRtVariant::SteamRt4,
        };
        self.update_local_runtime_settings(next, cx);
    }

    pub(super) fn local_game_focus_rows(&self, cx: &App) -> Vec<SettingsRow> {
        let overview = &self.session.read(cx).local_runtime;
        let op_active = is_op_active(&overview.op_state);
        let mut rows = vec![SettingsRow::LocalGameOpenFolder];
        if op_active {
            rows.push(SettingsRow::LocalGameCancelOp);
        }
        rows.push(SettingsRow::LocalGameUmuAction);
        for variant in SteamRtVariant::ALL {
            if overview.status.has_python3 && overview.status.umu_installed {
                rows.push(SettingsRow::LocalGameSteamRtAction(variant));
                let installed = match variant {
                    SteamRtVariant::SteamRt4 => overview.status.steamrt4_installed,
                    SteamRtVariant::SteamRt3 => overview.status.steamrt3_installed,
                };
                if installed {
                    rows.push(SettingsRow::LocalGameSteamRtRemove(variant));
                }
            }
        }
        rows.push(SettingsRow::LocalGameDefaultProtonCycle);
        rows.push(SettingsRow::LocalGameDefaultSteamRtCycle);
        for variant in ProtonVariant::ALL {
            rows.push(SettingsRow::LocalGameProtonTab(variant));
        }
        rows.push(SettingsRow::LocalGameRefreshReleases);
        for p in &overview.status.installed_protons {
            if p.variant == Some(self.local_game_proton_tab) || p.variant.is_none() {
                rows.push(SettingsRow::LocalGameRemoveProton(p.folder_name.clone()));
            }
        }
        if let Some(catalog) = overview.releases.get(&self.local_game_proton_tab) {
            for rel in &catalog.entries {
                rows.push(SettingsRow::LocalGameInstallProton(
                    self.local_game_proton_tab,
                    rel.tag_name.clone(),
                ));
            }
        }
        rows.push(SettingsRow::LocalGameAnticheatAction);
        if overview.status.anticheat_installed {
            rows.push(SettingsRow::LocalGameAnticheatRemove);
        }
        rows.push(SettingsRow::LocalGameAnticheatDefaultToggle);
        rows.push(SettingsRow::LocalGameVoicesAction);
        if overview.status.voices_installed {
            rows.push(SettingsRow::LocalGameVoicesRemove);
        }
        rows.push(SettingsRow::LocalGameVoicesDefaultToggle);
        rows
    }

    pub(super) fn activate_local_game_row(&mut self, row: SettingsRow, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        match row {
            SettingsRow::LocalGameOpenFolder => {
                self.spawn_local_runtime_unit_action(
                    async move { backend.open_local_runtime_dir().await },
                    cx,
                );
            }
            SettingsRow::LocalGameCancelOp => {
                self.spawn_local_runtime_unit_action(
                    async move { backend.cancel_local_runtime_operation().await },
                    cx,
                );
            }
            SettingsRow::LocalGameUmuAction => {
                self.spawn_local_runtime_action(
                    async move { backend.install_or_update_umu().await },
                    cx,
                );
            }
            SettingsRow::LocalGameSteamRtAction(variant) => {
                self.spawn_local_runtime_action(
                    async move { backend.install_or_update_steamrt(variant).await },
                    cx,
                );
            }
            SettingsRow::LocalGameSteamRtRemove(variant) => {
                self.spawn_local_runtime_action(
                    async move { backend.remove_steamrt(variant).await },
                    cx,
                );
            }
            SettingsRow::LocalGameDefaultProtonCycle => {
                self.cycle_default_proton(cx);
            }
            SettingsRow::LocalGameDefaultSteamRtCycle => {
                self.cycle_default_steamrt(cx);
            }
            SettingsRow::LocalGameProtonTab(variant) => {
                self.local_game_proton_tab = variant;
                cx.notify();
            }
            SettingsRow::LocalGameRefreshReleases => {
                let variant = Some(self.local_game_proton_tab);
                let session = self.session.clone();
                let task = cx
                    .background_executor()
                    .spawn(async move { backend.refresh_local_runtime_releases(variant).await });
                cx.spawn(async move |_weak, cx| match task.await {
                    Ok(overview) => {
                        session.update(cx, |s, cx| {
                            s.set_local_runtime(overview);
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        session.update(cx, |s, cx| {
                            s.push_toast(err.to_string(), true);
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            SettingsRow::LocalGameRemoveProton(folder_name) => {
                self.spawn_local_runtime_action(
                    async move { backend.remove_proton(folder_name).await },
                    cx,
                );
            }
            SettingsRow::LocalGameInstallProton(variant, tag) => {
                self.spawn_local_runtime_action(
                    async move { backend.install_proton_release(variant, tag).await },
                    cx,
                );
            }
            SettingsRow::LocalGameAnticheatAction => {
                self.spawn_local_runtime_action(
                    async move { backend.install_or_update_anticheat().await },
                    cx,
                );
            }
            SettingsRow::LocalGameAnticheatRemove => {
                self.spawn_local_runtime_action(
                    async move { backend.remove_anticheat().await },
                    cx,
                );
            }
            SettingsRow::LocalGameAnticheatDefaultToggle => {
                let mut next = self.session.read(cx).local_runtime.settings.clone();
                next.default_anticheat_enabled = !next.default_anticheat_enabled;
                self.update_local_runtime_settings(next, cx);
            }
            SettingsRow::LocalGameVoicesAction => {
                self.spawn_local_runtime_action(
                    async move { backend.install_or_update_voices().await },
                    cx,
                );
            }
            SettingsRow::LocalGameVoicesRemove => {
                self.spawn_local_runtime_action(
                    async move { backend.remove_voices().await },
                    cx,
                );
            }
            SettingsRow::LocalGameVoicesDefaultToggle => {
                let mut next = self.session.read(cx).local_runtime.settings.clone();
                next.default_voices_enabled = !next.default_voices_enabled;
                self.update_local_runtime_settings(next, cx);
            }
            _ => {}
        }
    }

    pub(super) fn render_local_game_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let overview: LocalRuntimeOverview = self.session.read(cx).local_runtime.clone();
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let steamrt_ready_deps = status.has_python3 && status.umu_installed;
        let has_any_steamrt = status.steamrt4_installed || status.steamrt3_installed;
        let has_proton = !status.installed_protons.is_empty();

        let mut items: Vec<AnyElement> = Vec::new();

        // 1. Readiness banner
        let banner_border = if status.is_ready {
            t.colors.accent_primary
        } else {
            t.colors.warning
        };
        let status_title = if status.is_ready {
            cx.tr("local_runtime.status_ready")
        } else {
            cx.tr("local_runtime.status_incomplete")
        };
        let status_desc = if status.is_ready {
            cx.tr("local_runtime.status_ready_desc")
        } else {
            cx.tr("local_runtime.status_incomplete_desc")
        };
        let disk_label = cx.tf(
            "local_runtime.disk_usage",
            &[("size", &format_bytes_compact(status.total_size_bytes))],
        );

        items.push(
            self.row_container(
                "gp_set_local_game_readiness",
                SettingsRow::LocalGameOpenFolder,
                cx,
                t,
            )
            .border_color(banner_border)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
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
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if status.is_ready {
                                        t.colors.accent_primary
                                    } else {
                                        t.colors.warning
                                    })
                                    .child(status_title),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(status_desc),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(disk_label),
                            ),
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.open_folder"))
                            .id("gp_set_local_game_open_folder_btn")
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Secondary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activate_local_game_row(SettingsRow::LocalGameOpenFolder, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(t.scale.space_md())
                    .child(checklist_row(
                        cx.tr("local_runtime.req_python3"),
                        status.has_python3,
                        t,
                    ))
                    .child(checklist_row(
                        cx.tr("local_runtime.req_umu"),
                        status.umu_installed,
                        t,
                    ))
                    .child(checklist_row(
                        cx.tr("local_runtime.req_steamrt"),
                        has_any_steamrt,
                        t,
                    ))
                    .child(checklist_row(
                        cx.tr("local_runtime.req_proton"),
                        has_proton,
                        t,
                    )),
            )
            .into_any_element(),
        );

        // 2. Active operation / error banner
        match &overview.op_state {
            LocalRuntimeOpState::Idle => {}
            LocalRuntimeOpState::Downloading {
                target,
                downloaded_bytes,
                total_bytes,
                message,
            } => {
                let pct = total_bytes
                    .filter(|&tot| tot > 0)
                    .map(|tot| (*downloaded_bytes as f32 / tot as f32).clamp(0.0, 1.0))
                    .unwrap_or(0.0);
                items.push(
                    self.row_container(
                        "gp_set_local_game_op_progress",
                        SettingsRow::LocalGameCancelOp,
                        cx,
                        t,
                    )
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.colors.text_primary)
                                    .child(if message.is_empty() {
                                        cx.tf("local_runtime.op_downloading", &[("target", target)])
                                    } else {
                                        message.clone()
                                    }),
                            )
                            .child(
                                Button::new(cx.tr("local_runtime.action_cancel"))
                                    .id("gp_set_local_game_cancel_op_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Danger)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameCancelOp,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(Pixels::from(6.0))
                            .rounded(t.radius.sm)
                            .bg(t.colors.bg_surface_elevated)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(pct))
                                    .bg(t.colors.accent_primary),
                            ),
                    )
                    .into_any_element(),
                );
            }
            LocalRuntimeOpState::Extracting { target } => {
                items.push(
                    self.row_container(
                        "gp_set_local_game_op_extracting",
                        SettingsRow::LocalGameCancelOp,
                        cx,
                        t,
                    )
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_primary)
                            .child(cx.tf("local_runtime.op_extracting", &[("target", target)])),
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.action_cancel"))
                            .id("gp_set_local_game_cancel_extract_btn")
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Danger)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activate_local_game_row(SettingsRow::LocalGameCancelOp, cx);
                            })),
                    )
                    .into_any_element(),
                );
            }
            LocalRuntimeOpState::SettingUpSteamRt { variant, message } => {
                let text = if message.is_empty() {
                    cx.tf(
                        "local_runtime.op_setting_up_steamrt",
                        &[("variant", variant.label())],
                    )
                } else {
                    message.clone()
                };
                items.push(
                    self.row_container(
                        "gp_set_local_game_op_steamrt",
                        SettingsRow::LocalGameCancelOp,
                        cx,
                        t,
                    )
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_primary)
                            .child(text),
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.action_cancel"))
                            .id("gp_set_local_game_cancel_steamrt_btn")
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Danger)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activate_local_game_row(SettingsRow::LocalGameCancelOp, cx);
                            })),
                    )
                    .into_any_element(),
                );
            }
            LocalRuntimeOpState::Failed { message } => {
                items.push(
                    div()
                        .w_full()
                        .p(t.scale.space_sm())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.danger)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.danger)
                        .child(cx.tf("local_runtime.op_failed", &[("message", message)]))
                        .into_any_element(),
                );
            }
        }

        // 3. Core Runtime section
        items.push(section_heading(cx.tr("local_runtime.section_core"), t));

        if !status.has_python3 {
            items.push(
                div()
                    .w_full()
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.warning)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(cx.tr("local_runtime.python3_missing_notice"))
                    .into_any_element(),
            );
        }

        // umu-run card
        let umu_ver_text = match &status.umu_version {
            Some(v) => cx.tf("local_runtime.umu_version", &[("version", v)]),
            None => cx.tr("local_runtime.umu_not_installed").to_string(),
        };
        let umu_latest_text = status
            .umu_latest_version
            .as_deref()
            .map(|v| cx.tf("local_runtime.umu_latest", &[("version", v)]));
        let umu_has_update = status.umu_installed
            && status.umu_latest_version.is_some()
            && status.umu_latest_version != status.umu_version;
        let umu_btn_label = if umu_has_update || status.umu_installed {
            cx.tr("local_runtime.action_update")
        } else {
            cx.tr("local_runtime.action_install")
        };

        items.push(
            self.row_container("gp_set_local_game_umu", SettingsRow::LocalGameUmuAction, cx, t)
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
                                .text_size(t.typography.sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(cx.tr("local_runtime.umu_title")),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child(cx.tr("local_runtime.umu_desc")),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(t.scale.space_sm())
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(umu_ver_text)
                                .when_some(umu_latest_text, |el, latest| el.child(latest)),
                        ),
                )
                .child(
                    Button::new(umu_btn_label)
                        .id("gp_set_local_game_umu_btn")
                        .size(ButtonSize::Sm)
                        .tone(if !status.umu_installed || umu_has_update {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Secondary
                        })
                        .disabled(op_active)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.activate_local_game_row(SettingsRow::LocalGameUmuAction, cx);
                        })),
                )
                .into_any_element(),
        );

        // Steam Runtime cards (steamrt4 + steamrt3)
        for variant in SteamRtVariant::ALL {
            let (installed, title_key, desc_key) = match variant {
                SteamRtVariant::SteamRt4 => (
                    status.steamrt4_installed,
                    "local_runtime.steamrt4_label",
                    "local_runtime.steamrt4_desc",
                ),
                SteamRtVariant::SteamRt3 => (
                    status.steamrt3_installed,
                    "local_runtime.steamrt3_label",
                    "local_runtime.steamrt3_desc",
                ),
            };
            let primary_label = if installed {
                cx.tr("local_runtime.action_verify")
            } else {
                cx.tr("local_runtime.action_install")
            };
            let action_disabled = op_active || !steamrt_ready_deps;
            let row_id = match variant {
                SteamRtVariant::SteamRt4 => "gp_set_local_game_steamrt4",
                SteamRtVariant::SteamRt3 => "gp_set_local_game_steamrt3",
            };
            let btn_id = match variant {
                SteamRtVariant::SteamRt4 => "gp_set_local_game_steamrt4_btn",
                SteamRtVariant::SteamRt3 => "gp_set_local_game_steamrt3_btn",
            };
            let rm_id = match variant {
                SteamRtVariant::SteamRt4 => "gp_set_local_game_steamrt4_rm_btn",
                SteamRtVariant::SteamRt3 => "gp_set_local_game_steamrt3_rm_btn",
            };

            items.push(
                self.row_container(row_id, SettingsRow::LocalGameSteamRtAction(variant), cx, t)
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
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr(title_key)),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr(desc_key)),
                            )
                            .when(!steamrt_ready_deps, |el| {
                                el.child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.warning)
                                        .child(cx.tr("local_runtime.steamrt_requires_umu")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                Button::new(primary_label)
                                    .id(btn_id)
                                    .size(ButtonSize::Sm)
                                    .tone(if installed {
                                        ButtonTone::Secondary
                                    } else {
                                        ButtonTone::Primary
                                    })
                                    .disabled(action_disabled)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.activate_local_game_row(
                                            SettingsRow::LocalGameSteamRtAction(variant),
                                            cx,
                                        );
                                    })),
                            )
                            .when(installed, |el| {
                                el.child(
                                    Button::new(cx.tr("local_runtime.action_remove"))
                                        .id(rm_id)
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Danger)
                                        .disabled(op_active)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.activate_local_game_row(
                                                SettingsRow::LocalGameSteamRtRemove(variant),
                                                cx,
                                            );
                                        })),
                                )
                            }),
                    )
                    .into_any_element(),
            );
        }

        // 4. Global Defaults section
        items.push(section_heading(cx.tr("local_runtime.section_defaults"), t));

        let default_proton_display = overview
            .settings
            .default_proton_name
            .clone()
            .unwrap_or_else(|| cx.tr("local_runtime.default_proton_auto").to_string());
        items.push(
            self.row_container(
                "gp_set_local_game_default_proton",
                SettingsRow::LocalGameDefaultProtonCycle,
                cx,
                t,
            )
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.colors.text_primary)
                    .child(cx.tr("local_runtime.default_proton_label")),
            )
            .child(
                Button::new(default_proton_display)
                    .id("gp_set_local_game_default_proton_btn")
                    .size(ButtonSize::Sm)
                    .tone(ButtonTone::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.activate_local_game_row(SettingsRow::LocalGameDefaultProtonCycle, cx);
                    })),
            )
            .into_any_element(),
        );

        items.push(
            self.row_container(
                "gp_set_local_game_default_steamrt",
                SettingsRow::LocalGameDefaultSteamRtCycle,
                cx,
                t,
            )
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_md())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.colors.text_primary)
                    .child(cx.tr("local_runtime.default_steamrt_label")),
            )
            .child(
                Button::new(overview.settings.default_steamrt.folder_name().to_string())
                    .id("gp_set_local_game_default_steamrt_btn")
                    .size(ButtonSize::Sm)
                    .tone(ButtonTone::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.activate_local_game_row(SettingsRow::LocalGameDefaultSteamRtCycle, cx);
                    })),
            )
            .into_any_element(),
        );

        // 5. Proton Manager section
        items.push(section_heading(
            cx.tr("local_runtime.section_proton_manager"),
            t,
        ));

        let active_tab = self.local_game_proton_tab;
        let catalog = overview.releases.get(&active_tab);
        let refresh_cooldown = catalog.map(|c| c.next_refresh_in_secs).unwrap_or(0);
        let refresh_label = if refresh_cooldown > 0 {
            let secs = refresh_cooldown.to_string();
            cx.tf("local_runtime.refresh_cooldown", &[("secs", &secs)])
        } else {
            cx.tr("local_runtime.action_refresh").to_string()
        };

        let mut tab_strip = div().flex().flex_wrap().items_center().gap(t.scale.space_xs());
        for variant in ProtonVariant::ALL {
            let selected = variant == active_tab;
            tab_strip = tab_strip.child(
                Button::new(proton_tab_label(variant, cx))
                    .id(format!("gp_set_local_game_proton_tab_{}", variant.slug()))
                    .size(ButtonSize::Sm)
                    .tone(if selected {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Secondary
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activate_local_game_row(SettingsRow::LocalGameProtonTab(variant), cx);
                    })),
            );
        }
        items.push(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(t.scale.space_sm())
                .child(tab_strip)
                .child(
                    Button::new(refresh_label)
                        .id("gp_set_local_game_refresh_releases_btn")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Secondary)
                        .disabled(refresh_cooldown > 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.activate_local_game_row(SettingsRow::LocalGameRefreshReleases, cx);
                        })),
                )
                .into_any_element(),
        );

        // Stale / rate-limit notice banner
        if let Some(cat) = catalog
            && (cat.is_stale || cat.error_notice.is_some())
        {
            let msg = if let Some(ref err) = cat.error_notice {
                err.clone()
            } else if cat.next_refresh_in_secs > 0 {
                let secs = cat.next_refresh_in_secs.to_string();
                cx.tf("local_runtime.rate_limit_notice", &[("secs", &secs)])
            } else {
                cx.tr("local_runtime.stale_notice").to_string()
            };
            items.push(
                div()
                    .w_full()
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.warning)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(msg)
                    .into_any_element(),
            );
        }

        // Installed builds
        items.push(
            div()
                .text_size(t.typography.xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.colors.text_secondary)
                .child(cx.tr("local_runtime.proton_installed_title"))
                .into_any_element(),
        );
        let installed_for_tab: Vec<_> = status
            .installed_protons
            .iter()
            .filter(|p| p.variant == Some(active_tab) || p.variant.is_none())
            .collect();
        if installed_for_tab.is_empty() {
            items.push(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("local_runtime.proton_installed_empty"))
                    .into_any_element(),
            );
        } else {
            for p in installed_for_tab {
                let folder = p.folder_name.clone();
                let is_default = overview.settings.default_proton_name.as_deref()
                    == Some(p.folder_name.as_str());
                items.push(
                    self.row_container(
                        format!("gp_set_local_game_inst_proton_{}", p.folder_name),
                        SettingsRow::LocalGameRemoveProton(folder.clone()),
                        cx,
                        t,
                    )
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
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .child(p.folder_name.clone()),
                                    )
                                    .when(is_default, |el| {
                                        el.child(
                                            div()
                                                .px(t.scale.space_xs())
                                                .py(t.scale.space_xxs())
                                                .rounded(t.radius.sm)
                                                .bg(t.colors.accent_soft)
                                                .text_size(t.typography.xs())
                                                .text_color(t.colors.accent_primary)
                                                .child("Default"),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(format_bytes_compact(p.size_bytes)),
                            ),
                    )
                    .child(
                        Button::new(cx.tr("local_runtime.action_remove"))
                            .id(format!("gp_set_local_game_rm_proton_{}", p.folder_name))
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Danger)
                            .disabled(op_active)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.activate_local_game_row(
                                    SettingsRow::LocalGameRemoveProton(folder.clone()),
                                    cx,
                                );
                            })),
                    )
                    .into_any_element(),
                );
            }
        }

        // Available releases
        items.push(
            div()
                .text_size(t.typography.xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.colors.text_secondary)
                .child(cx.tr("local_runtime.proton_available_title"))
                .into_any_element(),
        );
        let available_entries = catalog.map(|c| c.entries.as_slice()).unwrap_or(&[]);
        if available_entries.is_empty() {
            items.push(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("local_runtime.proton_available_empty"))
                    .into_any_element(),
            );
        } else {
            for rel in available_entries {
                let tag = rel.tag_name.clone();
                let already_installed = status.installed_protons.iter().any(|p| {
                    p.version.as_deref() == Some(rel.tag_name.as_str())
                        || p.folder_name.contains(&rel.display_name)
                });
                let btn_label = if already_installed {
                    cx.tr("local_runtime.action_installed")
                } else {
                    cx.tr("local_runtime.action_install")
                };
                items.push(
                    self.row_container(
                        format!(
                            "gp_set_local_game_rel_{}_{}",
                            active_tab.slug(),
                            rel.tag_name
                        ),
                        SettingsRow::LocalGameInstallProton(active_tab, tag.clone()),
                        cx,
                        t,
                    )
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
                                    .child(rel.display_name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(format!(
                                        "{} · {}",
                                        rel.tag_name,
                                        format_bytes_compact(rel.size_bytes)
                                    )),
                            ),
                    )
                    .child(
                        Button::new(btn_label)
                            .id(format!(
                                "gp_set_local_game_inst_rel_{}_{}",
                                active_tab.slug(),
                                rel.tag_name
                            ))
                            .size(ButtonSize::Sm)
                            .tone(if already_installed {
                                ButtonTone::Secondary
                            } else {
                                ButtonTone::Primary
                            })
                            .disabled(op_active)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.activate_local_game_row(
                                    SettingsRow::LocalGameInstallProton(active_tab, tag.clone()),
                                    cx,
                                );
                            })),
                    )
                    .into_any_element(),
                );
            }
        }

        // 6. Optional Components section
        items.push(section_heading(cx.tr("local_runtime.section_optional"), t));

        // Anti-Cheat (BE + EAC)
        items.push(
            self.row_container(
                "gp_set_local_game_anticheat",
                SettingsRow::LocalGameAnticheatAction,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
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
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("local_runtime.anticheat_title")),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("local_runtime.anticheat_desc")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                Button::new(if status.anticheat_installed {
                                    cx.tr("local_runtime.action_update")
                                } else {
                                    cx.tr("local_runtime.action_install")
                                })
                                .id("gp_set_local_game_anticheat_btn")
                                .size(ButtonSize::Sm)
                                .tone(if status.anticheat_installed {
                                    ButtonTone::Secondary
                                } else {
                                    ButtonTone::Primary
                                })
                                .disabled(op_active)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameAnticheatAction,
                                        cx,
                                    );
                                })),
                            )
                            .when(status.anticheat_installed, |el| {
                                el.child(
                                    Button::new(cx.tr("local_runtime.action_remove"))
                                        .id("gp_set_local_game_anticheat_rm_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Danger)
                                        .disabled(op_active)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.activate_local_game_row(
                                                SettingsRow::LocalGameAnticheatRemove,
                                                cx,
                                            );
                                        })),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("local_runtime.anticheat_default_toggle")),
                    )
                    .child(
                        Button::new(if overview.settings.default_anticheat_enabled {
                            "ON"
                        } else {
                            "OFF"
                        })
                        .id("gp_set_local_game_anticheat_default_btn")
                        .size(ButtonSize::Sm)
                        .tone(if overview.settings.default_anticheat_enabled {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Secondary
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.activate_local_game_row(
                                SettingsRow::LocalGameAnticheatDefaultToggle,
                                cx,
                            );
                        })),
                    ),
            )
            .into_any_element(),
        );

        // Proton Voice Files (Piper TTS)
        items.push(
            self.row_container(
                "gp_set_local_game_voices",
                SettingsRow::LocalGameVoicesAction,
                cx,
                t,
            )
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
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
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("local_runtime.voices_title")),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("local_runtime.voices_desc")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                Button::new(if status.voices_installed {
                                    cx.tr("local_runtime.action_update")
                                } else {
                                    cx.tr("local_runtime.action_install")
                                })
                                .id("gp_set_local_game_voices_btn")
                                .size(ButtonSize::Sm)
                                .tone(if status.voices_installed {
                                    ButtonTone::Secondary
                                } else {
                                    ButtonTone::Primary
                                })
                                .disabled(op_active)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activate_local_game_row(
                                        SettingsRow::LocalGameVoicesAction,
                                        cx,
                                    );
                                })),
                            )
                            .when(status.voices_installed, |el| {
                                el.child(
                                    Button::new(cx.tr("local_runtime.action_remove"))
                                        .id("gp_set_local_game_voices_rm_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Danger)
                                        .disabled(op_active)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.activate_local_game_row(
                                                SettingsRow::LocalGameVoicesRemove,
                                                cx,
                                            );
                                        })),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("local_runtime.voices_default_toggle")),
                    )
                    .child(
                        Button::new(if overview.settings.default_voices_enabled {
                            "ON"
                        } else {
                            "OFF"
                        })
                        .id("gp_set_local_game_voices_default_btn")
                        .size(ButtonSize::Sm)
                        .tone(if overview.settings.default_voices_enabled {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Secondary
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.activate_local_game_row(
                                SettingsRow::LocalGameVoicesDefaultToggle,
                                cx,
                            );
                        })),
                    ),
            )
            .into_any_element(),
        );

        items
    }
}
