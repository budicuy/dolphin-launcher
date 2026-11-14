use hyperx_domain::{GameEntry, InstallId};
use hyperx_ui_shell::views::{
    compute_reordered_ids, filter_catalog_entries, resolve_background_asset_path,
};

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
fn catalog_filter_matches_title_and_description_case_insensitively() {
    let entries = vec![
        GameEntry {
            id: "game-1".into(),
            title: "Cyber Odyssey".into(),
            description: "Sci-fi RPG adventure".into(),
            icon_url: None,
            banner_url: None,
            latest_version: "1.0.0".into(),
            installed: false,
        },
        GameEntry {
            id: "game-2".into(),
            title: "Pixel Tactics".into(),
            description: "Turn-based strategy with retro visuals".into(),
            icon_url: None,
            banner_url: None,
            latest_version: "0.9.1".into(),
            installed: true,
        },
    ];

    // Empty query matches all
    assert_eq!(filter_catalog_entries(&entries, "").len(), 2);
    assert_eq!(filter_catalog_entries(&entries, "   ").len(), 2);

    // Match by title
    let cyber = filter_catalog_entries(&entries, "cyber");
    assert_eq!(cyber.len(), 1);
    assert_eq!(cyber[0].id, "game-1");

    // Match by description
    let strat = filter_catalog_entries(&entries, "STRATEGY");
    assert_eq!(strat.len(), 1);
    assert_eq!(strat[0].id, "game-2");

    // No match
    assert!(filter_catalog_entries(&entries, "nonexistent").is_empty());
}

#[test]
fn background_asset_path_resolution_falls_back_gracefully() {
    // When game provides a custom path or key
    assert_eq!(
        resolve_background_asset_path(Some("dev_bg/preview_02.webp"), None),
        "dev_bg/preview_02.webp"
    );

    // When preset index is provided
    assert_eq!(
        resolve_background_asset_path(None, Some(1)),
        "dev_bg/preview_01.webp"
    );
    assert_eq!(
        resolve_background_asset_path(None, Some(5)),
        "dev_bg/preview_05.webp"
    );

    // Default fallback when none provided
    assert_eq!(
        resolve_background_asset_path(None, None),
        "dev_bg/preview_01.webp"
    );
}
