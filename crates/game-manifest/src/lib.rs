//! Stable game manifest configuration and built-in seeds for 4 Global titles.

use std::collections::HashMap;

use dolphin_domain::{
    BackendError, GameManifestSpec, GameOfficialLinks, GameOverviewMetadata, ManifestProviderKind,
};
use serde::{Deserialize, Serialize};

const EMBEDDED_GAME_FILES: &[(&str, &str)] = &[
    ("genshin.json", include_str!("../../../manifests/genshin.json")),
    ("hsr.json", include_str!("../../../manifests/hsr.json")),
    ("zzz.json", include_str!("../../../manifests/zzz.json")),
    ("wuwa.json", include_str!("../../../manifests/wuwa.json")),
    ("hi3.json", include_str!("../../../manifests/hi3.json")),
    ("pgr.json", include_str!("../../../manifests/pgr.json")),
    ("endfield.json", include_str!("../../../manifests/endfield.json")),
    ("nte.json", include_str!("../../../manifests/nte.json")),
];

/// Optional media URLs inside a simple local `<game>.json` manifest file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct LocalManifestMedia {
    #[serde(default)]
    pub image: Option<String>,
}

/// Official external links inside a local `<game>.json` manifest file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct LocalManifestLinks {
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub youtube: Option<String>,
    #[serde(default)]
    pub discord: Option<String>,
    #[serde(default)]
    pub instagram: Option<String>,
}

/// Optional overview metadata inside a local `<game>.json` manifest file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct LocalManifestOverview {
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub latest_update: Option<String>,
    #[serde(default)]
    pub text_languages: Vec<String>,
    #[serde(default)]
    pub audio_languages: Vec<String>,
    #[serde(default)]
    pub links: LocalManifestLinks,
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
    pub fallback_endpoint: Option<String>,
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
    #[serde(default)]
    pub overview: Option<LocalManifestOverview>,
}

impl TryFrom<LocalManifestFile> for GameManifestSpec {
    type Error = BackendError;

    fn try_from(m: LocalManifestFile) -> Result<Self, Self::Error> {
        let provider = match m.provider.trim().to_ascii_lowercase().as_str() {
            "hoyoverse_sophon" | "hoyoverse" | "sophon" => ManifestProviderKind::HoyoverseSophon,
            "kuro_cdn" | "kuro" => ManifestProviderKind::KuroCdn,
            "gryphline" | "gryphline_cdn" => ManifestProviderKind::GryphlineCdn,
            "perfectworld" | "perfect_world" | "pw_sdk" => ManifestProviderKind::PerfectWorldCdn,
            other => {
                return Err(BackendError::Validation(format!(
                    "Unsupported manifest provider '{other}' for game '{}'",
                    m.id
                )))
            }
        };
        let media_image_url = m.media.and_then(|media| media.image);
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
            secondary_endpoint_url: m.sophon_build.or(m.fallback_endpoint),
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
            overview: match m.overview {
                Some(ov) => GameOverviewMetadata {
                    publisher: ov.publisher,
                    release_date: ov.release_date,
                    latest_update: ov.latest_update,
                    text_languages: ov.text_languages,
                    audio_languages: ov.audio_languages,
                    links: GameOfficialLinks {
                        website: ov.links.website,
                        youtube: ov.links.youtube,
                        discord: ov.links.discord,
                        instagram: ov.links.instagram,
                    },
                },
                None => GameOverviewMetadata::default(),
            },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builtin_manifests_include_overview_metadata() {
        let manifests = builtin_game_manifests();
        for id in ["genshin", "hsr", "zzz", "wuwa"] {
            let spec = manifests
                .iter()
                .find(|m| m.game_id == id)
                .unwrap_or_else(|| panic!("missing builtin manifest for {id}"));
            assert!(
                spec.overview.publisher.is_some(),
                "{id} missing overview.publisher"
            );
            assert!(
                spec.overview.release_date.is_some(),
                "{id} missing overview.release_date"
            );
            assert!(
                !spec.overview.text_languages.is_empty(),
                "{id} missing overview.text_languages"
            );
            assert!(
                !spec.overview.audio_languages.is_empty(),
                "{id} missing overview.audio_languages"
            );
            assert!(
                spec.overview.links.website.is_some(),
                "{id} missing overview.links.website"
            );
        }

        let minimal_json = r#"{
            "id": "custom_test",
            "title": "Custom Test",
            "provider": "sophon",
            "app_id": "test_app",
            "executable": "test.exe",
            "endpoint": "https://example.invalid"
        }"#;
        let parsed: LocalManifestFile =
            serde_json::from_str(minimal_json).expect("minimal manifest without overview");
        let spec = GameManifestSpec::try_from(parsed).expect("try_from minimal manifest");
        assert_eq!(spec.overview, dolphin_domain::GameOverviewMetadata::default());

        // Legacy manifest with extra unknown keys in `media` must still parse cleanly.
        let legacy_media_json = r#"{
            "id": "legacy_test",
            "title": "Legacy Test",
            "provider": "kuro",
            "app_id": "G153",
            "executable": "game.exe",
            "endpoint": "https://example.invalid",
            "media": {
                "image": "https://example.invalid/bg.webp",
                "legacy_extra": "https://example.invalid/old.mp4"
            }
        }"#;
        let legacy_parsed: LocalManifestFile =
            serde_json::from_str(legacy_media_json).expect("legacy manifest with extra media key");
        let legacy_spec =
            GameManifestSpec::try_from(legacy_parsed).expect("try_from legacy manifest");
        assert_eq!(
            legacy_spec.media_image_url.as_deref(),
            Some("https://example.invalid/bg.webp")
        );
    }

    #[test]
    fn parses_gryphline_and_perfectworld_providers_with_fallback_endpoint() {
        let gryphline_json = r#"{
            "id": "endfield",
            "title": "Arknights: Endfield",
            "provider": "gryphline",
            "app_id": "ef_global",
            "executable": "Endfield.exe",
            "endpoint": "https://launcher.gryphline.com/api",
            "fallback_endpoint": "https://fallback.gryphline.com/api"
        }"#;
        let parsed: LocalManifestFile = serde_json::from_str(gryphline_json).unwrap();
        let spec = GameManifestSpec::try_from(parsed).unwrap();
        assert_eq!(spec.provider, ManifestProviderKind::GryphlineCdn);
        assert_eq!(
            spec.secondary_endpoint_url.as_deref(),
            Some("https://fallback.gryphline.com/api")
        );

        let pw_json = r#"{
            "id": "nte",
            "title": "Neverness to Everness",
            "provider": "perfectworld",
            "app_id": "nte_global",
            "executable": "NTE.exe",
            "endpoint": "https://pw.example.invalid/config.xml"
        }"#;
        let parsed_pw: LocalManifestFile = serde_json::from_str(pw_json).unwrap();
        let spec_pw = GameManifestSpec::try_from(parsed_pw).unwrap();
        assert_eq!(spec_pw.provider, ManifestProviderKind::PerfectWorldCdn);
    }
}
