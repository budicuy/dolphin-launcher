pub mod app_update_ops;
pub mod cache_cleanup;
pub mod changelog_cache;
pub mod download_ops;
pub mod game_rules_ops;
pub mod hud_ops;
pub mod launch_ops;
pub mod library_ops;
pub mod local_runtime_ops;
pub mod nte_autoplay;
pub mod proton_ops;
pub mod runner_prefix_ops;
pub mod xxmi_ops;

pub use dolphin_wine_prefix::{
    game_appdata_subpaths, has_game_appdata_in_prefix, list_prefixes_for_schema,
};

/// Validates a remote-supplied version directory name so joining/removing/symlinking
/// it under an install base directory cannot escape the root or create hidden files.
pub(crate) fn validate_safe_version_dir_name(label: &str, version: &str) -> Result<(), String> {
    let trimmed = version.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        return Err(format!("Unsafe {label} version tag rejected: {version}"));
    }
    Ok(())
}

/// Validates a remote-supplied archive filename as a single safe non-hidden filename
/// (no separators, traversal sequences, or NUL bytes) before joining onto a temp dir.
pub(crate) fn validate_safe_asset_filename(label: &str, name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        return Err(format!("Unsafe {label} asset filename rejected: {name}"));
    }
    Ok(())
}
