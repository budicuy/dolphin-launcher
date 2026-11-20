//! Minimalist Settings panel adapted for the Dynamic Island Menu.

use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable, SharedString};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{
    GlobalSettings, GlobalSettingsPatch, PrefixEntryInfo, SteamRuntimeId,
};
use hyperx_ui_kit::{DesignTokens, PathInput, TextInput, ToggleSwitch};
use crate::state::session::SessionEntity;
use crate::state::settings_helpers::{
    compute_settings_sync_diff, validate_concurrent_downloads, validate_download_workers,
    validate_speed_limit_kbps,
};

/// Minimalist 3-section launcher settings panel inside Dynamic Island.
pub mod sections;

pub struct IslandSettingsPanel {
    pub(super) backend: Arc<dyn LauncherBackend>,
    pub(super) session: Entity<SessionEntity>,

    pub(super) exit_after_launch: bool,
    pub(super) concurrent_downloads_input: Entity<TextInput>,
    pub(super) download_workers_input: Entity<TextInput>,
    pub(super) speed_limit_input: Entity<TextInput>,
    pub(super) default_install_dir_input: Entity<PathInput>,
    pub(super) default_prefix_dir_input: Entity<PathInput>,
    pub(super) use_shared_prefix_toggle: Entity<ToggleSwitch>,
    pub(super) allow_downloads_while_playing_toggle: Entity<ToggleSwitch>,
    pub(super) downloads_error: Option<SharedString>,
    pub(super) confirm_delete_prefix: Option<PrefixEntryInfo>,
    pub(super) confirm_delete_game_in_prefix: Option<(String, String)>,

    pub(super) last_synced_settings: GlobalSettings,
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
        let allow_downloads_while_playing_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.allow_downloads_while_playing));

        cx.observe(&use_shared_prefix_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.last_synced_settings.use_shared_prefix {
                this.set_use_shared_prefix(checked, cx);
            }
        })
        .detach();
        cx.observe(&allow_downloads_while_playing_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.last_synced_settings.allow_downloads_while_playing {
                this.set_allow_downloads_while_playing(checked, cx);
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
            exit_after_launch: initial_settings.exit_after_launch,
            concurrent_downloads_input,
            download_workers_input,
            speed_limit_input,
            default_install_dir_input,
            default_prefix_dir_input,
            use_shared_prefix_toggle,
            allow_downloads_while_playing_toggle,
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
        if let Some(allow_downloads) = diff.allow_downloads_while_playing {
            self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
                t.checked = allow_downloads;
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

    /// Updates and persists `allow_downloads_while_playing` to the backend.
    pub fn set_allow_downloads_while_playing(&mut self, allow: bool, cx: &mut Context<Self>) {
        if self.last_synced_settings.allow_downloads_while_playing == allow {
            return;
        }
        self.last_synced_settings.allow_downloads_while_playing = allow;
        self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
            t.checked = allow;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                allow_downloads_while_playing: Some(allow),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update download-while-playing setting",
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

    /// Returns the download-while-playing toggle entity (for reactive testing).
    pub fn allow_downloads_while_playing_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.allow_downloads_while_playing_toggle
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
            self.download_workers_input.focus_handle(cx),
            self.speed_limit_input.focus_handle(cx),
            self.default_install_dir_input.focus_handle(cx),
            self.default_prefix_dir_input.focus_handle(cx),
        ]
    }
}

