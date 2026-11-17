//! Stable game manifest configuration, built-in seeds for 4 Global titles, and HTTPS JSON repository merging.

use std::collections::HashMap;
use std::path::Path;

use hyperx_domain::{BackendError, GameManifestSpec, ManifestProviderKind, RepoEntry};
use serde::{Deserialize, Serialize};

const EMBEDDED_INDEX_JSON: &str = include_str!("../../../manifests/index.json");
const EMBEDDED_GAME_FILES: &[(&str, &str)] = &[
    ("genshin.json", include_str!("../../../manifests/genshin.json")),
    ("hsr.json", include_str!("../../../manifests/hsr.json")),
    ("zzz.json", include_str!("../../../manifests/zzz.json")),
    ("wuwa.json", include_str!("../../../manifests/wuwa.json")),
];

/// Simple `manifests/index.json` schema pointing to the user's GitHub raw folder and game JSON files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestIndexFile {
    #[serde(default)]
    pub github_raw_base: String,
    #[serde(default)]
    pub games: Vec<String>,
}

/// Optional media URLs inside a simple local `<game>.json` manifest file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LocalManifestMedia {
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub video: Option<String>,
}

/// Simple, human-editable local JSON manifest format stored in `manifests/<game>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalManifestFile {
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
            banner_url: None,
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

/// Ensures `<data_dir>/manifests/` contains the default `index.json` and per-game `.json` files.
pub fn ensure_local_manifests_seeded(manifests_dir: &Path) -> Result<(), BackendError> {
    std::fs::create_dir_all(manifests_dir)
        .map_err(|e| BackendError::Io(format!("Failed creating manifests dir: {e}")))?;

    let index_path = manifests_dir.join("index.json");
    if !index_path.is_file() {
        std::fs::write(&index_path, EMBEDDED_INDEX_JSON)
            .map_err(|e| BackendError::Io(format!("Failed writing manifests/index.json: {e}")))?;
    }

    for (filename, content) in EMBEDDED_GAME_FILES {
        let target = manifests_dir.join(filename);
        if !target.is_file() {
            std::fs::write(&target, content).map_err(|e| {
                BackendError::Io(format!("Failed writing manifests/{filename}: {e}"))
            })?;
        }
    }
    Ok(())
}

/// Loads all game manifests from `<data_dir>/manifests/` using `index.json` (falling back to embedded JSON).
pub fn load_manifests_from_dir(manifests_dir: &Path) -> Vec<GameManifestSpec> {
    let index_files: Vec<String> = std::fs::read_to_string(manifests_dir.join("index.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<ManifestIndexFile>(&s).ok())
        .map(|idx| idx.games)
        .filter(|g| !g.is_empty())
        .unwrap_or_else(|| {
            EMBEDDED_GAME_FILES
                .iter()
                .map(|(name, _)| (*name).to_string())
                .collect()
        });

    let mut specs = Vec::new();
    for file_name in index_files {
        let safe_name = Path::new(&file_name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&file_name);
        let path = manifests_dir.join(safe_name);
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(parsed) = serde_json::from_str::<LocalManifestFile>(&raw)
            && let Ok(spec) = GameManifestSpec::try_from(parsed)
        {
            specs.push(spec);
        }
    }

    if specs.is_empty() {
        return builtin_game_manifests();
    }
    specs
}

/// Checks `github_raw_base` from local `manifests/index.json` and downloads updated `.json` files
/// into `<data_dir>/manifests/` when changes exist on GitHub.
pub async fn sync_manifests_from_github(
    http: &reqwest::Client,
    manifests_dir: &Path,
) -> Result<Vec<String>, BackendError> {
    let index_path = manifests_dir.join("index.json");
    let local_index_raw = std::fs::read_to_string(&index_path).unwrap_or_else(|_| EMBEDDED_INDEX_JSON.to_string());
    let local_index: ManifestIndexFile = serde_json::from_str(&local_index_raw)
        .map_err(|e| BackendError::Validation(format!("Invalid local manifests/index.json: {e}")))?;

    let base = local_index.github_raw_base.trim().trim_end_matches('/');
    let is_allowed_scheme = base.starts_with("https://") || base.starts_with("http://127.0.0.1");
    if base.is_empty() || base.contains("<YOUR_GITHUB_USER>") || !is_allowed_scheme {
        return Ok(Vec::new());
    }

    let remote_index_url = format!("{base}/index.json");
    let remote_index_raw = http
        .get(&remote_index_url)
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Failed fetching GitHub manifest index: {e}")))?
        .error_for_status()
        .map_err(|e| BackendError::Network(format!("GitHub manifest index HTTP error: {e}")))?
        .text()
        .await
        .map_err(|e| BackendError::Network(format!("Failed reading GitHub manifest index: {e}")))?;

    let remote_index: ManifestIndexFile = serde_json::from_str(&remote_index_raw)
        .map_err(|e| BackendError::Validation(format!("Invalid remote manifests/index.json: {e}")))?;

    let mut updated = Vec::new();
    if remote_index_raw != local_index_raw {
        std::fs::write(&index_path, &remote_index_raw)
            .map_err(|e| BackendError::Io(format!("Failed updating local index.json: {e}")))?;
        updated.push("index.json".to_string());
    }

    for game_file in remote_index.games {
        let Some(safe_name) = Path::new(&game_file).file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !safe_name.ends_with(".json") {
            continue;
        }
        let remote_url = format!("{base}/{safe_name}");
        let resp = http
            .get(&remote_url)
            .send()
            .await
            .map_err(|e| BackendError::Network(format!("Failed fetching {safe_name}: {e}")))?
            .error_for_status()
            .map_err(|e| BackendError::Network(format!("GitHub {safe_name} HTTP error: {e}")))?;
        let remote_raw = resp
            .text()
            .await
            .map_err(|e| BackendError::Network(format!("Failed reading {safe_name}: {e}")))?;

        // Validate JSON schema before writing to local manifests folder
        let parsed: LocalManifestFile = serde_json::from_str(&remote_raw).map_err(|e| {
            BackendError::Validation(format!("Invalid manifest JSON in {safe_name}: {e}"))
        })?;
        let _ = GameManifestSpec::try_from(parsed)?;

        let local_path = manifests_dir.join(safe_name);
        let existing_raw = std::fs::read_to_string(&local_path).unwrap_or_default();
        if existing_raw != remote_raw {
            std::fs::write(&local_path, &remote_raw).map_err(|e| {
                BackendError::Io(format!("Failed updating local manifests/{safe_name}: {e}"))
            })?;
            updated.push(safe_name.to_string());
        }
    }

    Ok(updated)
}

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

/// Loads the built-in game manifests directly from the embedded `manifests/*.json` files.
pub fn builtin_game_manifests() -> Vec<GameManifestSpec> {
    EMBEDDED_GAME_FILES
        .iter()
        .filter_map(|(_, raw)| serde_json::from_str::<LocalManifestFile>(raw).ok())
        .filter_map(|m| GameManifestSpec::try_from(m).ok())
        .collect()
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

    pub fn load_from_dir(manifests_dir: &Path, repos: &[PersistedRepoSpec]) -> Self {
        let mut reg = Self::default();
        for spec in load_manifests_from_dir(manifests_dir) {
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
