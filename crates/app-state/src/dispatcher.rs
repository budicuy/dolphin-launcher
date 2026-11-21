//! Pure synchronous backend event reducer.

use hyperx_domain::BackendEvent;

use crate::library::LibraryState;
use crate::queue::QueueState;
use crate::runners::RunnersState;
use crate::session::SessionState;

/// Target store identified for notification by an incoming event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchTarget {
    Library,
    Queue,
    Runners,
    Session,
    Exit,
    None,
}

/// Pure synchronous state transition handler for unit testing and deterministic dispatch.
///
/// Updates only the state affected by the incoming [`BackendEvent`] and returns the
/// target category if a UI re-render notification is required.
pub fn dispatch_backend_event_sync(
    event: BackendEvent,
    library: &mut LibraryState,
    queue: &mut QueueState,
    runners: &mut RunnersState,
    session: &mut SessionState,
) -> DispatchTarget {
    match event {
        BackendEvent::LibrarySynced(installs) => {
            library.update_installs(installs);
            DispatchTarget::Library
        }
        BackendEvent::CatalogSynced(catalog) => {
            library.set_catalog(catalog);
            DispatchTarget::Library
        }
        BackendEvent::InstallSelected(details) => {
            library.select_install(details.id.clone());
            library.set_details(details);
            DispatchTarget::Library
        }
        BackendEvent::InstallSettingsUpdated {
            install_id,
            settings,
        } => {
            library.set_install_settings(install_id, settings);
            DispatchTarget::Library
        }
        BackendEvent::QueueUpdated(snapshot) => {
            queue.update_snapshot(snapshot);
            DispatchTarget::Queue
        }
        BackendEvent::JobProgress(sample) => {
            if queue.record_progress(sample) {
                DispatchTarget::Queue
            } else {
                DispatchTarget::None
            }
        }
        BackendEvent::RunnerProgress {
            version,
            progress,
            installed,
        } => {
            runners.update_progress(&version, progress, installed);
            DispatchTarget::Runners
        }
        BackendEvent::MediaCacheUpdated {
            game_id,
            video_path,
        } => {
            if let Some(ref vid) = video_path {
                for card in &mut library.installs {
                    if card.game_id == game_id {
                        card.background_video_path = Some(vid.clone());
                    }
                }
                for details in library.details.values_mut() {
                    if details.game_id == game_id {
                        details.background_video_path = Some(vid.clone());
                    }
                }
                for entry in &mut library.catalog {
                    if entry.id == game_id {
                        entry.background_video_path = Some(vid.clone());
                    }
                }
            }
            DispatchTarget::Library
        }
        BackendEvent::SessionChanged {
            connectivity,
            running,
        } => {
            session.update_connectivity(connectivity);
            session.update_running(running);
            DispatchTarget::Session
        }
        BackendEvent::Toast {
            message,
            is_error,
            detail_log,
        } => {
            session.push_notification(message, is_error, detail_log, "backend");
            DispatchTarget::Session
        }
        BackendEvent::RunnersSynced(groups) => {
            runners.set_groups(groups);
            DispatchTarget::Runners
        }
        BackendEvent::GlobalSettingsUpdated(settings) => {
            session.set_global_settings(settings);
            DispatchTarget::Session
        }
        BackendEvent::PresetsSynced(presets) => {
            session.set_env_presets(presets);
            DispatchTarget::Session
        }
        BackendEvent::SteamRuntimesUpdated(runtimes) => {
            session.set_steam_runtimes(runtimes);
            DispatchTarget::Session
        }
        BackendEvent::PrefixesUpdated(prefixes) => {
            session.set_prefixes(prefixes);
            DispatchTarget::Session
        }
        BackendEvent::ExitRequested => DispatchTarget::Exit,
    }
}

#[cfg(test)]
mod tests {
    use hyperx_domain::{
        BackendEvent, ConnectivityStatus, EnvPreset, GameEntry, InstallCard, InstallDetails,
        InstallSettings, JobProgressSample, PrefixEntryInfo, QueueJob, QueueSnapshot, RunnerGroup,
        RunnerVersion, RunningState, SteamRuntimeId, SteamRuntimeInfo,
    };

    use super::*;

    #[test]
    fn dispatcher_routes_events_strictly_to_affected_stores() {
        let mut library = LibraryState::default();
        let mut queue = QueueState::default();
        let mut runners = RunnersState::default();
        let mut session = SessionState::default();

        // 1. LibrarySynced
        let card = InstallCard {
            id: "game-1".into(),
            game_id: "g1".into(),
            display_name: "Game 1".into(),
            icon_path: None,
            background_video_path: None,
            installed_version: "1.0.0".into(),
            latest_version: "1.0.0".into(),
            sort_order: 0,
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::LibrarySynced(vec![card]),
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(library.installs.len(), 1);

        // 2. InstallSelected
        let details = InstallDetails {
            id: "game-1".into(),
            game_id: "g1".into(),
            display_name: "Game 1".into(),
            version: "1.0.0".into(),
            latest_version: Some("1.0.0".into()),
            icon_url: None,
            background_video_path: None,
            version_synced: true,
            install_path: "/games/g1".into(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::InstallSelected(details),
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(library.active_install_id.as_deref(), Some("game-1"));
        assert_eq!(library.active_details().unwrap().version, "1.0.0");

        // 3. QueueUpdated
        let snapshot = QueueSnapshot {
            running: Some(QueueJob {
                id: "job-1".into(),
                install_id: "game-1".into(),
                title: "Downloading".into(),
                progress: 0.5,
                bytes_downloaded: 500,
                total_bytes: 1000,
                speed_bps: 100_000,
            }),
            active_jobs: Vec::new(),
            queued: Vec::new(),
            paused_jobs: Vec::new(),
            pausing_installs: Vec::new(),
            completed: Vec::new(),
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::QueueUpdated(snapshot),
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Queue);
        assert!(queue.snapshot.running.is_some());

        // 4. JobProgress (first tick triggers Queue target, immediate second is throttled)
        let sample = JobProgressSample {
            job_id: "job-1".into(),
            progress: 0.55,
            bytes_downloaded: 550,
            total_bytes: 1000,
            speed_bps: 120_000,
            net_bps: 120_000,
            disk_bps: 120_000,
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::JobProgress(sample.clone()),
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Queue);
        assert_eq!(queue.live_progress_for("job-1", 0.5), 0.55);
        assert_eq!(queue.live_progress_for("job-missing", 0.25), 0.25);

        let target2 = dispatch_backend_event_sync(
            BackendEvent::JobProgress(sample),
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target2, DispatchTarget::None);

        // 5. RunnerProgress
        runners.apply_bootstrap(vec![RunnerGroup {
            name: "Proton".into(),
            description: "Valve Proton".into(),
            versions: vec![RunnerVersion {
                version: "Proton-GE-1".into(),
                installed: false,
                downloading: false,
                progress: 0.0,
            }],
        }]);
        let target = dispatch_backend_event_sync(
            BackendEvent::RunnerProgress {
                version: "Proton-GE-1".into(),
                progress: 0.8,
                installed: false,
            },
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Runners);
        assert!(runners.runner_groups[0].versions[0].downloading);
        assert_eq!(runners.runner_groups[0].versions[0].progress, 0.8);

        // 6. SessionChanged
        let target = dispatch_backend_event_sync(
            BackendEvent::SessionChanged {
                connectivity: ConnectivityStatus::Offline,
                running: RunningState::Running,
            },
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Session);
        assert_eq!(session.connectivity, ConnectivityStatus::Offline);
        assert_eq!(session.running_state, RunningState::Running);

        // 7. Toast
        let target = dispatch_backend_event_sync(
            BackendEvent::Toast {
                message: "Test Toast".into(),
                is_error: false,
                detail_log: Some("diag=test".into()),
            },
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Session);
        assert_eq!(session.active_toasts().len(), 1);
        assert_eq!(session.active_toasts()[0].message, "Test Toast");
        assert_eq!(
            session.active_toasts()[0].detail_log.as_deref(),
            Some("diag=test")
        );
        assert_eq!(session.active_toasts()[0].source, "backend");
        assert_eq!(session.notification_history().len(), 1);
        assert_eq!(session.unread_count(), 1);

        // 8. CatalogSynced, MediaCacheUpdated, InstallSettingsUpdated
        let target = dispatch_backend_event_sync(
            BackendEvent::CatalogSynced(vec![GameEntry {
                id: "g1".into(),
                title: "Game 1".into(),
                description: "Desc".into(),
                icon_url: None,
                background_video_path: None,
                latest_version: "1.0.0".into(),
                installed: true,
                download_size_bytes: 0,
                installed_size_bytes: 0,
            }]),
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(library.catalog.len(), 1);

        let target = dispatch_backend_event_sync(
            BackendEvent::MediaCacheUpdated {
                game_id: "g1".into(),
                video_path: Some("/tmp/bg.mp4".into()),
            },
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(
            library.installs[0].background_video_path.as_deref(),
            Some("/tmp/bg.mp4")
        );
        assert_eq!(
            library
                .details
                .get("game-1")
                .unwrap()
                .background_video_path
                .as_deref(),
            Some("/tmp/bg.mp4")
        );
        assert_eq!(
            library.catalog[0].background_video_path.as_deref(),
            Some("/tmp/bg.mp4")
        );

        let target = dispatch_backend_event_sync(
            BackendEvent::InstallSettingsUpdated {
                install_id: "game-1".into(),
                settings: InstallSettings {
                    install_id: "game-1".into(),
                    target_fps: 144,
                    ..InstallSettings::default()
                },
            },
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(
            library.settings.get("game-1").map(|s| s.target_fps),
            Some(144)
        );

        // 9. LibrarySynced pruning
        let card2 = InstallCard {
            id: "game-2".into(),
            game_id: "g2".into(),
            display_name: "Game 2".into(),
            icon_path: None,
            background_video_path: None,
            installed_version: "1.0.0".into(),
            latest_version: "1.0.0".into(),
            sort_order: 1,
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::LibrarySynced(vec![card2]),
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert!(!library.details.contains_key("game-1"));
        assert!(!library.settings.contains_key("game-1"));
        assert_eq!(library.active_install_id.as_deref(), Some("game-2"));

        // 10. RunnersSynced
        let runner_groups = vec![RunnerGroup {
            name: "Proton-GE".into(),
            description: "GloriousEggroll Proton builds".into(),
            versions: vec![RunnerVersion {
                version: "Proton-GE-9-20".into(),
                installed: true,
                downloading: false,
                progress: 1.0,
            }],
        }];
        let target = dispatch_backend_event_sync(
            BackendEvent::RunnersSynced(runner_groups.clone()),
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Runners);
        assert_eq!(runners.runner_groups, runner_groups);
        assert_eq!(runners.active_category.as_deref(), Some("Proton-GE"));

        // 11. GlobalSettingsUpdated, PresetsSynced, SteamRuntimesUpdated, PrefixesUpdated
        let updated_global = hyperx_domain::GlobalSettings {
            locale: "id_ID".into(),
            after_launch: hyperx_domain::AfterLaunchAction::ExitLauncher,
            max_concurrent_downloads: 4,
            max_download_speed_kbps: 15_000,
            default_install_dir: "/data/games".into(),
            default_prefix_dir: "/data/prefixes".into(),
            default_runner: "Proton-GE-9-20".into(),
            use_shared_prefix: true,
            runners_dir: "/data/runners".into(),
            ..Default::default()
        };
        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::GlobalSettingsUpdated(updated_global.clone()),
                &mut library,
                &mut queue,
                &mut runners,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.global_settings, updated_global);

        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::PresetsSynced(vec![EnvPreset::default()]),
                &mut library,
                &mut queue,
                &mut runners,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.env_presets.len(), 1);

        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::SteamRuntimesUpdated(vec![SteamRuntimeInfo {
                    id: SteamRuntimeId::SteamRt3,
                    name: "Sniper".into(),
                    installed: true,
                    entry_point_ok: true,
                    size_bytes: 1024,
                    version: Some("3.0".into()),
                }]),
                &mut library,
                &mut queue,
                &mut runners,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.steam_runtimes.len(), 1);

        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::PrefixesUpdated(vec![PrefixEntryInfo {
                    name: "default".into(),
                    path: "/prefixes/default".into(),
                    size_bytes: 1024,
                    is_shared: true,
                    used_by_install_ids: vec!["game-1".into()],
                }]),
                &mut library,
                &mut queue,
                &mut runners,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.prefixes.len(), 1);

        // 12. ExitRequested
        let target = dispatch_backend_event_sync(
            BackendEvent::ExitRequested,
            &mut library,
            &mut queue,
            &mut runners,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Exit);
    }
}
