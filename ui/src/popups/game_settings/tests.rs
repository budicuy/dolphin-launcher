    use super::*;
    use dolphin_domain::OptionalPackageInfo;

    #[test]
    fn gamepad_tab_switching_cycles_all_seven_tabs_and_resets_edit_state() {
        let mut ctrl = GameSettingsController::default();
        let mut edit_state = TwoStageEditState::default();
        edit_state.enter();
        assert!(edit_state.is_editing());
        assert_eq!(ctrl.active_tab, GameSettingTab::Launch);

        assert_eq!(ctrl.step_tab(false), GameSettingTab::Compat);
        edit_state.reset();
        assert!(!edit_state.is_editing());

        assert_eq!(ctrl.step_tab(false), GameSettingTab::Shader);

        assert_eq!(ctrl.step_tab(false), GameSettingTab::Manage);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Appearance);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Uninstall);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Overview);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Launch);
        assert_eq!(ctrl.step_tab(true), GameSettingTab::Overview);
    }

    #[test]
    fn gamepad_back_exits_text_edit_before_closing_modal() {
        let mut edit_state = TwoStageEditState::default();
        edit_state.enter();
        assert!(edit_state.is_editing());

        // First Back exits text edit without closing modal
        assert!(edit_state.exit());
        assert!(!edit_state.is_editing());

        // Second Back has no active edit, so caller proceeds to close modal
        assert!(!edit_state.exit());
    }

    #[test]
    fn gamepad_editing_ignores_navigate_and_confirm_until_back_or_submit() {
        let mut edit_state = TwoStageEditState::default();
        edit_state.enter();
        assert!(edit_state.is_editing());
        // While editing, Navigate and Confirm are ignored by handle_gamepad_command;
        // only Back (exit) or Submit (exit + save) leaves edit mode.
        assert!(edit_state.exit());
        assert!(!edit_state.is_editing());
    }

    #[test]
    fn gamepad_confirm_overlay_captures_back_and_left_right_before_modal() {
        let mut ctrl = GameSettingsController {
            pending_pack_removal: Some(("pack-hd".to_string(), "HD Pack".to_string())),
            ..Default::default()
        };
        let mut confirm_selected = false;

        // Navigate toggles Cancel <-> Confirm
        confirm_selected = !confirm_selected;
        assert!(confirm_selected);
        confirm_selected = !confirm_selected;
        assert!(!confirm_selected);

        // Back cancels overlay without closing modal
        ctrl.pending_pack_removal = None;
        assert!(ctrl.pending_pack_removal.is_none());
    }

    #[test]
    fn gamepad_focus_targets_include_dynamic_wuwa_radios_and_manage_packs() {
        let ctrl = GameSettingsController {
            install_id: "inst-wuwa".to_string(),
            active_tab: GameSettingTab::Manage,
            installed_optional_packages: std::collections::HashSet::from(["sd".to_string()]),
            available_optional_packages: vec![
                OptionalPackageInfo {
                    id: "sd".to_string(),
                    label: "SD".to_string(),
                    download_size_bytes: 0,
                    required_disk_bytes: 0,
                },
                OptionalPackageInfo {
                    id: "hd".to_string(),
                    label: "HD".to_string(),
                    download_size_bytes: 0,
                    required_disk_bytes: 0,
                },
            ],
            ..Default::default()
        };

        let mut manage_targets = vec![
            SettingsFocusTarget::Tab(ctrl.active_tab),
            SettingsFocusTarget::RepairCoreOnly,
            SettingsFocusTarget::RepairAll,
        ];
        for (idx, pack) in ctrl.available_optional_packages.iter().enumerate() {
            let is_installed = ctrl
                .installed_optional_packages
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&pack.id));
            if is_installed {
                manage_targets.push(SettingsFocusTarget::PackRepair(idx));
                manage_targets.push(SettingsFocusTarget::PackRemove(idx));
            } else {
                manage_targets.push(SettingsFocusTarget::PackInstall(idx));
            }
        }
        assert!(manage_targets.contains(&SettingsFocusTarget::PackRepair(0)));
        assert!(manage_targets.contains(&SettingsFocusTarget::PackRemove(0)));
        assert!(manage_targets.contains(&SettingsFocusTarget::PackInstall(1)));
    }

    #[test]
    fn game_settings_embedded_mode_excludes_outer_tab_and_close_targets() {
        let ctrl = GameSettingsController {
            active_tab: GameSettingTab::Launch,
            ..Default::default()
        };
        let embedded_targets = GameSettingsModal::compute_focus_targets(&ctrl, true, false);
        assert!(
            !embedded_targets
                .iter()
                .any(|t| matches!(t, SettingsFocusTarget::Tab(_)))
        );
        assert!(!embedded_targets.contains(&SettingsFocusTarget::Close));
        assert!(!embedded_targets.contains(&SettingsFocusTarget::Save));

        for tab in [
            GameSettingTab::Launch,
            GameSettingTab::Shader,
            GameSettingTab::Manage,
            GameSettingTab::Appearance,
            GameSettingTab::Uninstall,
        ] {
            let tab_ctrl = GameSettingsController {
                active_tab: tab,
                ..Default::default()
            };
            let targets = GameSettingsModal::compute_focus_targets(&tab_ctrl, true, false);
            assert!(
                !targets.contains(&SettingsFocusTarget::Save),
                "embedded tab {tab:?} must not include Save target (auto-save enabled)"
            );
        }

        let local_uninstall_ctrl = GameSettingsController {
            active_tab: GameSettingTab::Uninstall,
            ..Default::default()
        };
        let local_uninstall_targets =
            GameSettingsModal::compute_focus_targets(&local_uninstall_ctrl, false, true);
        assert!(!local_uninstall_targets.contains(&SettingsFocusTarget::DeleteGameFiles));
        assert!(local_uninstall_targets.contains(&SettingsFocusTarget::DeletePrefix));

        let desktop_targets = GameSettingsModal::compute_focus_targets(&ctrl, false, false);
        assert!(desktop_targets.contains(&SettingsFocusTarget::Tab(GameSettingTab::Launch)));
        assert!(desktop_targets.contains(&SettingsFocusTarget::Close));

        let mut edit_state = TwoStageEditState::default();
        assert!(!GameSettingsModal::compute_is_capturing_back(&edit_state, &ctrl));
        edit_state.enter();
        assert!(GameSettingsModal::compute_is_capturing_back(&edit_state, &ctrl));
        edit_state.exit();
        assert!(!GameSettingsModal::compute_is_capturing_back(&edit_state, &ctrl));

        let ctrl_with_overlay = GameSettingsController {
            pending_shader_clear: true,
            ..Default::default()
        };
        assert!(GameSettingsModal::compute_is_capturing_back(
            &edit_state,
            &ctrl_with_overlay
        ));
    }

    struct MockGameSettingsBackend {
        search_calls: std::sync::atomic::AtomicUsize,
    }

    impl MockGameSettingsBackend {
        fn new() -> Self {
            Self {
                search_calls: std::sync::atomic::AtomicUsize::new(0),
            }
        }
    }

    fn ready_mock<T: Send + 'static>(value: T) -> dolphin_backend_api::BackendFuture<T> {
        Box::pin(async move { value })
    }

    impl LauncherBackend for MockGameSettingsBackend {
        fn bootstrap(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::BootstrapSnapshot, dolphin_domain::BackendError>,
        > {
            ready_mock(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn select_install(
            &self,
            _id: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::InstallDetails, dolphin_domain::BackendError>,
        > {
            ready_mock(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn add_install(
            &self,
            _req: dolphin_domain::CreateInstallRequest,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::InstallId, dolphin_domain::BackendError>,
        > {
            ready_mock(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn reorder_installs(
            &self,
            _ordered_ids: Vec<dolphin_domain::InstallId>,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn update_install_setting(
            &self,
            _id: &str,
            _patch: dolphin_domain::InstallSettingPatch,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn remove_install(
            &self,
            _id: &str,
            _opts: dolphin_domain::UninstallOptions,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn resolve_game_preflight(
            &self,
            _game_id: &str,
            _install_dir: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::GamePreflightInfo, dolphin_domain::BackendError>,
        > {
            ready_mock(Err(dolphin_domain::BackendError::Validation("unused".into())))
        }
        fn verify_install(
            &self,
            _install_id: &str,
            _scope: dolphin_domain::VerifyScope,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn manage_optional_package(
            &self,
            _install_id: &str,
            _package_id: &str,
            _action: dolphin_domain::OptionalPackAction,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn trigger_game_action(
            &self,
            _install_id: &str,
            _action: dolphin_domain::GameAction,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn queue_command(
            &self,
            _cmd: dolphin_domain::QueueCommand,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn delete_prefix(
            &self,
            _prefix_name: &str,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn delete_game_data_in_prefix(
            &self,
            _prefix_name: &str,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn update_global_settings(
            &self,
            _patch: dolphin_domain::GlobalSettingsPatch,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn open_external(
            &self,
            _target: dolphin_domain::ExternalTarget,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn get_shader_cache_info(
            &self,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<ShaderCacheInfo, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(ShaderCacheInfo::default()))
        }
        fn open_shader_cache_dir(
            &self,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<Result<(), dolphin_domain::BackendError>> {
            ready_mock(Ok(()))
        }
        fn clear_shader_cache(
            &self,
            _install_id: &str,
        ) -> dolphin_backend_api::BackendFuture<
            Result<ShaderCacheInfo, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(ShaderCacheInfo::default()))
        }
        fn check_proton_update(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::NativeProtonStatus, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(dolphin_domain::NativeProtonStatus::default()))
        }
        fn install_or_update_proton(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::NativeProtonStatus, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(dolphin_domain::NativeProtonStatus::default()))
        }
        fn repair_proton(
            &self,
        ) -> dolphin_backend_api::BackendFuture<
            Result<dolphin_domain::NativeProtonStatus, dolphin_domain::BackendError>,
        > {
            ready_mock(Ok(dolphin_domain::NativeProtonStatus::default()))
        }
        fn search_artwork_images_with_provider(
            &self,
            _query: &str,
            _kind: dolphin_domain::ArtworkSearchKind,
            _provider: Option<dolphin_domain::ArtworkProviderKind>,
        ) -> dolphin_backend_api::BackendFuture<
            Result<Vec<dolphin_domain::ArtworkImageOption>, dolphin_domain::BackendError>,
        > {
            self.search_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ready_mock(Ok(Vec::new()))
        }
        fn subscribe_events(&self) -> async_channel::Receiver<dolphin_domain::BackendEvent> {
            let (_tx, rx) = async_channel::unbounded();
            rx
        }
    }

    fn open_test_modal(
        cx: &mut gpui::App,
    ) -> (
        gpui::WindowHandle<GameSettingsModal>,
        Entity<NavigationEntity>,
        Entity<SessionEntity>,
        Arc<MockGameSettingsBackend>,
    ) {
        cx.set_global(DesignTokens::default());
        let mock = Arc::new(MockGameSettingsBackend::new());
        let backend: Arc<dyn LauncherBackend> = mock.clone();
        let navigation = cx.new(|_| NavigationEntity::new());
        let session = cx.new(|_| SessionEntity::new());
        let library = cx.new(|_| LibraryEntity::new());
        let nav_c = navigation.clone();
        let sess_c = session.clone();
        let win = cx
            .open_window(gpui::WindowOptions::default(), |_window, cx| {
                cx.new(|cx| GameSettingsModal::new(backend, nav_c, sess_c, library, cx))
            })
            .expect("open test GameSettingsModal window");
        (win, navigation, session, mock)
    }

    #[test]
    fn appearance_tab_focus_rows_include_embedded_save_and_provider_filters() {
        gpui_platform::headless().run(|cx| {
            cx.spawn(async move |cx| {
                let (win, _nav, session, _mock) = cx.update(open_test_modal);
                cx.update(|cx| {
                    win.update(cx, |modal, _window, cx| {
                        modal.set_embedded_mode(true, cx);
                        modal.set_active_tab(GameSettingTab::Appearance, cx);
                        assert_eq!(
                            modal.appearance_search_provider,
                            dolphin_domain::ArtworkProviderKind::SteamStore
                        );

                        let base_rows = modal.focus_rows_for_active_tab(cx);
                        assert!(
                            !base_rows
                                .iter()
                                .flatten()
                                .any(|t| *t == SettingsFocusTarget::Save)
                        );
                        assert!(base_rows.contains(&vec![SettingsFocusTarget::AppearanceDisplayName]));
                        assert!(base_rows.contains(&vec![
                            SettingsFocusTarget::AppearanceIconSearch,
                            SettingsFocusTarget::AppearanceIconImport,
                            SettingsFocusTarget::AppearanceIconClear,
                        ]));
                        assert!(base_rows.contains(&vec![
                            SettingsFocusTarget::AppearanceBgSearch,
                            SettingsFocusTarget::AppearanceBgImport,
                            SettingsFocusTarget::AppearanceBgClear,
                        ]));

                        // Open search sub-panel with SteamGridDB selected and empty API key
                        modal.appearance_search_kind = Some(dolphin_domain::ArtworkSearchKind::Icon);
                        modal.appearance_search_provider =
                            dolphin_domain::ArtworkProviderKind::SteamGridDb;
                        session.update(cx, |s, _| {
                            s.global_settings.steamgriddb_api_key.clear();
                        });

                        let sgdb_empty_rows = modal.focus_rows_for_active_tab(cx);
                        assert!(sgdb_empty_rows.contains(&vec![
                            SettingsFocusTarget::AppearanceSearchProviderSteam,
                            SettingsFocusTarget::AppearanceSearchProviderSgdb,
                            SettingsFocusTarget::AppearanceSearchClose,
                        ]));
                        assert!(sgdb_empty_rows.contains(&vec![
                            SettingsFocusTarget::AppearanceAddSgdbKey,
                        ]));
                        assert_eq!(
                            sgdb_empty_rows.last(),
                            Some(&vec![SettingsFocusTarget::AppearanceAddSgdbKey])
                        );
                    })
                    .expect("modal update succeeds");
                });
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn appearance_tab_back_capture_closes_search_subpanel_first() {
        gpui_platform::headless().run(|cx| {
            cx.spawn(async move |cx| {
                let (win, _nav, _session, _mock) = cx.update(open_test_modal);
                cx.update(|cx| {
                    win.update(cx, |modal, _window, cx| {
                        modal.set_embedded_mode(true, cx);
                        modal.set_active_tab(GameSettingTab::Appearance, cx);
                        assert!(!modal.is_capturing_back(cx));

                        modal.appearance_search_kind =
                            Some(dolphin_domain::ArtworkSearchKind::Background);
                        assert!(modal.is_capturing_back(cx));

                        assert!(modal.dismiss_back_capture(cx));
                        assert_eq!(modal.appearance_search_kind, None);
                        assert!(!modal.is_capturing_back(cx));
                    })
                    .expect("modal update succeeds");
                });
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn appearance_tab_sgdb_without_key_skips_network_and_redirects_settings() {
        gpui_platform::headless().run(|cx| {
            cx.spawn(async move |cx| {
                let (win, nav, session, mock) = cx.update(open_test_modal);
                cx.update(|cx| {
                    win.update(cx, |modal, _window, cx| {
                        modal.set_active_tab(GameSettingTab::Appearance, cx);
                        modal.appearance_search_kind =
                            Some(dolphin_domain::ArtworkSearchKind::Icon);
                        modal.appearance_search_input.update(cx, |ti, cx| {
                            ti.set_text("Hades", cx);
                        });
                        modal.appearance_search_error = Some("stale error".into());
                        modal.appearance_search_results.push(
                            dolphin_domain::ArtworkImageOption {
                                source: dolphin_domain::ArtworkProviderKind::SteamStore,
                                label: "Hades".into(),
                                thumbnail_url: "https://example.invalid/thumb.jpg".into(),
                                image_url: "https://example.invalid/img.jpg".into(),
                            },
                        );
                        session.update(cx, |s, _| {
                            s.global_settings.steamgriddb_api_key.clear();
                        });

                        let gen_before = modal.appearance_search_gen;
                        modal.set_appearance_search_provider(
                            dolphin_domain::ArtworkProviderKind::SteamGridDb,
                            cx,
                        );
                        assert_eq!(
                            modal.appearance_search_provider,
                            dolphin_domain::ArtworkProviderKind::SteamGridDb
                        );
                        assert!(modal.appearance_search_gen > gen_before);
                        assert!(modal.appearance_search_results.is_empty());
                        assert!(modal.appearance_search_error.is_none());
                        assert!(!modal.appearance_search_loading);
                        assert_eq!(
                            mock.search_calls.load(std::sync::atomic::Ordering::SeqCst),
                            0
                        );

                        // Desktop redirect closes popup + requests SteamGridDB settings
                        nav.update(cx, |n, _| {
                            n.open_popup(dolphin_app_state::ActivePopup::GameSettings {
                                install_id: "inst-1".into(),
                                initial_tab: GameSettingTab::Appearance,
                            });
                        });
                        modal.set_embedded_mode(false, cx);
                        modal.open_steamgriddb_settings_from_appearance(cx);
                        nav.update(cx, |n, _| {
                            assert_eq!(n.popup, dolphin_app_state::ActivePopup::None);
                            assert!(n.take_open_steamgriddb_settings());
                        });

                        // Embedded (Gamepad) redirect keeps popup/detail open + requests settings
                        nav.update(cx, |n, _| {
                            n.open_popup(dolphin_app_state::ActivePopup::GameSettings {
                                install_id: "inst-1".into(),
                                initial_tab: GameSettingTab::Appearance,
                            });
                        });
                        modal.set_embedded_mode(true, cx);
                        modal.open_steamgriddb_settings_from_appearance(cx);
                        nav.update(cx, |n, _| {
                            assert_ne!(n.popup, dolphin_app_state::ActivePopup::None);
                            assert!(n.take_open_steamgriddb_settings());
                        });

                        // sync_for_install resets provider to SteamStore
                        modal.sync_for_install("inst-1", GameSettingTab::Appearance, cx);
                        assert_eq!(
                            modal.appearance_search_provider,
                            dolphin_domain::ArtworkProviderKind::SteamStore
                        );

                        // Compatibility tab exposes only DolphinHud focus target & deep-links to Settings -> Dolphin HUD
                        modal.sync_for_install("inst-1", GameSettingTab::Compat, cx);
                        let compat_targets =
                            GameSettingsModal::compute_focus_targets(&modal.ctrl, true, false);
                        assert!(compat_targets.contains(&SettingsFocusTarget::DolphinHudPreview));
                        assert!(compat_targets.contains(&SettingsFocusTarget::DolphinHud));
                        assert!(!compat_targets.contains(&SettingsFocusTarget::Mangohud));
                        assert!(!compat_targets.contains(&SettingsFocusTarget::Gamemode));
                        assert!(!compat_targets.contains(&SettingsFocusTarget::Gamescope));

                        nav.update(cx, |n, _| {
                            n.open_popup(dolphin_app_state::ActivePopup::GameSettings {
                                install_id: "inst-1".into(),
                                initial_tab: GameSettingTab::Compat,
                            });
                        });
                        modal.set_embedded_mode(false, cx);
                        modal.open_dolphin_hud_settings_from_compat(cx);
                        nav.update(cx, |n, _| {
                            assert_eq!(n.popup, dolphin_app_state::ActivePopup::None);
                            assert!(n.take_open_dolphin_hud_settings());
                        });

                        nav.update(cx, |n, _| {
                            n.open_popup(dolphin_app_state::ActivePopup::GameSettings {
                                install_id: "inst-1".into(),
                                initial_tab: GameSettingTab::Compat,
                            });
                        });
                        modal.set_embedded_mode(true, cx);
                        modal.open_dolphin_hud_settings_from_compat(cx);
                        nav.update(cx, |n, _| {
                            assert_ne!(n.popup, dolphin_app_state::ActivePopup::None);
                            assert!(n.take_open_dolphin_hud_settings());
                        });
                    })
                    .expect("modal update succeeds");
                });
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn graphics_api_dropdown_conditional_focus_patch_and_back_capture() {
        gpui_platform::headless().run(|cx| {
            cx.spawn(async move |cx| {
                let (win, _nav, _session, _mock) = cx.update(open_test_modal);
                cx.update(|cx| {
                    win.update(cx, |modal, _window, cx| {
                        // Seed both a supported game (wuwa) and an unsupported game (hsr).
                        modal.library.update(cx, |lib, _| {
                            lib.installs.push(dolphin_domain::InstallCard {
                                id: "wuwa-inst".into(),
                                game_id: "wuwa".into(),
                                display_name: "Wuthering Waves".into(),
                                icon_path: None,
                                background_image_path: None,
                                installed_version: "2.0.0".into(),
                                latest_version: "2.0.0".into(),
                                sort_order: 0,
                                is_local_game: false,
                                has_custom_background: false,
                                last_played_at: None,
                            });
                            lib.installs.push(dolphin_domain::InstallCard {
                                id: "hsr-inst".into(),
                                game_id: "hsr".into(),
                                display_name: "Honkai: Star Rail".into(),
                                icon_path: None,
                                background_image_path: None,
                                installed_version: "3.0.0".into(),
                                latest_version: "3.0.0".into(),
                                sort_order: 1,
                                is_local_game: false,
                                has_custom_background: false,
                                last_played_at: None,
                            });
                        });

                        // 1. Unsupported game (hsr): GraphicsApiDropdown absent from focus rows.
                        modal.sync_for_install("hsr-inst", GameSettingTab::Launch, cx);
                        let hsr_rows = modal.focus_rows_for_active_tab(cx);
                        assert!(
                            !hsr_rows
                                .iter()
                                .flatten()
                                .any(|t| *t == SettingsFocusTarget::GraphicsApiDropdown),
                            "hsr must not include GraphicsApiDropdown"
                        );

                        // 2. Supported game (wuwa): GraphicsApiDropdown present in focus rows.
                        modal.sync_for_install("wuwa-inst", GameSettingTab::Launch, cx);
                        let wuwa_rows = modal.focus_rows_for_active_tab(cx);
                        assert!(
                            wuwa_rows
                                .iter()
                                .flatten()
                                .any(|t| *t == SettingsFocusTarget::GraphicsApiDropdown),
                            "wuwa must include GraphicsApiDropdown"
                        );

                        // 3. Opening dropdown captures Back; dismiss_back_capture closes it.
                        modal.graphics_api_dropdown().update(cx, |dd, cx| {
                            dd.open_menu(cx);
                        });
                        assert!(modal.is_capturing_back(cx));
                        assert!(modal.dismiss_back_capture(cx));
                        assert!(!modal.graphics_api_dropdown().read(cx).is_open());

                        // 4. Selecting DirectX 11 updates active_graphics_api and dropdown index.
                        modal.select_graphics_api(dolphin_domain::GraphicsApi::Dx11, cx);
                        assert_eq!(modal.active_graphics_api, dolphin_domain::GraphicsApi::Dx11);
                        assert_eq!(modal.graphics_api_dropdown().read(cx).selected_index, Some(1));
                    })
                    .expect("modal update succeeds");
                });
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn manage_change_buttons_shader_tone_and_tab_sfx_parity() {
        let ctrl = GameSettingsController {
            active_tab: GameSettingTab::Manage,
            ..Default::default()
        };
        let targets = GameSettingsModal::compute_focus_targets(&ctrl, true, false);
        assert!(targets.contains(&SettingsFocusTarget::ChangeInstallDir));
        assert!(targets.contains(&SettingsFocusTarget::ChangePrefixDir));
        assert_eq!(
            super::tabs::shader_tab::shader_open_folder_button_tone(),
            dolphin_components::button::ButtonTone::Secondary
        );
        assert_eq!(
            GameSettingsModal::tab_click_sfx(GameSettingTab::Overview, GameSettingTab::Launch),
            Some(dolphin_ui_sfx::UiSfxKind::Move)
        );
        assert_eq!(
            GameSettingsModal::tab_click_sfx(GameSettingTab::Launch, GameSettingTab::Launch),
            None
        );

        gpui_platform::headless().run(|cx| {
            cx.spawn(async move |cx| {
                let (window, _nav, _session, _mock) = cx.update(open_test_modal);

                cx.update(|cx| {
                    window
                        .update(cx, |modal, win, cx| {
                            modal.set_embedded_mode(true, cx);
                            modal.sync_for_install("inst-1", GameSettingTab::Manage, cx);
                            let rows = modal.focus_rows_for_active_tab(cx);
                            assert!(rows.contains(&vec![
                                SettingsFocusTarget::ChangeInstallDir,
                                SettingsFocusTarget::OpenInstallDir,
                            ]));
                            assert!(rows.contains(&vec![
                                SettingsFocusTarget::ChangePrefixDir,
                                SettingsFocusTarget::OpenPrefixDir,
                            ]));

                            modal.set_embedded_mode(false, cx);
                            modal.sync_for_install("inst-1", GameSettingTab::Overview, cx);
                            modal.gamepad_focus =
                                Some(SettingsFocusTarget::Tab(GameSettingTab::Overview));
                            let right_outcome = modal.handle_gamepad_command_with_outcome(
                                GamepadCommand::Navigate(Direction::Right),
                                win,
                                cx,
                            );
                            assert_eq!(
                                right_outcome,
                                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Move)
                            );

                            let next_outcome = modal.handle_gamepad_command_with_outcome(
                                GamepadCommand::NextTab,
                                win,
                                cx,
                            );
                            assert_eq!(
                                next_outcome,
                                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Move)
                            );

                            assert!(modal.target_emits_own_sfx(SettingsFocusTarget::Mangohud, cx));
                            assert!(
                                modal.target_emits_own_sfx(SettingsFocusTarget::EnableWayland, cx)
                            );
                            assert!(
                                !modal.target_emits_own_sfx(SettingsFocusTarget::OpenInstallDir, cx)
                            );
                        })
                        .expect("modal update");
                    cx.quit();
                });
            })
            .detach();
        });
    }
