//! Builtin game catalog seeds and constructors.

use crate::library::{GameEntry, GameOverviewMetadata};

/// Built-in catalog seed definition with static metadata and asset paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogSeed {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub icon: &'static str,
    pub latest_version: &'static str,
    pub download_size_bytes: u64,
    pub installed_size_bytes: u64,
}

const GB: u64 = 1024 * 1024 * 1024;

/// Default playable titles bundled with the launcher catalog.
pub const BUILTIN_CATALOG_SEEDS: &[CatalogSeed] = &[
    CatalogSeed {
        id: "genshin",
        title: "Genshin Impact",
        description: "Open-world elemental action RPG set across the seven nations of Teyvat.",
        icon: "game_icons/genshin.png",
        latest_version: "7.2.0",
        download_size_bytes: 68 * GB,
        installed_size_bytes: 92 * GB,
    },
    CatalogSeed {
        id: "hsr",
        title: "Honkai: Star Rail",
        description: "Space fantasy turn-based RPG aboard the Astral Express exploring worlds shaped by the Aeons.",
        icon: "game_icons/hsr.png",
        latest_version: "4.7.0",
        download_size_bytes: 42 * GB,
        installed_size_bytes: 58 * GB,
    },
    CatalogSeed {
        id: "zzz",
        title: "Zenless Zone Zero",
        description: "Urban fantasy action RPG fighting Ethereals inside New Eridu's Hollows with fast-paced squad combat.",
        icon: "game_icons/zzz.png",
        latest_version: "3.3.0",
        download_size_bytes: 56 * GB,
        installed_size_bytes: 74 * GB,
    },
    CatalogSeed {
        id: "wuwa",
        title: "Wuthering Waves",
        description: "Story-rich open-world action RPG featuring fluid Resonance combat and Echo collection across Solaris-3.",
        icon: "game_icons/wuwa.png",
        latest_version: "3.8.0",
        download_size_bytes: 88 * GB,
        installed_size_bytes: 88 * GB,
    },
];

/// Generates baseline [`GameEntry`] models from [`BUILTIN_CATALOG_SEEDS`] with `installed: false`.
pub fn builtin_catalog_entries() -> Vec<GameEntry> {
    BUILTIN_CATALOG_SEEDS
        .iter()
        .map(|seed| GameEntry {
            id: seed.id.to_string(),
            title: seed.title.to_string(),
            description: seed.description.to_string(),
            icon_url: Some(seed.icon.to_string()),
            background_video_path: None,
            poster_image_path: None,
            overview: GameOverviewMetadata::default(),
            latest_version: seed.latest_version.to_string(),
            installed: false,
            download_size_bytes: seed.download_size_bytes,
            installed_size_bytes: seed.installed_size_bytes,
        })
        .collect()
}
