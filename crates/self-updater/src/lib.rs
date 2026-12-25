pub mod apply;
pub mod manifest;
pub mod uninstall;
pub mod version;

pub use apply::{
    InstallLayout, InstallManageability, InstallMeta, detect_install_manageability,
    download_and_apply_update, read_install_meta, write_install_meta,
};
pub use manifest::{
    DEFAULT_RELEASE_REPO, GitHubRelease, GitHubReleaseAsset, ReleaseManifest, fetch_manifest,
    fetch_manifest_from_url, has_manifest_override, resolve_manifest_url, resolve_releases_api_url,
    select_latest_beta_manifest_url, select_latest_manifest_url,
};
pub use uninstall::{UninstallReport, perform_uninstall};
pub use version::{BuildInfo, UpdateEvaluation, evaluate_update};
