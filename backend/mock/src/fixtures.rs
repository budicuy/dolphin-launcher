//! In-memory scenario fixtures and clean-slate Linux mock data for [`crate::MockBackend`].

use std::collections::HashMap;

use hyperx_domain::{
    BootstrapSnapshot, ConnectivityStatus, GameEntry, GlobalSettings, InstallCard, InstallDetails,
    InstallId, InstallSettings, MockScenarioPreset, QueueJob, QueueSnapshot, RepoEntry,
    RunnerGroup, RunnerVersion, RunningState,
};

pub(crate) const DEFAULT_MOCK_SPEED_BPS: u64 = 92_000_000;
const BASE_DATA_DIR: &str = "/home/user/.local/share/hyperx-launcher";

#[derive(Debug, Clone)]
pub(crate) struct LaunchProgress {
    pub install_id: InstallId,
    pub ticks_elapsed: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct MockState {
    pub preset: MockScenarioPreset,
    pub installs: Vec<InstallCard>,
    pub details: HashMap<InstallId, InstallDetails>,
    pub install_settings: HashMap<InstallId, InstallSettings>,
    pub catalog: Vec<GameEntry>,
    pub active_install_id: Option<InstallId>,
    pub queue: QueueSnapshot,
    pub runners: Vec<RunnerGroup>,
    pub repositories: Vec<RepoEntry>,
    pub global_settings: GlobalSettings,
    pub connectivity: ConnectivityStatus,
    pub running_state: RunningState,
    pub active_launch: Option<LaunchProgress>,
    pub tick_counter: u64,
    pub next_seq: u64,
}

const GB: u64 = 1024 * 1024 * 1024;

struct GameSeed {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    banner: &'static str,
    icon: &'static str,
    installed_version: &'static str,
    latest_version: &'static str,
    preload_available: bool,
    download_size_bytes: u64,
    installed_size_bytes: u64,
}

const GAME_SEEDS: &[GameSeed] = &[
    GameSeed {
        id: "genshin",
        title: "Genshin Impact",
        description: "Open-world elemental action RPG set across the seven nations of Teyvat.",
        banner: "dev_bg/preview_01.webp",
        icon: "game_icons/genshin.png",
        installed_version: "7.2.0",
        latest_version: "7.2.0",
        preload_available: false,
        download_size_bytes: 68 * GB,
        installed_size_bytes: 92 * GB,
    },
    GameSeed {
        id: "hsr",
        title: "Honkai: Star Rail",
        description: "Space fantasy turn-based RPG aboard the Astral Express exploring worlds shaped by the Aeons.",
        banner: "dev_bg/preview_02.webp",
        icon: "game_icons/hsr.png",
        installed_version: "4.6.0",
        latest_version: "4.7.0",
        preload_available: true,
        download_size_bytes: 42 * GB,
        installed_size_bytes: 58 * GB,
    },
    GameSeed {
        id: "zzz",
        title: "Zenless Zone Zero",
        description: "Urban fantasy action RPG fighting Ethereals inside New Eridu's Hollows with fast-paced squad combat.",
        banner: "dev_bg/preview_03.webp",
        icon: "game_icons/zzz.png",
        installed_version: "3.2.0",
        latest_version: "3.3.0",
        preload_available: true,
        download_size_bytes: 56 * GB,
        installed_size_bytes: 74 * GB,
    },
    GameSeed {
        id: "wuwa",
        title: "Wuthering Waves",
        description: "Story-rich open-world action RPG featuring fluid Resonance combat and Echo collection across Solaris-3.",
        banner: "dev_bg/preview_04.webp",
        icon: "game_icons/wuwa.png",
        installed_version: "3.8.0",
        latest_version: "3.8.0",
        preload_available: false,
        download_size_bytes: 38 * GB,
        installed_size_bytes: 52 * GB,
    },
    GameSeed {
        id: "endfield",
        title: "Arknights: Endfield",
        description: "3D real-time tactical RPG combining squad combat with automated AIC industrial base-building on Talos-II.",
        banner: "dev_bg/preview_05.webp",
        icon: "game_icons/endfield.png",
        installed_version: "1.6.4",
        latest_version: "1.6.4",
        preload_available: false,
        download_size_bytes: 45 * GB,
        installed_size_bytes: 62 * GB,
    },
];

impl MockState {
    pub(crate) fn from_preset(preset: MockScenarioPreset) -> Self {
        let installed_ids: &[&str] = match preset {
            MockScenarioPreset::EmptyLibrary => &[],
            MockScenarioPreset::PopulatedIdle
            | MockScenarioPreset::DownloadingAndQueued
            | MockScenarioPreset::RunnerInstalling
            | MockScenarioPreset::LimitedOffline => &["genshin", "hsr", "zzz", "wuwa"],
        };

        let mut installs = Vec::new();
        let mut details = HashMap::new();
        let mut install_settings = HashMap::new();

        for (idx, seed) in GAME_SEEDS
            .iter()
            .filter(|s| installed_ids.contains(&s.id))
            .enumerate()
        {
            let install_path = format!("{BASE_DATA_DIR}/games/{}", seed.id);
            let prefix_path = format!("{BASE_DATA_DIR}/prefixes/{}", seed.id);

            installs.push(InstallCard {
                id: seed.id.to_string(),
                game_id: seed.id.to_string(),
                display_name: seed.title.to_string(),
                icon_path: Some(seed.icon.to_string()),
                background_path: Some(seed.banner.to_string()),
                installed_version: seed.installed_version.to_string(),
                latest_version: seed.latest_version.to_string(),
                sort_order: idx,
            });

            details.insert(
                seed.id.to_string(),
                InstallDetails {
                    id: seed.id.to_string(),
                    game_id: seed.id.to_string(),
                    display_name: seed.title.to_string(),
                    version: seed.installed_version.to_string(),
                    latest_version: Some(seed.latest_version.to_string()),
                    banner_url: Some(seed.banner.to_string()),
                    icon_url: Some(seed.icon.to_string()),
                    preload_available: seed.preload_available,
                    ignore_updates: false,
                    install_path,
                    installed_size_bytes: seed.installed_size_bytes,
                },
            );

            install_settings.insert(
                seed.id.to_string(),
                InstallSettings {
                    install_id: seed.id.to_string(),
                    launch_args: String::new(),
                    env_vars: "DXVK_ASYNC=1".to_string(),
                    runner_version: "Proton-GE-9-20".to_string(),
                    prefix_path,
                    enable_mangohud: false,
                    enable_gamemode: true,
                    enable_gamescope: false,
                    gamescope_args: "-W 1920 -H 1080 -f".to_string(),
                    fps_unlock: false,
                    target_fps: 120,
                    xxmi_enabled: false,
                    xxmi_path: format!("{BASE_DATA_DIR}/xxmi/{}", seed.id),
                    ignore_updates: false,
                },
            );
        }

        let catalog = GAME_SEEDS
            .iter()
            .map(|seed| GameEntry {
                id: seed.id.to_string(),
                title: seed.title.to_string(),
                description: seed.description.to_string(),
                icon_url: Some(seed.icon.to_string()),
                banner_url: Some(seed.banner.to_string()),
                latest_version: seed.latest_version.to_string(),
                installed: installed_ids.contains(&seed.id),
                download_size_bytes: seed.download_size_bytes,
                installed_size_bytes: seed.installed_size_bytes,
            })
            .collect();

        let active_install_id = match preset {
            MockScenarioPreset::EmptyLibrary => None,
            MockScenarioPreset::DownloadingAndQueued => Some("hsr".to_string()),
            MockScenarioPreset::PopulatedIdle
            | MockScenarioPreset::RunnerInstalling
            | MockScenarioPreset::LimitedOffline => Some("genshin".to_string()),
        };

        let queue = build_queue_for_preset(preset);
        let downloading_runner = match preset {
            MockScenarioPreset::RunnerInstalling => Some("Proton-GE-9-18"),
            _ => None,
        };
        let connectivity = match preset {
            MockScenarioPreset::LimitedOffline => ConnectivityStatus::Limited,
            _ => ConnectivityStatus::Online,
        };

        Self {
            preset,
            installs,
            details,
            install_settings,
            catalog,
            active_install_id,
            queue,
            runners: default_runners(downloading_runner),
            repositories: default_repositories(),
            global_settings: default_global_settings(),
            connectivity,
            running_state: RunningState::Idle,
            active_launch: None,
            tick_counter: 0,
            next_seq: 1,
        }
    }

    pub(crate) fn bootstrap_snapshot(&self) -> BootstrapSnapshot {
        BootstrapSnapshot {
            installs: self.installs.clone(),
            active_install_id: self.active_install_id.clone(),
            queue: self.queue.clone(),
            runners: self.runners.clone(),
            repositories: self.repositories.clone(),
            catalog: self.catalog.clone(),
            install_settings: self.install_settings.clone(),
            global_settings: self.global_settings.clone(),
            connectivity: self.connectivity,
            running_state: self.running_state,
        }
    }
}

fn build_queue_for_preset(preset: MockScenarioPreset) -> QueueSnapshot {
    match preset {
        MockScenarioPreset::DownloadingAndQueued => QueueSnapshot {
            running: Some(QueueJob {
                id: "job-hsr-update".to_string(),
                install_id: "hsr".to_string(),
                title: "Honkai: Star Rail 4.7.0 Update".to_string(),
                progress: 0.34,
                bytes_downloaded: 3_400_000_000,
                total_bytes: 10_000_000_000,
                speed_bps: 85_000_000,
            }),
            queued: vec![
                QueueJob {
                    id: "job-zzz-preload".to_string(),
                    install_id: "zzz".to_string(),
                    title: "Zenless Zone Zero 3.3.0 Preload".to_string(),
                    progress: 0.0,
                    bytes_downloaded: 0,
                    total_bytes: 6_400_000_000,
                    speed_bps: 0,
                },
                QueueJob {
                    id: "job-wuwa-verify".to_string(),
                    install_id: "wuwa".to_string(),
                    title: "Wuthering Waves 3.8.0 Asset Verify".to_string(),
                    progress: 0.0,
                    bytes_downloaded: 0,
                    total_bytes: 18_500_000_000,
                    speed_bps: 0,
                },
            ],
            paused_jobs: vec![QueueJob {
                id: "job-genshin-pack".to_string(),
                install_id: "genshin".to_string(),
                title: "Genshin Impact High-Res Texture Pack".to_string(),
                progress: 0.52,
                bytes_downloaded: 2_600_000_000,
                total_bytes: 5_000_000_000,
                speed_bps: 0,
            }],
            pausing_installs: Vec::new(),
            completed: vec![QueueJob {
                id: "job-genshin-hotfix".to_string(),
                install_id: "genshin".to_string(),
                title: "Genshin Impact 7.2.0 Hotfix".to_string(),
                progress: 1.0,
                bytes_downloaded: 820_000_000,
                total_bytes: 820_000_000,
                speed_bps: 0,
            }],
        },
        MockScenarioPreset::LimitedOffline => QueueSnapshot {
            running: None,
            queued: Vec::new(),
            paused_jobs: vec![QueueJob {
                id: "job-hsr-paused".to_string(),
                install_id: "hsr".to_string(),
                title: "Honkai: Star Rail 4.7.0 Update (Network Limited)".to_string(),
                progress: 0.21,
                bytes_downloaded: 2_100_000_000,
                total_bytes: 10_000_000_000,
                speed_bps: 0,
            }],
            pausing_installs: Vec::new(),
            completed: Vec::new(),
        },
        MockScenarioPreset::EmptyLibrary
        | MockScenarioPreset::PopulatedIdle
        | MockScenarioPreset::RunnerInstalling => QueueSnapshot::default(),
    }
}

fn default_runners(downloading_version: Option<&str>) -> Vec<RunnerGroup> {
    let make_version = |version: &str, installed: bool| {
        let is_downloading = downloading_version == Some(version) && !installed;
        RunnerVersion {
            version: version.to_string(),
            installed,
            downloading: is_downloading,
            progress: if installed {
                1.0
            } else if is_downloading {
                0.25
            } else {
                0.0
            },
        }
    };

    vec![
        RunnerGroup {
            name: "Proton-GE".to_string(),
            description: "GloriousEggroll Proton builds for Linux compatibility".to_string(),
            versions: vec![
                make_version("Proton-GE-9-20", true),
                make_version("Proton-GE-9-18", false),
                make_version("Proton-GE-8-25", false),
            ],
        },
        RunnerGroup {
            name: "Wine-GE".to_string(),
            description: "Wine compatibility builds tuned for Linux desktops".to_string(),
            versions: vec![
                make_version("Wine-GE-8-26", true),
                make_version("Wine-10.0-Staging", false),
            ],
        },
    ]
}

fn default_repositories() -> Vec<RepoEntry> {
    vec![
        RepoEntry {
            id: "repo-official".to_string(),
            name: "HyperX Official Manifests".to_string(),
            url: "https://manifests.hyperx-launcher.example/official.git".to_string(),
            branch: "main".to_string(),
            enabled: true,
            game_count: 5,
        },
        RepoEntry {
            id: "repo-community".to_string(),
            name: "HyperX Linux Community".to_string(),
            url: "https://manifests.hyperx-launcher.example/community.git".to_string(),
            branch: "linux".to_string(),
            enabled: true,
            game_count: 2,
        },
    ]
}

fn default_global_settings() -> GlobalSettings {
    GlobalSettings {
        locale: "en_US".to_string(),
        exit_after_launch: false,
        max_concurrent_downloads: 3,
        max_download_speed_kbps: 0,
        default_install_dir: format!("{BASE_DATA_DIR}/games"),
        default_prefix_dir: format!("{BASE_DATA_DIR}/prefixes"),
        default_runner: "Proton-GE-9-20".to_string(),
    }
}
