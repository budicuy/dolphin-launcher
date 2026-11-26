//! Stable game manifest configuration and built-in seeds for 4 Global titles.

use std::collections::HashMap;

use hyperx_domain::{BackendError, GameManifestSpec, ManifestProviderKind};
use serde::{Deserialize, Serialize};

const EMBEDDED_GAME_FILES: &[(&str, &str)] = &[
    ("genshin.json", include_str!("../../../manifests/genshin.json")),
    ("hsr.json", include_str!("../../../manifests/hsr.json")),
    ("zzz.json", include_str!("../../../manifests/zzz.json")),
    ("wuwa.json", include_str!("../../../manifests/wuwa.json")),
];

/// Optional media URLs inside a simple local `<game>.json` manifest file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct LocalManifestMedia {
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub video: Option<String>,
}

/// Simple, human-editable local JSON manifest format stored in `manifests/<game>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LocalManifestFile {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    /// `"sophon"` or `"kuro"`.
    pub provider: String,
    pub app_id: String,
    #[serde(default)]
    pub launcher_id: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    pub executable: String,
    #[serde(default)]
    pub preset: String,
    pub endpoint: String,
    #[serde(default)]
    pub sophon_build: Option<String>,
    #[serde(default)]
    pub media_api: Option<String>,
    #[serde(default)]
    pub version_file: Option<String>,
    #[serde(default)]
    pub minimal_components: Vec<String>,
    #[serde(default)]
    pub packs: Vec<String>,
    #[serde(default)]
    pub media: Option<LocalManifestMedia>,
}

impl TryFrom<LocalManifestFile> for GameManifestSpec {
    type Error = BackendError;

    fn try_from(m: LocalManifestFile) -> Result<Self, Self::Error> {
        let provider = match m.provider.trim().to_ascii_lowercase().as_str() {
            "hoyoverse_sophon" | "hoyoverse" | "sophon" => ManifestProviderKind::HoyoverseSophon,
            "kuro_cdn" | "kuro" => ManifestProviderKind::KuroCdn,
            other => {
                return Err(BackendError::Validation(format!(
                    "Unsupported manifest provider '{other}' for game '{}'",
                    m.id
                )))
            }
        };
        let (media_image_url, media_video_url) = match m.media {
            Some(media) => (media.image, media.video),
            None => (None, None),
        };
        let preset_id = if m.preset.trim().is_empty() {
            m.id.clone()
        } else {
            m.preset
        };
        Ok(Self {
            game_id: m.id,
            title: m.title,
            description: m.description,
            icon_url: None,
            provider,
            global_app_id: m.app_id,
            launcher_id: m.launcher_id,
            endpoint_url: m.endpoint,
            secondary_endpoint_url: m.sophon_build,
            media_endpoint_url: m.media_api,
            extra_id: m.branch,
            executable_rel_path: m.executable,
            default_preset_id: preset_id,
            minimal_components: m.minimal_components,
            exclude_prefixes: Vec::new(),
            version_marker_file: m.version_file,
            latest_version: m.version,
            pack_index_urls: m.packs,
            media_image_url,
            media_video_url,
        })
    }
}

/// Loads the built-in game manifests directly from the embedded `manifests/*.json` files.
pub fn builtin_game_manifests() -> Vec<GameManifestSpec> {
    EMBEDDED_GAME_FILES
        .iter()
        .filter_map(|(_, raw)| serde_json::from_str::<LocalManifestFile>(raw).ok())
        .filter_map(|m| GameManifestSpec::try_from(m).ok())
        .collect()
}

/// Registry of built-in and local directory game manifests.
#[derive(Debug, Clone, Default)]
pub struct GameManifestRegistry {
    specs: HashMap<String, GameManifestSpec>,
    order: Vec<String>,
}

impl GameManifestRegistry {
    pub fn from_builtin() -> Self {
        let mut reg = Self::default();
        for spec in builtin_game_manifests() {
            reg.insert(spec);
        }
        reg
    }

    pub fn from_specs(specs: Vec<GameManifestSpec>) -> Self {
        let mut reg = Self::default();
        for spec in specs {
            reg.insert(spec);
        }
        reg
    }

    fn insert(&mut self, spec: GameManifestSpec) {
        if !self.specs.contains_key(&spec.game_id) {
            self.order.push(spec.game_id.clone());
        }
        self.specs.insert(spec.game_id.clone(), spec);
    }

    pub fn get(&self, game_id: &str) -> Option<&GameManifestSpec> {
        self.specs.get(game_id)
    }

    pub fn all(&self) -> Vec<&GameManifestSpec> {
        self.order
            .iter()
            .filter_map(|id| self.specs.get(id))
            .collect()
    }
}
