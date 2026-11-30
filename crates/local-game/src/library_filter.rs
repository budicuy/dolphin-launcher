//! Pure, headless filtering and search helpers for the Library view.

use std::collections::HashSet;

use dolphin_domain::{GameEntry, InstallCard};

/// Filter categories available on the Library page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryFilter {
    #[default]
    All,
    Installed,
    Local,
    Catalog,
}

/// Unified card model displayed in the Library grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryGridItem {
    pub id: String,
    pub game_id: String,
    pub install_id: Option<String>,
    pub title: String,
    pub icon_path: Option<String>,
    pub background_image_path: Option<String>,
    pub version_label: String,
    pub is_installed: bool,
    pub is_local_game: bool,
}

/// Combines installed games (`installs`) and remaining uninstalled `catalog` entries,
/// then applies `filter` and case-insensitive substring `query` on `title`.
pub fn filter_library_items(
    installs: &[InstallCard],
    catalog: &[GameEntry],
    filter: LibraryFilter,
    query: &str,
) -> Vec<LibraryGridItem> {
    let mut installed_game_ids = HashSet::with_capacity(installs.len());
    let mut items = Vec::with_capacity(installs.len() + catalog.len());

    for card in installs {
        let is_orphan = !card.is_local_game && card.installed_version == "0.0.0";
        if is_orphan
            && (installs.iter().any(|other| {
                other.game_id == card.game_id
                    && (other.is_local_game || other.installed_version != "0.0.0")
            }) || installed_game_ids.contains(card.game_id.as_str()))
        {
            continue;
        }
        installed_game_ids.insert(card.game_id.as_str());
        let icon_path = card
            .icon_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                catalog
                    .iter()
                    .find(|e| e.id == card.game_id)
                    .and_then(|e| e.icon_url.clone())
            });
        items.push(LibraryGridItem {
            id: card.id.clone(),
            game_id: card.game_id.clone(),
            install_id: Some(card.id.clone()),
            title: card.display_name.clone(),
            icon_path,
            background_image_path: card.background_image_path.clone(),
            version_label: card.installed_version.clone(),
            is_installed: card.is_local_game || card.installed_version != "0.0.0",
            is_local_game: card.is_local_game,
        });
    }

    for entry in catalog {
        if installed_game_ids.contains(entry.id.as_str()) {
            continue;
        }
        items.push(LibraryGridItem {
            id: entry.id.clone(),
            game_id: entry.id.clone(),
            install_id: None,
            title: entry.title.clone(),
            icon_path: entry.icon_url.clone(),
            background_image_path: entry.background_image_path.clone(),
            version_label: entry.latest_version.clone(),
            is_installed: false,
            is_local_game: false,
        });
    }

    let query_lower = query.trim().to_lowercase();

    items
        .into_iter()
        .filter(|item| match filter {
            LibraryFilter::All => true,
            LibraryFilter::Installed => item.is_installed,
            LibraryFilter::Local => item.is_local_game,
            LibraryFilter::Catalog => !item.is_local_game,
        })
        .filter(|item| {
            query_lower.is_empty() || item.title.to_lowercase().contains(&query_lower)
        })
        .collect()
}
