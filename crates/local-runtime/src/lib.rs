//! `dolphin-local-runtime`: Isolated Faugus-inspired local `.exe` game runtime.
//!
//! All binaries, SteamRT images, Proton builds, caches, and per-game prefixes live
//! strictly inside Dolphin-owned directories. Never touches `~/.local/share/umu`,
//! `~/.local/share/Steam/compatibilitytools.d/`, Flatpak Steam, or `~/Faugus`.

pub mod archive;
pub mod cache;
pub mod launch;
pub mod paths;
pub mod probe;
pub mod steamrt;

pub use archive::{
    download_file_with_progress, download_single_file_atomic, extract_component_archive_atomic,
    extract_proton_archive_atomic, validate_archive_rel_path, validate_archive_symlink_target,
};
pub use cache::{
    LatestReleaseCacheState, MAX_PROTON_RELEASES, RELEASE_CACHE_TTL_SECS,
    build_no_auth_request, fetch_latest_release_cached, fetch_latest_tag_cached,
    fetch_proton_releases_cached, fetch_steamrt_download_size_cached,
    load_cached_proton_releases, load_cached_steamrt_size, select_component_asset,
    select_umu_run_asset,
};
pub use launch::{
    LocalLaunchPlan, LocalLaunchRequest, build_local_launch_plan,
    build_local_launch_plan_with_status, generate_umu_game_id,
};
pub use paths::LocalRuntimePaths;
pub use probe::{find_python3_in_path, is_steamrt_healthy, probe_local_runtime};
pub use steamrt::{
    build_steamrt_setup_command, find_steamrt_parts_downloaded_bytes,
    find_steamrt_parts_downloaded_bytes_for, install_or_update_steamrt, remove_steamrt_dir,
};
