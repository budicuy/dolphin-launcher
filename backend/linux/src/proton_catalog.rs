//! Indexer, ETag cache, and local disk scanner for 4 official Proton runner sources.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use serde::{Deserialize, Serialize};

use hyperx_domain::{BackendError, ConnectivityStatus, RunnerGroup, RunnerVersion};
use crate::fs_ops::atomic_write_bytes;
use crate::paths::LinuxBackendConfig;

/// Official Proton distribution sources indexed by HyperX launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProtonSourceKind {
    UmuProton,
    ProtonGe,
    ProtonCachyOs,
    DwProton,
}

impl ProtonSourceKind {
    /// Canonical ordering of the 4 mandatory Proton sources.
    pub const ALL: [ProtonSourceKind; 4] = [
        ProtonSourceKind::UmuProton,
        ProtonSourceKind::ProtonGe,
        ProtonSourceKind::ProtonCachyOs,
        ProtonSourceKind::DwProton,
    ];

    /// Returns the UI group directory name and header label for this source.
    pub fn group_name(&self) -> &'static str {
        match self {
            Self::UmuProton => "UMU-Proton",
            Self::ProtonGe => "Proton-GE",
            Self::ProtonCachyOs => "Proton-CachyOS",
            Self::DwProton => "DW-Proton",
        }
    }

    /// Descriptive text shown in the UI for this runner family.
    pub fn description(&self) -> &'static str {
        match self {
            Self::UmuProton => "Open Wine Components UMU Proton builds",
            Self::ProtonGe => "GloriousEggroll Proton GE Custom builds",
            Self::ProtonCachyOs => "CachyOS optimized Proton SLR builds",
            Self::DwProton => "Dawn Winery DW-Proton builds",
        }
    }
}

/// Archive format of the runner package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArchiveKind {
    TarGz,
    TarXz,
}

/// Metadata describing a downloadable Proton runner release artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerArtifactMeta {
    pub group: String,
    pub version: String,
    pub download_url: String,
    pub checksum_url: Option<String>,
    pub sha256_hex: Option<String>,
    pub archive_ext: ArchiveKind,
}

/// Single cached source entry containing HTTP ETag and indexed artifact list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SourceCacheEntry {
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub fetched_at_secs: u64,
    #[serde(default)]
    pub artifacts: Vec<RunnerArtifactMeta>,
}

/// Persistent cache model stored at `<cache_dir>/proton_releases.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProtonCatalogCache {
    #[serde(default)]
    pub sources: HashMap<String, SourceCacheEntry>,
    #[serde(default)]
    pub last_updated_secs: u64,
}

impl ProtonCatalogCache {
    /// Loads cached release metadata from disk.
    pub fn load_from_file(path: &Path) -> io::Result<Self> {
        let bytes = fs::read(path)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// Atomically persists catalog cache to disk.
    pub fn save_to_file(&self, path: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        atomic_write_bytes(path, &bytes)
    }
}

#[derive(Debug, Clone, Deserialize)]
struct RawRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

fn is_checksum_or_meta_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".sha256sum")
        || lower.ends_with(".sha512sum")
        || lower.ends_with(".sha256")
        || lower.ends_with(".sha512")
        || lower.ends_with(".md5")
        || lower.ends_with(".txt")
        || lower.ends_with(".json")
        || lower.ends_with(".sig")
        || lower.ends_with(".asc")
}

fn is_cachyos_target_asset(name: &str) -> bool {
    let lower = name.to_lowercase();
    let is_archive = lower.ends_with(".tar.xz") || lower.ends_with(".tar.gz");
    if !is_archive {
        return false;
    }
    let has_slr = lower.contains("slr");
    let has_x86_64 = lower.contains("x86_64");
    let is_arm = lower.contains("arm64") || lower.contains("aarch64");

    let is_microarch = |token: &str| {
        if let Some(pos) = lower.find(token) {
            let after = &lower[pos + token.len()..];
            let is_version = after.starts_with(|c: char| c.is_ascii_digit())
                || (after.starts_with('.') && after[1..].starts_with(|c: char| c.is_ascii_digit()));
            !is_version
        } else {
            false
        }
    };

    let is_v3_or_higher = is_microarch("_v3")
        || is_microarch("-v3")
        || is_microarch("x86_64_v3")
        || is_microarch("_v4")
        || is_microarch("-v4")
        || is_microarch("x86_64_v4");
    has_slr && has_x86_64 && !is_arm && !is_v3_or_higher
}

fn select_checksum_asset<'a>(
    assets: &'a [RawAsset],
    archive_name: &str,
) -> Option<&'a RawAsset> {
    let archive_stem = archive_name
        .strip_suffix(".tar.gz")
        .or_else(|| archive_name.strip_suffix(".tar.xz"))
        .unwrap_or(archive_name);

    assets
        .iter()
        .find(|a| {
            (a.name.contains(archive_name) || a.name.starts_with(archive_stem))
                && is_checksum_or_meta_file(&a.name)
        })
        .or_else(|| {
            assets.iter().find(|a| {
                a.name.ends_with(".sha512sum") || a.name.ends_with(".sha256sum")
            })
        })
}

fn parse_release_meta(source: ProtonSourceKind, release: &RawRelease) -> Option<RunnerArtifactMeta> {
    let version = if !release.tag_name.trim().is_empty() {
        release.tag_name.trim().to_string()
    } else {
        let name = release.name.as_deref()?;
        if !name.trim().is_empty() {
            name.trim().to_string()
        } else {
            return None;
        }
    };

    let (archive_asset, checksum_asset) = match source {
        ProtonSourceKind::UmuProton => {
            let archive = release
                .assets
                .iter()
                .filter(|a| !is_checksum_or_meta_file(&a.name))
                .filter(|a| !a.name.contains("arm64") && !a.name.contains("aarch64"))
                .filter(|a| a.name.ends_with(".tar.gz") || a.name.ends_with(".tar.xz"))
                .max_by_key(|a| if a.name.contains("x86_64") { 2 } else { 1 })?;
            let checksum = select_checksum_asset(&release.assets, &archive.name);
            (archive, checksum)
        }
        ProtonSourceKind::ProtonGe => {
            let archive = release
                .assets
                .iter()
                .filter(|a| !is_checksum_or_meta_file(&a.name))
                .filter(|a| a.name.ends_with(".tar.gz") || a.name.ends_with(".tar.xz"))
                .max_by_key(|a| {
                    if a.name.starts_with("GE-Proton") {
                        3
                    } else if a.name.contains("Proton") {
                        2
                    } else {
                        1
                    }
                })?;
            let checksum = select_checksum_asset(&release.assets, &archive.name);
            (archive, checksum)
        }
        ProtonSourceKind::ProtonCachyOs => {
            let archive = release
                .assets
                .iter()
                .find(|a| is_cachyos_target_asset(&a.name))?;
            let checksum = select_checksum_asset(&release.assets, &archive.name);
            (archive, checksum)
        }
        ProtonSourceKind::DwProton => {
            let archive = release
                .assets
                .iter()
                .filter(|a| !is_checksum_or_meta_file(&a.name))
                .filter(|a| !a.name.contains("arm64") && !a.name.contains("aarch64"))
                .filter(|a| a.name.ends_with(".tar.xz") || a.name.ends_with(".tar.gz"))
                .max_by_key(|a| if a.name.contains("x86_64") { 2 } else { 1 })?;
            let checksum = select_checksum_asset(&release.assets, &archive.name);
            (archive, checksum)
        }
    };

    let archive_ext = if archive_asset.name.ends_with(".tar.gz") {
        ArchiveKind::TarGz
    } else if archive_asset.name.ends_with(".tar.xz") {
        ArchiveKind::TarXz
    } else {
        return None;
    };

    let sha256_hex = archive_asset.digest.as_ref().and_then(|d| {
        if let Some(stripped) = d.strip_prefix("sha256:") {
            Some(stripped.trim().to_string())
        } else if d.len() == 64 && d.chars().all(|c| c.is_ascii_hexdigit()) {
            Some(d.trim().to_string())
        } else {
            None
        }
    });

    Some(RunnerArtifactMeta {
        group: source.group_name().to_string(),
        version,
        download_url: archive_asset.browser_download_url.clone(),
        checksum_url: checksum_asset.map(|a| a.browser_download_url.clone()),
        sha256_hex,
        archive_ext,
    })
}

enum FetchOutcome {
    Success(Option<String>, Vec<RunnerArtifactMeta>),
    NotModified,
    RateLimited,
    NetworkError,
    OtherError,
}

/// Service managing remote Proton indexing, conditional ETag caching, and disk runner discovery.
#[derive(Clone)]
pub struct ProtonCatalogService {
    config: LinuxBackendConfig,
    http: reqwest::Client,
    lock: Arc<tokio::sync::Mutex<()>>,
}

impl ProtonCatalogService {
    /// Constructs a catalog service instance with the provided configuration and HTTP client.
    pub fn new(config: LinuxBackendConfig, http: reqwest::Client) -> Self {
        Self {
            config,
            http,
            lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    /// Constructs a catalog service with standard runtime HTTP client.
    pub fn from_config(config: LinuxBackendConfig) -> Self {
        Self::new(config, crate::runtime::default_http_client())
    }

    /// Canonical path to the cache file `<cache_dir>/proton_releases.json`.
    pub fn cache_path(&self) -> PathBuf {
        self.config.dirs.cache_dir.join("proton_releases.json")
    }

    /// Loads cached release groups immediately from disk and merges with installed local runners.
    ///
    /// Guaranteed non-blocking and safe for immediate UI rendering upon launcher startup.
    pub fn load_cached_with_disk(&self) -> (Vec<RunnerGroup>, HashMap<String, RunnerArtifactMeta>) {
        let cache = ProtonCatalogCache::load_from_file(&self.cache_path()).unwrap_or_default();
        self.build_groups_with_disk(&cache)
    }

    async fn fetch_source(
        &self,
        source: ProtonSourceKind,
        url: &str,
        etag: Option<&str>,
    ) -> FetchOutcome {
        let mut req = self
            .http
            .get(url)
            .header("Accept", "application/vnd.github+json, application/json");
        if let Some(etag_val) = etag {
            req = req.header("If-None-Match", etag_val);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(_) => return FetchOutcome::NetworkError,
        };

        let status = resp.status();
        if status == reqwest::StatusCode::NOT_MODIFIED {
            return FetchOutcome::NotModified;
        }
        if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return FetchOutcome::RateLimited;
        }
        if !status.is_success() {
            return FetchOutcome::OtherError;
        }

        let new_etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|h| h.to_str().ok())
            .map(|s| s.to_string());

        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(_) => return FetchOutcome::NetworkError,
        };

        let raw_releases: Vec<RawRelease> = if let Ok(list) = serde_json::from_slice(&bytes) {
            list
        } else if let Ok(single) = serde_json::from_slice::<RawRelease>(&bytes) {
            vec![single]
        } else {
            return FetchOutcome::OtherError;
        };

        let mut artifacts = Vec::new();
        for rel in &raw_releases {
            if let Some(meta) = parse_release_meta(source, rel) {
                artifacts.push(meta);
            }
        }

        FetchOutcome::Success(new_etag, artifacts)
    }

    /// Refreshes releases from the 4 remote upstream sources using conditional HTTP ETags.
    ///
    /// If upstream returns `304 Not Modified`, cached releases are retained.
    /// If upstream returns `403` or encounters offline conditions, returns `ConnectivityStatus::Limited` or
    /// `ConnectivityStatus::Offline` without panicking, retaining any cached data and locally scanned runners.
    pub async fn refresh_remote(
        &self,
        force: bool,
    ) -> Result<(Vec<RunnerGroup>, HashMap<String, RunnerArtifactMeta>, ConnectivityStatus), BackendError> {
        let _guard = self.lock.lock().await;

        let cache_path = self.cache_path();
        let mut cache = ProtonCatalogCache::load_from_file(&cache_path).unwrap_or_default();
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let mut rate_limited = false;
        let mut network_errors = 0usize;
        let mut successes = 0usize;

        for &source in &ProtonSourceKind::ALL {
            let group_name = source.group_name();
            let cached_entry = cache.sources.get(group_name);
            let is_fresh = !force
                && cached_entry.is_some_and(|e| {
                    now_secs.saturating_sub(e.fetched_at_secs) < self.config.runner_cache_ttl.as_secs()
                        && !e.artifacts.is_empty()
                });

            if is_fresh {
                successes += 1;
                continue;
            }

            let cached_etag = cached_entry.and_then(|e| e.etag.clone());

            let fetch_outcome = match source {
                ProtonSourceKind::UmuProton => {
                    self.fetch_source(source, &self.config.umu_proton_releases_url, cached_etag.as_deref()).await
                }
                ProtonSourceKind::ProtonGe => {
                    self.fetch_source(source, &self.config.proton_ge_releases_url, cached_etag.as_deref()).await
                }
                ProtonSourceKind::ProtonCachyOs => {
                    self.fetch_source(source, &self.config.proton_cachyos_releases_url, cached_etag.as_deref()).await
                }
                ProtonSourceKind::DwProton => {
                    let primary = self
                        .fetch_source(source, &self.config.dwproton_releases_url, cached_etag.as_deref())
                        .await;
                    match primary {
                        FetchOutcome::Success(etag, artifacts) => FetchOutcome::Success(etag, artifacts),
                        FetchOutcome::NotModified => FetchOutcome::NotModified,
                        _ => {
                            // Primary Forgejo failed or timed out: automatic fallback to mirror!
                            self.fetch_source(source, &self.config.dwproton_mirror_url, cached_etag.as_deref())
                                .await
                        }
                    }
                }
            };

            match fetch_outcome {
                FetchOutcome::Success(new_etag, artifacts) => {
                    cache.sources.insert(
                        group_name.to_string(),
                        SourceCacheEntry {
                            etag: new_etag,
                            fetched_at_secs: now_secs,
                            artifacts,
                        },
                    );
                    successes += 1;
                }
                FetchOutcome::NotModified => {
                    if let Some(entry) = cache.sources.get_mut(group_name) {
                        entry.fetched_at_secs = now_secs;
                    }
                    successes += 1;
                }
                FetchOutcome::RateLimited => {
                    rate_limited = true;
                }
                FetchOutcome::NetworkError => {
                    network_errors += 1;
                }
                FetchOutcome::OtherError => {}
            }
        }

        cache.last_updated_secs = now_secs;
        let _ = cache.save_to_file(&cache_path);

        let connectivity = if rate_limited {
            ConnectivityStatus::Limited
        } else if successes == ProtonSourceKind::ALL.len() {
            ConnectivityStatus::Online
        } else if network_errors == ProtonSourceKind::ALL.len() {
            ConnectivityStatus::Offline
        } else if network_errors > 0 || successes < ProtonSourceKind::ALL.len() {
            ConnectivityStatus::Limited
        } else {
            ConnectivityStatus::Online
        };

        let (groups, meta_map) = self.build_groups_with_disk(&cache);
        Ok((groups, meta_map, connectivity))
    }

    fn build_groups_with_disk(
        &self,
        cache: &ProtonCatalogCache,
    ) -> (Vec<RunnerGroup>, HashMap<String, RunnerArtifactMeta>) {
        let mut groups = Vec::with_capacity(4);
        let mut meta_map = HashMap::new();

        for &source in &ProtonSourceKind::ALL {
            let group_name = source.group_name();
            let mut versions = Vec::new();
            let mut seen_versions = std::collections::HashSet::new();

            // 1. Populate from catalog cache
            if let Some(entry) = cache.sources.get(group_name) {
                for artifact in &entry.artifacts {
                    if seen_versions.insert(artifact.version.clone()) {
                        versions.push(RunnerVersion {
                            version: artifact.version.clone(),
                            installed: false,
                            downloading: false,
                            progress: 0.0,
                        });
                        meta_map.insert(artifact.version.clone(), artifact.clone());
                    }
                }
            }

            // 2. Scan disk for installed runners in <data_dir>/runners/<group_name>/
            let group_runners_dir = self.config.dirs.runners_dir().join(group_name);
            if let Ok(entries) = fs::read_dir(&group_runners_dir) {
                let mut local_runner_names = Vec::new();
                for entry in entries.filter_map(Result::ok) {
                    let path = entry.path();
                    if path.is_dir()
                        && path.join("proton").exists()
                        && let Some(ver_str) = path.file_name().and_then(|s| s.to_str())
                    {
                        local_runner_names.push(ver_str.to_string());
                    }
                }

                local_runner_names.sort();

                for local_ver in local_runner_names {
                    if let Some(existing) = versions.iter_mut().find(|v| v.version == local_ver) {
                        existing.installed = true;
                        existing.progress = 1.0;
                        existing.downloading = false;
                    } else {
                        seen_versions.insert(local_ver.clone());
                        versions.push(RunnerVersion {
                            version: local_ver,
                            installed: true,
                            downloading: false,
                            progress: 1.0,
                        });
                    }
                }
            }

            groups.push(RunnerGroup {
                name: group_name.to_string(),
                description: source.description().to_string(),
                versions,
            });
        }

        (groups, meta_map)
    }
}
