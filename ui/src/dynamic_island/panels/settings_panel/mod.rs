//! Minimalist Settings panel adapted for the Dynamic Island Menu.

use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable, SharedString};
use hyperx_backend_api::LauncherBackend;
use hyperx_components::{DesignTokens, PathInput, TextInput, ToggleSwitch};
use hyperx_domain::{GlobalSettings, NativeProtonStatus, ProtonOperationState, RunningState};
use hyperx_launcher_settings::LauncherSettingsState;

use crate::entities::SessionEntity;

/// Unified After Launch settings state and selector UI.
pub mod after_launch;
/// Minimalist 3-section launcher settings panel inside Dynamic Island.
pub mod sections;

pub struct IslandSettingsPanel {
    pub(super) backend: Arc<dyn LauncherBackend>,
    pub(super) session: Entity<SessionEntity>,
    pub(super) state: LauncherSettingsState,

    pub(super) concurrent_downloads_input: Entity<TextInput>,
    pub(super) download_workers_input: Entity<TextInput>,
    pub(super) speed_limit_input: Entity<TextInput>,
    pub(super) default_install_dir_input: Entity<PathInput>,
    pub(super) default_prefix_dir_input: Entity<PathInput>,
    pub(super) use_shared_prefix_toggle: Entity<ToggleSwitch>,
    pub(super) allow_downloads_while_playing_toggle: Entity<ToggleSwitch>,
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
            if checked != this.state.last_synced_settings().use_shared_prefix {
                this.set_use_shared_prefix(checked, cx);
            }
        })
        .detach();
        cx.observe(&allow_downloads_while_playing_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().allow_downloads_while_playing {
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
            state: LauncherSettingsState::new(initial_settings),
            concurrent_downloads_input,
            download_workers_input,
            speed_limit_input,
            default_install_dir_input,
            default_prefix_dir_input,
            use_shared_prefix_toggle,
            allow_downloads_while_playing_toggle,
        }
    }

    fn delete_prefix_confirmed(&mut self, prefix_name: String, cx: &mut Context<Self>) {
        self.state.cancel_delete_prefix();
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
        self.state.cancel_delete_game_in_prefix();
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
        let Some(diff) = self.state.sync_from_session(next) else {
            return;
        };
        if let Some(max_concurrent) = diff.max_concurrent_downloads {
            self.concurrent_downloads_input
                .update(cx, |ti, cx| ti.set_text(max_concurrent.to_string(), cx));
        }
        if let Some(workers) = diff.download_workers {
            self.download_workers_input
                .update(cx, |ti, cx| ti.set_text(workers.to_string(), cx));
        }
        if let Some(speed_kbps) = diff.max_download_speed_kbps {
            self.speed_limit_input
                .update(cx, |ti, cx| ti.set_text(speed_kbps.to_string(), cx));
        }
        if let Some(install_dir) = diff.default_install_dir {
            self.default_install_dir_input
                .update(cx, |pi, cx| pi.set_path(&install_dir, cx));
        }
        if let Some(prefix_dir) = diff.default_prefix_dir {
            self.default_prefix_dir_input
                .update(cx, |pi, cx| pi.set_path(&prefix_dir, cx));
        }
        if let Some(shared_prefix) = diff.use_shared_prefix {
            self.use_shared_prefix_toggle.update(cx, |t, cx| {
                t.checked = shared_prefix;
                cx.notify();
            });
        }
        if let Some(allow_downloads) = diff.allow_downloads_while_playing {
            self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
                t.checked = allow_downloads;
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Validates and persists concurrent download, worker count, & bandwidth throttle settings.
    pub fn save_download_settings(&mut self, cx: &mut Context<Self>) {
        let concurrent_raw = self.concurrent_downloads_input.read(cx).text().to_string();
        let workers_raw = self.download_workers_input.read(cx).text().to_string();
        let speed_raw = self.speed_limit_input.read(cx).text().to_string();

        let Ok(patch) =
            self.state
                .prepare_save_download_settings(&concurrent_raw, &workers_raw, &speed_raw)
        else {
            cx.notify();
            return;
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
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
        let install_dir = self.default_install_dir_input.read(cx).path(cx).to_string();
        let prefix_dir = self.default_prefix_dir_input.read(cx).path(cx).to_string();
        let patch = LauncherSettingsState::build_file_paths_patch(&install_dir, &prefix_dir);

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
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
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Returns whether popup toast notifications are enabled (default: `true`).
    pub fn popup_notifications_enabled(&self, cx: &App) -> bool {
        self.session.read(cx).notifications.popup_notifications_enabled
    }

    /// Triggers a manual check for `HyperX-Proton` updates.
    pub fn check_proton_update(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| match backend.check_proton_update().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.native_proton = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Gagal memeriksa update HyperX-Proton",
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

    /// Triggers installation or update of `HyperX-Proton`.
    pub fn install_or_update_proton(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| match backend.install_or_update_proton().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.native_proton = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Gagal memasang/memperbarui HyperX-Proton",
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

    /// Triggers a clean re-download and repair of `HyperX-Proton`.
    pub fn repair_proton(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| match backend.repair_proton().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.native_proton = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Gagal memperbaiki HyperX-Proton",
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

    /// Returns whether `HyperX-Proton` install/update/repair actions must be disabled.
    pub fn proton_actions_disabled(
        proton: &NativeProtonStatus,
        running_state: RunningState,
    ) -> bool {
        let op_active = matches!(
            proton.operation,
            ProtonOperationState::Checking
                | ProtonOperationState::Downloading { .. }
                | ProtonOperationState::Verifying
                | ProtonOperationState::Extracting
        );
        let game_running = running_state != RunningState::Idle;
        let env_managed = proton.externally_managed
            && proton.path.as_deref() != Some("/usr/share/hyperx-proton");
        op_active || game_running || env_managed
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
    pub fn downloads_error(&self) -> Option<SharedString> {
        self.state.downloads_error().map(SharedString::from)
    }

    /// Updates and persists `use_shared_prefix` to the backend.
    pub fn set_use_shared_prefix(&mut self, use_shared_prefix: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_use_shared_prefix(use_shared_prefix) else {
            return;
        };
        self.use_shared_prefix_toggle.update(cx, |t, cx| {
            t.checked = use_shared_prefix;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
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
        let Some(patch) = self.state.set_allow_downloads_while_playing(allow) else {
            return;
        };
        self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
            t.checked = allow;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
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
