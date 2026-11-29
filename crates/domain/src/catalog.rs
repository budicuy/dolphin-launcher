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
    CatalogSeed {
        id: "hi3",
        title: "Honkai Impact 3rd",
        description: "Fast-paced 3D sci-fi action RPG following Valkyries fighting the Honkai across Earth and beyond.",
        icon: "game_icons/hi3.png",
        latest_version: "9.1.0",
        download_size_bytes: 32 * GB,
        installed_size_bytes: 45 * GB,
    },
    CatalogSeed {
        id: "pgr",
        title: "Punishing: Gray Raven",
        description: "Stylish sci-fi action RPG with orb-based real-time combat leading the Gray Raven squad.",
        icon: "game_icons/pgr.png",
        latest_version: "4.9.0",
        download_size_bytes: 28 * GB,
        installed_size_bytes: 38 * GB,
    },
    CatalogSeed {
        id: "endfield",
        title: "Arknights: Endfield",
        description: "3D real-time strategy RPG set on the frontier moon of Talos-II, combining squad combat with automated industrial base building.",
        icon: "game_icons/endfield.png",
        latest_version: "1.7.2",
        download_size_bytes: 67 * GB,
        installed_size_bytes: 73 * GB,
    },
    CatalogSeed {
        id: "nte",
        title: "Neverness to Everness",
        description: "Supernatural urban open-world RPG set in Hethereau, blending anomaly investigations with fast-paced Esper combat.",
        icon: "game_icons/nte.png",
        latest_version: "1.5.5",
        download_size_bytes: 94 * GB,
        installed_size_bytes: 94 * GB,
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
            background_image_path: None,
            overview: GameOverviewMetadata::default(),
            latest_version: seed.latest_version.to_string(),
            installed: false,
            download_size_bytes: seed.download_size_bytes,
            installed_size_bytes: seed.installed_size_bytes,
        })
        .collect()
}
