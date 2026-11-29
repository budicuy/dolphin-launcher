//! Local XDG user profile & customizable circular avatar store.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use image::ImageFormat;

/// Maximum width/height in pixels for stored custom profile avatars.
pub const MAX_AVATAR_DIMENSION: u32 = 256;

/// Curated built-in embedded avatar preset asset paths.
pub const PRESET_AVATAR_PATHS: &[&str] = &[
    "game_icons/genshin.png",
    "game_icons/hsr.png",
    "game_icons/zzz.png",
    "game_icons/wuwa.png",
    "game_icons/hi3.png",
    "game_icons/pgr.png",
    "game_icons/endfield.png",
    "game_icons/nte.png",
];

const PROFILE_CONFIG_FILE: &str = "profile.conf";
const DEFAULT_DISPLAY_NAME: &str = "Player";

/// Resolves the directory where profile preferences and custom avatars live.
///
/// Priority: `$DOLPHIN_PROFILE_DIR` -> `$XDG_CONFIG_HOME/dolphin-launcher`
/// -> `$HOME/.config/dolphin-launcher` -> `<temp>/dolphin-launcher/profile`.
pub fn resolve_profile_dir() -> PathBuf {
    if let Some(dir) = non_empty_env_path("DOLPHIN_PROFILE_DIR") {
        return dir;
    }
    if let Some(config_home) = non_empty_env_path("XDG_CONFIG_HOME") {
        return config_home.join("dolphin-launcher");
    }
    if let Some(home) = non_empty_env_path("HOME") {
        return home.join(".config").join("dolphin-launcher");
    }
    std::env::temp_dir().join("dolphin-launcher").join("profile")
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    let val = std::env::var_os(key)?;
    if val.is_empty() {
        None
    } else {
        Some(PathBuf::from(val))
    }
}

/// Active avatar selection for the Dynamic Island user profile pill.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ProfileAvatar {
    #[default]
    DefaultInitial,
    EmbeddedPreset(String),
    CustomFile(PathBuf),
}

/// User profile state persisted to `profile.conf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserProfile {
    pub display_name: String,
    pub avatar: ProfileAvatar,
}

impl Default for UserProfile {
    fn default() -> Self {
        Self {
            display_name: DEFAULT_DISPLAY_NAME.to_string(),
            avatar: ProfileAvatar::DefaultInitial,
        }
    }
}

impl UserProfile {
    /// Returns the uppercase initial used by [`ProfileAvatar::DefaultInitial`].
    pub fn initial_char(&self) -> String {
        self.display_name
            .trim()
            .chars()
            .next()
            .map(|ch| ch.to_uppercase().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "U".to_string())
    }
}

/// Local file-backed persistence for [`UserProfile`] and imported custom avatars.
#[derive(Debug, Clone)]
pub struct UserProfileStore {
    dir: PathBuf,
}

impl UserProfileStore {
    /// Creates a store rooted at `dir`.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Returns the configured profile directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Loads `profile.conf`, falling back safely when missing, invalid, or custom file vanished.
    pub fn load(&self) -> UserProfile {
        let conf_path = self.dir.join(PROFILE_CONFIG_FILE);
        let Ok(raw) = fs::read_to_string(&conf_path) else {
            return UserProfile::default();
        };

        let mut display_name = DEFAULT_DISPLAY_NAME.to_string();
        let mut avatar_kind = String::new();
        let mut avatar_value = String::new();

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((key, value)) = trimmed.split_once('=') else {
                continue;
            };
            match key.trim() {
                "display_name" => {
                    let clean = sanitize_single_line(value);
                    if !clean.is_empty() {
                        display_name = clean;
                    }
                }
                "avatar_kind" => avatar_kind = value.trim().to_string(),
                "avatar_value" => avatar_value = value.trim().to_string(),
                _ => {}
            }
        }

        let avatar = match avatar_kind.as_str() {
            "preset" if !avatar_value.is_empty() => ProfileAvatar::EmbeddedPreset(avatar_value),
            "custom" if !avatar_value.is_empty() => {
                let candidate = PathBuf::from(&avatar_value);
                if candidate.is_file() {
                    ProfileAvatar::CustomFile(candidate)
                } else {
                    ProfileAvatar::DefaultInitial
                }
            }
            _ => ProfileAvatar::DefaultInitial,
        };

        UserProfile {
            display_name,
            avatar,
        }
    }

    /// Saves `profile` to `profile.conf`.
    pub fn save(&self, profile: &UserProfile) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|err| {
            format!(
                "Failed to create profile directory '{}': {err}",
                self.dir.display()
            )
        })?;

        let clean_name = {
            let s = sanitize_single_line(&profile.display_name);
            if s.is_empty() {
                DEFAULT_DISPLAY_NAME.to_string()
            } else {
                s
            }
        };

        let (kind, value) = match &profile.avatar {
            ProfileAvatar::DefaultInitial => ("default", String::new()),
            ProfileAvatar::EmbeddedPreset(asset_path) => {
                ("preset", sanitize_single_line(asset_path))
            }
            ProfileAvatar::CustomFile(path) => ("custom", path.display().to_string()),
        };

        let body = format!("display_name={clean_name}\navatar_kind={kind}\navatar_value={value}\n");
        let conf_path = self.dir.join(PROFILE_CONFIG_FILE);
        fs::write(&conf_path, body).map_err(|err| {
            format!(
                "Failed to write profile config '{}': {err}",
                conf_path.display()
            )
        })
    }

    /// Decodes an external image file, downscales proportionally to `<= 256x256` PNG,
    /// cleans up prior `avatar-*.png` files, updates `profile.avatar`, and persists `profile.conf`.
    pub fn import_custom_avatar(
        &self,
        source_path: &Path,
        profile: &mut UserProfile,
    ) -> Result<PathBuf, String> {
        if !source_path.is_file() {
            return Err(format!(
                "Selected avatar file does not exist or is not a regular file: '{}'",
                source_path.display()
            ));
        }

        let reader = image::ImageReader::open(source_path).map_err(|err| {
            format!(
                "Failed to open avatar image '{}': {err}",
                source_path.display()
            )
        })?;
        let reader = reader.with_guessed_format().map_err(|err| {
            format!(
                "Failed to detect image format for '{}': {err}",
                source_path.display()
            )
        })?;
        let decoded = reader.decode().map_err(|err| {
            format!(
                "Selected file '{}' is not a valid supported image: {err}",
                source_path.display()
            )
        })?;

        let processed =
            if decoded.width() > MAX_AVATAR_DIMENSION || decoded.height() > MAX_AVATAR_DIMENSION {
                decoded.thumbnail(MAX_AVATAR_DIMENSION, MAX_AVATAR_DIMENSION)
            } else {
                decoded
            };

        fs::create_dir_all(&self.dir).map_err(|err| {
            format!(
                "Failed to create profile directory '{}': {err}",
                self.dir.display()
            )
        })?;

        let dest_path = self.allocate_unique_avatar_path();
        let tmp_path = self.dir.join(format!(
            ".tmp-avatar-{}.png",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));

        processed
            .save_with_format(&tmp_path, ImageFormat::Png)
            .map_err(|err| {
                let _ = fs::remove_file(&tmp_path);
                format!(
                    "Failed to encode processed avatar PNG '{}': {err}",
                    dest_path.display()
                )
            })?;

        if let Err(err) = fs::rename(&tmp_path, &dest_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to finalize avatar file '{}': {err}",
                dest_path.display()
            ));
        }

        let prev_avatar = profile.avatar.clone();
        profile.avatar = ProfileAvatar::CustomFile(dest_path.clone());
        if let Err(err) = self.save(profile) {
            profile.avatar = prev_avatar;
            let _ = fs::remove_file(&dest_path);
            return Err(err);
        }

        self.cleanup_avatar_files_except(Some(&dest_path));
        Ok(dest_path)
    }

    /// Resets `profile.avatar` back to [`ProfileAvatar::DefaultInitial`] and removes custom avatar files.
    pub fn reset_avatar(&self, profile: &mut UserProfile) -> Result<(), String> {
        self.cleanup_avatar_files_except(None);
        profile.avatar = ProfileAvatar::DefaultInitial;
        self.save(profile)
    }

    fn allocate_unique_avatar_path(&self) -> PathBuf {
        let mut millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        loop {
            let candidate = self.dir.join(format!("avatar-{millis}.png"));
            if !candidate.exists() {
                return candidate;
            }
            millis += 1;
        }
    }

    fn cleanup_avatar_files_except(&self, keep: Option<&Path>) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if keep.is_some_and(|k| k == path) {
                continue;
            }
            let is_managed_avatar = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with("avatar-") && name.ends_with(".png"));
            if is_managed_avatar {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn sanitize_single_line(input: &str) -> String {
    input.replace(['\r', '\n'], " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn user_profile_store_roundtrip_import_downscale_reset_and_missing_fallback() {
        let dir = TempDir::new().expect("create profile dir");
        let src_dir = TempDir::new().expect("create src dir");
        let store = UserProfileStore::new(dir.path().to_path_buf());

        // 1. Save & reload EmbeddedPreset
        let mut profile = UserProfile {
            display_name: "Commander".to_string(),
            avatar: ProfileAvatar::EmbeddedPreset("game_icons/genshin.png".to_string()),
        };
        store.save(&profile).expect("save preset profile");
        let loaded = store.load();
        assert_eq!(loaded.display_name, "Commander");
        assert_eq!(
            loaded.avatar,
            ProfileAvatar::EmbeddedPreset("game_icons/genshin.png".to_string())
        );

        // 2. Import valid 600x400 PNG -> downscaled <= 256x256
        let large_png = src_dir.path().join("avatar_large.png");
        let img = image::RgbaImage::from_pixel(600, 400, image::Rgba([40, 120, 220, 255]));
        img.save_with_format(&large_png, image::ImageFormat::Png)
            .expect("save large png fixture");

        let first_imported = store
            .import_custom_avatar(&large_png, &mut profile)
            .expect("import 600x400 png succeeds");
        assert!(first_imported.exists());
        let dim = image::image_dimensions(&first_imported).expect("read imported dimensions");
        assert!(
            dim.0 <= MAX_AVATAR_DIMENSION && dim.1 <= MAX_AVATAR_DIMENSION,
            "Expected <= 256x256, got {dim:?}"
        );
        assert_eq!(
            profile.avatar,
            ProfileAvatar::CustomFile(first_imported.clone())
        );

        // 3. Reject corrupt non-image without altering active profile
        let bad_file = src_dir.path().join("not-an-image.txt");
        fs::write(&bad_file, b"definitely not image bytes").expect("write bad file");
        let err = store.import_custom_avatar(&bad_file, &mut profile);
        assert!(err.is_err(), "Corrupt non-image must return Err");
        assert_eq!(
            profile.avatar,
            ProfileAvatar::CustomFile(first_imported.clone()),
            "Failed import must not overwrite active avatar"
        );

        // 4. Second import removes older avatar-*.png file
        std::thread::sleep(std::time::Duration::from_millis(5));
        let second_imported = store
            .import_custom_avatar(&large_png, &mut profile)
            .expect("second import succeeds");
        assert!(second_imported.exists());
        if second_imported != first_imported {
            assert!(
                !first_imported.exists(),
                "Previous avatar file should be cleaned up"
            );
        }

        // 5. Missing file on disk during load() falls back to DefaultInitial cleanly
        fs::remove_file(&second_imported).expect("delete custom avatar externally");
        let fallback_loaded = store.load();
        assert_eq!(fallback_loaded.avatar, ProfileAvatar::DefaultInitial);

        // 6. Re-import then reset_avatar cleans up custom file & resets to DefaultInitial
        let third = store
            .import_custom_avatar(&large_png, &mut profile)
            .expect("third import succeeds");
        assert!(third.exists());
        store
            .reset_avatar(&mut profile)
            .expect("reset_avatar succeeds");
        assert!(!third.exists());
        assert_eq!(profile.avatar, ProfileAvatar::DefaultInitial);
    }

    #[test]
    fn user_profile_import_rejects_corrupt_png_and_missing_source() {
        let dir = TempDir::new().expect("create profile dir");
        let src_dir = TempDir::new().expect("create src dir");
        let store = UserProfileStore::new(dir.path().to_path_buf());
        let mut profile = UserProfile::default();

        let corrupt_png = src_dir.path().join("corrupt.png");
        fs::write(&corrupt_png, b"\x89PNG\r\n\x1a\nGARBAGE_BYTES").expect("write corrupt png");
        assert!(
            store
                .import_custom_avatar(&corrupt_png, &mut profile)
                .is_err()
        );
        assert_eq!(profile.avatar, ProfileAvatar::DefaultInitial);

        let missing_file = src_dir.path().join("does_not_exist.png");
        assert!(
            store
                .import_custom_avatar(&missing_file, &mut profile)
                .is_err()
        );
        assert_eq!(profile.avatar, ProfileAvatar::DefaultInitial);
    }

    #[test]
    fn user_profile_store_preserves_small_image_and_downscales_tall_image() {
        let dir = TempDir::new().expect("create profile dir");
        let src_dir = TempDir::new().expect("create src dir");
        let store = UserProfileStore::new(dir.path().to_path_buf());
        let mut profile = UserProfile::default();

        let small_png = src_dir.path().join("small.png");
        image::RgbaImage::from_pixel(128, 96, image::Rgba([10, 20, 30, 255]))
            .save_with_format(&small_png, image::ImageFormat::Png)
            .expect("save small png");
        let imported_small = store
            .import_custom_avatar(&small_png, &mut profile)
            .expect("import small png");
        assert_eq!(
            image::image_dimensions(&imported_small).expect("read small dims"),
            (128, 96)
        );

        let tall_png = src_dir.path().join("tall.png");
        image::RgbaImage::from_pixel(400, 800, image::Rgba([50, 60, 70, 255]))
            .save_with_format(&tall_png, image::ImageFormat::Png)
            .expect("save tall png");
        let imported_tall = store
            .import_custom_avatar(&tall_png, &mut profile)
            .expect("import tall png");
        let dims = image::image_dimensions(&imported_tall).expect("read tall dims");
        assert!(dims.0 <= MAX_AVATAR_DIMENSION && dims.1 <= MAX_AVATAR_DIMENSION);
        assert_eq!(dims.1, MAX_AVATAR_DIMENSION);
        assert_eq!(dims.0, 128);
    }

    #[test]
    fn user_profile_initial_char_sanitization_and_constants() {
        assert_eq!(MAX_AVATAR_DIMENSION, 256);
        assert_eq!(PRESET_AVATAR_PATHS.len(), 8);

        let default_profile = UserProfile::default();
        assert_eq!(default_profile.display_name, "Player");
        assert_eq!(default_profile.initial_char(), "P");

        let lower = UserProfile {
            display_name: "  alice".to_string(),
            avatar: ProfileAvatar::DefaultInitial,
        };
        assert_eq!(lower.initial_char(), "A");

        let empty = UserProfile {
            display_name: "   ".to_string(),
            avatar: ProfileAvatar::DefaultInitial,
        };
        assert_eq!(empty.initial_char(), "U");

        let dir = TempDir::new().expect("create profile dir");
        let store = UserProfileStore::new(dir.path().to_path_buf());
        let multiline = UserProfile {
            display_name: "Line1\nLine2\rLine3".to_string(),
            avatar: ProfileAvatar::DefaultInitial,
        };
        store.save(&multiline).expect("save multiline");
        let loaded = store.load();
        assert_eq!(loaded.display_name, "Line1 Line2 Line3");

        let resolved = resolve_profile_dir();
        assert!(!resolved.as_os_str().is_empty());
    }
}
