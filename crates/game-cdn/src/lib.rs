//! Unified CDN resolver for all supported official game distribution providers.

pub mod endfield_launcher;
pub mod gryphline;
pub mod http;
pub mod kuro;
pub mod patcher_xml0;
pub mod perfectworld;
pub mod perfectworld_launcher;
pub mod sophon;

use std::path::Path;

use dolphin_domain::{
    BackendError, GameManifestSpec, ManifestProviderKind, MediaAssetInfo, OptionalPackageInfo,
};

pub use endfield_launcher::{
    DEFAULT_HGSHIM_MANIFEST_URL, ENDFIELD_BRIDGE_EXE_NAME, ENDFIELD_GAMES_EXE_NAME,
    ENDFIELD_STAMP_FILENAME, EndfieldRuntimeSources, EndfieldRuntimeStamp,
    EndfieldRuntimeSyncOutcome, EndfieldRuntimeSyncReport, HgShimManifest,
    MAX_GAMES_EXE_DOWNLOAD_BYTES, MAX_LAUNCHER_ZIP_PACKAGE_BYTES, is_endfield_runtime_ready,
    parse_hgshim_manifest,
    resolve_hgshim_manifest, sync_endfield_launcher_runtime,
};
pub use perfectworld_launcher::{
    DEFAULT_NTE_LAUNCHER_VERSION_URLS, NteLauncherFileEntry, NteLauncherManifest,
    NteLauncherSyncOutcome, NteLauncherSyncReport, derive_launcher_version_urls,
    parse_all_files_xml, parse_version_ini, resolve_nte_launcher_background_url,
    resolve_nte_launcher_manifest, sync_nte_launcher_runtime,
};
pub use sophon::{SophonAssetPlan, SophonChunkPlan, SophonResolvedRelease};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnifiedPreflightMetadata {
    pub latest_version: String,
    pub download_size_bytes: u64,
    pub required_disk_bytes: u64,
    pub optional_packages: Vec<OptionalPackageInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectFileEntry {
    pub dest: String,
    pub url_rel_path: String,
    pub source_offset: Option<u64>,
    pub md5: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectFileRelease {
    pub version: String,
    pub cdn_base_urls: Vec<String>,
    pub total_size_bytes: u64,
    pub headers: Vec<(String, String)>,
    pub files: Vec<DirectFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitZipPart {
    pub filename: String,
    pub url: String,
    pub md5: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitZipRelease {
    pub version: String,
    pub download_size_bytes: u64,
    pub unpacked_size_bytes: u64,
    pub required_disk_bytes: u64,
    pub parts: Vec<SplitZipPart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnifiedResolvedRelease {
    Sophon(SophonResolvedRelease),
    DirectFiles(DirectFileRelease),
    SplitZip(SplitZipRelease),
}

pub async fn resolve_preflight(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<UnifiedPreflightMetadata, BackendError> {
    match spec.provider {
        ManifestProviderKind::HoyoverseSophon => {
            let meta = sophon::resolve_sophon_preflight(http, spec).await?;
            Ok(UnifiedPreflightMetadata {
                latest_version: meta.latest_version,
                download_size_bytes: meta.download_size_bytes,
                required_disk_bytes: meta.required_disk_bytes,
                optional_packages: meta.optional_packages,
            })
        }
        ManifestProviderKind::KuroCdn => {
            let meta = kuro::resolve_kuro_preflight(http, spec).await?;
            Ok(UnifiedPreflightMetadata {
                latest_version: meta.latest_version,
                download_size_bytes: meta.total_size_bytes,
                required_disk_bytes: meta.total_size_bytes.saturating_mul(2),
                optional_packages: meta.optional_packages,
            })
        }
        ManifestProviderKind::GryphlineCdn => gryphline::resolve_gryphline_preflight(http, spec).await,
        ManifestProviderKind::PerfectWorldCdn => {
            perfectworld::resolve_perfectworld_preflight(http, spec).await
        }
    }
}

pub async fn resolve_release(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
    selected_components: &[String],
) -> Result<UnifiedResolvedRelease, BackendError> {
    match spec.provider {
        ManifestProviderKind::HoyoverseSophon => {
            let rel = sophon::resolve_sophon_release(http, spec, selected_components).await?;
            Ok(UnifiedResolvedRelease::Sophon(rel))
        }
        ManifestProviderKind::KuroCdn => {
            let rel = kuro::resolve_kuro_release(http, spec, selected_components).await?;
            Ok(UnifiedResolvedRelease::DirectFiles(rel))
        }
        ManifestProviderKind::GryphlineCdn => {
            let rel = gryphline::resolve_gryphline_release(http, spec).await?;
            Ok(UnifiedResolvedRelease::SplitZip(rel))
        }
        ManifestProviderKind::PerfectWorldCdn => {
            let rel = perfectworld::resolve_perfectworld_release(http, spec).await?;
            Ok(UnifiedResolvedRelease::DirectFiles(rel))
        }
    }
}

pub async fn resolve_pack_only(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
    pack_id: &str,
) -> Result<UnifiedResolvedRelease, BackendError> {
    match spec.provider {
        ManifestProviderKind::HoyoverseSophon => {
            let rel = sophon::resolve_sophon_pack_only(http, spec, pack_id).await?;
            Ok(UnifiedResolvedRelease::Sophon(rel))
        }
        ManifestProviderKind::KuroCdn => {
            let rel = kuro::resolve_kuro_pack_only(http, spec, pack_id).await?;
            let base = rel.resources_base_path.trim_matches('/');
            let files = rel
                .files
                .into_iter()
                .map(|f| {
                    let dest_rel = f.dest.trim_start_matches('/');
                    let url_rel_path = if base.is_empty() {
                        dest_rel.to_string()
                    } else {
                        format!("{base}/{dest_rel}")
                    };
                    DirectFileEntry {
                        dest: f.dest,
                        url_rel_path,
                        source_offset: None,
                        md5: f.md5,
                        size: f.size,
                    }
                })
                .collect();
            Ok(UnifiedResolvedRelease::DirectFiles(DirectFileRelease {
                version: rel.version,
                cdn_base_urls: rel.cdn_base_urls,
                total_size_bytes: rel.total_size_bytes,
                headers: Vec::new(),
                files,
            }))
        }
        ManifestProviderKind::GryphlineCdn => Err(BackendError::Validation(
            "GryphlineCdn does not support resolve_pack_only".to_string(),
        )),
        ManifestProviderKind::PerfectWorldCdn => Err(BackendError::Validation(
            "PerfectWorldCdn does not support resolve_pack_only".to_string(),
        )),
    }
}

pub async fn resolve_latest_version(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<String, BackendError> {
    match spec.provider {
        ManifestProviderKind::HoyoverseSophon => {
            sophon::resolve_sophon_latest_version(http, spec).await
        }
        ManifestProviderKind::KuroCdn => kuro::resolve_kuro_latest_version(http, spec).await,
        ManifestProviderKind::GryphlineCdn => {
            gryphline::resolve_gryphline_latest_version(http, spec).await
        }
        ManifestProviderKind::PerfectWorldCdn => {
            perfectworld::resolve_perfectworld_latest_version(http, spec).await
        }
    }
}

pub async fn fetch_latest_patch_date(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<Option<String>, BackendError> {
    match spec.provider {
        ManifestProviderKind::HoyoverseSophon => {
            Ok(sophon::fetch_hoyo_latest_patch_date(http, spec).await)
        }
        ManifestProviderKind::KuroCdn => Ok(kuro::fetch_kuro_latest_patch_date(http, spec).await),
        ManifestProviderKind::GryphlineCdn | ManifestProviderKind::PerfectWorldCdn => Ok(None),
    }
}

pub async fn resolve_media(
    http: &reqwest::Client,
    spec: &GameManifestSpec,
) -> Result<MediaAssetInfo, BackendError> {
    match spec.provider {
        ManifestProviderKind::HoyoverseSophon => sophon::fetch_hoyo_media(http, spec).await,
        ManifestProviderKind::KuroCdn => kuro::fetch_kuro_media(http, spec).await,
        ManifestProviderKind::GryphlineCdn => gryphline::fetch_gryphline_media(http, spec).await,
        ManifestProviderKind::PerfectWorldCdn => {
            perfectworld::fetch_perfectworld_media(http, spec).await
        }
    }
}

pub fn detect_local_version(spec: Option<&GameManifestSpec>, install_dir: &Path) -> Option<String> {
    if let Some(spec) = spec {
        return match spec.provider {
            ManifestProviderKind::HoyoverseSophon => {
                sophon::read_hoyo_config_ini_version(install_dir)
            }
            ManifestProviderKind::KuroCdn => kuro::detect_kuro_local_version(install_dir),
            ManifestProviderKind::GryphlineCdn | ManifestProviderKind::PerfectWorldCdn => None,
        };
    }
    sophon::read_hoyo_config_ini_version(install_dir)
        .or_else(|| kuro::detect_kuro_local_version(install_dir))
}

pub fn write_local_version(
    spec: &GameManifestSpec,
    install_dir: &Path,
    version: &str,
) -> Result<(), BackendError> {
    match spec.provider {
        ManifestProviderKind::HoyoverseSophon => {
            sophon::write_hoyo_config_ini_version(install_dir, version)
        }
        ManifestProviderKind::KuroCdn
        | ManifestProviderKind::GryphlineCdn
        | ManifestProviderKind::PerfectWorldCdn => Ok(()),
    }
}
