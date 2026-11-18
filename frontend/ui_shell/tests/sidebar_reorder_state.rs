use gpui::{Pixels, px};
use hyperx_domain::{GameEntry, InstallCard, InstallDetails, InstallId};
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_shell::state::library::LibraryState;
use hyperx_ui_shell::views::{
    clamp_context_menu_y, compute_reordered_ids, filter_catalog_entries, inner_corner_radius,
    pick_game_icon_path, resolve_background_asset_path,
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
            background_video_path: None,
            latest_version: "1.0.0".into(),
            installed: false,
            download_size_bytes: 0,
            installed_size_bytes: 0,
        },
        GameEntry {
            id: "game-2".into(),
            title: "Pixel Tactics".into(),
            description: "Turn-based strategy with retro visuals".into(),
            icon_url: None,
            banner_url: None,
            background_video_path: None,
            latest_version: "0.9.1".into(),
            installed: true,
            download_size_bytes: 0,
            installed_size_bytes: 0,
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

#[test]
fn clamp_context_menu_y_keeps_menu_within_viewport_bounds() {
    let menu_height = 260.0;
    let viewport_height = 800.0;
    let margin = 12.0;
    let max_y = viewport_height - menu_height - margin; // 528.0

    // Mid-screen anchor stays exact
    assert_eq!(
        clamp_context_menu_y(200.0, menu_height, viewport_height, margin),
        200.0
    );

    // Bottom overflow clamps to max_y
    assert_eq!(
        clamp_context_menu_y(700.0, menu_height, viewport_height, margin),
        max_y
    );
    assert_eq!(
        clamp_context_menu_y(528.0, menu_height, viewport_height, margin),
        528.0
    );
    assert_eq!(
        clamp_context_menu_y(529.0, menu_height, viewport_height, margin),
        max_y
    );

    // Top underflow or negative anchor clamps to margin
    assert_eq!(
        clamp_context_menu_y(0.0, menu_height, viewport_height, margin),
        margin
    );
    assert_eq!(
        clamp_context_menu_y(-50.0, menu_height, viewport_height, margin),
        margin
    );

    // Degenerate viewport smaller than menu + margin
    assert_eq!(
        clamp_context_menu_y(100.0, menu_height, 200.0, margin),
        margin
    );

    // Zero or negative viewport height
    assert_eq!(
        clamp_context_menu_y(100.0, menu_height, 0.0, margin),
        margin
    );
    assert_eq!(
        clamp_context_menu_y(100.0, 0.0, viewport_height, margin),
        margin
    );
}

#[test]
fn pick_game_icon_path_skips_empty_and_trims_candidates() {
    assert_eq!(
        pick_game_icon_path([None, Some("   "), Some(" game_icons/genshin.png ")]),
        Some("game_icons/genshin.png")
    );
    assert_eq!(
        pick_game_icon_path([Some("game_icons/hsr.png"), Some("icons/hyperx-logo.svg")]),
        Some("game_icons/hsr.png")
    );
    assert_eq!(pick_game_icon_path([None, Some(""), Some("\t\n")]), None);
}

#[test]
fn inner_corner_radius_matches_concentric_border_and_clamps_to_zero() {
    let t = DesignTokens::default();
    assert_eq!(
        inner_corner_radius(t.radius.md, t.scale.border_focus()),
        px(8.0)
    );
    assert_eq!(
        inner_corner_radius(t.radius.md, t.scale.border_thin()),
        px(9.0)
    );
    assert_eq!(
        inner_corner_radius(t.radius.sm, t.scale.border_thin()),
        px(5.0)
    );
    assert_eq!(
        inner_corner_radius(px(2.0), px(4.0)),
        Pixels::ZERO
    );
}

#[test]
fn library_icon_for_install_resolves_card_details_and_catalog_priority() {
    let lib = LibraryState {
        installs: vec![
            InstallCard {
                id: "inst-card".into(),
                game_id: "g1".into(),
                display_name: "Game 1".into(),
                icon_path: Some(" game_icons/genshin.png ".into()),
                background_path: None,
                background_video_path: None,
                installed_version: "1.0".into(),
                latest_version: "1.0".into(),
                sort_order: 0,
            },
            InstallCard {
                id: "inst-details".into(),
                game_id: "g2".into(),
                display_name: "Game 2".into(),
                icon_path: Some("  ".into()),
                background_path: None,
                background_video_path: None,
                installed_version: "1.0".into(),
                latest_version: "1.0".into(),
                sort_order: 1,
            },
            InstallCard {
                id: "inst-catalog".into(),
                game_id: "g3".into(),
                display_name: "Game 3".into(),
                icon_path: None,
                background_path: None,
                background_video_path: None,
                installed_version: "1.0".into(),
                latest_version: "1.0".into(),
                sort_order: 2,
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
                banner_url: None,
                icon_url: Some("game_icons/hsr.png".into()),
                background_video_path: None,
                media_mode: hyperx_domain::BackgroundMediaMode::Video,
                version_synced: true,
                install_path: "/games/g2".into(),
                installed_size_bytes: 0,
                selected_optional_packages: Vec::new(),
            },
        )]),
        catalog: vec![GameEntry {
            id: "g3".into(),
            title: "Game 3".into(),
            description: "Desc".into(),
            icon_url: Some("game_icons/zzz.png".into()),
            banner_url: None,
            background_video_path: None,
            latest_version: "1.0".into(),
            installed: true,
            download_size_bytes: 0,
            installed_size_bytes: 0,
        }],
        ..Default::default()
    };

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
