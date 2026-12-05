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

/// Validates setup submission inputs and constructs a [`GlobalSettingsPatch`].
pub fn validate_and_build_setup_patch(
    input: &SetupSubmitInput,
) -> Result<SetupValidationResult, String> {
    let custom_install_dir = input.default_install_dir.trim().to_string();
    let custom_prefix_dir = input.default_prefix_dir.trim().to_string();
    let global_settings_patch = GlobalSettingsPatch {
        default_install_dir: (!custom_install_dir.is_empty()).then_some(custom_install_dir),
        default_prefix_dir: (!custom_prefix_dir.is_empty()).then_some(custom_prefix_dir),
        setup_completed: Some(true),
        ..Default::default()
    };

    Ok(SetupValidationResult {
        global_settings_patch,
    })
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
}
