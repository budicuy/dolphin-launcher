//! Pure headless first-run setup wizard logic
//! and global settings patch validation.

use dolphin_domain::GlobalSettingsPatch;

/// Input payload collected from the first-run setup form prior to validation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetupSubmitInput {
    pub default_install_dir: String,
    pub default_prefix_dir: String,
}

/// Validated setup output containing the normalized settings patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupValidationResult {
    pub global_settings_patch: GlobalSettingsPatch,
}

/// Normalizes a version string by trimming whitespace and stripping a leading `v`/`V`.
pub fn normalize_version_tag(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

/// Validates setup submission inputs and constructs a [`GlobalSettingsPatch`].
pub fn validate_and_build_setup_patch(
    input: &SetupSubmitInput,
) -> Result<SetupValidationResult, String> {
    build_setup_patch_with_version(input, None)
}

/// Validates setup submission inputs and silently stamps `last_seen_changelog_version`
/// when a non-empty `current_version` is known so fresh installs skip the post-update modal.
pub fn build_setup_patch_with_version(
    input: &SetupSubmitInput,
    current_version: Option<&str>,
) -> Result<SetupValidationResult, String> {
    let custom_install_dir = input.default_install_dir.trim().to_string();
    let custom_prefix_dir = input.default_prefix_dir.trim().to_string();
    let last_seen_changelog_version = current_version
        .map(normalize_version_tag)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let global_settings_patch = GlobalSettingsPatch {
        default_install_dir: (!custom_install_dir.is_empty()).then_some(custom_install_dir),
        default_prefix_dir: (!custom_prefix_dir.is_empty()).then_some(custom_prefix_dir),
        setup_completed: Some(true),
        last_seen_changelog_version,
        ..Default::default()
    };

    Ok(SetupValidationResult {
        global_settings_patch,
    })
}

/// Returns `true` when the post-update "What's New" modal should open automatically.
pub fn should_auto_open_whats_new(
    setup_completed: bool,
    startup_video_active: bool,
    other_overlay_open: bool,
    current_version: &str,
    last_seen_version: Option<&str>,
    already_triggered_version: Option<&str>,
) -> bool {
    if !setup_completed || startup_video_active || other_overlay_open {
        return false;
    }
    let normalized_current = normalize_version_tag(current_version);
    if normalized_current.is_empty() {
        return false;
    }
    if last_seen_version
        .map(normalize_version_tag)
        .is_some_and(|seen| seen == normalized_current)
    {
        return false;
    }
    if already_triggered_version
        .map(normalize_version_tag)
        .is_some_and(|triggered| triggered == normalized_current)
    {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_validation_allows_default_empty_paths() {
        let input = SetupSubmitInput::default();
        let res = validate_and_build_setup_patch(&input).expect("valid setup");
        assert_eq!(
            res,
            SetupValidationResult {
                global_settings_patch: GlobalSettingsPatch {
                    default_install_dir: None,
                    default_prefix_dir: None,
                    setup_completed: Some(true),
                    ..Default::default()
                },
            }
        );
    }

    #[test]
    fn setup_validation_builds_global_settings_patch() {
        let input = SetupSubmitInput {
            default_install_dir: "  /games/dolphin  ".into(),
            default_prefix_dir: "   ".into(),
        };
        let res = validate_and_build_setup_patch(&input).expect("valid setup");
        assert_eq!(
            res.global_settings_patch,
            GlobalSettingsPatch {
                default_install_dir: Some("/games/dolphin".into()),
                default_prefix_dir: None,
                setup_completed: Some(true),
                ..Default::default()
            }
        );
    }

    #[test]
    fn build_setup_patch_with_version_stamps_version_on_fresh_install() {
        let input = SetupSubmitInput::default();
        let res = build_setup_patch_with_version(&input, Some(" v0.18.1 "))
            .expect("valid setup");
        assert_eq!(
            res.global_settings_patch.setup_completed,
            Some(true)
        );
        assert_eq!(
            res.global_settings_patch.last_seen_changelog_version.as_deref(),
            Some("0.18.1")
        );
    }

    #[test]
    fn build_setup_patch_with_version_ignores_blank_or_missing_version() {
        let input = SetupSubmitInput::default();
        let res_blank = build_setup_patch_with_version(&input, Some("   ")).expect("valid");
        assert_eq!(res_blank.global_settings_patch.last_seen_changelog_version, None);

        let res_none = build_setup_patch_with_version(&input, None).expect("valid");
        assert_eq!(res_none.global_settings_patch.last_seen_changelog_version, None);
    }

    #[test]
    fn should_auto_open_whats_new_covers_upgrade_fresh_install_and_guards() {
        assert!(should_auto_open_whats_new(true, false, false, "0.18.1", None, None));
        assert!(should_auto_open_whats_new(
            true,
            false,
            false,
            "0.18.1",
            Some("0.18.0"),
            None
        ));
        assert!(!should_auto_open_whats_new(
            true,
            false,
            false,
            "0.18.1",
            Some("v0.18.1"),
            None
        ));
        assert!(!should_auto_open_whats_new(
            true,
            false,
            false,
            "v0.18.1",
            Some("0.18.1"),
            None
        ));
        assert!(!should_auto_open_whats_new(false, false, false, "0.18.1", None, None));
        assert!(!should_auto_open_whats_new(true, true, false, "0.18.1", None, None));
        assert!(!should_auto_open_whats_new(true, false, true, "0.18.1", None, None));
        assert!(!should_auto_open_whats_new(true, false, false, "   ", None, None));
        assert!(!should_auto_open_whats_new(
            true,
            false,
            false,
            "0.18.1",
            Some("0.18.0"),
            Some("v0.18.1")
        ));
    }
}
