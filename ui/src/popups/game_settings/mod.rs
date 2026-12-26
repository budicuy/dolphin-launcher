//! Linux GameSettings modal popup with 5 full tabs and gated uninstall.

use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollHandle, SharedString, Styled, Window, div,
};
mod overlays;
use dolphin_backend_api::LauncherBackend;
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::focus::{
    FocusDirection, FocusEngine, FocusGroup, FocusNodeId, FocusScope, FocusScopeId, ScopeLayer,
    TabActivationMode,
};
use dolphin_components::modal::{ModalBackdrop, PopupFrame};
use dolphin_components::select_dropdown::SelectDropdown;
use dolphin_components::tab_item::TabItem;
use dolphin_components::text_input::{PathInput, TextInput};
use dolphin_components::toggle_switch::ToggleSwitch;
use dolphin_components::tokens::{DesignTokens, ThemeExt};
use dolphin_components::tooltip::TooltipWrapper;
use dolphin_components::{ActiveLocale, ComponentSfxEvent, LocaleExt, emit_component_sfx};
use dolphin_domain::{GameSettingTab, SHADER_CACHE_SIZE_OPTIONS_GB, ShaderCacheInfo};
use dolphin_ui_controllers::game_settings::{
    GameSettingsController, default_install_settings, format_shader_cache_size_mb,
    game_setting_tabs_for, resolve_active_wuwa_quality, shader_cache_size_index,
    shader_cache_size_option_label,
};

use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};

/// Desktop `FocusScope` identifier for `GameSettingsModal`.
pub const GAME_SETTINGS_MODAL_SCOPE: &str = "game_settings_modal";
/// Embedded `FocusGroup` identifier for tab contents shared with `DetailView`.
pub const GAME_SETTINGS_DETAIL_BODY_GROUP: &str = "detail.body";
/// Focus node IDs for every editable text field owned by `GameSettingsModal`.
const TEXT_INPUT_FOCUS_IDS: [&str; 6] = [
    "gs_exe_path_input",
    "gs_launch_args_input",
    "gs_env_vars_input",
    "gs_gamescope_args_input",
    "gs_appearance_name_input",
    "gs_appearance_search_input",
];

/// Returns the stable [`FocusNodeId`] string for a `GameSettingTab`.
pub fn game_setting_tab_focus_id(tab: GameSettingTab) -> &'static str {
    match tab {
        GameSettingTab::Overview => "gs_tab_overview",
        GameSettingTab::Launch => "gs_tab_launch",
        GameSettingTab::Compat => "gs_tab_compat",
        GameSettingTab::LocalRuntime => "gs_tab_local_runtime",
        GameSettingTab::Shader => "gs_tab_shader",
        GameSettingTab::Manage => "gs_tab_manage",
        GameSettingTab::Appearance => "gs_tab_appearance",
        GameSettingTab::Uninstall => "gs_tab_uninstall",
    }
}

/// 5-tab Linux Game Settings modal view.
pub mod actions;
pub mod tabs;

/// Pending confirmation state when changing a game's prefix location while a prefix exists on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingPrefixRelocate {
    pub(crate) old_dir: String,
    pub(crate) new_dir: String,
    pub(crate) is_moving: bool,
}

pub struct GameSettingsModal {
    pub(crate) backend: Arc<dyn LauncherBackend>,
    pub(crate) navigation: Entity<NavigationEntity>,
    pub(crate) session: Entity<SessionEntity>,
    pub(crate) library: Entity<LibraryEntity>,
    pub(crate) ctrl: GameSettingsController,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) body_scroll: ScrollHandle,
    pub(crate) external_scroll: Option<ScrollHandle>,
    pub(crate) auto_save_task: Option<gpui::Task<()>>,
    pub(crate) auto_save_dirty: bool,
    pub(crate) is_syncing_install: bool,
    pub(crate) last_synced_exe_path: String,
    pub(crate) last_synced_toggles: (bool, bool, bool, bool),
    pub(crate) last_synced_enable_wayland: bool,
    pub(crate) last_synced_skip_official_launcher: bool,
    pub(crate) last_synced_local_toggles: (bool, bool, bool, bool),
    pub(crate) last_synced_installed_protons: Vec<String>,
    pub(crate) pending_focus_node: Option<FocusNodeId>,
    pub(crate) embedded_mode: bool,

    // Inputs & toggles allocated once in `new()`
    pub(crate) executable_path_input: Entity<PathInput>,
    pub(crate) launch_args_input: Entity<TextInput>,
    pub(crate) env_vars_input: Entity<TextInput>,
    pub(crate) gamescope_args_input: Entity<TextInput>,

    pub(crate) dolphin_hud_toggle: Entity<ToggleSwitch>,
    pub(crate) mangohud_toggle: Entity<ToggleSwitch>,
    pub(crate) gamemode_toggle: Entity<ToggleSwitch>,
    pub(crate) gamescope_toggle: Entity<ToggleSwitch>,

    // Local Runtime tab controls (allocated once in `new()`)
    pub(crate) local_proton_dropdown: Entity<SelectDropdown<Option<String>>>,
    pub(crate) local_steamrt_dropdown: Entity<SelectDropdown<Option<dolphin_domain::SteamRtVariant>>>,
    pub(crate) enable_wayland_toggle: Entity<ToggleSwitch>,
    pub(crate) skip_official_launcher_toggle: Entity<ToggleSwitch>,
    pub(crate) local_sdl_toggle: Entity<ToggleSwitch>,
    pub(crate) local_wow64_toggle: Entity<ToggleSwitch>,
    pub(crate) local_anticheat_toggle: Entity<ToggleSwitch>,
    pub(crate) local_voices_toggle: Entity<ToggleSwitch>,
    pub(crate) local_prefix_tooltip: Entity<TooltipWrapper>,
    pub(crate) pending_prefix_relocate: Option<PendingPrefixRelocate>,

    // Uninstall tab confirmation controls
    pub(crate) delete_game_files_toggle: Entity<ToggleSwitch>,
    pub(crate) delete_prefix_toggle: Entity<ToggleSwitch>,
    pub(crate) ack_toggle: Entity<ToggleSwitch>,

    // Shader tab controls & tooltips (allocated once in `new()`)
    pub(crate) graphics_api_dropdown: Entity<SelectDropdown<dolphin_domain::GraphicsApi>>,
    pub(crate) active_graphics_api: dolphin_domain::GraphicsApi,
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
        cx.observe_global::<ActiveLocale>(|this, cx| {
            let size_tip = cx.tr("game_settings.shader_cache_limit_tooltip");
            let usage_tip = cx.tr("game_settings.shader_current_usage_tooltip");
            let name_ph = cx.tr("game_settings.appearance_display_name_placeholder");
            let search_ph = cx.tr("game_settings.appearance_search_placeholder");
            this.shader_size_tooltip
                .update(cx, |tip, cx| tip.set_text(size_tip, cx));
            this.shader_usage_tooltip
                .update(cx, |tip, cx| tip.set_text(usage_tip, cx));
            this.appearance_display_name_input
                .update(cx, |ti, cx| ti.set_placeholder(name_ph, cx));
            this.appearance_search_input
                .update(cx, |ti, cx| ti.set_placeholder(search_ph, cx));
            this.graphics_api_dropdown.update(cx, |_, cx| cx.notify());
            this.shader_cache_size_dropdown
                .update(cx, |_, cx| cx.notify());
            this.local_proton_dropdown.update(cx, |_, cx| cx.notify());
            this.local_steamrt_dropdown.update(cx, |_, cx| cx.notify());
            cx.notify();
        })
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
                let is_local_game = lib
                    .details
                    .get(&id)
                    .map(|d| d.is_local_game)
                    .unwrap_or_else(|| {
                        lib.installs
                            .iter()
                            .find(|c| c.id == id)
                            .is_some_and(|c| c.is_local_game)
                    });
                if !is_local_game && this.ctrl.active_tab == GameSettingTab::LocalRuntime {
                    this.ctrl.select_tab(GameSettingTab::Launch);
                    this.pending_focus_node =
                        Some(FocusNodeId::from(game_setting_tab_focus_id(GameSettingTab::Launch)));
                }
            }
            cx.notify();
        })
        .detach();

        let focus_handle = cx.focus_handle();

        let modal_weak = cx.weak_entity();
        let executable_path_input = cx.new(|cx| {
            let mut input = PathInput::new(false, cx);
            input.set_browse_button("settings.storage_change", ButtonTone::Primary);
            input.set_focus_ids("gs_exe_path_input", "gs_exe_browse_btn", cx);
            let weak = modal_weak.clone();
            input.input.update(cx, |ti, _| {
                ti.on_change = Some(Box::new(move |_val, _window, cx| {
                    let _ = weak.update(cx, |modal, cx| {
                        modal.schedule_auto_save(cx);
                    });
                }));
            });
            input
        });

        let exe_text_entity = executable_path_input.read(cx).input.clone();
        cx.observe(&exe_text_entity, |this, ti, cx| {
            if this.is_syncing_install || this.ctrl.install_id.is_empty() {
                return;
            }
            let current = ti.read(cx).text().to_string();
            if current != this.last_synced_exe_path {
                this.last_synced_exe_path = current;
                this.schedule_auto_save(cx);
            }
        })
        .detach();

        let launch_args_input = cx.new(|cx| {
            let weak = modal_weak.clone();
            let mut ti = TextInput::new(cx).focus_id("gs_launch_args_input");
            ti.placeholder = "-dx11 -windowed -noborder".into();
            ti.on_change = Some(Box::new(move |_val, _window, cx| {
                let _ = weak.update(cx, |modal, cx| {
                    modal.schedule_auto_save(cx);
                });
            }));
            ti
        });

        let env_vars_input = cx.new(|cx| {
            let weak = modal_weak.clone();
            let mut ti = TextInput::new(cx).focus_id("gs_env_vars_input");
            ti.placeholder = "DXVK_HUD=fps MESA_VK_DEVICE_SELECT=0".into();
            ti.on_change = Some(Box::new(move |_val, _window, cx| {
                let _ = weak.update(cx, |modal, cx| {
                    modal.schedule_auto_save(cx);
                });
            }));
            ti
        });

        let gamescope_args_input = cx.new(|cx| {
            let weak = modal_weak.clone();
            let mut ti = TextInput::new(cx).focus_id("gs_gamescope_args_input");
            ti.placeholder = "-w 1920 -h 1080 -f -r 144".into();
            ti.on_change = Some(Box::new(move |_val, _window, cx| {
                let _ = weak.update(cx, |modal, cx| {
                    modal.schedule_auto_save(cx);
                });
            }));
            ti
        });

        let dolphin_hud_toggle = cx.new(|_| ToggleSwitch::new(false).focus_id("gs_dolphin_hud_toggle"));
        let mangohud_toggle = cx.new(|_| ToggleSwitch::new(false).focus_id("gs_mangohud_toggle"));
        let gamemode_toggle = cx.new(|_| ToggleSwitch::new(false).focus_id("gs_gamemode_toggle"));
        let gamescope_toggle = cx.new(|_| ToggleSwitch::new(false).focus_id("gs_gamescope_toggle"));

        let enable_wayland_toggle =
            cx.new(|_| ToggleSwitch::new(false).focus_id("gs_enable_wayland_toggle"));
        let skip_official_launcher_toggle =
            cx.new(|_| ToggleSwitch::new(true).focus_id("gs_skip_official_launcher_toggle"));
        let local_sdl_toggle = cx.new(|_| ToggleSwitch::new(false).focus_id("gs_local_rt_sdl_toggle"));
        let local_wow64_toggle =
            cx.new(|_| ToggleSwitch::new(false).focus_id("gs_local_rt_wow64_toggle"));
        let local_anticheat_toggle =
            cx.new(|_| ToggleSwitch::new(false).focus_id("gs_local_rt_anticheat_toggle"));
        let local_voices_toggle =
            cx.new(|_| ToggleSwitch::new(false).focus_id("gs_local_rt_voices_toggle"));

        let delete_game_files_toggle =
            cx.new(|_| ToggleSwitch::new(true).focus_id("gs_delete_game_files_toggle"));
        let delete_prefix_toggle =
            cx.new(|_| ToggleSwitch::new(false).focus_id("gs_delete_prefix_toggle"));
        let ack_toggle = cx.new(|_| ToggleSwitch::new(false).focus_id("gs_ack_toggle"));

        for toggle in [
            &dolphin_hud_toggle,
            &mangohud_toggle,
            &gamemode_toggle,
            &gamescope_toggle,
        ] {
            cx.observe(toggle, |this, _, cx| {
                if !this.is_syncing_install && !this.ctrl.install_id.is_empty() {
                    let current = (
                        this.dolphin_hud_toggle.read(cx).checked,
                        this.mangohud_toggle.read(cx).checked,
                        this.gamemode_toggle.read(cx).checked,
                        this.gamescope_toggle.read(cx).checked,
                    );
                    if current != this.last_synced_toggles {
                        this.last_synced_toggles = current;
                        this.save_settings_silent(cx);
                    }
                }
                cx.notify();
            })
            .detach();
        }
        for toggle in [&delete_game_files_toggle, &delete_prefix_toggle, &ack_toggle] {
            cx.observe(toggle, |_, _, cx| cx.notify()).detach();
        }
        cx.observe(&enable_wayland_toggle, |this, _, cx| {
            if !this.is_syncing_install && !this.ctrl.install_id.is_empty() {
                let current = this.enable_wayland_toggle.read(cx).checked;
                if current != this.last_synced_enable_wayland {
                    this.last_synced_enable_wayland = current;
                    this.save_settings_silent(cx);
                }
            }
            cx.notify();
        })
        .detach();
        cx.observe(&skip_official_launcher_toggle, |this, _, cx| {
            if !this.is_syncing_install && !this.ctrl.install_id.is_empty() {
                let current = this.skip_official_launcher_toggle.read(cx).checked;
                if current != this.last_synced_skip_official_launcher {
                    this.last_synced_skip_official_launcher = current;
                    this.save_settings_silent(cx);
                }
            }
            cx.notify();
        })
        .detach();
        for toggle in [
            &local_sdl_toggle,
            &local_wow64_toggle,
            &local_anticheat_toggle,
            &local_voices_toggle,
        ] {
            cx.observe(toggle, |this, _, cx| {
                if !this.is_syncing_install && !this.ctrl.install_id.is_empty() {
                    let current = (
                        this.local_sdl_toggle.read(cx).checked,
                        this.local_wow64_toggle.read(cx).checked,
                        this.local_anticheat_toggle.read(cx).checked,
                        this.local_voices_toggle.read(cx).checked,
                    );
                    if current != this.last_synced_local_toggles {
                        this.last_synced_local_toggles = current;
                        let mut next = this.active_local_runtime_settings(cx);
                        next.prefer_sdl = current.0;
                        next.use_wow64 = current.1;
                        next.enable_anticheat = current.2;
                        next.enable_voices = current.3;
                        this.save_local_runtime_setting(next, cx);
                    }
                }
                cx.notify();
            })
            .detach();
        }

        cx.observe(&session, |this, _, cx| {
            this.sync_local_runtime_from_session(cx);
            cx.notify();
        })
        .detach();

        let local_proton_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                vec![None::<String>],
                |opt: &Option<String>| {
                    opt.clone()
                        .map(SharedString::from)
                        .unwrap_or_else(|| SharedString::from("Use Global Default"))
                },
                cx,
            )
            .focus_id("gs_local_proton_dd")
            .with_localized_label_fn(|opt: &Option<String>, cx| match opt {
                None => SharedString::from(cx.tr("local_runtime.game_use_global_default")),
                Some(name) => SharedString::from(name.clone()),
            });
            dd.set_selected_index(Some(0), cx);
            let weak = modal_weak.clone();
            dd.on_select = Some(std::rc::Rc::new(
                move |opt: &Option<String>, _window, cx| {
                    let val = opt.clone();
                    let _ = weak.update(cx, |modal, cx| {
                        let mut next = modal.active_local_runtime_settings(cx);
                        next.proton_name = val;
                        modal.save_local_runtime_setting(next, cx);
                    });
                },
            ));
            dd
        });
        let local_steamrt_dropdown = cx.new(|cx| {
            let items = vec![None];
            let mut dd = SelectDropdown::new(
                items,
                |opt: &Option<dolphin_domain::SteamRtVariant>| match opt {
                    None => SharedString::from("Use Global Default"),
                    Some(v) => SharedString::from(v.folder_name()),
                },
                cx,
            )
            .focus_id("gs_local_steamrt_dd")
            .with_localized_label_fn(|opt: &Option<dolphin_domain::SteamRtVariant>, cx| match opt {
                None => SharedString::from(cx.tr("local_runtime.game_use_global_default")),
                Some(v) => SharedString::from(v.folder_name()),
            });
            dd.set_selected_index(Some(0), cx);
            let weak = modal_weak.clone();
            dd.on_select = Some(std::rc::Rc::new(
                move |opt: &Option<dolphin_domain::SteamRtVariant>, _window, cx| {
                    let val = *opt;
                    let _ = weak.update(cx, |modal, cx| {
                        let mut next = modal.active_local_runtime_settings(cx);
                        next.steamrt = val;
                        modal.save_local_runtime_setting(next, cx);
                    });
                },
            ));
            dd
        });
        let default_prefix_tip = cx.tr("local_runtime.game_prefix_default");
        let local_prefix_tooltip = cx.new(|_| {
            TooltipWrapper::new(|_window, _cx| div(), default_prefix_tip)
        });
        let graphics_api_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                dolphin_domain::GraphicsApi::ALL.to_vec(),
                |&api| SharedString::from(api.label()),
                cx,
            )
            .focus_id("gs_graphics_api_dd")
            .with_localized_label_fn(|&api, cx| {
                let label = match api {
                    dolphin_domain::GraphicsApi::Auto => {
                        cx.tr("game_settings.launch_graphics_api_auto")
                    }
                    dolphin_domain::GraphicsApi::Dx11 | dolphin_domain::GraphicsApi::Dx12 => {
                        api.label()
                    }
                };
                SharedString::from(label)
            });
            dd.set_selected_index(Some(0), cx);
            let weak = modal_weak.clone();
            dd.on_select = Some(std::rc::Rc::new(
                move |api: &dolphin_domain::GraphicsApi, _window, cx| {
                    let val = *api;
                    let _ = weak.update(cx, |modal, cx| {
                        modal.select_graphics_api_from_dropdown(val, cx);
                    });
                },
            ));
            dd
        });
        let shader_cache_size_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                SHADER_CACHE_SIZE_OPTIONS_GB.to_vec(),
                |&gb| SharedString::from(shader_cache_size_option_label(gb)),
                cx,
            )
            .focus_id("gs_shader_size_dd")
            .with_localized_label_fn(|&gb, cx| {
                if dolphin_domain::normalize_shader_cache_size_gb(gb) == 2 {
                    SharedString::from(cx.tr("game_settings.shader_limit_2gb_default"))
                } else {
                    SharedString::from(shader_cache_size_option_label(gb))
                }
            });
            dd.set_selected_index(
                Some(shader_cache_size_index(
                    dolphin_domain::DEFAULT_SHADER_CACHE_SIZE_GB,
                )),
                cx,
            );
            let weak = modal_weak.clone();
            dd.on_select = Some(std::rc::Rc::new(move |gb: &u8, _window, cx| {
                let val = *gb;
                let _ = weak.update(cx, |modal, cx| {
                    modal.select_shader_cache_size_from_dropdown(val, cx);
                });
            }));
            dd
        });
        Self::wire_standalone_dropdown_focus_restore(
            &local_proton_dropdown,
            focus_handle.clone(),
            cx,
        );
        Self::wire_standalone_dropdown_focus_restore(
            &local_steamrt_dropdown,
            focus_handle.clone(),
            cx,
        );
        Self::wire_standalone_dropdown_focus_restore(
            &graphics_api_dropdown,
            focus_handle.clone(),
            cx,
        );
        Self::wire_standalone_dropdown_focus_restore(
            &shader_cache_size_dropdown,
            focus_handle.clone(),
            cx,
        );

        let shader_size_tooltip =
            make_info_tooltip(cx, cx.tr("game_settings.shader_cache_limit_tooltip"));
        let shader_usage_tooltip =
            make_info_tooltip(cx, cx.tr("game_settings.shader_current_usage_tooltip"));

        let appearance_display_name_input = cx.new(|cx| {
            let weak = modal_weak.clone();
            let mut ti = TextInput::new(cx).focus_id("gs_appearance_name_input");
            ti.placeholder = cx.tr("game_settings.appearance_display_name_placeholder").into();
            ti.on_change = Some(Box::new(move |_val, _window, cx| {
                let _ = weak.update(cx, |modal, cx| {
                    modal.schedule_auto_save(cx);
                });
            }));
            ti
        });
        let appearance_search_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx).focus_id("gs_appearance_search_input");
            ti.placeholder = cx.tr("game_settings.appearance_search_placeholder").into();
            ti
        });

        Self {
            backend,
            navigation,
            session,
            library,
            ctrl: GameSettingsController::default(),
            focus_handle,
            body_scroll: ScrollHandle::new(),
            external_scroll: None,
            auto_save_task: None,
            auto_save_dirty: false,
            is_syncing_install: false,
            last_synced_exe_path: String::new(),
            last_synced_toggles: (false, false, false, false),
            last_synced_enable_wayland: false,
            last_synced_skip_official_launcher: true,
            last_synced_local_toggles: (false, false, false, false),
            last_synced_installed_protons: Vec::new(),
            pending_focus_node: None,
            embedded_mode: false,

            executable_path_input,
            launch_args_input,
            env_vars_input,
            gamescope_args_input,

            dolphin_hud_toggle,
            mangohud_toggle,
            gamemode_toggle,
            gamescope_toggle,

            local_proton_dropdown,
            local_steamrt_dropdown,
            enable_wayland_toggle,
            skip_official_launcher_toggle,
            local_sdl_toggle,
            local_wow64_toggle,
            local_anticheat_toggle,
            local_voices_toggle,
            local_prefix_tooltip,
            pending_prefix_relocate: None,

            delete_game_files_toggle,
            delete_prefix_toggle,
            ack_toggle,

            graphics_api_dropdown,
            active_graphics_api: dolphin_domain::GraphicsApi::Auto,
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

    fn wire_standalone_dropdown_focus_restore<T: Clone + 'static>(
        dropdown: &Entity<SelectDropdown<T>>,
        modal_focus: FocusHandle,
        cx: &mut Context<Self>,
    ) {
        let modal_weak = cx.weak_entity();
        let dd_focus = dropdown.read(cx).focus_handle.clone();
        dropdown.update(cx, |dd, _| {
            let prev_on_close = dd.on_close.clone();
            dd.on_close = Some(std::rc::Rc::new(move |window, cx| {
                if let Some(ref prev) = prev_on_close {
                    prev(window, cx);
                }
                let modal_focus = modal_focus.clone();
                let dd_focus = dd_focus.clone();
                let modal_weak = modal_weak.clone();
                window.defer(cx, move |window, cx| {
                    let still_on_dropdown_or_none =
                        dd_focus.is_focused(window) || window.focused(cx).is_none();
                    if still_on_dropdown_or_none {
                        let should_restore = modal_weak
                            .read_with(cx, |modal, cx| {
                                !modal.embedded_mode
                                    && !modal.is_editing_text(cx)
                                    && !modal.has_open_dropdown(cx)
                            })
                            .unwrap_or(false);
                        if should_restore {
                            modal_focus.focus(window, cx);
                        }
                    }
                });
            }));
        });
    }

    pub(crate) fn has_open_dropdown(&self, cx: &App) -> bool {
        self.shader_cache_size_dropdown.read(cx).is_open()
            || self.graphics_api_dropdown.read(cx).is_open()
            || self.local_proton_dropdown.read(cx).is_open()
            || self.local_steamrt_dropdown.read(cx).is_open()
    }

    /// Binds a modal method callback into a 2-argument `FocusNode` action closure.
    pub(in crate::popups::game_settings) fn bind_action(
        cx: &Context<Self>,
        handler: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let weak = cx.entity().downgrade();
        move |window, cx| {
            let _ = weak.update(cx, |this, cx| handler(this, window, cx));
        }
    }

    /// Restores GPUI window focus to the modal root while preserving the active `FocusEngine` node
    /// (for example after blurring a text input, closing a dropdown, or reactivating the window).
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Steps to the adjacent visible tab (triggered by `LB`/`RB` `CycleTab`).
    pub fn step_active_tab(&mut self, prev: bool, cx: &mut Context<Self>) {
        self.flush_auto_save(cx);
        let is_local = self.is_active_local_game(cx);
        let next_tab = self.ctrl.step_tab_for(prev, is_local);
        if next_tab == GameSettingTab::Shader {
            self.refresh_shader_cache_info(cx);
        }
        self.close_all_dropdowns(cx);
        self.active_scroll_handle()
            .set_offset(gpui::Point::new(gpui::Pixels::ZERO, gpui::Pixels::ZERO));
        self.pending_focus_node = Some(FocusNodeId::from(game_setting_tab_focus_id(next_tab)));
        cx.notify();
    }

    fn close_all_dropdowns(&self, cx: &mut Context<Self>) {
        self.shader_cache_size_dropdown.update(cx, |dd, cx| {
            dd.close(cx);
        });
        self.graphics_api_dropdown.update(cx, |dd, cx| {
            dd.close(cx);
        });
        self.local_proton_dropdown.update(cx, |dd, cx| {
            dd.close(cx);
        });
        self.local_steamrt_dropdown.update(cx, |dd, cx| {
            dd.close(cx);
        });
    }

    /// Returns the uninstall acknowledgement toggle entity (for reactive testing).
    pub fn ack_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.ack_toggle
    }

    /// Returns the shader cache size dropdown entity (for reactive testing).
    pub fn shader_cache_size_dropdown(&self) -> &Entity<SelectDropdown<u8>> {
        &self.shader_cache_size_dropdown
    }

    /// Returns the Graphics API dropdown entity (for reactive testing).
    pub fn graphics_api_dropdown(&self) -> &Entity<SelectDropdown<dolphin_domain::GraphicsApi>> {
        &self.graphics_api_dropdown
    }

    /// Returns the Local Runtime Proton dropdown entity.
    pub fn local_proton_dropdown(&self) -> &Entity<SelectDropdown<Option<String>>> {
        &self.local_proton_dropdown
    }

    /// Returns the Local Runtime SteamRT dropdown entity.
    pub fn local_steamrt_dropdown(
        &self,
    ) -> &Entity<SelectDropdown<Option<dolphin_domain::SteamRtVariant>>> {
        &self.local_steamrt_dropdown
    }

    /// Returns the `Enable Wayland` toggle entity (shown on the `LAUNCH` tab for all games).
    pub fn enable_wayland_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.enable_wayland_toggle
    }

    pub fn skip_official_launcher_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.skip_official_launcher_toggle
    }

    /// Returns the Local Runtime Prefer SDL toggle entity.
    pub fn local_sdl_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.local_sdl_toggle
    }

    /// Returns the Local Runtime Use WoW64 toggle entity.
    pub fn local_wow64_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.local_wow64_toggle
    }

    /// Returns the Local Runtime Anti-Cheat toggle entity.
    pub fn local_anticheat_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.local_anticheat_toggle
    }

    /// Returns the Local Runtime Voice Files toggle entity.
    pub fn local_voices_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.local_voices_toggle
    }

    /// Returns the tabs visible for the currently active installation.
    pub fn visible_tabs(&self, cx: &App) -> &'static [GameSettingTab] {
        game_setting_tabs_for(self.is_active_local_game(cx))
    }

    /// Returns the currently loaded shader cache info (for reactive testing).
    pub fn shader_cache_info(&self) -> Option<&ShaderCacheInfo> {
        self.ctrl.shader_cache_info.as_ref()
    }

    /// Returns whether the shader cache clear confirmation overlay is open.
    pub fn is_pending_shader_clear(&self) -> bool {
        self.ctrl.pending_shader_clear
    }

    /// Returns the effective prefix directory for the active install (custom override or default isolated path).
    pub(crate) fn game_prefix_dir(&self, cx: &gpui::App) -> std::path::PathBuf {
        let base = &self.session.read(cx).global_settings.default_prefix_dir;
        let is_local = self.is_active_local_game(cx);
        let custom = self
            .library
            .read(cx)
            .settings
            .get(&self.ctrl.install_id)
            .and_then(|s| s.local_runtime.prefix_path.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(custom_dir) = custom {
            return std::path::PathBuf::from(custom_dir);
        }
        if is_local {
            std::path::PathBuf::from(self.computed_local_prefix_path(cx))
        } else {
            dolphin_wine_prefix::game_prefix_path(std::path::Path::new(base), &self.ctrl.install_id)
        }
    }

    pub(crate) fn game_prefix_data_dir(&self, cx: &gpui::App) -> std::path::PathBuf {
        let game_prefix = self.game_prefix_dir(cx);
        let game_id = self
            .library
            .read(cx)
            .details
            .get(&self.ctrl.install_id)
            .map(|d| d.game_id.as_str())
            .unwrap_or(self.ctrl.install_id.as_str());
        let data_dir = dolphin_wine_prefix::resolve_game_prefix_data_path(&game_prefix, game_id);
        if data_dir.exists() {
            data_dir
        } else {
            game_prefix
        }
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
        let is_local_game = details_opt
            .as_ref()
            .map(|d| d.is_local_game)
            .or_else(|| card_opt.map(|c| c.is_local_game))
            .unwrap_or(false);
        let safe_initial_tab = if !is_local_game && initial_tab == GameSettingTab::LocalRuntime {
            GameSettingTab::Launch
        } else if is_local_game && initial_tab == GameSettingTab::Overview {
            GameSettingTab::LocalRuntime
        } else {
            initial_tab
        };
        let gen_id = self.ctrl.begin_sync_for_install(
            install_id,
            safe_initial_tab,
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

        self.ctrl.active_wuwa_quality = dolphin_ui_controllers::game_settings::resolve_active_wuwa_quality(
            current_settings.wuwa_quality,
            &self.ctrl.installed_optional_packages,
        );
        self.ctrl.pending_quality_download = None;
        self.active_graphics_api = current_settings.graphics_api;
        let api_idx = dolphin_domain::GraphicsApi::ALL
            .iter()
            .position(|&a| a == self.active_graphics_api)
            .unwrap_or(0);
        self.graphics_api_dropdown.update(cx, |dd, cx| {
            dd.set_selected_index(Some(api_idx), cx);
            dd.close(cx);
        });
        self.ctrl.active_shader_cache_size_gb =
            dolphin_domain::normalize_shader_cache_size_gb(current_settings.shader_cache_size_gb);
        let shader_idx = shader_cache_size_index(self.ctrl.active_shader_cache_size_gb);
        self.shader_cache_size_dropdown.update(cx, |dd, cx| {
            dd.set_selected_index(Some(shader_idx), cx);
        });
        self.refresh_shader_cache_info(cx);

        // 1. Text inputs
        self.is_syncing_install = true;
        self.auto_save_task = None;
        self.auto_save_dirty = false;
        self.last_synced_exe_path = current_settings.executable_path.clone();
        self.last_synced_toggles = (
            current_settings.enable_dolphin_hud,
            current_settings.enable_mangohud,
            current_settings.enable_gamemode,
            current_settings.enable_gamescope,
        );
        self.last_synced_enable_wayland = current_settings.enable_wayland;
        self.last_synced_skip_official_launcher = current_settings.skip_official_launcher;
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
        self.dolphin_hud_toggle.update(cx, |t, cx| {
            t.checked = current_settings.enable_dolphin_hud;
            cx.notify();
        });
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
        self.enable_wayland_toggle.update(cx, |t, cx| {
            t.checked = current_settings.enable_wayland;
            cx.notify();
        });
        self.skip_official_launcher_toggle.update(cx, |t, cx| {
            t.checked = current_settings.skip_official_launcher;
            cx.notify();
        });

        // 2b. Local Runtime controls (dropdowns + toggles)
        self.sync_local_runtime_controls(&current_settings.local_runtime, cx);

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
        self.is_syncing_install = false;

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
        if let Some(node_id) = self.pending_focus_node.take() {
            let scope_id = FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE);
            window.defer(cx, move |window, cx| {
                let _ = cx
                    .global_mut::<FocusEngine>()
                    .set_active_node(&scope_id, &node_id);
                window.refresh();
            });
        }
        let t = *cx.tokens();

        let is_local_game = self.is_active_local_game(cx);
        let active_tab = if !is_local_game && self.ctrl.active_tab == GameSettingTab::LocalRuntime {
            GameSettingTab::Launch
        } else if is_local_game && self.ctrl.active_tab == GameSettingTab::Overview {
            GameSettingTab::LocalRuntime
        } else {
            self.ctrl.active_tab
        };
        let visible_tabs = game_setting_tabs_for(is_local_game);
        let install_id = self.ctrl.install_id.clone();
        let lib_read = self.library.read(cx);
        let card = lib_read.installs.iter().find(|c| c.id == install_id);
        let display_name = card
            .map(|c| c.display_name.clone())
            .unwrap_or_else(|| install_id.clone());
        let installed_version = card
            .map(|c| c.installed_version.trim().to_string())
            .unwrap_or_default();

        // 1. Active Tab Content (shared identically between Desktop modal and Gamepad DetailView)
        let tab_content = match active_tab {
            GameSettingTab::Overview => self.render_overview_tab_in_modal(&t, cx),
            GameSettingTab::Launch => self.render_launch_tab(&t, window, cx).into_any_element(),
            GameSettingTab::Compat => self.render_compat_tab(&t, window, cx).into_any_element(),
            GameSettingTab::LocalRuntime => self
                .render_local_runtime_tab(&t, window, cx)
                .into_any_element(),
            GameSettingTab::Shader => self.render_shader_tab(&t, window, cx).into_any_element(),
            GameSettingTab::Manage => self.render_manage_tab(&t, window, cx).into_any_element(),
            GameSettingTab::Appearance => {
                self.render_appearance_tab(&t, window, cx).into_any_element()
            }
            GameSettingTab::Uninstall => {
                self.render_uninstall_tab(&t, window, cx).into_any_element()
            }
        };

        let root = if self.embedded_mode {
            let group = FocusGroup::new(GAME_SETTINGS_DETAIL_BODY_GROUP, tab_content)
                .scroll_handle(self.active_scroll_handle().clone())
                .spillover(
                    FocusDirection::Up,
                    "detail.tabs",
                    dolphin_components::focus::SpilloverPolicy::LastFocusedOrNearest,
                );
            div()
                .id("game_settings_embedded_root")
                .relative()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .track_focus(&self.focus_handle)
                .key_context("game_settings_modal")
                .child(group)
        } else {
            let mut tab_bar_inner = div()
                .flex()
                .items_center()
                .gap(t.scale.space_xs())
                .w_full()
                .border_b_1()
                .border_color(t.colors.border_divider)
                .pb(t.scale.space_xs());

            for tab in visible_tabs.iter().copied() {
                let is_selected = active_tab == tab;
                let tab_label = localized_game_setting_tab_label(tab, cx);
                let tab_id = game_setting_tab_focus_id(tab);
                tab_bar_inner = tab_bar_inner.child(
                    TabItem::new(tab_id, tab_label)
                        .active(is_selected)
                        .activation_mode(TabActivationMode::ImmediateOnFocus)
                        .sfx(ComponentSfxEvent::Move)
                        .enter_content_group("game_settings.body")
                        .on_select(Self::bind_action(cx, move |this, _, cx| {
                            this.flush_auto_save(cx);
                            this.ctrl.select_tab(tab);
                            this.close_all_dropdowns(cx);
                            if tab == GameSettingTab::Shader {
                                this.refresh_shader_cache_info(cx);
                            }
                            this.active_scroll_handle().set_offset(gpui::Point::new(
                                gpui::Pixels::ZERO,
                                gpui::Pixels::ZERO,
                            ));
                            cx.notify();
                        })),
                );
            }

            // Overview has no focusable controls in its body, so spill directly to the footer.
            let body_has_controls = active_tab != GameSettingTab::Overview;
            let tab_bar = FocusGroup::new("game_settings.tabs", tab_bar_inner).spillover(
                FocusDirection::Down,
                if body_has_controls {
                    "game_settings.body"
                } else {
                    "game_settings.footer"
                },
                dolphin_components::focus::SpilloverPolicy::LastFocusedOrNearest,
            );
            let body_group = FocusGroup::new("game_settings.body", tab_content)
                .spillover(
                    FocusDirection::Up,
                    "game_settings.tabs",
                    dolphin_components::focus::SpilloverPolicy::LastFocusedOrNearest,
                )
                .spillover(
                    FocusDirection::Down,
                    "game_settings.footer",
                    dolphin_components::focus::SpilloverPolicy::NearestSpatial,
                );

            let body = div()
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .w_full()
                .child(tab_bar)
                .child(body_group);

            let close_btn = Button::secondary(cx.tr("common.close"))
                .id("game_settings_close_btn")
                .focus_id("gs_close_btn")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost)
                .sfx(Some(ComponentSfxEvent::Back))
                .on_activate(Self::bind_action(cx, |this, _, cx| {
                    this.close(cx);
                }));

            let footer = FocusGroup::new(
                "game_settings.footer",
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(t.scale.space_sm())
                    .w_full()
                    .child(close_btn),
            )
            .spillover(
                FocusDirection::Up,
                if body_has_controls {
                    "game_settings.body"
                } else {
                    "game_settings.tabs"
                },
                dolphin_components::focus::SpilloverPolicy::LastFocusedOrNearest,
            );

            let entity_frame_close = cx.entity().clone();
            let entity_backdrop_close = cx.entity().clone();

            let (bg_path, icon_path, disk_size_bytes) = {
                let lib = self.library.read(cx);
                let card = lib.installs.iter().find(|c| c.id == self.ctrl.install_id);
                let details = lib.details.get(&self.ctrl.install_id);
                let gid = details
                    .map(|d| d.game_id.as_str())
                    .or_else(|| card.map(|c| c.game_id.as_str()));
                let cat = gid.and_then(|id| lib.catalog.iter().find(|g| g.id == id));

                let bg = card
                    .and_then(|c| c.background_image_path.clone())
                    .filter(|p| !p.trim().is_empty())
                    .or_else(|| {
                        details
                            .and_then(|d| d.background_image_path.clone())
                            .filter(|p| !p.trim().is_empty())
                    })
                    .or_else(|| {
                        cat.and_then(|g| g.background_image_path.clone())
                            .filter(|p| !p.trim().is_empty())
                    });
                let icon = dolphin_app_state::pick_game_icon_path([
                    card.and_then(|c| c.icon_path.as_deref()),
                    details.and_then(|d| d.icon_url.as_deref()),
                    cat.and_then(|g| g.icon_url.as_deref()),
                ])
                .map(str::to_string);
                let bytes = details.map(|d| d.installed_size_bytes).unwrap_or(0);
                (bg, icon, bytes)
            };

            let mut header_meta: Vec<(String, bool)> =
                vec![(cx.tr("game_settings.title").to_string(), false)];
            if !installed_version.is_empty()
                && !installed_version.eq_ignore_ascii_case("unknown")
                && installed_version != "0.0.0"
            {
                let ver_text = if installed_version.eq_ignore_ascii_case("local") {
                    cx.tr("common.local").to_string()
                } else {
                    dolphin_home_stage::overlays::format_install_version_badge(&installed_version)
                };
                header_meta.push((ver_text, true));
            }
            if disk_size_bytes > 0 {
                header_meta.push((dolphin_app_state::format_gb(disk_size_bytes), true));
            }

            let hero_header = crate::popups::render_modal_hero_header(
                bg_path.as_deref(),
                icon_path.as_deref(),
                &display_name,
                &header_meta,
                &t,
            );

            let frame = PopupFrame::new(display_name.clone(), body)
                .custom_header(hero_header)
                .body_scroll(self.body_scroll.clone())
                .footer(footer)
                .max_width(t.scale.modal_wide_max_width())
                .on_close(move |_window, cx| {
                    emit_component_sfx(cx, ComponentSfxEvent::Back);
                    entity_frame_close.update(cx, |this, cx| {
                        this.close(cx);
                    });
                });

            let modal_inner = div()
                .id("game_settings_modal_root")
                .relative()
                .size_full()
                .track_focus(&self.focus_handle)
                .key_context("game_settings_modal")
                .child(ModalBackdrop::new(frame).on_close(move |_window, cx| {
                    emit_component_sfx(cx, ComponentSfxEvent::Back);
                    entity_backdrop_close.update(cx, |this, cx| {
                        this.close(cx);
                    });
                }));

            let weak_cycle = cx.entity().downgrade();
            let weak_dismiss = cx.entity().downgrade();
            let scoped_modal = FocusScope::new(
                GAME_SETTINGS_MODAL_SCOPE,
                ScopeLayer::Modal,
                modal_inner,
            )
            .default_node(game_setting_tab_focus_id(active_tab))
            .on_cycle_tab(move |delta, _window, cx| {
                let _ = weak_cycle.update(cx, |this, cx| {
                    this.step_active_tab(delta < 0, cx);
                });
            })
            .on_dismiss(move |_window, cx| {
                let _ = weak_dismiss.update(cx, |this, cx| {
                    // Close the nested Appearance artwork search panel before dismissing the modal.
                    if this.ctrl.active_tab == GameSettingTab::Appearance
                        && this.appearance_search_kind.is_some()
                    {
                        this.close_appearance_search(cx);
                    } else {
                        this.close(cx);
                    }
                });
            });

            div()
                .id("game_settings_modal_shell")
                .absolute()
                .inset_0()
                .size_full()
                .child(scoped_modal)
        };

        self.apply_confirmation_overlays(root, &display_name, &t, cx)
    }
}

fn localized_game_setting_tab_label(tab: GameSettingTab, cx: &App) -> &'static str {
    match tab {
        GameSettingTab::Overview => cx.tr("game_settings.tab_overview"),
        GameSettingTab::Launch => cx.tr("game_settings.tab_launch"),
        GameSettingTab::Compat => cx.tr("game_settings.tab_compat"),
        GameSettingTab::LocalRuntime => cx.tr("game_settings.tab_local_runtime"),
        GameSettingTab::Shader => cx.tr("game_settings.tab_shader"),
        GameSettingTab::Manage => cx.tr("game_settings.tab_manage"),
        GameSettingTab::Appearance => cx.tr("game_settings.tab_appearance"),
        GameSettingTab::Uninstall => cx.tr("game_settings.tab_uninstall"),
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
    /// Builds `(title, description, OverviewViewModel)` for the currently synced install,
    /// reusing the exact same metadata and version/size resolution as Gamepad Mode Detail View.
    pub(crate) fn build_overview_view_model(
        &self,
        cx: &App,
    ) -> (String, String, crate::gamepad_mode::overview_tab::OverviewViewModel) {
        use crate::gamepad_mode::overview_tab::OverviewViewModel;

        let lib = self.library.read(cx);
        let install_id = &self.ctrl.install_id;
        let card = lib.installs.iter().find(|c| c.id == *install_id);
        let details = lib.details.get(install_id);
        let game_id = details
            .map(|d| d.game_id.as_str())
            .or_else(|| card.map(|c| c.game_id.as_str()));
        let catalog = game_id.and_then(|gid| lib.catalog.iter().find(|g| g.id == gid));

        let title = card
            .map(|c| c.display_name.clone())
            .or_else(|| catalog.map(|g| g.title.clone()))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| install_id.clone());

        let is_local_game = card.map(|c| c.is_local_game).unwrap_or(false);
        let installed_version = card
            .map(|c| c.installed_version.as_str())
            .or_else(|| details.map(|d| d.version.as_str()))
            .unwrap_or("");
        let latest_version = card.map(|c| c.latest_version.as_str());
        let is_installed = is_local_game || installed_version.trim() != "0.0.0";
        let disk_size_bytes = details.map(|d| d.installed_size_bytes).unwrap_or(0);

        let resolved = crate::gamepad_mode::resolve_detail_version_and_size(
            is_installed,
            is_local_game,
            installed_version,
            latest_version,
            disk_size_bytes,
            catalog.map(|g| g.installed_size_bytes).unwrap_or(0),
            catalog.map(|g| g.download_size_bytes).unwrap_or(0),
        );

        let vm = if is_local_game {
            OverviewViewModel::for_local_game(installed_version, &resolved.size_label)
        } else {
            OverviewViewModel::from_metadata(
                catalog.map(|g| &g.overview),
                &resolved.overview_installed_version,
                &resolved.size_label,
            )
        };

        let description = if is_local_game && catalog.is_none() {
            cx.tr("home.local_game_desc").to_string()
        } else {
            catalog
                .map(|g| g.description.clone())
                .unwrap_or_default()
        };

        (title, description, vm)
    }

    pub(crate) fn render_overview_tab_in_modal(
        &self,
        t: &DesignTokens,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let (title, description, vm) = self.build_overview_view_model(cx);
        crate::gamepad_mode::overview_tab::render_overview_tab(
            &title,
            &description,
            &vm,
            t,
            cx,
        )
    }

    /// Attaches an external scroll handle (the unified Detail View scroll container)
    /// when running in embedded mode so gamepad/keyboard focus scrolling moves the whole page.
    pub fn set_external_scroll(&mut self, scroll: ScrollHandle) {
        self.external_scroll = Some(scroll);
    }

    pub(crate) fn active_scroll_handle(&self) -> &ScrollHandle {
        if self.embedded_mode {
            self.external_scroll.as_ref().unwrap_or(&self.body_scroll)
        } else {
            &self.body_scroll
        }
    }

    /// Enables or disables embedded sheet mode (used inside Gamepad Mode Detail Sheet).
    pub fn set_embedded_mode(&mut self, embedded: bool, cx: &mut Context<Self>) {
        if self.embedded_mode != embedded {
            self.embedded_mode = embedded;
            self.pending_focus_node = None;
            cx.notify();
        }
    }

    /// Switches the active settings tab programmatically.
    pub fn set_active_tab(&mut self, tab: GameSettingTab, cx: &mut Context<Self>) {
        self.flush_auto_save(cx);
        let is_local_game = self.is_active_local_game(cx);
        let safe_tab = if !is_local_game && tab == GameSettingTab::LocalRuntime {
            GameSettingTab::Launch
        } else if is_local_game && tab == GameSettingTab::Overview {
            GameSettingTab::LocalRuntime
        } else {
            tab
        };
        self.ctrl.select_tab(safe_tab);
        if safe_tab == GameSettingTab::Shader {
            self.refresh_shader_cache_info(cx);
        }
        self.close_all_dropdowns(cx);
        self.active_scroll_handle()
            .set_offset(gpui::Point::new(gpui::Pixels::ZERO, gpui::Pixels::ZERO));
        self.pending_focus_node = None;
        cx.notify();
    }

    /// Returns `true` when Back/Escape should be consumed by text editing, an open dropdown,
    /// an open Appearance search sub-panel, or an inline confirmation overlay.
    pub fn is_capturing_back(&self, cx: &App) -> bool {
        self.is_editing_text(cx)
            || self.has_confirmation_overlay()
            || (self.ctrl.active_tab == GameSettingTab::Appearance
                && self.appearance_search_kind.is_some())
            || self.has_open_dropdown(cx)
    }

    /// Dismisses any active confirmation overlay, open dropdown, text edit state, or
    /// Appearance search sub-panel, returning `true` if handled.
    pub fn dismiss_back_capture(&mut self, cx: &mut Context<Self>) -> bool {
        if self.pending_prefix_relocate.is_some() {
            self.cancel_prefix_relocate(cx);
            return true;
        }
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
        if self.graphics_api_dropdown.read(cx).is_open() {
            self.graphics_api_dropdown.update(cx, |dd, cx| {
                dd.close(cx);
            });
            cx.notify();
            return true;
        }
        if self.local_proton_dropdown.read(cx).is_open() {
            self.local_proton_dropdown.update(cx, |dd, cx| {
                dd.close(cx);
            });
            cx.notify();
            return true;
        }
        if self.local_steamrt_dropdown.read(cx).is_open() {
            self.local_steamrt_dropdown.update(cx, |dd, cx| {
                dd.close(cx);
            });
            cx.notify();
            return true;
        }
        if cx
            .try_global::<FocusEngine>()
            .is_some_and(|e| e.is_capturing_text())
        {
            cx.global_mut::<FocusEngine>().exit_text_edit(None);
            self.flush_auto_save(cx);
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
}


#[cfg(test)]
mod tests;
