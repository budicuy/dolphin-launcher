//! Separate JSON store (`presets.json`) for per-game and universal environment presets.

use std::path::{Path, PathBuf};

use hyperx_domain::{BackendError, EnvPreset};
use serde::{Deserialize, Serialize};

use crate::fs_ops::atomic_write_bytes;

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
    1
}

/// Built-in curated environment presets seeded into `presets.json` on first run.
pub fn builtin_env_presets() -> Vec<EnvPreset> {
    vec![
        EnvPreset {
            id: "universal-default".to_string(),
            name: "Universal Default (Linux / Proton)".to_string(),
            game_id: None,
            description: "Fallback universal aman ketika deteksi game otomatis tidak cocok."
                .to_string(),
            env_vars: "UMU_RUNTIME_UPDATE=0\nSTORE=none\nGAMEID=umu-default".to_string(),
            launch_args: String::new(),
            builtin: true,
        },
        EnvPreset {
            id: "wuwa".to_string(),
            name: "Wuthering Waves (Linux / UMU)".to_string(),
            game_id: Some("wuwa".to_string()),
            description:
                "Menyetel GAMEID=umu-3513350 dan argumen -krqlv=hd untuk menjalankan Wuthering Waves 3.7/3.8+ tanpa launcher resmi Kuro."
                    .to_string(),
            env_vars: "GAMEID=umu-3513350\nSTORE=none".to_string(),
            launch_args: "-krqlv=hd -SkipSplash".to_string(),
            builtin: true,
        },
        EnvPreset {
            id: "genshin".to_string(),
            name: "Genshin Impact (Linux / UMU)".to_string(),
            game_id: Some("genshin".to_string()),
            description: "Preset environment standar Genshin Impact via umu-run.".to_string(),
            env_vars: "GAMEID=umu-genshin\nSTORE=none".to_string(),
            launch_args: String::new(),
            builtin: true,
        },
        EnvPreset {
            id: "hsr".to_string(),
            name: "Honkai: Star Rail (Linux / DW-Proton)".to_string(),
            game_id: Some("hsr".to_string()),
            description: "Mengaktifkan STUB_WINTRUST=1, BLOCK_FIRST_REQ=1, SteamOS=1, dan WINEDLLOVERRIDES sesuai third-party launcher untuk DW-Proton.".to_string(),
            env_vars: "STUB_WINTRUST=1\nBLOCK_FIRST_REQ=1\nPROTONFIXES_DISABLE=1\nSteamOS=1\nGAMEID=umu-default\nSTORE=none\nWINEDLLOVERRIDES=\"lsteamclient=d;KRSDKExternal.exe=d;jsproxy=n,b\"".to_string(),
            launch_args: String::new(),
            builtin: true,
        },
        EnvPreset {
            id: "zzz".to_string(),
            name: "Zenless Zone Zero (Linux / UMU)".to_string(),
            game_id: Some("zzz".to_string()),
            description: "Preset environment standar Zenless Zone Zero via umu-run.".to_string(),
            env_vars: "GAMEID=umu-zzz\nSTORE=none".to_string(),
            launch_args: String::new(),
            builtin: true,
        },
        EnvPreset {
            id: "endfield".to_string(),
            name: "Arknights: Endfield (Linux / UMU)".to_string(),
            game_id: Some("endfield".to_string()),
            description: "Preset environment standar Arknights: Endfield via umu-run.".to_string(),
            env_vars: "GAMEID=umu-endfield\nSTORE=none".to_string(),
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
            // Upgrade built-in wuwa/hsr presets from earlier seeds
            let mut upgraded = false;
            if let Some(wuwa) = presets.iter_mut().find(|p| p.id == "wuwa" && p.builtin)
                && wuwa.launch_args.trim().is_empty()
            {
                wuwa.launch_args = "-krqlv=hd -SkipSplash".to_string();
                upgraded = true;
            }
            if let Some(hsr) = presets.iter_mut().find(|p| p.id == "hsr" && p.builtin)
                && !hsr.env_vars.contains("STUB_WINTRUST=1")
            {
                hsr.name = "Honkai: Star Rail (Linux / DW-Proton)".to_string();
                hsr.description = "Mengaktifkan STUB_WINTRUST=1, BLOCK_FIRST_REQ=1, SteamOS=1, dan WINEDLLOVERRIDES sesuai third-party launcher untuk DW-Proton.".to_string();
                hsr.env_vars = "STUB_WINTRUST=1\nBLOCK_FIRST_REQ=1\nPROTONFIXES_DISABLE=1\nSteamOS=1\nGAMEID=umu-default\nSTORE=none\nWINEDLLOVERRIDES=\"lsteamclient=d;KRSDKExternal.exe=d;jsproxy=n,b\"".to_string();
                upgraded = true;
            }
            if upgraded {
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

        // Matches WuWa by game_id
        let wuwa = resolve_preset(&presets, "wuwa", None).expect("wuwa preset");
        assert_eq!(wuwa.id, "wuwa");
        assert!(wuwa.launch_args.contains("-krqlv=hd"));
        assert!(wuwa.env_vars.contains("GAMEID=umu-3513350"));

        // Unknown game falls back to universal-default
        let fallback = resolve_preset(&presets, "unknown_game", None).expect("universal fallback");
        assert_eq!(fallback.id, "universal-default");

        // Explicit manual preset overrides game detection
        let manual = resolve_preset(&presets, "unknown_game", Some("wuwa")).expect("manual preset");
        assert_eq!(manual.id, "wuwa");
    }
}
