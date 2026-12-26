    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    use gpui::{AppContext, WindowOptions};
    use dolphin_backend_api::BackendFuture;
    use dolphin_domain::{
        AppUpdateOperationState, AppUpdateStatus, BackendError, BackendEvent, BootstrapSnapshot,
        CreateInstallRequest, ExternalTarget, GameAction, GamePreflightInfo, InstallCard,
        InstallDetails, InstallId, InstallSettingPatch, OptionalPackAction, PrefixEntryInfo,
        QueueCommand, ShaderCacheInfo, UninstallOptions, VerifyScope,
    };

    use crate::assets::DolphinAssets;

    #[test]
    fn settings_category_badge_count_marks_only_proton_hud_and_updates_categories() {
        let proton = NativeProtonStatus {
            update_available: true,
            ..NativeProtonStatus::default()
        };
        let hud = DolphinHudStatus {
            installed: true,
            update_available: true,
            ..DolphinHudStatus::default()
        };
        let app_update = AppUpdateStatus {
            update_available: true,
            ..AppUpdateStatus::default()
        };
        let app_ready = AppUpdateStatus {
            update_available: false,
            operation: AppUpdateOperationState::ReadyToRestart,
            ..AppUpdateStatus::default()
        };

        for cat in SettingsCategory::ALL {
            let expected = match cat {
                SettingsCategory::Proton
                | SettingsCategory::DolphinHud
                | SettingsCategory::Updates => 1,
                SettingsCategory::General
                | SettingsCategory::Downloads
                | SettingsCategory::Storage
                | SettingsCategory::LocalGame
                | SettingsCategory::Xxmi
                | SettingsCategory::About => 0,
            };
            assert_eq!(
                settings_category_badge_count(cat, &proton, &hud, &app_update),
                expected
            );
            assert_eq!(
                settings_category_badge_count(cat, &proton, &hud, &app_ready),
                expected
            );
            assert_eq!(
                settings_category_badge_count(
                    cat,
                    &NativeProtonStatus::default(),
                    &DolphinHudStatus::default(),
                    &AppUpdateStatus::default()
                ),
                0
            );
        }
    }

    pub(super) struct MockSettingsBackend {
        patches: Mutex<Vec<GlobalSettingsPatch>>,
        check_app_update_calls: Mutex<usize>,
        check_proton_update_calls: Mutex<usize>,
        check_hud_update_calls: Mutex<usize>,
        check_xxmi_updates_calls: Mutex<usize>,
        check_app_update_gate: Mutex<Option<async_channel::Receiver<()>>>,
        check_proton_update_gate: Mutex<Option<async_channel::Receiver<()>>>,
        check_hud_update_gate: Mutex<Option<async_channel::Receiver<()>>>,
        check_xxmi_updates_gate: Mutex<Option<async_channel::Receiver<()>>>,
        install_app_update_calls: Mutex<usize>,
        request_restart_calls: Mutex<usize>,
        check_app_update_result: Mutex<Result<AppUpdateStatus, BackendError>>,
        install_app_update_result: Mutex<Result<AppUpdateStatus, BackendError>>,
        request_restart_result: Mutex<Result<(), BackendError>>,
        delete_dolphin_hud_calls: Mutex<usize>,
        delete_xxmi_calls: Mutex<Vec<dolphin_domain::XxmiDeleteMode>>,
        delete_xxmi_package_calls: Mutex<Vec<(dolphin_domain::XxmiPackageId, dolphin_domain::XxmiDeleteMode)>>,
        xxmi_download_options_calls: Mutex<Vec<(dolphin_domain::XxmiPackageId, bool)>>,
        repair_app_update_calls: Mutex<usize>,
        repair_app_update_result: Mutex<Result<AppUpdateStatus, BackendError>>,
        open_external_calls: Mutex<Vec<ExternalTarget>>,
        remove_install_result: Mutex<Result<(), BackendError>>,
    }

    impl MockSettingsBackend {
        pub(super) fn new() -> Self {
            Self {
                patches: Mutex::new(Vec::new()),
                check_app_update_calls: Mutex::new(0),
                check_proton_update_calls: Mutex::new(0),
                check_hud_update_calls: Mutex::new(0),
                check_xxmi_updates_calls: Mutex::new(0),
                check_app_update_gate: Mutex::new(None),
                check_proton_update_gate: Mutex::new(None),
                check_hud_update_gate: Mutex::new(None),
                check_xxmi_updates_gate: Mutex::new(None),
                install_app_update_calls: Mutex::new(0),
                request_restart_calls: Mutex::new(0),
                check_app_update_result: Mutex::new(Ok(AppUpdateStatus::default())),
                install_app_update_result: Mutex::new(Ok(AppUpdateStatus::default())),
                request_restart_result: Mutex::new(Ok(())),
                delete_dolphin_hud_calls: Mutex::new(0),
                delete_xxmi_calls: Mutex::new(Vec::new()),
                delete_xxmi_package_calls: Mutex::new(Vec::new()),
                xxmi_download_options_calls: Mutex::new(Vec::new()),
                repair_app_update_calls: Mutex::new(0),
                repair_app_update_result: Mutex::new(Ok(AppUpdateStatus::default())),
                open_external_calls: Mutex::new(Vec::new()),
                remove_install_result: Mutex::new(Ok(())),
            }
        }

        fn check_app_update_count(&self) -> usize {
            *self
                .check_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
        }
    }

    fn ready<T: Send + 'static>(value: T) -> BackendFuture<T> {
        Box::pin(async move { value })
    }

    impl LauncherBackend for MockSettingsBackend {
        fn bootstrap(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
            ready(Err(BackendError::Validation("unused".into())))
        }
        fn select_install(&self, _id: &str) -> BackendFuture<Result<InstallDetails, BackendError>> {
            ready(Err(BackendError::Validation("unused".into())))
        }
        fn add_install(
            &self,
            _req: CreateInstallRequest,
        ) -> BackendFuture<Result<InstallId, BackendError>> {
            ready(Err(BackendError::Validation("unused".into())))
        }
        fn reorder_installs(
            &self,
            _ordered_ids: Vec<InstallId>,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn update_install_setting(
            &self,
            _id: &str,
            _patch: InstallSettingPatch,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn remove_install(
            &self,
            _id: &str,
            _opts: UninstallOptions,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(
                self.remove_install_result
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone(),
            )
        }
        fn resolve_game_preflight(
            &self,
            _game_id: &str,
            _install_dir: &str,
        ) -> BackendFuture<Result<GamePreflightInfo, BackendError>> {
            ready(Err(BackendError::Validation("unused".into())))
        }
        fn verify_install(
            &self,
            _install_id: &str,
            _scope: VerifyScope,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn manage_optional_package(
            &self,
            _install_id: &str,
            _package_id: &str,
            _action: OptionalPackAction,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn trigger_game_action(
            &self,
            _install_id: &str,
            _action: GameAction,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn queue_command(&self, _cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn delete_prefix(&self, _prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn delete_game_data_in_prefix(
            &self,
            _prefix_name: &str,
            _install_id: &str,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn update_global_settings(
            &self,
            patch: GlobalSettingsPatch,
        ) -> BackendFuture<Result<(), BackendError>> {
            self.patches
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(patch);
            ready(Ok(()))
        }
        fn open_external(
            &self,
            target: ExternalTarget,
        ) -> BackendFuture<Result<(), BackendError>> {
            self.open_external_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(target);
            ready(Ok(()))
        }
        fn get_shader_cache_info(
            &self,
            _install_id: &str,
        ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
            ready(Ok(ShaderCacheInfo::default()))
        }
        fn open_shader_cache_dir(
            &self,
            _install_id: &str,
        ) -> BackendFuture<Result<(), BackendError>> {
            ready(Ok(()))
        }
        fn clear_shader_cache(
            &self,
            _install_id: &str,
        ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
            ready(Ok(ShaderCacheInfo::default()))
        }
        fn check_proton_update(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
            *self
                .check_proton_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let gate = self
                .check_proton_update_gate
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            Box::pin(async move {
                if let Some(rx) = gate {
                    let _ = rx.recv().await;
                }
                Ok(NativeProtonStatus::default())
            })
        }
        fn check_dolphin_hud_update(
            &self,
        ) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
            *self
                .check_hud_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let gate = self
                .check_hud_update_gate
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            Box::pin(async move {
                if let Some(rx) = gate {
                    let _ = rx.recv().await;
                }
                Ok(DolphinHudStatus::default())
            })
        }
        fn check_xxmi_updates(
            &self,
        ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
            *self
                .check_xxmi_updates_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let gate = self
                .check_xxmi_updates_gate
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            Box::pin(async move {
                if let Some(rx) = gate {
                    let _ = rx.recv().await;
                }
                Ok(dolphin_domain::XxmiOverview::default())
            })
        }
        fn install_or_update_proton(
            &self,
        ) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
            ready(Ok(NativeProtonStatus::default()))
        }
        fn repair_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
            ready(Ok(NativeProtonStatus::default()))
        }
        fn check_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
            *self
                .check_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let res = self
                .check_app_update_result
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            let gate = self
                .check_app_update_gate
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            Box::pin(async move {
                if let Some(rx) = gate {
                    let _ = rx.recv().await;
                }
                res
            })
        }
        fn install_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
            *self
                .install_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let res = self
                .install_app_update_result
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            ready(res)
        }
        fn request_restart_for_update(&self) -> BackendFuture<Result<(), BackendError>> {
            *self
                .request_restart_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let res = self
                .request_restart_result
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            ready(res)
        }
        fn repair_app_update(&self) -> BackendFuture<Result<AppUpdateStatus, BackendError>> {
            *self
                .repair_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            let res = self
                .repair_app_update_result
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            ready(res)
        }
        fn delete_dolphin_hud(&self) -> BackendFuture<Result<DolphinHudStatus, BackendError>> {
            *self
                .delete_dolphin_hud_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner()) += 1;
            ready(Ok(DolphinHudStatus::default()))
        }
        fn delete_xxmi(
            &self,
            mode: dolphin_domain::XxmiDeleteMode,
        ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
            self.delete_xxmi_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(mode);
            ready(Ok(dolphin_domain::XxmiOverview::default()))
        }
        fn delete_xxmi_package(
            &self,
            pkg: dolphin_domain::XxmiPackageId,
            mode: dolphin_domain::XxmiDeleteMode,
        ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
            self.delete_xxmi_package_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push((pkg, mode));
            ready(Ok(dolphin_domain::XxmiOverview::default()))
        }
        fn download_or_update_xxmi_package_with_options(
            &self,
            pkg: dolphin_domain::XxmiPackageId,
            clean_existing_user_data: bool,
        ) -> BackendFuture<Result<dolphin_domain::XxmiOverview, BackendError>> {
            self.xxmi_download_options_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push((pkg, clean_existing_user_data));
            ready(Ok(dolphin_domain::XxmiOverview::default()))
        }
        fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent> {
            async_channel::unbounded().1
        }
    }

    fn open_test_panel(
        cx: &mut App,
        backend: Arc<dyn LauncherBackend>,
        prefixes: Vec<PrefixEntryInfo>,
        installs: Vec<InstallCard>,
    ) -> (gpui::WindowHandle<SettingsPanel>, Entity<SessionEntity>) {
        cx.set_global(DesignTokens::default());
        let library = cx.new(|_| {
            LibraryEntity(dolphin_app_state::LibraryState {
                installs,
                details: HashMap::new(),
                ..Default::default()
            })
        });
        let session = cx.new(|_| {
            SessionEntity(dolphin_app_state::SessionState {
                prefixes,
                ..Default::default()
            })
        });
        let lib_c = library.clone();
        let sess_c = session.clone();
        let win = cx
            .open_window(WindowOptions::default(), move |_window, cx| {
                cx.new(|cx| SettingsPanel::new(backend, lib_c, sess_c, cx))
            })
            .expect("headless SettingsPanel window opens");
        (win, session)
    }

    #[test]
    fn all_settings_svg_icons_exist_and_have_no_text_tags() {
        let mut required_icons = vec![
            "icons/minus.svg",
            "icons/plus.svg",
            "icons/chevron-left.svg",
            "icons/chevron-right.svg",
            "icons/refresh.svg",
            "icons/trash.svg",
            "icons/folder.svg",
            "icons/download.svg",
            "icons/sliders.svg",
            "icons/cpu.svg",
            "icons/layers.svg",
        ];
        for cat in SettingsCategory::ALL {
            required_icons.push(cat.icon_path());
        }

        for path in required_icons {
            let asset = DolphinAssets::get(path)
                .unwrap_or_else(|| panic!("missing embedded SVG asset: {path}"));
            let content = std::str::from_utf8(&asset.data)
                .unwrap_or_else(|_| panic!("invalid UTF-8 in SVG asset: {path}"));
            assert!(
                content.contains("<svg"),
                "asset {path} must contain <svg element"
            );
            assert!(
                !content.contains("<text") && !content.contains("<tspan"),
                "asset {path} must be pure vector without <text> or <tspan> tags"
            );
        }
    }

    #[test]
    fn parse_changelog_lines_formats_headings_bullets_and_strips_markdown_noise() {
        let body = "### Added\n- **Aniimo (Global)** support with `7z` extraction\n---\n* Fixed `G:` drive mapping\nPlain note line\n";
        let lines = parse_changelog_lines(body);
        assert_eq!(
            lines,
            vec![
                ChangelogLine::Heading("Added".to_string()),
                ChangelogLine::Bullet("Aniimo (Global) support with 7z extraction".to_string()),
                ChangelogLine::Bullet("Fixed G: drive mapping".to_string()),
                ChangelogLine::Text("Plain note line".to_string()),
            ]
        );
        assert_eq!(format_release_date("2026-12-14T08:53:39Z"), "2026-12-14");
    }

    #[test]
    fn size_badge_renders_only_when_download_size_known() {
        let t = DesignTokens::default();
        assert!(render_download_size_badge(None, &t).is_none());
        assert!(render_download_size_badge(Some(0), &t).is_none());
        assert!(render_download_size_badge(Some(1_150_000), &t).is_some());

        assert_eq!(download_size_badge_label(None), None);
        assert_eq!(download_size_badge_label(Some(0)), None);
        assert_eq!(
            download_size_badge_label(Some(1_150_000)).as_deref(),
            Some("1.1 MB")
        );
        assert_eq!(
            download_size_badge_label(Some(412 * 1024 * 1024)).as_deref(),
            Some("412.0 MB")
        );

        let backend = Arc::new(MockSettingsBackend::new());
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, session) = open_test_panel(cx, backend, Vec::new(), Vec::new());
                    session.update(cx, |s, _| {
                        s.native_proton.latest_download_size_bytes = Some(412 * 1024 * 1024);
                        s.dolphin_hud.latest_download_size_bytes = Some(1_150_000);
                        s.app_update.latest_download_size_bytes = Some(0);
                    });
                    win.update(cx, |panel, _window, cx| {
                        let t = *cx.tokens();
                        let _proton_items = panel.render_proton_category(&t, cx);
                        let _hud_items = panel.render_dolphin_hud_category(&t, cx);
                        let _update_items = panel.render_updates_category(&t, cx);
                    })
                    .unwrap();
                    cx.quit();
                });
            })
            .detach();
        });
    }

#[test]
fn storage_game_breakdown_uses_top_4_catalog_plus_local_game_without_other() {
    use dolphin_domain::InstallStorageSummary;
    let summaries = vec![
        InstallStorageSummary {
            install_id: "g1".into(),
            display_name: "Genshin Impact".into(),
            install_path: "/games/g1".into(),
            size_bytes: 100,
            is_local_game: false,
        },
        InstallStorageSummary {
            install_id: "g2".into(),
            display_name: "HSR".into(),
            install_path: "/games/g2".into(),
            size_bytes: 90,
            is_local_game: false,
        },
        InstallStorageSummary {
            install_id: "g3".into(),
            display_name: "ZZZ".into(),
            install_path: "/games/g3".into(),
            size_bytes: 80,
            is_local_game: false,
        },
        InstallStorageSummary {
            install_id: "g4".into(),
            display_name: "WuWa".into(),
            install_path: "/games/g4".into(),
            size_bytes: 70,
            is_local_game: false,
        },
        InstallStorageSummary {
            install_id: "g5".into(),
            display_name: "GFL2".into(),
            install_path: "/games/g5".into(),
            size_bytes: 60,
            is_local_game: false,
        },
        InstallStorageSummary {
            install_id: "l1".into(),
            display_name: "Indie A".into(),
            install_path: "/local/a".into(),
            size_bytes: 30,
            is_local_game: true,
        },
        InstallStorageSummary {
            install_id: "l2".into(),
            display_name: "Indie B".into(),
            install_path: "/local/b".into(),
            size_bytes: 20,
            is_local_game: true,
        },
    ];

    let (total, segs) = storage::build_game_breakdown(&summaries, "Local Game");
    assert_eq!(total, 450);
    let labels: Vec<&str> = segs.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(
        labels,
        vec!["Genshin Impact", "HSR", "ZZZ", "WuWa", "Local Game"]
    );
    assert_eq!(segs[4].size_bytes, 50);
    assert!(!labels.contains(&"Lainnya"));
    assert!(!labels.contains(&"Other"));
}

#[test]
fn storage_game_breakdown_shows_up_to_5_catalog_when_no_local_games_exist() {
    use dolphin_domain::InstallStorageSummary;
    let summaries: Vec<InstallStorageSummary> = (1..=6)
        .map(|i| InstallStorageSummary {
            install_id: format!("g{i}"),
            display_name: format!("Game {i}"),
            install_path: format!("/games/g{i}"),
            size_bytes: (100 - i * 10) as u64,
            is_local_game: false,
        })
        .collect();

    let (total, segs) = storage::build_game_breakdown(&summaries, "Local Game");
    assert_eq!(total, 390);
    assert_eq!(segs.len(), 5);
    assert_eq!(segs[0].label, "Game 1");
    assert_eq!(segs[4].label, "Game 5");
}

#[test]
fn storage_prefix_breakdown_combines_legacy_prefixes() {
    let prefixes = vec![
        PrefixEntryInfo {
            name: "p1".into(),
            path: "/pfx/p1".into(),
            size_bytes: 500,
            is_shared: false,
            is_legacy: false,
            used_by_install_ids: vec![],
            per_game_sizes: std::collections::HashMap::new(),
        },
        PrefixEntryInfo {
            name: "SHARED".into(),
            path: "/pfx/SHARED".into(),
            size_bytes: 120,
            is_shared: true,
            is_legacy: true,
            used_by_install_ids: vec![],
            per_game_sizes: std::collections::HashMap::new(),
        },
        PrefixEntryInfo {
            name: "OLD".into(),
            path: "/pfx/OLD".into(),
            size_bytes: 80,
            is_shared: false,
            is_legacy: true,
            used_by_install_ids: vec![],
            per_game_sizes: std::collections::HashMap::new(),
        },
    ];

    let (total, segs) =
        storage::build_prefix_breakdown(&prefixes, |p| p.name.clone(), "Legacy");
    assert_eq!(total, 700);
    assert_eq!(segs.len(), 2);
    assert_eq!(segs[0].label, "p1");
    assert_eq!(segs[1].label, "Legacy");
    assert_eq!(segs[1].size_bytes, 200);
}

#[test]
fn storage_split_size_value_unit_splits_formatted_bytes() {
    let (num, unit) = storage::split_size_value_unit(0);
    assert!(!num.is_empty());
    assert!(!unit.is_empty());
    let (num2, unit2) = storage::split_size_value_unit(556 * 1024 * 1024 * 1024);
    assert_eq!(unit2, "GB");
    assert!(num2.starts_with("556"));
}

#[test]
fn storage_menu_flips_upward_for_last_two_rows_on_longer_lists() {
    assert!(!storage::should_open_menu_upward(0, 1));
    assert!(!storage::should_open_menu_upward(1, 2));
    assert!(!storage::should_open_menu_upward(0, 3));
    assert!(storage::should_open_menu_upward(1, 3));
    assert!(storage::should_open_menu_upward(2, 3));
    assert!(!storage::should_open_menu_upward(7, 10));
    assert!(storage::should_open_menu_upward(8, 10));
    assert!(storage::should_open_menu_upward(9, 10));
}

#[test]
fn storage_game_settings_menu_item_defers_callback_without_reentrant_panic() {
    let backend = Arc::new(MockSettingsBackend::new());
    let card = InstallCard {
        id: "genshin".into(),
        game_id: "genshin".into(),
        display_name: "Genshin Impact".into(),
        icon_path: None,
        background_image_path: None,
        installed_version: "5.0.0".into(),
        latest_version: "5.0.0".into(),
        sort_order: 0,
        is_local_game: false,
        has_custom_background: false,
        last_played_at: None,
    };
    let opened = Rc::new(std::cell::RefCell::new(None::<String>));
    let opened_cb = Rc::clone(&opened);

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (win, _) = cx.update(|cx| open_test_panel(cx, backend, Vec::new(), vec![card]));
            cx.update(|cx| {
                win.update(cx, |panel, _, cx| {
                    let panel_for_cb = cx.entity();
                    panel.set_on_open_game_settings(Rc::new(move |install_id, cx| {
                        // Mimics GamepadShell::open_settings_for_install -> reset_drawer_immediate.
                        panel_for_cb.update(cx, |p, cx| p.reset_state(cx));
                        *opened_cb.borrow_mut() = Some(install_id);
                    }));
                    dolphin_components::focus::init_focus_engine(cx);
                    panel.select_category(SettingsCategory::Storage, cx);
                    panel.storage_open_row_menu = Some("game_genshin".to_string());
                    panel.storage_menu_index = 1; // Game Settings
                })
                .unwrap();
                let _ = cx.update_window(win.into(), |_, window, cx| {
                    let _ = window.draw(cx);
                    let res = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Activate,
                        dolphin_components::focus::FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert!(res.handled);
                });
            });
            cx.update(|cx| {
                assert_eq!(opened.borrow().as_deref(), Some("genshin"));
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn storage_uninstall_error_keeps_row_and_emits_toast() {
    let backend = Arc::new(MockSettingsBackend::new());
    *backend
        .remove_install_result
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = Err(BackendError::Validation(
        "Close game first".to_string(),
    ));
    let summary = dolphin_domain::InstallStorageSummary {
        install_id: "genshin".into(),
        display_name: "Genshin Impact".into(),
        install_path: "/games/genshin".into(),
        size_bytes: 1024,
        is_local_game: false,
    };

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (win, session) = cx.update(|cx| open_test_panel(cx, backend, Vec::new(), Vec::new()));
            cx.update(|cx| {
                win.update(cx, |panel, _window, cx| {
                    panel.storage_summaries = vec![summary];
                    panel.execute_storage_uninstall("genshin".to_string(), false, cx);
                })
                .unwrap();
            });
            cx.background_executor()
                .timer(std::time::Duration::from_millis(20))
                .await;
            cx.update(|cx| {
                win.update(cx, |panel, _window, _cx| {
                    assert_eq!(panel.storage_summaries.len(), 1);
                    assert_eq!(panel.storage_summaries[0].install_id, "genshin");
                })
                .unwrap();
                let toasts = session.read(cx).notification_history().to_vec();
                assert!(
                    toasts.iter().any(|t| t.is_error && t.message.contains("Close game first")),
                    "expected error toast, got {toasts:?}"
                );
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn storage_row_menu_actions_defer_without_reentrant_panic() {
    let backend = Arc::new(MockSettingsBackend::new());
    let card = InstallCard {
        id: "hsr".into(),
        game_id: "hsr".into(),
        display_name: "Honkai: Star Rail".into(),
        icon_path: None,
        background_image_path: None,
        installed_version: "3.0.0".into(),
        latest_version: "3.0.0".into(),
        sort_order: 0,
        is_local_game: false,
        has_custom_background: false,
        last_played_at: None,
    };
    let ran = Rc::new(std::cell::Cell::new(false));
    let ran_cb = Rc::clone(&ran);

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (win, _) = cx.update(|cx| open_test_panel(cx, backend, Vec::new(), vec![card]));
            cx.update(|cx| {
                win.update(cx, |panel, _window, cx| {
                    let panel_for_cb = cx.entity();
                    panel.set_on_open_game_settings(Rc::new(move |_, cx| {
                        panel_for_cb.update(cx, |p, cx| p.reset_state(cx));
                        ran_cb.set(true);
                    }));
                    dolphin_components::focus::init_focus_engine(cx);
                    panel.select_category(SettingsCategory::Storage, cx);
                    panel.storage_open_row_menu = Some("game_hsr".to_string());
                    panel.storage_menu_index = 1;
                })
                .unwrap();
                let _ = cx.update_window(win.into(), |_, window, cx| {
                    let _ = window.draw(cx);
                    let res = dolphin_components::focus::FocusEngine::dispatch_command(
                        dolphin_components::focus::FocusCommand::Activate,
                        dolphin_components::focus::FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert!(res.handled);
                });
            });
            cx.background_executor()
                .timer(std::time::Duration::from_millis(20))
                .await;
            cx.update(|cx| {
                assert!(ran.get());
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn check_update_rows_stay_visible_and_show_optimistic_checking_state() {
    let (app_tx, app_rx) = async_channel::bounded(1);
    let (proton_tx, proton_rx) = async_channel::bounded(1);
    let (hud_tx, hud_rx) = async_channel::bounded(1);
    let (xxmi_tx, xxmi_rx) = async_channel::bounded(1);
    let backend = Arc::new(MockSettingsBackend::new());
    *backend.check_app_update_gate.lock().unwrap() = Some(app_rx);
    *backend.check_app_update_result.lock().unwrap() =
        Err(BackendError::Network("simulated failure".into()));
    *backend.check_proton_update_gate.lock().unwrap() = Some(proton_rx);
    *backend.check_hud_update_gate.lock().unwrap() = Some(hud_rx);
    *backend.check_xxmi_updates_gate.lock().unwrap() = Some(xxmi_rx);
    let backend_dyn: Arc<dyn LauncherBackend> = backend.clone();

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (win, session) =
                cx.update(|cx| open_test_panel(cx, backend_dyn, Vec::new(), Vec::new()));

            cx.update(|cx| {
                assert_eq!(
                    helpers::check_update_button_label_key(false),
                    "home.check_update"
                );
                assert_eq!(
                    helpers::check_update_button_label_key(true),
                    "common.checking_ellipsis"
                );

                // Even when backend reports Checking, check buttons stay rendered on screen
                // (disabled while checking, re-registering as focusable once Idle).
                dolphin_components::focus::init_focus_engine(cx);
                let scope = dolphin_components::focus::FocusScopeId::from("settings_panel");
                for (cat, btn_id) in [
                    (SettingsCategory::Updates, "gp_set_app_check_btn"),
                    (SettingsCategory::Proton, "gp_set_proton_check_btn"),
                    (SettingsCategory::DolphinHud, "gp_set_hud_check_btn"),
                ] {
                    session.update(cx, |s, _| {
                        s.app_update.operation = AppUpdateOperationState::Idle;
                        s.native_proton.operation = ProtonOperationState::Idle;
                        s.dolphin_hud.operation = DolphinHudOperationState::Idle;
                    });
                    win.update(cx, |panel, _, cx| {
                        panel.select_category(cat, cx);
                    })
                    .unwrap();
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                    });
                    assert!(
                        cx.global::<dolphin_components::focus::FocusEngine>()
                            .scope_nodes(&scope)
                            .iter()
                            .any(|n| n.id.as_str() == btn_id),
                        "missing {btn_id}"
                    );
                    session.update(cx, |s, _| {
                        s.app_update.operation = AppUpdateOperationState::Checking;
                        s.native_proton.operation = ProtonOperationState::Checking;
                        s.dolphin_hud.operation = DolphinHudOperationState::Checking;
                    });
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                    });
                    assert!(
                        !cx.global::<dolphin_components::focus::FocusEngine>()
                            .scope_nodes(&scope)
                            .iter()
                            .any(|n| n.id.as_str() == btn_id),
                        "{btn_id} should be disabled while checking"
                    );
                }

                // Reset backend state to Idle so optimistic UI flags are tested independently.
                session.update(cx, |s, _| {
                    s.app_update.operation = AppUpdateOperationState::Idle;
                    s.native_proton.operation = ProtonOperationState::Idle;
                    s.dolphin_hud.operation = DolphinHudOperationState::Idle;
                });

                win.update(cx, |panel, _, cx| {
                    assert_eq!(
                        panel.app_update_check_state(&session.read(cx).app_update),
                        (false, false)
                    );
                    assert_eq!(
                        panel.proton_check_state(&session.read(cx).native_proton),
                        (false, false)
                    );
                    assert_eq!(
                        panel.hud_check_state(&session.read(cx).dolphin_hud),
                        (false, false)
                    );
                    assert_eq!(
                        panel.xxmi_check_state(&session.read(cx).xxmi),
                        (false, false)
                    );

                    panel.check_app_update(cx);
                    panel.check_app_update(cx);
                    panel.check_proton_update(cx);
                    panel.check_proton_update(cx);
                    panel.check_dolphin_hud_update(cx);
                    panel.check_dolphin_hud_update(cx);
                    panel.check_xxmi_updates(cx);
                    panel.check_xxmi_updates(cx);

                    assert_eq!(
                        panel.app_update_check_state(&session.read(cx).app_update),
                        (true, true)
                    );
                    assert_eq!(
                        panel.proton_check_state(&session.read(cx).native_proton),
                        (true, true)
                    );
                    assert_eq!(
                        panel.hud_check_state(&session.read(cx).dolphin_hud),
                        (true, true)
                    );
                    assert_eq!(
                        panel.xxmi_check_state(&session.read(cx).xxmi),
                        (true, true)
                    );
                })
                .unwrap();
            });

            let _ = app_tx.send(()).await;
            let _ = proton_tx.send(()).await;
            let _ = hud_tx.send(()).await;
            let _ = xxmi_tx.send(()).await;
            cx.background_executor()
                .timer(std::time::Duration::from_millis(30))
                .await;

            cx.update(|cx| {
                assert_eq!(backend.check_app_update_count(), 1);
                assert_eq!(*backend.check_proton_update_calls.lock().unwrap(), 1);
                assert_eq!(*backend.check_hud_update_calls.lock().unwrap(), 1);
                assert_eq!(*backend.check_xxmi_updates_calls.lock().unwrap(), 1);
                win.update(cx, |panel, _, cx| {
                    assert_eq!(
                        panel.app_update_check_state(&session.read(cx).app_update),
                        (false, false)
                    );
                    assert_eq!(
                        panel.proton_check_state(&session.read(cx).native_proton),
                        (false, false)
                    );
                    assert_eq!(
                        panel.hud_check_state(&session.read(cx).dolphin_hud),
                        (false, false)
                    );
                    assert_eq!(
                        panel.xxmi_check_state(&session.read(cx).xxmi),
                        (false, false)
                    );
                })
                .unwrap();
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn settings_two_step_escape_returns_to_rail_then_closes_drawer() {
    use std::sync::{Arc, Mutex};

    use dolphin_components::ComponentSfxEvent;
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        init_focus_engine,
    };
    use dolphin_components::{init_design_system, register_component_sfx};
    use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let dismissed = Arc::new(Mutex::new(false));
                let (window, events, dismissed) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| SessionEntity::default());
                    let d = Arc::clone(&dismissed);
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1000.0), s.pixels(700.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|cx| {
                                    let mut p = SettingsPanel::new(backend, library, session, cx);
                                    p.set_on_request_close(move |_, _| *d.lock().unwrap() = true);
                                    p
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    (window, events, dismissed)
                });

                cx.update(|cx| {
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("settings_panel")),
                        Some(&FocusNodeId::from("settings_rail_general"))
                    );
                    window
                        .update(cx, |_, window, cx| {
                            // Right enters settings.content; Back #1 returns to rail; Back #2 closes.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("enter and back 1");
                });
                cx.update(|cx| {
                    assert!(!*dismissed.lock().unwrap());
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("settings_panel")),
                        Some(&FocusNodeId::from("settings_rail_general"))
                    );
                    window
                        .update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("back 2");
                });
                cx.update(|cx| {
                    assert!(*dismissed.lock().unwrap());
                    assert_eq!(
                        std::mem::take(&mut *events.lock().unwrap()),
                        vec![
                            ComponentSfxEvent::Focus,
                            ComponentSfxEvent::Back,
                            ComponentSfxEvent::Back,
                        ]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn settings_rail_navigation_and_click_emit_focus_sfx_and_enter_jumps_to_content() {
    use std::sync::{Arc, Mutex};

    use dolphin_components::ComponentSfxEvent;
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        init_focus_engine,
    };
    use dolphin_components::{init_design_system, register_component_sfx};
    use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let (window, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| SessionEntity::default());
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1000.0), s.pixels(700.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| cx.new(|cx| SettingsPanel::new(backend, library, session, cx)),
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    (window, events)
                });

                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            // Down switches rail category immediately to Downloads with Focus SFX.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("down");
                });
                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            // Activate on active rail category jumps into content pane with Focus SFX.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("enter content");
                    let active = cx
                        .global::<FocusEngine>()
                        .active_node(&FocusScopeId::from("settings_panel"))
                        .cloned();
                    assert_ne!(active, Some(FocusNodeId::from("settings_rail_downloads")));
                    assert_eq!(
                        std::mem::take(&mut *events.lock().unwrap()),
                        vec![ComponentSfxEvent::Focus, ComponentSfxEvent::Focus]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn storage_hero_cards_navigate_2d_without_overlap_and_action_menu_traps_escape() {
    use std::sync::{Arc, Mutex};

    use dolphin_components::ComponentSfxEvent;
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        ScopeLayer, init_focus_engine,
    };
    use dolphin_components::{init_design_system, register_component_sfx};
    use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let dismissed = Arc::new(Mutex::new(false));
                let (window, events, dismissed) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.0.installs = vec![InstallCard {
                            id: "genshin".into(),
                            game_id: "genshin".into(),
                            display_name: "Genshin Impact".into(),
                            icon_path: None,
                            background_image_path: None,
                            installed_version: "5.0.0".into(),
                            latest_version: "5.0.0".into(),
                            sort_order: 0,
                            is_local_game: false,
                            has_custom_background: false,
                            last_played_at: None,
                        }];
                        lib
                    });
                    let session = cx.new(|_| SessionEntity::default());
                    let d = Arc::clone(&dismissed);
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1000.0), s.pixels(700.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|cx| {
                                    let mut p = SettingsPanel::new(backend, library, session, cx);
                                    p.select_category(SettingsCategory::Storage, cx);
                                    p.set_on_request_close(move |_, _| *d.lock().unwrap() = true);
                                    p
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    (window, events, dismissed)
                });

                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            cx.global_mut::<FocusEngine>().focus_group(
                                &FocusScopeId::from("settings_panel"),
                                &dolphin_components::focus::FocusGroupId::from("settings.content"),
                            );
                            let _ = window.draw(cx);
                            // Jump directly onto left hero card summary.
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_st_card_games"),
                            );
                            // Right jumps directly to right hero card summary.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>()
                                    .active_node(&FocusScopeId::from("settings_panel")),
                                Some(&FocusNodeId::from("gp_st_card_prefixes"))
                            );
                            // Left back to games card, then Down lands on Change button.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>()
                                    .active_node(&FocusScopeId::from("settings_panel")),
                                Some(&FocusNodeId::from("gp_st_change_install_dir"))
                            );
                            // Down from Change lands on first row's `⋯` ActionMenu trigger.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("navigate storage");
                });
                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            assert_eq!(
                                cx.global::<FocusEngine>().top_scope_layer(),
                                Some(ScopeLayer::Popup)
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("close menu");
                });
                cx.update(|cx| {
                    assert!(!*dismissed.lock().unwrap());
                    assert_eq!(
                        std::mem::take(&mut *events.lock().unwrap()).last(),
                        Some(&ComponentSfxEvent::Back)
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn general_tab_sliders_use_option_b_grab_and_ui_sfx_mute_preserves_toggle_off() {
    use std::sync::{Arc, Mutex};

    use dolphin_components::ComponentSfxEvent;
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        init_focus_engine,
    };
    use dolphin_components::{init_design_system, register_component_sfx};
    use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let (window, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| SessionEntity::default());
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1000.0), s.pixels(700.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| cx.new(|cx| SettingsPanel::new(backend, library, session, cx)),
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    (window, events)
                });

                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            let _ = cx
                                .global_mut::<FocusEngine>()
                                .sync_pointer_focus(&FocusNodeId::from("gp_set_ui_scale_track"));
                            // Ungrabbed Left spills back to settings.rail.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>()
                                    .active_node(&FocusScopeId::from("settings_panel")),
                                Some(&FocusNodeId::from("settings_rail_general"))
                            );
                            // Jump back to slider, grab, step right, release keeping value.
                            let _ = cx
                                .global_mut::<FocusEngine>()
                                .sync_pointer_focus(&FocusNodeId::from("gp_set_ui_scale_track"));
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert!(
                                cx.global::<FocusEngine>()
                                    .is_grabbed(&FocusNodeId::from("gp_set_ui_scale_track"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert!(
                                !cx.global::<FocusEngine>()
                                    .is_grabbed(&FocusNodeId::from("gp_set_ui_scale_track"))
                            );
                        })
                        .expect("slider flow");
                    assert_eq!(
                        std::mem::take(&mut *events.lock().unwrap()),
                        vec![
                            ComponentSfxEvent::Focus,
                            ComponentSfxEvent::Confirm,
                            ComponentSfxEvent::Focus,
                            ComponentSfxEvent::Back,
                        ]
                    );
                    window
                        .update(cx, |_, window, cx| {
                            let _ = cx
                                .global_mut::<FocusEngine>()
                                .sync_pointer_focus(&FocusNodeId::from("gp_set_toggle_ui_sfx"));
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("mute ui sfx");
                });
                cx.update(|cx| {
                    assert_eq!(
                        std::mem::take(&mut *events.lock().unwrap()),
                        vec![ComponentSfxEvent::ToggleOff]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn proton_hud_xxmi_updates_tabs_navigate_controls_directly_and_emit_single_sfx() {
    use std::sync::{Arc, Mutex};

    use dolphin_components::ComponentSfxEvent;
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        init_focus_engine,
    };
    use dolphin_components::{init_design_system, register_component_sfx};
    use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let (window, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| SessionEntity::default());
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1000.0), s.pixels(700.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|cx| {
                                    let mut p = SettingsPanel::new(backend, library, session, cx);
                                    p.select_category(SettingsCategory::Proton, cx);
                                    p
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    (window, events)
                });

                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            let _ = cx
                                .global_mut::<FocusEngine>()
                                .sync_pointer_focus(&FocusNodeId::from("settings_rail_proton"));
                            let _ = cx
                                .global_mut::<FocusEngine>()
                                .sync_pointer_focus(&FocusNodeId::from("gp_set_proton_check_btn"));
                            // Ungrabbed Left spills to last-focused rail category cleanly.
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>()
                                    .active_node(&FocusScopeId::from("settings_panel")),
                                Some(&FocusNodeId::from("settings_rail_proton"))
                            );
                            let _ = cx
                                .global_mut::<FocusEngine>()
                                .sync_pointer_focus(&FocusNodeId::from("gp_set_proton_check_btn"));
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("proton check");
                });
                cx.update(|cx| {
                    assert_eq!(
                        std::mem::take(&mut *events.lock().unwrap()),
                        vec![ComponentSfxEvent::Focus, ComponentSfxEvent::Confirm]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn update_screens_single_row_action_bar_nav_and_hud_delete_order() {
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        init_focus_engine,
    };
    use dolphin_components::init_design_system;
    use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let (window, panel, session) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let backend: Arc<dyn LauncherBackend> = test_mock_backend();
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::default();
                        s.0.native_proton.installed = true;
                        s.0.native_proton.health = ProtonHealth::Healthy;
                        s.0.native_proton.update_available = true;
                        s.0.native_proton.operation = ProtonOperationState::Idle;
                        s.0.dolphin_hud.installed = true;
                        s.0.dolphin_hud.health = DolphinHudHealth::Healthy;
                        s.0.dolphin_hud.update_available = true;
                        s.0.dolphin_hud.operation = DolphinHudOperationState::Idle;
                        s.0.app_update.managed_install = true;
                        s.0.app_update.update_available = true;
                        s.0.app_update.operation = AppUpdateOperationState::Idle;
                        s
                    });
                    let mut created = None;
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1100.0), s.pixels(800.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let e = cx.new(|cx| {
                                    SettingsPanel::new(backend, library, session.clone(), cx)
                                });
                                created = Some(e.clone());
                                e
                            },
                        )
                        .expect("open window")
                        .into();
                    (window, created.unwrap(), session)
                });
                let scope = FocusScopeId::from("settings_panel");

                // 1. Dolphin Proton (update available): Check -> Update -> Repair on one row.
                cx.update(|cx| {
                    panel.update(cx, |p, cx| p.select_category(SettingsCategory::Proton, cx));
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_set_proton_check_btn"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_proton_update_btn"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_proton_repair_btn"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_proton_update_btn"))
                            );
                        })
                        .expect("proton nav");
                });

                // 2. Dolphin Proton (up to date, Update disabled): Right skips straight to Repair.
                cx.update(|cx| {
                    session.update(cx, |s, cx| {
                        s.0.native_proton.update_available = false;
                        cx.notify();
                    });
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_set_proton_check_btn"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_proton_repair_btn"))
                            );
                        })
                        .expect("proton skip disabled");
                });

                // 3. Dolphin HUD: focus_dolphin_hud lands on Check Update above preview;
                //    Right moves Update -> Repair -> Delete, Left reverses.
                cx.update(|cx| {
                    panel.update(cx, |p, cx| p.focus_dolphin_hud(cx));
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("hud draw");
                });
                cx.update(|cx| {
                    assert_eq!(
                        cx.global::<FocusEngine>().active_node(&scope),
                        Some(&FocusNodeId::from("gp_set_hud_check_btn"))
                    );
                    let hud_nodes = cx.global::<FocusEngine>().scope_nodes(&scope);
                    let check_rect = hud_nodes
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_hud_check_btn")
                        .unwrap()
                        .rect;
                    let preview_rect = hud_nodes
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_hud_preview_thumb")
                        .unwrap()
                        .rect;
                    assert!(
                        check_rect.y + check_rect.h < preview_rect.y,
                        "HUD status action bar must sit above preview card"
                    );
                    window
                        .update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_hud_update_btn"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_hud_repair_btn"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_hud_delete_btn"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_hud_repair_btn"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("hud row nav");
                });
                cx.update(|cx| {
                    assert!(panel.read(cx).has_inline_confirmation());
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            let confirm_scope = FocusScopeId::from("settings_inline_confirm");
                            assert_eq!(
                                cx.global::<FocusEngine>()
                                    .active_node(&confirm_scope)
                                    .map(|n| n.as_str()),
                                Some("gp_set_confirm_cancel_btn")
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("hud confirm back");
                });
                cx.update(|cx| {
                    assert!(!panel.read(cx).has_inline_confirmation());
                    assert_eq!(panel.read(cx).active_category(), SettingsCategory::DolphinHud);
                    // Up to date on HUD skips disabled Update button.
                    session.update(cx, |s, cx| {
                        s.0.dolphin_hud.update_available = false;
                        cx.notify();
                    });
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("hud up-to-date draw");
                });
                cx.update(|cx| {
                    assert_eq!(cx.global::<FocusEngine>().top_scope_id(), Some(&scope));
                    window
                        .update(cx, |_, window, cx| {
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_set_hud_check_btn"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_hud_repair_btn"))
                            );
                        })
                        .expect("hud skip disabled");
                    // running_state != Idle keeps only Check Update on HUD.
                    session.update(cx, |s, cx| {
                        s.0.running_state = RunningState::Running;
                        cx.notify();
                    });
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("hud running draw");
                });
                cx.update(|cx| {
                    let ids: Vec<_> = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&scope)
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    assert!(ids.iter().any(|id| id == "gp_set_hud_check_btn"));
                    assert!(!ids.iter().any(|id| id == "gp_set_hud_update_btn"));
                    assert!(!ids.iter().any(|id| id == "gp_set_hud_repair_btn"));
                    assert!(!ids.iter().any(|id| id == "gp_set_hud_delete_btn"));

                    // focus_dolphin_hud while busy falls back to gp_set_hud_preview_thumb (Important #1).
                    session.update(cx, |s, cx| {
                        s.0.running_state = RunningState::Idle;
                        s.0.dolphin_hud.operation = DolphinHudOperationState::Checking;
                        cx.notify();
                    });
                    panel.update(cx, |p, cx| p.focus_dolphin_hud(cx));
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("hud busy draw");
                });
                cx.update(|cx| {
                    assert_eq!(
                        cx.global::<FocusEngine>().active_node(&scope),
                        Some(&FocusNodeId::from("gp_set_hud_preview_thumb"))
                    );
                    // 4. Launcher Updates: Check -> Update & Restart -> Repair -> Left -> Down into prefs_card.
                    panel.update(cx, |p, cx| p.select_category(SettingsCategory::Updates, cx));
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("updates draw");
                });
                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_set_app_check_btn"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_app_install_restart_btn"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_app_repair_btn"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_app_install_restart_btn"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_update_channel_beta"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_toggle_auto_check_updates"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Up),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_update_channel_beta"))
                            );
                        })
                        .expect("updates row nav");
                    // Up to date on Launcher Updates skips disabled Update & Restart button.
                    session.update(cx, |s, cx| {
                        s.0.app_update.update_available = false;
                        cx.notify();
                    });
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("updates up-to-date draw");
                });
                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_set_app_check_btn"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_app_repair_btn"))
                            );
                        })
                        .expect("updates skip disabled");
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn changelog_headers_and_links_are_keyboard_navigable_and_toggle_expand() {
    use std::sync::{Arc, Mutex};

    use dolphin_components::ComponentSfxEvent;
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        init_focus_engine,
    };
    use dolphin_components::{init_design_system, register_component_sfx};
    use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                let (window, panel, events) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let sink = Arc::clone(&events);
                    register_component_sfx(cx, Arc::new(move |ev| sink.lock().unwrap().push(ev)));
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::default();
                        s.0.app_update.changelog_history = vec![
                            ReleaseChangelogEntry {
                                version: "v0.17.0".to_string(),
                                title: "v0.17.0".to_string(),
                                body: "- First feature".to_string(),
                                published_at: "2026-12-22T00:00:00Z".to_string(),
                                html_url: "https://example.com/v0.17.0".to_string(),
                                prerelease: false,
                            },
                            ReleaseChangelogEntry {
                                version: "v0.16.1".to_string(),
                                title: "v0.16.1".to_string(),
                                body: "- Bug fix".to_string(),
                                published_at: "2026-12-21T00:00:00Z".to_string(),
                                html_url: "https://example.com/v0.16.1".to_string(),
                                prerelease: false,
                            },
                        ];
                        s
                    });
                    let panel_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
                    let panel_w = std::rc::Rc::clone(&panel_slot);
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1000.0), s.pixels(700.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let p = cx.new(|cx| {
                                    let mut panel = SettingsPanel::new(backend, library, session, cx);
                                    panel.select_category(SettingsCategory::Updates, cx);
                                    panel
                                });
                                *panel_w.borrow_mut() = Some(p.clone());
                                p
                            },
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    let p = panel_slot.borrow().clone().unwrap();
                    (window, p, events)
                });

                let scope = FocusScopeId::from("settings_panel");
                cx.update(|cx| {
                    let nodes = cx.global::<FocusEngine>().scope_nodes(&scope);
                    let hdr0 = nodes
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_changelog_hdr_launcher_0")
                        .expect("gp_set_changelog_hdr_launcher_0 registered");
                    let link0 = nodes
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_changelog_link_launcher_0")
                        .expect("gp_set_changelog_link_launcher_0 registered");
                    assert!(
                        hdr0.rect.right() <= link0.rect.x + 1.0,
                        "header toggle and external link must be non-overlapping siblings: hdr={:?} link={:?}",
                        hdr0.rect,
                        link0.rect
                    );

                    window
                        .update(cx, |_, window, cx| {
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_set_changelog_repo_launcher"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_changelog_hdr_launcher_0"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_changelog_link_launcher_0"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_changelog_hdr_launcher_0"))
                            );
                            events.lock().unwrap().clear();
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("nav and collapse");
                });
                cx.update(|cx| {
                    assert_eq!(
                        panel.read(cx).expanded_launcher_changelog.as_deref(),
                        Some("")
                    );
                    assert_eq!(
                        std::mem::take(&mut *events.lock().unwrap()),
                        vec![ComponentSfxEvent::Confirm]
                    );
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_changelog_hdr_launcher_1"))
                            );
                            events.lock().unwrap().clear();
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        })
                        .expect("down and expand");
                });
                cx.update(|cx| {
                    assert_eq!(
                        panel.read(cx).expanded_launcher_changelog.as_deref(),
                        Some("v0.16.1")
                    );
                    assert_eq!(
                        std::mem::take(&mut *events.lock().unwrap()),
                        vec![ComponentSfxEvent::Confirm]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn general_redesign_groups_2x2_toggles_and_inline_sgdb_help() {
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        init_focus_engine,
    };
    use dolphin_components::init_design_system;
    use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let (window, panel, session) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| SessionEntity::default());
                    let panel_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
                    let panel_w = std::rc::Rc::clone(&panel_slot);
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1100.0), s.pixels(800.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let p = cx.new(|cx| {
                                    let mut panel =
                                        SettingsPanel::new(backend, library, session.clone(), cx);
                                    panel.select_category(SettingsCategory::General, cx);
                                    panel
                                });
                                *panel_w.borrow_mut() = Some(p.clone());
                                p
                            },
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    (window, panel_slot.borrow().clone().unwrap(), session)
                });

                let scope = FocusScopeId::from("settings_panel");
                cx.update(|cx| {
                    let nodes = cx.global::<FocusEngine>().scope_nodes(&scope);
                    assert!(
                        nodes.iter().any(|n| n.id.as_str() == "global_settings_sgdb_open_api_prefs"),
                        "Get Key button must be registered when SteamGridDB key is empty"
                    );
                    assert!(nodes.iter().any(|n| n.id.as_str() == "gp_set_ui_scale_track"));
                    assert!(nodes.iter().any(|n| n.id.as_str() == "gp_set_font_size_track"));

                    window
                        .update(cx, |_, window, cx| {
                            // Verify UI Scale slider stays grabbable via FocusEngine.
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_set_ui_scale_track"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert!(
                                cx.global::<FocusEngine>()
                                    .is_grabbed(&FocusNodeId::from("gp_set_ui_scale_track")),
                                "gp_set_ui_scale_track must remain grabbable"
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );

                            // Verify 2x2 toggle grid navigation.
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_set_toggle_ui_sfx"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_toggle_startup_video"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_toggle_ui_sfx"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_toggle_navigation_guide"))
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_toggle_brand_logo"))
                            );
                        })
                        .expect("general nav");

                    // Setting SteamGridDB API key hides Get Key button.
                    session.update(cx, |s, cx| {
                        s.0.global_settings.steamgriddb_api_key = "demo-sgdb-key".to_string();
                        cx.notify();
                    });
                    let _ = panel.read(cx);
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("redraw with key");
                    let updated_nodes = cx.global::<FocusEngine>().scope_nodes(&scope);
                    assert!(
                        !updated_nodes
                            .iter()
                            .any(|n| n.id.as_str() == "global_settings_sgdb_open_api_prefs"),
                        "Get Key button must hide once SteamGridDB key is configured"
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn xxmi_redesign_single_row_per_game_no_duplicate_updates_or_dead_toggles() {
    use dolphin_components::focus::{FocusEngine, FocusScopeId, init_focus_engine};
    use dolphin_components::init_design_system;
    use dolphin_domain::{NrmmState, XxmiOverview, XxmiPackageId, XxmiPackageState};
    use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

    fn pkg_state(
        id: XxmiPackageId,
        installed: bool,
        update_available: bool,
        enabled: bool,
        has_existing_user_data: bool,
    ) -> XxmiPackageState {
        XxmiPackageState {
            id,
            game_id: id.game_id().map(ToString::to_string),
            display_name: id.display_name().to_string(),
            short_code: id.short_code().to_string(),
            repo: id.repo().to_string(),
            installed,
            installed_version: installed.then(|| "1.0.0".to_string()),
            latest_version: update_available.then(|| "1.2.0".to_string()),
            latest_download_size_bytes: None,
            update_available,
            enabled,
            busy: false,
            operation: dolphin_domain::XxmiOperationState::Idle,
            error: None,
            has_existing_user_data,
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let (window, _panel) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::default();
                        s.0.xxmi = XxmiOverview {
                            enabled: true,
                            packages: vec![
                                pkg_state(XxmiPackageId::Libs, true, true, true, false),
                                pkg_state(XxmiPackageId::Gimi, true, true, true, false),
                                pkg_state(XxmiPackageId::Srmi, false, false, false, false),
                                pkg_state(XxmiPackageId::Wwmi, false, false, false, true),
                            ],
                            nrmm: NrmmState {
                                installed: true,
                                installed_version: Some("2.0.0".to_string()),
                                latest_version: Some("2.0.0".to_string()),
                                latest_download_size_bytes: None,
                                update_available: false,
                                auto_launch: true,
                                busy: false,
                                operation: dolphin_domain::XxmiOperationState::Idle,
                                error: None,
                            },
                            checking_updates: false,
                            last_checked_at: None,
                        };
                        s
                    });
                    let panel_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
                    let panel_w = std::rc::Rc::clone(&panel_slot);
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1100.0), s.pixels(1200.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let p = cx.new(|cx| {
                                    let mut panel =
                                        SettingsPanel::new(backend, library, session.clone(), cx);
                                    panel.select_category(SettingsCategory::Xxmi, cx);
                                    panel
                                });
                                *panel_w.borrow_mut() = Some(p.clone());
                                p
                            },
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    (window, panel_slot.borrow().clone().unwrap())
                });

                let _ = window;
                let scope = FocusScopeId::from("settings_panel");
                cx.update(|cx| {
                    let nodes = cx.global::<FocusEngine>().scope_nodes(&scope);
                    let find = |id: &str| nodes.iter().find(|n| n.id.as_str() == id);

                    // No duplicate Update Now rows.
                    assert!(
                        find("gp_set_xxmi_update_libs_row_btn").is_none(),
                        "duplicate Core Libs update row must be removed"
                    );
                    assert!(
                        find("gp_set_xxmi_upd_row_btn_GIMI").is_none(),
                        "duplicate GIMI update row must be removed"
                    );

                    // NRMM installed & up to date: Launch + inline Auto toggle, no Update button.
                    let nrmm_launch = find("gp_set_nrmm_launch_btn").expect("nrmm launch btn");
                    let nrmm_auto =
                        find("gp_set_toggle_nrmm_auto_launch").expect("nrmm auto toggle");
                    assert!(
                        find("gp_set_nrmm_update_btn").is_none(),
                        "NRMM Update button must be hidden when up to date"
                    );
                    assert!(
                        (nrmm_auto.rect.center_y() - nrmm_launch.rect.center_y()).abs() <= 4.0,
                        "NRMM auto toggle must share the Launch row: auto={:?}, launch={:?}",
                        nrmm_auto.rect,
                        nrmm_launch.rect
                    );

                    // GIMI installed + update available: Folder, Update, icon-only Trash, Toggle on one row.
                    let gimi_mods = find("gp_set_xxmi_mods_btn_GIMI").expect("GIMI folder btn");
                    let gimi_upd = find("gp_set_xxmi_upd_btn_GIMI").expect("GIMI update btn");
                    let gimi_del = find("gp_set_xxmi_del_btn_GIMI").expect("GIMI delete btn");
                    let gimi_toggle = find("gp_set_toggle_xxmi_GIMI").expect("GIMI toggle");
                    for (name, rect) in [
                        ("upd", gimi_upd.rect),
                        ("del", gimi_del.rect),
                        ("toggle", gimi_toggle.rect),
                    ] {
                        assert!(
                            (rect.center_y() - gimi_mods.rect.center_y()).abs() <= 4.0,
                            "GIMI {name} must share the same row as Folder: mods={:?}, {name}={rect:?}",
                            gimi_mods.rect
                        );
                    }
                    assert!(
                        (gimi_del.rect.w - gimi_del.rect.h).abs() <= 1.0,
                        "GIMI trash button must be square icon-only, got {:?}",
                        gimi_del.rect
                    );

                    // SRMI uninstalled without old data: Download only, NO toggle.
                    assert!(find("gp_set_xxmi_dl_btn_SRMI").is_some());
                    assert!(
                        find("gp_set_toggle_xxmi_SRMI").is_none(),
                        "uninstalled SRMI must not mount a dead toggle switch"
                    );

                    // WWMI uninstalled with old data: icon-only Delete Data + Download, NO toggle.
                    let wwmi_del = find("gp_set_xxmi_del_data_btn_WWMI").expect("WWMI delete data");
                    assert!(find("gp_set_xxmi_dl_btn_WWMI").is_some());
                    assert!(
                        find("gp_set_toggle_xxmi_WWMI").is_none(),
                        "uninstalled WWMI must not mount a dead toggle switch"
                    );
                    assert!(
                        (wwmi_del.rect.w - wwmi_del.rect.h).abs() <= 1.0,
                        "WWMI old-data trash button must be square icon-only, got {:?}",
                        wwmi_del.rect
                    );

                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn xxmi_confirmation_banner_renders_directly_below_row_and_scrolls_into_view() {
    use dolphin_components::focus::{FocusEngine, FocusScopeId, init_focus_engine};
    use dolphin_components::init_design_system;
    use dolphin_domain::{XxmiOverview, XxmiPackageId, XxmiPackageState};
    use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

    fn installed_pkg(id: XxmiPackageId) -> XxmiPackageState {
        XxmiPackageState {
            id,
            game_id: id.game_id().map(ToString::to_string),
            display_name: id.display_name().to_string(),
            short_code: id.short_code().to_string(),
            repo: id.repo().to_string(),
            installed: true,
            installed_version: Some("1.0.0".to_string()),
            latest_version: Some("1.0.0".to_string()),
            latest_download_size_bytes: None,
            update_available: false,
            enabled: true,
            busy: false,
            operation: dolphin_domain::XxmiOperationState::Idle,
            error: None,
            has_existing_user_data: false,
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let (window, panel) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::default();
                        let mut packages = vec![installed_pkg(XxmiPackageId::Libs)];
                        for id in XxmiPackageId::GAME_PACKAGES {
                            packages.push(installed_pkg(id));
                        }
                        s.0.xxmi = XxmiOverview {
                            enabled: true,
                            packages,
                            ..Default::default()
                        };
                        s
                    });
                    let panel_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
                    let panel_w = std::rc::Rc::clone(&panel_slot);
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1000.0), s.pixels(480.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let p = cx.new(|cx| {
                                    let mut panel =
                                        SettingsPanel::new(backend, library, session.clone(), cx);
                                    panel.select_category(SettingsCategory::Xxmi, cx);
                                    panel
                                });
                                *panel_w.borrow_mut() = Some(p.clone());
                                p
                            },
                        )
                        .expect("open window")
                        .into();
                    (window, panel_slot.borrow().clone().unwrap())
                });

                let base_scope = FocusScopeId::from("settings_panel");
                let pkg_scope = FocusScopeId::from("settings_xxmi_pkg_mode_confirm");

                // 1. Open GIMI (first game row) delete mode prompt: banner must sit above SRMI row.
                cx.update(|cx| {
                    panel.update(cx, |p, cx| {
                        p.state.request_xxmi_package_delete_menu(XxmiPackageId::Gimi);
                        cx.notify();
                    });
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw gimi prompt");
                    let gimi_cancel = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&pkg_scope)
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_xxmi_pkg_mode_cancel_GIMI")
                        .expect("GIMI cancel btn")
                        .rect;
                    let srmi_mods = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&base_scope)
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_xxmi_mods_btn_SRMI")
                        .expect("SRMI folder btn")
                        .rect;
                    assert!(
                        gimi_cancel.bottom() < srmi_mods.y,
                        "GIMI prompt must render inline directly beneath GIMI (above SRMI): gimi={gimi_cancel:?}, srmi={srmi_mods:?}"
                    );
                });

                // 2. Open HIMI (last game row) delete mode prompt at 480px tall viewport:
                //    after draw + defer refresh, HIMI prompt must auto-scroll into viewport.
                cx.update(|cx| {
                    panel.update(cx, |p, cx| {
                        p.state.clear_all_delete_prompts();
                        p.state.request_xxmi_package_delete_menu(XxmiPackageId::Himi);
                        cx.notify();
                    });
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw himi prompt 1");
                });
                cx.update(|cx| {
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw himi prompt 2");
                    let vp = panel.read(cx).scroll_handle.bounds();
                    let vp_top = f32::from(vp.origin.y);
                    let vp_bottom = vp_top + f32::from(vp.size.height);
                    let himi_cancel = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&pkg_scope)
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_xxmi_pkg_mode_cancel_HIMI")
                        .expect("HIMI cancel btn")
                        .rect;
                    assert!(
                        himi_cancel.y >= vp_top - 1.0 && himi_cancel.bottom() <= vp_bottom + 1.0,
                        "HIMI prompt must auto-scroll inside viewport [{vp_top}, {vp_bottom}], got {himi_cancel:?}"
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn general_sliders_expand_controls_width_when_font_scale_exceeds_ui_scale() {
    use dolphin_components::focus::{FocusEngine, FocusScopeId, init_focus_engine};
    use dolphin_components::init_design_system;
    use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let window = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    // Simulate UI Scale = 100% and Font Size = 200% with Reset visible.
                    cx.set_global(DesignTokens::with_display_scale(1.0, 2.0));
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::default();
                        s.0.global_settings.ui_scale = UiScale::from_percent(115);
                        s.0.global_settings.font_size = FontSize::from_percent(200);
                        s
                    });
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(gpui::Pixels::from(1100.0), gpui::Pixels::from(800.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|cx| {
                                    let mut panel =
                                        SettingsPanel::new(backend, library, session, cx);
                                    panel.select_category(SettingsCategory::General, cx);
                                    panel
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    // Re-apply tokens after SettingsPanel::new preserves test display scale.
                    cx.set_global(DesignTokens::with_display_scale(1.0, 2.0));
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    window
                });
                let _ = window;
                let scope = FocusScopeId::from("settings_panel");
                cx.update(|cx| {
                    let track = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&scope)
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_ui_scale_track")
                        .expect("ui scale track")
                        .rect;
                    assert!(
                        track.w >= 140.0,
                        "slider track must not collapse at ui_scale=100% font_size=200% with Reset visible, got w={}",
                        track.w
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn general_vertical_nav_visits_language_and_toggle_grid_without_skipping() {
    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
        init_focus_engine,
    };
    use dolphin_components::init_design_system;
    use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let window = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| SessionEntity::default());
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1100.0), s.pixels(800.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|cx| {
                                    let mut panel =
                                        SettingsPanel::new(backend, library, session, cx);
                                    panel.select_category(SettingsCategory::General, cx);
                                    panel
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    window
                });

                let scope = FocusScopeId::from("settings_panel");
                cx.update(|cx| {
                    let nodes = cx.global::<FocusEngine>().scope_nodes(&scope);
                    let classic = nodes
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_mode_card_classic")
                        .expect("classic card")
                        .rect;
                    let gamepad = nodes
                        .iter()
                        .find(|n| n.id.as_str() == "gp_set_mode_card_gamepad")
                        .expect("gamepad card")
                        .rect;
                    assert!(
                        (classic.w - gamepad.w).abs() <= 2.0,
                        "Classic and Gamepad mode cards must stay equal width: classic={classic:?}, gamepad={gamepad:?}"
                    );
                    assert!(
                        (classic.h - gamepad.h).abs() <= 2.0,
                        "Classic and Gamepad mode cards must stay equal height without wrapping: classic={classic:?}, gamepad={gamepad:?}"
                    );
                    window
                        .update(cx, |_, window, cx| {
                            // Classic Mode -> Down must land on Language, never skip to SteamGridDB.
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_set_mode_card_classic"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope),
                                Some(&FocusNodeId::from("gp_set_language_dropdown"))
                            );

                            // System Tray -> Up must land on the bottom toggle row, never skip to Font Size.
                            let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                &FocusNodeId::from("gp_settings_lifecycle_system_tray"),
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Up),
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                            let landed = cx
                                .global::<FocusEngine>()
                                .active_node(&scope)
                                .map(|n| n.as_str());
                            assert!(
                                matches!(
                                    landed,
                                    Some("gp_set_toggle_navigation_guide")
                                        | Some("gp_set_toggle_brand_logo")
                                ),
                                "System Tray -> Up must land on bottom toggle row, got {landed:?}"
                            );
                        })
                        .expect("general vertical nav");
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn updates_prefs_card_does_not_collapse_in_short_viewport() {
    use dolphin_components::focus::{FocusEngine, FocusScopeId, init_focus_engine};
    use dolphin_components::init_design_system;
    use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let window = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::default();
                        s.0.app_update.managed_install = true;
                        s.0.app_update.update_available = true;
                        s.0.app_update.latest_version = Some("0.17.0".to_string());
                        s.0.app_update.changelog_history = (0..5)
                            .map(|i| ReleaseChangelogEntry {
                                version: format!("v0.17.{i}"),
                                title: format!("v0.17.{i}"),
                                body: "- Feature".to_string(),
                                published_at: "2026-12-22T00:00:00Z".to_string(),
                                html_url: "https://example.com".to_string(),
                                prerelease: false,
                            })
                            .collect();
                        s
                    });
                    let s = DesignTokens::default().scale;
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(900.0), s.pixels(420.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                cx.new(|cx| {
                                    let mut panel =
                                        SettingsPanel::new(backend, library, session, cx);
                                    panel.select_category(SettingsCategory::Updates, cx);
                                    panel
                                })
                            },
                        )
                        .expect("open window")
                        .into();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw");
                    window
                });

                let _ = window;
                let scope = FocusScopeId::from("settings_panel");
                cx.update(|cx| {
                    let nodes = cx.global::<FocusEngine>().scope_nodes(&scope);
                    let find = |id: &str| nodes.iter().find(|n| n.id.as_str() == id).map(|n| n.rect);
                    let beta = find("gp_set_update_channel_beta").expect("beta pill");
                    let toggle =
                        find("gp_set_toggle_auto_check_updates").expect("auto check toggle");
                    let changelog =
                        find("gp_set_changelog_repo_launcher").expect("changelog github btn");

                    assert!(
                        toggle.y >= beta.bottom() - 1.0,
                        "Update Channel and Check on Startup rows must not overlap vertically: beta={beta:?}, toggle={toggle:?}"
                    );
                    assert!(
                        changelog.y >= toggle.bottom() - 1.0,
                        "Changelog card must not overlap/clip prefs_card: toggle={toggle:?}, changelog={changelog:?}"
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn xxmi_progress_label_and_ratio_formats_download_unknown_and_extract() {
    use crate::global_hud::settings_panel::xxmi::xxmi_operation_progress;
    use dolphin_domain::XxmiOperationState;
    use dolphin_i18n::AppLocale;

    let dl = xxmi_operation_progress(
        XxmiOperationState::Downloading {
            bytes_downloaded: 1_200_000,
            total_bytes: 2_400_000,
            speed_bps: 3_100_000,
        },
        AppLocale::EnUs,
    )
    .expect("downloading progress");
    assert!((dl.1 - 0.5).abs() < 1e-4, "expected 0.5, got {}", dl.1);
    assert!(dl.0.contains("50"), "expected 50% in {:?}", dl.0);
    assert!(!dl.0.contains("NaN"));

    let dl_unknown = xxmi_operation_progress(
        XxmiOperationState::Downloading {
            bytes_downloaded: 1_200_000,
            total_bytes: 0,
            speed_bps: 500_000,
        },
        AppLocale::EnUs,
    )
    .expect("unknown-total downloading progress");
    assert_eq!(dl_unknown.1, 0.0);
    assert!(!dl_unknown.0.contains("/ 0.0"), "unexpected {:?}", dl_unknown.0);
    assert!(!dl_unknown.0.contains("NaN"));

    let ex = xxmi_operation_progress(
        XxmiOperationState::Extracting {
            bytes_done: 72,
            total_bytes: 100,
        },
        AppLocale::EnUs,
    )
    .expect("extracting progress");
    assert!((ex.1 - 0.72).abs() < 1e-4, "expected 0.72, got {}", ex.1);
    assert!(ex.0.contains("Extracting...") && ex.0.contains("(72%)"), "got {:?}", ex.0);

    let ex_unknown = xxmi_operation_progress(
        XxmiOperationState::Extracting {
            bytes_done: 10,
            total_bytes: 0,
        },
        AppLocale::EnUs,
    )
    .expect("unknown-total extracting progress");
    assert_eq!(ex_unknown.1, 0.0);
    assert_eq!(ex_unknown.0, "Extracting...");

    assert_eq!(
        xxmi_operation_progress(XxmiOperationState::Idle, AppLocale::EnUs),
        None
    );
}

#[test]
fn xxmi_renders_size_badges_and_inline_progress_bars() {
    use dolphin_components::focus::{FocusEngine, FocusScopeId, init_focus_engine};
    use dolphin_components::init_design_system;
    use dolphin_domain::{NrmmState, XxmiOperationState, XxmiOverview, XxmiPackageId, XxmiPackageState};
    use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

    fn make_pkg(
        id: XxmiPackageId,
        installed: bool,
        size: Option<u64>,
        operation: XxmiOperationState,
    ) -> XxmiPackageState {
        let busy = operation != XxmiOperationState::Idle;
        XxmiPackageState {
            id,
            game_id: id.game_id().map(ToString::to_string),
            display_name: id.display_name().to_string(),
            short_code: id.short_code().to_string(),
            repo: id.repo().to_string(),
            installed,
            installed_version: installed.then(|| "1.0.0".to_string()),
            latest_version: Some("1.0.0".to_string()),
            latest_download_size_bytes: size,
            update_available: false,
            enabled: false,
            busy,
            operation,
            error: None,
            has_existing_user_data: false,
        }
    }

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                let (window, _panel, session) = cx.update(|cx| {
                    init_design_system(cx);
                    init_focus_engine(cx);
                    let backend: Arc<dyn LauncherBackend> = Arc::new(MockSettingsBackend::new());
                    let library = cx.new(|_| LibraryEntity::default());
                    let session = cx.new(|_| {
                        let mut s = SessionEntity::default();
                        s.0.xxmi = XxmiOverview {
                            enabled: true,
                            packages: vec![
                                make_pkg(XxmiPackageId::Libs, true, Some(2_400_000), XxmiOperationState::Idle),
                                make_pkg(XxmiPackageId::Gimi, true, Some(2_400_000), XxmiOperationState::Idle),
                                make_pkg(XxmiPackageId::Srmi, true, Some(3_100_000), XxmiOperationState::Idle),
                                make_pkg(XxmiPackageId::Zzmi, true, Some(1_800_000), XxmiOperationState::Idle),
                            ],
                            nrmm: NrmmState {
                                installed: true,
                                installed_version: Some("3.3.2".to_string()),
                                latest_version: Some("3.3.2".to_string()),
                                latest_download_size_bytes: Some(24_000_000),
                                update_available: false,
                                auto_launch: false,
                                busy: false,
                                operation: XxmiOperationState::Idle,
                                error: None,
                            },
                            checking_updates: false,
                            last_checked_at: None,
                        };
                        s
                    });
                    let s = DesignTokens::default().scale;
                    let panel_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
                    let panel_w = std::rc::Rc::clone(&panel_slot);
                    let window: gpui::AnyWindowHandle = cx
                        .open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(s.pixels(1100.0), s.pixels(1200.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            |_, cx| {
                                let ent = cx.new(|cx| {
                                    let mut panel =
                                        SettingsPanel::new(backend, library, session.clone(), cx);
                                    panel.select_category(SettingsCategory::Xxmi, cx);
                                    panel
                                });
                                *panel_w.borrow_mut() = Some(ent.clone());
                                ent
                            },
                        )
                        .expect("open window")
                        .into();
                    let panel = panel_slot.borrow().clone().unwrap();
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw idle");
                    (window, panel, session)
                });

                let scope = FocusScopeId::from("settings_panel");
                let node_y = |cx: &App, id: &str| {
                    let nodes = cx.global::<FocusEngine>().scope_nodes(&scope);
                    nodes
                        .iter()
                        .find(|n| n.id.as_str() == id)
                        .unwrap_or_else(|| {
                            let present: Vec<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
                            panic!("missing node {id}; present={present:?}")
                        })
                        .rect
                        .y
                };

                let (idle_core_dy, idle_gimi_dy, idle_srmi_dy) = cx.update(|cx| {
                    let libs_y = node_y(cx, "gp_set_toggle_xxmi_master");
                    let nrmm_y = node_y(cx, "gp_set_nrmm_launch_btn");
                    let gimi_y = node_y(cx, "gp_set_xxmi_mods_btn_GIMI");
                    let srmi_y = node_y(cx, "gp_set_xxmi_mods_btn_SRMI");
                    let zzmi_y = node_y(cx, "gp_set_xxmi_mods_btn_ZZMI");
                    (nrmm_y - libs_y, srmi_y - gimi_y, zzmi_y - srmi_y)
                });

                cx.update(|cx| {
                    session.update(cx, |s, cx| {
                        s.0.xxmi.packages[1].busy = true;
                        s.0.xxmi.packages[1].operation = XxmiOperationState::Downloading {
                            bytes_downloaded: 1_200_000,
                            total_bytes: 2_400_000,
                            speed_bps: 3_100_000,
                        };
                        s.0.xxmi.packages[2].busy = true;
                        s.0.xxmi.packages[2].operation = XxmiOperationState::Extracting {
                            bytes_done: 72,
                            total_bytes: 100,
                        };
                        cx.notify();
                    });
                    window
                        .update(cx, |_, window, cx| {
                            let _ = window.draw(cx);
                        })
                        .expect("draw active");
                    let libs_y = node_y(cx, "gp_set_toggle_xxmi_master");
                    let nrmm_y = node_y(cx, "gp_set_nrmm_launch_btn");
                    let gimi_y = node_y(cx, "gp_set_xxmi_mods_btn_GIMI");
                    let srmi_y = node_y(cx, "gp_set_xxmi_mods_btn_SRMI");
                    let zzmi_y = node_y(cx, "gp_set_xxmi_mods_btn_ZZMI");

                    assert!(
                        ((nrmm_y - libs_y) - idle_core_dy).abs() < 1.0,
                        "idle Libs row must not render progress strip"
                    );
                    assert!(
                        (srmi_y - gimi_y) > idle_gimi_dy + 12.0,
                        "GIMI downloading progress strip must expand beneath GIMI row: before={idle_gimi_dy}, after={}",
                        srmi_y - gimi_y
                    );
                    assert!(
                        (zzmi_y - srmi_y) > idle_srmi_dy + 12.0,
                        "SRMI extracting progress strip must expand beneath SRMI row: before={idle_srmi_dy}, after={}",
                        zzmi_y - srmi_y
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}
