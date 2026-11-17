//! Stable game manifest configuration, built-in seeds for 4 Global titles, and HTTPS JSON repository merging.

use std::collections::HashMap;

use hyperx_domain::{BackendError, GameManifestSpec, ManifestProviderKind, RepoEntry};
use serde::{Deserialize, Serialize};

/// Serializable mirror of [`GameManifestSpec`] persisted inside `config.json` repositories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerializedManifestSpec {
    pub game_id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub banner_url: Option<String>,
    /// `"hoyoverse_sophon"` or `"kuro_cdn"`.
    pub provider: String,
    pub global_app_id: String,
    #[serde(default)]
    pub launcher_id: Option<String>,
    pub endpoint_url: String,
    #[serde(default)]
    pub secondary_endpoint_url: Option<String>,
    #[serde(default)]
    pub media_endpoint_url: Option<String>,
    #[serde(default)]
    pub extra_id: Option<String>,
    pub executable_rel_path: String,
    #[serde(default)]
    pub default_preset_id: String,
    #[serde(default)]
    pub minimal_components: Vec<String>,
    #[serde(default)]
    pub exclude_prefixes: Vec<String>,
    #[serde(default)]
    pub version_marker_file: Option<String>,
    #[serde(default)]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub pack_index_urls: Vec<String>,
    #[serde(default)]
    pub media_image_url: Option<String>,
    #[serde(default)]
    pub media_video_url: Option<String>,
}

impl From<GameManifestSpec> for SerializedManifestSpec {
    fn from(s: GameManifestSpec) -> Self {
        Self {
            game_id: s.game_id,
            title: s.title,
            description: s.description,
            icon_url: s.icon_url,
            banner_url: s.banner_url,
            provider: match s.provider {
                ManifestProviderKind::HoyoverseSophon => "hoyoverse_sophon".to_string(),
                ManifestProviderKind::KuroCdn => "kuro_cdn".to_string(),
            },
            global_app_id: s.global_app_id,
            launcher_id: s.launcher_id,
            endpoint_url: s.endpoint_url,
            secondary_endpoint_url: s.secondary_endpoint_url,
            media_endpoint_url: s.media_endpoint_url,
            extra_id: s.extra_id,
            executable_rel_path: s.executable_rel_path,
            default_preset_id: s.default_preset_id,
            minimal_components: s.minimal_components,
            exclude_prefixes: s.exclude_prefixes,
            version_marker_file: s.version_marker_file,
            latest_version: s.latest_version,
            pack_index_urls: s.pack_index_urls,
            media_image_url: s.media_image_url,
            media_video_url: s.media_video_url,
        }
    }
}

impl TryFrom<SerializedManifestSpec> for GameManifestSpec {
    type Error = BackendError;

    fn try_from(s: SerializedManifestSpec) -> Result<Self, Self::Error> {
        let provider = match s.provider.trim().to_ascii_lowercase().as_str() {
            "hoyoverse_sophon" | "hoyoverse" | "sophon" => ManifestProviderKind::HoyoverseSophon,
            "kuro_cdn" | "kuro" => ManifestProviderKind::KuroCdn,
            other => {
                return Err(BackendError::Validation(format!(
                    "Unsupported manifest provider '{other}' for game '{}'",
                    s.game_id
                )))
            }
        };
        Ok(Self {
            game_id: s.game_id,
            title: s.title,
            description: s.description,
            icon_url: s.icon_url,
            banner_url: s.banner_url,
            provider,
            global_app_id: s.global_app_id,
            launcher_id: s.launcher_id,
            endpoint_url: s.endpoint_url,
            secondary_endpoint_url: s.secondary_endpoint_url,
            media_endpoint_url: s.media_endpoint_url,
            extra_id: s.extra_id,
            executable_rel_path: s.executable_rel_path,
            default_preset_id: if s.default_preset_id.trim().is_empty() {
                "universal-default".to_string()
            } else {
                s.default_preset_id
            },
            minimal_components: s.minimal_components,
            exclude_prefixes: s.exclude_prefixes,
            version_marker_file: s.version_marker_file,
            latest_version: s.latest_version,
            pack_index_urls: s.pack_index_urls,
            media_image_url: s.media_image_url,
            media_video_url: s.media_video_url,
        })
    }
}

/// Persisted external manifest repository entry with cached specs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedRepoSpec {
    pub id: String,
    pub name: String,
    pub url: String,
    pub branch: String,
    pub enabled: bool,
    #[serde(default)]
    pub manifests: Vec<SerializedManifestSpec>,
}

impl PersistedRepoSpec {
    pub fn to_domain(&self) -> RepoEntry {
        RepoEntry {
            id: self.id.clone(),
            name: self.name.clone(),
            url: self.url.clone(),
            branch: self.branch.clone(),
            enabled: self.enabled,
            game_count: self.manifests.len(),
        }
    }
}

/// Resolved HTTPS URL for fetching a JSON manifest repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRepoUrl {
    pub original_url: String,
    pub branch: String,
    pub fetch_url: String,
}

/// Validates repository URL and resolves GitHub repository shortcuts to raw HTTPS `manifest.json`.
pub fn validate_repo_manifest_url(
    url: &str,
    branch: Option<&str>,
) -> Result<ResolvedRepoUrl, BackendError> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(BackendError::Validation(
            "Repository URL cannot be empty".to_string(),
        ));
    }
    if trimmed.starts_with("git@") {
        return Err(BackendError::Validation(
            "SSH git@ URLs are not supported; provide an HTTPS manifest JSON URL".to_string(),
        ));
    }

    let is_local_test_http = trimmed.starts_with("http://127.0.0.1")
        || trimmed.starts_with("http://localhost");
    if !trimmed.starts_with("https://") && !is_local_test_http {
        return Err(BackendError::Validation(
            "Repository URL must use https://".to_string(),
        ));
    }

    let branch_clean = branch
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .unwrap_or("main")
        .to_string();

    let fetch_url = if let Some(rest) = trimmed.strip_prefix("https://github.com/")
        && !trimmed.ends_with(".json")
    {
        let parts: Vec<&str> = rest
            .trim_end_matches(".git")
            .trim_end_matches('/')
            .split('/')
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() == 2 {
            format!(
                "https://raw.githubusercontent.com/{}/{}/{}/manifest.json",
                parts[0], parts[1], branch_clean
            )
        } else {
            trimmed.to_string()
        }
    } else {
        trimmed.to_string()
    };

    Ok(ResolvedRepoUrl {
        original_url: trimmed.to_string(),
        branch: branch_clean,
        fetch_url,
    })
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RemoteRepoPayload {
    List(Vec<SerializedManifestSpec>),
    Wrapped {
        #[serde(default)]
        name: Option<String>,
        manifests: Vec<SerializedManifestSpec>,
    },
}

/// Fetches and parses a remote JSON manifest repository over HTTPS.
pub async fn fetch_remote_manifest_repo(
    http: &reqwest::Client,
    url: &str,
    branch: Option<&str>,
) -> Result<(ResolvedRepoUrl, Option<String>, Vec<SerializedManifestSpec>), BackendError> {
    let resolved = validate_repo_manifest_url(url, branch)?;
    let resp = http
        .get(&resolved.fetch_url)
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Failed to fetch repository: {e}")))?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "Repository fetch failed with HTTP {}",
            resp.status()
        )));
    }

    let payload: RemoteRepoPayload = resp
        .json()
        .await
        .map_err(|e| BackendError::Validation(format!("Invalid manifest repository JSON: {e}")))?;

    let (repo_name, manifests) = match payload {
        RemoteRepoPayload::List(list) => (None, list),
        RemoteRepoPayload::Wrapped { name, manifests } => (name, manifests),
    };

    if manifests.is_empty() {
        return Err(BackendError::Validation(
            "Manifest repository contains no game entries".to_string(),
        ));
    }

    // Validate all entries convert cleanly
    for entry in &manifests {
        let _ = GameManifestSpec::try_from(entry.clone())?;
    }

    Ok((resolved, repo_name, manifests))
}

/// Built-in stable manifest specifications for the 4 supported Global server titles.
pub fn builtin_game_manifests() -> Vec<GameManifestSpec> {
    const HOYO_BRANCHES_BASE: &str =
        "https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getGameBranches";
    const HOYO_SOPHON_BUILD: &str =
        "https://sg-public-api.hoyoverse.com/downloader/sophon_chunk/api/getBuild";
    const HOYO_MEDIA_API: &str =
        "https://sg-hyp-api.hoyoverse.com/hyp/hyp-connect/api/getAllGameBasicInfo";
    const HOYO_LAUNCHER_ID: &str = "VYTpXlbWo8";

    vec![
        GameManifestSpec {
            game_id: "genshin".into(),
            title: "Genshin Impact".into(),
            description: None,
            icon_url: None,
            banner_url: None,
            provider: ManifestProviderKind::HoyoverseSophon,
            global_app_id: "gopR6Cufr3".into(),
            launcher_id: Some(HOYO_LAUNCHER_ID.into()),
            endpoint_url: HOYO_BRANCHES_BASE.into(),
            secondary_endpoint_url: Some(HOYO_SOPHON_BUILD.into()),
            media_endpoint_url: Some(HOYO_MEDIA_API.into()),
            extra_id: Some("main".into()),
            executable_rel_path: "GenshinImpact.exe".into(),
            default_preset_id: "genshin".into(),
            minimal_components: vec!["game".into()],
            exclude_prefixes: Vec::new(),
            version_marker_file: Some("config.ini".into()),
            latest_version: None,
            pack_index_urls: Vec::new(),
            media_image_url: None,
            media_video_url: None,
        },
        GameManifestSpec {
            game_id: "hsr".into(),
            title: "Honkai: Star Rail".into(),
            description: None,
            icon_url: None,
            banner_url: None,
            provider: ManifestProviderKind::HoyoverseSophon,
            global_app_id: "4ziysqXOQ8".into(),
            launcher_id: Some(HOYO_LAUNCHER_ID.into()),
            endpoint_url: HOYO_BRANCHES_BASE.into(),
            secondary_endpoint_url: Some(HOYO_SOPHON_BUILD.into()),
            media_endpoint_url: Some(HOYO_MEDIA_API.into()),
            extra_id: Some("main".into()),
            executable_rel_path: "StarRail.exe".into(),
            default_preset_id: "hsr".into(),
            minimal_components: vec!["game".into()],
            exclude_prefixes: Vec::new(),
            version_marker_file: Some("config.ini".into()),
            latest_version: None,
            pack_index_urls: Vec::new(),
            media_image_url: None,
            media_video_url: None,
        },
        GameManifestSpec {
            game_id: "zzz".into(),
            title: "Zenless Zone Zero".into(),
            description: None,
            icon_url: None,
            banner_url: None,
            provider: ManifestProviderKind::HoyoverseSophon,
            global_app_id: "U5hbdsT9W7".into(),
            launcher_id: Some(HOYO_LAUNCHER_ID.into()),
            endpoint_url: HOYO_BRANCHES_BASE.into(),
            secondary_endpoint_url: Some(HOYO_SOPHON_BUILD.into()),
            media_endpoint_url: Some(HOYO_MEDIA_API.into()),
            extra_id: Some("main".into()),
            executable_rel_path: "ZenlessZoneZero.exe".into(),
            default_preset_id: "zzz".into(),
            minimal_components: vec!["game".into()],
            exclude_prefixes: Vec::new(),
            version_marker_file: Some("config.ini".into()),
            latest_version: None,
            pack_index_urls: Vec::new(),
            media_image_url: None,
            media_video_url: None,
        },
        GameManifestSpec {
            game_id: "wuwa".into(),
            title: "Wuthering Waves".into(),
            description: None,
            icon_url: None,
            banner_url: None,
            provider: ManifestProviderKind::KuroCdn,
            global_app_id: "G153".into(),
            launcher_id: None,
            endpoint_url: "https://hw-pcdownload-aws.aki-game.net/launcher/game/G153/50004/3.8.0/e79ed48f23f548028517adf8749ba73d/zip".into(),
            secondary_endpoint_url: Some("https://prod-alicdn-gamestarter.kurogame.com/launcher/game/G153/50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c/index.json".into()),
            media_endpoint_url: Some("https://prod-alicdn-gamestarter.kurogame.com/launcher/launcher/50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c/G153/index.json".into()),
            extra_id: Some("50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c".into()),
            executable_rel_path: "Client/Binaries/Win64/Client-Win64-Shipping.exe".into(),
            default_preset_id: "wuwa".into(),
            minimal_components: Vec::new(),
            exclude_prefixes: Vec::new(),
            version_marker_file: None,
            latest_version: Some("3.8.0".into()),
            pack_index_urls: vec![
                "https://hw-pcdownload-aws.aki-game.net/launcher/game/G153/50004/3.8.0/e79ed48f23f548028517adf8749ba73d/common/indexFile.json".into(),
                "https://hw-pcdownload-aws.aki-game.net/launcher/game/G153/50004/3.8.0/e79ed48f23f548028517adf8749ba73d/hd/indexFile.json".into(),
            ],
            media_image_url: Some("https://hw-pcdownload-qcloud.aki-game.net/launcher/game/50019/G153/steam/assets/background/20261106/bbaf7234687942a09b65cd69a2667ce6.webp".into()),
            media_video_url: Some("https://hw-pcdownload-qcloud.aki-game.net/launcher/game/50019/G153/steam/assets/background/20261106/ff0934ed0155490ebee95201b758e07a.mp4".into()),
        },
    ]
}

/// Merged view of built-in and enabled repository game manifests.
#[derive(Debug, Clone, Default)]
pub struct GameManifestRegistry {
    specs: HashMap<String, GameManifestSpec>,
    order: Vec<String>,
}

impl GameManifestRegistry {
    pub fn from_builtin() -> Self {
        Self::merge_repositories(&[])
    }

    pub fn merge_repositories(repos: &[PersistedRepoSpec]) -> Self {
        let mut reg = Self::default();
        for spec in builtin_game_manifests() {
            reg.insert(spec);
        }
        for repo in repos.iter().filter(|r| r.enabled) {
            for raw in &repo.manifests {
                if let Ok(spec) = GameManifestSpec::try_from(raw.clone()) {
                    reg.insert(spec);
                }
            }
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
