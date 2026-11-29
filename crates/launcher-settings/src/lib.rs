//! Pure validation, reactive diff helpers, and headless controller state
//! for global launcher settings.

use dolphin_domain::{
    AfterLaunchAction, GlobalSettings, GlobalSettingsPatch, PrefixEntryInfo, UpdateChannel,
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
    pub after_launch: Option<AfterLaunchAction>,
    pub download_workers: Option<u8>,
    pub max_download_speed_kbps: Option<u64>,
    pub default_install_dir: Option<String>,
    pub default_prefix_dir: Option<String>,
    pub allow_downloads_while_playing: Option<bool>,
    pub gamepad_mode_ui: Option<bool>,
    pub ui_sound_effects: Option<bool>,
    pub startup_video_enabled: Option<bool>,
    pub update_channel: Option<UpdateChannel>,
    pub auto_check_updates: Option<bool>,
}

impl SettingsSyncDiff {
    /// Returns `true` if any field displayed in the settings panel changed.
    fn has_panel_changes(&self) -> bool {
        self.after_launch.is_some()
            || self.download_workers.is_some()
            || self.max_download_speed_kbps.is_some()
            || self.default_install_dir.is_some()
            || self.default_prefix_dir.is_some()
            || self.allow_downloads_while_playing.is_some()
            || self.gamepad_mode_ui.is_some()
            || self.ui_sound_effects.is_some()
            || self.startup_video_enabled.is_some()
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
            "Prefix '{}' is a Shared Prefix. Deleting it will remove Wine/AppData for all games using it (a new prefix will be created when a game is launched again).",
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

/// Headless controller state for the launcher global settings panel.
#[derive(Debug, Clone, PartialEq)]
pub struct LauncherSettingsState {
    after_launch: AfterLaunchAction,
    downloads_error: Option<String>,
    confirm_delete_prefix: Option<PrefixEntryInfo>,
    confirm_delete_game_in_prefix: Option<(String, String)>,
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

    /// Arms confirmation for deleting an entire prefix (clearing any pending game-data confirmation).
    pub fn request_delete_prefix(&mut self, prefix: PrefixEntryInfo) {
        self.confirm_delete_game_in_prefix = None;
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
    /// (clearing any pending whole-prefix confirmation).
    pub fn request_delete_game_in_prefix(
        &mut self,
        prefix_name: impl Into<String>,
        install_id: impl Into<String>,
    ) {
        self.confirm_delete_prefix = None;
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
                after_launch: Some(AfterLaunchAction::ExitLauncher),
                download_workers: None,
                max_download_speed_kbps: Some(25_000),
                default_install_dir: Some("/games/dolphin".into()),
                default_prefix_dir: Some("/prefixes/dolphin".into()),
                allow_downloads_while_playing: None,
                gamepad_mode_ui: None,
                ui_sound_effects: None,
                startup_video_enabled: None,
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
            used_by_install_ids: vec!["wuwa".into(), "hsr".into()],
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
        assert_eq!(state.update_channel(), dolphin_domain::UpdateChannel::Stable);
        assert!(state.auto_check_updates());

        assert_eq!(
            state.set_update_channel(dolphin_domain::UpdateChannel::Stable),
            None
        );
        assert_eq!(
            state.set_update_channel(dolphin_domain::UpdateChannel::Rolling),
            Some(GlobalSettingsPatch {
                update_channel: Some(dolphin_domain::UpdateChannel::Rolling),
                ..Default::default()
            })
        );
        assert_eq!(state.update_channel(), dolphin_domain::UpdateChannel::Rolling);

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
            update_channel: dolphin_domain::UpdateChannel::Rolling,
            auto_check_updates: false,
            ..GlobalSettings::default()
        };
        let diff = compute_settings_sync_diff(&old, &new);
        assert_eq!(
            diff.update_channel,
            Some(dolphin_domain::UpdateChannel::Rolling)
        );
        assert_eq!(diff.auto_check_updates, Some(false));
    }
}
