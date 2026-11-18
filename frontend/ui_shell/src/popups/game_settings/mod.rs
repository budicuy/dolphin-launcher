//! Linux GameSettings modal popup with 7 full tabs, authkey export, and gated uninstall.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Window,
    div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{
    BackgroundMediaMode, EnvPreset, GameSettingTab, InstallSettings, OptionalPackageInfo,
};
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};
use hyperx_ui_kit::modal::{ModalBackdrop, PopupFrame};
use hyperx_ui_kit::select_dropdown::SelectDropdown;
use hyperx_ui_kit::text_input::{PathInput, TextInput};
use hyperx_ui_kit::toggle_switch::ToggleSwitch;
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use super::{
    build_preset_dropdown_options, cycle_modal_focus, extract_runner_options, focusable_button,
    sync_runner_selection_index, EnvPresetOption, GAME_SETTING_TABS,
};
use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;

/// 7-tab Linux Game Settings modal view.
pub mod actions;
pub mod tabs;

pub struct GameSettingsModal {
    pub(crate) backend: Arc<dyn LauncherBackend>,
    pub(crate) navigation: Entity<NavigationEntity>,
    pub(crate) session: Entity<SessionEntity>,
    pub(crate) library: Entity<LibraryEntity>,
    pub(crate) runners: Entity<RunnersEntity>,
    pub(crate) install_id: String,
    pub(crate) active_tab: GameSettingTab,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) tab_focus_handles: [FocusHandle; 7],
    pub(crate) xxmi_toggle_focus: FocusHandle,
    pub(crate) fps_unlock_toggle_focus: FocusHandle,
    pub(crate) mangohud_toggle_focus: FocusHandle,
    pub(crate) gamemode_toggle_focus: FocusHandle,
    pub(crate) gamescope_toggle_focus: FocusHandle,
    pub(crate) open_install_dir_focus: FocusHandle,
    pub(crate) open_prefix_dir_focus: FocusHandle,
    pub(crate) copy_url_focus: FocusHandle,
    pub(crate) copy_raw_focus: FocusHandle,
    pub(crate) copy_clipboard_focus: FocusHandle,
    pub(crate) delete_game_files_toggle_focus: FocusHandle,
    pub(crate) delete_prefix_toggle_focus: FocusHandle,
    pub(crate) ack_toggle_focus: FocusHandle,
    pub(crate) confirm_uninstall_focus: FocusHandle,
    pub(crate) close_button_focus: FocusHandle,
    pub(crate) save_button_focus: FocusHandle,
    pub(crate) focused_control_idx: Option<usize>,

    // Inputs & toggles allocated once in `new()`
    pub(crate) executable_path_input: Entity<PathInput>,
    pub(crate) launch_args_input: Entity<TextInput>,
    pub(crate) env_vars_input: Entity<TextInput>,
    pub(crate) gamescope_args_input: Entity<TextInput>,
    pub(crate) target_fps_input: Entity<TextInput>,
    pub(crate) prefix_path_input: Entity<PathInput>,
    pub(crate) xxmi_path_input: Entity<PathInput>,
    pub(crate) runner_dropdown: Entity<SelectDropdown<String>>,
    pub(crate) preset_dropdown: Entity<SelectDropdown<EnvPresetOption>>,
    pub(crate) preset_name_input: Entity<TextInput>,

    pub(crate) mangohud_toggle: Entity<ToggleSwitch>,
    pub(crate) gamemode_toggle: Entity<ToggleSwitch>,
    pub(crate) gamescope_toggle: Entity<ToggleSwitch>,
    pub(crate) fps_unlock_toggle: Entity<ToggleSwitch>,
    pub(crate) xxmi_toggle: Entity<ToggleSwitch>,

    // Uninstall tab confirmation controls
    pub(crate) delete_game_files_toggle: Entity<ToggleSwitch>,
    pub(crate) delete_prefix_toggle: Entity<ToggleSwitch>,
    pub(crate) ack_toggle: Entity<ToggleSwitch>,
    pub(crate) is_uninstalling: bool,
    pub(crate) media_mode: BackgroundMediaMode,
    pub(crate) available_optional_packages: Vec<OptionalPackageInfo>,
    pub(crate) selected_optional_packages: HashSet<String>,
    pub(crate) installed_optional_packages: HashSet<String>,
    pub(crate) is_loading_packs: bool,
    pub(crate) packs_generation: u64,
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
                self.render_general_tab(&t, &install_id, &display_name, &installed_version, cx)
            }
            GameSettingTab::Launch => self.render_launch_tab(&t, cx),
            GameSettingTab::Xxmi => self.render_xxmi_tab(&t, window, cx),
            GameSettingTab::Fps => self.render_fps_tab(&t, window, cx),
            GameSettingTab::Compat => self.render_compat_tab(&t, window, cx),
            GameSettingTab::Manage => self.render_manage_tab(&t, window, cx),
            GameSettingTab::Uninstall => self.render_uninstall_tab(&t, window, cx),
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
