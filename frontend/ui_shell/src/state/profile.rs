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
    "game_icons/endfield.png",
];

const PROFILE_CONFIG_FILE: &str = "profile.conf";
const DEFAULT_DISPLAY_NAME: &str = "Player";

/// Resolves the directory where profile preferences and custom avatars live.
///
/// Priority: `$HYPERX_PROFILE_DIR` -> `$XDG_CONFIG_HOME/hyperx-launcher`
/// -> `$HOME/.config/hyperx-launcher` -> `<temp>/hyperx-launcher/profile`.
pub fn resolve_profile_dir() -> PathBuf {
    if let Some(dir) = non_empty_env_path("HYPERX_PROFILE_DIR") {
        return dir;
    }
    if let Some(config_home) = non_empty_env_path("XDG_CONFIG_HOME") {
        return config_home.join("hyperx-launcher");
    }
    if let Some(home) = non_empty_env_path("HOME") {
        return home.join(".config").join("hyperx-launcher");
    }
    std::env::temp_dir().join("hyperx-launcher").join("profile")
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
