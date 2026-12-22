//! Pure synchronous backend event reducer.

use dolphin_domain::BackendEvent;

use crate::library::LibraryState;
use crate::queue::QueueState;
use crate::session::SessionState;

/// Target store identified for notification by an incoming event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchTarget {
    Library,
    Queue,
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
        BackendEvent::InstallDetailsUpdated(details) => {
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
        BackendEvent::MediaCacheUpdated {
            game_id,
            background_image_path,
        } => {
            if let Some(ref image_path) = background_image_path {
                for card in &mut library.installs {
                    if card.game_id == game_id && !card.has_custom_background {
                        card.background_image_path = Some(image_path.clone());
                    }
                }
                for details in library.details.values_mut() {
                    if details.game_id == game_id && !details.has_custom_background {
                        details.background_image_path = Some(image_path.clone());
                    }
                }
                for entry in &mut library.catalog {
                    if entry.id == game_id {
                        entry.background_image_path = Some(image_path.clone());
                    }
                }
            }
            DispatchTarget::Library
        }
        BackendEvent::GamePatchDateUpdated {
            game_id,
            latest_update,
        } => {
            for entry in &mut library.catalog {
                if entry.id == game_id {
                    entry.overview.latest_update = Some(latest_update.clone());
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
        BackendEvent::InstallSessionsChanged(states) => {
            session.set_running_installs(states);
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
        BackendEvent::NativeProtonUpdated(status) => {
            session.set_native_proton(status);
            DispatchTarget::Session
        }
        BackendEvent::DolphinHudUpdated(status) => {
            session.set_dolphin_hud(status);
            DispatchTarget::Session
        }
        BackendEvent::AppUpdateUpdated(status) => {
            session.set_app_update(status);
            DispatchTarget::Session
        }
        BackendEvent::RestartForUpdateRequested => {
            session.request_restart_for_update();
            DispatchTarget::Session
        }
        BackendEvent::GlobalSettingsUpdated(settings) => {
            session.set_global_settings(settings);
            DispatchTarget::Session
        }
        BackendEvent::PrefixesUpdated(prefixes) => {
            session.set_prefixes(prefixes);
            DispatchTarget::Session
        }
        BackendEvent::XxmiUpdated(overview) => {
            session.set_xxmi(overview);
            DispatchTarget::Session
        }
        BackendEvent::LocalRuntimeUpdated(overview) => {
            session.set_local_runtime(overview);
            DispatchTarget::Session
        }
        BackendEvent::ExitRequested => DispatchTarget::Exit,
    }
}

#[cfg(test)]
mod tests {
    use dolphin_domain::{
        BackendEvent, ConnectivityStatus, GameEntry, InstallCard, InstallDetails,
        InstallSettings, JobProgressSample, NativeProtonStatus, PrefixEntryInfo, QueueJob,
        QueueSnapshot, RunningState,
    };

    use super::*;

    #[test]
    fn dispatcher_routes_events_strictly_to_affected_stores() {
        let mut library = LibraryState::default();
        let mut queue = QueueState::default();
        let mut session = SessionState::default();

        // 1. LibrarySynced
        let card = InstallCard {
            id: "game-1".into(),
            game_id: "g1".into(),
            display_name: "Game 1".into(),
            icon_path: None,
            background_image_path: None,
            installed_version: "1.0.0".into(),
            latest_version: "1.0.0".into(),
            sort_order: 0,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::LibrarySynced(vec![card]),
            &mut library,
            &mut queue,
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
            background_image_path: None,
            version_synced: true,
            install_path: "/games/g1".into(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            has_custom_background: false,
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::InstallSelected(details),
            &mut library,
            &mut queue,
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
            queued: Vec::new(),
            paused_jobs: Vec::new(),
            pausing_installs: Vec::new(),
            completed: Vec::new(),
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::QueueUpdated(snapshot),
            &mut library,
            &mut queue,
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
            phase: None,
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::JobProgress(sample.clone()),
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Queue);
        assert_eq!(queue.live_progress_for("job-1", 0.5), 0.55);
        assert_eq!(queue.live_progress_for("job-missing", 0.25), 0.25);

        let target2 = dispatch_backend_event_sync(
            BackendEvent::JobProgress(sample),
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target2, DispatchTarget::None);

        // 5. SessionChanged & InstallSessionsChanged
        let target = dispatch_backend_event_sync(
            BackendEvent::SessionChanged {
                connectivity: ConnectivityStatus::Offline,
                running: RunningState::Running,
            },
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Session);
        assert_eq!(session.connectivity, ConnectivityStatus::Offline);
        assert_eq!(session.running_state, RunningState::Running);

        let mut running_installs = std::collections::HashMap::new();
        running_installs.insert("game-1".into(), RunningState::Running);
        let target = dispatch_backend_event_sync(
            BackendEvent::InstallSessionsChanged(running_installs),
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Session);
        assert_eq!(session.running_state_for("game-1"), RunningState::Running);
        assert_eq!(session.running_state_for("game-2"), RunningState::Idle);

        // 6. Toast
        let target = dispatch_backend_event_sync(
            BackendEvent::Toast {
                message: "Test Toast".into(),
                is_error: true,
                detail_log: Some("diag=test".into()),
            },
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Session);
        assert_eq!(session.notification_history().len(), 1);
        assert_eq!(session.notification_history()[0].message, "Test Toast");
        assert_eq!(
            session.notification_history()[0].detail_log.as_deref(),
            Some("diag=test")
        );
        assert_eq!(session.notification_history()[0].source, "backend");
        assert_eq!(session.unread_count(), 1);

        // 7. CatalogSynced, MediaCacheUpdated, InstallSettingsUpdated
        let target = dispatch_backend_event_sync(
            BackendEvent::CatalogSynced(vec![GameEntry {
                id: "g1".into(),
                title: "Game 1".into(),
                description: "Desc".into(),
                icon_url: None,
                background_image_path: None,
                overview: dolphin_domain::GameOverviewMetadata::default(),
                latest_version: "1.0.0".into(),
                installed: true,
                download_size_bytes: 0,
                installed_size_bytes: 0,
            }]),
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(library.catalog.len(), 1);

        let target = dispatch_backend_event_sync(
            BackendEvent::MediaCacheUpdated {
                game_id: "g1".into(),
                background_image_path: Some("/tmp/bg.webp".into()),
            },
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(
            library.installs[0].background_image_path.as_deref(),
            Some("/tmp/bg.webp")
        );
        assert_eq!(
            library
                .details
                .get("game-1")
                .unwrap()
                .background_image_path
                .as_deref(),
            Some("/tmp/bg.webp")
        );
        assert_eq!(
            library.catalog[0].background_image_path.as_deref(),
            Some("/tmp/bg.webp")
        );

        // Custom background override must NOT be overwritten by MediaCacheUpdated
        library.installs[0].has_custom_background = true;
        library.installs[0].background_image_path = Some("/tmp/custom_bg.png".into());
        if let Some(d) = library.details.get_mut("game-1") {
            d.has_custom_background = true;
            d.background_image_path = Some("/tmp/custom_bg.png".into());
        }
        let target = dispatch_backend_event_sync(
            BackendEvent::MediaCacheUpdated {
                game_id: "g1".into(),
                background_image_path: Some("/tmp/cdn_bg.webp".into()),
            },
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(
            library.installs[0].background_image_path.as_deref(),
            Some("/tmp/custom_bg.png")
        );
        assert_eq!(
            library
                .details
                .get("game-1")
                .unwrap()
                .background_image_path
                .as_deref(),
            Some("/tmp/custom_bg.png")
        );

        let target = dispatch_backend_event_sync(
            BackendEvent::GamePatchDateUpdated {
                game_id: "g1".into(),
                latest_update: "2026-10-23".into(),
            },
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(
            library.catalog[0].overview.latest_update.as_deref(),
            Some("2026-10-23")
        );

        let target = dispatch_backend_event_sync(
            BackendEvent::InstallSettingsUpdated {
                install_id: "game-1".into(),
                settings: InstallSettings {
                    install_id: "game-1".into(),
                    enable_mangohud: true,
                    ..InstallSettings::default()
                },
            },
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(
            library.settings.get("game-1").map(|s| s.enable_mangohud),
            Some(true)
        );

        // 8. LibrarySynced pruning
        let card2 = InstallCard {
            id: "game-2".into(),
            game_id: "g2".into(),
            display_name: "Game 2".into(),
            icon_path: None,
            background_image_path: None,
            installed_version: "1.0.0".into(),
            latest_version: "1.0.0".into(),
            sort_order: 1,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        };
        let target = dispatch_backend_event_sync(
            BackendEvent::LibrarySynced(vec![card2]),
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Library);
        assert!(!library.details.contains_key("game-1"));
        assert!(!library.settings.contains_key("game-1"));
        assert_eq!(library.active_install_id.as_deref(), Some("game-2"));

        // 9. NativeProtonUpdated, GlobalSettingsUpdated, PrefixesUpdated
        let proton_status = NativeProtonStatus {
            installed: true,
            version: Some("dolphin-proton-11.0".into()),
            path: Some("/usr/share/dolphin-proton".into()),
            ..Default::default()
        };
        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::NativeProtonUpdated(proton_status.clone()),
                &mut library,
                &mut queue,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.native_proton, proton_status);

        let hud_status = dolphin_domain::DolphinHudStatus {
            installed: true,
            version: Some("v0.1.0".into()),
            path: Some("/data/dolphin-hud/current".into()),
            health: dolphin_domain::DolphinHudHealth::Healthy,
            ..Default::default()
        };
        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::DolphinHudUpdated(hud_status.clone()),
                &mut library,
                &mut queue,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.dolphin_hud, hud_status);

        let updated_global = dolphin_domain::GlobalSettings {
            locale: "id_ID".into(),
            after_launch: dolphin_domain::AfterLaunchAction::ExitLauncher,
            max_download_speed_kbps: 15_000,
            default_install_dir: "/data/games".into(),
            default_prefix_dir: "/data/prefixes".into(),
            ..Default::default()
        };
        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::GlobalSettingsUpdated(updated_global.clone()),
                &mut library,
                &mut queue,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.global_settings, updated_global);

        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::PrefixesUpdated(vec![PrefixEntryInfo {
                    name: "default".into(),
                    path: "/prefixes/default".into(),
                    size_bytes: 1024,
                    is_shared: true,
                    is_legacy: false,
                    used_by_install_ids: vec!["game-1".into()],
                    per_game_sizes: std::collections::HashMap::new(),
                }]),
                &mut library,
                &mut queue,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.prefixes.len(), 1);

        // 10. ExitRequested
        let target = dispatch_backend_event_sync(
            BackendEvent::ExitRequested,
            &mut library,
            &mut queue,
            &mut session,
        );
        assert_eq!(target, DispatchTarget::Exit);
    }

    #[test]
    fn install_details_updated_stores_optional_packages_without_changing_active_install() {
        let mut library = LibraryState::default();
        let mut queue = QueueState::default();
        let mut session = SessionState::default();

        library.select_install("game-a".into());
        let details_b = InstallDetails {
            id: "game-b".into(),
            game_id: "wuwa".into(),
            display_name: "Wuthering Waves".into(),
            version: "2.0.0".into(),
            latest_version: Some("2.0.0".into()),
            icon_url: None,
            background_image_path: None,
            version_synced: true,
            install_path: "/games/wuwa".into(),
            installed_size_bytes: 1024,
            selected_optional_packages: vec!["audio_jp".into(), "quality_hd".into()],
            is_local_game: false,
            has_custom_background: false,
        };

        let target = dispatch_backend_event_sync(
            BackendEvent::InstallDetailsUpdated(details_b),
            &mut library,
            &mut queue,
            &mut session,
        );

        assert_eq!(target, DispatchTarget::Library);
        assert_eq!(library.active_install_id.as_deref(), Some("game-a"));
        assert_eq!(
            library
                .details
                .get("game-b")
                .map(|d| d.selected_optional_packages.as_slice()),
            Some(&["audio_jp".to_string(), "quality_hd".to_string()][..])
        );
    }

    #[test]
    fn dispatch_app_update_and_restart_nonce_updates_session() {
        let mut library = LibraryState::default();
        let mut queue = QueueState::default();
        let mut session = SessionState::default();

        let status = dolphin_domain::AppUpdateStatus {
            current_version: "0.1.0".into(),
            current_commit: "abc123def456".into(),
            current_channel: "stable".into(),
            channel: dolphin_domain::UpdateChannel::Beta,
            latest_version: Some("0.1.0".into()),
            latest_commit: Some("deadbeef1234".into()),
            update_available: true,
            is_channel_switch: true,
            release_notes: Some("Beta build".into()),
            published_at: None,
            changelog_history: Vec::new(),
            managed_install: true,
            unmanaged_reason: None,
            operation: dolphin_domain::AppUpdateOperationState::ReadyToRestart,
            latest_download_size_bytes: None,
        };

        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::AppUpdateUpdated(status.clone()),
                &mut library,
                &mut queue,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.app_update, status);
        assert_eq!(session.restart_for_update_nonce, 0);

        assert_eq!(
            dispatch_backend_event_sync(
                BackendEvent::RestartForUpdateRequested,
                &mut library,
                &mut queue,
                &mut session,
            ),
            DispatchTarget::Session
        );
        assert_eq!(session.restart_for_update_nonce, 1);
    }
}
