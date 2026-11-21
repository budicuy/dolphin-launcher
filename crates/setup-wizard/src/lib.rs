//! Pure headless first-run setup wizard logic, Proton option selection,
//! profile updates, and global settings patch validation.

use hyperx_domain::{GlobalSettingsPatch, RunnerGroup};
use hyperx_user_profile::{ProfileAvatar, UserProfile, UserProfileStore};

/// Input payload collected from the first-run setup form prior to validation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetupSubmitInput {
    pub display_name: String,
    pub install_proton_checked: bool,
    pub selected_proton: Option<String>,
    pub runner_groups: Vec<RunnerGroup>,
    pub default_install_dir: String,
    pub default_prefix_dir: String,
    pub use_shared_prefix: bool,
}

/// Validated setup output containing the normalized display name, settings patch,
/// and an optional Proton version that still needs to be downloaded/installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupValidationResult {
    pub display_name: String,
    pub global_settings_patch: GlobalSettingsPatch,
    pub proton_to_install: Option<String>,
}

impl SetupValidationResult {
    /// Applies the validated display name to `profile` and persists it via `store`.
    pub fn persist_profile_name(
        &self,
        store: &UserProfileStore,
        profile: &mut UserProfile,
    ) -> Result<(), String> {
        profile.display_name = self.display_name.clone();
        store.save(profile)
    }
}

/// Collects all catalog runner version strings for first-run setup selection.
pub fn collect_setup_proton_options(groups: &[RunnerGroup]) -> Vec<String> {
    groups
        .iter()
        .flat_map(|g| g.versions.iter().map(|v| v.version.clone()))
        .collect()
}

/// Picks the default Proton choice index: an already-installed runner if present,
/// otherwise the latest `Proton-CachyOS` entry, otherwise index `0`.
pub fn default_setup_proton_index(groups: &[RunnerGroup], options: &[String]) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    if let Some(installed) = groups
        .iter()
        .flat_map(|g| g.versions.iter())
        .find(|v| v.installed)
        && let Some(idx) = options.iter().position(|o| o == &installed.version)
    {
        return Some(idx);
    }
    if let Some(cachy) = groups
        .iter()
        .find(|g| g.name == "Proton-CachyOS")
        .and_then(|g| g.versions.first())
        && let Some(idx) = options.iter().position(|o| o == &cachy.version)
    {
        return Some(idx);
    }
    Some(0)
}

/// Computes an updated Proton dropdown option list and preserved/default selection index
/// when `groups` changes relative to `last_synced_options`.
pub fn sync_setup_proton_options(
    groups: &[RunnerGroup],
    last_synced_options: &[String],
    current_selection: Option<&str>,
) -> Option<(Vec<String>, Option<usize>)> {
    let options = collect_setup_proton_options(groups);
    if options == last_synced_options {
        return None;
    }
    let next_idx = default_setup_proton_index(groups, &options);
    let preserved = current_selection.and_then(|c| options.iter().position(|o| o == c));
    Some((options, preserved.or(next_idx)))
}

/// Finds the first already-installed Proton version across runner groups, if any.
pub fn installed_proton_version(groups: &[RunnerGroup]) -> Option<String> {
    groups
        .iter()
        .flat_map(|g| g.versions.iter())
        .find(|v| v.installed)
        .map(|v| v.version.clone())
}

/// Validates setup submission inputs and constructs a [`GlobalSettingsPatch`] plus
/// optional Proton installation target when the chosen runner is not yet on disk.
pub fn validate_and_build_setup_patch(
    input: &SetupSubmitInput,
) -> Result<SetupValidationResult, String> {
    let display_name = input.display_name.trim().to_string();
    if display_name.is_empty() {
        return Err("Nama tampilan tidak boleh kosong.".to_string());
    }

    let has_any_installed_proton = input
        .runner_groups
        .iter()
        .any(|g| g.versions.iter().any(|v| v.installed));

    let selected_proton = if input.install_proton_checked {
        input
            .selected_proton
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    } else {
        None
    };

    if !has_any_installed_proton && selected_proton.is_none() {
        return Err("Centang dan pilih minimal satu Proton untuk dilanjutkan.".to_string());
    }

    let proton_to_install = selected_proton.filter(|ver| {
        !input
            .runner_groups
            .iter()
            .flat_map(|g| g.versions.iter())
            .any(|v| v.installed && &v.version == ver)
    });

    let custom_install_dir = input.default_install_dir.trim().to_string();
    let custom_prefix_dir = input.default_prefix_dir.trim().to_string();
    let global_settings_patch = GlobalSettingsPatch {
        default_install_dir: (!custom_install_dir.is_empty()).then_some(custom_install_dir),
        default_prefix_dir: (!custom_prefix_dir.is_empty()).then_some(custom_prefix_dir),
        use_shared_prefix: Some(input.use_shared_prefix),
        setup_completed: Some(true),
        ..Default::default()
    };

    Ok(SetupValidationResult {
        display_name,
        global_settings_patch,
        proton_to_install,
    })
}

/// Updates `profile.avatar` to an embedded preset path and saves via `store`.
pub fn select_setup_preset_avatar(
    store: &UserProfileStore,
    profile: &mut UserProfile,
    preset_path: &str,
) -> Result<(), String> {
    profile.avatar = ProfileAvatar::EmbeddedPreset(preset_path.to_string());
    store.save(profile)
}

/// Resets `profile.avatar` back to [`ProfileAvatar::DefaultInitial`] and saves via `store`.
pub fn reset_setup_avatar(
    store: &UserProfileStore,
    profile: &mut UserProfile,
) -> Result<(), String> {
    store.reset_avatar(profile)
}

#[cfg(test)]
mod tests {
    use hyperx_domain::RunnerVersion;
    use tempfile::TempDir;

    use super::*;

    fn sample_runner_groups(installed_umu: bool, installed_cachy: bool) -> Vec<RunnerGroup> {
        vec![
            RunnerGroup {
                name: "UMU-Proton".into(),
                description: "".into(),
                versions: vec![RunnerVersion {
                    version: "UMU-Proton-10.0-4".into(),
                    installed: installed_umu,
                    downloading: false,
                    progress: if installed_umu { 1.0 } else { 0.0 },
                }],
            },
            RunnerGroup {
                name: "Proton-CachyOS".into(),
                description: "".into(),
                versions: vec![RunnerVersion {
                    version: "proton-cachyos-10.0-slr".into(),
                    installed: installed_cachy,
                    downloading: false,
                    progress: if installed_cachy { 1.0 } else { 0.0 },
                }],
            },
        ]
    }

    #[test]
    fn setup_proton_default_prefers_installed_then_cachyos() {
        let groups_none_installed = sample_runner_groups(false, false);
        let opts = collect_setup_proton_options(&groups_none_installed);
        assert_eq!(
            opts,
            vec![
                "UMU-Proton-10.0-4".to_string(),
                "proton-cachyos-10.0-slr".to_string()
            ]
        );
        assert_eq!(
            default_setup_proton_index(&groups_none_installed, &opts),
            Some(1)
        );

        let groups_with_installed = sample_runner_groups(true, false);
        assert_eq!(
            default_setup_proton_index(&groups_with_installed, &opts),
            Some(0)
        );
        assert_eq!(default_setup_proton_index(&groups_with_installed, &[]), None);
    }

    #[test]
    fn setup_proton_default_falls_back_to_zero_without_cachyos_or_installed() {
        let groups = vec![RunnerGroup {
            name: "Wine-GE".into(),
            description: "".into(),
            versions: vec![RunnerVersion {
                version: "Wine-GE-8-26".into(),
                installed: false,
                downloading: false,
                progress: 0.0,
            }],
        }];
        let opts = collect_setup_proton_options(&groups);
        assert_eq!(default_setup_proton_index(&groups, &opts), Some(0));
    }

    #[test]
    fn setup_validation_rejects_empty_display_name() {
        let input = SetupSubmitInput {
            display_name: "   ".into(),
            install_proton_checked: true,
            selected_proton: Some("proton-cachyos-10.0-slr".into()),
            runner_groups: sample_runner_groups(false, false),
            ..Default::default()
        };
        let err = validate_and_build_setup_patch(&input).unwrap_err();
        assert_eq!(err, "Nama tampilan tidak boleh kosong.");
    }

    #[test]
    fn setup_validation_requires_proton_when_none_installed() {
        let input = SetupSubmitInput {
            display_name: "Commander".into(),
            install_proton_checked: false,
            selected_proton: Some("proton-cachyos-10.0-slr".into()),
            runner_groups: sample_runner_groups(false, false),
            ..Default::default()
        };
        let err = validate_and_build_setup_patch(&input).unwrap_err();
        assert_eq!(
            err,
            "Centang dan pilih minimal satu Proton untuk dilanjutkan."
        );

        let input_unchecked_dropdown = SetupSubmitInput {
            display_name: "Commander".into(),
            install_proton_checked: true,
            selected_proton: Some("   ".into()),
            runner_groups: sample_runner_groups(false, false),
            ..Default::default()
        };
        assert!(validate_and_build_setup_patch(&input_unchecked_dropdown).is_err());
    }

    #[test]
    fn setup_validation_allows_skipping_download_when_proton_already_installed() {
        let input = SetupSubmitInput {
            display_name: "  Trailblazer  ".into(),
            install_proton_checked: false,
            selected_proton: None,
            runner_groups: sample_runner_groups(true, false),
            default_install_dir: "  /games/hyperx  ".into(),
            default_prefix_dir: "   ".into(),
            use_shared_prefix: true,
        };
        let res = validate_and_build_setup_patch(&input).expect("valid setup");
        assert_eq!(res.display_name, "Trailblazer");
        assert_eq!(res.proton_to_install, None);
        assert_eq!(
            res.global_settings_patch,
            GlobalSettingsPatch {
                default_install_dir: Some("/games/hyperx".into()),
                default_prefix_dir: None,
                use_shared_prefix: Some(true),
                setup_completed: Some(true),
                ..Default::default()
            }
        );
    }

    #[test]
    fn setup_validation_distinguishes_installed_vs_uninstalled_selected_proton() {
        let groups = sample_runner_groups(true, false);

        // Selecting already-installed runner skips download.
        let already_installed = SetupSubmitInput {
            display_name: "Rover".into(),
            install_proton_checked: true,
            selected_proton: Some("UMU-Proton-10.0-4".into()),
            runner_groups: groups.clone(),
            default_install_dir: "/mnt/games".into(),
            default_prefix_dir: "/mnt/prefixes".into(),
            use_shared_prefix: false,
        };
        let res_installed = validate_and_build_setup_patch(&already_installed).expect("valid");
        assert_eq!(res_installed.proton_to_install, None);

        // Selecting non-installed runner queues it for download.
        let needs_download = SetupSubmitInput {
            selected_proton: Some("proton-cachyos-10.0-slr".into()),
            ..already_installed
        };
        let res_download = validate_and_build_setup_patch(&needs_download).expect("valid");
        assert_eq!(
            res_download.proton_to_install.as_deref(),
            Some("proton-cachyos-10.0-slr")
        );
        assert_eq!(
            res_download.global_settings_patch.default_prefix_dir.as_deref(),
            Some("/mnt/prefixes")
        );
        assert_eq!(res_download.global_settings_patch.use_shared_prefix, Some(false));
        assert_eq!(res_download.global_settings_patch.setup_completed, Some(true));
    }

    #[test]
    fn setup_sync_and_profile_persistence_helpers_work() {
        let groups = sample_runner_groups(false, false);
        assert_eq!(installed_proton_version(&groups), None);
        let groups_inst = sample_runner_groups(true, false);
        assert_eq!(
            installed_proton_version(&groups_inst).as_deref(),
            Some("UMU-Proton-10.0-4")
        );

        let unchanged = vec![
            "UMU-Proton-10.0-4".to_string(),
            "proton-cachyos-10.0-slr".to_string(),
        ];
        assert_eq!(
            sync_setup_proton_options(&groups, &unchanged, Some("UMU-Proton-10.0-4")),
            None
        );

        let synced = sync_setup_proton_options(&groups, &[], Some("UMU-Proton-10.0-4"))
            .expect("should emit update");
        assert_eq!(synced.0, unchanged);
        assert_eq!(synced.1, Some(0));

        let dir = TempDir::new().expect("temp dir");
        let store = UserProfileStore::new(dir.path().to_path_buf());
        let mut profile = UserProfile::default();
        select_setup_preset_avatar(&store, &mut profile, "game_icons/hsr.png")
            .expect("select preset");
        assert_eq!(
            profile.avatar,
            ProfileAvatar::EmbeddedPreset("game_icons/hsr.png".into())
        );

        let res = validate_and_build_setup_patch(&SetupSubmitInput {
            display_name: "Kiana".into(),
            install_proton_checked: true,
            selected_proton: Some("UMU-Proton-10.0-4".into()),
            runner_groups: groups_inst,
            ..Default::default()
        })
        .expect("valid");
        res.persist_profile_name(&store, &mut profile)
            .expect("save profile");
        assert_eq!(store.load().display_name, "Kiana");

        reset_setup_avatar(&store, &mut profile).expect("reset avatar");
        assert_eq!(store.load().avatar, ProfileAvatar::DefaultInitial);
    }
}
