//! Pure validation, reactive diff helpers, and headless controller state
//! for global launcher settings.

use dolphin_domain::{
    AfterLaunchAction, FontSize, GlobalSettings, GlobalSettingsPatch, PrefixEntryInfo, UiScale,
    UpdateChannel, XxmiDeleteMode, XxmiPackageId,
};

/// Validates download workers count string (`1..=8`).
pub fn validate_download_workers(val: &str) -> Result<u8, &'static str> {
    match val.trim().parse::<u8>() {
        Ok(n) if (1..=8).contains(&n) => Ok(n),
        _ => Err("Download workers must be between 1 and 8"),
    }
}

/// Ordered download speed limit presets in KB/s (`0` = Unlimited).
pub const SPEED_LIMIT_PRESETS_KBPS: [u64; 6] = [0, 5_120, 10_240, 25_600, 51_200, 102_400];

/// Steps download worker count by `delta`, clamping to `1..=8`.
pub fn step_download_workers(current: u8, delta: i8) -> u8 {
    (i16::from(current.clamp(1, 8)) + i16::from(delta)).clamp(1, 8) as u8
}

/// Steps download speed limit across [`SPEED_LIMIT_PRESETS_KBPS`], handling custom Classic Mode values.
pub fn step_speed_limit_kbps(current: u64, delta: i8) -> u64 {
    if delta > 0 {
        SPEED_LIMIT_PRESETS_KBPS
            .iter()
            .copied()
            .find(|&preset| preset > current)
            .unwrap_or(SPEED_LIMIT_PRESETS_KBPS[SPEED_LIMIT_PRESETS_KBPS.len() - 1])
    } else if delta < 0 {
        SPEED_LIMIT_PRESETS_KBPS
            .iter()
            .copied()
            .rfind(|&preset| preset < current)
            .unwrap_or(SPEED_LIMIT_PRESETS_KBPS[0])
    } else {
        current
    }
}

/// Formats a download speed limit in KB/s for UI display.
pub fn format_speed_limit_label(kbps: u64) -> String {
    if kbps == 0 {
        "Unlimited".to_string()
    } else if kbps.is_multiple_of(1024) {
        format!("{} MB/s", kbps / 1024)
    } else {
        format!("{kbps} KB/s")
    }
}

/// Validates download bandwidth throttle string (`0` = unlimited, otherwise non-negative KB/s).
pub fn validate_speed_limit_kbps(val: &str) -> Result<u64, &'static str> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    match trimmed.parse::<u64>() {
        Ok(n) => Ok(n),
        _ => Err("Speed limit must be a valid non-negative integer"),
    }
}

/// Computes which settings child inputs changed relative to the last synced baseline.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingsSyncDiff {
    pub locale: Option<String>,
    pub ui_scale: Option<UiScale>,
    pub font_size: Option<FontSize>,
    pub after_launch: Option<AfterLaunchAction>,
    pub download_workers: Option<u8>,
    pub max_download_speed_kbps: Option<u64>,
    pub default_install_dir: Option<String>,
    pub default_prefix_dir: Option<String>,
    pub allow_downloads_while_playing: Option<bool>,
    pub gamepad_mode_ui: Option<bool>,
    pub ui_sound_effects: Option<bool>,
    pub startup_video_enabled: Option<bool>,
    pub show_navigation_guide: Option<bool>,
    pub show_brand_logo: Option<bool>,
    pub update_channel: Option<UpdateChannel>,
    pub auto_check_updates: Option<bool>,
}

impl SettingsSyncDiff {
    /// Returns `true` if any field displayed in the settings panel changed.
    fn has_panel_changes(&self) -> bool {
        self.locale.is_some()
            || self.ui_scale.is_some()
            || self.font_size.is_some()
            || self.after_launch.is_some()
            || self.download_workers.is_some()
            || self.max_download_speed_kbps.is_some()
            || self.default_install_dir.is_some()
            || self.default_prefix_dir.is_some()
            || self.allow_downloads_while_playing.is_some()
            || self.gamepad_mode_ui.is_some()
            || self.ui_sound_effects.is_some()
            || self.startup_video_enabled.is_some()
            || self.show_navigation_guide.is_some()
            || self.show_brand_logo.is_some()
            || self.update_channel.is_some()
            || self.auto_check_updates.is_some()
    }
}

/// Returns a field-level diff from `prev` to `next` so unchanged inputs are not overwritten.
pub fn compute_settings_sync_diff(
    prev: &GlobalSettings,
    next: &GlobalSettings,
) -> SettingsSyncDiff {
    SettingsSyncDiff {
        locale: (prev.locale != next.locale).then(|| next.locale.clone()),
        ui_scale: (prev.ui_scale != next.ui_scale).then_some(next.ui_scale),
        font_size: (prev.font_size != next.font_size).then_some(next.font_size),
        after_launch: (prev.after_launch != next.after_launch).then_some(next.after_launch),
        download_workers: (prev.download_workers != next.download_workers)
            .then_some(next.download_workers),
        max_download_speed_kbps: (prev.max_download_speed_kbps != next.max_download_speed_kbps)
            .then_some(next.max_download_speed_kbps),
        default_install_dir: (prev.default_install_dir != next.default_install_dir)
            .then(|| next.default_install_dir.clone()),
        default_prefix_dir: (prev.default_prefix_dir != next.default_prefix_dir)
            .then(|| next.default_prefix_dir.clone()),
        allow_downloads_while_playing: (prev.allow_downloads_while_playing
            != next.allow_downloads_while_playing)
            .then_some(next.allow_downloads_while_playing),
        gamepad_mode_ui: (prev.gamepad_mode_ui != next.gamepad_mode_ui)
            .then_some(next.gamepad_mode_ui),
        ui_sound_effects: (prev.ui_sound_effects != next.ui_sound_effects)
            .then_some(next.ui_sound_effects),
        startup_video_enabled: (prev.startup_video_enabled != next.startup_video_enabled)
            .then_some(next.startup_video_enabled),
        show_navigation_guide: (prev.show_navigation_guide != next.show_navigation_guide)
            .then_some(next.show_navigation_guide),
        show_brand_logo: (prev.show_brand_logo != next.show_brand_logo)
            .then_some(next.show_brand_logo),
        update_channel: (prev.update_channel != next.update_channel)
            .then_some(next.update_channel),
        auto_check_updates: (prev.auto_check_updates != next.auto_check_updates)
            .then_some(next.auto_check_updates),
    }
}

/// Returns the ordered After Launch UI options (`label`, `element_id`, `action`).
pub fn after_launch_options() -> &'static [(&'static str, &'static str, AfterLaunchAction)] {
    &[
        (
            "System Tray",
            "settings_lifecycle_system_tray",
            AfterLaunchAction::SystemTray,
        ),
        (
            "Keep Open",
            "settings_lifecycle_keep_open",
            AfterLaunchAction::KeepOpen,
        ),
        (
            "Exit Launcher",
            "settings_lifecycle_exit",
            AfterLaunchAction::ExitLauncher,
        ),
    ]
}

/// Formats the confirmation warning message when deleting a Wine/Proton prefix.
pub fn delete_prefix_warning_message(target: &PrefixEntryInfo) -> String {
    if target.is_shared {
        format!(
            "Prefix '{}' is a Shared Prefix (legacy). Deleting it will also remove legacy overlays and shader caches stored inside it.",
            target.name
        )
    } else if !target.is_legacy {
        format!(
            "Delete prefix '{}'? You will need to sign in again the next time you launch this game.",
            target.name
        )
    } else {
        format!(
            "Delete prefix '{}'? Wine/AppData inside this prefix will be permanently deleted.",
            target.name
        )
    }
}

/// Formats the confirmation warning message when deleting per-game AppData inside a shared prefix.
pub fn delete_game_in_prefix_warning_message(prefix_name: &str, install_id: &str) -> String {
    format!(
        "Delete AppData/log data for '{install_id}' inside prefix '{prefix_name}'? Other games in the shared prefix will not be affected."
    )
}

/// Formats the confirmation warning message when deleting Dolphin HUD.
pub fn delete_dolphin_hud_warning_message() -> &'static str {
    "Delete Dolphin HUD? This removes the installed Dolphin HUD runtime files, cleans up the user Vulkan implicit layer manifest, and turns off per-game Dolphin HUD toggles."
}

/// Formats the confirmation warning message when deleting XXMI Mods.
pub fn delete_xxmi_warning_message(mode: XxmiDeleteMode, preserved_codes: &[&str]) -> String {
    match mode {
        XxmiDeleteMode::RuntimeOnly => {
            "Delete XXMI Only? This removes XXMI Core Libs, NRMM, and game importer runtime files while keeping your existing Mods/, ShaderFixes/, and d3dx_user.ini data on disk.".to_string()
        }
        XxmiDeleteMode::CleanRemove => {
            if preserved_codes.is_empty() {
                "Clean Remove XXMI? This permanently deletes all XXMI files including Core Libs, NRMM, game importers, and any Mods/, ShaderFixes/, and d3dx_user.ini data.".to_string()
            } else {
                let list = preserved_codes.join(", ");
                format!(
                    "Clean Remove XXMI? This permanently deletes all XXMI files including saved mod data (Mods/, ShaderFixes/, d3dx_user.ini) for: {list}."
                )
            }
        }
    }
}

/// Formats the confirmation warning message when deleting a single game's XXMI package.
pub fn delete_xxmi_package_warning_message(pkg: XxmiPackageId, mode: XxmiDeleteMode) -> String {
    let code = pkg.short_code();
    let name = pkg.display_name();
    match mode {
        XxmiDeleteMode::RuntimeOnly => format!(
            "Delete {code} Only? This removes {name} ({code}) importer runtime files and disables XXMI for this game while keeping its Mods/, ShaderFixes/, and d3dx_user.ini data on disk. Other games and Core Libs are unaffected."
        ),
        XxmiDeleteMode::CleanRemove => format!(
            "Clean Remove {code}? This permanently deletes the {name} ({code}) package directory including all Mods/, ShaderFixes/, and d3dx_user.ini data and clears its NRMM path entry without affecting other games."
        ),
    }
}

/// Formats the inline prompt message when reinstalling an XXMI game package that still has saved user data on disk.
pub fn xxmi_existing_data_reinstall_message(pkg: XxmiPackageId) -> String {
    format!(
        "Existing client/mod data detected for {} ({}) (Mods/, ShaderFixes/, d3dx_user.ini). Keep your existing data or wipe it for a clean install?",
        pkg.display_name(),
        pkg.short_code()
    )
}

/// Two-step inline prompt state for deleting XXMI Mods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XxmiDeletePrompt {
    /// Step 1: User clicked "Delete XXMI" and is choosing between `RuntimeOnly` vs `CleanRemove`.
    ChooseMode,
    /// Step 2: User picked a mode and must confirm before deletion executes.
    Confirm(XxmiDeleteMode),
}

/// Headless controller state for the launcher global settings panel.
#[derive(Debug, Clone, PartialEq)]
pub struct LauncherSettingsState {
    after_launch: AfterLaunchAction,
    downloads_error: Option<String>,
    confirm_delete_prefix: Option<PrefixEntryInfo>,
    confirm_delete_game_in_prefix: Option<(String, String)>,
    confirm_delete_hud: bool,
    xxmi_delete_prompt: Option<XxmiDeletePrompt>,
    xxmi_package_delete_prompt: Option<(XxmiPackageId, XxmiDeletePrompt)>,
    xxmi_reinstall_prompt: Option<XxmiPackageId>,
    last_synced_settings: GlobalSettings,
}

impl Default for LauncherSettingsState {
    fn default() -> Self {
        Self::new(GlobalSettings::default())
    }
}

impl LauncherSettingsState {
    /// Creates a new [`LauncherSettingsState`] seeded from `initial_settings`.
    pub fn new(initial_settings: GlobalSettings) -> Self {
        Self {
            after_launch: initial_settings.after_launch,
            downloads_error: None,
            confirm_delete_prefix: None,
            confirm_delete_game_in_prefix: None,
            confirm_delete_hud: false,
            xxmi_delete_prompt: None,
            xxmi_package_delete_prompt: None,
            xxmi_reinstall_prompt: None,
            last_synced_settings: initial_settings,
        }
    }

    /// Returns the configured [`AfterLaunchAction`] for launching games.
    pub fn after_launch(&self) -> AfterLaunchAction {
        self.after_launch
    }

    /// Returns current inline download validation error, if any.
    pub fn downloads_error(&self) -> Option<&str> {
        self.downloads_error.as_deref()
    }

    /// Returns the pending prefix deletion confirmation target, if any.
    pub fn confirm_delete_prefix(&self) -> Option<&PrefixEntryInfo> {
        self.confirm_delete_prefix.as_ref()
    }

    /// Returns the pending per-game shared-prefix data deletion confirmation target `(prefix_name, install_id)`.
    pub fn confirm_delete_game_in_prefix(&self) -> Option<&(String, String)> {
        self.confirm_delete_game_in_prefix.as_ref()
    }

    /// Returns the last settings snapshot synchronized with backend session state.
    pub fn last_synced_settings(&self) -> &GlobalSettings {
        &self.last_synced_settings
    }

    /// Updates [`AfterLaunchAction`] and returns a patch when changed.
    pub fn set_after_launch(&mut self, action: AfterLaunchAction) -> Option<GlobalSettingsPatch> {
        if self.after_launch == action {
            return None;
        }
        self.after_launch = action;
        self.last_synced_settings.after_launch = action;
        Some(GlobalSettingsPatch {
            after_launch: Some(action),
            ..Default::default()
        })
    }

    /// Computes field-level diff against `next` and updates internal baseline when panel fields changed.
    pub fn sync_from_session(&mut self, next: &GlobalSettings) -> Option<SettingsSyncDiff> {
        let diff = compute_settings_sync_diff(&self.last_synced_settings, next);
        if let Some(after_launch) = diff.after_launch {
            self.after_launch = after_launch;
        }
        if diff.has_panel_changes() {
            self.last_synced_settings = next.clone();
            Some(diff)
        } else {
            None
        }
    }

    /// Validates download inputs and produces a [`GlobalSettingsPatch`] on success,
    /// or stores and returns the validation error message on failure.
    pub fn prepare_save_download_settings(
        &mut self,
        workers_raw: &str,
        speed_raw: &str,
    ) -> Result<GlobalSettingsPatch, String> {
        let workers = match validate_download_workers(workers_raw) {
            Ok(v) => v,
            Err(err) => {
                self.downloads_error = Some(err.to_string());
                return Err(err.to_string());
            }
        };
        let speed = match validate_speed_limit_kbps(speed_raw) {
            Ok(v) => v,
            Err(err) => {
                self.downloads_error = Some(err.to_string());
                return Err(err.to_string());
            }
        };

        self.downloads_error = None;
        Ok(GlobalSettingsPatch {
            download_workers: Some(workers),
            max_download_speed_kbps: Some(speed),
            ..Default::default()
        })
    }

    /// Builds a trimmed [`GlobalSettingsPatch`] for default install and Wine prefix directories.
    pub fn build_file_paths_patch(
        install_dir_raw: &str,
        prefix_dir_raw: &str,
    ) -> GlobalSettingsPatch {
        GlobalSettingsPatch {
            default_install_dir: Some(install_dir_raw.trim().to_string()),
            default_prefix_dir: Some(prefix_dir_raw.trim().to_string()),
            ..Default::default()
        }
    }

    /// Updates `allow_downloads_while_playing` baseline and returns a patch when changed.
    pub fn set_allow_downloads_while_playing(
        &mut self,
        allow: bool,
    ) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.allow_downloads_while_playing == allow {
            return None;
        }
        self.last_synced_settings.allow_downloads_while_playing = allow;
        Some(GlobalSettingsPatch {
            allow_downloads_while_playing: Some(allow),
            ..Default::default()
        })
    }

    /// Returns whether Gamepad Mode UI is enabled in the last synced baseline.
    pub fn gamepad_mode_ui(&self) -> bool {
        self.last_synced_settings.gamepad_mode_ui
    }

    /// Returns whether UI Sound Effects are enabled in the last synced baseline.
    pub fn ui_sound_effects(&self) -> bool {
        self.last_synced_settings.ui_sound_effects
    }

    /// Returns whether Startup Video is enabled in the last synced baseline.
    pub fn startup_video_enabled(&self) -> bool {
        self.last_synced_settings.startup_video_enabled
    }

    /// Returns whether Navigation Guide Bar is enabled in the last synced baseline.
    pub fn show_navigation_guide(&self) -> bool {
        self.last_synced_settings.show_navigation_guide
    }

    /// Returns whether the top-left horizontal Launcher Logo is shown in the last synced baseline.
    pub fn show_brand_logo(&self) -> bool {
        self.last_synced_settings.show_brand_logo
    }

    /// Updates `gamepad_mode_ui` baseline and returns a patch when changed.
    pub fn set_gamepad_mode_ui(&mut self, enabled: bool) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.gamepad_mode_ui == enabled {
            return None;
        }
        self.last_synced_settings.gamepad_mode_ui = enabled;
        Some(GlobalSettingsPatch {
            gamepad_mode_ui: Some(enabled),
            ..Default::default()
        })
    }

    /// Updates `ui_sound_effects` baseline and returns a patch when changed.
    pub fn set_ui_sound_effects(&mut self, enabled: bool) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.ui_sound_effects == enabled {
            return None;
        }
        self.last_synced_settings.ui_sound_effects = enabled;
        Some(GlobalSettingsPatch {
            ui_sound_effects: Some(enabled),
            ..Default::default()
        })
    }

    /// Updates `startup_video_enabled` baseline and returns a patch when changed.
    pub fn set_startup_video_enabled(&mut self, enabled: bool) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.startup_video_enabled == enabled {
            return None;
        }
        self.last_synced_settings.startup_video_enabled = enabled;
        Some(GlobalSettingsPatch {
            startup_video_enabled: Some(enabled),
            ..Default::default()
        })
    }

    /// Updates `show_navigation_guide` baseline and returns a patch when changed.
    pub fn set_show_navigation_guide(&mut self, enabled: bool) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.show_navigation_guide == enabled {
            return None;
        }
        self.last_synced_settings.show_navigation_guide = enabled;
        Some(GlobalSettingsPatch {
            show_navigation_guide: Some(enabled),
            ..Default::default()
        })
    }

    /// Updates `show_brand_logo` baseline and returns a patch when changed.
    pub fn set_show_brand_logo(&mut self, enabled: bool) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.show_brand_logo == enabled {
            return None;
        }
        self.last_synced_settings.show_brand_logo = enabled;
        Some(GlobalSettingsPatch {
            show_brand_logo: Some(enabled),
            ..Default::default()
        })
    }

    /// Returns the configured launcher locale in the last synced baseline.
    pub fn locale(&self) -> &str {
        &self.last_synced_settings.locale
    }

    /// Updates `locale` baseline and returns a patch when changed.
    pub fn set_locale(&mut self, locale: impl Into<String>) -> Option<GlobalSettingsPatch> {
        let locale = locale.into();
        if self.last_synced_settings.locale == locale {
            return None;
        }
        self.last_synced_settings.locale = locale.clone();
        Some(GlobalSettingsPatch {
            locale: Some(locale),
            ..Default::default()
        })
    }

    /// Returns the configured UI display scale in the last synced baseline.
    pub fn ui_scale(&self) -> UiScale {
        self.last_synced_settings.ui_scale
    }

    /// Updates `ui_scale` baseline and returns a patch when changed.
    pub fn set_ui_scale(&mut self, scale: UiScale) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.ui_scale == scale {
            return None;
        }
        self.last_synced_settings.ui_scale = scale;
        Some(GlobalSettingsPatch {
            ui_scale: Some(scale),
            ..Default::default()
        })
    }

    /// Returns the configured UI font size in the last synced baseline.
    pub fn font_size(&self) -> FontSize {
        self.last_synced_settings.font_size
    }

    /// Updates `font_size` baseline and returns a patch when changed.
    pub fn set_font_size(&mut self, size: FontSize) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.font_size == size {
            return None;
        }
        self.last_synced_settings.font_size = size;
        Some(GlobalSettingsPatch {
            font_size: Some(size),
            ..Default::default()
        })
    }

    /// Returns the configured launcher update channel in the last synced baseline.
    pub fn update_channel(&self) -> UpdateChannel {
        self.last_synced_settings.update_channel
    }

    /// Updates `update_channel` baseline and returns a patch when changed.
    pub fn set_update_channel(&mut self, channel: UpdateChannel) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.update_channel == channel {
            return None;
        }
        self.last_synced_settings.update_channel = channel;
        Some(GlobalSettingsPatch {
            update_channel: Some(channel),
            ..Default::default()
        })
    }

    /// Returns whether automatic startup update checks are enabled in the last synced baseline.
    pub fn auto_check_updates(&self) -> bool {
        self.last_synced_settings.auto_check_updates
    }

    /// Updates `auto_check_updates` baseline and returns a patch when changed.
    pub fn set_auto_check_updates(&mut self, enabled: bool) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.auto_check_updates == enabled {
            return None;
        }
        self.last_synced_settings.auto_check_updates = enabled;
        Some(GlobalSettingsPatch {
            auto_check_updates: Some(enabled),
            ..Default::default()
        })
    }

    /// Arms confirmation for deleting an entire prefix (clearing any other inline prompt).
    pub fn request_delete_prefix(&mut self, prefix: PrefixEntryInfo) {
        self.clear_all_delete_prompts();
        self.confirm_delete_prefix = Some(prefix);
    }

    /// Cancels any pending prefix deletion confirmation.
    pub fn cancel_delete_prefix(&mut self) {
        self.confirm_delete_prefix = None;
    }

    /// Consumes and returns the confirmed prefix name for deletion.
    pub fn confirm_delete_prefix_target(&mut self) -> Option<String> {
        self.confirm_delete_prefix.take().map(|p| p.name)
    }

    /// Arms confirmation for deleting per-game AppData inside a shared prefix
    /// (clearing any other inline prompt).
    pub fn request_delete_game_in_prefix(
        &mut self,
        prefix_name: impl Into<String>,
        install_id: impl Into<String>,
    ) {
        self.clear_all_delete_prompts();
        self.confirm_delete_game_in_prefix = Some((prefix_name.into(), install_id.into()));
    }

    /// Cancels any pending per-game prefix data deletion confirmation.
    pub fn cancel_delete_game_in_prefix(&mut self) {
        self.confirm_delete_game_in_prefix = None;
    }

    /// Consumes and returns the confirmed `(prefix_name, install_id)` pair for deletion.
    pub fn confirm_delete_game_in_prefix_target(&mut self) -> Option<(String, String)> {
        self.confirm_delete_game_in_prefix.take()
    }

    /// Returns whether Dolphin HUD deletion confirmation is armed.
    pub fn confirm_delete_hud(&self) -> bool {
        self.confirm_delete_hud
    }

    /// Arms Dolphin HUD deletion confirmation (clearing any other inline prompt).
    pub fn request_delete_hud(&mut self) {
        self.clear_all_delete_prompts();
        self.confirm_delete_hud = true;
    }

    /// Cancels Dolphin HUD deletion confirmation.
    pub fn cancel_delete_hud(&mut self) {
        self.confirm_delete_hud = false;
    }

    /// Consumes and returns whether Dolphin HUD deletion confirmation was armed.
    pub fn consume_delete_hud_confirmation(&mut self) -> bool {
        std::mem::take(&mut self.confirm_delete_hud)
    }

    /// Returns the active two-step XXMI delete prompt, if any.
    pub fn xxmi_delete_prompt(&self) -> Option<XxmiDeletePrompt> {
        self.xxmi_delete_prompt
    }

    /// Opens Step 1 (`ChooseMode`) of the XXMI delete prompt (clearing any other inline prompt).
    pub fn request_xxmi_delete_menu(&mut self) {
        self.clear_all_delete_prompts();
        self.xxmi_delete_prompt = Some(XxmiDeletePrompt::ChooseMode);
    }

    /// Transitions the XXMI delete prompt to Step 2 (`Confirm(mode)`).
    pub fn select_xxmi_delete_mode(&mut self, mode: XxmiDeleteMode) {
        self.clear_all_delete_prompts();
        self.xxmi_delete_prompt = Some(XxmiDeletePrompt::Confirm(mode));
    }

    /// Steps back one level in the XXMI delete prompt (`Confirm(_) -> ChooseMode`, `ChooseMode -> None`).
    pub fn step_back_xxmi_delete_prompt(&mut self) -> bool {
        match self.xxmi_delete_prompt {
            Some(XxmiDeletePrompt::Confirm(_)) => {
                self.xxmi_delete_prompt = Some(XxmiDeletePrompt::ChooseMode);
                true
            }
            Some(XxmiDeletePrompt::ChooseMode) => {
                self.xxmi_delete_prompt = None;
                true
            }
            None => false,
        }
    }

    /// Closes the XXMI delete prompt completely.
    pub fn cancel_xxmi_delete_prompt(&mut self) {
        self.xxmi_delete_prompt = None;
    }

    /// Consumes and returns the confirmed [`XxmiDeleteMode`] when in `Confirm(mode)`.
    pub fn consume_xxmi_delete_confirmation(&mut self) -> Option<XxmiDeleteMode> {
        match self.xxmi_delete_prompt {
            Some(XxmiDeletePrompt::Confirm(mode)) => {
                self.xxmi_delete_prompt = None;
                Some(mode)
            }
            _ => None,
        }
    }

    /// Returns the active two-step per-game XXMI package delete prompt, if any.
    pub fn xxmi_package_delete_prompt(&self) -> Option<(XxmiPackageId, XxmiDeletePrompt)> {
        self.xxmi_package_delete_prompt
    }

    /// Opens Step 1 (`ChooseMode`) of the per-game XXMI delete prompt (clearing any other inline prompt).
    pub fn request_xxmi_package_delete_menu(&mut self, pkg: XxmiPackageId) {
        self.clear_all_delete_prompts();
        self.xxmi_package_delete_prompt = Some((pkg, XxmiDeletePrompt::ChooseMode));
    }

    /// Opens Step 2 (`Confirm(mode)`) directly for a per-game XXMI package (clearing any other inline prompt).
    pub fn request_xxmi_package_delete_confirm(&mut self, pkg: XxmiPackageId, mode: XxmiDeleteMode) {
        self.clear_all_delete_prompts();
        self.xxmi_package_delete_prompt = Some((pkg, XxmiDeletePrompt::Confirm(mode)));
    }

    /// Transitions the active per-game XXMI delete prompt to Step 2 (`Confirm(mode)`).
    pub fn choose_xxmi_package_delete_mode(&mut self, mode: XxmiDeleteMode) {
        if let Some((pkg, _)) = self.xxmi_package_delete_prompt {
            self.xxmi_package_delete_prompt = Some((pkg, XxmiDeletePrompt::Confirm(mode)));
        }
    }

    /// Steps back one level in the per-game XXMI delete prompt (`Confirm(_) -> ChooseMode`, `ChooseMode -> None`).
    pub fn step_back_xxmi_package_delete_prompt(&mut self) -> bool {
        match self.xxmi_package_delete_prompt {
            Some((pkg, XxmiDeletePrompt::Confirm(_))) => {
                self.xxmi_package_delete_prompt = Some((pkg, XxmiDeletePrompt::ChooseMode));
                true
            }
            Some((_, XxmiDeletePrompt::ChooseMode)) => {
                self.xxmi_package_delete_prompt = None;
                true
            }
            None => false,
        }
    }

    /// Closes the active per-game XXMI delete prompt completely.
    pub fn cancel_xxmi_package_delete(&mut self) {
        self.xxmi_package_delete_prompt = None;
    }

    /// Consumes and returns the confirmed `(package, mode)` when in `Confirm(mode)`.
    pub fn take_confirmed_xxmi_package_delete(&mut self) -> Option<(XxmiPackageId, XxmiDeleteMode)> {
        match self.xxmi_package_delete_prompt {
            Some((pkg, XxmiDeletePrompt::Confirm(mode))) => {
                self.xxmi_package_delete_prompt = None;
                Some((pkg, mode))
            }
            _ => None,
        }
    }

    /// Returns the active XXMI reinstall existing-data prompt target package, if any.
    pub fn xxmi_reinstall_prompt(&self) -> Option<XxmiPackageId> {
        self.xxmi_reinstall_prompt
    }

    /// Opens the inline reinstall prompt for `pkg` when existing user data is detected.
    pub fn request_xxmi_reinstall_prompt(&mut self, pkg: XxmiPackageId) {
        self.clear_all_delete_prompts();
        self.xxmi_reinstall_prompt = Some(pkg);
    }

    /// Cancels the active XXMI reinstall prompt.
    pub fn cancel_xxmi_reinstall_prompt(&mut self) {
        self.xxmi_reinstall_prompt = None;
    }

    /// Consumes and returns the active XXMI reinstall prompt target package.
    pub fn consume_xxmi_reinstall_prompt(&mut self) -> Option<XxmiPackageId> {
        self.xxmi_reinstall_prompt.take()
    }

    /// Returns `true` when any inline delete or reinstall confirmation prompt is active.
    pub fn has_any_delete_or_reinstall_prompt(&self) -> bool {
        self.confirm_delete_prefix.is_some()
            || self.confirm_delete_game_in_prefix.is_some()
            || self.confirm_delete_hud
            || self.xxmi_delete_prompt.is_some()
            || self.xxmi_package_delete_prompt.is_some()
            || self.xxmi_reinstall_prompt.is_some()
    }

    /// Clears every active inline delete or reinstall prompt.
    pub fn clear_all_delete_prompts(&mut self) {
        self.confirm_delete_prefix = None;
        self.confirm_delete_game_in_prefix = None;
        self.confirm_delete_hud = false;
        self.xxmi_delete_prompt = None;
        self.xxmi_package_delete_prompt = None;
        self.xxmi_reinstall_prompt = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_input_validation_and_patch_helpers() {
        assert_eq!(validate_download_workers("1"), Ok(1));
        assert_eq!(validate_download_workers("6"), Ok(6));
        assert_eq!(validate_download_workers("8"), Ok(8));
        assert!(validate_download_workers("0").is_err());
        assert!(validate_download_workers("9").is_err());
        assert!(validate_download_workers("many").is_err());

        assert_eq!(validate_speed_limit_kbps("0"), Ok(0));
        assert_eq!(validate_speed_limit_kbps("5000"), Ok(5000));
        assert_eq!(validate_speed_limit_kbps(""), Ok(0));
        assert!(validate_speed_limit_kbps("-5").is_err());
        assert!(validate_speed_limit_kbps("fast").is_err());
    }

    #[test]
    fn settings_page_change_detection_syncs_arrival_and_preserves_unchanged_fields() {
        let default_settings = GlobalSettings::default();
        let arrived_settings = GlobalSettings {
            locale: "en_US".into(),
            after_launch: AfterLaunchAction::ExitLauncher,
            max_download_speed_kbps: 25_000,
            default_install_dir: "/games/dolphin".into(),
            default_prefix_dir: "/prefixes/dolphin".into(),
            ..GlobalSettings::default()
        };

        let diff = compute_settings_sync_diff(&default_settings, &arrived_settings);
        assert_eq!(
            diff,
            SettingsSyncDiff {
                locale: None,
                ui_scale: None,
                font_size: None,
                after_launch: Some(AfterLaunchAction::ExitLauncher),
                download_workers: None,
                max_download_speed_kbps: Some(25_000),
                default_install_dir: Some("/games/dolphin".into()),
                default_prefix_dir: Some("/prefixes/dolphin".into()),
                allow_downloads_while_playing: None,
                gamepad_mode_ui: None,
                ui_sound_effects: None,
                startup_video_enabled: None,
                show_navigation_guide: None,
                show_brand_logo: None,
                update_channel: None,
                auto_check_updates: None,
            }
        );

        let no_change = compute_settings_sync_diff(&arrived_settings, &arrived_settings);
        assert_eq!(no_change, SettingsSyncDiff::default());
    }

    #[test]
    fn launcher_settings_state_after_launch_and_sync_transitions() {
        let initial = GlobalSettings::default();
        let mut state = LauncherSettingsState::new(initial);
        assert_eq!(state.after_launch(), AfterLaunchAction::SystemTray);
        assert_eq!(state.set_after_launch(AfterLaunchAction::SystemTray), None);

        let patch = state
            .set_after_launch(AfterLaunchAction::KeepOpen)
            .expect("should emit patch");
        assert_eq!(patch.after_launch, Some(AfterLaunchAction::KeepOpen));
        assert_eq!(state.after_launch(), AfterLaunchAction::KeepOpen);
        assert_eq!(
            state.last_synced_settings().after_launch,
            AfterLaunchAction::KeepOpen
        );

        let mut next = state.last_synced_settings().clone();
        assert_eq!(state.sync_from_session(&next), None);

        next.after_launch = AfterLaunchAction::ExitLauncher;
        next.download_workers = 4;
        let diff = state.sync_from_session(&next).expect("should detect diff");
        assert_eq!(diff.after_launch, Some(AfterLaunchAction::ExitLauncher));
        assert_eq!(diff.download_workers, Some(4));
        assert_eq!(state.after_launch(), AfterLaunchAction::ExitLauncher);
        assert_eq!(state.last_synced_settings().download_workers, 4);
    }

    #[test]
    fn launcher_settings_state_downloads_toggles_and_paths() {
        let mut state = LauncherSettingsState::default();

        let err_workers = state
            .prepare_save_download_settings("0", "0")
            .unwrap_err();
        assert_eq!(state.downloads_error(), Some(err_workers.as_str()));

        let err_speed = state
            .prepare_save_download_settings("6", "bad")
            .unwrap_err();
        assert_eq!(state.downloads_error(), Some(err_speed.as_str()));

        let ok_patch = state
            .prepare_save_download_settings(" 8 ", " 12000 ")
            .expect("valid download settings");
        assert_eq!(state.downloads_error(), None);
        assert_eq!(
            ok_patch,
            GlobalSettingsPatch {
                download_workers: Some(8),
                max_download_speed_kbps: Some(12_000),
                ..Default::default()
            }
        );

        let paths_patch =
            LauncherSettingsState::build_file_paths_patch("  /games  ", "  /prefixes  ");
        assert_eq!(
            paths_patch,
            GlobalSettingsPatch {
                default_install_dir: Some("/games".into()),
                default_prefix_dir: Some("/prefixes".into()),
                ..Default::default()
            }
        );

        assert_eq!(state.set_allow_downloads_while_playing(false), None);
        assert_eq!(
            state.set_allow_downloads_while_playing(true),
            Some(GlobalSettingsPatch {
                allow_downloads_while_playing: Some(true),
                ..Default::default()
            })
        );
    }

    #[test]
    fn launcher_settings_state_prefix_delete_confirmations_are_mutually_exclusive() {
        let mut state = LauncherSettingsState::default();
        let pfx = PrefixEntryInfo {
            name: "SHARED".into(),
            path: "/prefixes/SHARED".into(),
            size_bytes: 1024,
            is_shared: true,
            is_legacy: true,
            used_by_install_ids: vec!["wuwa".into(), "hsr".into()],
            per_game_sizes: std::collections::HashMap::new(),
        };

        state.request_delete_game_in_prefix("SHARED", "wuwa");
        assert_eq!(
            state.confirm_delete_game_in_prefix(),
            Some(&("SHARED".to_string(), "wuwa".to_string()))
        );
        assert_eq!(state.confirm_delete_prefix(), None);

        // Requesting prefix deletion clears per-game confirmation.
        state.request_delete_prefix(pfx.clone());
        assert_eq!(state.confirm_delete_game_in_prefix(), None);
        assert_eq!(state.confirm_delete_prefix(), Some(&pfx));
        assert!(delete_prefix_warning_message(&pfx).contains("Shared Prefix"));

        state.cancel_delete_prefix();
        assert_eq!(state.confirm_delete_prefix(), None);
        assert_eq!(state.confirm_delete_prefix_target(), None);

        state.request_delete_prefix(pfx);
        assert_eq!(
            state.confirm_delete_prefix_target().as_deref(),
            Some("SHARED")
        );
        assert_eq!(state.confirm_delete_prefix(), None);

        state.request_delete_game_in_prefix("SHARED", "hsr");
        assert!(delete_game_in_prefix_warning_message("SHARED", "hsr").contains("hsr"));
        assert_eq!(
            state.confirm_delete_game_in_prefix_target(),
            Some(("SHARED".to_string(), "hsr".to_string()))
        );
        assert_eq!(state.confirm_delete_game_in_prefix(), None);

        assert_eq!(after_launch_options().len(), 3);
    }

    #[test]
    fn test_launcher_settings_gamepad_and_sfx_patches_and_diff() {
        let mut state = LauncherSettingsState::default();
        assert!(!state.gamepad_mode_ui());
        assert!(state.ui_sound_effects());
        assert!(state.startup_video_enabled());

        assert_eq!(state.set_gamepad_mode_ui(false), None);
        assert_eq!(
            state.set_gamepad_mode_ui(true),
            Some(GlobalSettingsPatch {
                gamepad_mode_ui: Some(true),
                ..Default::default()
            })
        );
        assert!(state.gamepad_mode_ui());

        assert_eq!(state.set_ui_sound_effects(true), None);
        assert_eq!(
            state.set_ui_sound_effects(false),
            Some(GlobalSettingsPatch {
                ui_sound_effects: Some(false),
                ..Default::default()
            })
        );
        assert!(!state.ui_sound_effects());

        assert_eq!(state.set_startup_video_enabled(true), None);
        assert_eq!(
            state.set_startup_video_enabled(false),
            Some(GlobalSettingsPatch {
                startup_video_enabled: Some(false),
                ..Default::default()
            })
        );
        assert!(!state.startup_video_enabled());

        let old = GlobalSettings::default();
        let new = GlobalSettings {
            gamepad_mode_ui: true,
            ui_sound_effects: false,
            startup_video_enabled: false,
            ..GlobalSettings::default()
        };
        let diff = compute_settings_sync_diff(&old, &new);
        assert_eq!(diff.gamepad_mode_ui, Some(true));
        assert_eq!(diff.ui_sound_effects, Some(false));
        assert_eq!(diff.startup_video_enabled, Some(false));
    }

    #[test]
    fn step_download_workers_clamps_between_1_and_8() {
        assert_eq!(step_download_workers(1, -1), 1);
        assert_eq!(step_download_workers(6, 1), 7);
        assert_eq!(step_download_workers(8, 1), 8);
        assert_eq!(step_download_workers(0, 1), 2);
    }

    #[test]
    fn step_and_format_speed_limit_handles_presets_and_custom_values() {
        assert_eq!(format_speed_limit_label(0), "Unlimited");
        assert_eq!(format_speed_limit_label(5_120), "5 MB/s");
        assert_eq!(format_speed_limit_label(102_400), "100 MB/s");
        assert_eq!(format_speed_limit_label(3_000), "3000 KB/s");

        assert_eq!(step_speed_limit_kbps(0, -1), 0);
        assert_eq!(step_speed_limit_kbps(0, 1), 5_120);
        assert_eq!(step_speed_limit_kbps(51_200, 1), 102_400);
        assert_eq!(step_speed_limit_kbps(102_400, 1), 102_400);
        // Custom Classic Mode value steps cleanly into neighboring presets
        assert_eq!(step_speed_limit_kbps(3_000, 1), 5_120);
        assert_eq!(step_speed_limit_kbps(3_000, -1), 0);
        assert_eq!(step_speed_limit_kbps(200_000, -1), 102_400);
        assert_eq!(step_speed_limit_kbps(200_000, 1), 102_400);
    }

    #[test]
    fn test_launcher_settings_update_channel_and_auto_check_patches() {
        let mut state = LauncherSettingsState::default();
        assert_eq!(state.update_channel(), dolphin_domain::UpdateChannel::Beta);
        assert!(state.auto_check_updates());

        assert_eq!(
            state.set_update_channel(dolphin_domain::UpdateChannel::Beta),
            None
        );
        assert_eq!(
            state.set_update_channel(dolphin_domain::UpdateChannel::Stable),
            Some(GlobalSettingsPatch {
                update_channel: Some(dolphin_domain::UpdateChannel::Stable),
                ..Default::default()
            })
        );
        assert_eq!(state.update_channel(), dolphin_domain::UpdateChannel::Stable);

        assert_eq!(state.set_auto_check_updates(true), None);
        assert_eq!(
            state.set_auto_check_updates(false),
            Some(GlobalSettingsPatch {
                auto_check_updates: Some(false),
                ..Default::default()
            })
        );
        assert!(!state.auto_check_updates());

        let old = GlobalSettings::default();
        let new = GlobalSettings {
            update_channel: dolphin_domain::UpdateChannel::Stable,
            auto_check_updates: false,
            ..GlobalSettings::default()
        };
        let diff = compute_settings_sync_diff(&old, &new);
        assert_eq!(
            diff.update_channel,
            Some(dolphin_domain::UpdateChannel::Stable)
        );
        assert_eq!(diff.auto_check_updates, Some(false));
    }

    #[test]
    fn hud_and_xxmi_prompt_state_transitions_and_mutual_exclusion() {
        let mut state = LauncherSettingsState::default();
        assert!(!state.has_any_delete_or_reinstall_prompt());

        state.request_delete_hud();
        assert!(state.confirm_delete_hud());
        assert!(state.has_any_delete_or_reinstall_prompt());

        state.request_xxmi_delete_menu();
        assert!(!state.confirm_delete_hud());
        assert_eq!(state.xxmi_delete_prompt(), Some(XxmiDeletePrompt::ChooseMode));

        state.select_xxmi_delete_mode(XxmiDeleteMode::RuntimeOnly);
        assert_eq!(
            state.xxmi_delete_prompt(),
            Some(XxmiDeletePrompt::Confirm(XxmiDeleteMode::RuntimeOnly))
        );

        assert!(state.step_back_xxmi_delete_prompt());
        assert_eq!(state.xxmi_delete_prompt(), Some(XxmiDeletePrompt::ChooseMode));
        assert!(state.step_back_xxmi_delete_prompt());
        assert_eq!(state.xxmi_delete_prompt(), None);
        assert!(!state.step_back_xxmi_delete_prompt());

        state.request_xxmi_reinstall_prompt(XxmiPackageId::Gimi);
        assert_eq!(state.xxmi_reinstall_prompt(), Some(XxmiPackageId::Gimi));
        assert!(state.has_any_delete_or_reinstall_prompt());

        state.request_delete_game_in_prefix("SHARED", "genshin");
        assert_eq!(state.xxmi_reinstall_prompt(), None);
        assert!(state.confirm_delete_game_in_prefix().is_some());

        state.clear_all_delete_prompts();
        assert!(!state.has_any_delete_or_reinstall_prompt());
    }

    #[test]
    fn hud_and_xxmi_warning_messages_match_expected_semantics() {
        let hud_msg = delete_dolphin_hud_warning_message();
        assert!(hud_msg.contains("Dolphin HUD"));
        assert!(hud_msg.contains("Vulkan"));

        let runtime_msg = delete_xxmi_warning_message(XxmiDeleteMode::RuntimeOnly, &["GIMI"]);
        assert!(runtime_msg.contains("Core Libs"));
        assert!(runtime_msg.contains("NRMM"));
        assert!(runtime_msg.contains("Mods/"));
        assert!(runtime_msg.contains("ShaderFixes/"));
        assert!(runtime_msg.contains("d3dx_user.ini"));

        let clean_msg =
            delete_xxmi_warning_message(XxmiDeleteMode::CleanRemove, &["GIMI", "WWMI"]);
        assert!(clean_msg.contains("permanently"));
        assert!(clean_msg.contains("Mods/"));
        assert!(clean_msg.contains("GIMI, WWMI"));

        let reinstall_msg = xxmi_existing_data_reinstall_message(XxmiPackageId::Gimi);
        assert!(reinstall_msg.contains("GIMI"));
        assert!(reinstall_msg.contains("Mods/"));
        assert!(reinstall_msg.contains("ShaderFixes/"));
        assert!(reinstall_msg.contains("d3dx_user.ini"));
    }

    #[test]
    fn xxmi_package_delete_prompt_flow_and_mutual_exclusion() {
        let mut state = LauncherSettingsState::default();
        assert_eq!(state.xxmi_package_delete_prompt(), None);

        state.request_xxmi_package_delete_menu(XxmiPackageId::Gimi);
        assert_eq!(
            state.xxmi_package_delete_prompt(),
            Some((XxmiPackageId::Gimi, XxmiDeletePrompt::ChooseMode))
        );
        assert!(state.has_any_delete_or_reinstall_prompt());

        state.choose_xxmi_package_delete_mode(XxmiDeleteMode::CleanRemove);
        assert_eq!(
            state.xxmi_package_delete_prompt(),
            Some((
                XxmiPackageId::Gimi,
                XxmiDeletePrompt::Confirm(XxmiDeleteMode::CleanRemove)
            ))
        );

        let taken = state.take_confirmed_xxmi_package_delete();
        assert_eq!(
            taken,
            Some((XxmiPackageId::Gimi, XxmiDeleteMode::CleanRemove))
        );
        assert_eq!(state.xxmi_package_delete_prompt(), None);

        // Mutual exclusion across all other prompts
        state.request_xxmi_package_delete_menu(XxmiPackageId::Srmi);
        state.request_xxmi_delete_menu();
        assert_eq!(state.xxmi_package_delete_prompt(), None);
        assert_eq!(state.xxmi_delete_prompt(), Some(XxmiDeletePrompt::ChooseMode));

        state.request_xxmi_package_delete_menu(XxmiPackageId::Srmi);
        assert_eq!(state.xxmi_delete_prompt(), None);
        state.request_xxmi_reinstall_prompt(XxmiPackageId::Wwmi);
        assert_eq!(state.xxmi_package_delete_prompt(), None);

        state.request_xxmi_package_delete_menu(XxmiPackageId::Srmi);
        state.request_delete_hud();
        assert_eq!(state.xxmi_package_delete_prompt(), None);

        let pfx = PrefixEntryInfo {
            name: "SHARED".into(),
            path: "/prefixes/SHARED".into(),
            size_bytes: 0,
            is_shared: true,
            is_legacy: true,
            used_by_install_ids: vec![],
            per_game_sizes: std::collections::HashMap::new(),
        };
        state.request_xxmi_package_delete_menu(XxmiPackageId::Srmi);
        state.request_delete_prefix(pfx);
        assert_eq!(state.xxmi_package_delete_prompt(), None);

        state.request_xxmi_package_delete_menu(XxmiPackageId::Srmi);
        state.request_delete_game_in_prefix("SHARED", "hsr");
        assert_eq!(state.xxmi_package_delete_prompt(), None);

        let warn_runtime =
            delete_xxmi_package_warning_message(XxmiPackageId::Gimi, XxmiDeleteMode::RuntimeOnly);
        assert!(warn_runtime.contains("GIMI"));
        assert!(warn_runtime.contains("Mods/"));
        let warn_clean =
            delete_xxmi_package_warning_message(XxmiPackageId::Gimi, XxmiDeleteMode::CleanRemove);
        assert!(warn_clean.contains("GIMI"));
        assert!(warn_clean.contains("Mods/"));
    }

    #[test]
    fn settings_state_tracks_locale_ui_scale_and_font_size_diffs() {
        let mut state = LauncherSettingsState::default();
        assert_eq!(state.locale(), "en_US");
        assert_eq!(state.ui_scale(), dolphin_domain::UiScale::DEFAULT);
        assert_eq!(state.font_size(), dolphin_domain::FontSize::DEFAULT);

        assert_eq!(state.set_locale("en_US"), None);
        assert_eq!(
            state.set_locale("id_ID"),
            Some(GlobalSettingsPatch {
                locale: Some("id_ID".into()),
                ..Default::default()
            })
        );
        assert_eq!(state.locale(), "id_ID");

        assert_eq!(state.set_ui_scale(dolphin_domain::UiScale::DEFAULT), None);
        let scale_85 = dolphin_domain::UiScale::from_percent(85);
        assert_eq!(
            state.set_ui_scale(scale_85),
            Some(GlobalSettingsPatch {
                ui_scale: Some(scale_85),
                ..Default::default()
            })
        );
        assert_eq!(state.ui_scale(), scale_85);

        assert_eq!(state.set_font_size(dolphin_domain::FontSize::DEFAULT), None);
        let font_115 = dolphin_domain::FontSize::from_percent(115);
        assert_eq!(
            state.set_font_size(font_115),
            Some(GlobalSettingsPatch {
                font_size: Some(font_115),
                ..Default::default()
            })
        );
        assert_eq!(state.font_size(), font_115);

        let scale_175 = dolphin_domain::UiScale::from_percent(175);
        let font_140 = dolphin_domain::FontSize::from_percent(140);
        let next = GlobalSettings {
            locale: "ja_JP".into(),
            ui_scale: scale_175,
            font_size: font_140,
            ..state.last_synced_settings().clone()
        };
        let diff = state
            .sync_from_session(&next)
            .expect("should detect locale, ui_scale, and font_size diff");
        assert_eq!(diff.locale.as_deref(), Some("ja_JP"));
        assert_eq!(diff.ui_scale, Some(scale_175));
        assert_eq!(diff.font_size, Some(font_140));
        assert_eq!(state.locale(), "ja_JP");
        assert_eq!(state.ui_scale(), scale_175);
        assert_eq!(state.font_size(), font_140);
    }
}
