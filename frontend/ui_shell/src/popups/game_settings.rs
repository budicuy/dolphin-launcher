//! Linux GameSettings modal popup with 7 full tabs, authkey export, and gated uninstall.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, StatefulInteractiveElement, Styled, Window,
    div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{
    AuthkeyMode, BackgroundMediaMode, EnvPreset, ExternalTarget, GameSettingTab,
    InstallSettingPatch, InstallSettings, OptionalPackageInfo, UninstallOptions,
};
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};
use hyperx_ui_kit::modal::{ModalBackdrop, PopupFrame};
use hyperx_ui_kit::select_dropdown::SelectDropdown;
use hyperx_ui_kit::text_input::{PathInput, TextInput};
use hyperx_ui_kit::toggle_switch::ToggleSwitch;
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use super::{
    build_preset_dropdown_options, can_confirm_uninstall, cycle_modal_focus, extract_runner_options,
    focusable_button, focusable_toggle, sync_runner_selection_index, EnvPresetOption,
    GAME_SETTING_TABS,
};
use crate::formatting::format_bytes;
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
    tab_focus_handles: [FocusHandle; 7],
    xxmi_toggle_focus: FocusHandle,
    fps_unlock_toggle_focus: FocusHandle,
    mangohud_toggle_focus: FocusHandle,
    gamemode_toggle_focus: FocusHandle,
    gamescope_toggle_focus: FocusHandle,
    open_install_dir_focus: FocusHandle,
    open_prefix_dir_focus: FocusHandle,
    copy_url_focus: FocusHandle,
    copy_raw_focus: FocusHandle,
    copy_clipboard_focus: FocusHandle,
    delete_game_files_toggle_focus: FocusHandle,
    delete_prefix_toggle_focus: FocusHandle,
    ack_toggle_focus: FocusHandle,
    confirm_uninstall_focus: FocusHandle,
    close_button_focus: FocusHandle,
    save_button_focus: FocusHandle,
    focused_control_idx: Option<usize>,

    // Inputs & toggles allocated once in `new()`
    executable_path_input: Entity<PathInput>,
    launch_args_input: Entity<TextInput>,
    env_vars_input: Entity<TextInput>,
    gamescope_args_input: Entity<TextInput>,
    target_fps_input: Entity<TextInput>,
    prefix_path_input: Entity<PathInput>,
    xxmi_path_input: Entity<PathInput>,
    runner_dropdown: Entity<SelectDropdown<String>>,
    preset_dropdown: Entity<SelectDropdown<EnvPresetOption>>,
    preset_name_input: Entity<TextInput>,

    mangohud_toggle: Entity<ToggleSwitch>,
    gamemode_toggle: Entity<ToggleSwitch>,
    gamescope_toggle: Entity<ToggleSwitch>,
    fps_unlock_toggle: Entity<ToggleSwitch>,
    xxmi_toggle: Entity<ToggleSwitch>,

    // Uninstall tab confirmation controls
    delete_game_files_toggle: Entity<ToggleSwitch>,
    delete_prefix_toggle: Entity<ToggleSwitch>,
    ack_toggle: Entity<ToggleSwitch>,
    is_uninstalling: bool,
    media_mode: BackgroundMediaMode,
    available_optional_packages: Vec<OptionalPackageInfo>,
    selected_optional_packages: HashSet<String>,
    installed_optional_packages: HashSet<String>,
    is_loading_packs: bool,
    packs_generation: u64,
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
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        cx.observe(&runners, |this, _, cx| {
            this.sync_runner_options(cx);
            cx.notify();
        })
        .detach();

        let focus_handle = cx.focus_handle();
        let tab_focus_handles = std::array::from_fn(|_| cx.focus_handle());
        let xxmi_toggle_focus = cx.focus_handle();
        let fps_unlock_toggle_focus = cx.focus_handle();
        let mangohud_toggle_focus = cx.focus_handle();
        let gamemode_toggle_focus = cx.focus_handle();
        let gamescope_toggle_focus = cx.focus_handle();
        let open_install_dir_focus = cx.focus_handle();
        let open_prefix_dir_focus = cx.focus_handle();
        let copy_url_focus = cx.focus_handle();
        let copy_raw_focus = cx.focus_handle();
        let copy_clipboard_focus = cx.focus_handle();
        let delete_game_files_toggle_focus = cx.focus_handle();
        let delete_prefix_toggle_focus = cx.focus_handle();
        let ack_toggle_focus = cx.focus_handle();
        let confirm_uninstall_focus = cx.focus_handle();
        let close_button_focus = cx.focus_handle();
        let save_button_focus = cx.focus_handle();

        let executable_path_input = cx.new(|cx| PathInput::new(false, cx));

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

        let preset_options =
            build_preset_dropdown_options(&session.read(cx).env_presets, "", false);
        let preset_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                preset_options,
                |o: &EnvPresetOption| o.label.clone().into(),
                cx,
            )
            .placeholder("Pilih preset environment...");
            if !dd.items.is_empty() {
                dd.selected_index = Some(0);
            }
            dd
        });

        let preset_name_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "Nama preset kustom baru...".into();
            ti
        });

        let mangohud_toggle = cx.new(|_| ToggleSwitch::new(false));
        let gamemode_toggle = cx.new(|_| ToggleSwitch::new(false));
        let gamescope_toggle = cx.new(|_| ToggleSwitch::new(false));
        let fps_unlock_toggle = cx.new(|_| ToggleSwitch::new(false));
        let xxmi_toggle = cx.new(|_| ToggleSwitch::new(false));

        let delete_game_files_toggle = cx.new(|_| ToggleSwitch::new(true));
        let delete_prefix_toggle = cx.new(|_| ToggleSwitch::new(false));
        let ack_toggle = cx.new(|_| ToggleSwitch::new(false));

        for toggle in [
            &mangohud_toggle,
            &gamemode_toggle,
            &gamescope_toggle,
            &fps_unlock_toggle,
            &xxmi_toggle,
            &delete_game_files_toggle,
            &delete_prefix_toggle,
            &ack_toggle,
        ] {
            cx.observe(toggle, |_, _, cx| cx.notify()).detach();
        }

        let del_prefix = delete_prefix_toggle.clone();
        cx.observe(&session, move |this, sess, cx| {
            this.sync_preset_options(cx);
            let use_shared = sess.read(cx).global_settings.use_shared_prefix;
            del_prefix.update(cx, |t, cx| {
                if use_shared {
                    t.checked = false;
                }
                t.set_disabled(use_shared, cx);
            });
            cx.notify();
        })
        .detach();

        Self {
            backend,
            navigation,
            session,
            library,
            runners,
            install_id: String::new(),
            active_tab: GameSettingTab::General,
            media_mode: BackgroundMediaMode::Video,
            focus_handle,
            tab_focus_handles,
            xxmi_toggle_focus,
            fps_unlock_toggle_focus,
            mangohud_toggle_focus,
            gamemode_toggle_focus,
            gamescope_toggle_focus,
            open_install_dir_focus,
            open_prefix_dir_focus,
            copy_url_focus,
            copy_raw_focus,
            copy_clipboard_focus,
            delete_game_files_toggle_focus,
            delete_prefix_toggle_focus,
            ack_toggle_focus,
            confirm_uninstall_focus,
            close_button_focus,
            save_button_focus,
            focused_control_idx: None,

            executable_path_input,
            launch_args_input,
            env_vars_input,
            gamescope_args_input,
            target_fps_input,
            prefix_path_input,
            xxmi_path_input,
            runner_dropdown,
            preset_dropdown,
            preset_name_input,

            mangohud_toggle,
            gamemode_toggle,
            gamescope_toggle,
            fps_unlock_toggle,
            xxmi_toggle,

            delete_game_files_toggle,
            delete_prefix_toggle,
            ack_toggle,
            is_uninstalling: false,
            available_optional_packages: Vec::new(),
            selected_optional_packages: HashSet::new(),
            installed_optional_packages: HashSet::new(),
            is_loading_packs: false,
            packs_generation: 0,
        }
    }

    /// Synchronizes available runner options when `RunnersEntity` updates.
    fn sync_runner_options(&mut self, cx: &mut Context<Self>) {
        let runner_options = extract_runner_options(&self.runners.read(cx).runner_groups);
        let current = self
            .runner_dropdown
            .read(cx)
            .selected_item()
            .cloned()
            .unwrap_or_default();
        let runner_idx = sync_runner_selection_index(&runner_options, &current);
        self.runner_dropdown.update(cx, |dd, cx| {
            dd.items = runner_options;
            dd.selected_index = runner_idx;
            cx.notify();
        });
    }

    fn active_game_id(&self, cx: &App) -> String {
        self.library
            .read(cx)
            .installs
            .iter()
            .find(|i| i.id == self.install_id)
            .map(|i| i.game_id.clone())
            .unwrap_or_else(|| self.install_id.clone())
    }

    fn sync_preset_options(&mut self, cx: &mut Context<Self>) {
        let game_id = self.active_game_id(cx);
        let presets = self.session.read(cx).env_presets.clone();
        let options = build_preset_dropdown_options(&presets, &game_id, false);
        let cur_env = self.env_vars_input.read(cx).text().to_string();
        let cur_args = self.launch_args_input.read(cx).text().to_string();
        let matched_id = match_preset_id_for_settings(&presets, &game_id, &cur_env, &cur_args);

        self.preset_dropdown.update(cx, |dd, cx| {
            dd.items = options;
            if dd.items.is_empty() {
                dd.selected_index = None;
            } else if let Some(mid) = matched_id
                && let Some(pos) = dd.items.iter().position(|o| o.id.as_ref() == Some(&mid))
            {
                dd.selected_index = Some(pos);
            } else {
                // Default to index 0 (game-matched preset, or universal-default if none)
                dd.selected_index = Some(0);
            }
            cx.notify();
        });
    }

    fn apply_selected_preset(&mut self, cx: &mut Context<Self>) {
        let Some(selected_id) = self
            .preset_dropdown
            .read(cx)
            .selected_item()
            .and_then(|o| o.id.clone())
        else {
            return;
        };
        let preset = self
            .session
            .read(cx)
            .env_presets
            .iter()
            .find(|p| p.id == selected_id)
            .cloned();
        let Some(preset) = preset else {
            return;
        };
        let normalized_env = preset
            .env_vars
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        self.env_vars_input.update(cx, |ti, cx| {
            ti.set_text(normalized_env, cx);
        });
        self.launch_args_input.update(cx, |ti, cx| {
            ti.set_text(preset.launch_args.clone(), cx);
        });
        self.session.update(cx, |sess, cx| {
            sess.push_toast(format!("Preset '{}' diterapkan. Klik Save untuk menyimpan.", preset.name), false);
            cx.notify();
        });
        cx.notify();
    }

    fn save_current_as_preset(&mut self, cx: &mut Context<Self>) {
        let game_id = self.active_game_id(cx);
        let raw_name = self.preset_name_input.read(cx).text().trim().to_string();
        let name = if raw_name.is_empty() {
            format!("{game_id} Custom")
        } else {
            raw_name
        };
        let slug: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect();
        let id = format!("custom-{}", slug.trim_matches('-'));
        let env_vars = self.env_vars_input.read(cx).text().to_string();
        let launch_args = self.launch_args_input.read(cx).text().to_string();
        let preset = EnvPreset {
            id,
            name,
            game_id: Some(game_id),
            description: "Preset kustom pengguna".to_string(),
            env_vars,
            launch_args,
            builtin: false,
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        self.preset_name_input.update(cx, |ti, cx| ti.set_text("", cx));
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.save_env_preset(preset).await {
                session.update(cx, |sess, cx| {
                    sess.push_toast(format!("Gagal menyimpan preset: {err}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn delete_selected_preset(&mut self, cx: &mut Context<Self>) {
        let Some(selected_id) = self
            .preset_dropdown
            .read(cx)
            .selected_item()
            .and_then(|o| o.id.clone())
        else {
            return;
        };
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend.delete_env_preset(&selected_id).await {
                session.update(cx, |sess, cx| {
                    sess.push_toast(format!("Gagal menghapus preset: {err}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_presets_file(&self, cx: &mut Context<Self>) {
        let config_dir = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| std::path::PathBuf::from(h).join(".config"))
            })
            .map(|c| c.join("hyperx-launcher").join("presets.json"))
            .unwrap_or_else(|| std::path::PathBuf::from("presets.json"));
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            if let Err(err) = backend
                .open_external(ExternalTarget::OpenDir(config_dir.to_string_lossy().to_string()))
                .await
            {
                session.update(cx, |sess, cx| {
                    sess.push_toast(format!("Gagal membuka presets.json: {err}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Moves initial focus onto the active tab header when the modal opens.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab_idx = GAME_SETTING_TABS
            .iter()
            .position(|&t| t == self.active_tab)
            .unwrap_or(0);
        self.tab_focus_handles[tab_idx].focus(window, cx);
        self.focused_control_idx = Some(tab_idx);
        cx.notify();
    }

    /// Returns the uninstall acknowledgement toggle entity (for reactive testing).
    pub fn ack_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.ack_toggle
    }

    /// Returns the delete prefix toggle entity (for reactive testing).
    pub fn delete_prefix_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.delete_prefix_toggle
    }

    /// Returns the target FPS text input entity (for validation & save testing).
    pub fn target_fps_input(&self) -> &Entity<TextInput> {
        &self.target_fps_input
    }

    /// Returns the executable path text input entity (for reactive testing).
    pub fn executable_path_input(&self) -> &Entity<PathInput> {
        &self.executable_path_input
    }

    /// Returns the launch args text input entity (for discard-on-close testing).
    pub fn launch_args_input(&self) -> &Entity<TextInput> {
        &self.launch_args_input
    }

    /// Returns the active settings tab.
    pub fn active_tab(&self) -> GameSettingTab {
        self.active_tab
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
        self.focused_control_idx = None;

        let lib_read = self.library.read(cx);
        let details_opt = lib_read.details.get(install_id).cloned();
        let installed_packs: HashSet<String> = details_opt
            .as_ref()
            .map(|d| d.selected_optional_packages.iter().cloned().collect())
            .unwrap_or_default();
        self.installed_optional_packages = installed_packs.clone();
        self.selected_optional_packages = installed_packs;
        self.available_optional_packages.clear();
        self.packs_generation = self.packs_generation.wrapping_add(1);
        let gen_id = self.packs_generation;
        if let Some(details) = details_opt {
            self.is_loading_packs = true;
            let backend = Arc::clone(&self.backend);
            let target_install_id = install_id.to_string();
            let game_id = details.game_id;
            let install_path = details.install_path;
            let task = cx
                .background_executor()
                .spawn(async move { backend.resolve_game_preflight(&game_id, &install_path).await });
            cx.spawn(async move |weak, cx| {
                let res = task.await;
                let _ = weak.update(cx, |this, cx| {
                    if this.packs_generation == gen_id && this.install_id == target_install_id {
                        this.is_loading_packs = false;
                        if let Ok(preflight) = res {
                            this.available_optional_packages = preflight.optional_packages;
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            self.is_loading_packs = false;
        }

        let current_settings = lib_read
            .settings
            .get(install_id)
            .cloned()
            .unwrap_or_else(|| InstallSettings {
                install_id: install_id.to_string(),
                executable_path: String::new(),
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
                ..InstallSettings::default()
            });
        self.media_mode = current_settings.background_media_mode;

        // 1. Text inputs
        self.executable_path_input.update(cx, |pi, cx| {
            pi.set_path(current_settings.executable_path, cx);
        });
        self.launch_args_input.update(cx, |ti, cx| {
            ti.set_text(current_settings.launch_args, cx);
        });
        self.env_vars_input.update(cx, |ti, cx| {
            ti.set_text(current_settings.env_vars, cx);
        });
        self.sync_preset_options(cx);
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

        // 3. Uninstall toggles reset
        let use_shared_prefix = self.session.read(cx).global_settings.use_shared_prefix;
        self.delete_game_files_toggle.update(cx, |t, cx| {
            t.checked = true;
            cx.notify();
        });
        self.delete_prefix_toggle.update(cx, |t, cx| {
            t.checked = false;
            t.set_disabled(use_shared_prefix, cx);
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

    /// Cycles focus through tabs, active tab inputs/toggles/actions, and footer buttons.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut handles: Vec<FocusHandle> = self.tab_focus_handles.to_vec();
        let tab_controls: Vec<FocusHandle> = match self.active_tab {
            GameSettingTab::General => vec![
                self.prefix_path_input.read(cx).focus_handle(cx),
            ],
            GameSettingTab::Launch => vec![
                self.executable_path_input.read(cx).focus_handle(cx),
                self.preset_dropdown.read(cx).focus_handle(cx),
                self.preset_name_input.read(cx).focus_handle(cx),
                self.launch_args_input.read(cx).focus_handle(cx),
                self.env_vars_input.read(cx).focus_handle(cx),
            ],
            GameSettingTab::Xxmi => vec![
                self.xxmi_toggle_focus.clone(),
                self.xxmi_path_input.read(cx).focus_handle(cx),
            ],
            GameSettingTab::Fps => vec![
                self.fps_unlock_toggle_focus.clone(),
                self.target_fps_input.read(cx).focus_handle(cx),
            ],
            GameSettingTab::Compat => vec![
                self.runner_dropdown.read(cx).focus_handle(cx),
                self.mangohud_toggle_focus.clone(),
                self.gamemode_toggle_focus.clone(),
                self.gamescope_toggle_focus.clone(),
                self.gamescope_args_input.read(cx).focus_handle(cx),
            ],
            GameSettingTab::Manage => vec![
                self.open_install_dir_focus.clone(),
                self.open_prefix_dir_focus.clone(),
                self.copy_url_focus.clone(),
                self.copy_raw_focus.clone(),
                self.copy_clipboard_focus.clone(),
            ],
            GameSettingTab::Uninstall => vec![
                self.delete_game_files_toggle_focus.clone(),
                self.delete_prefix_toggle_focus.clone(),
                self.ack_toggle_focus.clone(),
                self.confirm_uninstall_focus.clone(),
            ],
        };
        handles.extend(tab_controls);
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
    pub fn check_updates(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.check_game_updates().await });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast("Update & media check completed.", false),
                    Err(err) => sess.push_toast(format!("Update check failed: {err}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn verify_files(&mut self, cx: &mut Context<Self>) {
        if self.install_id.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.install_id.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.verify_install(&id).await });
        cx.spawn(async move |_, cx| {
            let res = task.await;
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast("Verification & version sync started.", false),
                    Err(err) => sess.push_toast(format!("Verification failed: {err}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_optional_package(&mut self, pkg_id: &str, cx: &mut Context<Self>) {
        if !self.selected_optional_packages.remove(pkg_id) {
            self.selected_optional_packages.insert(pkg_id.to_string());
        }
        cx.notify();
    }

    pub fn apply_optional_packages(&mut self, cx: &mut Context<Self>) {
        if self.install_id.is_empty() {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let id = self.install_id.clone();
        let packages: Vec<String> = self.selected_optional_packages.iter().cloned().collect();
        let applied_set = self.selected_optional_packages.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.update_optional_packages(&id, packages).await });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            if res.is_ok() {
                let _ = weak.update(cx, |this, cx| {
                    this.installed_optional_packages = applied_set;
                    cx.notify();
                });
            }
            session.update(cx, |sess, cx| {
                match res {
                    Ok(()) => sess.push_toast("Optional packs sync queued.", false),
                    Err(err) => sess.push_toast(format!("Failed to sync optional packs: {err}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.install_id.is_empty() {
            return;
        }

        let fps_unlock_checked = self.fps_unlock_toggle.read(cx).checked;
        let raw_fps = self.target_fps_input.read(cx).text().trim().to_string();
        let target_fps = if raw_fps.is_empty() {
            None
        } else {
            match raw_fps.parse::<u32>() {
                Ok(v) if v > 0 || !fps_unlock_checked => Some(v),
                _ => {
                    self.session.update(cx, |sess, cx| {
                        sess.push_toast("Target FPS harus berupa angka lebih dari 0.", true);
                        cx.notify();
                    });
                    return;
                }
            }
        };

        let patch = InstallSettingPatch {
            executable_path: Some(self.executable_path_input.read(cx).path(cx).to_string()),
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
            background_media_mode: Some(self.media_mode),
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
                            if let Some(ref ep) = patch.executable_path { s.executable_path = ep.clone(); }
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
                            if let Some(bg_mode) = patch.background_media_mode {
                                s.background_media_mode = bg_mode;
                            }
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

        let use_shared_prefix = self.session.read(cx).global_settings.use_shared_prefix;
        let opts = UninstallOptions {
            delete_game_files: self.delete_game_files_toggle.read(cx).checked,
            delete_prefix: if use_shared_prefix {
                false
            } else {
                self.delete_prefix_toggle.read(cx).checked
            },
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

    /// Discards unsaved edits and closes the modal returning to `ActivePopup::None`.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.is_uninstalling = false;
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

        for (tab_idx, tab) in GAME_SETTING_TABS.iter().copied().enumerate() {
            let is_selected = active_tab == tab;
            let tab_focus = &self.tab_focus_handles[tab_idx];
            let is_tab_focused = tab_focus.is_focused(window);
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

            let focused_tab_wrapper = div()
                .id(gpui::ElementId::Name(format!("tab_focus_{:?}", tab).into()))
                .track_focus(tab_focus)
                .rounded(t.radius.sm)
                .border_2()
                .border_color(if is_tab_focused {
                    t.colors.border_focus
                } else {
                    t.colors.transparent
                })
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                        this.active_tab = tab;
                        cx.notify();
                        cx.stop_propagation();
                    } else if event.keystroke.key == "right" {
                        let next_idx = (tab_idx + 1) % GAME_SETTING_TABS.len();
                        this.active_tab = GAME_SETTING_TABS[next_idx];
                        this.tab_focus_handles[next_idx].focus(window, cx);
                        this.focused_control_idx = Some(next_idx);
                        cx.notify();
                        cx.stop_propagation();
                    } else if event.keystroke.key == "left" {
                        let prev_idx = if tab_idx == 0 {
                            GAME_SETTING_TABS.len() - 1
                        } else {
                            tab_idx - 1
                        };
                        this.active_tab = GAME_SETTING_TABS[prev_idx];
                        this.tab_focus_handles[prev_idx].focus(window, cx);
                        this.focused_control_idx = Some(prev_idx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                }))
                .child(tab_btn);

            tab_bar = tab_bar.child(focused_tab_wrapper);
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
                    .child({
                        let is_video = self.media_mode == BackgroundMediaMode::Video;
                        let entity_video = cx.entity().clone();
                        let entity_image = cx.entity().clone();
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
                                            .child("Background Media Mode"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Use animated video loop (auto-fallback to image) or static image."),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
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
                                                    this.media_mode = BackgroundMediaMode::Video;
                                                    cx.notify();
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
                                                    this.media_mode = BackgroundMediaMode::Image;
                                                    cx.notify();
                                                });
                                            }),
                                    ),
                            )
                    })
            }
            GameSettingTab::Launch => {
                let selected_is_custom = self
                    .preset_dropdown
                    .read(cx)
                    .selected_item()
                    .and_then(|o| o.id.as_ref())
                    .and_then(|id| {
                        self.session
                            .read(cx)
                            .env_presets
                            .iter()
                            .find(|p| &p.id == id)
                            .map(|p| !p.builtin)
                    })
                    .unwrap_or(false);

                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        div()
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
                                    .child("Environment Preset (presets.json)"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.preset_dropdown.clone()),
                                    )
                                    .child(
                                        div().flex_shrink_0().child(
                                            Button::primary("Terapkan")
                                                .size(ButtonSize::Md)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.apply_selected_preset(cx);
                                                })),
                                        ),
                                    )
                                    .children(selected_is_custom.then(|| {
                                        div().flex_shrink_0().child(
                                            Button::secondary("Hapus")
                                                .tone(ButtonTone::Danger)
                                                .size(ButtonSize::Md)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.delete_selected_preset(cx);
                                                })),
                                        )
                                    }))
                                    .child(
                                        div().flex_shrink_0().child(
                                            Button::secondary("Buka presets.json")
                                                .size(ButtonSize::Md)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.open_presets_file(cx);
                                                })),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.preset_name_input.clone()),
                                    )
                                    .child(
                                        div().flex_shrink_0().child(
                                            Button::secondary("Simpan Preset")
                                                .size(ButtonSize::Sm)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.save_current_as_preset(cx);
                                                })),
                                        ),
                                    ),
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
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child("Game Executable Path (.exe)"),
                            )
                            .child(self.executable_path_input.clone()),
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
                            .child(focusable_toggle(
                                "gs_xxmi_toggle",
                                &self.xxmi_toggle_focus,
                                self.xxmi_toggle.clone(),
                                window,
                                cx,
                            )),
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
                            .child(focusable_toggle(
                                "gs_fps_unlock_toggle",
                                &self.fps_unlock_toggle_focus,
                                self.fps_unlock_toggle.clone(),
                                window,
                                cx,
                            )),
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
                            .child(focusable_toggle(
                                "gs_mangohud_toggle",
                                &self.mangohud_toggle_focus,
                                self.mangohud_toggle.clone(),
                                window,
                                cx,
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
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Enable GameMode (Feral)"),
                            )
                            .child(focusable_toggle(
                                "gs_gamemode_toggle",
                                &self.gamemode_toggle_focus,
                                self.gamemode_toggle.clone(),
                                window,
                                cx,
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
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child("Enable Gamescope Micro-Compositor"),
                            )
                            .child(focusable_toggle(
                                "gs_gamescope_toggle",
                                &self.gamescope_toggle_focus,
                                self.gamescope_toggle.clone(),
                                window,
                                cx,
                            )),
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

                let optional_packs_card = if self.is_loading_packs
                    || !self.available_optional_packages.is_empty()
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

                    if self.is_loading_packs {
                        packs_card = packs_card.child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child("Loading optional packs..."),
                        );
                    } else {
                        for pkg in &self.available_optional_packages {
                            let pkg_id = pkg.id.clone();
                            let is_selected = self.selected_optional_packages.contains(&pkg.id);
                            let is_installed = self.installed_optional_packages.contains(&pkg.id);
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
            GameSettingTab::Uninstall => {
                let ack_checked = self.ack_toggle.read(cx).checked;
                let can_uninstall = can_confirm_uninstall(ack_checked);
                let is_busy = self.is_uninstalling;
                let use_shared_prefix = self.session.read(cx).global_settings.use_shared_prefix;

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
                            .child(focusable_toggle(
                                "gs_delete_game_files_toggle",
                                &self.delete_game_files_toggle_focus,
                                self.delete_game_files_toggle.clone(),
                                window,
                                cx,
                            )),
                    )
                    .child({
                        let mut prefix_card = div()
                            .p(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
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
                                            .text_size(t.typography.body())
                                            .text_color(t.colors.text_primary)
                                            .child("Delete Wine / Proton Prefix"),
                                    )
                                    .child(focusable_toggle(
                                        "gs_delete_prefix_toggle",
                                        &self.delete_prefix_toggle_focus,
                                        self.delete_prefix_toggle.clone(),
                                        window,
                                        cx,
                                    )),
                            );

                        if use_shared_prefix {
                            prefix_card = prefix_card.child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.warning)
                                    .child("Shared prefix is enabled globally. Deleting the shared prefix will break other installed games, so this option is disabled."),
                            );
                        }
                        prefix_card
                    })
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
                            .child(focusable_toggle(
                                "gs_ack_toggle",
                                &self.ack_toggle_focus,
                                self.ack_toggle.clone(),
                                window,
                                cx,
                            )),
                    )
                    .child({
                        // Big Danger Action Button
                        let entity_uninstall = cx.entity().clone();
                        div()
                            .flex()
                            .justify_end()
                            .child(focusable_button(
                                "gs_confirm_uninstall_btn",
                                &self.confirm_uninstall_focus,
                                Button::new(if is_busy {
                                    "Uninstalling..."
                                } else {
                                    "Confirm Uninstall"
                                })
                                .size(ButtonSize::Md)
                                .disabled(!can_uninstall || is_busy)
                                .tone(if can_uninstall && !is_busy {
                                    ButtonTone::Danger
                                } else {
                                    ButtonTone::Ghost
                                }),
                                window,
                                cx,
                                move |_window, cx| {
                                    entity_uninstall.update(cx, |this, cx| {
                                        this.confirm_uninstall(cx);
                                    });
                                },
                            ))
                    })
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

        let entity_frame_close = cx.entity().clone();
        let entity_backdrop_close = cx.entity().clone();

        let frame = PopupFrame::new(format!("Game Settings - {}", display_name), body)
            .footer(footer)
            .max_width(t.scale.modal_wide_max_width())
            .on_close(move |_window, cx| {
                entity_frame_close.update(cx, |this, cx| {
                    this.close(cx);
                });
            });

        div()
            .id("game_settings_modal_root")
            .absolute()
            .inset_0()
            .size_full()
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
                    entity_backdrop_close.update(cx, |this, cx| {
                        this.close(cx);
                    });
                }),
            )
    }
}

/// Matches the active `env_vars` + `launch_args` back to a preset id, prioritizing presets
/// scoped to `game_id` before falling back to other presets with identical values.
pub fn match_preset_id_for_settings(
    presets: &[EnvPreset],
    game_id: &str,
    env_vars: &str,
    launch_args: &str,
) -> Option<String> {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let cur_env = norm(env_vars);
    let cur_args = norm(launch_args);

    presets
        .iter()
        .find(|p| {
            p.game_id.as_deref() == Some(game_id)
                && norm(&p.env_vars) == cur_env
                && norm(&p.launch_args) == cur_args
        })
        .or_else(|| {
            presets
                .iter()
                .find(|p| norm(&p.env_vars) == cur_env && norm(&p.launch_args) == cur_args)
        })
        .map(|p| p.id.clone())
}

#[cfg(test)]
mod tests {
    use super::match_preset_id_for_settings;
    use hyperx_domain::EnvPreset;

    #[test]
    fn match_preset_prefers_game_scoped_preset_when_env_and_args_tie() {
        let presets = vec![
            EnvPreset {
                id: "genshin".into(),
                name: "Genshin Impact".into(),
                game_id: Some("genshin".into()),
                description: String::new(),
                env_vars: "PROTONFIXES_DISABLE=1".into(),
                launch_args: String::new(),
                builtin: true,
            },
            EnvPreset {
                id: "zzz".into(),
                name: "Zenless Zone Zero".into(),
                game_id: Some("zzz".into()),
                description: String::new(),
                env_vars: "PROTONFIXES_DISABLE=1".into(),
                launch_args: String::new(),
                builtin: true,
            },
        ];

        assert_eq!(
            match_preset_id_for_settings(&presets, "zzz", "PROTONFIXES_DISABLE=1", ""),
            Some("zzz".into())
        );
        assert_eq!(
            match_preset_id_for_settings(&presets, "genshin", "PROTONFIXES_DISABLE=1", ""),
            Some("genshin".into())
        );
    }
}
