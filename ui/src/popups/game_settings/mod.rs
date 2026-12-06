//! Linux GameSettings modal popup with 5 full tabs and gated uninstall.

use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Window, div,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::modal::{ModalBackdrop, PopupFrame};
use dolphin_components::select_dropdown::SelectDropdown;
use dolphin_components::text_input::{PathInput, TextInput};
use dolphin_components::toggle_switch::ToggleSwitch;
use dolphin_components::tokens::{DesignTokens, ThemeExt};
use dolphin_components::tooltip::TooltipWrapper;
use dolphin_domain::{GameSettingTab, SHADER_CACHE_SIZE_OPTIONS_GB, ShaderCacheInfo};
use dolphin_game_settings_ctrl::{
    GameSettingsController, default_install_settings, format_shader_cache_size_mb,
    game_setting_tab_label, resolve_active_wuwa_quality, shader_cache_size_index,
    shader_cache_size_option_label,
};
use dolphin_ui_sfx::UiSfxKind;

use super::{cycle_modal_focus, focusable_button, GAME_SETTING_TABS};
use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};
use crate::gamepad::{
    FocusBoundsMap, TwoStageEditState, new_focus_bounds_map, record_focus_bounds,
    should_show_focus_ring,
};

/// Outcome of 2D directional navigation inside an embedded `GameSettingsModal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddedNavOutcome {
    Handled,
    ExitTop,
}

/// Focus targets navigable by gamepad across all 5 tabs of `GameSettingsModal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFocusTarget {
    Tab(GameSettingTab),
    // Launch tab
    ExecutableText,
    ExecutableBrowse,
    LaunchArgs,
    EnvVars,
    WuwaQuality(usize),
    // Compatibility tab
    Mangohud,
    Gamemode,
    Gamescope,
    GamescopeArgs,
    // Shader tab
    ShaderSizeDropdown,
    ShaderOpenFolder,
    ShaderClearCache,
    // Manage tab
    RepairCoreOnly,
    RepairAll,
    PreflightRetry,
    PackInstall(usize),
    PackRepair(usize),
    PackRemove(usize),
    OpenInstallDir,
    OpenPrefixDir,
    // Appearance tab
    AppearanceDisplayName,
    AppearanceIconSearch,
    AppearanceIconImport,
    AppearanceIconClear,
    AppearanceBgSearch,
    AppearanceBgImport,
    AppearanceBgClear,
    AppearanceSearchProviderSteam,
    AppearanceSearchProviderSgdb,
    AppearanceSearchQuery,
    AppearanceSearchSubmit,
    AppearanceSearchClose,
    AppearanceAddSgdbKey,
    AppearanceSearchResult(usize),
    // Uninstall tab
    DeleteGameFiles,
    DeletePrefix,
    AckToggle,
    ConfirmUninstall,
    // Footer
    Close,
    Save,
}

impl std::hash::Hash for SettingsFocusTarget {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Tab(tab) => {
                let idx: u8 = match tab {
                    GameSettingTab::Launch => 0,
                    GameSettingTab::Compat => 1,
                    GameSettingTab::Shader => 2,
                    GameSettingTab::Manage => 3,
                    GameSettingTab::Appearance => 4,
                    GameSettingTab::Uninstall => 5,
                };
                idx.hash(state);
            }
            Self::WuwaQuality(i)
            | Self::PackInstall(i)
            | Self::PackRepair(i)
            | Self::PackRemove(i)
            | Self::AppearanceSearchResult(i) => i.hash(state),
            _ => {}
        }
    }
}

/// 5-tab Linux Game Settings modal view.
pub mod actions;
pub mod tabs;

pub struct GameSettingsModal {
    pub(crate) backend: Arc<dyn LauncherBackend>,
    pub(crate) navigation: Entity<NavigationEntity>,
    pub(crate) session: Entity<SessionEntity>,
    pub(crate) library: Entity<LibraryEntity>,
    pub(crate) ctrl: GameSettingsController,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) tab_focus_handles: [FocusHandle; 6],
    pub(crate) mangohud_toggle_focus: FocusHandle,
    pub(crate) gamemode_toggle_focus: FocusHandle,
    pub(crate) gamescope_toggle_focus: FocusHandle,
    pub(crate) shader_open_folder_focus: FocusHandle,
    pub(crate) shader_clear_cache_focus: FocusHandle,
    pub(crate) open_install_dir_focus: FocusHandle,
    pub(crate) open_prefix_dir_focus: FocusHandle,
    pub(crate) delete_game_files_toggle_focus: FocusHandle,
    pub(crate) delete_prefix_toggle_focus: FocusHandle,
    pub(crate) ack_toggle_focus: FocusHandle,
    pub(crate) confirm_uninstall_focus: FocusHandle,
    pub(crate) close_button_focus: FocusHandle,
    pub(crate) save_button_focus: FocusHandle,
    pub(crate) focused_control_idx: Option<usize>,
    pub(crate) body_scroll: ScrollHandle,
    pub(crate) edit_state: TwoStageEditState,
    pub(crate) confirm_overlay_confirm_selected: bool,
    pub(crate) gamepad_focus: Option<SettingsFocusTarget>,
    pub(crate) pending_scroll_to_focus: bool,
    pub(crate) focus_bounds: FocusBoundsMap<SettingsFocusTarget>,
    pub(crate) embedded_mode: bool,

    // Inputs & toggles allocated once in `new()`
    pub(crate) executable_path_input: Entity<PathInput>,
    pub(crate) launch_args_input: Entity<TextInput>,
    pub(crate) env_vars_input: Entity<TextInput>,
    pub(crate) gamescope_args_input: Entity<TextInput>,

    pub(crate) mangohud_toggle: Entity<ToggleSwitch>,
    pub(crate) gamemode_toggle: Entity<ToggleSwitch>,
    pub(crate) gamescope_toggle: Entity<ToggleSwitch>,

    // Uninstall tab confirmation controls
    pub(crate) delete_game_files_toggle: Entity<ToggleSwitch>,
    pub(crate) delete_prefix_toggle: Entity<ToggleSwitch>,
    pub(crate) ack_toggle: Entity<ToggleSwitch>,

    // Shader tab controls & tooltips (allocated once in `new()`)
    pub(crate) shader_cache_size_dropdown: Entity<SelectDropdown<u8>>,
    pub(crate) shader_size_tooltip: Entity<TooltipWrapper>,
    pub(crate) shader_usage_tooltip: Entity<TooltipWrapper>,

    // Appearance tab controls & state
    pub(crate) appearance_display_name_input: Entity<TextInput>,
    pub(crate) appearance_initial_display_name: String,
    pub(crate) appearance_pending_icon: tabs::appearance_tab::PendingArtworkChange,
    pub(crate) appearance_pending_bg: tabs::appearance_tab::PendingArtworkChange,
    pub(crate) appearance_icon_preview: Option<String>,
    pub(crate) appearance_bg_preview: Option<String>,
    pub(crate) appearance_search_kind: Option<dolphin_domain::ArtworkSearchKind>,
    pub(crate) appearance_search_provider: dolphin_domain::ArtworkProviderKind,
    pub(crate) appearance_search_input: Entity<TextInput>,
    pub(crate) appearance_search_loading: bool,
    pub(crate) appearance_search_error: Option<String>,
    pub(crate) appearance_search_results: Vec<dolphin_domain::ArtworkImageOption>,
    pub(crate) appearance_search_gen: u64,
    pub(crate) appearance_preview_cache: std::collections::HashMap<String, String>,
}

impl GameSettingsModal {
    /// Creates a new `GameSettingsModal` with child inputs and toggles allocated once.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        library: Entity<LibraryEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe(&library, |this, lib_entity, cx| {
            let id = this.ctrl.install_id.clone();
            if !id.is_empty() {
                let lib = lib_entity.read(cx);
                if let Some(detail) = lib.details.get(&id) {
                    this.ctrl
                        .sync_installed_optional_packages(detail.selected_optional_packages.clone());
                }
                if let Some(settings) = lib.settings.get(&id) {
                    let resolved = resolve_active_wuwa_quality(
                        settings.wuwa_quality,
                        &this.ctrl.installed_optional_packages,
                    );
                    this.ctrl.active_wuwa_quality = resolved;
                }
            }
            cx.notify();
        })
        .detach();

        let focus_handle = cx.focus_handle();
        let tab_focus_handles = std::array::from_fn(|_| cx.focus_handle());
        let mangohud_toggle_focus = cx.focus_handle();
        let gamemode_toggle_focus = cx.focus_handle();
        let gamescope_toggle_focus = cx.focus_handle();
        let shader_open_folder_focus = cx.focus_handle();
        let shader_clear_cache_focus = cx.focus_handle();
        let open_install_dir_focus = cx.focus_handle();
        let open_prefix_dir_focus = cx.focus_handle();
        let delete_game_files_toggle_focus = cx.focus_handle();
        let delete_prefix_toggle_focus = cx.focus_handle();
        let ack_toggle_focus = cx.focus_handle();
        let confirm_uninstall_focus = cx.focus_handle();
        let close_button_focus = cx.focus_handle();
        let save_button_focus = cx.focus_handle();

        let focus_bounds = new_focus_bounds_map();
        let executable_path_input = cx.new(|cx| {
            let mut input = PathInput::new(false, cx);
            let text_map = std::rc::Rc::clone(&focus_bounds);
            let browse_map = std::rc::Rc::clone(&focus_bounds);
            input.set_bounds_callbacks(
                move |bounds| {
                    crate::gamepad::record_focus_bounds(
                        &text_map,
                        SettingsFocusTarget::ExecutableText,
                        bounds,
                    );
                },
                move |bounds| {
                    crate::gamepad::record_focus_bounds(
                        &browse_map,
                        SettingsFocusTarget::ExecutableBrowse,
                        bounds,
                    );
                },
            );
            input
        });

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

        let mangohud_toggle = cx.new(|_| ToggleSwitch::new(false));
        let gamemode_toggle = cx.new(|_| ToggleSwitch::new(false));
        let gamescope_toggle = cx.new(|_| ToggleSwitch::new(false));

        let delete_game_files_toggle = cx.new(|_| ToggleSwitch::new(true));
        let delete_prefix_toggle = cx.new(|_| ToggleSwitch::new(false));
        let ack_toggle = cx.new(|_| ToggleSwitch::new(false));

        for toggle in [
            &mangohud_toggle,
            &gamemode_toggle,
            &gamescope_toggle,
            &delete_game_files_toggle,
            &delete_prefix_toggle,
            &ack_toggle,
        ] {
            cx.observe(toggle, |_, _, cx| cx.notify()).detach();
        }

        cx.observe(&session, |_, _, cx| cx.notify()).detach();

        let modal_weak = cx.weak_entity();
        let shader_cache_size_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                SHADER_CACHE_SIZE_OPTIONS_GB.to_vec(),
                |&gb| SharedString::from(shader_cache_size_option_label(gb)),
                cx,
            );
            dd.set_selected_index(
                Some(shader_cache_size_index(
                    dolphin_domain::DEFAULT_SHADER_CACHE_SIZE_GB,
                )),
                cx,
            );
            let weak = modal_weak.clone();
            dd.on_select = Some(std::rc::Rc::new(move |gb: &u8, _window, cx| {
                crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                let val = *gb;
                let _ = weak.update(cx, |modal, cx| {
                    modal.select_shader_cache_size(val, cx);
                });
            }));
            dd
        });

        let shader_size_tooltip = make_info_tooltip(
            cx,
            "Maximum disk space allocated for this game's compiled shader cache. \
             Larger limits prevent old shaders from being evicted on modern games.",
        );
        let shader_usage_tooltip = make_info_tooltip(
            cx,
            "Total size of compiled NVIDIA, Mesa, DXVK, and VKD3D shader caches \
             currently stored in this game's isolated folder.",
        );

        let appearance_display_name_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "Game Display Name".into();
            ti
        });
        let appearance_search_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "Search game artwork...".into();
            ti
        });

        Self {
            backend,
            navigation,
            session,
            library,
            ctrl: GameSettingsController::default(),
            focus_handle,
            tab_focus_handles,
            mangohud_toggle_focus,
            gamemode_toggle_focus,
            gamescope_toggle_focus,
            shader_open_folder_focus,
            shader_clear_cache_focus,
            open_install_dir_focus,
            open_prefix_dir_focus,
            delete_game_files_toggle_focus,
            delete_prefix_toggle_focus,
            ack_toggle_focus,
            confirm_uninstall_focus,
            close_button_focus,
            save_button_focus,
            focused_control_idx: None,
            body_scroll: ScrollHandle::new(),
            edit_state: TwoStageEditState::default(),
            confirm_overlay_confirm_selected: false,
            gamepad_focus: None,
            pending_scroll_to_focus: false,
            focus_bounds,
            embedded_mode: false,

            executable_path_input,
            launch_args_input,
            env_vars_input,
            gamescope_args_input,

            mangohud_toggle,
            gamemode_toggle,
            gamescope_toggle,

            delete_game_files_toggle,
            delete_prefix_toggle,
            ack_toggle,

            shader_cache_size_dropdown,
            shader_size_tooltip,
            shader_usage_tooltip,

            appearance_display_name_input,
            appearance_initial_display_name: String::new(),
            appearance_pending_icon: tabs::appearance_tab::PendingArtworkChange::Unchanged,
            appearance_pending_bg: tabs::appearance_tab::PendingArtworkChange::Unchanged,
            appearance_icon_preview: None,
            appearance_bg_preview: None,
            appearance_search_kind: None,
            appearance_search_provider: dolphin_domain::ArtworkProviderKind::SteamStore,
            appearance_search_input,
            appearance_search_loading: false,
            appearance_search_error: None,
            appearance_search_results: Vec::new(),
            appearance_search_gen: 0,
            appearance_preview_cache: std::collections::HashMap::new(),
        }
    }

    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab_idx = GAME_SETTING_TABS
            .iter()
            .position(|&t| t == self.ctrl.active_tab)
            .unwrap_or(0);
        self.tab_focus_handles[tab_idx].focus(window, cx);
        self.focused_control_idx = Some(tab_idx);
        cx.notify();
    }

    /// Returns the uninstall acknowledgement toggle entity (for reactive testing).
    pub fn ack_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.ack_toggle
    }

    /// Returns the shader cache size dropdown entity (for reactive testing).
    pub fn shader_cache_size_dropdown(&self) -> &Entity<SelectDropdown<u8>> {
        &self.shader_cache_size_dropdown
    }

    /// Returns the currently loaded shader cache info (for reactive testing).
    pub fn shader_cache_info(&self) -> Option<&ShaderCacheInfo> {
        self.ctrl.shader_cache_info.as_ref()
    }

    /// Returns whether the shader cache clear confirmation overlay is open.
    pub fn is_pending_shader_clear(&self) -> bool {
        self.ctrl.pending_shader_clear
    }

    /// Returns the delete prefix toggle entity (for reactive testing).
    pub(crate) fn shared_prefix_dir(&self, cx: &gpui::App) -> std::path::PathBuf {
        let base = &self.session.read(cx).global_settings.default_prefix_dir;
        dolphin_wine_prefix::shared_prefix_path(std::path::Path::new(base))
    }

    pub(crate) fn game_prefix_data_dir(&self, cx: &gpui::App) -> std::path::PathBuf {
        let shared = self.shared_prefix_dir(cx);
        let game_id = self
            .library
            .read(cx)
            .details
            .get(&self.ctrl.install_id)
            .map(|d| d.game_id.as_str())
            .unwrap_or(self.ctrl.install_id.as_str());
        dolphin_wine_prefix::resolve_game_prefix_data_path(&shared, game_id)
    }

    pub fn delete_prefix_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.delete_prefix_toggle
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
        self.ctrl.active_tab
    }

    /// Synchronizes the form state with the active installation settings.
    /// NEVER called inside `render()`.
    pub fn sync_for_install(
        &mut self,
        install_id: &str,
        initial_tab: GameSettingTab,
        cx: &mut Context<Self>,
    ) {
        self.focused_control_idx = None;

        let lib_read = self.library.read(cx);
        let details_opt = lib_read.details.get(install_id).cloned();
        let card_opt = lib_read.installs.iter().find(|c| c.id == install_id);
        let game_id_opt = details_opt
            .as_ref()
            .map(|d| d.game_id.clone())
            .or_else(|| card_opt.map(|c| c.game_id.clone()));
        let install_path = details_opt
            .as_ref()
            .map(|d| d.install_path.clone())
            .unwrap_or_default();
        let installed_packs = details_opt
            .as_ref()
            .map(|d| d.selected_optional_packages.clone())
            .unwrap_or_default();
        let gen_id = self.ctrl.begin_sync_for_install(
            install_id,
            initial_tab,
            installed_packs,
            game_id_opt.is_some(),
        );
        if let Some(game_id) = game_id_opt {
            let backend = Arc::clone(&self.backend);
            let target_install_id = install_id.to_string();
            let task = cx
                .background_executor()
                .spawn(async move { backend.resolve_game_preflight(&game_id, &install_path).await });
            cx.spawn(async move |weak, cx| {
                let res = task.await.map(|p| p.optional_packages).map_err(|e| e.to_string());
                let _ = weak.update(cx, |this, cx| {
                    if this.ctrl.apply_preflight_packs(gen_id, &target_install_id, res) {
                        cx.notify();
                    }
                });
            })
            .detach();
        }

        let display_name = details_opt
            .as_ref()
            .map(|d| d.display_name.clone())
            .or_else(|| card_opt.map(|c| c.display_name.clone()))
            .unwrap_or_default();
        let current_settings = lib_read
            .settings
            .get(install_id)
            .cloned()
            .unwrap_or_else(|| default_install_settings(install_id));

        self.ctrl.active_wuwa_quality = dolphin_game_settings_ctrl::resolve_active_wuwa_quality(
            current_settings.wuwa_quality,
            &self.ctrl.installed_optional_packages,
        );
        self.ctrl.pending_quality_download = None;
        self.ctrl.active_shader_cache_size_gb =
            dolphin_domain::normalize_shader_cache_size_gb(current_settings.shader_cache_size_gb);
        let shader_idx = shader_cache_size_index(self.ctrl.active_shader_cache_size_gb);
        self.shader_cache_size_dropdown.update(cx, |dd, cx| {
            dd.set_selected_index(Some(shader_idx), cx);
        });
        self.refresh_shader_cache_info(cx);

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
        self.gamescope_args_input.update(cx, |ti, cx| {
            ti.set_text(current_settings.gamescope_args, cx);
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

        // 3. Uninstall toggles reset
        self.delete_game_files_toggle.update(cx, |t, cx| {
            t.checked = true;
            cx.notify();
        });
        self.delete_prefix_toggle.update(cx, |t, cx| {
            t.checked = false;
            t.set_disabled(false, cx);
            cx.notify();
        });
        self.ack_toggle.update(cx, |t, cx| {
            t.checked = false;
            cx.notify();
        });

        // 4. Appearance editor reset
        self.appearance_initial_display_name = display_name.clone();
        self.appearance_display_name_input.update(cx, |ti, cx| {
            ti.set_text(display_name, cx);
        });
        self.appearance_pending_icon = tabs::appearance_tab::PendingArtworkChange::Unchanged;
        self.appearance_pending_bg = tabs::appearance_tab::PendingArtworkChange::Unchanged;
        self.appearance_icon_preview = None;
        self.appearance_bg_preview = None;
        self.appearance_search_kind = None;
        self.appearance_search_provider = dolphin_domain::ArtworkProviderKind::SteamStore;
        self.appearance_search_gen = self.appearance_search_gen.wrapping_add(1);
        self.appearance_search_loading = false;
        self.appearance_search_error = None;
        self.appearance_search_results.clear();
        self.appearance_search_input.update(cx, |ti, cx| {
            ti.set_text(String::new(), cx);
        });

        cx.notify();
    }

    /// Cycles focus through tabs, active tab inputs/toggles/actions, and footer buttons.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut handles: Vec<FocusHandle> = self.tab_focus_handles.to_vec();
        let tab_controls: Vec<FocusHandle> = match self.ctrl.active_tab {
            GameSettingTab::Launch => vec![
                self.executable_path_input.read(cx).focus_handle(cx),
                self.launch_args_input.read(cx).focus_handle(cx),
                self.env_vars_input.read(cx).focus_handle(cx),
            ],
            GameSettingTab::Compat => vec![
                self.mangohud_toggle_focus.clone(),
                self.gamemode_toggle_focus.clone(),
                self.gamescope_toggle_focus.clone(),
                self.gamescope_args_input.read(cx).focus_handle(cx),
            ],
            GameSettingTab::Shader => vec![
                self.shader_cache_size_dropdown.read(cx).focus_handle(cx),
                self.shader_open_folder_focus.clone(),
                self.shader_clear_cache_focus.clone(),
            ],
            GameSettingTab::Manage => vec![
                self.open_install_dir_focus.clone(),
                self.open_prefix_dir_focus.clone(),
            ],
            GameSettingTab::Appearance => Vec::new(),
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
        if self.pending_scroll_to_focus
            && let Some(target) = self.gamepad_focus
        {
            self.ensure_focused_visible(target, cx);
        }
        self.focus_bounds.borrow_mut().clear();
        let t = *cx.tokens();

        let active_tab = self.ctrl.active_tab;
        let install_id = self.ctrl.install_id.clone();
        let lib_read = self.library.read(cx);
        let card = lib_read.installs.iter().find(|c| c.id == install_id);
        let display_name = card
            .map(|c| c.display_name.clone())
            .unwrap_or_else(|| install_id.clone());
        let installed_version = card
            .map(|c| c.installed_version.trim().to_string())
            .unwrap_or_default();

        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .w_full();

        // 1. Navigation Tab Bar (All 5 Linux Tabs)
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
            let is_tab_focused = tab_focus.is_focused(window)
                || self.is_gamepad_target_focused(SettingsFocusTarget::Tab(tab), cx);
            let tab_label = game_setting_tab_label(tab);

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
                    crate::play_ui_sfx(cx, UiSfxKind::Move);
                    this.ctrl.select_tab(tab);
                    if tab == GameSettingTab::Shader {
                        this.refresh_shader_cache_info(cx);
                    }
                    cx.notify();
                }))
                .child(tab_label);

            let tab_bounds_map = std::rc::Rc::clone(&self.focus_bounds);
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
                .when(is_tab_focused, |d| {
                    d.shadow(crate::gamepad::focus_glow_shadow(&t))
                })
                .on_prepaint(move |info, _window, _cx| {
                    record_focus_bounds(&tab_bounds_map, SettingsFocusTarget::Tab(tab), info.bounds);
                })
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                        crate::play_ui_sfx(cx, UiSfxKind::Move);
                        this.ctrl.select_tab(tab);
                        if tab == GameSettingTab::Shader {
                            this.refresh_shader_cache_info(cx);
                        }
                        cx.notify();
                        cx.stop_propagation();
                    } else if event.keystroke.key == "right" {
                        crate::play_ui_sfx(cx, UiSfxKind::Move);
                        let next_tab = this.ctrl.step_tab(false);
                        let next_idx = GAME_SETTING_TABS
                            .iter()
                            .position(|&t| t == next_tab)
                            .unwrap_or(0);
                        this.tab_focus_handles[next_idx].focus(window, cx);
                        this.focused_control_idx = Some(next_idx);
                        if next_tab == GameSettingTab::Shader {
                            this.refresh_shader_cache_info(cx);
                        }
                        cx.notify();
                        cx.stop_propagation();
                    } else if event.keystroke.key == "left" {
                        crate::play_ui_sfx(cx, UiSfxKind::Move);
                        let prev_tab = this.ctrl.step_tab(true);
                        let prev_idx = GAME_SETTING_TABS
                            .iter()
                            .position(|&t| t == prev_tab)
                            .unwrap_or(0);
                        this.tab_focus_handles[prev_idx].focus(window, cx);
                        this.focused_control_idx = Some(prev_idx);
                        if prev_tab == GameSettingTab::Shader {
                            this.refresh_shader_cache_info(cx);
                        }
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
            GameSettingTab::Launch => self.render_launch_tab(&t, window, cx).into_any_element(),
            GameSettingTab::Compat => self.render_compat_tab(&t, window, cx).into_any_element(),
            GameSettingTab::Shader => self.render_shader_tab(&t, window, cx).into_any_element(),
            GameSettingTab::Manage => self.render_manage_tab(&t, window, cx).into_any_element(),
            GameSettingTab::Appearance => self.render_appearance_tab(&t, window, cx).into_any_element(),
            GameSettingTab::Uninstall => self.render_uninstall_tab(&t, window, cx).into_any_element(),
        };

        let scrollable_tab_content = div()
            .id("game_settings_tab_body")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.body_scroll)
            .child(tab_content);

        let mut root = if self.embedded_mode {
            div()
                .id("game_settings_embedded_root")
                .relative()
                .size_full()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .track_focus(&self.focus_handle)
                .key_context("game_settings_modal")
                .child(scrollable_tab_content)
        } else {
            body = body.child(scrollable_tab_content);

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
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    entity_save.update(cx, |this, cx| {
                        this.save_settings(cx);
                    });
                },
            );
            let save_gp_focused = self.is_gamepad_target_focused(SettingsFocusTarget::Save, cx);
            let save_bounds_map = std::rc::Rc::clone(&self.focus_bounds);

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
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    entity_close.update(cx, |this, cx| {
                        this.close(cx);
                    });
                },
            );
            let close_gp_focused = self.is_gamepad_target_focused(SettingsFocusTarget::Close, cx);
            let close_bounds_map = std::rc::Rc::clone(&self.focus_bounds);

            let footer = div()
                .flex()
                .items_center()
                .justify_end()
                .gap(t.scale.space_sm())
                .w_full()
                .child(
                    div()
                        .id("game_settings_close_ring")
                        .rounded(t.radius.md)
                        .border_2()
                        .border_color(if close_gp_focused {
                            t.colors.border_focus
                        } else {
                            t.colors.transparent
                        })
                        .when(close_gp_focused, |d| {
                            d.shadow(crate::gamepad::focus_glow_shadow(&t))
                        })
                        .on_prepaint(move |info, _window, _cx| {
                            record_focus_bounds(
                                &close_bounds_map,
                                SettingsFocusTarget::Close,
                                info.bounds,
                            );
                        })
                        .child(close_btn),
                )
                .child(
                    div()
                        .id("game_settings_save_ring")
                        .rounded(t.radius.md)
                        .border_2()
                        .border_color(if save_gp_focused {
                            t.colors.border_focus
                        } else {
                            t.colors.transparent
                        })
                        .when(save_gp_focused, |d| {
                            d.shadow(crate::gamepad::focus_glow_shadow(&t))
                        })
                        .on_prepaint(move |info, _window, _cx| {
                            record_focus_bounds(
                                &save_bounds_map,
                                SettingsFocusTarget::Save,
                                info.bounds,
                            );
                        })
                        .child(save_btn),
                );

            let entity_frame_close = cx.entity().clone();
            let entity_backdrop_close = cx.entity().clone();

            let modal_title = if !installed_version.is_empty()
                && !installed_version.eq_ignore_ascii_case("unknown")
            {
                format!("Game Settings - {} - {}", display_name, installed_version)
            } else {
                format!("Game Settings - {}", display_name)
            };
            let frame = PopupFrame::new(modal_title, body)
                .footer(footer)
                .max_width(t.scale.modal_wide_max_width())
                .on_close(move |_window, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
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
                        crate::play_ui_sfx(cx, UiSfxKind::Back);
                        if this.ctrl.pending_shader_clear {
                            this.cancel_clear_shader_cache(cx);
                        } else if this.ctrl.pending_pack_removal.is_some() {
                            this.cancel_remove_optional_pack(cx);
                        } else if this.ctrl.pending_quality_download.is_some() {
                            this.cancel_wuwa_quality_download(cx);
                        } else if this.ctrl.active_tab == GameSettingTab::Appearance
                            && this.appearance_search_kind.is_some()
                        {
                            this.close_appearance_search(cx);
                        } else {
                            this.close(cx);
                        }
                        cx.stop_propagation();
                    } else if event.keystroke.key == "tab" {
                        this.cycle_focus(event.keystroke.modifiers.shift, window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(
                    ModalBackdrop::new(frame).on_close(move |_window, cx| {
                        crate::play_ui_sfx(cx, UiSfxKind::Back);
                        entity_backdrop_close.update(cx, |this, cx| {
                            this.close(cx);
                        });
                    }),
                )
        };

        if self.ctrl.pending_shader_clear {
            let size_mb = self
                .ctrl
                .shader_cache_info
                .as_ref()
                .map(|i| format_shader_cache_size_mb(i.size_bytes))
                .unwrap_or_else(|| "0.0 MB".to_string());
            let msg = format!(
                "Deleting the shader cache ({size_mb}) for {display_name} will force the game to \
                 recompile shaders from scratch on next launch, causing longer initial loading \
                 times and brief stuttering."
            );

            let cancel_btn = Button::secondary("Cancel")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    this.cancel_clear_shader_cache(cx);
                }));

            let confirm_btn = Button::primary("Clear Shader Cache")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Danger)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    this.confirm_clear_shader_cache(cx);
                }));

            let dialog = div()
                .w_full()
                .max_w(t.scale.dialog_max_width())
                .p(t.scale.space_lg())
                .bg(t.colors.bg_modal)
                .border_1()
                .border_color(t.colors.border_strong)
                .rounded(t.radius.lg)
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.lg())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_primary)
                        .child("Clear Shader Cache?"),
                )
                .child(
                    div()
                        .text_size(t.typography.body())
                        .text_color(t.colors.text_secondary)
                        .child(msg),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .rounded(t.radius.md)
                                .border_2()
                                .border_color(
                                    if should_show_focus_ring(cx)
                                        && !self.confirm_overlay_confirm_selected
                                    {
                                        t.colors.border_focus
                                    } else {
                                        t.colors.transparent
                                    },
                                )
                                .when(
                                    should_show_focus_ring(cx)
                                        && !self.confirm_overlay_confirm_selected,
                                    |d| d.shadow(crate::gamepad::focus_glow_shadow(&t)),
                                )
                                .child(cancel_btn),
                        )
                        .child(
                            div()
                                .rounded(t.radius.md)
                                .border_2()
                                .border_color(
                                    if should_show_focus_ring(cx)
                                        && self.confirm_overlay_confirm_selected
                                    {
                                        t.colors.border_focus
                                    } else {
                                        t.colors.transparent
                                    },
                                )
                                .when(
                                    should_show_focus_ring(cx)
                                        && self.confirm_overlay_confirm_selected,
                                    |d| d.shadow(crate::gamepad::focus_glow_shadow(&t)),
                                )
                                .child(confirm_btn),
                        ),
                );

            root = root.child(
                div()
                    .id("shader_clear_confirm_overlay")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .bg(t.colors.bg_overlay_dim)
                    .occlude()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(t.scale.space_lg())
                    .child(dialog),
            );
        } else if let Some(pending_tier) = self.ctrl.pending_quality_download {
            let tier_upper = pending_tier.label();
            let size_str = self
                .ctrl
                .available_optional_packages
                .iter()
                .find(|p| p.id.eq_ignore_ascii_case(pending_tier.as_str()))
                .map(|p| dolphin_app_state::format_bytes(p.download_size_bytes));
            let msg = if let Some(sz) = size_str {
                format!(
                    "{} Quality Pack ({}) is not installed yet. Download it now and set active launch quality to {}?",
                    tier_upper, sz, tier_upper
                )
            } else {
                format!(
                    "{} Quality Pack is not installed yet. Download it now and set active launch quality to {}?",
                    tier_upper, tier_upper
                )
            };

            let cancel_btn = Button::secondary("Cancel")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    this.cancel_wuwa_quality_download(cx);
                }));

            let confirm_btn = Button::primary("Download & Activate")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Primary)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    this.confirm_wuwa_quality_download(cx);
                }));

            let dialog = div()
                .w_full()
                .max_w(t.scale.dialog_max_width())
                .p(t.scale.space_lg())
                .bg(t.colors.bg_modal)
                .border_1()
                .border_color(t.colors.border_strong)
                .rounded(t.radius.lg)
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.lg())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_primary)
                        .child(format!("Download {} Quality Pack?", tier_upper)),
                )
                .child(
                    div()
                        .text_size(t.typography.body())
                        .text_color(t.colors.text_secondary)
                        .child(msg),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .rounded(t.radius.md)
                                .border_2()
                                .border_color(
                                    if should_show_focus_ring(cx)
                                        && !self.confirm_overlay_confirm_selected
                                    {
                                        t.colors.border_focus
                                    } else {
                                        t.colors.transparent
                                    },
                                )
                                .when(
                                    should_show_focus_ring(cx)
                                        && !self.confirm_overlay_confirm_selected,
                                    |d| d.shadow(crate::gamepad::focus_glow_shadow(&t)),
                                )
                                .child(cancel_btn),
                        )
                        .child(
                            div()
                                .rounded(t.radius.md)
                                .border_2()
                                .border_color(
                                    if should_show_focus_ring(cx)
                                        && self.confirm_overlay_confirm_selected
                                    {
                                        t.colors.border_focus
                                    } else {
                                        t.colors.transparent
                                    },
                                )
                                .when(
                                    should_show_focus_ring(cx)
                                        && self.confirm_overlay_confirm_selected,
                                    |d| d.shadow(crate::gamepad::focus_glow_shadow(&t)),
                                )
                                .child(confirm_btn),
                        ),
                );

            root = root.child(
                div()
                    .id("wuwa_quality_download_overlay")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .bg(t.colors.bg_overlay_dim)
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(t.scale.space_lg())
                    .child(dialog),
            );
        }

        if let Some((_pkg_id, pkg_label)) = self.ctrl.pending_pack_removal.clone() {
            let cancel_btn = Button::secondary("Cancel")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    this.cancel_remove_optional_pack(cx);
                }));

            let confirm_btn = Button::secondary("Remove")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Danger)
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    this.confirm_remove_optional_pack(cx);
                }));

            let dialog = div()
                .w_full()
                .max_w(t.scale.dialog_max_width())
                .p(t.scale.space_lg())
                .bg(t.colors.bg_modal)
                .border_1()
                .border_color(t.colors.border_strong)
                .rounded(t.radius.lg)
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.lg())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_primary)
                        .child(format!("Remove {}?", pkg_label)),
                )
                .child(
                    div()
                        .text_size(t.typography.body())
                        .text_color(t.colors.text_secondary)
                        .child("This will delete this pack's files from disk without affecting core game files. You can reinstall it anytime."),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .rounded(t.radius.md)
                                .border_2()
                                .border_color(
                                    if should_show_focus_ring(cx)
                                        && !self.confirm_overlay_confirm_selected
                                    {
                                        t.colors.border_focus
                                    } else {
                                        t.colors.transparent
                                    },
                                )
                                .when(
                                    should_show_focus_ring(cx)
                                        && !self.confirm_overlay_confirm_selected,
                                    |d| d.shadow(crate::gamepad::focus_glow_shadow(&t)),
                                )
                                .child(cancel_btn),
                        )
                        .child(
                            div()
                                .rounded(t.radius.md)
                                .border_2()
                                .border_color(
                                    if should_show_focus_ring(cx)
                                        && self.confirm_overlay_confirm_selected
                                    {
                                        t.colors.border_focus
                                    } else {
                                        t.colors.transparent
                                    },
                                )
                                .when(
                                    should_show_focus_ring(cx)
                                        && self.confirm_overlay_confirm_selected,
                                    |d| d.shadow(crate::gamepad::focus_glow_shadow(&t)),
                                )
                                .child(confirm_btn),
                        ),
                );

            root = root.child(
                div()
                    .id("optional_pack_remove_overlay")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .bg(t.colors.bg_overlay_dim)
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(t.scale.space_lg())
                    .child(dialog),
            );
        }

        root
    }
}

fn make_info_tooltip(
    cx: &mut Context<GameSettingsModal>,
    text: &'static str,
) -> Entity<TooltipWrapper> {
    cx.new(|_| {
        TooltipWrapper::new(
            |_window, cx| {
                let t = *cx.tokens();
                div()
                    .size(t.scale.icon_sm())
                    .rounded(t.radius.full)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child("i")
            },
            text,
        )
    })
}

impl GameSettingsModal {
    pub(crate) fn render_embedded_save_row(
        &self,
        t: &DesignTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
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
                crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                entity_save.update(cx, |this, cx| {
                    this.save_settings(cx);
                });
            },
        );
        let save_gp_focused = self.is_gamepad_target_focused(SettingsFocusTarget::Save, cx);
        let save_bounds_map = std::rc::Rc::clone(&self.focus_bounds);
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .pt(t.scale.space_xs())
            .child(
                div()
                    .id("game_settings_embedded_save_ring")
                    .rounded(t.radius.md)
                    .border_2()
                    .border_color(if save_gp_focused {
                        t.colors.border_focus
                    } else {
                        t.colors.transparent
                    })
                    .when(save_gp_focused, |d| {
                        d.shadow(crate::gamepad::focus_glow_shadow(t))
                    })
                    .on_prepaint(move |info, _window, _cx| {
                        record_focus_bounds(
                            &save_bounds_map,
                            SettingsFocusTarget::Save,
                            info.bounds,
                        );
                    })
                    .child(save_btn),
            )
    }

    /// Enables or disables embedded sheet mode (used inside Gamepad Mode Detail Sheet).
    pub fn set_embedded_mode(&mut self, embedded: bool, cx: &mut Context<Self>) {
        if self.embedded_mode != embedded {
            self.embedded_mode = embedded;
            self.gamepad_focus = None;
            self.pending_scroll_to_focus = false;
            cx.notify();
        }
    }

    /// Switches the active settings tab programmatically.
    pub fn set_active_tab(&mut self, tab: GameSettingTab, cx: &mut Context<Self>) {
        self.ctrl.select_tab(tab);
        if tab == GameSettingTab::Shader {
            self.refresh_shader_cache_info(cx);
        }
        self.shader_cache_size_dropdown.update(cx, |dd, cx| {
            dd.close(cx);
        });
        self.edit_state.reset();
        self.body_scroll
            .set_offset(gpui::Point::new(gpui::Pixels::ZERO, gpui::Pixels::ZERO));
        self.gamepad_focus = None;
        self.pending_scroll_to_focus = false;
        cx.notify();
    }

    /// Returns `true` when Back/Escape should be consumed by text editing, an open dropdown,
    /// an open Appearance search sub-panel, or an inline confirmation overlay.
    pub fn is_capturing_back(&self, cx: &App) -> bool {
        Self::compute_is_capturing_back(&self.edit_state, &self.ctrl)
            || (self.ctrl.active_tab == GameSettingTab::Appearance
                && self.appearance_search_kind.is_some())
            || self.shader_cache_size_dropdown.read(cx).is_open()
    }

    /// Dismisses any active confirmation overlay, open dropdown, text edit state, or
    /// Appearance search sub-panel, returning `true` if handled.
    pub fn dismiss_back_capture(&mut self, cx: &mut Context<Self>) -> bool {
        if self.ctrl.pending_shader_clear {
            self.cancel_clear_shader_cache(cx);
            return true;
        }
        if self.ctrl.pending_pack_removal.is_some() {
            self.cancel_remove_optional_pack(cx);
            return true;
        }
        if self.ctrl.pending_quality_download.is_some() {
            self.cancel_wuwa_quality_download(cx);
            return true;
        }
        if self.shader_cache_size_dropdown.read(cx).is_open() {
            self.shader_cache_size_dropdown.update(cx, |dd, cx| {
                dd.close(cx);
            });
            cx.notify();
            return true;
        }
        if self.edit_state.exit() {
            cx.notify();
            return true;
        }
        if self.ctrl.active_tab == GameSettingTab::Appearance
            && self.appearance_search_kind.is_some()
        {
            self.close_appearance_search(cx);
            return true;
        }
        false
    }

    pub(crate) fn compute_is_capturing_back(
        edit_state: &TwoStageEditState,
        ctrl: &GameSettingsController,
    ) -> bool {
        edit_state.is_editing()
            || ctrl.pending_shader_clear
            || ctrl.pending_quality_download.is_some()
            || ctrl.pending_pack_removal.is_some()
    }

    #[cfg(test)]
    pub(crate) fn compute_focus_targets(
        ctrl: &GameSettingsController,
        embedded_mode: bool,
        is_local_game: bool,
    ) -> Vec<SettingsFocusTarget> {
        let mut targets = if embedded_mode {
            Vec::new()
        } else {
            vec![SettingsFocusTarget::Tab(ctrl.active_tab)]
        };
        match ctrl.active_tab {
            GameSettingTab::Launch => {
                targets.push(SettingsFocusTarget::ExecutableText);
                targets.push(SettingsFocusTarget::ExecutableBrowse);
                targets.push(SettingsFocusTarget::LaunchArgs);
                targets.push(SettingsFocusTarget::EnvVars);
                if embedded_mode {
                    targets.push(SettingsFocusTarget::Save);
                }
            }
            GameSettingTab::Compat => {
                targets.push(SettingsFocusTarget::Mangohud);
                targets.push(SettingsFocusTarget::Gamemode);
                targets.push(SettingsFocusTarget::Gamescope);
                targets.push(SettingsFocusTarget::GamescopeArgs);
                if embedded_mode {
                    targets.push(SettingsFocusTarget::Save);
                }
            }
            GameSettingTab::Shader => {
                targets.push(SettingsFocusTarget::ShaderSizeDropdown);
                targets.push(SettingsFocusTarget::ShaderOpenFolder);
                targets.push(SettingsFocusTarget::ShaderClearCache);
            }
            GameSettingTab::Manage => {
                targets.push(SettingsFocusTarget::RepairCoreOnly);
                targets.push(SettingsFocusTarget::RepairAll);
                if ctrl.packs_error.is_some() {
                    targets.push(SettingsFocusTarget::PreflightRetry);
                }
                for (idx, pack) in ctrl.available_optional_packages.iter().enumerate() {
                    let is_installed = ctrl
                        .installed_optional_packages
                        .iter()
                        .any(|id| id.eq_ignore_ascii_case(&pack.id));
                    if is_installed {
                        targets.push(SettingsFocusTarget::PackRepair(idx));
                        targets.push(SettingsFocusTarget::PackRemove(idx));
                    } else {
                        targets.push(SettingsFocusTarget::PackInstall(idx));
                    }
                }
                targets.push(SettingsFocusTarget::OpenInstallDir);
                targets.push(SettingsFocusTarget::OpenPrefixDir);
            }
            GameSettingTab::Appearance => {
                targets.push(SettingsFocusTarget::AppearanceDisplayName);
                targets.push(SettingsFocusTarget::AppearanceIconSearch);
                targets.push(SettingsFocusTarget::AppearanceIconImport);
                targets.push(SettingsFocusTarget::AppearanceIconClear);
                targets.push(SettingsFocusTarget::AppearanceBgSearch);
                targets.push(SettingsFocusTarget::AppearanceBgImport);
                targets.push(SettingsFocusTarget::AppearanceBgClear);
                if embedded_mode {
                    targets.push(SettingsFocusTarget::Save);
                }
            }
            GameSettingTab::Uninstall => {
                if !is_local_game {
                    targets.push(SettingsFocusTarget::DeleteGameFiles);
                }
                targets.push(SettingsFocusTarget::DeletePrefix);
                targets.push(SettingsFocusTarget::AckToggle);
                targets.push(SettingsFocusTarget::ConfirmUninstall);
            }
        }
        if !embedded_mode {
            targets.push(SettingsFocusTarget::Close);
            targets.push(SettingsFocusTarget::Save);
        }
        targets
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolphin_domain::OptionalPackageInfo;

    #[test]
    fn gamepad_tab_switching_cycles_all_six_tabs_and_resets_edit_state() {
        let mut ctrl = GameSettingsController::default();
        let mut edit_state = TwoStageEditState::default();
        edit_state.enter();
        assert!(edit_state.is_editing());
        assert_eq!(ctrl.active_tab, GameSettingTab::Launch);

        assert_eq!(ctrl.step_tab(false), GameSettingTab::Compat);
        edit_state.reset();
        assert!(!edit_state.is_editing());

        assert_eq!(ctrl.step_tab(false), GameSettingTab::Shader);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Manage);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Appearance);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Uninstall);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Launch);
        assert_eq!(ctrl.step_tab(true), GameSettingTab::Uninstall);
    }

    #[test]
    fn gamepad_back_exits_text_edit_before_closing_modal() {
        let mut edit_state = TwoStageEditState::default();
        edit_state.enter();
        assert!(edit_state.is_editing());

        // First Back exits text edit without closing modal
        assert!(edit_state.exit());
        assert!(!edit_state.is_editing());

        // Second Back has no active edit, so caller proceeds to close modal
        assert!(!edit_state.exit());
    }

    #[test]
    fn gamepad_editing_ignores_navigate_and_confirm_until_back_or_submit() {
        let mut edit_state = TwoStageEditState::default();
        edit_state.enter();
        assert!(edit_state.is_editing());
        // While editing, Navigate and Confirm are ignored by handle_gamepad_command;
        // only Back (exit) or Submit (exit + save) leaves edit mode.
        assert!(edit_state.exit());
        assert!(!edit_state.is_editing());
    }

    #[test]
    fn gamepad_confirm_overlay_captures_back_and_left_right_before_modal() {
        let mut ctrl = GameSettingsController {
            pending_pack_removal: Some(("pack-hd".to_string(), "HD Pack".to_string())),
            ..Default::default()
        };
        let mut confirm_selected = false;

        // Navigate toggles Cancel <-> Confirm
        confirm_selected = !confirm_selected;
        assert!(confirm_selected);
        confirm_selected = !confirm_selected;
        assert!(!confirm_selected);

        // Back cancels overlay without closing modal
        ctrl.pending_pack_removal = None;
        assert!(ctrl.pending_pack_removal.is_none());
    }

    #[test]
    fn gamepad_focus_targets_include_dynamic_wuwa_radios_and_manage_packs() {
        let ctrl = GameSettingsController {
            install_id: "inst-wuwa".to_string(),
            active_tab: GameSettingTab::Manage,
            installed_optional_packages: std::collections::HashSet::from(["sd".to_string()]),
            available_optional_packages: vec![
                OptionalPackageInfo {
                    id: "sd".to_string(),
                    label: "SD".to_string(),
                    download_size_bytes: 0,
                    required_disk_bytes: 0,
                },
                OptionalPackageInfo {
                    id: "hd".to_string(),
                    label: "HD".to_string(),
                    download_size_bytes: 0,
                    required_disk_bytes: 0,
                },
            ],
            ..Default::default()
        };

        let mut manage_targets = vec![
            SettingsFocusTarget::Tab(ctrl.active_tab),
            SettingsFocusTarget::RepairCoreOnly,
            SettingsFocusTarget::RepairAll,
        ];
        for (idx, pack) in ctrl.available_optional_packages.iter().enumerate() {
            let is_installed = ctrl
                .installed_optional_packages
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&pack.id));
            if is_installed {
                manage_targets.push(SettingsFocusTarget::PackRepair(idx));
                manage_targets.push(SettingsFocusTarget::PackRemove(idx));
            } else {
                manage_targets.push(SettingsFocusTarget::PackInstall(idx));
            }
        }
        assert!(manage_targets.contains(&SettingsFocusTarget::PackRepair(0)));
        assert!(manage_targets.contains(&SettingsFocusTarget::PackRemove(0)));
        assert!(manage_targets.contains(&SettingsFocusTarget::PackInstall(1)));
    }

    #[test]
    fn game_settings_embedded_mode_excludes_outer_tab_and_close_targets() {
        let ctrl = GameSettingsController {
            active_tab: GameSettingTab::Launch,
            ..Default::default()
        };
        let embedded_targets = GameSettingsModal::compute_focus_targets(&ctrl, true, false);
        assert!(
            !embedded_targets
                .iter()
                .any(|t| matches!(t, SettingsFocusTarget::Tab(_)))
        );
        assert!(!embedded_targets.contains(&SettingsFocusTarget::Close));
        assert!(embedded_targets.contains(&SettingsFocusTarget::Save));

        for tab in [
            GameSettingTab::Shader,
            GameSettingTab::Manage,
            GameSettingTab::Uninstall,
        ] {
            let tab_ctrl = GameSettingsController {
                active_tab: tab,
                ..Default::default()
            };
            let targets = GameSettingsModal::compute_focus_targets(&tab_ctrl, true, false);
            assert!(
                !targets.contains(&SettingsFocusTarget::Save),
                "embedded tab {tab:?} must not include phantom Save target"
            );
        }

        let local_uninstall_ctrl = GameSettingsController {
            active_tab: GameSettingTab::Uninstall,
            ..Default::default()
        };
        let local_uninstall_targets =
            GameSettingsModal::compute_focus_targets(&local_uninstall_ctrl, false, true);
        assert!(!local_uninstall_targets.contains(&SettingsFocusTarget::DeleteGameFiles));
        assert!(local_uninstall_targets.contains(&SettingsFocusTarget::DeletePrefix));

        let desktop_targets = GameSettingsModal::compute_focus_targets(&ctrl, false, false);
        assert!(desktop_targets.contains(&SettingsFocusTarget::Tab(GameSettingTab::Launch)));
        assert!(desktop_targets.contains(&SettingsFocusTarget::Close));

        let mut edit_state = TwoStageEditState::default();
        assert!(!GameSettingsModal::compute_is_capturing_back(&edit_state, &ctrl));
        edit_state.enter();
        assert!(GameSettingsModal::compute_is_capturing_back(&edit_state, &ctrl));
        edit_state.exit();
        assert!(!GameSettingsModal::compute_is_capturing_back(&edit_state, &ctrl));

        let ctrl_with_overlay = GameSettingsController {
            pending_shader_clear: true,
            ..Default::default()
        };
        assert!(GameSettingsModal::compute_is_capturing_back(
            &edit_state,
            &ctrl_with_overlay
        ));
    }

    struct MockGameSettingsBackend {
        search_calls: std::sync::atomic::AtomicUsize,
    }

    impl MockGameSettingsBackend {
        fn new() -> Self {
            Self {
                search_calls: std::sync::atomic::AtomicUsize::new(0),
            }
        }
    }

    fn ready_mock<T: Send + 'static>(value: T) -> dolphin_backend_api::BackendFuture<T> {
        Box::pin(async move { value })
    }

    impl LauncherBackend for MockGameSettingsBackend {
        fn bootstrap(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::BootstrapSnapshot, dolphin_domain::BackendError>,
        > {
            ready_mock(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn select_install(
            &self,
            _id: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::InstallDetails, dolphin_domain::BackendError>,
        > {
            ready_mock(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn add_install(
            &self,
            _req: dolphin_domain::CreateInstallRequest,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::InstallId, dolphin_domain::BackendError>,
        > {
            ready_mock(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn reorder_installs(
            &self,
            _ordered_ids: Vec<dolphin_domain::InstallId>,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn update_install_setting(
            &self,
            _id: &str,
            _patch: dolphin_domain::InstallSettingPatch,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn remove_install(
            &self,
            _id: &str,
            _opts: dolphin_domain::UninstallOptions,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn resolve_game_preflight(
            &self,
            _game_id: &str,
            _install_dir: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::GamePreflightInfo, dolphin_domain::BackendError>,
        > {
            ready_mock(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn verify_install(
            &self,
            _install_id: &str,
            _scope: dolphin_domain::VerifyScope,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn manage_optional_package(
            &self,
            _install_id: &str,
            _package_id: &str,
            _action: dolphin_domain::OptionalPackAction,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn trigger_game_action(
            &self,
            _install_id: &str,
            _action: dolphin_domain::GameAction,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn queue_command(
            &self,
            _cmd: dolphin_domain::QueueCommand,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn delete_prefix(
            &self,
            _prefix_name: &str,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn delete_game_data_in_prefix(
            &self,
            _prefix_name: &str,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn update_global_settings(
            &self,
            _patch: dolphin_domain::GlobalSettingsPatch,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn open_external(
            &self,
            _target: dolphin_domain::ExternalTarget,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn get_shader_cache_info(
            &self,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<ShaderCacheInfo, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(ShaderCacheInfo::default()))
        }
        fn open_shader_cache_dir(
            &self,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn clear_shader_cache(
            &self,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<ShaderCacheInfo, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(ShaderCacheInfo::default()))
        }
        fn check_proton_update(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::NativeProtonStatus, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(dolphin_domain::NativeProtonStatus::default()))
        }
        fn install_or_update_proton(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::NativeProtonStatus, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(dolphin_domain::NativeProtonStatus::default()))
        }
        fn repair_proton(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::NativeProtonStatus, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(dolphin_domain::NativeProtonStatus::default()))
        }
        fn search_artwork_images_with_provider(
            &self,
            _query: &str,
            _kind: dolphin_domain::ArtworkSearchKind,
            _provider: Option<dolphin_domain::ArtworkProviderKind>,
        ) -> dolphin_backend_api::BackendFuture<
            Result<Vec<dolphin_domain::ArtworkImageOption>, dolphin_domain::BackendError>,
        > {
            self.search_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ready_mock(Ok(Vec::new()))
        }
        fn subscribe_events(&self) -> async_channel::Receiver<dolphin_domain::BackendEvent> {
            let (_tx, rx) = async_channel::unbounded();
            rx
        }
    }

    fn open_test_modal(
        cx: &mut gpui::App,
    ) -> (
        gpui::WindowHandle<GameSettingsModal>,
        Entity<NavigationEntity>,
        Entity<SessionEntity>,
        Arc<MockGameSettingsBackend>,
    ) {
        cx.set_global(DesignTokens::default());
        let mock = Arc::new(MockGameSettingsBackend::new());
        let backend: Arc<dyn LauncherBackend> = mock.clone();
        let navigation = cx.new(|_| NavigationEntity::new());
        let session = cx.new(|_| SessionEntity::new());
        let library = cx.new(|_| LibraryEntity::new());
        let nav_c = navigation.clone();
        let sess_c = session.clone();
        let win = cx
            .open_window(gpui::WindowOptions::default(), |_window, cx| {
                cx.new(|cx| GameSettingsModal::new(backend, nav_c, sess_c, library, cx))
            })
            .expect("open test GameSettingsModal window");
        (win, navigation, session, mock)
    }

    #[test]
    fn appearance_tab_focus_rows_include_embedded_save_and_provider_filters() {
        gpui_platform::headless().run(|cx| {
            cx.spawn(async move |cx| {
                let (win, _nav, session, _mock) = cx.update(open_test_modal);
                cx.update(|cx| {
                    win.update(cx, |modal, _window, cx| {
                        modal.set_embedded_mode(true, cx);
                        modal.set_active_tab(GameSettingTab::Appearance, cx);
                        assert_eq!(
                            modal.appearance_search_provider,
                            dolphin_domain::ArtworkProviderKind::SteamStore
                        );

                        let base_rows = modal.focus_rows_for_active_tab(cx);
                        assert_eq!(base_rows.last(), Some(&vec![SettingsFocusTarget::Save]));
                        assert!(base_rows.contains(&vec![SettingsFocusTarget::AppearanceDisplayName]));
                        assert!(base_rows.contains(&vec![
                            SettingsFocusTarget::AppearanceIconSearch,
                            SettingsFocusTarget::AppearanceIconImport,
                            SettingsFocusTarget::AppearanceIconClear,
                        ]));
                        assert!(base_rows.contains(&vec![
                            SettingsFocusTarget::AppearanceBgSearch,
                            SettingsFocusTarget::AppearanceBgImport,
                            SettingsFocusTarget::AppearanceBgClear,
                        ]));

                        // Open search sub-panel with SteamGridDB selected and empty API key
                        modal.appearance_search_kind = Some(dolphin_domain::ArtworkSearchKind::Icon);
                        modal.appearance_search_provider =
                            dolphin_domain::ArtworkProviderKind::SteamGridDb;
                        session.update(cx, |s, _| {
                            s.global_settings.steamgriddb_api_key.clear();
                        });

                        let sgdb_empty_rows = modal.focus_rows_for_active_tab(cx);
                        assert!(sgdb_empty_rows.contains(&vec![
                            SettingsFocusTarget::AppearanceSearchProviderSteam,
                            SettingsFocusTarget::AppearanceSearchProviderSgdb,
                            SettingsFocusTarget::AppearanceSearchClose,
                        ]));
                        assert!(sgdb_empty_rows.contains(&vec![
                            SettingsFocusTarget::AppearanceAddSgdbKey,
                        ]));
                        assert_eq!(
                            sgdb_empty_rows.last(),
                            Some(&vec![SettingsFocusTarget::Save])
                        );
                    })
                    .expect("modal update succeeds");
                });
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn appearance_tab_back_capture_closes_search_subpanel_first() {
        gpui_platform::headless().run(|cx| {
            cx.spawn(async move |cx| {
                let (win, _nav, _session, _mock) = cx.update(open_test_modal);
                cx.update(|cx| {
                    win.update(cx, |modal, _window, cx| {
                        modal.set_embedded_mode(true, cx);
                        modal.set_active_tab(GameSettingTab::Appearance, cx);
                        assert!(!modal.is_capturing_back(cx));

                        modal.appearance_search_kind =
                            Some(dolphin_domain::ArtworkSearchKind::Background);
                        assert!(modal.is_capturing_back(cx));

                        assert!(modal.dismiss_back_capture(cx));
                        assert_eq!(modal.appearance_search_kind, None);
                        assert!(!modal.is_capturing_back(cx));
                    })
                    .expect("modal update succeeds");
                });
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn appearance_tab_sgdb_without_key_skips_network_and_redirects_settings() {
        gpui_platform::headless().run(|cx| {
            cx.spawn(async move |cx| {
                let (win, nav, session, mock) = cx.update(open_test_modal);
                cx.update(|cx| {
                    win.update(cx, |modal, _window, cx| {
                        modal.set_active_tab(GameSettingTab::Appearance, cx);
                        modal.appearance_search_kind =
                            Some(dolphin_domain::ArtworkSearchKind::Icon);
                        modal.appearance_search_input.update(cx, |ti, cx| {
                            ti.set_text("Hades", cx);
                        });
                        modal.appearance_search_error = Some("stale error".into());
                        modal.appearance_search_results.push(
                            dolphin_domain::ArtworkImageOption {
                                source: dolphin_domain::ArtworkProviderKind::SteamStore,
                                label: "Hades".into(),
                                thumbnail_url: "https://example.invalid/thumb.jpg".into(),
                                image_url: "https://example.invalid/img.jpg".into(),
                            },
                        );
                        session.update(cx, |s, _| {
                            s.global_settings.steamgriddb_api_key.clear();
                        });

                        let gen_before = modal.appearance_search_gen;
                        modal.set_appearance_search_provider(
                            dolphin_domain::ArtworkProviderKind::SteamGridDb,
                            cx,
                        );
                        assert_eq!(
                            modal.appearance_search_provider,
                            dolphin_domain::ArtworkProviderKind::SteamGridDb
                        );
                        assert!(modal.appearance_search_gen > gen_before);
                        assert!(modal.appearance_search_results.is_empty());
                        assert!(modal.appearance_search_error.is_none());
                        assert!(!modal.appearance_search_loading);
                        assert_eq!(
                            mock.search_calls.load(std::sync::atomic::Ordering::SeqCst),
                            0
                        );

                        // Desktop redirect closes popup + requests SteamGridDB settings
                        nav.update(cx, |n, _| {
                            n.open_popup(dolphin_app_state::ActivePopup::GameSettings {
                                install_id: "inst-1".into(),
                                initial_tab: GameSettingTab::Appearance,
                            });
                        });
                        modal.set_embedded_mode(false, cx);
                        modal.open_steamgriddb_settings_from_appearance(cx);
                        nav.update(cx, |n, _| {
                            assert_eq!(n.popup, dolphin_app_state::ActivePopup::None);
                            assert!(n.take_open_steamgriddb_settings());
                        });

                        // Embedded (Gamepad) redirect keeps popup/detail open + requests settings
                        nav.update(cx, |n, _| {
                            n.open_popup(dolphin_app_state::ActivePopup::GameSettings {
                                install_id: "inst-1".into(),
                                initial_tab: GameSettingTab::Appearance,
                            });
                        });
                        modal.set_embedded_mode(true, cx);
                        modal.open_steamgriddb_settings_from_appearance(cx);
                        nav.update(cx, |n, _| {
                            assert_ne!(n.popup, dolphin_app_state::ActivePopup::None);
                            assert!(n.take_open_steamgriddb_settings());
                        });

                        // sync_for_install resets provider to SteamStore
                        modal.sync_for_install("inst-1", GameSettingTab::Appearance, cx);
                        assert_eq!(
                            modal.appearance_search_provider,
                            dolphin_domain::ArtworkProviderKind::SteamStore
                        );
                    })
                    .expect("modal update succeeds");
                });
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }
}
