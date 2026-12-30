//! Split-pane 2-zone Settings panel shared across Classic Mode and Gamepad Mode.

mod about;
mod dolphin_hud;
mod downloads;
mod general;
mod helpers;
mod proton;
mod storage;
mod updates;
mod xxmi;

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Pixels, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    prelude::FluentBuilder, relative, svg,
};
use dolphin_app_state::format_bytes_compact;
use dolphin_backend_api::LauncherBackend;
use dolphin_components::focus::{
    FocusDirection, FocusGroup, FocusNodeId, FocusScope, ScopeLayer, SpilloverPolicy,
    TabActivationMode, is_node_visually_focused,
};
use dolphin_components::select_dropdown::SelectDropdown;
use dolphin_components::text_input::TextInput;
use dolphin_components::tooltip::{TooltipPlacement, TooltipWrapper};
use dolphin_components::{
    ActionCard, ActiveLocale, AppLocale, Button, ButtonSize, ButtonTone, ComponentSfxEvent,
    DesignTokens, FocusScrollArea, LocaleExt, SettingsRow, SettingsSection, SteppedSlider,
    SurfaceBorder, SurfacePadding, SurfaceRadius, SurfaceTone, TabItem, ThemeExt, ToggleSwitch,
};
use dolphin_domain::{
    AfterLaunchAction, AppUpdateOperationState, AppUpdateStatus, DolphinHudHealth,
    DolphinHudOperationState, DolphinHudStatus, FontSize, GlobalSettings, GlobalSettingsPatch,
    NativeProtonStatus, ProtonHealth, ProtonOperationState, ReleaseChangelogEntry, RunningState,
    UiScale, UpdateChannel, XxmiDeleteMode,
};
use dolphin_ui_controllers::launcher_settings::{
    LauncherSettingsState, XxmiDeletePrompt, after_launch_options, format_speed_limit_label,
    step_download_workers, step_speed_limit_kbps,
};

use crate::entities::{LibraryEntity, SessionEntity};
use crate::gamepad::{focus_glow_shadow, should_show_focus_ring};

use super::top_bar::{
    app_update_badge_count, hud_update_badge_count, proton_update_badge_count,
};


pub use helpers::{
    ABOUT_DISCORD_URL, ABOUT_GITHUB_URL, ABOUT_HUD_REPO_URL, ABOUT_PROTON_REPO_URL,
    ABOUT_WEBSITE_URL, BUG_REPORT_ISSUE_URL, GAME_REQUEST_ISSUE_URL, HUD_RELEASES_URL,
    LAUNCHER_RELEASES_URL, PROTON_RELEASES_URL, STEAMGRIDDB_API_PREFS_URL,
};
pub(crate) use helpers::{
    ChangelogLine, format_release_date, parse_changelog_lines, settings_category_badge_count,
};
use helpers::{
    ChangelogScope, check_update_button_label_key, render_status_action_bar,
    format_system_info_for_bug_report_localized, open_external_url, open_launcher_logs_dir,
    render_download_size_badge,
};
#[cfg(test)]
use helpers::download_size_badge_label;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsCategory {
    General,
    Downloads,
    Storage,
    Proton,
    LocalGame,
    DolphinHud,
    Xxmi,
    Updates,
    About,
}

impl SettingsCategory {
    /// Ordered list of all settings categories in the left rail.
    pub const ALL: [Self; 9] = [
        Self::General,
        Self::Downloads,
        Self::Storage,
        Self::Proton,
        Self::LocalGame,
        Self::DolphinHud,
        Self::Xxmi,
        Self::Updates,
        Self::About,
    ];

    /// Stable non-localized slug used for GPUI element IDs so focus/hover state persists across language switches.
    pub const fn id_slug(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Downloads => "downloads",
            Self::Storage => "storage",
            Self::Proton => "proton",
            Self::LocalGame => "local_game",
            Self::DolphinHud => "dolphin_hud",
            Self::Xxmi => "xxmi",
            Self::Updates => "updates",
            Self::About => "about",
        }
    }

    /// Display label for the category rail item and content header.
    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General & UI",
            Self::Downloads => "Downloads",
            Self::Storage => "Storage",
            Self::Proton => "Dolphin Proton",
            Self::LocalGame => "Configure Local Game",
            Self::DolphinHud => "Dolphin HUD",
            Self::Xxmi => "XXMI Mods",
            Self::Updates => "Launcher Updates",
            Self::About => "About",
        }
    }

    /// Localized display label for the category rail item and content header.
    pub fn localized_label(self, cx: &App) -> &'static str {
        match self {
            Self::General => cx.tr("settings.cat_general"),
            Self::Downloads => cx.tr("settings.cat_downloads"),
            Self::Storage => cx.tr("settings.cat_storage"),
            Self::Proton => cx.tr("settings.cat_proton"),
            Self::LocalGame => cx.tr("settings.cat_local_game"),
            Self::DolphinHud => cx.tr("settings.cat_dolphin_hud"),
            Self::Xxmi => cx.tr("settings.cat_xxmi"),
            Self::Updates => cx.tr("settings.cat_updates"),
            Self::About => cx.tr("settings.cat_about"),
        }
    }

    /// Localized short subtitle shown under the category header.
    ///
    /// Replaces the former hardcoded English `description()` helper so every
    /// visible subtitle stays synchronized with the active locale.
    pub fn localized_description(self, cx: &App) -> &'static str {
        match self {
            Self::General => cx.tr("settings.cat_general_desc"),
            Self::Downloads => cx.tr("settings.cat_downloads_desc"),
            Self::Storage => cx.tr("settings.cat_storage_desc"),
            Self::Proton => cx.tr("settings.cat_proton_desc"),
            Self::LocalGame => cx.tr("settings.cat_local_game_desc"),
            Self::DolphinHud => cx.tr("settings.cat_dolphin_hud_desc"),
            Self::Xxmi => cx.tr("settings.cat_xxmi_desc"),
            Self::Updates => cx.tr("settings.cat_updates_desc"),
            Self::About => cx.tr("settings.cat_about_desc"),
        }
    }

    /// Embedded vector SVG icon path for this category.
    pub const fn icon_path(self) -> &'static str {
        match self {
            Self::General => "icons/sliders.svg",
            Self::Downloads => "icons/download.svg",
            Self::Storage => "icons/folder.svg",
            Self::Proton => "icons/cpu.svg",
            Self::LocalGame => "icons/layers.svg",
            Self::DolphinHud => "icons/monitor.svg",
            Self::Xxmi => "icons/sliders.svg",
            Self::Updates => "icons/refresh.svg",
            Self::About => "icons/globe.svg",
        }
    }
}

type OpenGameSettingsCallback = Rc<dyn Fn(String, &mut App)>;
type RequestCloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Dedicated 2-zone split-pane Settings panel shared across Classic Mode and Gamepad Mode.
type MenuBoundsCell = Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>;

pub struct SettingsPanel {
    pub(super) backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    pub(super) session: Entity<SessionEntity>,
    pub(super) state: LauncherSettingsState,

    pub(super) active_category: SettingsCategory,
    pub(super) inline_prompt_choice: usize,
    pub(super) local_game_tab: super::local_game_settings::LocalGameTab,
    pub(super) local_game_proton_tab: dolphin_domain::ProtonVariant,
    pub(super) local_game_uninstall_prompt:
        Option<super::local_game_settings::LocalGameUninstallPrompt>,
    pub(super) local_game_path_copied: bool,
    pub(super) local_game_copied_task_gen: usize,
    pub(super) local_game_default_proton_dropdown: Entity<SelectDropdown<Option<String>>>,
    pub(super) local_game_default_steamrt_dropdown:
        Entity<SelectDropdown<dolphin_domain::SteamRtVariant>>,
    pub(super) local_game_anticheat_toggle: Entity<ToggleSwitch>,
    pub(super) local_game_voices_toggle: Entity<ToggleSwitch>,
    pub(super) local_game_path_tooltip: Entity<TooltipWrapper>,

    gamepad_mode_ui_toggle: Entity<ToggleSwitch>,
    language_dropdown: Entity<SelectDropdown<AppLocale>>,
    ui_scale_slider: Entity<SteppedSlider>,
    font_size_slider: Entity<SteppedSlider>,
    ui_sound_effects_toggle: Entity<ToggleSwitch>,
    startup_video_toggle: Entity<ToggleSwitch>,
    navigation_guide_toggle: Entity<ToggleSwitch>,
    brand_logo_toggle: Entity<ToggleSwitch>,
    steamgriddb_api_key_input: Entity<TextInput>,
    allow_downloads_while_playing_toggle: Entity<ToggleSwitch>,
    auto_check_updates_toggle: Entity<ToggleSwitch>,
    xxmi_master_toggle: Entity<ToggleSwitch>,
    xxmi_game_toggles: std::collections::HashMap<dolphin_domain::XxmiPackageId, Entity<ToggleSwitch>>,
    xxmi_del_tooltips: std::collections::HashMap<dolphin_domain::XxmiPackageId, Entity<TooltipWrapper>>,
    xxmi_del_tooltip_state:
        std::collections::HashMap<dolphin_domain::XxmiPackageId, (bool, bool, &'static str)>,
    xxmi_prompt_scrolled_key: Rc<std::cell::RefCell<Option<String>>>,
    nrmm_auto_launch_toggle: Entity<ToggleSwitch>,

    scroll_handle: ScrollHandle,
    pub(super) editing_text: bool,
    expanded_proton_changelog: Option<String>,
    expanded_hud_changelog: Option<String>,
    expanded_launcher_changelog: Option<String>,
    hud_preview_lightbox_open: bool,
    local_game_guide_lightbox_open: bool,
    system_info_copied: bool,
    storage_active_tab: storage::StorageActiveTab,
    pub(super) storage_summaries: Vec<dolphin_domain::InstallStorageSummary>,
    pub(super) storage_is_refreshing: bool,
    pub(super) checking_app_update: bool,
    pub(super) checking_proton_update: bool,
    pub(super) checking_hud_update: bool,
    pub(super) checking_xxmi_updates: bool,
    pub(super) storage_open_row_menu: Option<String>,
    pub(super) storage_menu_index: usize,
    pub(super) storage_menu_focus_handle: FocusHandle,
    pub(super) storage_menu_bounds: std::cell::RefCell<std::collections::HashMap<String, MenuBoundsCell>>,
    pub(super) storage_confirm_uninstall_id: Option<String>,
    pub(super) on_open_game_settings: Option<OpenGameSettingsCallback>,
    on_request_close: Option<RequestCloseCallback>,
    pub(super) pending_focus_node: Option<FocusNodeId>,
    scope_active: bool,
}

impl SettingsPanel {
    /// Creates a new [`SettingsPanel`] bound to `backend`, `library`, and `session`.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_settings = session.read(cx).global_settings.clone();

        let panel_weak = cx.entity().downgrade();
        let initial_locale = AppLocale::from_code(&initial_settings.locale);
        let language_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                AppLocale::ALL.to_vec(),
                |loc: &AppLocale| SharedString::from(loc.native_label()),
                cx,
            )
            .focus_id("gp_set_language_dropdown");
            let idx = AppLocale::ALL.iter().position(|&l| l == initial_locale);
            dd.set_selected_index(idx, cx);
            let weak = panel_weak.clone();
            dd.on_select = Some(Rc::new(move |loc: &AppLocale, _window, cx| {
                let chosen = *loc;
                let _ = weak.update(cx, |this, cx| {
                    this.apply_language_selection(chosen, cx);
                });
            }));
            dd
        });
        let ui_scale_slider = cx.new(|_| {
            let weak = panel_weak.clone();
            SteppedSlider::new(
                "gp_set_ui_scale",
                UiScale::MIN_PERCENT,
                UiScale::MAX_PERCENT,
                UiScale::STEP_PERCENT,
                UiScale::DEFAULT_PERCENT,
                initial_settings.ui_scale.percent(),
            )
            // Prevent inline right-side slider from cone-jumping diagonally up-left to Classic Mode.
            .neighbors(dolphin_components::focus::FocusNeighbors {
                left: Some(FocusNodeId::from("settings_rail_general")),
                ..Default::default()
            })
            .on_change(move |percent, cx| {
                let chosen = UiScale::from_percent(percent);
                let _ = weak.update(cx, |this, cx| {
                    this.apply_ui_scale_selection(chosen, cx);
                });
            })
        });
        let font_size_slider = cx.new(|_| {
            let weak = panel_weak.clone();
            SteppedSlider::new(
                "gp_set_font_size",
                FontSize::MIN_PERCENT,
                FontSize::MAX_PERCENT,
                FontSize::STEP_PERCENT,
                FontSize::DEFAULT_PERCENT,
                initial_settings.font_size.percent(),
            )
            // Prevent inline right-side slider from cone-jumping diagonally up-left to Classic Mode.
            .neighbors(dolphin_components::focus::FocusNeighbors {
                left: Some(FocusNodeId::from("settings_rail_general")),
                ..Default::default()
            })
            .on_change(move |percent, cx| {
                let chosen = FontSize::from_percent(percent);
                let _ = weak.update(cx, |this, cx| {
                    this.apply_font_size_selection(chosen, cx);
                });
            })
        });
        let gamepad_mode_ui_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.gamepad_mode_ui));
        let ui_sound_effects_toggle = cx.new(|_| {
            ToggleSwitch::new(initial_settings.ui_sound_effects).focus_id("gp_set_toggle_ui_sfx")
        });
        let startup_video_toggle = cx.new(|_| {
            ToggleSwitch::new(initial_settings.startup_video_enabled)
                .focus_id("gp_set_toggle_startup_video")
        });
        let navigation_guide_toggle = cx.new(|_| {
            ToggleSwitch::new(initial_settings.show_navigation_guide)
                .focus_id("gp_set_toggle_navigation_guide")
        });
        let brand_logo_toggle = cx.new(|_| {
            ToggleSwitch::new(initial_settings.show_brand_logo).focus_id("gp_set_toggle_brand_logo")
        });
        let sgdb_placeholder = cx.tr("settings.general_sgdb_placeholder");
        let steamgriddb_api_key_input = cx.new(|cx| {
            let mut input = TextInput::new(cx)
                .focus_id("gp_set_sgdb_api_key_input")
                .placeholder(sgdb_placeholder);
            input.set_text(initial_settings.steamgriddb_api_key.clone(), cx);
            input
        });
        let allow_downloads_while_playing_toggle = cx.new(|_| {
            ToggleSwitch::new(initial_settings.allow_downloads_while_playing)
                .focus_id("gp_set_toggle_allow_downloads")
        });
        let auto_check_updates_toggle = cx.new(|_| {
            ToggleSwitch::new(initial_settings.auto_check_updates)
                .focus_id("gp_set_toggle_auto_check_updates")
                .neighbors(dolphin_components::focus::FocusNeighbors {
                    up: Some(FocusNodeId::from("gp_set_update_channel_beta")),
                    ..Default::default()
                })
        });

        let initial_xxmi = session.read(cx).xxmi.clone();
        let xxmi_master_toggle = cx.new(|_| {
            let weak = panel_weak.clone();
            ToggleSwitch::new(initial_xxmi.enabled)
                .focus_id("gp_set_toggle_xxmi_master")
                .on_toggle(move |checked, _window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.set_xxmi_enabled(checked, cx);
                });
            })
        });
        let mut xxmi_game_toggles = std::collections::HashMap::new();
        for pkg_id in dolphin_domain::XxmiPackageId::GAME_PACKAGES {
            let pkg_state = initial_xxmi.package(pkg_id);
            let installed = pkg_state.is_some_and(|p| p.installed);
            let enabled = pkg_state.is_some_and(|p| p.installed && p.enabled);
            let weak = panel_weak.clone();
            let game_id = pkg_id.game_id().unwrap_or_default().to_string();
            let toggle = cx.new(|_| {
                let mut sw = ToggleSwitch::new(enabled)
                    .focus_id(format!("gp_set_toggle_xxmi_{}", pkg_id.short_code()))
                    .on_toggle(move |checked, _window, cx| {
                    let gid = game_id.clone();
                    let _ = weak.update(cx, |this, cx| {
                        this.set_xxmi_game_enabled(gid, checked, cx);
                    });
                });
                sw.disabled = !installed;
                sw
            });
            xxmi_game_toggles.insert(pkg_id, toggle);
        }
        let mut xxmi_del_tooltips = std::collections::HashMap::new();
        for pkg_id in dolphin_domain::XxmiPackageId::GAME_PACKAGES {
            let pkg_state = initial_xxmi.package(pkg_id);
            let initial_installed = pkg_state.is_some_and(|p| p.installed);
            let initial_tip = if initial_installed {
                cx.tr("common.delete")
            } else {
                cx.tr("settings.prefixes_delete_data")
            };
            let weak_for_read = panel_weak.clone();
            let weak_for_act = panel_weak.clone();
            let sess_for_btn = session.clone();
            let tooltip = cx.new(move |_| {
                let weak_read = weak_for_read.clone();
                let weak_act = weak_for_act.clone();
                let sess = sess_for_btn.clone();
                TooltipWrapper::new(
                    move |_window, cx| {
                        let t = cx.tokens();
                        let (overview, running_state) = {
                            let s = sess.read(cx);
                            (s.xxmi.clone(), s.running_state)
                        };
                        let any_busy = overview.packages.iter().any(|p| p.busy) || overview.nrmm.busy;
                        let checking = weak_read
                            .read_with(cx, |p, _| p.checking_xxmi_updates || overview.checking_updates)
                            .unwrap_or(overview.checking_updates);
                        let delete_disabled =
                            checking || any_busy || running_state != RunningState::Idle;
                        let installed = overview.package(pkg_id).is_some_and(|p| p.installed);
                        let code = pkg_id.short_code();
                        let (btn_id, label) = if installed {
                            (format!("gp_set_xxmi_del_btn_{code}"), cx.tr("common.delete"))
                        } else {
                            (
                                format!("gp_set_xxmi_del_data_btn_{code}"),
                                cx.tr("settings.prefixes_delete_data"),
                            )
                        };
                        let icon_color = if delete_disabled {
                            t.colors.text_muted
                        } else {
                            t.colors.text_on_accent
                        };
                        let weak_cb = weak_act.clone();
                        Button::new(label)
                            .id(btn_id.clone())
                            .focus_id(btn_id)
                            .tone(ButtonTone::Danger)
                            .size(ButtonSize::Sm)
                            .icon_only(true)
                            .disabled(delete_disabled)
                            .icon(
                                svg()
                                    .path("icons/trash.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(icon_color),
                            )
                            .on_activate(move |_, cx| {
                                let _ = weak_cb.update(cx, |this, cx| {
                                    if installed {
                                        this.state.request_xxmi_package_delete_menu(pkg_id);
                                    } else {
                                        this.state.request_xxmi_package_delete_confirm(
                                            pkg_id,
                                            XxmiDeleteMode::CleanRemove,
                                        );
                                    }
                                    this.inline_prompt_choice = 0;
                                    cx.notify();
                                });
                            })
                    },
                    initial_tip,
                )
                .placement(TooltipPlacement::Top)
            });
            xxmi_del_tooltips.insert(pkg_id, tooltip);
        }
        let nrmm_auto_launch_toggle = cx.new(|_| {
            let weak = panel_weak.clone();
            let mut sw = ToggleSwitch::new(initial_xxmi.nrmm.installed && initial_xxmi.nrmm.auto_launch)
                .focus_id("gp_set_toggle_nrmm_auto_launch")
                .on_toggle(move |checked, _window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.set_nrmm_auto_launch(checked, cx);
                    });
                });
            sw.disabled = !initial_xxmi.nrmm.installed;
            sw
        });

        cx.observe(&gamepad_mode_ui_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().gamepad_mode_ui {
                this.set_gamepad_mode_ui(checked, cx);
            }
        })
        .detach();

        cx.observe(&ui_sound_effects_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().ui_sound_effects {
                this.set_ui_sound_effects(checked, cx);
            }
        })
        .detach();

        cx.observe(&startup_video_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().startup_video_enabled {
                this.set_startup_video_enabled(checked, cx);
            }
        })
        .detach();

        cx.observe(&navigation_guide_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().show_navigation_guide {
                this.set_show_navigation_guide(checked, cx);
            }
        })
        .detach();

        cx.observe(&brand_logo_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.last_synced_settings().show_brand_logo {
                this.set_show_brand_logo(checked, cx);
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

        cx.observe(&auto_check_updates_toggle, |this, toggle, cx| {
            let checked = toggle.read(cx).checked;
            if checked != this.state.auto_check_updates() {
                this.set_auto_check_updates(checked, cx);
            }
        })
        .detach();

        let initial_local_runtime = session.read(cx).local_runtime.clone();
        let local_game_default_proton_dropdown =
            super::local_game_settings::build_default_proton_dropdown(
                &initial_local_runtime,
                panel_weak.clone(),
                cx,
            );
        let local_game_default_steamrt_dropdown =
            super::local_game_settings::build_default_steamrt_dropdown(
                &initial_local_runtime,
                panel_weak.clone(),
                cx,
            );
        let local_game_anticheat_toggle = cx.new(|_| {
            let weak = panel_weak.clone();
            let mut sw = ToggleSwitch::new(
                initial_local_runtime.status.anticheat_installed
                    && initial_local_runtime.settings.default_anticheat_enabled,
            )
            .focus_id("gp_set_local_game_anticheat_toggle")
            .on_toggle(move |checked, _window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.set_local_game_default_anticheat(checked, cx);
                });
            });
            sw.disabled = !initial_local_runtime.status.anticheat_installed;
            sw
        });
        let local_game_voices_toggle = cx.new(|_| {
            let weak = panel_weak.clone();
            let mut sw = ToggleSwitch::new(
                initial_local_runtime.status.voices_installed
                    && initial_local_runtime.settings.default_voices_enabled,
            )
            .focus_id("gp_set_local_game_voices_toggle")
            .on_toggle(move |checked, _window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.set_local_game_default_voices(checked, cx);
                });
            });
            sw.disabled = !initial_local_runtime.status.voices_installed;
            sw
        });
        let initial_runtime_dir = initial_local_runtime.status.runtime_dir.clone();
        let local_game_path_tooltip = cx.new(|_| {
            TooltipWrapper::new(|_window, _cx| div(), initial_runtime_dir)
                .placement(TooltipPlacement::Bottom)
        });

        cx.observe(&session, |this, sess, cx| {
            let next_settings = sess.read(cx).global_settings.clone();
            this.sync_from_session(&next_settings, cx);
            this.sync_xxmi_toggles_from_session(cx);
            this.sync_local_game_controls_from_session(cx);
        })
        .detach();

        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|this, cx| {
            let placeholder = cx.tr("settings.general_sgdb_placeholder");
            this.steamgriddb_api_key_input.update(cx, |ti, cx| {
                ti.set_placeholder(placeholder, cx);
            });
            this.notify_xxmi_del_tooltips(cx);
            cx.notify();
        })
        .detach();

        Self {
            backend,
            library,
            session,
            state: LauncherSettingsState::new(initial_settings),
            active_category: SettingsCategory::General,
            inline_prompt_choice: 0,
            local_game_tab: super::local_game_settings::LocalGameTab::General,
            local_game_proton_tab: dolphin_domain::ProtonVariant::Ge,
            local_game_uninstall_prompt: None,
            local_game_path_copied: false,
            local_game_copied_task_gen: 0,
            local_game_default_proton_dropdown,
            local_game_default_steamrt_dropdown,
            local_game_anticheat_toggle,
            local_game_voices_toggle,
            local_game_path_tooltip,
            gamepad_mode_ui_toggle,
            language_dropdown,
            ui_scale_slider,
            font_size_slider,
            ui_sound_effects_toggle,
            startup_video_toggle,
            navigation_guide_toggle,
            brand_logo_toggle,
            steamgriddb_api_key_input,
            allow_downloads_while_playing_toggle,
            auto_check_updates_toggle,
            xxmi_master_toggle,
            xxmi_game_toggles,
            xxmi_del_tooltips,
            xxmi_del_tooltip_state: std::collections::HashMap::new(),
            xxmi_prompt_scrolled_key: Rc::new(std::cell::RefCell::new(None)),
            nrmm_auto_launch_toggle,
            scroll_handle: ScrollHandle::new(),
            editing_text: false,
            expanded_proton_changelog: None,
            expanded_hud_changelog: None,
            expanded_launcher_changelog: None,
            hud_preview_lightbox_open: false,
            local_game_guide_lightbox_open: false,
            system_info_copied: false,
            storage_active_tab: storage::StorageActiveTab::Games,
            storage_summaries: Vec::new(),
            storage_is_refreshing: false,
            checking_app_update: false,
            checking_proton_update: false,
            checking_hud_update: false,
            checking_xxmi_updates: false,
            storage_open_row_menu: None,
            storage_menu_index: 0,
            storage_menu_focus_handle: cx.focus_handle(),
            storage_menu_bounds: std::cell::RefCell::new(std::collections::HashMap::new()),
            storage_confirm_uninstall_id: None,
            on_open_game_settings: None,
            on_request_close: None,
            pending_focus_node: None,
            scope_active: true,
        }
    }

    /// Enables or disables mounting the `settings_panel` `FocusScope` (false during close animation).
    pub fn set_scope_active(&mut self, active: bool) {
        self.scope_active = active;
    }

    /// Sets the callback invoked when the `settings_panel` scope dismisses on `Back`/`Esc`.
    pub fn set_on_request_close(&mut self, handler: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_request_close = Some(Rc::new(handler));
    }

    pub(super) fn bind_action(
        cx: &Context<Self>,
        handler: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let weak = cx.entity().downgrade();
        move |window, cx| {
            let _ = weak.update(cx, |this, cx| {
                handler(this, window, cx);
            });
        }
    }

    /// Sets the callback invoked when a Storage game row requests opening Game Settings.
    pub fn set_on_open_game_settings(&mut self, callback: OpenGameSettingsCallback) {
        self.on_open_game_settings = Some(callback);
    }

    /// Returns the currently selected category in the left rail.
    pub fn active_category(&self) -> SettingsCategory {
        self.active_category
    }

    /// Selects a category directly (for integration tests verifying category transitions).
    pub fn select_category_for_test(&mut self, category: SettingsCategory, cx: &mut Context<Self>) {
        self.select_category(category, cx);
    }

    /// Returns `true` while a settings text input is in two-stage edit mode.
    pub fn is_editing_text(&self) -> bool {
        self.editing_text
    }

    /// Exits two-stage text editing mode if active and blurs the input.
    pub fn exit_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_editing = std::mem::take(&mut self.editing_text);
        let was_focused = self
            .steamgriddb_api_key_input
            .focus_handle(cx)
            .is_focused(window);
        if was_editing || was_focused {
            window.blur(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Returns focus handles of all embedded text inputs for stale-focus cleanup on drawer close.
    pub fn text_input_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        vec![self.steamgriddb_api_key_input.focus_handle(cx)]
    }

    /// Returns `true` when an inline destructive confirmation or choice banner is active.
    pub fn has_inline_confirmation(&self) -> bool {
        self.state.has_any_delete_or_reinstall_prompt()
            || self.local_game_uninstall_prompt.is_some()
            || self.storage_confirm_uninstall_id.is_some()
    }

    /// Returns `true` when `Back` (`B` / `Esc`) should be captured by the panel rather than closing the drawer.
    pub fn is_capturing_back(&self, cx: &App) -> bool {
        self.hud_preview_lightbox_open
            || self.local_game_guide_lightbox_open
            || self.is_editing_text()
            || self.language_dropdown.read(cx).is_open()
            || self.local_game_default_proton_dropdown.read(cx).is_open()
            || self.local_game_default_steamrt_dropdown.read(cx).is_open()
            || self.storage_open_row_menu.is_some()
            || self.has_inline_confirmation()
    }

    /// Returns the embedded language selector dropdown entity.
    pub fn language_dropdown(&self) -> &Entity<SelectDropdown<AppLocale>> {
        &self.language_dropdown
    }

    /// Returns `true` when the Dolphin HUD overview preview lightbox is open.
    pub fn is_hud_preview_lightbox_open(&self) -> bool {
        self.hud_preview_lightbox_open
    }

    /// Opens the frameless Dolphin HUD overview preview lightbox.
    pub fn open_hud_preview_lightbox(&mut self, cx: &mut Context<Self>) {
        if !self.hud_preview_lightbox_open {
            self.hud_preview_lightbox_open = true;
            cx.notify();
        }
    }

    /// Closes the frameless Dolphin HUD overview preview lightbox.
    pub fn close_hud_preview_lightbox(&mut self, cx: &mut Context<Self>) {
        if self.hud_preview_lightbox_open {
            self.hud_preview_lightbox_open = false;
            cx.notify();
        }
    }

    /// Returns `true` when the Local Game guide preview lightbox is open.
    pub fn is_local_game_guide_lightbox_open(&self) -> bool {
        self.local_game_guide_lightbox_open
    }

    /// Opens the frameless Local Game guide preview lightbox.
    pub fn open_local_game_guide_lightbox(&mut self, cx: &mut Context<Self>) {
        if !self.local_game_guide_lightbox_open {
            self.local_game_guide_lightbox_open = true;
            cx.notify();
        }
    }

    /// Closes the frameless Local Game guide preview lightbox.
    pub fn close_local_game_guide_lightbox(&mut self, cx: &mut Context<Self>) {
        if self.local_game_guide_lightbox_open {
            self.local_game_guide_lightbox_open = false;
            cx.notify();
        }
    }

    /// Dismisses open lightboxes, active text-edit state, an open dropdown, an inline confirmation banner, or steps back from `Content` to `Rail`.
    pub fn dismiss_back_capture(&mut self, cx: &mut Context<Self>) -> bool {
        if self.hud_preview_lightbox_open {
            self.hud_preview_lightbox_open = false;
            cx.notify();
            return true;
        }
        if self.local_game_guide_lightbox_open {
            self.local_game_guide_lightbox_open = false;
            cx.notify();
            return true;
        }
        if self.language_dropdown.read(cx).is_open() {
            self.language_dropdown.update(cx, |dd, cx| dd.close(cx));
            cx.notify();
            return true;
        }
        if self.local_game_default_proton_dropdown.read(cx).is_open() {
            self.local_game_default_proton_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            cx.notify();
            return true;
        }
        if self.local_game_default_steamrt_dropdown.read(cx).is_open() {
            self.local_game_default_steamrt_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            cx.notify();
            return true;
        }
        if self.storage_open_row_menu.is_some() {
            self.storage_open_row_menu = None;
            self.storage_menu_index = 0;
            cx.notify();
            return true;
        }
        if std::mem::take(&mut self.editing_text) {
            cx.notify();
            return true;
        }
        self.cancel_inline_confirmation(cx)
    }

    /// Places initial focus cleanly in the left rail and resets scroll when the drawer opens.
    pub fn on_drawer_opened(&mut self, cx: &mut Context<Self>) {
        self.inline_prompt_choice = 0;
        self.hud_preview_lightbox_open = false;
        self.local_game_guide_lightbox_open = false;
        self.language_dropdown.update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_proton_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_steamrt_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.editing_text = false;
        self.state.clear_all_delete_prompts();
        self.local_game_uninstall_prompt = None;
        self.storage_open_row_menu = None;
        self.storage_menu_index = 0;
        self.storage_confirm_uninstall_id = None;
        self.reset_content_scroll();
        cx.notify();
    }

    /// Focuses `General & UI` → `SteamGridDbApiKey` inside the content pane and queues
    /// scroll-into-view.
    ///
    /// Must be called after `GlobalHud::open_drawer(GlobalDrawer::Settings, cx)` so
    /// `on_drawer_opened()` does not overwrite `active_zone` and `focused_row`.
    pub fn focus_steamgriddb_api_key(&mut self, cx: &mut Context<Self>) {
        self.active_category = SettingsCategory::General;
        self.pending_focus_node = Some(FocusNodeId::from("gp_set_sgdb_api_key_input"));
        self.inline_prompt_choice = 0;
        self.editing_text = false;
        self.state.clear_all_delete_prompts();
        self.local_game_uninstall_prompt = None;
        cx.notify();
    }

    /// Switches directly to the `Dolphin HUD` settings category and focuses its first enabled
    /// action button (`Check Update`), falling back to the preview thumbnail when busy.
    pub fn focus_dolphin_hud(&mut self, cx: &mut Context<Self>) {
        let check_disabled = self.hud_check_state(&self.session.read(cx).dolphin_hud).1;
        let target = if check_disabled {
            "gp_set_hud_preview_thumb"
        } else {
            "gp_set_hud_check_btn"
        };
        self.active_category = SettingsCategory::DolphinHud;
        self.pending_focus_node = Some(FocusNodeId::from(target));
        self.inline_prompt_choice = 0;
        self.editing_text = false;
        self.state.clear_all_delete_prompts();
        self.local_game_uninstall_prompt = None;
        cx.notify();
    }

    /// Resets category, focus zone, inline confirmation, text-edit state, and cached bounds.
    pub fn reset_state(&mut self, cx: &mut Context<Self>) {
        self.active_category = SettingsCategory::General;
        self.inline_prompt_choice = 0;
        self.hud_preview_lightbox_open = false;
        self.local_game_guide_lightbox_open = false;
        self.language_dropdown.update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_proton_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_steamrt_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.editing_text = false;
        self.state.clear_all_delete_prompts();
        self.local_game_uninstall_prompt = None;
        self.reset_content_scroll();
    }

    fn reset_content_scroll(&self) {
        let mut offset = self.scroll_handle.offset();
        offset.y = Pixels::from(0.0);
        self.scroll_handle.set_offset(offset);
    }

    fn select_category(&mut self, category: SettingsCategory, cx: &mut Context<Self>) {
        if self.active_category != category {
            self.active_category = category;
                self.language_dropdown.update(cx, |dd, cx| dd.close(cx));
            self.local_game_default_proton_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            self.local_game_default_steamrt_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            self.editing_text = false;
            self.state.clear_all_delete_prompts();
            self.local_game_uninstall_prompt = None;
            self.storage_open_row_menu = None;
            self.storage_menu_index = 0;
            self.storage_confirm_uninstall_id = None;
            self.inline_prompt_choice = 0;
            *self.xxmi_prompt_scrolled_key.borrow_mut() = None;
            self.reset_content_scroll();
            self.notify_xxmi_del_tooltips(cx);
            if category == SettingsCategory::LocalGame {
                self.refresh_local_runtime_overview_async(cx);
            } else if category == SettingsCategory::Storage {
                self.refresh_storage_summary_async(cx);
            }
        }
        cx.notify();
    }

    fn step_category(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let current_idx = SettingsCategory::ALL
            .iter()
            .position(|&c| c == self.active_category)
            .unwrap_or(0) as isize;
        let max_idx = (SettingsCategory::ALL.len() - 1) as isize;
        let next_idx = (current_idx + delta).clamp(0, max_idx) as usize;
        let next_cat = SettingsCategory::ALL[next_idx];
        if next_cat != self.active_category {
            self.active_category = next_cat;
                self.language_dropdown.update(cx, |dd, cx| dd.close(cx));
            self.local_game_default_proton_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            self.local_game_default_steamrt_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            self.editing_text = false;
            self.state.clear_all_delete_prompts();
            self.local_game_uninstall_prompt = None;
            self.storage_open_row_menu = None;
            self.storage_menu_index = 0;
            self.storage_confirm_uninstall_id = None;
            self.inline_prompt_choice = 0;
            *self.xxmi_prompt_scrolled_key.borrow_mut() = None;
            self.reset_content_scroll();
            self.notify_xxmi_del_tooltips(cx);
            if next_cat == SettingsCategory::LocalGame {
                self.refresh_local_runtime_overview_async(cx);
            } else if next_cat == SettingsCategory::Storage {
                self.refresh_storage_summary_async(cx);
            }
            cx.notify();
            true
        } else {
            false
        }
    }

    fn cancel_inline_confirmation(&mut self, cx: &mut Context<Self>) -> bool {
        let mut cancelled = false;
        if self.storage_confirm_uninstall_id.take().is_some()
            || self.local_game_uninstall_prompt.take().is_some()
            || self.state.step_back_xxmi_delete_prompt()
        {
            cancelled = true;
        } else if let Some((pkg, prompt)) = self.state.xxmi_package_delete_prompt() {
            let installed = self
                .session
                .read(cx)
                .xxmi
                .package(pkg)
                .is_some_and(|p| p.installed);
            if matches!(prompt, XxmiDeletePrompt::Confirm(_)) && !installed {
                self.state.cancel_xxmi_package_delete();
            } else {
                self.state.step_back_xxmi_package_delete_prompt();
            }
            cancelled = true;
        } else if self.state.has_any_delete_or_reinstall_prompt() {
            self.state.clear_all_delete_prompts();
            cancelled = true;
        }
        if cancelled {
            self.inline_prompt_choice = 0;
            cx.notify();
        }
        cancelled
    }

    fn execute_inline_confirmation(&mut self, cx: &mut Context<Self>) {
        let choice = self.inline_prompt_choice;
        self.inline_prompt_choice = 0;
        if let Some(install_id) = self.storage_confirm_uninstall_id.take() {
            let is_local = self
                .library
                .read(cx)
                .installs
                .iter()
                .find(|i| i.id == install_id)
                .is_some_and(|i| i.is_local_game);
            self.execute_storage_uninstall(install_id, is_local, cx);
        } else if let Some(target) = self.local_game_uninstall_prompt.take() {
            self.execute_local_game_uninstall(target, cx);
        } else if let Some(target) = self.state.confirm_delete_prefix().cloned() {
            self.delete_prefix_confirmed(target.name, cx);
        } else if let Some((pfx, install_id)) = self.state.confirm_delete_game_in_prefix().cloned()
        {
            self.delete_game_data_in_prefix_confirmed(pfx, install_id, cx);
        } else if self.state.consume_delete_hud_confirmation() {
            self.delete_dolphin_hud_confirmed(cx);
        } else if let Some(prompt) = self.state.xxmi_delete_prompt() {
            match prompt {
                XxmiDeletePrompt::ChooseMode => {
                    let has_runtime = self.session.read(cx).xxmi.has_any_installed_runtime();
                    let mode = match (has_runtime, choice) {
                        (true, 1) => Some(XxmiDeleteMode::RuntimeOnly),
                        (true, 2) | (false, 1) => Some(XxmiDeleteMode::CleanRemove),
                        _ => None,
                    };
                    if let Some(mode) = mode {
                        self.state.select_xxmi_delete_mode(mode);
                                        cx.notify();
                    }
                }
                XxmiDeletePrompt::Confirm(mode) => {
                    if self.state.consume_xxmi_delete_confirmation().is_some() {
                        self.delete_xxmi_confirmed(mode, cx);
                    }
                }
            }
        } else if let Some((_pkg, prompt)) = self.state.xxmi_package_delete_prompt() {
            match prompt {
                XxmiDeletePrompt::ChooseMode => {
                    let mode = match choice {
                        1 => Some(XxmiDeleteMode::RuntimeOnly),
                        2 => Some(XxmiDeleteMode::CleanRemove),
                        _ => None,
                    };
                    if let Some(mode) = mode {
                        self.state.choose_xxmi_package_delete_mode(mode);
                                        cx.notify();
                    }
                }
                XxmiDeletePrompt::Confirm(_) => {
                    if let Some((confirmed_pkg, mode)) =
                        self.state.take_confirmed_xxmi_package_delete()
                    {
                        self.delete_xxmi_package_confirmed(confirmed_pkg, mode, cx);
                    }
                }
            }
        } else if let Some(pkg) = self.state.consume_xxmi_reinstall_prompt() {
            let clean = choice == 2;
            self.download_or_update_xxmi_package_with_options(pkg, clean, cx);
        }
    }

    fn sync_from_session(&mut self, next: &GlobalSettings, cx: &mut Context<Self>) {
        let sgdb_changed =
            self.state.last_synced_settings().steamgriddb_api_key != next.steamgriddb_api_key;
        if let Some(diff) = self.state.sync_from_session(next) {
            if let Some(ref locale_code) = diff.locale {
                let loc = AppLocale::from_code(locale_code);
                let idx = AppLocale::ALL.iter().position(|&l| l == loc);
                self.language_dropdown.update(cx, |dd, cx| {
                    dd.set_selected_index(idx, cx);
                });
            }
            if let Some(ui_scale) = diff.ui_scale {
                self.ui_scale_slider.update(cx, |s, cx| {
                    s.set_value(ui_scale.percent(), cx);
                });
            }
            if let Some(font_size) = diff.font_size {
                self.font_size_slider.update(cx, |s, cx| {
                    s.set_value(font_size.percent(), cx);
                });
            }
            if let Some(allow) = diff.allow_downloads_while_playing {
                self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
                    t.checked = allow;
                    cx.notify();
                });
            }
            if let Some(gamepad_mode) = diff.gamepad_mode_ui {
                self.gamepad_mode_ui_toggle.update(cx, |t, cx| {
                    t.checked = gamepad_mode;
                    cx.notify();
                });
            }
            if let Some(ui_sfx) = diff.ui_sound_effects {
                self.ui_sound_effects_toggle.update(cx, |t, cx| {
                    t.checked = ui_sfx;
                    cx.notify();
                });
            }
            if let Some(startup_video) = diff.startup_video_enabled {
                self.startup_video_toggle.update(cx, |t, cx| {
                    t.checked = startup_video;
                    cx.notify();
                });
            }
            if let Some(show_guide) = diff.show_navigation_guide {
                self.navigation_guide_toggle.update(cx, |t, cx| {
                    t.checked = show_guide;
                    cx.notify();
                });
            }
            if let Some(show_logo) = diff.show_brand_logo {
                self.brand_logo_toggle.update(cx, |t, cx| {
                    t.checked = show_logo;
                    cx.notify();
                });
            }
            if let Some(auto_check) = diff.auto_check_updates {
                self.auto_check_updates_toggle.update(cx, |t, cx| {
                    t.checked = auto_check;
                    cx.notify();
                });
            }
        }
        if sgdb_changed {
            self.steamgriddb_api_key_input
                .update(cx, |ti, cx| ti.set_text(next.steamgriddb_api_key.clone(), cx));
        }
        cx.notify();
    }

    fn spawn_update_global_settings(
        &self,
        patch: GlobalSettingsPatch,
        error_title: &'static str,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        error_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_gamepad_mode_ui(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_gamepad_mode_ui(enabled) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.gamepad_mode_ui = enabled;
            cx.notify();
        });
        let err_title = cx.tr("settings.general_interface_mode_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn apply_language_selection(&mut self, locale: AppLocale, cx: &mut Context<Self>) {
        let code = locale.code().to_string();
        let Some(patch) = self.state.set_locale(code.clone()) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.locale = code;
            cx.notify();
        });
        let err_title = cx.tr("settings.general_language_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn apply_ui_scale_selection(&mut self, scale: UiScale, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_ui_scale(scale) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.ui_scale = scale;
            cx.notify();
        });
        let err_title = cx.tr("settings.general_ui_scale_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn apply_font_size_selection(&mut self, size: FontSize, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_font_size(size) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.font_size = size;
            cx.notify();
        });
        let err_title = cx.tr("settings.general_font_size_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn set_ui_sound_effects(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_ui_sound_effects(enabled) else {
            return;
        };
        if enabled {
            if let Some(sfx) = cx.try_global::<crate::UiSfxGlobal>() {
                sfx.0.set_enabled(true);
            }
            dolphin_components::emit_component_sfx(cx, dolphin_components::ComponentSfxEvent::ToggleOn);
        } else if let Some(sfx) = cx.try_global::<crate::UiSfxGlobal>() {
            // ToggleOff was already emitted before disabling the engine.
            sfx.0.set_enabled(false);
        }
        self.session.update(cx, |sess, cx| {
            sess.global_settings.ui_sound_effects = enabled;
            cx.notify();
        });
        let err_title = cx.tr("settings.general_ui_sfx_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn set_startup_video_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_startup_video_enabled(enabled) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.startup_video_enabled = enabled;
            cx.notify();
        });
        let err_title = cx.tr("settings.general_startup_video_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn set_show_navigation_guide(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_show_navigation_guide(enabled) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.show_navigation_guide = enabled;
            cx.notify();
        });
        let err_title = cx.tr("settings.general_nav_guide_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn set_show_brand_logo(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_show_brand_logo(enabled) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.show_brand_logo = enabled;
            cx.notify();
        });
        let err_title = cx.tr("settings.general_brand_logo_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn set_after_launch(&mut self, action: AfterLaunchAction, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_after_launch(action) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.after_launch = action;
            cx.notify();
        });
        let err_title = cx.tr("settings.general_after_launch_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn open_steamgriddb_api_prefs_url() {
        let _ = std::process::Command::new("xdg-open")
            .arg(STEAMGRIDDB_API_PREFS_URL)
            .spawn();
    }

    /// Saves or clears the optional SteamGridDB API key in `config.json`.
    pub fn save_steamgriddb_api_key(&mut self, clear: bool, cx: &mut Context<Self>) {
        let key = if clear {
            self.steamgriddb_api_key_input
                .update(cx, |ti, cx| ti.set_text(String::new(), cx));
            String::new()
        } else {
            self.steamgriddb_api_key_input
                .read(cx)
                .text()
                .trim()
                .to_string()
        };

        self.session.update(cx, |sess, cx| {
            sess.global_settings.steamgriddb_api_key = key.clone();
            cx.notify();
        });

        let patch = GlobalSettingsPatch {
            steamgriddb_api_key: Some(key),
            ..Default::default()
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let toast_msg = if clear {
            cx.tr("settings.general_sgdb_cleared")
        } else {
            cx.tr("settings.general_sgdb_saved")
        };
        let err_title = cx.tr("settings.general_sgdb_save_err");
        cx.spawn(async move |_this, cx| match backend.update_global_settings(patch).await {
            Ok(()) => {
                session.update(cx, |sess, cx| {
                    sess.push_toast(toast_msg, false);
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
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

    fn set_download_workers(&mut self, workers: u8, cx: &mut Context<Self>) {
        let clamped = workers.clamp(1, 8);
        if self.session.read(cx).global_settings.download_workers == clamped {
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.global_settings.download_workers = clamped;
            cx.notify();
        });
        let patch = GlobalSettingsPatch {
            download_workers: Some(clamped),
            ..Default::default()
        };
        let err_title = cx.tr("settings.downloads_workers_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn set_speed_limit_kbps(&mut self, kbps: u64, cx: &mut Context<Self>) {
        if self.session.read(cx).global_settings.max_download_speed_kbps == kbps {
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.global_settings.max_download_speed_kbps = kbps;
            cx.notify();
        });
        let patch = GlobalSettingsPatch {
            max_download_speed_kbps: Some(kbps),
            ..Default::default()
        };
        let err_title = cx.tr("settings.downloads_speed_limit_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn set_allow_downloads_while_playing(&mut self, allow: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_allow_downloads_while_playing(allow) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.allow_downloads_while_playing = allow;
            cx.notify();
        });
        let err_title = cx.tr("settings.downloads_while_playing_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn browse_directory(&self, is_install_dir: bool, cx: &mut Context<Self>) {
        let prompt_label = if is_install_dir {
            cx.tr("settings.storage_select_install_dir")
        } else {
            cx.tr("settings.storage_select_prefix_dir")
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt_label.into()),
        });
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let save_err_title = cx.tr("settings.storage_save_err");
        cx.spawn(async move |_, cx| {
            if let Some(path_str) = rx
                .await
                .ok()
                .and_then(|res| res.ok())
                .flatten()
                .and_then(|paths| paths.first().map(|p| p.to_string_lossy().to_string()))
            {
                let (install_dir, prefix_dir) = session.update(cx, |sess, cx| {
                    if is_install_dir {
                        sess.global_settings.default_install_dir = path_str;
                    } else {
                        sess.global_settings.default_prefix_dir = path_str;
                    }
                    cx.notify();
                    (
                        sess.global_settings.default_install_dir.clone(),
                        sess.global_settings.default_prefix_dir.clone(),
                    )
                });
                let patch = LauncherSettingsState::build_file_paths_patch(&install_dir, &prefix_dir);
                if let Err(err) = backend.update_global_settings(patch).await {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            save_err_title,
                            true,
                            Some(err.to_string()),
                            "ui::gamepad_settings",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn sync_xxmi_toggles_from_session(&mut self, cx: &mut Context<Self>) {
        let overview = self.session.read(cx).xxmi.clone();
        self.xxmi_master_toggle.update(cx, |t, cx| {
            if t.checked != overview.enabled {
                t.checked = overview.enabled;
                cx.notify();
            }
        });
        for (&pkg_id, toggle) in &self.xxmi_game_toggles {
            let state = overview.package(pkg_id);
            let installed = state.is_some_and(|p| p.installed);
            let enabled = state.is_some_and(|p| p.installed && p.enabled);
            toggle.update(cx, |t, cx| {
                let mut changed = false;
                if t.disabled != !installed {
                    t.disabled = !installed;
                    changed = true;
                }
                if t.checked != enabled {
                    t.checked = enabled;
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            });
        }
        let nrmm_installed = overview.nrmm.installed;
        let nrmm_auto = nrmm_installed && overview.nrmm.auto_launch;
        self.nrmm_auto_launch_toggle.update(cx, |t, cx| {
            let mut changed = false;
            if t.disabled != !nrmm_installed {
                t.disabled = !nrmm_installed;
                changed = true;
            }
            if t.checked != nrmm_auto {
                t.checked = nrmm_auto;
                changed = true;
            }
            if changed {
                cx.notify();
            }
        });
        self.notify_xxmi_del_tooltips(cx);
    }

    /// Synchronizes localized tooltip labels and clears stale hover state when unmounted.
    ///
    /// Skips notifying hidden entities when leaving `SettingsCategory::Xxmi` and only notifies
    /// packages whose `(installed, delete_disabled, tooltip_text)` tuple actually changed.
    fn notify_xxmi_del_tooltips(&mut self, cx: &mut Context<Self>) {
        if self.active_category != SettingsCategory::Xxmi {
            for tooltip in self.xxmi_del_tooltips.values() {
                tooltip.update(cx, |tip, cx| tip.clear_hover(cx));
            }
            return;
        }
        let (overview, running_state) = {
            let sess = self.session.read(cx);
            (sess.xxmi.clone(), sess.running_state)
        };
        let any_busy = overview.packages.iter().any(|p| p.busy) || overview.nrmm.busy;
        let checking = self.checking_xxmi_updates || overview.checking_updates;
        let delete_disabled = checking || any_busy || running_state != RunningState::Idle;
        let del_label = cx.tr("common.delete");
        let del_data_label = cx.tr("settings.prefixes_delete_data");
        for (&pkg_id, tooltip) in &self.xxmi_del_tooltips {
            let state = overview.package(pkg_id);
            let installed = state.is_some_and(|p| p.installed);
            let has_old_data = !installed && state.is_some_and(|p| p.has_existing_user_data);
            if !installed && !has_old_data {
                tooltip.update(cx, |tip, cx| tip.clear_hover(cx));
            }
            let next_text = if installed { del_label } else { del_data_label };
            let next_state = (installed, delete_disabled, next_text);
            if self.xxmi_del_tooltip_state.get(&pkg_id) != Some(&next_state) {
                self.xxmi_del_tooltip_state.insert(pkg_id, next_state);
                tooltip.update(cx, |tip, cx| {
                    tip.set_text(next_text, cx);
                    cx.notify();
                });
            }
        }
    }

    fn set_xxmi_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.xxmi_master_err");
        cx.spawn(async move |_, cx| match backend.set_xxmi_enabled(enabled).await {
            Ok(overview) => {
                session.update(cx, |sess, cx| {
                    sess.set_xxmi(overview);
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::settings_xxmi",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_xxmi_game_enabled(&mut self, game_id: String, enabled: bool, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let locale = cx.locale();
        cx.spawn(async move |_, cx| {
            match backend.set_xxmi_game_enabled(&game_id, enabled).await {
                Ok(overview) => {
                    session.update(cx, |sess, cx| {
                        sess.set_xxmi(overview);
                        cx.notify();
                    });
                }
                Err(err) => {
                    let err_str = err.to_string();
                    let msg = dolphin_i18n::tf(
                        locale,
                        "settings.xxmi_cannot_update_game",
                        &[("game", &game_id), ("err", &err_str)],
                    );
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            msg,
                            true,
                            Some(err_str),
                            "ui::settings_xxmi",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Returns `(is_checking, disabled)` for the XXMI Check Update button.
    pub(super) fn xxmi_check_state(&self, overview: &dolphin_domain::XxmiOverview) -> (bool, bool) {
        let is_checking = self.checking_xxmi_updates || overview.checking_updates;
        let any_busy = overview.packages.iter().any(|p| p.busy) || overview.nrmm.busy;
        (is_checking, is_checking || any_busy)
    }

    fn check_xxmi_updates(&mut self, cx: &mut Context<Self>) {
        if self.xxmi_check_state(&self.session.read(cx).xxmi).1 {
            return;
        }
        self.checking_xxmi_updates = true;
        self.notify_xxmi_del_tooltips(cx);
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.xxmi_check_err");
        cx.spawn(async move |weak_self, cx| {
            let result = backend.check_xxmi_updates().await;
            let _ = weak_self.update(cx, |this, cx| {
                this.checking_xxmi_updates = false;
                this.notify_xxmi_del_tooltips(cx);
                cx.notify();
            });
            match result {
                Ok(overview) => {
                    session.update(cx, |sess, cx| {
                        sess.set_xxmi(overview);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            err_title,
                            true,
                            Some(err.to_string()),
                            "ui::settings_xxmi",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn request_or_download_xxmi_package(
        &mut self,
        pkg: dolphin_domain::XxmiPackageId,
        cx: &mut Context<Self>,
    ) {
        let has_old_data = self
            .session
            .read(cx)
            .xxmi
            .package(pkg)
            .is_some_and(|p| !p.installed && p.has_existing_user_data);
        if has_old_data {
            self.state.request_xxmi_reinstall_prompt(pkg);
            self.inline_prompt_choice = 0;
                cx.notify();
        } else {
            self.download_or_update_xxmi_package_with_options(pkg, false, cx);
        }
    }

    fn download_or_update_xxmi_package(
        &mut self,
        pkg: dolphin_domain::XxmiPackageId,
        cx: &mut Context<Self>,
    ) {
        self.download_or_update_xxmi_package_with_options(pkg, false, cx);
    }

    fn download_or_update_xxmi_package_with_options(
        &mut self,
        pkg: dolphin_domain::XxmiPackageId,
        clean_existing_user_data: bool,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_msg = cx.tf(
            "settings.xxmi_download_pkg_err",
            &[("name", pkg.display_name()), ("code", pkg.short_code())],
        );
        cx.spawn(async move |_, cx| {
            match backend
                .download_or_update_xxmi_package_with_options(pkg, clean_existing_user_data)
                .await
            {
                Ok(overview) => {
                    session.update(cx, |sess, cx| {
                        sess.set_xxmi(overview);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            err_msg,
                            true,
                            Some(err.to_string()),
                            "ui::settings_xxmi",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn delete_xxmi_confirmed(&mut self, mode: XxmiDeleteMode, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.xxmi_delete_err");
        cx.spawn(async move |_, cx| match backend.delete_xxmi(mode).await {
            Ok(overview) => {
                session.update(cx, |sess, cx| {
                    sess.set_xxmi(overview);
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::settings_xxmi",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn delete_xxmi_package_confirmed(
        &mut self,
        pkg: dolphin_domain::XxmiPackageId,
        mode: XxmiDeleteMode,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_msg = cx.tf(
            "settings.xxmi_delete_pkg_err",
            &[("name", pkg.display_name()), ("code", pkg.short_code())],
        );
        cx.spawn(
            async move |_, cx| match backend.delete_xxmi_package(pkg, mode).await {
                Ok(overview) => {
                    session.update(cx, |sess, cx| {
                        sess.set_xxmi(overview);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            err_msg,
                            true,
                            Some(err.to_string()),
                            "ui::settings_xxmi",
                        );
                        cx.notify();
                    });
                }
            },
        )
        .detach();
    }

    fn open_xxmi_mods_dir(&mut self, game_id: String, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.xxmi_open_mods_err");
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend.open_xxmi_mods_dir(&game_id).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::settings_xxmi",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn download_or_update_nrmm(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.xxmi_nrmm_dl_err");
        cx.spawn(async move |_, cx| match backend.download_or_update_nrmm().await {
            Ok(overview) => {
                session.update(cx, |sess, cx| {
                    sess.set_xxmi(overview);
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::settings_nrmm",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn launch_nrmm(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.xxmi_nrmm_launch_err");
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend.launch_nrmm().await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::settings_nrmm",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_nrmm_auto_launch(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let locale = cx.locale();
        cx.spawn(async move |_, cx| match backend.set_nrmm_auto_launch(enabled).await {
            Ok(overview) => {
                session.update(cx, |sess, cx| {
                    sess.set_xxmi(overview);
                    cx.notify();
                });
            }
            Err(err) => {
                let err_str = err.to_string();
                let msg = dolphin_i18n::tf(
                    locale,
                    "settings.xxmi_nrmm_auto_launch_err",
                    &[("err", &err_str)],
                );
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        msg,
                        true,
                        Some(err_str),
                        "ui::settings_nrmm",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Returns `(is_checking, disabled)` for the Dolphin Proton Check Update button.
    pub(super) fn proton_check_state(&self, proton: &NativeProtonStatus) -> (bool, bool) {
        let is_checking =
            self.checking_proton_update || matches!(proton.operation, ProtonOperationState::Checking);
        let disabled = self.checking_proton_update || Self::proton_operation_active(proton);
        (is_checking, disabled)
    }

    fn check_proton_update(&mut self, cx: &mut Context<Self>) {
        if self.proton_check_state(&self.session.read(cx).native_proton).1 {
            return;
        }
        self.checking_proton_update = true;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.proton_check_err");
        cx.spawn(async move |weak_self, cx| {
            let result = backend.check_proton_update().await;
            let _ = weak_self.update(cx, |this, cx| {
                this.checking_proton_update = false;
                cx.notify();
            });
            match result {
                Ok(status) => {
                    session.update(cx, |sess, cx| {
                        sess.native_proton = status;
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            err_title,
                            true,
                            Some(err.to_string()),
                            "ui::gamepad_settings",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn install_or_update_proton(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.proton_install_err");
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
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn repair_proton(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.proton_repair_err");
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
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn proton_operation_active(proton: &NativeProtonStatus) -> bool {
        matches!(
            proton.operation,
            ProtonOperationState::Checking
                | ProtonOperationState::Downloading { .. }
                | ProtonOperationState::Verifying
                | ProtonOperationState::Extracting { .. }
        )
    }

    fn proton_show_repair(proton: &NativeProtonStatus) -> bool {
        proton.installed
            || proton.health == ProtonHealth::Corrupted
            || matches!(proton.operation, ProtonOperationState::Failed(_))
    }

    fn proton_actions_disabled(
        proton: &NativeProtonStatus,
        running_state: RunningState,
    ) -> bool {
        let op_active = Self::proton_operation_active(proton);
        let game_running = running_state != RunningState::Idle;
        let env_managed = proton.externally_managed
            && proton.path.as_deref() != Some("/usr/share/dolphin-proton");
        op_active || game_running || env_managed
    }

    fn proton_update_disabled(proton: &NativeProtonStatus) -> bool {
        proton.installed
            && proton.health == ProtonHealth::Healthy
            && !proton.update_available
    }

    /// Returns `(is_checking, disabled)` for the Dolphin HUD Check Update button.
    pub(super) fn hud_check_state(&self, hud: &DolphinHudStatus) -> (bool, bool) {
        let is_checking =
            self.checking_hud_update || matches!(hud.operation, DolphinHudOperationState::Checking);
        let disabled = self.checking_hud_update || Self::hud_operation_active(hud);
        (is_checking, disabled)
    }

    fn check_dolphin_hud_update(&mut self, cx: &mut Context<Self>) {
        if self.hud_check_state(&self.session.read(cx).dolphin_hud).1 {
            return;
        }
        self.checking_hud_update = true;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.hud_check_err");
        cx.spawn(async move |weak_self, cx| {
            let result = backend.check_dolphin_hud_update().await;
            let _ = weak_self.update(cx, |this, cx| {
                this.checking_hud_update = false;
                cx.notify();
            });
            match result {
                Ok(status) => {
                    session.update(cx, |sess, cx| {
                        sess.dolphin_hud = status;
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            err_title,
                            true,
                            Some(err.to_string()),
                            "ui::gamepad_settings",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn install_or_update_dolphin_hud(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.hud_install_err");
        cx.spawn(async move |_, cx| match backend.install_or_update_dolphin_hud().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.dolphin_hud = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn repair_dolphin_hud(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.hud_repair_err");
        cx.spawn(async move |_, cx| match backend.repair_dolphin_hud().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.dolphin_hud = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn delete_dolphin_hud_confirmed(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.hud_delete_err");
        cx.spawn(async move |_, cx| match backend.delete_dolphin_hud().await {
            Ok(status) => {
                session.update(cx, |sess, cx| {
                    sess.dolphin_hud = status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn hud_operation_active(hud: &DolphinHudStatus) -> bool {
        matches!(
            hud.operation,
            DolphinHudOperationState::Checking
                | DolphinHudOperationState::Downloading { .. }
                | DolphinHudOperationState::Verifying
                | DolphinHudOperationState::Extracting { .. }
        )
    }

    fn hud_show_repair(hud: &DolphinHudStatus) -> bool {
        hud.installed
            || hud.health == DolphinHudHealth::Corrupted
            || matches!(hud.operation, DolphinHudOperationState::Failed(_))
    }

    fn hud_show_delete(hud: &DolphinHudStatus) -> bool {
        hud.installed || hud.health == DolphinHudHealth::Corrupted
    }

    fn hud_actions_disabled(hud: &DolphinHudStatus, running_state: RunningState) -> bool {
        Self::hud_operation_active(hud) || running_state != RunningState::Idle
    }

    fn hud_update_disabled(hud: &DolphinHudStatus) -> bool {
        hud.installed
            && hud.health == DolphinHudHealth::Healthy
            && !hud.update_available
    }

    fn set_update_channel(&mut self, channel: UpdateChannel, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_update_channel(channel) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.update_channel = channel;
            sess.app_update.channel = channel;
            cx.notify();
        });
        let err_title = cx.tr("settings.updates_channel_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn set_auto_check_updates(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_auto_check_updates(enabled) else {
            return;
        };
        self.session.update(cx, |sess, cx| {
            sess.global_settings.auto_check_updates = enabled;
            cx.notify();
        });
        let err_title = cx.tr("settings.updates_auto_check_err");
        self.spawn_update_global_settings(patch, err_title, cx);
        cx.notify();
    }

    fn app_update_operation_active(status: &AppUpdateStatus) -> bool {
        matches!(
            status.operation,
            AppUpdateOperationState::Checking
                | AppUpdateOperationState::Downloading { .. }
                | AppUpdateOperationState::Verifying
                | AppUpdateOperationState::Applying { .. }
        )
    }

    fn app_update_install_label_for_locale(
        status: &AppUpdateStatus,
        locale: AppLocale,
    ) -> &'static str {
        if status.operation == AppUpdateOperationState::ReadyToRestart {
            dolphin_i18n::tr(locale, "settings.updates_restart_now")
        } else if status.is_channel_switch {
            match status.channel {
                UpdateChannel::Beta => dolphin_i18n::tr(locale, "settings.updates_switch_beta_restart"),
                UpdateChannel::Stable => dolphin_i18n::tr(locale, "settings.updates_switch_stable_restart"),
            }
        } else {
            dolphin_i18n::tr(locale, "settings.updates_update_and_restart")
        }
    }

    fn app_update_install_enabled(status: &AppUpdateStatus) -> bool {
        status.managed_install
            && !Self::app_update_operation_active(status)
            && (status.operation == AppUpdateOperationState::ReadyToRestart
                || status.update_available)
    }

    fn app_update_show_repair(status: &AppUpdateStatus) -> bool {
        status.managed_install
            && !Self::app_update_operation_active(status)
            && status.operation != AppUpdateOperationState::ReadyToRestart
    }

    /// Returns `(is_checking, disabled)` for the Launcher Updates Check Update button.
    pub(super) fn app_update_check_state(&self, status: &AppUpdateStatus) -> (bool, bool) {
        let is_checking =
            self.checking_app_update || matches!(status.operation, AppUpdateOperationState::Checking);
        let disabled = self.checking_app_update || Self::app_update_operation_active(status);
        (is_checking, disabled)
    }

    fn check_app_update(&mut self, cx: &mut Context<Self>) {
        if self.app_update_check_state(&self.session.read(cx).app_update).1 {
            return;
        }
        self.checking_app_update = true;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.updates_check_err");
        cx.spawn(async move |weak_self, cx| {
            let result = backend.check_app_update().await;
            let _ = weak_self.update(cx, |this, cx| {
                this.checking_app_update = false;
                cx.notify();
            });
            match result {
                Ok(status) => {
                    session.update(cx, |sess, cx| {
                        sess.app_update = status;
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            err_title,
                            true,
                            Some(err.to_string()),
                            "ui::gamepad_settings",
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn install_or_restart_app_update(&mut self, cx: &mut Context<Self>) {
        let status = self.session.read(cx).app_update.clone();
        if !Self::app_update_install_enabled(&status) {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let ready_msg = cx.tr("settings.updates_ready_close_hint");
        let install_err_msg = cx.tr("settings.updates_install_err");
        if status.operation == AppUpdateOperationState::ReadyToRestart {
            cx.spawn(async move |_, cx| {
                if let Err(err) = backend.request_restart_for_update().await {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            ready_msg,
                            false,
                            Some(err.to_string()),
                            "ui::gamepad_settings",
                        );
                        cx.notify();
                    });
                }
            })
            .detach();
            return;
        }

        cx.spawn(async move |_, cx| match backend.install_app_update().await {
            Ok(next_status) => {
                let ready = next_status.operation == AppUpdateOperationState::ReadyToRestart;
                session.update(cx, |sess, cx| {
                    sess.app_update = next_status;
                    cx.notify();
                });
                if ready && let Err(err) = backend.request_restart_for_update().await {
                    session.update(cx, |sess, cx| {
                        sess.push_notification(
                            ready_msg,
                            false,
                            Some(err.to_string()),
                            "ui::gamepad_settings",
                        );
                        cx.notify();
                    });
                }
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        install_err_msg,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn repair_app_update(&mut self, cx: &mut Context<Self>) {
        let status = self.session.read(cx).app_update.clone();
        if !Self::app_update_show_repair(&status) {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.updates_repair_err");
        cx.spawn(async move |_, cx| match backend.repair_app_update().await {
            Ok(next_status) => {
                session.update(cx, |sess, cx| {
                    sess.app_update = next_status;
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_external_dir(&mut self, dir: String, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("common.failed_to_open_folder");
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend
                .open_external(dolphin_domain::ExternalTarget::OpenDir(dir))
                .await
            {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_external_url_via_backend(&mut self, url: &'static str, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("common.failed_to_open_link");
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend
                .open_external(dolphin_domain::ExternalTarget::Url(url.to_string()))
                .await
            {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        err_title,
                        true,
                        Some(err.to_string()),
                        "ui::gamepad_settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn delete_prefix_confirmed(&mut self, prefix_name: String, cx: &mut Context<Self>) {
        self.state.cancel_delete_prefix();
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            if let Err(err) = backend.delete_prefix(&prefix_name).await {
                session.update(cx, |s, cx| {
                    s.push_notification(err.to_string(), true, None, "ui::gamepad_settings");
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
                    s.push_notification(err.to_string(), true, None, "ui::gamepad_settings");
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn passive_card(&self, id: impl Into<ElementId>, t: &DesignTokens) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
    }

}

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input_focused = self.active_category == SettingsCategory::General
            && self
                .steamgriddb_api_key_input
                .focus_handle(cx)
                .is_focused(window);
        self.editing_text = input_focused;
        if let Some(target_node) = self.pending_focus_node.take() {
            window.defer(cx, move |_window, cx| {
                if cx
                    .try_global::<dolphin_components::focus::FocusEngine>()
                    .is_some()
                {
                    let _ = cx
                        .global_mut::<dolphin_components::focus::FocusEngine>()
                        .set_active_node(
                            &dolphin_components::focus::FocusScopeId::from("settings_panel"),
                            &target_node,
                        );
                }
            });
        }
        let t = *cx.tokens();

        let mut rail = div()
            .id("gamepad-settings-rail")
            .w(t.scale.gamepad_settings_rail_width())
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(t.colors.border_divider)
            .p(t.scale.space_md())
            .flex()
            .flex_col()
            .gap(t.scale.space_xs());

        let (proton_status, hud_status, app_update_status) = {
            let sess = self.session.read(cx);
            (
                sess.native_proton.clone(),
                sess.dolphin_hud.clone(),
                sess.app_update.clone(),
            )
        };

        for cat in SettingsCategory::ALL {
            let is_active = cat == self.active_category;
            let badge_count = settings_category_badge_count(
                cat,
                &proton_status,
                &hud_status,
                &app_update_status,
            );
            let rail_id = format!("settings_rail_{}", cat.id_slug());
            let visually_focused =
                is_node_visually_focused(cx, &FocusNodeId::from(rail_id.clone()));
            let icon = svg()
                .path(cat.icon_path())
                .size(t.scale.icon_sm())
                .flex_shrink_0()
                .text_color(if is_active || visually_focused {
                    t.colors.accent_primary
                } else {
                    t.colors.text_secondary
                });
            let badge = (badge_count > 0).then(|| SharedString::from(badge_count.to_string()));
            let enter_group = if cat == SettingsCategory::LocalGame {
                "local_game.tabs"
            } else {
                "settings.content"
            };
            let item = TabItem::new(rail_id, cat.localized_label(cx))
                .active(is_active)
                .full_width(true)
                .activation_mode(TabActivationMode::ImmediateOnFocus)
                .sfx(ComponentSfxEvent::Focus)
                .enter_content_group(enter_group)
                .icon(icon)
                .badge(badge)
                .on_select(Self::bind_action(cx, move |this, _, cx| {
                    this.select_category(cat, cx);
                }));
            rail = rail.child(item);
        }

        let category_header = div()
            .w_full()
            .pb(t.scale.space_sm())
            .border_b_1()
            .border_color(t.colors.border_divider)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .child(
                        svg()
                            .path(self.active_category.icon_path())
                            .size(t.scale.icon_md())
                            .text_color(t.colors.accent_primary),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.lg())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(self.active_category.localized_label(cx)),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(self.active_category.localized_description(cx)),
                            ),
                    ),
            )
            .when(self.active_category == SettingsCategory::Storage, |el| {
                let refreshing = self.storage_is_refreshing;
                let label = if refreshing {
                    cx.tr("settings.storage_refreshing")
                } else {
                    cx.tr("settings.storage_refresh")
                };
                el.child(
                    Button::new(label)
                        .id("gp_st_refresh_btn")
                        .focus_id("gp_st_refresh_btn")
                        .tone(ButtonTone::Secondary)
                        .size(ButtonSize::Sm)
                        .disabled(refreshing)
                        .icon(
                            svg()
                                .path("icons/refresh.svg")
                                .size(t.scale.icon_sm())
                                .text_color(t.colors.text_primary),
                        )
                        .on_activate(Self::bind_action(cx, |this, _, cx| {
                            this.refresh_storage_summary_async(cx);
                        })),
                )
            });

        let category_rows = match self.active_category {
            SettingsCategory::General => self.render_general_category(&t, cx),
            SettingsCategory::Downloads => self.render_downloads_category(&t, cx),
            SettingsCategory::Storage => self.render_storage_category(&t, cx),
            SettingsCategory::Proton => self.render_proton_category(&t, cx),
            SettingsCategory::LocalGame => self.render_local_game_category(&t, cx),
            SettingsCategory::DolphinHud => self.render_dolphin_hud_category(&t, cx),
            SettingsCategory::Xxmi => self.render_xxmi_category(&t, cx),
            SettingsCategory::Updates => self.render_updates_category(&t, cx),
            SettingsCategory::About => self.render_about_category(&t, cx),
        };

        let mut content = FocusScrollArea::new(
            "gamepad-settings-content-scroll",
            self.scroll_handle.clone(),
        )
        .flex_1()
        .min_w_0()
        .h_full()
        .p(t.scale.space_lg())
        .when(self.active_category == SettingsCategory::Storage, |el| {
            el.pb(t.scale.pixels(120.0))
        })
        .flex()
        .flex_col()
        .gap(t.scale.space_md())
        .child(category_header);

        for el in category_rows {
            content = content.child(el);
        }

        let rail_right_target = if self.active_category == SettingsCategory::LocalGame {
            "local_game.tabs"
        } else {
            "settings.content"
        };
        let rail_group = FocusGroup::new("settings.rail", rail).spillover(
            FocusDirection::Right,
            rail_right_target,
            SpilloverPolicy::LastFocusedOrNearest,
        );
        let content_group = FocusGroup::new("settings.content", content)
            .spillover(
                FocusDirection::Left,
                "settings.rail",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .back_target("settings.rail");

        let root = div()
            .id("gamepad-settings-panel-root")
            .size_full()
            .flex()
            .flex_row()
            .min_h_0()
            .child(rail_group)
            .child(content_group);

        let on_close = self.on_request_close.clone();
        let weak_cycle = cx.entity().downgrade();
        let mut scope = FocusScope::new("settings_panel", ScopeLayer::Drawer, root)
            .active(self.scope_active)
            .default_node("settings_rail_general")
            .on_cycle_tab(move |delta, _window, cx| {
                let _ = weak_cycle.update(cx, |this, cx| {
                    this.step_category(isize::from(delta), cx);
                });
            });
        if let Some(cb) = on_close {
            scope = scope.on_dismiss(move |window, cx| {
                cb(window, cx);
            });
        }
        scope.into_any_element()
    }
}


#[cfg(test)]
pub(crate) fn test_mock_backend() -> Arc<dyn LauncherBackend> {
    Arc::new(tests::MockSettingsBackend::new())
}

#[cfg(test)]
mod tests;
