//! Pure headless first-run setup wizard logic, profile updates,
//! and global settings patch validation.

use hyperx_domain::GlobalSettingsPatch;
use hyperx_user_profile::{ProfileAvatar, UserProfile, UserProfileStore};

/// Input payload collected from the first-run setup form prior to validation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetupSubmitInput {
    pub display_name: String,
    pub default_install_dir: String,
    pub default_prefix_dir: String,
    pub use_shared_prefix: bool,
}

/// Validated setup output containing the normalized display name and settings patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupValidationResult {
    pub display_name: String,
    pub global_settings_patch: GlobalSettingsPatch,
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

/// Validates setup submission inputs and constructs a [`GlobalSettingsPatch`].
pub fn validate_and_build_setup_patch(
    input: &SetupSubmitInput,
) -> Result<SetupValidationResult, String> {
    let display_name = input.display_name.trim().to_string();
    if display_name.is_empty() {
        return Err("Nama tampilan tidak boleh kosong.".to_string());
    }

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
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn setup_validation_rejects_empty_display_name() {
        let input = SetupSubmitInput {
            display_name: "   ".into(),
            ..Default::default()
        };
        let err = validate_and_build_setup_patch(&input).unwrap_err();
        assert_eq!(err, "Nama tampilan tidak boleh kosong.");
    }

    #[test]
    fn setup_validation_builds_global_settings_patch() {
        let input = SetupSubmitInput {
            display_name: "  Trailblazer  ".into(),
            default_install_dir: "  /games/hyperx  ".into(),
            default_prefix_dir: "   ".into(),
            use_shared_prefix: true,
        };
        let res = validate_and_build_setup_patch(&input).expect("valid setup");
        assert_eq!(res.display_name, "Trailblazer");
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
    fn setup_profile_persistence_helpers_work() {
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
