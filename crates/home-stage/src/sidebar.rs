//! Pure sidebar installation reordering and dock entry list projection.

use std::collections::HashSet;

use dolphin_app_state::LibraryState;
use dolphin_domain::InstallId;

/// Projected entry in the persistent left sidebar game dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarDockEntry {
    pub dock_key: String,
    pub game_id: String,
    pub install_id: Option<InstallId>,
    pub tooltip_label: String,
}

/// Reorders an array of installation IDs by moving an element from `from_idx` to `to_idx`.
///
/// If either index is out of bounds, if the list is empty, or if `from_idx == to_idx`,
/// a clone of the original slice is returned untouched.
pub fn compute_reordered_ids(ids: &[InstallId], from_idx: usize, to_idx: usize) -> Vec<InstallId> {
    if ids.is_empty() || from_idx >= ids.len() || to_idx >= ids.len() || from_idx == to_idx {
        return ids.to_vec();
    }
    let mut result = ids.to_vec();
    let item = result.remove(from_idx);
    result.insert(to_idx, item);
    result
}

/// Builds ordered sidebar dock entries: installed games first, followed by uninstalled catalog games.
pub fn build_sidebar_dock_entries(library: &LibraryState) -> Vec<SidebarDockEntry> {
    let mut items = Vec::new();
    let mut installed_gids = HashSet::new();

    for card in &library.installs {
        installed_gids.insert(card.game_id.clone());
        items.push(SidebarDockEntry {
            dock_key: format!("inst:{}", card.id),
            game_id: card.game_id.clone(),
            install_id: Some(card.id.clone()),
            tooltip_label: card.display_name.clone(),
        });
    }

    for entry in &library.catalog {
        if !installed_gids.contains(&entry.id) {
            items.push(SidebarDockEntry {
                dock_key: format!("cat:{}", entry.id),
                game_id: entry.id.clone(),
                install_id: None,
                tooltip_label: format!("{} (Not Installed)", entry.title),
            });
        }
    }

    items
}

#[cfg(test)]
mod tests {
    use dolphin_app_state::pick_game_icon_path;
    use dolphin_domain::{GameEntry, InstallCard, InstallDetails};

    use super::*;

    #[test]
    fn compute_reordered_ids_moves_forward_backward_and_ignores_invalid_bounds() {
        let ids: Vec<InstallId> = vec!["a".into(), "b".into(), "c".into(), "d".into()];

        // Forward move: index 0 to 2 -> ["b", "c", "a", "d"]
        assert_eq!(
            compute_reordered_ids(&ids, 0, 2),
            vec![
                InstallId::from("b"),
                InstallId::from("c"),
                InstallId::from("a"),
                InstallId::from("d"),
            ]
        );

        // Backward move: index 3 to 1 -> ["a", "d", "b", "c"]
        assert_eq!(
            compute_reordered_ids(&ids, 3, 1),
            vec![
                InstallId::from("a"),
                InstallId::from("d"),
                InstallId::from("b"),
                InstallId::from("c"),
            ]
        );

        // Out of bounds from_idx -> returns unchanged
        assert_eq!(compute_reordered_ids(&ids, 10, 0), ids);

        // Out of bounds to_idx -> returns unchanged
        assert_eq!(compute_reordered_ids(&ids, 0, 10), ids);

        // Identical indices -> no-op
        assert_eq!(compute_reordered_ids(&ids, 2, 2), ids);

        // Empty list -> empty
        let empty: Vec<InstallId> = Vec::new();
        assert_eq!(compute_reordered_ids(&empty, 0, 0), empty);

        // Single item list -> no-op
        let single: Vec<InstallId> = vec!["solo".into()];
        assert_eq!(compute_reordered_ids(&single, 0, 0), single);
    }

    #[test]
    fn sidebar_dock_entries_and_icon_priority_work_together() {
        let lib = LibraryState {
            installs: vec![
                InstallCard {
                    id: "inst-card".into(),
                    game_id: "g1".into(),
                    display_name: "Game 1".into(),
                    icon_path: Some(" game_icons/genshin.png ".into()),
                    background_image_path: None,
                    installed_version: "1.0".into(),
                    latest_version: "1.0".into(),
                    sort_order: 0,
                    is_local_game: false,
                    has_custom_background: false,
                },
                InstallCard {
                    id: "inst-details".into(),
                    game_id: "g2".into(),
                    display_name: "Game 2".into(),
                    icon_path: Some("  ".into()),
                    background_image_path: None,
                    installed_version: "1.0".into(),
                    latest_version: "1.0".into(),
                    sort_order: 1,
                    is_local_game: false,
                    has_custom_background: false,
                },
                InstallCard {
                    id: "inst-catalog".into(),
                    game_id: "g3".into(),
                    display_name: "Game 3".into(),
                    icon_path: None,
                    background_image_path: None,
                    installed_version: "1.0".into(),
                    latest_version: "1.0".into(),
                    sort_order: 2,
                    is_local_game: false,
                    has_custom_background: false,
                },
            ],
            details: std::collections::HashMap::from([(
                "inst-details".into(),
                InstallDetails {
                    id: "inst-details".into(),
                    game_id: "g2".into(),
                    display_name: "Game 2".into(),
                    version: "1.0".into(),
                    latest_version: None,
                    icon_url: Some("game_icons/hsr.png".into()),
                    background_image_path: None,
                    version_synced: true,
                    install_path: "/games/g2".into(),
                    installed_size_bytes: 0,
                    selected_optional_packages: Vec::new(),
                    is_local_game: false,
                    has_custom_background: false,
                },
            )]),
            catalog: vec![
                GameEntry {
                    id: "g3".into(),
                    title: "Game 3".into(),
                    description: "Desc".into(),
                    icon_url: Some("game_icons/zzz.png".into()),
                    background_image_path: None,
                    overview: dolphin_domain::GameOverviewMetadata::default(),
                    latest_version: "1.0".into(),
                    installed: true,
                    download_size_bytes: 0,
                    installed_size_bytes: 0,
                },
                GameEntry {
                    id: "g4".into(),
                    title: "Game 4".into(),
                    description: "Desc".into(),
                    icon_url: Some("game_icons/wuwa.png".into()),
                    background_image_path: None,
                    overview: dolphin_domain::GameOverviewMetadata::default(),
                    latest_version: "1.0".into(),
                    installed: false,
                    download_size_bytes: 0,
                    installed_size_bytes: 0,
                },
            ],
            ..Default::default()
        };

        let entries = build_sidebar_dock_entries(&lib);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].dock_key, "inst:inst-card");
        assert_eq!(entries[3].dock_key, "cat:g4");
        assert_eq!(entries[3].install_id, None);
        assert_eq!(entries[3].tooltip_label, "Game 4 (Not Installed)");

        assert_eq!(
            pick_game_icon_path([None, Some("   "), Some(" game_icons/genshin.png ")]),
            Some("game_icons/genshin.png")
        );
        assert_eq!(
            lib.icon_for_install("inst-card"),
            Some("game_icons/genshin.png")
        );
        assert_eq!(
            lib.icon_for_install("inst-details"),
            Some("game_icons/hsr.png")
        );
        assert_eq!(
            lib.icon_for_install("inst-catalog"),
            Some("game_icons/zzz.png")
        );
        assert_eq!(lib.icon_for_install("missing"), None);
    }
}
