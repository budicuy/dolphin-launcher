//! Separate JSON store (`presets.json`) for per-game and universal environment presets.

pub mod ui_options;
pub use ui_options::*;

use std::path::{Path, PathBuf};

use hyperx_domain::{BackendError, EnvPreset};
use hyperx_storage::atomic_write_bytes;
use serde::{Deserialize, Serialize};

/// Alias for [`LinuxPresetsStore`].
pub type EnvPresetStore = LinuxPresetsStore;

/// Alias for [`builtin_env_presets`] (v6 curated seed).
pub fn seed_builtin_presets_v6() -> Vec<EnvPreset> {
    builtin_env_presets()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedEnvPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub game_id: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub env_vars: String,
    #[serde(default)]
    pub launch_args: String,
    #[serde(default)]
    pub builtin: bool,
}

impl From<&EnvPreset> for PersistedEnvPreset {
    fn from(p: &EnvPreset) -> Self {
        Self {
            id: p.id.clone(),
            name: p.name.clone(),
            game_id: p.game_id.clone(),
            description: p.description.clone(),
            env_vars: p.env_vars.clone(),
            launch_args: p.launch_args.clone(),
            builtin: p.builtin,
        }
    }
}

impl From<PersistedEnvPreset> for EnvPreset {
    fn from(p: PersistedEnvPreset) -> Self {
        Self {
            id: p.id,
            name: p.name,
            game_id: p.game_id,
            description: p.description,
            env_vars: p.env_vars,
            launch_args: p.launch_args,
            builtin: p.builtin,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetsFileSchema {
    #[serde(default = "default_presets_version")]
    pub version: u32,
    #[serde(default)]
    pub presets: Vec<PersistedEnvPreset>,
}

fn default_presets_version() -> u32 {
    6
}

/// Built-in curated environment presets seeded into `presets.json` on first run.
pub fn builtin_env_presets() -> Vec<EnvPreset> {
    vec![
        EnvPreset {
            id: "universal-default".to_string(),
            name: "Universal Default (Linux / Proton)".to_string(),
            game_id: None,
            description: "Safe universal fallback for standalone Linux/Proton launches without extra per-game overrides."
                .to_string(),
            env_vars: String::new(),
            launch_args: String::new(),
            builtin: true,
        },
        EnvPreset {
            id: "wuwa".to_string(),
            name: "Wuthering Waves (Linux / Proton)".to_string(),
            game_id: Some("wuwa".to_string()),
            description:
                "Applies -krqlv=hd -SkipSplash and disables lsteamclient/KRSDKExternal.exe to run Wuthering Waves via standalone Proton without the official Kuro launcher."
                    .to_string(),
            env_vars: "WINEDLLOVERRIDES=\"lsteamclient=d;KRSDKExternal.exe=d\"".to_string(),
            launch_args: "-krqlv=hd -SkipSplash".to_string(),
            builtin: true,
        },
        EnvPreset {
            id: "genshin".to_string(),
            name: "Genshin Impact (Linux / Proton)".to_string(),
            game_id: Some("genshin".to_string()),
            description: "Minimal Genshin Impact preset with PROTONFIXES_DISABLE=1 and WINEDLLOVERRIDES=\"lsteamclient=d\".".to_string(),
            env_vars: "PROTONFIXES_DISABLE=1\nWINEDLLOVERRIDES=\"lsteamclient=d\"".to_string(),
            launch_args: String::new(),
            builtin: true,
        },
        EnvPreset {
            id: "hsr".to_string(),
            name: "Honkai: Star Rail (Linux / DW-Proton)".to_string(),
            game_id: Some("hsr".to_string()),
            description: "Minimal Honkai: Star Rail preset with STUB_WINTRUST=1, PROTONFIXES_DISABLE=1, and WINEDLLOVERRIDES (lsteamclient=d, KRSDKExternal.exe=d, jsproxy=n,b).".to_string(),
            env_vars: "STUB_WINTRUST=1\nPROTONFIXES_DISABLE=1\nWINEDLLOVERRIDES=\"lsteamclient=d;KRSDKExternal.exe=d;jsproxy=n,b\"".to_string(),
            launch_args: String::new(),
            builtin: true,
        },
        EnvPreset {
            id: "zzz".to_string(),
            name: "Zenless Zone Zero (Linux / Proton)".to_string(),
            game_id: Some("zzz".to_string()),
            description: "Zenless Zone Zero preset based on the third-party launcher manifest (PROTONFIXES_DISABLE=1, SteamOS=1, STEAM_COMPAT_CONFIG=noxalia,gamedrive, and WINEDLLOVERRIDES).".to_string(),
            env_vars: "PROTONFIXES_DISABLE=1\nSteamOS=1\nSTEAM_COMPAT_CONFIG=noxalia,gamedrive\nWINEDLLOVERRIDES=\"lsteamclient=d;KRSDKExternal.exe=d\"".to_string(),
            launch_args: String::new(),
            builtin: true,
        },
    ]
}

/// Resolves which preset should be applied for an install:
/// 1. Explicit manual `preset_id` if provided and present.
/// 2. Game-matching preset (`game_id`).
/// 3. `"universal-default"` fallback.
pub fn resolve_preset<'a>(
    presets: &'a [EnvPreset],
    game_id: &str,
    manual_preset_id: Option<&str>,
) -> Option<&'a EnvPreset> {
    if let Some(pid) = manual_preset_id.map(str::trim).filter(|s| !s.is_empty())
        && let Some(found) = presets.iter().find(|p| p.id == pid)
    {
        return Some(found);
    }
    if let Some(by_game) = presets
        .iter()
        .find(|p| p.game_id.as_deref() == Some(game_id))
    {
        return Some(by_game);
    }
    presets.iter().find(|p| p.id == "universal-default")
}

/// Atomic JSON persistence store for `presets.json` (+ `.bak` fallback).
#[derive(Debug, Clone)]
pub struct LinuxPresetsStore {
    path: PathBuf,
}

impl LinuxPresetsStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn backup_path(&self) -> PathBuf {
        let mut p = self.path.as_os_str().to_os_string();
        p.push(".bak");
        PathBuf::from(p)
    }

    /// Loads `presets.json`, seeding built-in presets if missing or recovering from `.bak`.
    pub fn load_or_seed(&self) -> Result<Vec<EnvPreset>, BackendError> {
        if let Ok(bytes) = std::fs::read(&self.path)
            && let Ok(parsed) = serde_json::from_slice::<PresetsFileSchema>(&bytes)
            && !parsed.presets.is_empty()
        {
            let mut presets: Vec<EnvPreset> = parsed.presets.into_iter().map(Into::into).collect();
            if parsed.version < default_presets_version() {
                let curated = builtin_env_presets();
                for existing in presets.iter_mut().filter(|p| p.builtin) {
                    if let Some(fresh) = curated.iter().find(|c| c.id == existing.id) {
                        *existing = fresh.clone();
                    }
                }
                for fresh in curated {
                    if !presets.iter().any(|p| p.id == fresh.id) {
                        presets.push(fresh);
                    }
                }
                let _ = self.save_atomic(&presets);
            }
            return Ok(presets);
        }

        let bak = self.backup_path();
        if let Ok(bytes) = std::fs::read(&bak)
            && let Ok(parsed) = serde_json::from_slice::<PresetsFileSchema>(&bytes)
            && !parsed.presets.is_empty()
        {
            let presets: Vec<EnvPreset> = parsed.presets.into_iter().map(Into::into).collect();
            let _ = self.save_atomic(&presets);
            return Ok(presets);
        }

        let seeded = builtin_env_presets();
        self.save_atomic(&seeded)?;
        Ok(seeded)
    }

    /// Atomically writes `presets` to `presets.json` with `.bak` rotation.
    pub fn save_atomic(&self, presets: &[EnvPreset]) -> Result<(), BackendError> {
        if self.path.exists() {
            let _ = std::fs::copy(&self.path, self.backup_path());
        }
        let schema = PresetsFileSchema {
            version: default_presets_version(),
            presets: presets.iter().map(PersistedEnvPreset::from).collect(),
        };
        let bytes = serde_json::to_vec_pretty(&schema)
            .map_err(|e| BackendError::Io(format!("Failed to serialize presets.json: {e}")))?;
        atomic_write_bytes(&self.path, &bytes)
            .map_err(|e| BackendError::Io(format!("Failed to write presets.json: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn presets_store_seeds_and_resolves_manual_or_universal_fallback() {
        let tmp = tempdir().unwrap();
        let store = LinuxPresetsStore::new(tmp.path().join("presets.json"));
        let presets = store.load_or_seed().expect("seed presets.json");
        assert!(tmp.path().join("presets.json").is_file());

        let wuwa = resolve_preset(&presets, "wuwa", None).expect("wuwa preset");
        assert_eq!(wuwa.id, "wuwa");
        assert_eq!(wuwa.launch_args, "-krqlv=hd -SkipSplash");
        assert!(wuwa.env_vars.contains("lsteamclient=d"));
        assert!(wuwa.env_vars.contains("KRSDKExternal.exe=d"));

        let hsr = resolve_preset(&presets, "hsr", None).expect("hsr preset");
        assert_eq!(hsr.id, "hsr");
        assert!(hsr.env_vars.contains("STUB_WINTRUST=1"));
        assert!(hsr.env_vars.contains("PROTONFIXES_DISABLE=1"));
        assert!(!hsr.env_vars.contains("BLOCK_FIRST_REQ"));

        let fallback = resolve_preset(&presets, "unknown_game", None).expect("universal fallback");
        assert_eq!(fallback.id, "universal-default");

        let manual = resolve_preset(&presets, "unknown_game", Some("wuwa")).expect("manual preset");
        assert_eq!(manual.id, "wuwa");
    }

    #[test]
    fn presets_store_upgrades_v1_builtins_while_preserving_custom_presets() {
        let tmp = tempdir().unwrap();
        let path = tmp.path().join("presets.json");
        let v1_json = serde_json::json!({
            "version": 1,
            "presets": [
                {
                    "id": "hsr",
                    "name": "Honkai: Star Rail (Old)",
                    "game_id": "hsr",
                    "description": "old",
                    "env_vars": "BLOCK_FIRST_REQ=1\nSteamOS=1",
                    "launch_args": "",
                    "builtin": true
                },
                {
                    "id": "my-custom",
                    "name": "My Custom",
                    "game_id": null,
                    "description": "user preset",
                    "env_vars": "FOO=bar",
                    "launch_args": "-custom",
                    "builtin": false
                }
            ]
        });
        std::fs::write(&path, serde_json::to_vec_pretty(&v1_json).unwrap()).unwrap();

        let store = LinuxPresetsStore::new(path);
        let presets = store.load_or_seed().expect("upgrade v1 presets");

        let hsr = presets.iter().find(|p| p.id == "hsr").unwrap();
        assert!(!hsr.env_vars.contains("BLOCK_FIRST_REQ"));
        assert!(hsr.env_vars.contains("STUB_WINTRUST=1"));

        let custom = presets.iter().find(|p| p.id == "my-custom").unwrap();
        assert_eq!(custom.env_vars, "FOO=bar");
        assert_eq!(custom.launch_args, "-custom");
    }

    #[test]
    fn presets_store_upgrades_v4_wuwa_and_genshin_while_preserving_custom_presets() {
        let tmp = tempdir().unwrap();
        let path = tmp.path().join("presets.json");
        let v4_json = serde_json::json!({
            "version": 4,
            "presets": [
                {
                    "id": "wuwa",
                    "name": "Wuthering Waves (Linux / Proton)",
                    "game_id": "wuwa",
                    "description": "old v4",
                    "env_vars": "",
                    "launch_args": "-krqlv=hd -SkipSplash",
                    "builtin": true
                },
                {
                    "id": "custom-wuwa-sd",
                    "name": "wuwa Custom",
                    "game_id": "wuwa",
                    "description": "user custom",
                    "env_vars": "",
                    "launch_args": "-krqlv=sd -SkipSplash",
                    "builtin": false
                }
            ]
        });
        std::fs::write(&path, serde_json::to_vec_pretty(&v4_json).unwrap()).unwrap();

        let store = LinuxPresetsStore::new(path);
        let presets = store.load_or_seed().expect("upgrade v4 presets");

        let wuwa = presets.iter().find(|p| p.id == "wuwa").unwrap();
        assert!(wuwa.env_vars.contains("lsteamclient=d"));
        assert!(wuwa.env_vars.contains("KRSDKExternal.exe=d"));

        let custom = presets.iter().find(|p| p.id == "custom-wuwa-sd").unwrap();
        assert_eq!(custom.launch_args, "-krqlv=sd -SkipSplash");
    }
}
