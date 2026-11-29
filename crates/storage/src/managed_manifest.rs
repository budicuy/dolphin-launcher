//! Per-installation Dolphin managed manifest persistence (`.dolphin-manifest.json`).

use std::collections::HashMap;
use std::path::Path;

use dolphin_domain::BackendError;
use serde::{Deserialize, Serialize};

use crate::fs_ops::atomic_write_bytes;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DolphinManagedManifest {
    pub game_id: String,
    pub version: String,
    #[serde(default)]
    pub selected_components: Vec<String>,
    #[serde(default)]
    pub managed_files: Vec<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub file_sizes: HashMap<String, u64>,
}

pub fn load_managed_manifest(install_dir: &Path) -> Option<DolphinManagedManifest> {
    let raw = std::fs::read_to_string(install_dir.join(".dolphin-manifest.json")).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_managed_manifest(
    install_dir: &Path,
    manifest: &DolphinManagedManifest,
) -> Result<(), BackendError> {
    let manifest_bytes =
        serde_json::to_vec_pretty(manifest).map_err(|e| BackendError::Io(e.to_string()))?;
    atomic_write_bytes(&install_dir.join(".dolphin-manifest.json"), &manifest_bytes)
        .map_err(|e| BackendError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn managed_manifest_save_and_load_roundtrip() {
        let tmp = tempdir().unwrap();
        let manifest = DolphinManagedManifest {
            game_id: "wuwa".into(),
            version: "2.3.0".into(),
            selected_components: vec!["en-us".into(), "ja-jp".into()],
            managed_files: vec!["Client/Binaries/Win64/Client-Win64-Shipping.exe".into()],
            file_sizes: HashMap::new(),
        };

        save_managed_manifest(tmp.path(), &manifest).expect("save_managed_manifest");
        assert!(tmp.path().join(".dolphin-manifest.json").is_file());

        let loaded = load_managed_manifest(tmp.path()).expect("load_managed_manifest");
        assert_eq!(loaded, manifest);
    }

    #[test]
    fn managed_manifest_load_returns_none_when_missing_or_corrupt() {
        let tmp = tempdir().unwrap();
        assert!(load_managed_manifest(tmp.path()).is_none());

        std::fs::write(tmp.path().join(".dolphin-manifest.json"), b"{invalid json")
            .expect("write corrupt manifest");
        assert!(load_managed_manifest(tmp.path()).is_none());
    }

    #[test]
    fn managed_manifest_defaults_omitted_optional_fields() {
        let tmp = tempdir().unwrap();
        std::fs::write(
            tmp.path().join(".dolphin-manifest.json"),
            br#"{"game_id":"genshin","version":"5.5.0"}"#,
        )
        .expect("write minimal manifest");

        let loaded = load_managed_manifest(tmp.path()).expect("load minimal manifest");
        assert_eq!(loaded.game_id, "genshin");
        assert_eq!(loaded.version, "5.5.0");
        assert!(loaded.selected_components.is_empty());
        assert!(loaded.managed_files.is_empty());
        assert!(loaded.file_sizes.is_empty());
    }

    #[test]
    fn managed_manifest_round_trips_file_sizes() {
        let tmp = tempdir().unwrap();
        let mut file_sizes = HashMap::new();
        file_sizes.insert("bin/game.exe".to_string(), 1024);
        let manifest = DolphinManagedManifest {
            game_id: "endfield".to_string(),
            version: "1.0.0".to_string(),
            selected_components: vec![],
            managed_files: vec!["bin/game.exe".to_string()],
            file_sizes,
        };
        save_managed_manifest(tmp.path(), &manifest).expect("save manifest");
        let loaded = load_managed_manifest(tmp.path()).expect("load manifest");
        assert_eq!(loaded, manifest);
        assert_eq!(loaded.file_sizes.get("bin/game.exe"), Some(&1024));
    }
}
