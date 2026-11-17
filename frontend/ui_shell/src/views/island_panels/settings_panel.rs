//! Minimalist Settings panel adapted for the Dynamic Island Menu.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, ElementId, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{
    ActivePopup, BackgroundMediaMode, GlobalSettings, GlobalSettingsPatch, PrefixEntryInfo,
    SteamRuntimeId,
};
use hyperx_ui_kit::{
    Button, ButtonSize, ButtonTone, DesignTokens, PathInput, TextInput, ToggleSwitch, ThemeExt,
};

use crate::formatting::format_bytes_compact;
use crate::state::navigation::NavigationEntity;
use crate::state::session::SessionEntity;
use crate::state::settings_helpers::{
    compute_settings_sync_diff, validate_concurrent_downloads, validate_download_workers,
    validate_speed_limit_kbps,
};

/// Minimalist 3-section launcher settings panel inside Dynamic Island.
pub struct IslandSettingsPanel {
    backend: Arc<dyn LauncherBackend>,
    session: Entity<SessionEntity>,
    navigation: Option<Entity<NavigationEntity>>,

    exit_after_launch: bool,
    concurrent_downloads_input: Entity<TextInput>,
    download_workers_input: Entity<TextInput>,
    speed_limit_input: Entity<TextInput>,
    default_install_dir_input: Entity<PathInput>,
    default_prefix_dir_input: Entity<PathInput>,
    use_shared_prefix_toggle: Entity<ToggleSwitch>,
    downloads_error: Option<SharedString>,
    confirm_delete_prefix: Option<PrefixEntryInfo>,
    confirm_delete_game_in_prefix: Option<(String, String)>,

    last_synced_settings: GlobalSettings,
}

impl IslandSettingsPanel {
    /// Creates a new minimalist `IslandSettingsPanel` with persistent controls.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_settings = session.read(cx).global_settings.clone();

        let concurrent_downloads_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder("e.g. 3");
            input.set_text(initial_settings.max_concurrent_downloads.to_string(), cx);
            input
        });
        let download_workers_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder("e.g. 6");
            input.set_text(initial_settings.download_workers.to_string(), cx);
            input
        });
        let speed_limit_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder("0 = Unlimited");
            input.set_text(initial_settings.max_download_speed_kbps.to_string(), cx);
            input
        });

        let default_install_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_settings.default_install_dir, cx);
            input
        });
        let default_prefix_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_settings.default_prefix_dir, cx);
            input
        });

        let use_shared_prefix_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.use_shared_prefix));

        cx.observe(&use_shared_prefix_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.last_synced_settings.use_shared_prefix {
                this.set_use_shared_prefix(checked, cx);
            }
        })
        .detach();

        cx.observe(&session, |this, sess, cx| {
            let next = sess.read(cx).global_settings.clone();
            this.sync_from_session(&next, cx);
        })
        .detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            session,
            navigation: None,
            exit_after_launch: initial_settings.exit_after_launch,
            concurrent_downloads_input,
            download_workers_input,
            speed_limit_input,
            default_install_dir_input,
            default_prefix_dir_input,
            use_shared_prefix_toggle,
            downloads_error: None,
            confirm_delete_prefix: None,
            confirm_delete_game_in_prefix: None,
            last_synced_settings: initial_settings,
        }
    }

    fn spawn_runtime_action(&self, id: SteamRuntimeId, action: &'static str, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            let res = match action {
                "install" => backend.install_steam_runtime(id).await,
                "repair" => backend.repair_steam_runtime(id).await,
                _ => backend.uninstall_steam_runtime(id).await,
            };
            if let Err(err) = res {
                session.update(cx, |s, cx| {
                    s.push_notification(err.to_string(), true, None, "settings");
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn delete_prefix_confirmed(&mut self, prefix_name: String, cx: &mut Context<Self>) {
        self.confirm_delete_prefix = None;
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend.delete_prefix(&prefix_name).await {
                session.update(cx, |s, cx| {
                    s.push_notification(err.to_string(), true, None, "settings");
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn delete_game_data_in_prefix_confirmed(
        &mut self,
        prefix_name: String,
        install_id: String,
        cx: &mut Context<Self>,
    ) {
        self.confirm_delete_game_in_prefix = None;
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend
                .delete_game_data_in_prefix(&prefix_name, &install_id)
                .await
            {
                session.update(cx, |s, cx| {
                    s.push_notification(err.to_string(), true, None, "settings");
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn sync_from_session(&mut self, next: &GlobalSettings, cx: &mut Context<Self>) {
        let diff = compute_settings_sync_diff(&self.last_synced_settings, next);
        let mut changed = false;

        if let Some(exit_after_launch) = diff.exit_after_launch {
            self.exit_after_launch = exit_after_launch;
            changed = true;
        }
        if let Some(max_concurrent) = diff.max_concurrent_downloads {
            self.concurrent_downloads_input
                .update(cx, |ti, cx| ti.set_text(max_concurrent.to_string(), cx));
            changed = true;
        }
        if let Some(workers) = diff.download_workers {
            self.download_workers_input
                .update(cx, |ti, cx| ti.set_text(workers.to_string(), cx));
            changed = true;
        }
        if let Some(speed_kbps) = diff.max_download_speed_kbps {
            self.speed_limit_input
                .update(cx, |ti, cx| ti.set_text(speed_kbps.to_string(), cx));
            changed = true;
        }
        if let Some(install_dir) = diff.default_install_dir {
            self.default_install_dir_input
                .update(cx, |pi, cx| pi.set_path(install_dir, cx));
            changed = true;
        }
        if let Some(prefix_dir) = diff.default_prefix_dir {
            self.default_prefix_dir_input
                .update(cx, |pi, cx| pi.set_path(prefix_dir, cx));
            changed = true;
        }
        if let Some(shared_prefix) = diff.use_shared_prefix {
            self.use_shared_prefix_toggle.update(cx, |t, cx| {
                t.checked = shared_prefix;
                cx.notify();
            });
            changed = true;
        }

        if changed {
            self.last_synced_settings = next.clone();
            cx.notify();
        }
    }

    /// Updates and persists `exit_after_launch` from the segmented lifecycle pill.
    pub fn set_exit_after_launch(&mut self, exit_after_launch: bool, cx: &mut Context<Self>) {
        if self.exit_after_launch == exit_after_launch {
            return;
        }
        self.exit_after_launch = exit_after_launch;
        self.last_synced_settings.exit_after_launch = exit_after_launch;
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                exit_after_launch: Some(exit_after_launch),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update launch lifecycle",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Attaches `NavigationEntity` so the `Manifest Sources` button can open `RepoManager`.
    pub fn set_navigation(&mut self, nav: Entity<NavigationEntity>) {
        self.navigation = Some(nav);
    }

    /// Validates and persists concurrent download, worker count, & bandwidth throttle settings.
    pub fn save_download_settings(&mut self, cx: &mut Context<Self>) {
        let concurrent_raw = self.concurrent_downloads_input.read(cx).text().to_string();
        let workers_raw = self.download_workers_input.read(cx).text().to_string();
        let speed_raw = self.speed_limit_input.read(cx).text().to_string();

        let concurrent = match validate_concurrent_downloads(&concurrent_raw) {
            Ok(v) => v,
            Err(err) => {
                self.downloads_error = Some(err.into());
                cx.notify();
                return;
            }
        };
        let workers = match validate_download_workers(&workers_raw) {
            Ok(v) => v,
            Err(err) => {
                self.downloads_error = Some(err.into());
                cx.notify();
                return;
            }
        };
        let speed = match validate_speed_limit_kbps(&speed_raw) {
            Ok(v) => v,
            Err(err) => {
                self.downloads_error = Some(err.into());
                cx.notify();
                return;
            }
        };

        self.downloads_error = None;
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                max_concurrent_downloads: Some(concurrent),
                download_workers: Some(workers),
                max_download_speed_kbps: Some(speed),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to save download settings",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Persists default install & wine prefix paths.
    pub fn save_file_paths(&mut self, cx: &mut Context<Self>) {
        let install_dir = self
            .default_install_dir_input
            .read(cx)
            .path(cx)
            .trim()
            .to_string();
        let prefix_dir = self
            .default_prefix_dir_input
            .read(cx)
            .path(cx)
            .trim()
            .to_string();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                default_install_dir: Some(install_dir),
                default_prefix_dir: Some(prefix_dir),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to save folder paths",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Updates the global default background media mode (`Video` or `Image`).
    pub fn set_default_background_mode(
        &mut self,
        mode: BackgroundMediaMode,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                default_background_mode: Some(mode),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update background mode",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Triggers manual update and media cache sync across all installed games.
    pub fn check_all_game_updates(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.check_game_updates().await });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast("Checked game updates and refreshed media cache.", false),
                    Err(err) => sess.push_toast(format!("Update check failed: {err}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Returns whether `exit_after_launch` is currently active.
    pub fn exit_after_launch(&self) -> bool {
        self.exit_after_launch
    }

    /// Returns whether popup toast notifications are enabled (default: `true`).
    pub fn popup_notifications_enabled(&self, cx: &App) -> bool {
        self.session.read(cx).popup_notifications_enabled
    }

    /// Enables or disables popup toast notifications in `SessionEntity`.
    pub fn set_popup_notifications_enabled(&self, enabled: bool, cx: &mut Context<Self>) {
        self.session.update(cx, |sess, cx| {
            sess.set_popup_notifications_enabled(enabled);
            cx.notify();
        });
        cx.notify();
    }

    /// Returns current inline download validation error, if any.
    pub fn downloads_error(&self) -> Option<&SharedString> {
        self.downloads_error.as_ref()
    }

    /// Updates and persists `use_shared_prefix` to the backend.
    pub fn set_use_shared_prefix(&mut self, use_shared_prefix: bool, cx: &mut Context<Self>) {
        if self.last_synced_settings.use_shared_prefix == use_shared_prefix {
            return;
        }
        self.last_synced_settings.use_shared_prefix = use_shared_prefix;
        self.use_shared_prefix_toggle.update(cx, |t, cx| {
            t.checked = use_shared_prefix;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                use_shared_prefix: Some(use_shared_prefix),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update shared prefix setting",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Returns the shared prefix toggle entity (for reactive testing).
    pub fn use_shared_prefix_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.use_shared_prefix_toggle
    }

    /// Accessor for the concurrent downloads input entity.
    pub fn concurrent_downloads_input(&self) -> &Entity<TextInput> {
        &self.concurrent_downloads_input
    }

    /// Accessor for the speed limit input entity.
    pub fn speed_limit_input(&self) -> &Entity<TextInput> {
        &self.speed_limit_input
    }

    /// Accessor for the default install directory input entity.
    pub fn default_install_dir_input(&self) -> &Entity<PathInput> {
        &self.default_install_dir_input
    }

    /// Accessor for the default prefix directory input entity.
    pub fn default_prefix_dir_input(&self) -> &Entity<PathInput> {
        &self.default_prefix_dir_input
    }

    /// Returns all focus handles owned by child inputs in this panel.
    pub fn active_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        vec![
            self.concurrent_downloads_input.focus_handle(cx),
            self.speed_limit_input.focus_handle(cx),
            self.default_install_dir_input.focus_handle(cx),
            self.default_prefix_dir_input.focus_handle(cx),
        ]
    }
}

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

        let lifecycle_pill = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs())
            .child(
                Button::new("Keep Open")
                    .id("settings_lifecycle_keep_open")
                    .tone(if !self.exit_after_launch {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_exit_after_launch(false, cx);
                    })),
            )
            .child(
                Button::new("Exit Launcher")
                    .id("settings_lifecycle_exit")
                    .tone(if self.exit_after_launch {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_exit_after_launch(true, cx);
                    })),
            );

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
                            .child("After Launch"),
                    )
                    .child(lifecycle_pill),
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
            );

        if let Some(err) = &self.downloads_error {
            downloads_card = downloads_card.child(
                div()
                    .id("island_settings_downloads_error")
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err.clone()),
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
            let default_mode = self.session.read(cx).global_settings.default_background_mode;
            let is_video = default_mode == BackgroundMediaMode::Video;
            let entity_video = cx.entity().clone();
            let entity_image = cx.entity().clone();
            let entity_check = cx.entity().clone();
            let nav_repos = self.navigation.clone();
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
                                .child("Default Background Media & Updates"),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child("Default Video/Image background mode, manual update check, and manifest sources."),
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
                            Button::secondary("Video")
                                .size(ButtonSize::Sm)
                                .tone(if is_video {
                                    ButtonTone::Blue
                                } else {
                                    ButtonTone::Ghost
                                })
                                .on_click(move |_, _, cx| {
                                    entity_video.update(cx, |this, cx| {
                                        this.set_default_background_mode(
                                            BackgroundMediaMode::Video,
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .child(
                            Button::secondary("Image")
                                .size(ButtonSize::Sm)
                                .tone(if !is_video {
                                    ButtonTone::Blue
                                } else {
                                    ButtonTone::Ghost
                                })
                                .on_click(move |_, _, cx| {
                                    entity_image.update(cx, |this, cx| {
                                        this.set_default_background_mode(
                                            BackgroundMediaMode::Image,
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .child(
                            Button::secondary("Check Updates")
                                .size(ButtonSize::Sm)
                                .tone(ButtonTone::Primary)
                                .on_click(move |_, _, cx| {
                                    entity_check.update(cx, |this, cx| {
                                        this.check_all_game_updates(cx);
                                    });
                                }),
                        )
                        .child(
                            Button::secondary("Manifest Sources")
                                .id("island_settings_open_sources")
                                .size(ButtonSize::Sm)
                                .tone(ButtonTone::Ghost)
                                .on_click(move |_, _, cx| {
                                    if let Some(nav) = &nav_repos {
                                        NavigationEntity::update_and_notify(nav, cx, |n| {
                                            n.open_popup(ActivePopup::RepoManager);
                                        });
                                    }
                                }),
                        ),
                )
        });

        // 4. Steam Runtime Management (steamrt3 / steamrt4)
        let steam_runtimes = self.session.read(cx).steam_runtimes.clone();
        let mut runtime_card = div()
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
                    .child("Steam Runtime"),
            );

        for rt in steam_runtimes {
            let rt_id = rt.id;
            let status_text = if rt.installed && rt.entry_point_ok {
                let ver = rt.version.as_deref().unwrap_or("Ready");
                format!("Ready ({ver}) · {}", format_bytes_compact(rt.size_bytes))
            } else if rt.installed {
                "Corrupt (_v2-entry-point tidak valid)".to_string()
            } else {
                "Not Installed".to_string()
            };
            let status_color = if rt.installed && rt.entry_point_ok {
                t.colors.success
            } else if rt.installed {
                t.colors.warning
            } else {
                t.colors.text_muted
            };

            let mut actions = div().flex().items_center().gap(t.scale.space_xxs());
            if !rt.installed {
                actions = actions.child(
                    Button::new("Install")
                        .id(format!("steamrt_install_{}", rt.id.as_str()))
                        .tone(ButtonTone::Primary)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.spawn_runtime_action(rt_id, "install", cx);
                        })),
                );
            } else {
                actions = actions
                    .child(
                        Button::new("Repair")
                            .id(format!("steamrt_repair_{}", rt.id.as_str()))
                            .tone(ButtonTone::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.spawn_runtime_action(rt_id, "repair", cx);
                            })),
                    )
                    .child(
                        Button::new("Uninstall")
                            .id(format!("steamrt_uninstall_{}", rt.id.as_str()))
                            .tone(ButtonTone::Danger)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.spawn_runtime_action(rt_id, "uninstall", cx);
                            })),
                    );
            }

            runtime_card = runtime_card.child(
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
                                    .child(rt.name),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(status_color)
                                    .child(status_text),
                            ),
                    )
                    .child(actions),
            );
        }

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
                                    this.confirm_delete_game_in_prefix = None;
                                    this.confirm_delete_prefix = Some(pfx_for_btn.clone());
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
                                            this.confirm_delete_prefix = None;
                                            this.confirm_delete_game_in_prefix =
                                                Some((pfx_name.clone(), iid.clone()));
                                            cx.notify();
                                        })),
                                ),
                        );
                    }
                    prefixes_card = prefixes_card.child(per_game_row);
                }
            }
        }

        if let Some((ref pfx_name, ref install_id)) = self.confirm_delete_game_in_prefix {
            let pfx_clone = pfx_name.clone();
            let iid_clone = install_id.clone();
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
                            .child(format!(
                                "Hapus data AppData/log game '{install_id}' di dalam prefix '{pfx_name}'? Game lain di shared prefix tidak akan tersentuh."
                            )),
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
                                        this.confirm_delete_game_in_prefix = None;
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

        if let Some(ref target) = self.confirm_delete_prefix {
            let pfx_name = target.name.clone();
            let warning_msg = if target.is_shared {
                format!(
                    "Prefix '{}' adalah Shared Prefix. Menghapusnya akan menghapus data Wine/AppData seluruh game yang memakainya (prefix baru akan dibuat saat game dijalankan lagi).",
                    target.name
                )
            } else {
                format!(
                    "Hapus prefix '{}'? Data Wine/AppData di dalam prefix ini akan dihapus permanen.",
                    target.name
                )
            };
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
                                        this.confirm_delete_prefix = None;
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
