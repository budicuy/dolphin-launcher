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
