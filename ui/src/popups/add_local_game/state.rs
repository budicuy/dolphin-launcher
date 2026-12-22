//! Pure form state machine for the Add Local Game modal.

use dolphin_domain::{ArtworkCandidate, ArtworkSource, CreateInstallRequest};
use dolphin_local_game::exe::{derive_title_from_exe_path, validate_local_exe_path_str};

/// Pure state container for `AddLocalGameModal`, decoupled from GPUI entities for unit testing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddLocalGameFormState {
    pub exe_path: String,
    pub exe_error: Option<String>,
    pub prefix_dir: String,
    pub prefix_error: Option<String>,
    pub title: String,
    pub title_manually_edited: bool,
    pub icon_source: Option<ArtworkSource>,
    pub icon_preview_path: Option<String>,
    pub background_source: Option<ArtworkSource>,
    pub background_preview_path: Option<String>,
}

impl AddLocalGameFormState {
    /// Updates the executable path, validates `.exe`, and auto-derives the title if empty.
    /// Returns `Some(derived_title)` when a title was auto-derived so callers can sync UI inputs.
    pub fn set_exe_path(&mut self, raw: &str) -> Option<String> {
        self.exe_path = raw.trim().to_string();
        if self.exe_path.is_empty() {
            self.exe_error = None;
            return None;
        }

        match validate_local_exe_path_str(&self.exe_path) {
            Ok(_) => {
                self.exe_error = None;
                if self.title.trim().is_empty() && !self.title_manually_edited {
                    let derived = derive_title_from_exe_path(&self.exe_path);
                    self.title = derived.clone();
                    return Some(derived);
                }
            }
            Err(err) => {
                self.exe_error = Some(err.to_string());
            }
        }
        None
    }

    /// Updates the optional custom prefix directory and validates absolute path when non-empty.
    pub fn set_prefix_dir(&mut self, raw: &str) {
        let trimmed = raw.trim().to_string();
        self.prefix_dir = trimmed.clone();
        if trimmed.is_empty() {
            self.prefix_error = None;
        } else if !std::path::Path::new(&trimmed).is_absolute() {
            self.prefix_error = Some("Prefix path must be an absolute path.".to_string());
        } else {
            self.prefix_error = None;
        }
    }

    /// Updates the game title without clearing existing artwork selections.
    pub fn set_title(&mut self, title: &str, manual: bool) {
        self.title = title.to_string();
        if manual {
            self.title_manually_edited = !title.trim().is_empty();
        }
    }

    /// Applies an autocomplete candidate, populating title, icon, and background URLs.
    pub fn apply_candidate(&mut self, candidate: &ArtworkCandidate) {
        self.title = candidate.title.clone();
        self.title_manually_edited = false;

        if let Some(icon_url) = candidate.icon_url.as_ref().filter(|u| !u.trim().is_empty()) {
            self.icon_source = Some(ArtworkSource::RemoteUrl(icon_url.clone()));
            self.icon_preview_path = None;
        }
        if let Some(bg_url) = candidate
            .background_url
            .as_ref()
            .filter(|u| !u.trim().is_empty())
        {
            self.background_source = Some(ArtworkSource::RemoteUrl(bg_url.clone()));
            self.background_preview_path = None;
        }
    }

    /// Sets a custom icon source and optional local preview path while preserving background.
    pub fn set_custom_icon(&mut self, source: ArtworkSource, preview_path: Option<String>) {
        self.icon_source = Some(source);
        self.icon_preview_path = preview_path;
    }

    /// Sets a custom background source and optional local preview path while preserving icon.
    pub fn set_custom_background(&mut self, source: ArtworkSource, preview_path: Option<String>) {
        self.background_source = Some(source);
        self.background_preview_path = preview_path;
    }

    /// Clears the selected icon source and preview.
    pub fn clear_icon(&mut self) {
        self.icon_source = None;
        self.icon_preview_path = None;
    }

    /// Clears the selected background source and preview.
    pub fn clear_background(&mut self) {
        self.background_source = None;
        self.background_preview_path = None;
    }

    /// Returns `true` when the form has a valid `.exe` path ready for submission.
    pub fn can_submit(&self) -> bool {
        !self.exe_path.is_empty()
            && self.exe_error.is_none()
            && self.prefix_error.is_none()
            && validate_local_exe_path_str(&self.exe_path).is_ok()
    }

    /// Validates inputs and builds the `CreateInstallRequest` for `LauncherBackend::add_install`.
    pub fn build_create_request(&self) -> Result<CreateInstallRequest, String> {
        let valid_exe =
            validate_local_exe_path_str(&self.exe_path).map_err(|err| err.to_string())?;
        let exe_str = valid_exe.to_string_lossy().to_string();

        if let Some(err) = &self.prefix_error {
            return Err(err.clone());
        }
        let prefix_dir = self.prefix_dir.trim().to_string();
        if !prefix_dir.is_empty() && !std::path::Path::new(&prefix_dir).is_absolute() {
            return Err("Prefix path must be an absolute path.".to_string());
        }

        let display_name = if self.title.trim().is_empty() {
            derive_title_from_exe_path(&exe_str)
        } else {
            self.title.trim().to_string()
        };

        Ok(CreateInstallRequest {
            executable_path: exe_str,
            prefix_dir,
            is_local_game: true,
            display_name: Some(display_name),
            custom_icon_source: self.icon_source.clone(),
            custom_background_source: self.background_source.clone(),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use dolphin_domain::ArtworkProviderKind;

    use super::*;

    #[test]
    fn applying_candidate_populates_title_icon_and_bg_and_manual_overrides_preserve_other_slot() {
        let mut state = AddLocalGameFormState::default();
        let candidate = ArtworkCandidate {
            source: ArtworkProviderKind::SteamStore,
            external_id: "1245620".into(),
            title: "ELDEN RING".into(),
            icon_url: Some("https://cdn.example/icon.jpg".into()),
            background_url: Some("https://cdn.example/hero.jpg".into()),
            thumbnail_url: None,
        };

        state.apply_candidate(&candidate);
        assert_eq!(state.title, "ELDEN RING");
        assert_eq!(
            state.icon_source,
            Some(ArtworkSource::RemoteUrl("https://cdn.example/icon.jpg".into()))
        );
        assert_eq!(
            state.background_source,
            Some(ArtworkSource::RemoteUrl("https://cdn.example/hero.jpg".into()))
        );

        // Editing title manually preserves both icon and background
        state.set_title("My Custom Elden Ring", true);
        assert_eq!(state.title, "My Custom Elden Ring");
        assert!(state.title_manually_edited);
        assert_eq!(
            state.background_source,
            Some(ArtworkSource::RemoteUrl("https://cdn.example/hero.jpg".into()))
        );

        // Overriding icon with a local file preserves background
        state.set_custom_icon(
            ArtworkSource::LocalFile("/tmp/custom_icon.png".into()),
            Some("/tmp/custom_icon.png".into()),
        );
        assert_eq!(
            state.icon_source,
            Some(ArtworkSource::LocalFile("/tmp/custom_icon.png".into()))
        );
        assert_eq!(
            state.background_source,
            Some(ArtworkSource::RemoteUrl("https://cdn.example/hero.jpg".into()))
        );
    }

    #[test]
    fn exe_validation_derives_title_and_builds_local_game_request() {
        let dir = tempfile::tempdir().expect("tempdir");
        let exe_path = dir.path().join("HollowKnight.exe");
        fs::write(&exe_path, b"MZ").expect("write exe");
        let txt_path = dir.path().join("readme.txt");
        fs::write(&txt_path, b"hello").expect("write txt");

        let mut state = AddLocalGameFormState::default();
        assert!(!state.can_submit());

        // Non-.exe is rejected
        assert_eq!(state.set_exe_path(&txt_path.to_string_lossy()), None);
        assert!(state.exe_error.is_some());
        assert!(!state.can_submit());

        // Valid .exe clears error and derives title
        let derived = state.set_exe_path(&exe_path.to_string_lossy());
        assert_eq!(derived.as_deref(), Some("Hollow Knight"));
        assert!(state.exe_error.is_none());
        assert!(state.can_submit());

        let req = state.build_create_request().expect("valid request");
        assert!(req.is_local_game);
        assert_eq!(req.display_name.as_deref(), Some("Hollow Knight"));
        assert_eq!(req.executable_path, exe_path.to_string_lossy());
        assert!(req.prefix_dir.is_empty());
    }

    #[test]
    fn prefix_dir_validation_allows_blank_and_absolute_and_rejects_relative() {
        let dir = tempfile::tempdir().expect("tempdir");
        let exe_path = dir.path().join("Game.exe");
        fs::write(&exe_path, b"MZ").expect("write exe");

        let mut state = AddLocalGameFormState::default();
        state.set_exe_path(&exe_path.to_string_lossy());

        // Blank default is valid.
        state.set_prefix_dir("   ");
        assert!(state.prefix_error.is_none());
        assert!(state.can_submit());
        assert!(state.build_create_request().unwrap().prefix_dir.is_empty());

        // Relative path rejected.
        state.set_prefix_dir("relative/prefix");
        assert!(state.prefix_error.is_some());
        assert!(!state.can_submit());
        assert!(state.build_create_request().is_err());

        // Absolute path accepted and forwarded.
        let custom = dir.path().join("my-prefix");
        state.set_prefix_dir(&custom.to_string_lossy());
        assert!(state.prefix_error.is_none());
        assert!(state.can_submit());
        assert_eq!(
            state.build_create_request().unwrap().prefix_dir,
            custom.to_string_lossy()
        );
    }
}
