//! Linux GameSettings modal popup with 7 full tabs, authkey export, and gated uninstall.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Window, div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{
    AuthkeyMode, ExternalTarget, GameSettingTab, InstallSettingPatch, InstallSettings,
    UninstallOptions,
};
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};
use hyperx_ui_kit::modal::{ModalBackdrop, PopupFrame};
use hyperx_ui_kit::select_dropdown::SelectDropdown;
use hyperx_ui_kit::text_input::{PathInput, TextInput};
use hyperx_ui_kit::toggle_switch::ToggleSwitch;
use hyperx_ui_kit::tokens::ThemeExt;

use super::{
    can_confirm_uninstall, cycle_modal_focus, extract_runner_options, focusable_button,
    sync_runner_selection_index, GAME_SETTING_TABS,
};
use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;

/// 7-tab Linux Game Settings modal view.
pub struct GameSettingsModal {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    library: Entity<LibraryEntity>,
    runners: Entity<RunnersEntity>,
    install_id: String,
    active_tab: GameSettingTab,
    focus_handle: FocusHandle,
    close_button_focus: FocusHandle,
    save_button_focus: FocusHandle,
    focused_control_idx: usize,

    // Inputs & toggles allocated once in `new()`
    launch_args_input: Entity<TextInput>,
    env_vars_input: Entity<TextInput>,
    gamescope_args_input: Entity<TextInput>,
    target_fps_input: Entity<TextInput>,
    prefix_path_input: Entity<PathInput>,
    xxmi_path_input: Entity<PathInput>,
    runner_dropdown: Entity<SelectDropdown<String>>,

    mangohud_toggle: Entity<ToggleSwitch>,
    gamemode_toggle: Entity<ToggleSwitch>,
    gamescope_toggle: Entity<ToggleSwitch>,
    fps_unlock_toggle: Entity<ToggleSwitch>,
    xxmi_toggle: Entity<ToggleSwitch>,
    ignore_updates_toggle: Entity<ToggleSwitch>,

    // Uninstall tab confirmation controls
    delete_game_files_toggle: Entity<ToggleSwitch>,
    delete_prefix_toggle: Entity<ToggleSwitch>,
    ack_toggle: Entity<ToggleSwitch>,
    is_uninstalling: bool,
}

impl GameSettingsModal {
    /// Creates a new `GameSettingsModal` with child inputs and toggles allocated once.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        library: Entity<LibraryEntity>,
        runners: Entity<RunnersEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let close_button_focus = cx.focus_handle();
        let save_button_focus = cx.focus_handle();

        let launch_args_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "-high -threads 8".into();
            ti
        });

        let env_vars_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "DXVK_HUD=fps MESA_VK_DEVICE_SELECT=0".into();
            ti
        });

        let gamescope_args_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "-w 1920 -h 1080 -f -r 144".into();
            ti
        });

        let target_fps_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "144".into();
            ti
        });

        let prefix_path_input = cx.new(|cx| PathInput::new(true, cx));
        let xxmi_path_input = cx.new(|cx| PathInput::new(true, cx));

        let runner_options = extract_runner_options(&runners.read(cx).runner_groups);

        let runner_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                runner_options,
                |v: &String| v.clone().into(),
                cx,
            );
            if !dd.items.is_empty() {
                dd.selected_index = Some(0);
            }
            dd
        });

        let mangohud_toggle = cx.new(|_| ToggleSwitch::new(false));
        let gamemode_toggle = cx.new(|_| ToggleSwitch::new(false));
        let gamescope_toggle = cx.new(|_| ToggleSwitch::new(false));
        let fps_unlock_toggle = cx.new(|_| ToggleSwitch::new(false));
        let xxmi_toggle = cx.new(|_| ToggleSwitch::new(false));
        let ignore_updates_toggle = cx.new(|_| ToggleSwitch::new(false));

        let delete_game_files_toggle = cx.new(|_| ToggleSwitch::new(true));
        let delete_prefix_toggle = cx.new(|_| ToggleSwitch::new(false));
        let ack_toggle = cx.new(|_| ToggleSwitch::new(false));

        Self {
            backend,
            navigation,
            session,
            library,
            runners,
            install_id: String::new(),
            active_tab: GameSettingTab::General,
            focus_handle,
            close_button_focus,
            save_button_focus,
            focused_control_idx: 0,

            launch_args_input,
            env_vars_input,
            gamescope_args_input,
            target_fps_input,
            prefix_path_input,
            xxmi_path_input,
            runner_dropdown,

            mangohud_toggle,
            gamemode_toggle,
            gamescope_toggle,
            fps_unlock_toggle,
            xxmi_toggle,
            ignore_updates_toggle,

            delete_game_files_toggle,
            delete_prefix_toggle,
            ack_toggle,
            is_uninstalling: false,
        }
    }

    /// Synchronizes the form state with the active installation settings.
    /// NEVER called inside `render()`.
    pub fn sync_for_install(
        &mut self,
        install_id: &str,
        initial_tab: GameSettingTab,
        cx: &mut Context<Self>,
    ) {
        self.install_id = install_id.to_string();
        self.active_tab = initial_tab;
        self.is_uninstalling = false;
        self.focused_control_idx = 0;

        let lib_read = self.library.read(cx);
        let current_settings = lib_read
            .settings
            .get(install_id)
            .cloned()
            .unwrap_or_else(|| InstallSettings {
                install_id: install_id.to_string(),
                launch_args: String::new(),
                env_vars: String::new(),
                runner_version: "Proton-GE-9-20".into(),
                prefix_path: format!("/home/prefixes/{}", install_id),
                enable_mangohud: false,
                enable_gamemode: false,
                enable_gamescope: false,
                gamescope_args: String::new(),
                fps_unlock: false,
                target_fps: 144,
                xxmi_enabled: false,
                xxmi_path: String::new(),
                ignore_updates: false,
            });

        // 1. Text inputs
        self.launch_args_input.update(cx, |ti, cx| {
            ti.set_text(current_settings.launch_args, cx);
        });
        self.env_vars_input.update(cx, |ti, cx| {
            ti.set_text(current_settings.env_vars, cx);
        });
        self.gamescope_args_input.update(cx, |ti, cx| {
            ti.set_text(current_settings.gamescope_args, cx);
        });
        self.target_fps_input.update(cx, |ti, cx| {
            ti.set_text(current_settings.target_fps.to_string(), cx);
        });
        self.prefix_path_input.update(cx, |pi, cx| {
            pi.set_path(current_settings.prefix_path, cx);
        });
        self.xxmi_path_input.update(cx, |pi, cx| {
            pi.set_path(current_settings.xxmi_path, cx);
        });

        // 2. Toggles
        self.mangohud_toggle.update(cx, |t, cx| {
            t.checked = current_settings.enable_mangohud;
            cx.notify();
        });
        self.gamemode_toggle.update(cx, |t, cx| {
            t.checked = current_settings.enable_gamemode;
            cx.notify();
        });
        self.gamescope_toggle.update(cx, |t, cx| {
            t.checked = current_settings.enable_gamescope;
            cx.notify();
        });
        self.fps_unlock_toggle.update(cx, |t, cx| {
            t.checked = current_settings.fps_unlock;
            cx.notify();
        });
        self.xxmi_toggle.update(cx, |t, cx| {
            t.checked = current_settings.xxmi_enabled;
            cx.notify();
        });
        self.ignore_updates_toggle.update(cx, |t, cx| {
            t.checked = current_settings.ignore_updates;
            cx.notify();
        });

        // 3. Uninstall toggles reset
        self.delete_game_files_toggle.update(cx, |t, cx| {
            t.checked = true;
            cx.notify();
        });
        self.delete_prefix_toggle.update(cx, |t, cx| {
            t.checked = false;
            cx.notify();
        });
        self.ack_toggle.update(cx, |t, cx| {
            t.checked = false;
            cx.notify();
        });

        // 4. Runner dropdown synchronization
        let runner_options = extract_runner_options(&self.runners.read(cx).runner_groups);
        let runner_idx = sync_runner_selection_index(&runner_options, &current_settings.runner_version);
        self.runner_dropdown.update(cx, |dd, cx| {
            dd.items = runner_options;
            dd.selected_index = runner_idx;
            cx.notify();
        });

        cx.notify();
    }

    /// Cycles focus through active inputs and controls in the modal.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut handles: Vec<FocusHandle> = match self.active_tab {
            GameSettingTab::General => vec![self.prefix_path_input.read(cx).focus_handle(cx)],
            GameSettingTab::Launch => vec![
                self.launch_args_input.read(cx).focus_handle(cx),
                self.env_vars_input.read(cx).focus_handle(cx),
            ],
            GameSettingTab::Xxmi => vec![self.xxmi_path_input.read(cx).focus_handle(cx)],
            GameSettingTab::Fps => vec![self.target_fps_input.read(cx).focus_handle(cx)],
            GameSettingTab::Compat => vec![
                self.runner_dropdown.read(cx).focus_handle(cx),
                self.gamescope_args_input.read(cx).focus_handle(cx),
            ],
            GameSettingTab::Manage | GameSettingTab::Uninstall => vec![],
        };
        handles.push(self.close_button_focus.clone());
        handles.push(self.save_button_focus.clone());

        cycle_modal_focus(
            &mut self.focused_control_idx,
            &handles,
            reverse,
            window,
            cx,
        );
        cx.notify();
    }

    /// Saves updated settings back to the backend and updates `LibraryEntity`.
    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.install_id.is_empty() {
            return;
        }

        let target_fps = self
            .target_fps_input
            .read(cx)
            .text()
            .parse::<u32>()
            .ok();

        let patch = InstallSettingPatch {
            launch_args: Some(self.launch_args_input.read(cx).text().to_string()),
            env_vars: Some(self.env_vars_input.read(cx).text().to_string()),
            runner_version: self
                .runner_dropdown
                .read(cx)
                .selected_item()
                .cloned(),
            prefix_path: Some(self.prefix_path_input.read(cx).path(cx).to_string()),
            enable_mangohud: Some(self.mangohud_toggle.read(cx).checked),
            enable_gamemode: Some(self.gamemode_toggle.read(cx).checked),
            enable_gamescope: Some(self.gamescope_toggle.read(cx).checked),
            gamescope_args: Some(self.gamescope_args_input.read(cx).text().to_string()),
            fps_unlock: Some(self.fps_unlock_toggle.read(cx).checked),
            target_fps,
            xxmi_enabled: Some(self.xxmi_toggle.read(cx).checked),
            xxmi_path: Some(self.xxmi_path_input.read(cx).path(cx).to_string()),
            ignore_updates: Some(self.ignore_updates_toggle.read(cx).checked),
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let library = self.library.clone();
        let id_for_task = self.install_id.clone();
        let id_for_update = self.install_id.clone();
        let patch_copy = patch.clone();

        let task = cx.background_executor().spawn(async move {
            backend.update_install_setting(&id_for_task, patch_copy).await
        });

        cx.spawn(async move |_this, cx| {
            match task.await {
                Ok(()) => {
                    library.update(cx, |lib, cx| {
                        if let Some(s) = lib.settings.get_mut(&id_for_update) {
                            if let Some(ref la) = patch.launch_args { s.launch_args = la.clone(); }
                            if let Some(ref ev) = patch.env_vars { s.env_vars = ev.clone(); }
                            if let Some(ref rv) = patch.runner_version { s.runner_version = rv.clone(); }
                            if let Some(ref pp) = patch.prefix_path { s.prefix_path = pp.clone(); }
                            if let Some(mh) = patch.enable_mangohud { s.enable_mangohud = mh; }
                            if let Some(gm) = patch.enable_gamemode { s.enable_gamemode = gm; }
                            if let Some(gs) = patch.enable_gamescope { s.enable_gamescope = gs; }
                            if let Some(ref gsa) = patch.gamescope_args { s.gamescope_args = gsa.clone(); }
                            if let Some(fu) = patch.fps_unlock { s.fps_unlock = fu; }
                            if let Some(tf) = patch.target_fps { s.target_fps = tf; }
                            if let Some(xe) = patch.xxmi_enabled { s.xxmi_enabled = xe; }
                            if let Some(ref xp) = patch.xxmi_path { s.xxmi_path = xp.clone(); }
                            if let Some(iu) = patch.ignore_updates { s.ignore_updates = iu; }
                        }
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast("Game settings saved successfully.", false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to save game settings: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Triggers copying the game authkey in the selected mode.
    pub fn copy_authkey(&mut self, mode: AuthkeyMode, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let install_id = self.install_id.clone();

        let task = cx.background_executor().spawn(async move {
            backend.copy_authkey(&install_id, mode).await
        });

        cx.spawn(async move |_this, cx| {
            match task.await {
                Ok(_key) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast("Authkey copied to clipboard successfully.", false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to copy authkey: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Opens an external directory path via the backend.
    pub fn open_directory(&mut self, path: String, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();

        let task = cx.background_executor().spawn(async move {
            backend.open_external(ExternalTarget::OpenDir(path)).await
        });

        cx.spawn(async move |_this, cx| {
            if let Err(err) = task.await {
                session.update(cx, |sess, cx| {
                    sess.push_toast(format!("Failed to open folder: {err}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Performs the destructive uninstallation strictly gated by `can_confirm_uninstall`.
    pub fn confirm_uninstall(&mut self, cx: &mut Context<Self>) {
        let ack = self.ack_toggle.read(cx).checked;
        if !can_confirm_uninstall(ack) || self.is_uninstalling {
            return;
        }

        self.is_uninstalling = true;
        cx.notify();

        let opts = UninstallOptions {
            delete_game_files: self.delete_game_files_toggle.read(cx).checked,
            delete_prefix: self.delete_prefix_toggle.read(cx).checked,
            acknowledged: true,
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let navigation = self.navigation.clone();
        let install_id = self.install_id.clone();

        let task = cx.background_executor().spawn(async move {
            backend.remove_install(&install_id, opts).await
        });

        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(()) => {
                    let _ = this.update(cx, |modal, cx| {
                        modal.is_uninstalling = false;
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast("Game removed successfully.", false);
                        cx.notify();
                    });

                    navigation.update(cx, |nav, cx| {
                        nav.close_popup();
                        cx.notify();
                    });
                }
                Err(err) => {
                    let _ = this.update(cx, |modal, cx| {
                        modal.is_uninstalling = false;
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to uninstall game: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Closes the modal returning to `ActivePopup::None`.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.save_settings(cx);
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }
}

impl Focusable for GameSettingsModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GameSettingsModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let active_tab = self.active_tab;
        let install_id = self.install_id.clone();
        let lib_read = self.library.read(cx);
        let card = lib_read.installs.iter().find(|c| c.id == install_id);
        let display_name = card
            .map(|c| c.display_name.clone())
            .unwrap_or_else(|| install_id.clone());
        let installed_version = card
            .map(|c| c.installed_version.clone())
            .unwrap_or_else(|| "1.0.0".into());

        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .w_full();

        // 1. Navigation Tab Bar (All 7 Linux Tabs)
        let mut tab_bar = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .w_full()
            .border_b_1()
            .border_color(t.colors.border_divider)
            .pb(t.scale.space_xs());

        for tab in GAME_SETTING_TABS {
            let is_selected = active_tab == tab;
            let tab_label = match tab {
                GameSettingTab::General => "General",
                GameSettingTab::Launch => "Launch",
                GameSettingTab::Xxmi => "XXMI Mods",
                GameSettingTab::Fps => "FPS Unlock",
                GameSettingTab::Compat => "Compatibility",
                GameSettingTab::Manage => "Manage",
                GameSettingTab::Uninstall => "Uninstall",
            };

            let tab_btn = div()
                .id(gpui::ElementId::Name(format!("tab_{:?}", tab).into()))
                .px(t.scale.space_sm())
                .py(t.scale.space_xs())
                .rounded(t.radius.sm)
                .cursor_pointer()
                .bg(if is_selected {
                    t.colors.bg_surface_elevated
                } else {
                    t.colors.transparent
                })
                .border_b_2()
                .border_color(if is_selected {
                    if tab == GameSettingTab::Uninstall {
                        t.colors.danger
                    } else {
                        t.colors.accent_primary
                    }
                } else {
                    t.colors.transparent
                })
                .hover(|s| s.bg(t.colors.bg_surface_hover))
                .text_size(t.typography.xs())
                .font_weight(if is_selected {
                    gpui::FontWeight::BOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if is_selected {
                    if tab == GameSettingTab::Uninstall {
                        t.colors.danger
                    } else {
                        t.colors.text_primary
                    }
                } else {
                    t.colors.text_muted
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active_tab = tab;
                    cx.notify();
                }))
                .child(tab_label);

            tab_bar = tab_bar.child(tab_btn);
        }

        body = body.child(tab_bar);

        // 2. Active Tab Content
        let tab_content = match active_tab {
            GameSettingTab::General => {
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        // Details Info Box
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
                                            .child(display_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(format!("Install ID: {} | Version: {}", install_id, installed_version)),
                                    ),
                            ),
                    )
                    .child(
                        // Prefix Path
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Wine / Proton Prefix Directory"),
                            )
                            .child(self.prefix_path_input.clone()),
                    )
                    .child(
                        // Ignore Updates Toggle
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
                                            .child("Ignore Updates"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Do not prompt to update when newer manifest versions exist."),
                                    ),
                            )
                            .child(self.ignore_updates_toggle.clone()),
                    )
            }
            GameSettingTab::Launch => {
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Custom Launch Arguments"),
                            )
                            .child(self.launch_args_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Environment Variables"),
                            )
                            .child(self.env_vars_input.clone()),
                    )
            }
            GameSettingTab::Xxmi => {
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
                                            .child("Enable XXMI (3DMigoto Mod Loader)"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Inject 3DMigoto mod loader libraries when launching game."),
                                    ),
                            )
                            .child(self.xxmi_toggle.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("XXMI Mod Directory"),
                            )
                            .child(self.xxmi_path_input.clone()),
                    )
            }
            GameSettingTab::Fps => {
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
                                            .child("Enable Framerate Unlocker"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Unlock native 60 FPS cap to high-refresh monitor rate."),
                                    ),
                            )
                            .child(self.fps_unlock_toggle.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Target Framerate (FPS)"),
                            )
                            .child(self.target_fps_input.clone()),
                    )
            }
            GameSettingTab::Compat => {
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Compatibility Runner (Linux)"),
                            )
                            .child(self.runner_dropdown.clone()),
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
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Enable MangoHud Overlay"),
                            )
                            .child(self.mangohud_toggle.clone()),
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
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Enable GameMode (Feral)"),
                            )
                            .child(self.gamemode_toggle.clone()),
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
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Enable Gamescope Micro-Compositor"),
                            )
                            .child(self.gamescope_toggle.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Gamescope Arguments"),
                            )
                            .child(self.gamescope_args_input.clone()),
                    )
            }
            GameSettingTab::Manage => {
                let prefix_dir = self.prefix_path_input.read(cx).path(cx).to_string();
                let install_dir = card
                    .map(|c| format!("/home/games/{}", c.id))
                    .unwrap_or_else(|| "/home/games".into());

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
                                            .child("Open Game Installation Directory"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(install_dir.clone()),
                                    ),
                            )
                            .child(
                                Button::secondary("Open Folder")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_directory(install_dir.clone(), cx);
                                    })),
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
                            .child(
                                Button::secondary("Open Folder")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_directory(prefix_dir.clone(), cx);
                                    })),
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
                                    .child(
                                        Button::secondary("Copy URL")
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.copy_authkey(AuthkeyMode::Url, cx);
                                            })),
                                    )
                                    .child(
                                        Button::secondary("Copy Raw Key")
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.copy_authkey(AuthkeyMode::Raw, cx);
                                            })),
                                    )
                                    .child(
                                        Button::secondary("Direct Clipboard")
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.copy_authkey(AuthkeyMode::Clipboard, cx);
                                            })),
                                    ),
                            ),
                    )
            }
            GameSettingTab::Uninstall => {
                let ack_checked = self.ack_toggle.read(cx).checked;
                let can_uninstall = can_confirm_uninstall(ack_checked);
                let is_busy = self.is_uninstalling;

                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        // Danger Warning Box
                        div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.danger)
                            .rounded(t.radius.md)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.danger)
                                    .child("Permanent Removal"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child("Uninstalling will remove this installation from HyperX Gaming Launcher. Review removal options below carefully."),
                            ),
                    )
                    .child(
                        // Delete Game Files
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
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Delete Game Files on Disk"),
                            )
                            .child(self.delete_game_files_toggle.clone()),
                    )
                    .child(
                        // Delete Prefix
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
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Delete Wine / Proton Prefix"),
                            )
                            .child(self.delete_prefix_toggle.clone()),
                    )
                    .child(
                        // Ack toggle
                        div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(if ack_checked {
                                t.colors.danger
                            } else {
                                t.colors.border_subtle
                            })
                            .rounded(t.radius.md)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_primary)
                                    .child("I understand this action is irreversible and will remove this game."),
                            )
                            .child(self.ack_toggle.clone()),
                    )
                    .child(
                        // Big Danger Action Button
                        div()
                            .flex()
                            .justify_end()
                            .child(
                                Button::new(if is_busy {
                                    "Uninstalling..."
                                } else {
                                    "Confirm Uninstall"
                                })
                                .size(ButtonSize::Md)
                                .tone(if can_uninstall && !is_busy {
                                    ButtonTone::Danger
                                } else {
                                    ButtonTone::Ghost
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm_uninstall(cx);
                                })),
                            ),
                    )
            }
        };

        body = body.child(tab_content);

        // Footer buttons
        let entity_close = cx.entity().clone();
        let close_btn = focusable_button(
            "game_settings_close_btn",
            &self.close_button_focus,
            Button::secondary("Close")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost),
            window,
            cx,
            move |_window, cx| {
                entity_close.update(cx, |this, cx| {
                    this.close(cx);
                });
            },
        );

        let entity_save = cx.entity().clone();
        let save_btn = focusable_button(
            "game_settings_save_btn",
            &self.save_button_focus,
            Button::primary("Save Settings")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Primary),
            window,
            cx,
            move |_window, cx| {
                entity_save.update(cx, |this, cx| {
                    this.save_settings(cx);
                });
            },
        );

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_sm())
            .w_full()
            .child(close_btn)
            .child(save_btn);

        let nav_for_close = self.navigation.clone();
        let nav_for_backdrop = self.navigation.clone();

        let frame = PopupFrame::new(format!("Game Settings - {}", display_name), body)
            .footer(footer)
            .max_width(t.scale.modal_wide_max_width())
            .on_close(move |_window, cx| {
                nav_for_close.update(cx, |nav, cx| {
                    nav.close_popup();
                    cx.notify();
                });
            });

        div()
            .id("game_settings_modal_root")
            .track_focus(&self.focus_handle)
            .key_context("game_settings_modal")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "tab" {
                    this.cycle_focus(event.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                ModalBackdrop::new(frame).on_close(move |_window, cx| {
                    nav_for_backdrop.update(cx, |nav, cx| {
                        nav.close_popup();
                        cx.notify();
                    });
                }),
            )
    }
}
