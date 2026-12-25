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
use dolphin_components::select_dropdown::SelectDropdown;
use dolphin_components::text_input::TextInput;
use dolphin_components::tooltip::{TooltipPlacement, TooltipWrapper};
use dolphin_components::{
    ActiveLocale, AppLocale, Button, ButtonSize, ButtonTone, DesignTokens, LocaleExt,
    SteppedSlider, ThemeExt, ToggleSwitch,
};
use dolphin_domain::{
    AfterLaunchAction, AppUpdateOperationState, AppUpdateStatus, DolphinHudHealth,
    DolphinHudOperationState, DolphinHudStatus, FontSize, GlobalSettings, GlobalSettingsPatch,
    NativeProtonStatus, ProtonHealth, ProtonOperationState, ReleaseChangelogEntry, RunningState,
    UiScale, UpdateChannel, XxmiDeleteMode,
};
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_ui_controllers::launcher_settings::{
    LauncherSettingsState, XxmiDeletePrompt, after_launch_options, format_speed_limit_label,
    step_download_workers, step_speed_limit_kbps,
};

use crate::entities::{LibraryEntity, SessionEntity};
use crate::gamepad::{
    FocusBoundsMap, TwoStageEditState, focus_glow_shadow, new_focus_bounds_map,
    record_focus_bounds, scroll_handle_by_gamepad, scroll_rect_into_view, should_show_focus_ring,
};

use super::top_bar::{
    app_update_badge_count, hud_update_badge_count, proton_update_badge_count,
};


pub use helpers::{
    ABOUT_GITHUB_URL, ABOUT_HUD_REPO_URL, ABOUT_PROTON_REPO_URL, ABOUT_WEBSITE_URL,
    BUG_REPORT_ISSUE_URL, GAME_REQUEST_ISSUE_URL, HUD_RELEASES_URL, LAUNCHER_RELEASES_URL,
    PROTON_RELEASES_URL, STEAMGRIDDB_API_PREFS_URL,
};
pub(crate) use helpers::settings_category_badge_count;
use helpers::{
    ChangelogScope, check_update_button_label_key,
    format_system_info_for_bug_report_localized, open_external_url, open_launcher_logs_dir,
    render_download_size_badge,
};
#[cfg(test)]
use helpers::{
    ChangelogLine, download_size_badge_label, format_release_date,
    format_system_info_for_bug_report, parse_changelog_lines,
};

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

/// Active focus zone within [`SettingsPanel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFocusZone {
    Rail,
    Content,
}

/// Interactive focusable rows in the right-hand content pane of [`SettingsPanel`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SettingsRow {
    GamepadModeUi,
    Language,
    UiScale,
    FontSize,
    UiSoundEffects,
    StartupVideo,
    NavigationGuide,
    BrandLogo,
    AfterLaunch,
    SteamGridDbApiKey,
    SteamGridDbApiHelpLink,
    DownloadWorkers,
    SpeedLimit,
    AllowWhilePlaying,
    DefaultInstallDir,
    DefaultPrefixDir,
    ProtonCheckUpdate,
    ProtonInstallOrUpdate,
    ProtonRepair,
    LocalGameGuidePreview,
    LocalGameCopyPath,
    LocalGameOpenFolder,
    LocalGameCancelOp,
    LocalGameUmuAction,
    LocalGameUmuRepair,
    LocalGameUmuUninstall,
    LocalGameSteamRtAction(dolphin_domain::SteamRtVariant),
    LocalGameSteamRtRemove(dolphin_domain::SteamRtVariant),
    LocalGameDefaultProton,
    LocalGameDefaultProtonDownload,
    LocalGameDefaultSteamRt,
    LocalGameDefaultSteamRtDownload,
    LocalGameSectionTab(super::local_game_settings::LocalGameTab),
    LocalGameProtonTab(dolphin_domain::ProtonVariant),
    LocalGameRemoveProton(String),
    LocalGameInstallProton(dolphin_domain::ProtonVariant, String),
    LocalGameAnticheatAction,
    LocalGameAnticheatRemove,
    LocalGameAnticheatDefaultToggle,
    LocalGameVoicesAction,
    LocalGameVoicesRemove,
    LocalGameVoicesDefaultToggle,
    HudPreviewOverview,
    HudCheckUpdate,
    HudInstallOrUpdate,
    HudRepair,
    HudDelete,
    UpdateChannel,
    AutoCheckUpdates,
    CheckForUpdates,
    InstallOrRestart,
    RepairLauncher,
    StorageRefresh,
    StorageGamesCard,
    StorageGamesChangeDir,
    StoragePrefixesCard,
    StoragePrefixesChangeDir,
    StorageGameRow(String),
    StoragePrefixRow(String),
    StorageLegacyPrefixRow(String),
    XxmiMasterToggle,
    XxmiCheckUpdates,
    XxmiDelete,
    XxmiDownloadPackage(dolphin_domain::XxmiPackageId),
    XxmiUpdatePackage(dolphin_domain::XxmiPackageId),
    XxmiGameToggle(dolphin_domain::XxmiPackageId),
    XxmiOpenModsDir(dolphin_domain::XxmiPackageId),
    XxmiDeletePackage(dolphin_domain::XxmiPackageId),
    NrmmDownloadOrUpdate,
    NrmmLaunch,
    NrmmAutoLaunchToggle,
    AboutBugReport,
    AboutGameRequest,
    AboutCopySystemInfo,
    AboutOpenLogs,
    AboutWebsite,
    AboutGithubRepo,
    AboutDolphinProton,
    AboutDolphinHud,
}

impl SettingsRow {
    fn is_horizontal_control(&self) -> bool {
        matches!(
            self,
            Self::GamepadModeUi
                | Self::UiScale
                | Self::FontSize
                | Self::AfterLaunch
                | Self::DownloadWorkers
                | Self::SpeedLimit
        )
    }
}

type OpenGameSettingsCallback = Rc<dyn Fn(String, &mut App)>;

/// Dedicated 2-zone split-pane Settings panel shared across Classic Mode and Gamepad Mode.
type MenuBoundsCell = Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>;

pub struct SettingsPanel {
    pub(super) backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    pub(super) session: Entity<SessionEntity>,
    pub(super) state: LauncherSettingsState,

    pub(super) active_category: SettingsCategory,
    pub(super) active_zone: SettingsFocusZone,
    pub(super) focused_row: Option<SettingsRow>,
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
    pub(super) local_game_pending_proton_install: Option<(dolphin_domain::ProtonVariant, String)>,
    pub(super) local_game_pending_steamrt: Option<dolphin_domain::SteamRtVariant>,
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
    nrmm_auto_launch_toggle: Entity<ToggleSwitch>,

    pub(super) focus_bounds: FocusBoundsMap<SettingsRow>,
    scroll_handle: ScrollHandle,
    pub(super) pending_scroll_to_focus: bool,
    pub(super) text_edit: TwoStageEditState,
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
            );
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
            .on_change(move |percent, cx| {
                let chosen = UiScale::from_percent(percent);
                let _ = weak.update(cx, |this, cx| {
                    this.active_zone = SettingsFocusZone::Content;
                    this.focused_row = Some(SettingsRow::UiScale);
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
            .on_change(move |percent, cx| {
                let chosen = FontSize::from_percent(percent);
                let _ = weak.update(cx, |this, cx| {
                    this.active_zone = SettingsFocusZone::Content;
                    this.focused_row = Some(SettingsRow::FontSize);
                    this.apply_font_size_selection(chosen, cx);
                });
            })
        });
        let gamepad_mode_ui_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.gamepad_mode_ui));
        let ui_sound_effects_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.ui_sound_effects));
        let startup_video_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.startup_video_enabled));
        let navigation_guide_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.show_navigation_guide));
        let brand_logo_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.show_brand_logo));
        let sgdb_placeholder = cx.tr("settings.general_sgdb_placeholder");
        let steamgriddb_api_key_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder(sgdb_placeholder);
            input.set_text(initial_settings.steamgriddb_api_key.clone(), cx);
            input
        });
        let allow_downloads_while_playing_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.allow_downloads_while_playing));
        let auto_check_updates_toggle =
            cx.new(|_| ToggleSwitch::new(initial_settings.auto_check_updates));

        let initial_xxmi = session.read(cx).xxmi.clone();
        let xxmi_master_toggle = cx.new(|_| {
            let weak = panel_weak.clone();
            ToggleSwitch::new(initial_xxmi.enabled).on_toggle(move |checked, _window, cx| {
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
                let mut sw = ToggleSwitch::new(enabled).on_toggle(move |checked, _window, cx| {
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
        let nrmm_auto_launch_toggle = cx.new(|_| {
            let weak = panel_weak.clone();
            let mut sw = ToggleSwitch::new(initial_xxmi.nrmm.installed && initial_xxmi.nrmm.auto_launch)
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
            cx.notify();
        })
        .detach();

        Self {
            backend,
            library,
            session,
            state: LauncherSettingsState::new(initial_settings),
            active_category: SettingsCategory::General,
            active_zone: SettingsFocusZone::Rail,
            focused_row: None,
            inline_prompt_choice: 0,
            local_game_tab: super::local_game_settings::LocalGameTab::ProtonBuilds,
            local_game_proton_tab: dolphin_domain::ProtonVariant::Ge,
            local_game_uninstall_prompt: None,
            local_game_path_copied: false,
            local_game_copied_task_gen: 0,
            local_game_default_proton_dropdown,
            local_game_default_steamrt_dropdown,
            local_game_pending_proton_install: None,
            local_game_pending_steamrt: None,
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
            nrmm_auto_launch_toggle,
            focus_bounds: new_focus_bounds_map(),
            scroll_handle: ScrollHandle::new(),
            pending_scroll_to_focus: false,
            text_edit: TwoStageEditState::default(),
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

    /// Returns the currently active focus zone (`Rail` or `Content`).
    pub fn active_zone(&self) -> SettingsFocusZone {
        self.active_zone
    }

    /// Returns the currently focused content row, if any.
    pub fn focused_row_for_test(&self) -> Option<&SettingsRow> {
        self.focused_row.as_ref()
    }

    /// Returns `true` while a settings text input is in two-stage edit mode.
    pub fn is_editing_text(&self) -> bool {
        self.text_edit.is_editing()
    }

    /// Exits two-stage text editing mode if active and blurs the input.
    pub fn exit_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_editing = self.text_edit.exit();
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

    fn inline_prompt_choice_count(&self, cx: &App) -> usize {
        if self.state.xxmi_reinstall_prompt().is_some() {
            3
        } else if self.state.xxmi_delete_prompt() == Some(XxmiDeletePrompt::ChooseMode) {
            if self.session.read(cx).xxmi.has_any_installed_runtime() {
                3
            } else {
                2
            }
        } else if matches!(
            self.state.xxmi_package_delete_prompt(),
            Some((_, XxmiDeletePrompt::ChooseMode))
        ) {
            3
        } else if self.has_inline_confirmation() {
            2
        } else {
            0
        }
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
            || self.active_zone == SettingsFocusZone::Content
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
        if self.text_edit.exit() {
            cx.notify();
            return true;
        }
        if self.cancel_inline_confirmation(cx) {
            return true;
        }
        if self.active_zone == SettingsFocusZone::Content {
            self.active_zone = SettingsFocusZone::Rail;
            self.focused_row = None;
            self.pending_scroll_to_focus = false;
            cx.notify();
            return true;
        }
        false
    }

    /// Places initial focus cleanly in the left rail and resets scroll when the drawer opens.
    pub fn on_drawer_opened(&mut self, cx: &mut Context<Self>) {
        self.active_zone = SettingsFocusZone::Rail;
        self.focused_row = None;
        self.inline_prompt_choice = 0;
        self.hud_preview_lightbox_open = false;
        self.local_game_guide_lightbox_open = false;
        self.pending_scroll_to_focus = false;
        self.language_dropdown.update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_proton_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_steamrt_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.text_edit.reset();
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
        self.active_zone = SettingsFocusZone::Content;
        self.focused_row = Some(SettingsRow::SteamGridDbApiKey);
        self.inline_prompt_choice = 0;
        self.text_edit.reset();
        self.state.clear_all_delete_prompts();
        self.local_game_uninstall_prompt = None;
        self.pending_scroll_to_focus = true;
        cx.notify();
    }

    /// Switches directly to the `Dolphin HUD` settings category and focuses its first action row.
    pub fn focus_dolphin_hud(&mut self, cx: &mut Context<Self>) {
        self.active_category = SettingsCategory::DolphinHud;
        self.active_zone = SettingsFocusZone::Content;
        self.focused_row = self.focus_rows(cx).into_iter().next();
        self.inline_prompt_choice = 0;
        self.text_edit.reset();
        self.state.clear_all_delete_prompts();
        self.local_game_uninstall_prompt = None;
        self.pending_scroll_to_focus = true;
        cx.notify();
    }

    /// Resets category, focus zone, inline confirmation, text-edit state, and cached bounds.
    pub fn reset_state(&mut self, cx: &mut Context<Self>) {
        self.active_category = SettingsCategory::General;
        self.active_zone = SettingsFocusZone::Rail;
        self.focused_row = None;
        self.inline_prompt_choice = 0;
        self.hud_preview_lightbox_open = false;
        self.local_game_guide_lightbox_open = false;
        self.pending_scroll_to_focus = false;
        self.language_dropdown.update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_proton_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.local_game_default_steamrt_dropdown
            .update(cx, |dd, cx| dd.close(cx));
        self.text_edit.reset();
        self.state.clear_all_delete_prompts();
        self.local_game_uninstall_prompt = None;
        self.focus_bounds.borrow_mut().clear();
        self.reset_content_scroll();
    }

    /// Returns the ordered focusable rows for the currently active category.
    pub fn focus_rows(&self, cx: &App) -> Vec<SettingsRow> {
        match self.active_category {
            SettingsCategory::General => {
                let mut rows = vec![
                    SettingsRow::GamepadModeUi,
                    SettingsRow::Language,
                    SettingsRow::UiScale,
                    SettingsRow::FontSize,
                    SettingsRow::UiSoundEffects,
                    SettingsRow::StartupVideo,
                    SettingsRow::NavigationGuide,
                    SettingsRow::BrandLogo,
                    SettingsRow::AfterLaunch,
                    SettingsRow::SteamGridDbApiKey,
                ];
                if self
                    .session
                    .read(cx)
                    .global_settings
                    .steamgriddb_api_key
                    .trim()
                    .is_empty()
                {
                    rows.push(SettingsRow::SteamGridDbApiHelpLink);
                }
                rows
            }
            SettingsCategory::Downloads => vec![
                SettingsRow::DownloadWorkers,
                SettingsRow::SpeedLimit,
                SettingsRow::AllowWhilePlaying,
            ],
            SettingsCategory::Storage => self.storage_focus_rows(cx),
            SettingsCategory::Proton => {
                let sess = self.session.read(cx);
                let disabled =
                    Self::proton_actions_disabled(&sess.native_proton, sess.running_state);
                let show_repair = Self::proton_show_repair(&sess.native_proton);
                let mut rows = vec![SettingsRow::ProtonCheckUpdate];
                if !disabled {
                    rows.push(SettingsRow::ProtonInstallOrUpdate);
                    if show_repair {
                        rows.push(SettingsRow::ProtonRepair);
                    }
                }
                rows
            }
            SettingsCategory::LocalGame => self.local_game_focus_rows(cx),
            SettingsCategory::DolphinHud => {
                let sess = self.session.read(cx);
                let disabled = Self::hud_actions_disabled(&sess.dolphin_hud, sess.running_state);
                let show_repair = Self::hud_show_repair(&sess.dolphin_hud);
                let mut rows = vec![
                    SettingsRow::HudPreviewOverview,
                    SettingsRow::HudCheckUpdate,
                ];
                if !disabled {
                    rows.push(SettingsRow::HudInstallOrUpdate);
                    if show_repair {
                        rows.push(SettingsRow::HudRepair);
                    }
                    if Self::hud_show_delete(&sess.dolphin_hud) {
                        rows.push(SettingsRow::HudDelete);
                    }
                }
                rows
            }
            SettingsCategory::Xxmi => {
                let sess = self.session.read(cx);
                let overview = &sess.xxmi;
                let any_busy = overview.packages.iter().any(|p| p.busy) || overview.nrmm.busy;
                let (checking, _) = self.xxmi_check_state(overview);
                let delete_disabled =
                    checking || any_busy || sess.running_state != RunningState::Idle;
                let mut rows = vec![SettingsRow::XxmiMasterToggle];
                if !checking && !any_busy {
                    rows.push(SettingsRow::XxmiCheckUpdates);
                }
                if let Some(libs) = overview.libs()
                    && libs.update_available
                    && !any_busy
                    && !checking
                {
                    rows.push(SettingsRow::XxmiUpdatePackage(
                        dolphin_domain::XxmiPackageId::Libs,
                    ));
                }
                if !overview.nrmm.installed {
                    if !overview.nrmm.busy {
                        rows.push(SettingsRow::NrmmDownloadOrUpdate);
                    }
                } else {
                    rows.push(SettingsRow::NrmmLaunch);
                    if overview.nrmm.update_available
                        && !overview.nrmm.busy
                        && !overview.checking_updates
                    {
                        rows.push(SettingsRow::NrmmDownloadOrUpdate);
                    }
                    rows.push(SettingsRow::NrmmAutoLaunchToggle);
                }
                if overview.can_delete_anything() && !delete_disabled {
                    rows.push(SettingsRow::XxmiDelete);
                }
                for pkg_id in dolphin_domain::XxmiPackageId::GAME_PACKAGES {
                    let state = overview.package(pkg_id);
                    let installed = state.is_some_and(|p| p.installed);
                    let update_available = state.is_some_and(|p| p.update_available);
                    let has_old_data = state.is_some_and(|p| p.has_existing_user_data);
                    if !installed {
                        if !any_busy {
                            rows.push(SettingsRow::XxmiDownloadPackage(pkg_id));
                        }
                        if has_old_data && !delete_disabled {
                            rows.push(SettingsRow::XxmiDeletePackage(pkg_id));
                        }
                    } else {
                        rows.push(SettingsRow::XxmiGameToggle(pkg_id));
                        rows.push(SettingsRow::XxmiOpenModsDir(pkg_id));
                        if update_available && !any_busy && !overview.checking_updates {
                            rows.push(SettingsRow::XxmiUpdatePackage(pkg_id));
                        }
                        if !delete_disabled {
                            rows.push(SettingsRow::XxmiDeletePackage(pkg_id));
                        }
                    }
                }
                rows
            }
            SettingsCategory::Updates => {
                let app_update = &self.session.read(cx).app_update;
                let mut rows = vec![
                    SettingsRow::UpdateChannel,
                    SettingsRow::AutoCheckUpdates,
                    SettingsRow::CheckForUpdates,
                ];
                if Self::app_update_install_enabled(app_update) {
                    rows.push(SettingsRow::InstallOrRestart);
                }
                if Self::app_update_show_repair(app_update) {
                    rows.push(SettingsRow::RepairLauncher);
                }
                rows
            }
            SettingsCategory::About => vec![
                SettingsRow::AboutBugReport,
                SettingsRow::AboutGameRequest,
                SettingsRow::AboutCopySystemInfo,
                SettingsRow::AboutOpenLogs,
                SettingsRow::AboutWebsite,
                SettingsRow::AboutGithubRepo,
                SettingsRow::AboutDolphinProton,
                SettingsRow::AboutDolphinHud,
            ],
        }
    }

    /// Handles gamepad navigation, value stepping, scrolling, confirmation, and back capture
    /// inside the settings drawer.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.handle_gamepad_command_with_outcome(cmd, window, cx)
            .is_handled()
    }

    /// Handles gamepad navigation, distinguishing boundary no-ops from actions with SFX.
    pub fn handle_gamepad_command_with_outcome(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::PanelNavOutcome {
        if self.hud_preview_lightbox_open {
            if matches!(cmd, GamepadCommand::Back | GamepadCommand::Confirm) {
                self.close_hud_preview_lightbox(cx);
                return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
            }
            return crate::PanelNavOutcome::ConsumedSilent;
        }
        if self.local_game_guide_lightbox_open {
            if matches!(cmd, GamepadCommand::Back | GamepadCommand::Confirm) {
                self.close_local_game_guide_lightbox(cx);
                return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
            }
            return crate::PanelNavOutcome::ConsumedSilent;
        }
        if self.language_dropdown.read(cx).is_open() {
            match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    self.language_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(-1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.language_dropdown.update(cx, |dd, cx| {
                        dd.move_highlight(1, cx);
                    });
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Navigate(Direction::Left | Direction::Right) => {
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Confirm => {
                    if let Some(chosen) = self
                        .language_dropdown
                        .update(cx, |dd, cx| dd.confirm_highlighted_silent(window, cx))
                    {
                        self.set_language(chosen, cx);
                    }
                    return crate::PanelNavOutcome::ConsumedSilent;
                }
                GamepadCommand::Back => {
                    self.language_dropdown.update(cx, |dd, cx| {
                        dd.close(cx);
                    });
                    cx.notify();
                    return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
                }
                _ => return crate::PanelNavOutcome::ConsumedSilent,
            }
        }
        let local_outcome = self.handle_local_game_dropdown_gamepad(cmd, window, cx);
        if local_outcome.is_handled() {
            return local_outcome;
        }
        let storage_outcome = self.handle_storage_dropdown_gamepad(cmd, cx);
        if storage_outcome.is_handled() {
            return storage_outcome;
        }
        if self.text_edit.is_editing() {
            if matches!(cmd, GamepadCommand::Back) && self.exit_text_edit(window, cx) {
                return crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back);
            }
            return crate::PanelNavOutcome::Ignored;
        }

        if self.has_inline_confirmation() {
            let count = self.inline_prompt_choice_count(cx).max(2);
            return match cmd {
                GamepadCommand::Navigate(Direction::Left) => {
                    self.inline_prompt_choice = (self.inline_prompt_choice + count - 1) % count;
                    cx.notify();
                    crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                }
                GamepadCommand::Navigate(Direction::Right) => {
                    self.inline_prompt_choice = (self.inline_prompt_choice + 1) % count;
                    cx.notify();
                    crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                }
                GamepadCommand::Confirm => {
                    if self.inline_prompt_choice == 0 {
                        self.cancel_inline_confirmation(cx);
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back)
                    } else {
                        self.execute_inline_confirmation(cx);
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Confirm)
                    }
                }
                GamepadCommand::Back => {
                    self.cancel_inline_confirmation(cx);
                    crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back)
                }
                GamepadCommand::Navigate(_) => crate::PanelNavOutcome::ConsumedSilent,
                _ => crate::PanelNavOutcome::Ignored,
            };
        }

        match self.active_zone {
            SettingsFocusZone::Rail => match cmd {
                GamepadCommand::Navigate(Direction::Up) => {
                    if self.step_category(-1, cx) {
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                    } else {
                        crate::PanelNavOutcome::ConsumedSilent
                    }
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    if self.step_category(1, cx) {
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                    } else {
                        crate::PanelNavOutcome::ConsumedSilent
                    }
                }
                GamepadCommand::Navigate(Direction::Right) | GamepadCommand::Confirm => {
                    let rows = self.focus_rows(cx);
                    if let Some(first) = rows.first().cloned() {
                        self.active_zone = SettingsFocusZone::Content;
                        self.focused_row = Some(first.clone());
                        self.pending_scroll_to_focus = true;
                        let _ = self.ensure_focused_visible(&first, cx);
                        cx.notify();
                        crate::PanelNavOutcome::Consumed(if matches!(cmd, GamepadCommand::Confirm) {
                            dolphin_ui_sfx::UiSfxKind::Confirm
                        } else {
                            dolphin_ui_sfx::UiSfxKind::Focus
                        })
                    } else {
                        crate::PanelNavOutcome::ConsumedSilent
                    }
                }
                GamepadCommand::ScrollY(delta) => {
                    let step = cx.global::<DesignTokens>().scale.gamepad_scroll_step();
                    scroll_handle_by_gamepad(&self.scroll_handle, delta, step);
                    cx.notify();
                    crate::PanelNavOutcome::ConsumedSilent
                }
                GamepadCommand::Back => crate::PanelNavOutcome::Ignored,
                _ => crate::PanelNavOutcome::Ignored,
            },
            SettingsFocusZone::Content => match cmd {
                GamepadCommand::ScrollY(delta) => {
                    let step = cx.global::<DesignTokens>().scale.gamepad_scroll_step();
                    scroll_handle_by_gamepad(&self.scroll_handle, delta, step);
                    cx.notify();
                    crate::PanelNavOutcome::ConsumedSilent
                }
                GamepadCommand::Navigate(Direction::Up) => {
                    if self.move_content_row(-1, cx) {
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                    } else {
                        crate::PanelNavOutcome::ConsumedSilent
                    }
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    if self.move_content_row(1, cx) {
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                    } else {
                        crate::PanelNavOutcome::ConsumedSilent
                    }
                }
                GamepadCommand::Navigate(Direction::Left) => {
                    let row = self.current_content_row(cx);
                    if let Some(row) = row {
                        if row.is_horizontal_control() {
                            let moved = self.step_horizontal_row(&row, -1, cx);
                            cx.notify();
                            if moved {
                                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                            } else {
                                crate::PanelNavOutcome::ConsumedSilent
                            }
                        } else if matches!(row, SettingsRow::StoragePrefixesCard) {
                            self.focused_row = Some(SettingsRow::StorageGamesCard);
                            self.pending_scroll_to_focus = true;
                            cx.notify();
                            crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                        } else if matches!(row, SettingsRow::StoragePrefixesChangeDir) {
                            self.focused_row = Some(SettingsRow::StorageGamesChangeDir);
                            self.pending_scroll_to_focus = true;
                            cx.notify();
                            crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                        } else if let Some(group) = self.local_game_horizontal_group(&row, cx)
                            && let Some(idx) = group.iter().position(|r| r == &row)
                            && idx > 0
                        {
                            self.focused_row = Some(group[idx - 1].clone());
                            self.pending_scroll_to_focus = true;
                            cx.notify();
                            crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                        } else {
                            self.active_zone = SettingsFocusZone::Rail;
                            self.focused_row = None;
                            self.pending_scroll_to_focus = false;
                            cx.notify();
                            crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                        }
                    } else {
                        self.active_zone = SettingsFocusZone::Rail;
                        self.focused_row = None;
                        self.pending_scroll_to_focus = false;
                        cx.notify();
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                    }
                }
                GamepadCommand::Navigate(Direction::Right) => {
                    if let Some(row) = self.current_content_row(cx) {
                        if row.is_horizontal_control() {
                            let moved = self.step_horizontal_row(&row, 1, cx);
                            cx.notify();
                            if moved {
                                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                            } else {
                                crate::PanelNavOutcome::ConsumedSilent
                            }
                        } else if matches!(row, SettingsRow::StorageGamesCard) {
                            self.focused_row = Some(SettingsRow::StoragePrefixesCard);
                            self.pending_scroll_to_focus = true;
                            cx.notify();
                            crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                        } else if matches!(row, SettingsRow::StorageGamesChangeDir) {
                            self.focused_row = Some(SettingsRow::StoragePrefixesChangeDir);
                            self.pending_scroll_to_focus = true;
                            cx.notify();
                            crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                        } else if let Some(group) = self.local_game_horizontal_group(&row, cx)
                            && let Some(idx) = group.iter().position(|r| r == &row)
                            && idx + 1 < group.len()
                        {
                            self.focused_row = Some(group[idx + 1].clone());
                            self.pending_scroll_to_focus = true;
                            cx.notify();
                            crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                        } else {
                            crate::PanelNavOutcome::ConsumedSilent
                        }
                    } else {
                        crate::PanelNavOutcome::ConsumedSilent
                    }
                }
                GamepadCommand::Confirm => {
                    if let Some(row) = self.current_content_row(cx) {
                        self.focused_row = Some(row.clone());
                        self.activate_row(row, window, cx);
                        cx.notify();
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Confirm)
                    } else {
                        crate::PanelNavOutcome::Ignored
                    }
                }
                GamepadCommand::Back => {
                    self.active_zone = SettingsFocusZone::Rail;
                    self.focused_row = None;
                    self.pending_scroll_to_focus = false;
                    cx.notify();
                    crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back)
                }
                _ => crate::PanelNavOutcome::Ignored,
            },
        }
    }

    fn reset_content_scroll(&self) {
        let mut offset = self.scroll_handle.offset();
        offset.y = Pixels::from(0.0);
        self.scroll_handle.set_offset(offset);
    }

    /// Returns the navigation SFX to play when clicking a Settings rail category item.
    fn rail_click_sfx(
        active: SettingsCategory,
        clicked: SettingsCategory,
    ) -> Option<dolphin_ui_sfx::UiSfxKind> {
        (active != clicked).then_some(dolphin_ui_sfx::UiSfxKind::Focus)
    }

    fn select_category(&mut self, category: SettingsCategory, cx: &mut Context<Self>) {
        if self.active_category != category {
            self.active_category = category;
            self.focused_row = None;
            self.pending_scroll_to_focus = false;
            self.language_dropdown.update(cx, |dd, cx| dd.close(cx));
            self.local_game_default_proton_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            self.local_game_default_steamrt_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            self.text_edit.reset();
            self.state.clear_all_delete_prompts();
            self.local_game_uninstall_prompt = None;
            self.storage_open_row_menu = None;
            self.storage_menu_index = 0;
            self.storage_confirm_uninstall_id = None;
            self.inline_prompt_choice = 0;
            self.reset_content_scroll();
            if category == SettingsCategory::LocalGame {
                self.refresh_local_runtime_overview_async(cx);
            } else if category == SettingsCategory::Storage {
                self.refresh_storage_summary_async(cx);
            }
        }
        self.active_zone = SettingsFocusZone::Rail;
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
            self.focused_row = None;
            self.pending_scroll_to_focus = false;
            self.language_dropdown.update(cx, |dd, cx| dd.close(cx));
            self.local_game_default_proton_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            self.local_game_default_steamrt_dropdown
                .update(cx, |dd, cx| dd.close(cx));
            self.text_edit.reset();
            self.state.clear_all_delete_prompts();
            self.local_game_uninstall_prompt = None;
            self.storage_open_row_menu = None;
            self.storage_menu_index = 0;
            self.storage_confirm_uninstall_id = None;
            self.inline_prompt_choice = 0;
            self.reset_content_scroll();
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

    fn current_content_row(&self, cx: &App) -> Option<SettingsRow> {
        let rows = self.focus_rows(cx);
        if rows.is_empty() {
            return None;
        }
        self.focused_row
            .as_ref()
            .filter(|r| rows.contains(r))
            .cloned()
            .or_else(|| rows.first().cloned())
    }

    fn move_content_row(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let rows = self.focus_rows(cx);
        if rows.is_empty() {
            self.active_zone = SettingsFocusZone::Rail;
            self.focused_row = None;
            self.pending_scroll_to_focus = false;
            cx.notify();
            return false;
        }
        let prev_row = self.focused_row.clone();
        let current_idx = self
            .focused_row
            .as_ref()
            .and_then(|r| rows.iter().position(|item| item == r))
            .unwrap_or(0);
        let max_idx = (rows.len() - 1) as isize;
        let current_row = &rows[current_idx];
        if self.active_category == SettingsCategory::Storage && delta != 0 {
            let next_row = match (current_row, delta > 0) {
                (SettingsRow::StorageRefresh, true) => Some(SettingsRow::StorageGamesCard),
                (SettingsRow::StorageRefresh, false) => Some(SettingsRow::StorageRefresh),
                (SettingsRow::StorageGamesCard, false)
                | (SettingsRow::StoragePrefixesCard, false) => Some(SettingsRow::StorageRefresh),
                (SettingsRow::StorageGamesCard, true) => Some(SettingsRow::StorageGamesChangeDir),
                (SettingsRow::StoragePrefixesCard, true) => {
                    Some(SettingsRow::StoragePrefixesChangeDir)
                }
                (SettingsRow::StorageGamesChangeDir, false) => Some(SettingsRow::StorageGamesCard),
                (SettingsRow::StoragePrefixesChangeDir, false) => {
                    Some(SettingsRow::StoragePrefixesCard)
                }
                (SettingsRow::StorageGamesChangeDir, true)
                | (SettingsRow::StoragePrefixesChangeDir, true) => rows.get(5).cloned(),
                (_, false) if current_idx == 5 => match self.storage_active_tab {
                    storage::StorageActiveTab::Games => Some(SettingsRow::StorageGamesChangeDir),
                    storage::StorageActiveTab::Prefixes => {
                        Some(SettingsRow::StoragePrefixesChangeDir)
                    }
                },
                _ => None,
            };
            if let Some(target) = next_row {
                let changed = prev_row.as_ref() != Some(&target);
                self.focused_row = Some(target);
                self.pending_scroll_to_focus = true;
                cx.notify();
                return changed;
            }
        }
        let next_idx = if delta > 0 {
            let group_end = self
                .local_game_horizontal_group(current_row, cx)
                .and_then(|group| {
                    group
                        .iter()
                        .filter_map(|g| rows.iter().position(|r| r == g))
                        .max()
                })
                .unwrap_or(current_idx);
            (group_end as isize + delta).clamp(0, max_idx) as usize
        } else if delta < 0 {
            let group_start = self
                .local_game_horizontal_group(current_row, cx)
                .and_then(|group| {
                    group
                        .iter()
                        .filter_map(|g| rows.iter().position(|r| r == g))
                        .min()
                })
                .unwrap_or(current_idx);
            let raw_prev = (group_start as isize + delta).clamp(0, max_idx) as usize;
            if raw_prev < group_start {
                self.local_game_horizontal_group(&rows[raw_prev], cx)
                    .and_then(|group| {
                        group
                            .iter()
                            .filter_map(|g| rows.iter().position(|r| r == g))
                            .min()
                    })
                    .unwrap_or(raw_prev)
            } else {
                raw_prev
            }
        } else {
            current_idx
        };
        let next = rows[next_idx].clone();
        let changed = prev_row.as_ref() != Some(&next);
        self.focused_row = Some(next.clone());
        self.pending_scroll_to_focus = true;
        let _ = self.ensure_focused_visible(&next, cx);
        cx.notify();
        changed
    }

    fn ensure_focused_visible(&mut self, row: &SettingsRow, cx: &App) -> bool {
        let bounds_map = self.focus_bounds.borrow();
        let Some(rect) = bounds_map.get(row) else {
            return false;
        };
        let rows = self.focus_rows(cx);
        let is_first = rows.first() == Some(row);
        let is_last = rows.last() == Some(row);
        if scroll_rect_into_view(&self.scroll_handle, *rect, is_first, is_last, 28.0) {
            self.pending_scroll_to_focus = false;
            true
        } else {
            false
        }
    }

    pub(super) fn is_row_focused(&self, row: &SettingsRow, cx: &App) -> bool {
        should_show_focus_ring(cx)
            && self.active_zone == SettingsFocusZone::Content
            && !self.has_inline_confirmation()
            && self.focused_row.as_ref() == Some(row)
    }

    fn step_horizontal_row(
        &mut self,
        row: &SettingsRow,
        delta: i8,
        cx: &mut Context<Self>,
    ) -> bool {
        match row {
            SettingsRow::UiScale => {
                let prev = self.state.ui_scale();
                let next = prev.step(i16::from(delta));
                if next != prev {
                    self.set_ui_scale(next, cx);
                    true
                } else {
                    false
                }
            }
            SettingsRow::FontSize => {
                let prev = self.state.font_size();
                let next = prev.step(i16::from(delta));
                if next != prev {
                    self.set_font_size(next, cx);
                    true
                } else {
                    false
                }
            }
            SettingsRow::AfterLaunch => {
                let options = after_launch_options();
                let current = self.state.after_launch();
                let idx = options
                    .iter()
                    .position(|&(_, _, action)| action == current)
                    .unwrap_or(0) as isize;
                let next_idx = (idx + isize::from(delta)).clamp(0, options.len() as isize - 1);
                if next_idx != idx {
                    let (_, _, next_action) = options[next_idx as usize];
                    self.set_after_launch(next_action, cx);
                    true
                } else {
                    false
                }
            }
            SettingsRow::DownloadWorkers => {
                let current = self.session.read(cx).global_settings.download_workers;
                let next = step_download_workers(current, delta);
                if next != current {
                    self.set_download_workers(next, cx);
                    true
                } else {
                    false
                }
            }
            SettingsRow::SpeedLimit => {
                let current = self.session.read(cx).global_settings.max_download_speed_kbps;
                let next = step_speed_limit_kbps(current, delta);
                if next != current {
                    self.set_speed_limit_kbps(next, cx);
                    true
                } else {
                    false
                }
            }
            SettingsRow::GamepadModeUi => {
                let next = delta > 0;
                if self.gamepad_mode_ui_toggle.read(cx).checked != next {
                    self.gamepad_mode_ui_toggle.update(cx, |t, cx| {
                        t.checked = next;
                        cx.notify();
                    });
                    crate::play_ui_sfx(
                        cx,
                        if next {
                            dolphin_ui_sfx::UiSfxKind::ToggleOn
                        } else {
                            dolphin_ui_sfx::UiSfxKind::ToggleOff
                        },
                    );
                    self.set_gamepad_mode_ui(next, cx);
                    true
                } else {
                    false
                }
            }
            SettingsRow::UpdateChannel => {
                // Stable channel is Coming Soon; keep channel on Beta.
                if self.state.update_channel() != UpdateChannel::Beta {
                    self.set_update_channel(UpdateChannel::Beta, cx);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn activate_row(&mut self, row: SettingsRow, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_category == SettingsCategory::LocalGame {
            self.activate_local_game_row(row, cx);
            return;
        }
        match row {
            SettingsRow::GamepadModeUi => {
                let next = !self.gamepad_mode_ui_toggle.read(cx).checked;
                self.gamepad_mode_ui_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
                self.set_gamepad_mode_ui(next, cx);
            }
            SettingsRow::Language => {
                self.language_dropdown.update(cx, |dd, cx| {
                    if dd.is_open() {
                        dd.close(cx);
                    } else {
                        dd.open_menu(cx);
                    }
                });
                cx.notify();
            }
            SettingsRow::UiScale => {
                self.set_ui_scale(UiScale::DEFAULT, cx);
            }
            SettingsRow::FontSize => {
                self.set_font_size(FontSize::DEFAULT, cx);
            }
            SettingsRow::UiSoundEffects => {
                let next = !self.ui_sound_effects_toggle.read(cx).checked;
                if !next {
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::ToggleOff);
                }
                self.ui_sound_effects_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                self.set_ui_sound_effects(next, cx);
            }
            SettingsRow::StartupVideo => {
                let next = !self.startup_video_toggle.read(cx).checked;
                self.startup_video_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
                self.set_startup_video_enabled(next, cx);
            }
            SettingsRow::NavigationGuide => {
                let next = !self.navigation_guide_toggle.read(cx).checked;
                self.navigation_guide_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
                self.set_show_navigation_guide(next, cx);
            }
            SettingsRow::BrandLogo => {
                let next = !self.brand_logo_toggle.read(cx).checked;
                self.brand_logo_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
                self.set_show_brand_logo(next, cx);
            }
            SettingsRow::AfterLaunch => {
                let options = after_launch_options();
                let current = self.state.after_launch();
                let idx = options
                    .iter()
                    .position(|&(_, _, action)| action == current)
                    .unwrap_or(0);
                let next_idx = (idx + 1) % options.len();
                self.set_after_launch(options[next_idx].2, cx);
            }
            SettingsRow::SteamGridDbApiKey => {
                self.text_edit.enter();
                self.steamgriddb_api_key_input
                    .focus_handle(cx)
                    .focus(window, cx);
            }
            SettingsRow::SteamGridDbApiHelpLink => {
                Self::open_steamgriddb_api_prefs_url();
            }
            SettingsRow::DownloadWorkers => {
                let current = self.session.read(cx).global_settings.download_workers;
                let next = if current >= 8 {
                    1
                } else {
                    step_download_workers(current, 1)
                };
                self.set_download_workers(next, cx);
            }
            SettingsRow::SpeedLimit => {
                let current = self.session.read(cx).global_settings.max_download_speed_kbps;
                let max_preset = *dolphin_ui_controllers::launcher_settings::SPEED_LIMIT_PRESETS_KBPS
                    .last()
                    .unwrap_or(&102_400);
                let next = if current >= max_preset {
                    0
                } else {
                    step_speed_limit_kbps(current, 1)
                };
                self.set_speed_limit_kbps(next, cx);
            }
            SettingsRow::AllowWhilePlaying => {
                let next = !self.allow_downloads_while_playing_toggle.read(cx).checked;
                self.allow_downloads_while_playing_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
                self.set_allow_downloads_while_playing(next, cx);
            }
            SettingsRow::DefaultInstallDir => {
                self.browse_directory(true, cx);
            }
            SettingsRow::DefaultPrefixDir => {
                self.browse_directory(false, cx);
            }
            SettingsRow::ProtonCheckUpdate => {
                self.check_proton_update(cx);
            }
            SettingsRow::ProtonInstallOrUpdate => {
                let proton = self.session.read(cx).native_proton.clone();
                if !Self::proton_update_disabled(&proton) {
                    self.install_or_update_proton(cx);
                }
            }
            SettingsRow::ProtonRepair => {
                self.repair_proton(cx);
            }
            SettingsRow::HudPreviewOverview => {
                self.open_hud_preview_lightbox(cx);
            }
            SettingsRow::HudCheckUpdate => {
                self.check_dolphin_hud_update(cx);
            }
            SettingsRow::HudInstallOrUpdate => {
                let hud = self.session.read(cx).dolphin_hud.clone();
                if !Self::hud_update_disabled(&hud) {
                    self.install_or_update_dolphin_hud(cx);
                }
            }
            SettingsRow::HudRepair => {
                self.repair_dolphin_hud(cx);
            }
            SettingsRow::HudDelete => {
                self.state.request_delete_hud();
                self.inline_prompt_choice = 0;
                self.pending_scroll_to_focus = true;
            }
            SettingsRow::XxmiMasterToggle => {
                let next = !self.session.read(cx).xxmi.enabled;
                self.xxmi_master_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
                self.set_xxmi_enabled(next, cx);
            }
            SettingsRow::XxmiCheckUpdates => {
                self.check_xxmi_updates(cx);
            }
            SettingsRow::XxmiDelete => {
                self.state.request_xxmi_delete_menu();
                self.inline_prompt_choice = 0;
                self.pending_scroll_to_focus = true;
            }
            SettingsRow::XxmiDownloadPackage(pkg) => {
                self.request_or_download_xxmi_package(pkg, cx);
            }
            SettingsRow::XxmiUpdatePackage(pkg) => {
                self.download_or_update_xxmi_package(pkg, cx);
            }
            SettingsRow::XxmiGameToggle(pkg) => {
                if let Some(game_id) = pkg.game_id() {
                    let current = self
                        .session
                        .read(cx)
                        .xxmi
                        .package(pkg)
                        .is_some_and(|p| p.enabled);
                    let next = !current;
                    if let Some(toggle) = self.xxmi_game_toggles.get(&pkg) {
                        toggle.update(cx, |t, cx| {
                            t.checked = next;
                            cx.notify();
                        });
                    }
                    crate::play_ui_sfx(
                        cx,
                        if next {
                            dolphin_ui_sfx::UiSfxKind::ToggleOn
                        } else {
                            dolphin_ui_sfx::UiSfxKind::ToggleOff
                        },
                    );
                    self.set_xxmi_game_enabled(game_id.to_string(), next, cx);
                }
            }
            SettingsRow::XxmiOpenModsDir(pkg) => {
                if let Some(game_id) = pkg.game_id() {
                    self.open_xxmi_mods_dir(game_id.to_string(), cx);
                }
            }
            SettingsRow::XxmiDeletePackage(pkg) => {
                let (installed, has_old_data, can_delete) = {
                    let sess = self.session.read(cx);
                    let overview = &sess.xxmi;
                    let any_busy = overview.packages.iter().any(|p| p.busy) || overview.nrmm.busy;
                    let state = overview.package(pkg);
                    let installed = state.is_some_and(|p| p.installed);
                    let has_old_data = state.is_some_and(|p| p.has_existing_user_data);
                    let can_delete = !overview.checking_updates
                        && !any_busy
                        && sess.running_state == RunningState::Idle
                        && (installed || has_old_data);
                    (installed, has_old_data, can_delete)
                };
                if can_delete {
                    if installed {
                        self.state.request_xxmi_package_delete_menu(pkg);
                    } else if has_old_data {
                        self.state
                            .request_xxmi_package_delete_confirm(pkg, XxmiDeleteMode::CleanRemove);
                    }
                    self.inline_prompt_choice = 0;
                    self.pending_scroll_to_focus = true;
                }
            }
            SettingsRow::NrmmDownloadOrUpdate => {
                self.download_or_update_nrmm(cx);
            }
            SettingsRow::NrmmLaunch => {
                self.launch_nrmm(cx);
            }
            SettingsRow::NrmmAutoLaunchToggle => {
                let nrmm = &self.session.read(cx).xxmi.nrmm;
                if nrmm.installed {
                    let next = !nrmm.auto_launch;
                    self.nrmm_auto_launch_toggle.update(cx, |t, cx| {
                        t.checked = next;
                        cx.notify();
                    });
                    crate::play_ui_sfx(
                        cx,
                        if next {
                            dolphin_ui_sfx::UiSfxKind::ToggleOn
                        } else {
                            dolphin_ui_sfx::UiSfxKind::ToggleOff
                        },
                    );
                    self.set_nrmm_auto_launch(next, cx);
                }
            }
            SettingsRow::UpdateChannel => {
                // Stable channel is Coming Soon; ensure channel stays on Beta.
                if self.state.update_channel() != UpdateChannel::Beta {
                    self.set_update_channel(UpdateChannel::Beta, cx);
                }
            }
            SettingsRow::AutoCheckUpdates => {
                let next = !self.auto_check_updates_toggle.read(cx).checked;
                self.auto_check_updates_toggle.update(cx, |t, cx| {
                    t.checked = next;
                    cx.notify();
                });
                crate::play_ui_sfx(
                    cx,
                    if next {
                        dolphin_ui_sfx::UiSfxKind::ToggleOn
                    } else {
                        dolphin_ui_sfx::UiSfxKind::ToggleOff
                    },
                );
                self.set_auto_check_updates(next, cx);
            }
            SettingsRow::CheckForUpdates => {
                self.check_app_update(cx);
            }
            SettingsRow::InstallOrRestart => {
                self.install_or_restart_app_update(cx);
            }
            SettingsRow::RepairLauncher => {
                self.repair_app_update(cx);
            }
            SettingsRow::StorageRefresh => {
                self.refresh_storage_summary_async(cx);
            }
            SettingsRow::StorageGamesCard => {
                self.storage_active_tab = storage::StorageActiveTab::Games;
                self.storage_open_row_menu = None;
                self.storage_menu_index = 0;
                self.storage_confirm_uninstall_id = None;
                self.state.clear_all_delete_prompts();
            }
            SettingsRow::StoragePrefixesCard => {
                self.storage_active_tab = storage::StorageActiveTab::Prefixes;
                self.storage_open_row_menu = None;
                self.storage_menu_index = 0;
                self.storage_confirm_uninstall_id = None;
                self.state.clear_all_delete_prompts();
            }
            SettingsRow::StorageGamesChangeDir => {
                self.browse_directory(true, cx);
            }
            SettingsRow::StoragePrefixesChangeDir => {
                self.browse_directory(false, cx);
            }
            SettingsRow::StorageGameRow(install_id) => {
                let key = format!("game_{install_id}");
                if self.storage_open_row_menu.as_deref() == Some(key.as_str()) {
                    self.storage_open_row_menu = None;
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Back);
                } else {
                    self.storage_open_row_menu = Some(key);
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Confirm);
                }
                self.storage_menu_index = 0;
            }
            SettingsRow::StoragePrefixRow(prefix_name)
            | SettingsRow::StorageLegacyPrefixRow(prefix_name) => {
                let key = format!("pfx_{prefix_name}");
                if self.storage_open_row_menu.as_deref() == Some(key.as_str()) {
                    self.storage_open_row_menu = None;
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Back);
                } else {
                    self.storage_open_row_menu = Some(key);
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Confirm);
                }
                self.storage_menu_index = 0;
            }
            SettingsRow::AboutBugReport => open_external_url(BUG_REPORT_ISSUE_URL),
            SettingsRow::AboutGameRequest => open_external_url(GAME_REQUEST_ISSUE_URL),
            SettingsRow::AboutCopySystemInfo => self.copy_system_info(cx),
            SettingsRow::AboutOpenLogs => open_launcher_logs_dir(),
            SettingsRow::AboutWebsite => open_external_url(ABOUT_WEBSITE_URL),
            SettingsRow::AboutGithubRepo => open_external_url(ABOUT_GITHUB_URL),
            SettingsRow::AboutDolphinProton => open_external_url(ABOUT_PROTON_REPO_URL),
            SettingsRow::AboutDolphinHud => {
                self.open_external_url_via_backend(ABOUT_HUD_REPO_URL, cx);
            }
            local_row @ (SettingsRow::LocalGameGuidePreview
            | SettingsRow::LocalGameCopyPath
            | SettingsRow::LocalGameOpenFolder
            | SettingsRow::LocalGameCancelOp
            | SettingsRow::LocalGameUmuAction
            | SettingsRow::LocalGameUmuRepair
            | SettingsRow::LocalGameUmuUninstall
            | SettingsRow::LocalGameSteamRtAction(_)
            | SettingsRow::LocalGameSteamRtRemove(_)
            | SettingsRow::LocalGameDefaultProton
            | SettingsRow::LocalGameDefaultProtonDownload
            | SettingsRow::LocalGameDefaultSteamRt
            | SettingsRow::LocalGameDefaultSteamRtDownload
            | SettingsRow::LocalGameSectionTab(_)
            | SettingsRow::LocalGameProtonTab(_)
            | SettingsRow::LocalGameRemoveProton(_)
            | SettingsRow::LocalGameInstallProton(_, _)
            | SettingsRow::LocalGameAnticheatAction
            | SettingsRow::LocalGameAnticheatRemove
            | SettingsRow::LocalGameAnticheatDefaultToggle
            | SettingsRow::LocalGameVoicesAction
            | SettingsRow::LocalGameVoicesRemove
            | SettingsRow::LocalGameVoicesDefaultToggle) => {
                self.activate_local_game_row(local_row, cx);
            }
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
                        self.pending_scroll_to_focus = true;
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
                        self.pending_scroll_to_focus = true;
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
            if !next.steamgriddb_api_key.trim().is_empty()
                && self.focused_row == Some(SettingsRow::SteamGridDbApiHelpLink)
            {
                self.focused_row = Some(SettingsRow::SteamGridDbApiKey);
            }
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

    fn set_language(&mut self, locale: AppLocale, cx: &mut Context<Self>) {
        let idx = AppLocale::ALL.iter().position(|&l| l == locale);
        self.language_dropdown.update(cx, |dd, cx| {
            if dd.selected_index != idx {
                dd.set_selected_index(idx, cx);
            }
            if dd.is_open() {
                dd.close(cx);
            }
        });
        self.apply_language_selection(locale, cx);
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

    fn set_ui_scale(&mut self, scale: UiScale, cx: &mut Context<Self>) {
        self.ui_scale_slider.update(cx, |s, cx| {
            s.set_value(scale.percent(), cx);
        });
        self.apply_ui_scale_selection(scale, cx);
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

    fn set_font_size(&mut self, size: FontSize, cx: &mut Context<Self>) {
        self.font_size_slider.update(cx, |s, cx| {
            s.set_value(size.percent(), cx);
        });
        self.apply_font_size_selection(size, cx);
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
            crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::ToggleOn);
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

        if !key.is_empty() && self.focused_row == Some(SettingsRow::SteamGridDbApiHelpLink) {
            self.focused_row = Some(SettingsRow::SteamGridDbApiKey);
        }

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
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let err_title = cx.tr("settings.xxmi_check_err");
        cx.spawn(async move |weak_self, cx| {
            let result = backend.check_xxmi_updates().await;
            let _ = weak_self.update(cx, |this, cx| {
                this.checking_xxmi_updates = false;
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
            self.pending_scroll_to_focus = true;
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

    #[cfg(test)]
    fn app_update_install_label(status: &AppUpdateStatus) -> &'static str {
        Self::app_update_install_label_for_locale(status, AppLocale::EnUs)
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

    pub(super) fn row_container(
        &self,
        id: impl Into<ElementId>,
        row: SettingsRow,
        cx: &App,
        t: &DesignTokens,
    ) -> gpui::Stateful<gpui::Div> {
        let focused = self.is_row_focused(&row, cx);
        let bounds_map = Rc::clone(&self.focus_bounds);
        let mut el = div()
            .id(id)
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            });
        if focused {
            el = el.shadow(focus_glow_shadow(t));
        }
        el.on_prepaint(move |info, _, _| {
            record_focus_bounds(&bounds_map, row.clone(), info.bounds);
        })
    }

    fn dual_row_container(
        &self,
        id: impl Into<ElementId>,
        primary_row: SettingsRow,
        secondary_row: Option<SettingsRow>,
        cx: &App,
        t: &DesignTokens,
    ) -> gpui::Stateful<gpui::Div> {
        let focused = self.is_row_focused(&primary_row, cx)
            || secondary_row
                .as_ref()
                .is_some_and(|r| self.is_row_focused(r, cx));
        let bounds_map = Rc::clone(&self.focus_bounds);
        div()
            .id(id)
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
            .on_prepaint(move |info, _, _| {
                record_focus_bounds(&bounds_map, primary_row.clone(), info.bounds);
                if let Some(ref sec) = secondary_row {
                    record_focus_bounds(&bounds_map, sec.clone(), info.bounds);
                }
            })
    }

    pub(super) fn focus_button_wrap(&self, row: &SettingsRow, t: &DesignTokens, cx: &App) -> gpui::Div {
        let focused = self.is_row_focused(row, cx);
        let mut wrap = div()
            .rounded(t.radius.sm)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            });
        if focused {
            wrap = wrap.bg(t.colors.bg_surface).shadow(focus_glow_shadow(t));
        }
        wrap
    }

    /// Wraps an individual button or toggle with a focus ring and records its bounds for scrolling.
    pub(super) fn focus_control_wrap(
        &self,
        id: impl Into<ElementId>,
        row: SettingsRow,
        t: &DesignTokens,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let bounds_map = Rc::clone(&self.focus_bounds);
        self.focus_button_wrap(&row, t, cx)
            .id(id)
            .on_prepaint(move |info, _, _| {
                record_focus_bounds(&bounds_map, row.clone(), info.bounds);
            })
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input_focused = self.active_category == SettingsCategory::General
            && self
                .steamgriddb_api_key_input
                .focus_handle(cx)
                .is_focused(window);
        if input_focused {
            self.text_edit.enter();
        } else {
            self.text_edit.exit();
        }
        if self.pending_scroll_to_focus {
            if self.active_zone == SettingsFocusZone::Content
                && let Some(row) = self.focused_row.clone()
            {
                let _ = self.ensure_focused_visible(&row, cx);
            } else {
                self.pending_scroll_to_focus = false;
            }
        }
        let t = *cx.tokens();
        self.focus_bounds.borrow_mut().clear();

        let show_ring = should_show_focus_ring(cx);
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
            let is_focused = show_ring
                && !self.has_inline_confirmation()
                && self.active_zone == SettingsFocusZone::Rail
                && is_active;
            let mut item = div()
                .id(SharedString::from(format!("gp_set_rail_{}", cat.id_slug())))
                .cursor_pointer()
                .w_full()
                .px(t.scale.space_sm())
                .py(t.scale.space_sm())
                .rounded(t.radius.md)
                .flex()
                .items_center()
                .gap(t.scale.space_sm())
                .bg(if is_focused {
                    t.colors.accent_primary
                } else if is_active {
                    t.colors.accent_soft
                } else {
                    t.colors.transparent
                })
                .hover(|s| {
                    if is_active {
                        s
                    } else {
                        s.bg(t.colors.bg_surface_hover)
                    }
                });

            if is_focused || is_active {
                item = item.border_1().border_color(t.colors.accent_primary);
            } else {
                item = item.border_1().border_color(t.colors.transparent);
            }

            item = item
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(kind) = Self::rail_click_sfx(this.active_category, cat) {
                        crate::play_ui_sfx(cx, kind);
                    }
                    this.select_category(cat, cx);
                }))
                .child(
                    svg()
                        .path(cat.icon_path())
                        .size(t.scale.icon_sm())
                        .flex_shrink_0()
                        .text_color(if is_focused {
                            t.colors.text_on_accent
                        } else if is_active {
                            t.colors.accent_primary
                        } else {
                            t.colors.text_secondary
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_size(t.typography.sm())
                        .font_weight(if is_active {
                            gpui::FontWeight::BOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .text_color(if is_focused {
                            t.colors.text_on_accent
                        } else if is_active {
                            t.colors.text_primary
                        } else {
                            t.colors.text_secondary
                        })
                        .child(cat.localized_label(cx)),
                );

            if badge_count > 0 {
                item = item.child(
                    div()
                        .flex_shrink_0()
                        .px(t.scale.space_xxs())
                        .min_w(t.scale.badge_size())
                        .h(t.scale.badge_size())
                        .rounded(t.radius.full)
                        .bg(t.colors.accent_primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_on_accent)
                        .child(badge_count.to_string()),
                );
            }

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
                    self.focus_button_wrap(&SettingsRow::StorageRefresh, &t, cx)
                        .id("gp_st_refresh_focus_wrap")
                        .on_prepaint({
                            let bounds_map = Rc::clone(&self.focus_bounds);
                            move |info, _, _| {
                                record_focus_bounds(
                                    &bounds_map,
                                    SettingsRow::StorageRefresh,
                                    info.bounds,
                                );
                            }
                        })
                        .child(
                            Button::new(label)
                                .id("gp_st_refresh_btn")
                                .tone(ButtonTone::Secondary)
                                .size(ButtonSize::Sm)
                                .disabled(refreshing)
                                .icon(
                                    svg()
                                        .path("icons/refresh.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_primary),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_storage_summary_async(cx);
                                })),
                        ),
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

        let mut content = div()
            .id("gamepad-settings-content-scroll")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_handle)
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

        div()
            .id("gamepad-settings-panel-root")
            .size_full()
            .flex()
            .flex_row()
            .min_h_0()
            .child(rail)
            .child(content)
    }
}


#[cfg(test)]
pub(super) fn test_mock_backend() -> Arc<dyn LauncherBackend> {
    Arc::new(tests::MockSettingsBackend::new())
}

#[cfg(test)]
mod tests;
