//! Pure validation, reactive diff helpers, and headless controller state
//! for global launcher settings.

use hyperx_app_state::{extract_runner_options, sync_runner_selection_index};
use hyperx_domain::{
    AfterLaunchAction, GlobalSettings, GlobalSettingsPatch, PrefixEntryInfo, RunnerGroup,
};

/// Validates concurrent download limit string (`1..=10`).
pub fn validate_concurrent_downloads(val: &str) -> Result<u32, &'static str> {
    match val.trim().parse::<u32>() {
        Ok(n) if (1..=10).contains(&n) => Ok(n),
        _ => Err("Concurrent downloads must be between 1 and 10"),
    }
}

/// Validates download workers count string (`1..=8`).
pub fn validate_download_workers(val: &str) -> Result<u32, &'static str> {
    match val.trim().parse::<u32>() {
        Ok(n) if (1..=8).contains(&n) => Ok(n),
        _ => Err("Download workers must be between 1 and 8"),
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
    pub max_concurrent_downloads: Option<u32>,
    pub download_workers: Option<u32>,
    pub max_download_speed_kbps: Option<u64>,
    pub default_install_dir: Option<String>,
    pub default_prefix_dir: Option<String>,
    pub default_runner: Option<String>,
    pub use_shared_prefix: Option<bool>,
    pub allow_downloads_while_playing: Option<bool>,
}

impl SettingsSyncDiff {
    /// Returns `true` if any field displayed in the settings panel changed.
    fn has_panel_changes(&self) -> bool {
        self.after_launch.is_some()
            || self.max_concurrent_downloads.is_some()
            || self.download_workers.is_some()
            || self.max_download_speed_kbps.is_some()
            || self.default_install_dir.is_some()
            || self.default_prefix_dir.is_some()
            || self.use_shared_prefix.is_some()
            || self.allow_downloads_while_playing.is_some()
    }
}

/// Returns a field-level diff from `prev` to `next` so unchanged inputs are not overwritten.
pub fn compute_settings_sync_diff(
    prev: &GlobalSettings,
    next: &GlobalSettings,
) -> SettingsSyncDiff {
    SettingsSyncDiff {
        after_launch: (prev.after_launch != next.after_launch).then_some(next.after_launch),
        max_concurrent_downloads: (prev.max_concurrent_downloads != next.max_concurrent_downloads)
            .then_some(next.max_concurrent_downloads),
        download_workers: (prev.download_workers != next.download_workers)
            .then_some(next.download_workers),
        max_download_speed_kbps: (prev.max_download_speed_kbps != next.max_download_speed_kbps)
            .then_some(next.max_download_speed_kbps),
        default_install_dir: (prev.default_install_dir != next.default_install_dir)
            .then(|| next.default_install_dir.clone()),
        default_prefix_dir: (prev.default_prefix_dir != next.default_prefix_dir)
            .then(|| next.default_prefix_dir.clone()),
        default_runner: (prev.default_runner != next.default_runner)
            .then(|| next.default_runner.clone()),
        use_shared_prefix: (prev.use_shared_prefix != next.use_shared_prefix)
            .then_some(next.use_shared_prefix),
        allow_downloads_while_playing: (prev.allow_downloads_while_playing
            != next.allow_downloads_while_playing)
            .then_some(next.allow_downloads_while_playing),
    }
}

/// Dropdown update payload produced when available compatibility runners change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerSyncUpdate {
    pub names: Vec<String>,
    pub options: Vec<String>,
    pub selected_index: Option<usize>,
}

/// Builds selectable runner options from `groups` containing only installed runners.
/// Returns an empty `Vec` when no runner is installed yet.
pub fn settings_runner_options(groups: &[RunnerGroup]) -> Vec<String> {
    extract_runner_options(groups)
}

/// Computes runner dropdown updates only when the installed runner list actually changed.
pub fn compute_runner_sync(
    prev_names: &[String],
    groups: &[RunnerGroup],
    default_runner: &str,
) -> Option<RunnerSyncUpdate> {
    let options = settings_runner_options(groups);
    if options == prev_names {
        return None;
    }
    let selected_index = sync_runner_selection_index(&options, default_runner);
    Some(RunnerSyncUpdate {
        names: options.clone(),
        options,
        selected_index,
    })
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
            "Prefix '{}' adalah Shared Prefix. Menghapusnya akan menghapus data Wine/AppData seluruh game yang memakainya (prefix baru akan dibuat saat game dijalankan lagi).",
            target.name
        )
    } else {
        format!(
            "Hapus prefix '{}'? Data Wine/AppData di dalam prefix ini akan dihapus permanen.",
            target.name
        )
    }
}

/// Formats the confirmation warning message when deleting per-game AppData inside a shared prefix.
pub fn delete_game_in_prefix_warning_message(prefix_name: &str, install_id: &str) -> String {
    format!(
        "Hapus data AppData/log game '{install_id}' di dalam prefix '{prefix_name}'? Game lain di shared prefix tidak akan tersentuh."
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
        concurrent_raw: &str,
        workers_raw: &str,
        speed_raw: &str,
    ) -> Result<GlobalSettingsPatch, String> {
        let concurrent = match validate_concurrent_downloads(concurrent_raw) {
            Ok(v) => v,
            Err(err) => {
                self.downloads_error = Some(err.to_string());
                return Err(err.to_string());
            }
        };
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
            max_concurrent_downloads: Some(concurrent),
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

    /// Updates `use_shared_prefix` baseline and returns a patch when changed.
    pub fn set_use_shared_prefix(
        &mut self,
        use_shared_prefix: bool,
    ) -> Option<GlobalSettingsPatch> {
        if self.last_synced_settings.use_shared_prefix == use_shared_prefix {
            return None;
        }
        self.last_synced_settings.use_shared_prefix = use_shared_prefix;
        Some(GlobalSettingsPatch {
            use_shared_prefix: Some(use_shared_prefix),
            ..Default::default()
        })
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
    use hyperx_app_state::collect_runner_names;
    use hyperx_domain::RunnerVersion;

    use super::*;

    #[test]
    fn settings_input_validation_and_patch_helpers() {
        assert_eq!(validate_concurrent_downloads("3"), Ok(3));
        assert_eq!(validate_concurrent_downloads("1"), Ok(1));
        assert_eq!(validate_concurrent_downloads("10"), Ok(10));
        assert!(validate_concurrent_downloads("0").is_err());
        assert!(validate_concurrent_downloads("11").is_err());
        assert!(validate_concurrent_downloads("abc").is_err());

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
            max_concurrent_downloads: 5,
            max_download_speed_kbps: 25_000,
            default_install_dir: "/games/hyperx".into(),
            default_prefix_dir: "/prefixes/hyperx".into(),
            default_runner: "Proton-GE-9-20".into(),
            use_shared_prefix: true,
            runners_dir: String::new(),
            ..GlobalSettings::default()
        };

        let diff = compute_settings_sync_diff(&default_settings, &arrived_settings);
        assert_eq!(
            diff,
            SettingsSyncDiff {
                after_launch: Some(AfterLaunchAction::ExitLauncher),
                max_concurrent_downloads: Some(5),
                download_workers: None,
                max_download_speed_kbps: Some(25_000),
                default_install_dir: Some("/games/hyperx".into()),
                default_prefix_dir: Some("/prefixes/hyperx".into()),
                default_runner: Some("Proton-GE-9-20".into()),
                use_shared_prefix: Some(true),
                allow_downloads_while_playing: None,
            }
        );

        let no_change = compute_settings_sync_diff(&arrived_settings, &arrived_settings);
        assert_eq!(no_change, SettingsSyncDiff::default());

        let mut runner_only = arrived_settings.clone();
        runner_only.default_runner = "Wine-GE-8-26".into();
        let partial_diff = compute_settings_sync_diff(&arrived_settings, &runner_only);
        assert_eq!(
            partial_diff,
            SettingsSyncDiff {
                default_runner: Some("Wine-GE-8-26".into()),
                ..SettingsSyncDiff::default()
            }
        );

        let empty_opts = settings_runner_options(&[]);
        assert!(empty_opts.is_empty());

        let groups = vec![
            RunnerGroup {
                name: "Proton".into(),
                description: "Proton builds".into(),
                versions: vec![
                    RunnerVersion {
                        version: "Proton-Experimental".into(),
                        installed: true,
                        downloading: false,
                        progress: 1.0,
                    },
                    RunnerVersion {
                        version: "Proton-GE-9-20".into(),
                        installed: true,
                        downloading: false,
                        progress: 1.0,
                    },
                ],
            },
            RunnerGroup {
                name: "Wine".into(),
                description: "Wine builds".into(),
                versions: vec![RunnerVersion {
                    version: "Wine-GE-8-26".into(),
                    installed: true,
                    downloading: false,
                    progress: 1.0,
                }],
            },
        ];

        let names = collect_runner_names(&groups);
        assert_eq!(
            names,
            vec![
                "Proton-Experimental".to_string(),
                "Proton-GE-9-20".to_string(),
                "Wine-GE-8-26".to_string(),
            ]
        );

        let runner_update = compute_runner_sync(&[], &groups, "Proton-GE-9-20");
        assert_eq!(
            runner_update,
            Some(RunnerSyncUpdate {
                names: names.clone(),
                options: names.clone(),
                selected_index: Some(1),
            })
        );

        assert_eq!(compute_runner_sync(&names, &groups, "Proton-GE-9-20"), None);
    }

    #[test]
    fn extract_runner_options_and_selection_clamp_test() {
        let empty_runners: Vec<RunnerGroup> = vec![];
        assert!(settings_runner_options(&empty_runners).is_empty());

        let populated = vec![RunnerGroup {
            name: "Proton".into(),
            description: "Valve Proton".into(),
            versions: vec![
                RunnerVersion {
                    version: "GE-Proton-9-20".into(),
                    installed: true,
                    downloading: false,
                    progress: 1.0,
                },
                RunnerVersion {
                    version: "UMU-Proton-10.0-4".into(),
                    installed: false,
                    downloading: false,
                    progress: 0.0,
                },
            ],
        }];
        let extracted = settings_runner_options(&populated);
        assert_eq!(extracted, vec!["GE-Proton-9-20".to_string()]);
    }

    #[test]
    fn runner_selection_index_sync_test() {
        let options = vec![
            "Proton-GE-9-20".to_string(),
            "Proton-Experimental".to_string(),
            "Wine-GE-8-26".to_string(),
            "System Wine".to_string(),
        ];

        assert_eq!(sync_runner_selection_index(&options, "Wine-GE-8-26"), Some(2));
        assert_eq!(sync_runner_selection_index(&options, "Proton-GE-9-20"), Some(0));
        assert_eq!(sync_runner_selection_index(&options, "System Wine"), Some(3));
        assert_eq!(
            sync_runner_selection_index(&options, "  Proton-Experimental  "),
            Some(1)
        );
        assert_eq!(
            sync_runner_selection_index(&options, "Proton-Custom-99"),
            Some(0)
        );
        assert_eq!(sync_runner_selection_index(&options, ""), Some(0));
        assert_eq!(sync_runner_selection_index(&options, "   "), Some(0));
        assert_eq!(sync_runner_selection_index(&[], "Wine-GE-8-26"), None);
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

        let err_concurrent = state
            .prepare_save_download_settings("99", "6", "0")
            .unwrap_err();
        assert_eq!(state.downloads_error(), Some(err_concurrent.as_str()));

        let err_workers = state
            .prepare_save_download_settings("3", "0", "0")
            .unwrap_err();
        assert_eq!(state.downloads_error(), Some(err_workers.as_str()));

        let err_speed = state
            .prepare_save_download_settings("3", "6", "bad")
            .unwrap_err();
        assert_eq!(state.downloads_error(), Some(err_speed.as_str()));

        let ok_patch = state
            .prepare_save_download_settings(" 4 ", " 8 ", " 12000 ")
            .expect("valid download settings");
        assert_eq!(state.downloads_error(), None);
        assert_eq!(
            ok_patch,
            GlobalSettingsPatch {
                max_concurrent_downloads: Some(4),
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

        assert_eq!(state.set_use_shared_prefix(false), None);
        assert_eq!(
            state.set_use_shared_prefix(true),
            Some(GlobalSettingsPatch {
                use_shared_prefix: Some(true),
                ..Default::default()
            })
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
}
