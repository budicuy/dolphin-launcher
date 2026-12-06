//! `dolphin-local-game`: Pure-domain helpers and artwork services for Local Game import,
//! Steam Store / SteamGridDB artwork search, content-hashed artwork storage, and Library filtering.

pub mod artwork_search;
pub mod artwork_store;
pub mod exe;
pub mod library_filter;

pub use artwork_search::{
    ArtworkSearchEndpoints, search_artwork_images, search_artwork_images_by_provider,
    search_game_artwork,
};
pub use artwork_store::{LocalArtworkStore, MAX_ARTWORK_BYTES};
pub use exe::{
    build_local_game_id, derive_title_from_exe_path, resolve_local_install_dir,
    sanitize_local_uninstall_options, validate_local_exe_path, validate_local_exe_path_str,
};
pub use library_filter::{LibraryFilter, LibraryGridItem, filter_library_items};
