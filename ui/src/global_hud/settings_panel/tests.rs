    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    use gpui::{AppContext, WindowOptions};
    use dolphin_backend_api::BackendFuture;
    use dolphin_domain::{
        AppUpdateOperationState, AppUpdateStatus, BackendError, BackendEvent, BootstrapSnapshot,
        CreateInstallRequest, ExternalTarget, GameAction, GamePreflightInfo, InstallCard,
        InstallDetails, InstallId, InstallSettingPatch, OptionalPackAction, PrefixEntryInfo,
        QueueCommand, ShaderCacheInfo, UninstallOptions, UpdateChannel, VerifyScope,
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

        fn repair_app_update_count(&self) -> usize {
            *self
                .repair_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
        }

        fn recorded_open_external(&self) -> Vec<ExternalTarget> {
            self.open_external_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }

        fn recorded_delete_xxmi_packages(
            &self,
        ) -> Vec<(dolphin_domain::XxmiPackageId, dolphin_domain::XxmiDeleteMode)> {
            self.delete_xxmi_package_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }

        fn delete_dolphin_hud_count(&self) -> usize {
            *self
                .delete_dolphin_hud_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
        }

        fn recorded_delete_xxmi(&self) -> Vec<dolphin_domain::XxmiDeleteMode> {
            self.delete_xxmi_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }

        fn recorded_xxmi_downloads(&self) -> Vec<(dolphin_domain::XxmiPackageId, bool)> {
            self.xxmi_download_options_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }

        fn recorded_patches(&self) -> Vec<GlobalSettingsPatch> {
            self.patches
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }

        fn check_app_update_count(&self) -> usize {
            *self
                .check_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
        }

        fn install_app_update_count(&self) -> usize {
            *self
                .install_app_update_calls
                .lock()
                .unwrap_or_else(|p| p.into_inner())
        }

        fn request_restart_count(&self) -> usize {
            *self
                .request_restart_calls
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
    fn rail_navigation_switches_categories_and_blocks_entering_empty_prefix_content() {
        let backend = Arc::new(MockSettingsBackend::new());
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, _) = open_test_panel(cx, backend, Vec::new(), Vec::new());
                    win.update(cx, |panel, window, cx| {
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);
                        assert!(!panel.is_capturing_back(cx));

                        for expected in [
                            SettingsCategory::Downloads,
                            SettingsCategory::Storage,
                            SettingsCategory::Proton,
                            SettingsCategory::LocalGame,
                            SettingsCategory::DolphinHud,
                            SettingsCategory::Xxmi,
                            SettingsCategory::Updates,
                            SettingsCategory::About,
                        ] {
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx
                            ));
                            assert_eq!(panel.active_category(), expected);
                        }

                        // Clamp at bottom of rail (Option 4B: silent at boundary)
                        assert_eq!(
                            panel.handle_gamepad_command_with_outcome(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx
                            ),
                            crate::PanelNavOutcome::ConsumedSilent
                        );
                        assert_eq!(panel.active_category(), SettingsCategory::About);

                        // Step back up to DolphinHud (About -> Updates -> Xxmi -> DolphinHud)
                        assert_eq!(
                            panel.handle_gamepad_command_with_outcome(
                                GamepadCommand::Navigate(Direction::Up),
                                window,
                                cx
                            ),
                            crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                        );
                        assert_eq!(panel.active_category(), SettingsCategory::Updates);
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Up),
                            window,
                            cx
                        ));
                        assert_eq!(panel.active_category(), SettingsCategory::Xxmi);
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Up),
                            window,
                            cx
                        ));
                        assert_eq!(panel.active_category(), SettingsCategory::DolphinHud);

                        // Storage starts with Refresh + both hero cards + Change buttons
                        panel.select_category(SettingsCategory::Storage, cx);
                        assert_eq!(
                            panel.focus_rows(cx),
                            vec![
                                SettingsRow::StorageRefresh,
                                SettingsRow::StorageGamesCard,
                                SettingsRow::StorageGamesChangeDir,
                                SettingsRow::StoragePrefixesCard,
                                SettingsRow::StoragePrefixesChangeDir,
                            ]
                        );
                    })
                    .expect("panel update succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn content_back_returns_to_rail_and_inline_confirm_traps_navigation() {
        let backend = Arc::new(MockSettingsBackend::new());
        let game_pfx = PrefixEntryInfo {
            name: "genshin".into(),
            path: "/prefixes/genshin".into(),
            size_bytes: 1_024_000,
            is_shared: false,
            is_legacy: false,
            used_by_install_ids: vec!["genshin".into()],
            per_game_sizes: std::collections::HashMap::new(),
        };
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    let (win, _) = open_test_panel(
                        cx,
                        backend,
                        vec![game_pfx],
                        vec![InstallCard {
                            id: "genshin".into(),
                            game_id: "genshin".into(),
                            display_name: "Genshin Impact".into(),
                            icon_path: None,
                            background_image_path: None,
                            installed_version: "1.0.0".into(),
                            latest_version: "1.0.0".into(),
                            sort_order: 0,
                            is_local_game: false,
                            has_custom_background: false,
                            last_played_at: None,
                        }],
                    );
                    win.update(cx, |panel, window, cx| {
                        // Move to Downloads, enter Content, then Back returns to Rail
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        );
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        assert!(panel.is_capturing_back(cx));
                        assert!(panel.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);
                        assert!(!panel.is_capturing_back(cx));

                        // Navigate to Storage, switch to Prefixes card, open prefix dropdown, trigger Delete
                        panel.select_category(SettingsCategory::Storage, cx);
                        assert_eq!(panel.active_category(), SettingsCategory::Storage);
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        // Activate StoragePrefixesCard
                        panel.focused_row = Some(SettingsRow::StoragePrefixesCard);
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        // Focus prefix row, open dropdown, select Delete Prefix (index 1), confirm
                        panel.focused_row = Some(SettingsRow::StoragePrefixRow("genshin".into()));
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert!(panel.is_capturing_back(cx));
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                    })
                    .expect("panel update succeeds");
                    win
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        assert!(panel.has_inline_confirmation());
                        assert!(panel.is_capturing_back(cx));

                        // Up/Down must be trapped and not leave confirmation or change zone
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Up),
                            window,
                            cx
                        ));
                        assert!(panel.has_inline_confirmation());

                        // Right switches from Cancel to Confirm, Left switches back to Cancel
                        assert_eq!(panel.inline_prompt_choice, 0);
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert_eq!(panel.inline_prompt_choice, 1);
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Left),
                            window,
                            cx
                        ));
                        assert_eq!(panel.inline_prompt_choice, 0);

                        // Back cancels inline confirmation without leaving Content
                        assert!(panel.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert!(!panel.has_inline_confirmation());
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                    })
                    .expect("panel update succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn prefixes_tab_partitions_game_prefixes_and_legacy_shared_prefix() {
        let backend = Arc::new(MockSettingsBackend::new());
        let game_pfx = PrefixEntryInfo {
            name: "genshin".into(),
            path: "/prefixes/genshin".into(),
            size_bytes: 2_048_000,
            is_shared: false,
            is_legacy: false,
            used_by_install_ids: vec!["genshin".into()],
            per_game_sizes: std::collections::HashMap::new(),
        };
        let legacy_shared = PrefixEntryInfo {
            name: "SHARED".into(),
            path: "/prefixes/SHARED".into(),
            size_bytes: 512_000,
            is_shared: true,
            is_legacy: true,
            used_by_install_ids: vec![],
            per_game_sizes: std::collections::HashMap::new(),
        };
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, _) =
                        open_test_panel(cx, backend, vec![game_pfx, legacy_shared], Vec::new());
                    win.update(cx, |panel, window, cx| {
                        panel.select_category(SettingsCategory::Storage, cx);
                        assert_eq!(panel.active_category(), SettingsCategory::Storage);
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::StoragePrefixesCard);
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        let rows = panel.focus_rows(cx);
                        assert_eq!(
                            rows,
                            vec![
                                SettingsRow::StorageRefresh,
                                SettingsRow::StorageGamesCard,
                                SettingsRow::StorageGamesChangeDir,
                                SettingsRow::StoragePrefixesCard,
                                SettingsRow::StoragePrefixesChangeDir,
                                SettingsRow::StoragePrefixRow("genshin".into()),
                                SettingsRow::StorageLegacyPrefixRow("SHARED".into()),
                            ]
                        );
                    })
                    .expect("panel update succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn horizontal_controls_step_workers_and_speed_limit_and_persist() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        // Move to Downloads and enter Content
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);

                        let initial_workers = session.read(cx).global_settings.download_workers;
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        let stepped_workers = session.read(cx).global_settings.download_workers;
                        assert_eq!(
                            stepped_workers,
                            step_download_workers(initial_workers, 1)
                        );

                        // Move down to SpeedLimit and step right (0 -> 5120)
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert_eq!(
                            session.read(cx).global_settings.max_download_speed_kbps,
                            5_120
                        );
                    })
                    .expect("panel update succeeds");
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches.iter().any(|p| p.download_workers.is_some()),
                    "expected download_workers patch to be persisted"
                );
                assert!(
                    patches
                        .iter()
                        .any(|p| p.max_download_speed_kbps == Some(5_120)),
                    "expected speed limit patch 5120 KB/s to be persisted"
                );
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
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
    fn on_drawer_opened_clears_inline_confirmation_and_resets_to_rail() {
        let backend = Arc::new(MockSettingsBackend::new());
        let game_pfx = PrefixEntryInfo {
            name: "genshin".into(),
            path: "/prefixes/genshin".into(),
            size_bytes: 1_024_000,
            is_shared: false,
            is_legacy: false,
            used_by_install_ids: vec!["genshin".into()],
            per_game_sizes: std::collections::HashMap::new(),
        };
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    let (win, _) = open_test_panel(cx, backend, vec![game_pfx], Vec::new());
                    win.update(cx, |panel, window, cx| {
                        panel.select_category(SettingsCategory::Storage, cx);
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::StoragePrefixesCard);
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        panel.focused_row = Some(SettingsRow::StoragePrefixRow("genshin".into()));
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                    })
                    .expect("panel update succeeds");
                    win
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert!(panel.has_inline_confirmation());
                        assert_eq!(panel.inline_prompt_choice, 1);

                        // Simulate closing via mouse/backdrop and reopening the drawer
                        panel.on_drawer_opened(cx);
                        assert!(!panel.has_inline_confirmation());
                        assert_eq!(panel.inline_prompt_choice, 0);
                        assert!(!panel.is_capturing_back(cx));
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);
                    })
                    .expect("panel update succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn startup_video_row_in_general_category_toggles_and_persists() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        let rows = panel.focus_rows(cx);
                        assert_eq!(
                            rows,
                            vec![
                                SettingsRow::GamepadModeUi,
                                SettingsRow::Language,
                                SettingsRow::UiScale,
                                SettingsRow::FontSize,
                                SettingsRow::UiSoundEffects,
                                SettingsRow::StartupVideo,
                                SettingsRow::NavigationGuide,
                                SettingsRow::BrandLogo,
                                SettingsRow::AfterLaunch,
                                SettingsRow::SteamGridDbApiKey,
                                SettingsRow::SteamGridDbApiHelpLink,
                            ]
                        );
                        assert!(panel.startup_video_toggle.read(cx).checked);

                        // Enter Content -> navigate down to StartupVideo
                        let startup_idx = rows
                            .iter()
                            .position(|r| matches!(r, SettingsRow::StartupVideo))
                            .expect("StartupVideo row present");
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        for _ in 0..startup_idx {
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx
                            ));
                        }
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::StartupVideo)
                        );

                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Confirm,
                            window,
                            cx
                        ));
                        assert!(!panel.startup_video_toggle.read(cx).checked);
                        assert!(!session.read(cx).global_settings.startup_video_enabled);
                    })
                    .expect("panel update succeeds");
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches
                        .iter()
                        .any(|p| p.startup_video_enabled == Some(false)),
                    "expected startup_video_enabled: Some(false) patch, got {patches:?}"
                );

                // Sync back from SessionEntity
                cx.update(|cx| {
                    session.update(cx, |sess, cx| {
                        sess.global_settings.startup_video_enabled = true;
                        cx.notify();
                    });
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
                cx.update(|cx| {
                    win.update(cx, |panel, _window, cx| {
                        assert!(panel.startup_video_toggle.read(cx).checked);
                    })
                    .expect("panel read succeeds");
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn gamepad_settings_launcher_updates_rows_and_action_labels() {
        let backend = Arc::new(MockSettingsBackend::new());
        *backend.install_app_update_result.lock().unwrap() = Ok(AppUpdateStatus {
            managed_install: true,
            operation: AppUpdateOperationState::ReadyToRestart,
            ..Default::default()
        });
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) =
                    cx.update(|cx| open_test_panel(cx, backend_c, Vec::new(), Vec::new()));
                cx.update(|cx| {
                    session.update(cx, |sess, cx| {
                        sess.app_update = AppUpdateStatus {
                            current_version: "1.0.0".into(),
                            current_commit: "abc1234".into(),
                            current_channel: "stable".into(),
                            channel: UpdateChannel::Stable,
                            latest_version: Some("1.1.0".into()),
                            update_available: true,
                            is_channel_switch: false,
                            managed_install: true,
                            operation: AppUpdateOperationState::Idle,
                            ..Default::default()
                        };
                        cx.notify();
                    });
                });

                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        // Navigate rail down to Updates (7 steps from General)
                        for _ in 0..7 {
                            panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx,
                            );
                        }
                        assert_eq!(panel.active_category(), SettingsCategory::Updates);

                        let rows = panel.focus_rows(cx);
                        assert_eq!(
                            rows,
                            vec![
                                SettingsRow::UpdateChannel,
                                SettingsRow::AutoCheckUpdates,
                                SettingsRow::CheckForUpdates,
                                SettingsRow::InstallOrRestart,
                                SettingsRow::RepairLauncher,
                            ]
                        );

                        // Verify action labels across states
                        assert_eq!(
                            SettingsPanel::app_update_install_label(
                                &session.read(cx).app_update
                            ),
                            "Update & Restart"
                        );
                        assert_eq!(
                            SettingsPanel::app_update_install_label(&AppUpdateStatus {
                                channel: UpdateChannel::Beta,
                                update_available: true,
                                is_channel_switch: true,
                                managed_install: true,
                                ..Default::default()
                            }),
                            "Switch to Beta & Restart"
                        );
                        assert_eq!(
                            SettingsPanel::app_update_install_label(&AppUpdateStatus {
                                channel: UpdateChannel::Stable,
                                update_available: true,
                                is_channel_switch: true,
                                managed_install: true,
                                ..Default::default()
                            }),
                            "Switch to Stable & Restart"
                        );
                        assert_eq!(
                            SettingsPanel::app_update_install_label(&AppUpdateStatus {
                                managed_install: true,
                                operation: AppUpdateOperationState::ReadyToRestart,
                                ..Default::default()
                            }),
                            "Restart Now"
                        );
                        assert!(!SettingsPanel::app_update_install_enabled(
                            &AppUpdateStatus {
                                managed_install: false,
                                update_available: true,
                                ..Default::default()
                            }
                        ));

                        // Enter Content -> UpdateChannel -> Right does NOT switch to disabled Stable (Coming Soon)
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::UpdateChannel)
                        );
                        let _ = panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        );
                        assert_eq!(
                            session.read(cx).global_settings.update_channel,
                            UpdateChannel::Beta
                        );

                        // Down -> AutoCheckUpdates -> Confirm toggles OFF
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::AutoCheckUpdates)
                        );
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(!session.read(cx).global_settings.auto_check_updates);

                        // Down -> CheckForUpdates -> Confirm triggers check_app_update
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::CheckForUpdates)
                        );
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));

                        // Down -> InstallOrRestart -> Confirm triggers install + restart
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::InstallOrRestart)
                        );
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                    })
                    .expect("panel update succeeds");
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    !patches
                        .iter()
                        .any(|p| p.update_channel == Some(UpdateChannel::Stable)),
                    "Stable channel is Coming Soon and must not be patched, got {patches:?}"
                );
                assert!(
                    patches.iter().any(|p| p.auto_check_updates == Some(false)),
                    "expected auto_check_updates: Some(false), got {patches:?}"
                );
                assert_eq!(backend.check_app_update_count(), 1);
                assert_eq!(backend.install_app_update_count(), 1);
                assert_eq!(backend.request_restart_count(), 1);

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn steamgriddb_api_key_two_stage_edit_save_and_clear_work() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);

        gpui_platform::headless().run(move |cx| {
            cx.spawn(async move |cx| {
                let (win, session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        assert!(!panel.is_editing_text());
                        assert_eq!(panel.text_input_focus_handles(cx).len(), 1);

                        // Navigate to SteamGridDbApiKey in General
                        let key_idx = panel
                            .focus_rows(cx)
                            .iter()
                            .position(|r| matches!(r, SettingsRow::SteamGridDbApiKey))
                            .expect("SteamGridDbApiKey row present");
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        for _ in 0..key_idx {
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx
                            ));
                        }
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::SteamGridDbApiKey)
                        );

                        // Confirm enters two-stage text edit mode
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());
                        assert!(panel.is_capturing_back(cx));

                        // Back exits text edit mode without leaving Content zone
                        assert!(panel.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert!(!panel.is_editing_text());
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);

                        // Set text with whitespace, save trims and persists
                        panel.steamgriddb_api_key_input.update(cx, |ti, cx| {
                            ti.set_text("  sgdb-secret-key  ", cx);
                        });
                        panel.save_steamgriddb_api_key(false, cx);
                        assert_eq!(
                            session.read(cx).global_settings.steamgriddb_api_key,
                            "sgdb-secret-key"
                        );

                        // Clear resets input and persists empty string
                        panel.save_steamgriddb_api_key(true, cx);
                        assert_eq!(panel.steamgriddb_api_key_input.read(cx).text(), "");
                        assert_eq!(session.read(cx).global_settings.steamgriddb_api_key, "");
                    })
                    .expect("panel update succeeds");
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches
                        .iter()
                        .any(|p| p.steamgriddb_api_key.as_deref() == Some("sgdb-secret-key")),
                    "expected saved steamgriddb_api_key patch, got {patches:?}"
                );
                assert!(
                    patches
                        .iter()
                        .any(|p| p.steamgriddb_api_key.as_deref() == Some("")),
                    "expected cleared steamgriddb_api_key patch, got {patches:?}"
                );

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn steamgriddb_text_edit_resets_on_category_switch_and_save_clear_exit() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);

        gpui_platform::headless().run(move |cx| {
            cx.spawn(async move |cx| {
                let (win, _session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        // Enter SteamGridDbApiKey two-stage edit mode
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::SteamGridDbApiKey);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());

                        // Switching category via select_category resets text_edit immediately
                        panel.select_category(SettingsCategory::Downloads, cx);
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        assert!(!panel.is_editing_text());

                        // Return to General, re-enter text edit, then step_category resets it too
                        panel.select_category(SettingsCategory::General, cx);
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::SteamGridDbApiKey);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());

                        panel.step_category(1, cx);
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        assert!(!panel.is_editing_text());

                        // Return to General, enter text edit, save + exit_text_edit exits cleanly
                        panel.select_category(SettingsCategory::General, cx);
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::SteamGridDbApiKey);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());

                        panel.steamgriddb_api_key_input.update(cx, |ti, cx| {
                            ti.set_text("key-123", cx);
                        });
                        panel.save_steamgriddb_api_key(false, cx);
                        assert!(panel.exit_text_edit(window, cx));
                        assert!(!panel.is_editing_text());

                        // Re-enter text edit, clear + exit_text_edit exits cleanly
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.is_editing_text());
                        panel.save_steamgriddb_api_key(true, cx);
                        assert!(panel.exit_text_edit(window, cx));
                        assert!(!panel.is_editing_text());
                    })
                    .expect("panel update succeeds");
                });

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn steamgriddb_help_link_hides_when_key_saved_and_focus_helper_targets_key_row() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);

        gpui_platform::headless().run(move |cx| {
            cx.spawn(async move |cx| {
                let (win, _session) =
                    cx.update(|cx| open_test_panel(cx, backend_c, Vec::new(), Vec::new()));
                cx.update(|cx| {
                    win.update(cx, |panel, _window, cx| {
                        // (a) When API key is empty, focus_rows() includes SteamGridDbApiHelpLink
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        assert!(
                            panel
                                .focus_rows(cx)
                                .contains(&SettingsRow::SteamGridDbApiHelpLink),
                            "help link row must be focusable when API key is empty"
                        );

                        // Focus the help link row, then save a non-empty API key
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::SteamGridDbApiHelpLink);
                        panel.steamgriddb_api_key_input.update(cx, |ti, cx| {
                            ti.set_text("sgdb-valid-key", cx);
                        });
                        panel.save_steamgriddb_api_key(false, cx);

                        // (b) Help link disappears and focused_row stays valid (not stuck on help link)
                        let rows_after_save = panel.focus_rows(cx);
                        assert!(
                            !rows_after_save.contains(&SettingsRow::SteamGridDbApiHelpLink),
                            "help link row must hide immediately when API key is saved"
                        );
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::SteamGridDbApiKey),
                            "focused_row must fall back safely to SteamGridDbApiKey"
                        );

                        // (c) Clearing the key restores SteamGridDbApiHelpLink
                        panel.save_steamgriddb_api_key(true, cx);
                        assert!(
                            panel
                                .focus_rows(cx)
                                .contains(&SettingsRow::SteamGridDbApiHelpLink),
                            "help link row must reappear when API key is cleared"
                        );

                        // (d) focus_steamgriddb_api_key() jumps from another category/rail directly to key row
                        panel.select_category(SettingsCategory::Downloads, cx);
                        assert_eq!(panel.active_category(), SettingsCategory::Downloads);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);

                        panel.focus_steamgriddb_api_key(cx);
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::SteamGridDbApiKey)
                        );
                        assert!(panel.pending_scroll_to_focus);
                    })
                    .expect("panel update succeeds");
                });

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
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
    fn xxmi_category_rows_gate_enable_and_update_until_downloaded_and_outdated() {
        assert_eq!(SettingsCategory::ALL.len(), 9);
        assert!(SettingsCategory::ALL.contains(&SettingsCategory::LocalGame));
        assert!(SettingsCategory::ALL.contains(&SettingsCategory::DolphinHud));
        assert!(SettingsCategory::ALL.contains(&SettingsCategory::Xxmi));

        let backend = Arc::new(MockSettingsBackend::new());
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, session) = open_test_panel(cx, backend, Vec::new(), Vec::new());

                    // 1. No packages installed: master toggle OFF, Update disabled, per-game Enable absent (Download shown).
                    session.update(cx, |s, _| {
                        s.xxmi = dolphin_domain::XxmiOverview {
                            enabled: false,
                            nrmm: dolphin_domain::NrmmState::default(),
                            checking_updates: false,
                            last_checked_at: None,
                            packages: dolphin_domain::XxmiPackageId::ALL
                                .into_iter()
                                .map(|id| dolphin_domain::XxmiPackageState {
                                    id,
                                    game_id: id.game_id().map(str::to_string),
                                    display_name: id.display_name().to_string(),
                                    short_code: id.short_code().to_string(),
                                    repo: id.repo().to_string(),
                                    installed: false,
                                    installed_version: None,
                                    latest_version: None,
                                    update_available: false,
                                    enabled: false,
                                    busy: false,
                                    error: None,
                                    has_existing_user_data: false,
                                })
                                .collect(),
                        };
                    });

                    win.update(cx, |panel, window, cx| {
                        panel.select_category(SettingsCategory::Xxmi, cx);
                        assert_eq!(panel.active_category(), SettingsCategory::Xxmi);
                        let rows = panel.focus_rows(cx);
                        assert!(rows.contains(&SettingsRow::XxmiMasterToggle));
                        assert!(rows.contains(&SettingsRow::XxmiCheckUpdates));
                        assert!(
                            !rows.contains(&SettingsRow::XxmiUpdatePackage(
                                dolphin_domain::XxmiPackageId::Libs
                            )),
                            "Update Libs must be disabled when update_available == false"
                        );
                        assert!(rows.contains(&SettingsRow::XxmiDownloadPackage(
                            dolphin_domain::XxmiPackageId::Wwmi
                        )));
                        assert!(
                            !rows.contains(&SettingsRow::XxmiGameToggle(
                                dolphin_domain::XxmiPackageId::Wwmi
                            )),
                            "Per-game Enable must not be focusable before download"
                        );

                        // Navigate right into Content and step down through rows
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        ));
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx,
                        ));
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Left),
                            window,
                            cx,
                        ));
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Rail);
                    })
                    .expect("panel update 1");

                    // 2. Installed with update_available == false vs true
                    session.update(cx, |s, _| {
                        for pkg in &mut s.xxmi.packages {
                            if pkg.id == dolphin_domain::XxmiPackageId::Libs {
                                pkg.installed = true;
                                pkg.installed_version = Some("1.4.6".into());
                            }
                            if pkg.id == dolphin_domain::XxmiPackageId::Wwmi {
                                pkg.installed = true;
                                pkg.installed_version = Some("1.2.2".into());
                                pkg.update_available = false;
                            }
                        }
                    });
                    win.update(cx, |panel, _window, cx| {
                        let rows = panel.focus_rows(cx);
                        assert!(rows.contains(&SettingsRow::XxmiGameToggle(
                            dolphin_domain::XxmiPackageId::Wwmi
                        )));
                        assert!(rows.contains(&SettingsRow::XxmiOpenModsDir(
                            dolphin_domain::XxmiPackageId::Wwmi
                        )));
                        assert!(
                            !rows.contains(&SettingsRow::XxmiUpdatePackage(
                                dolphin_domain::XxmiPackageId::Wwmi
                            )),
                            "Update must stay disabled when update_available == false"
                        );
                    })
                    .expect("panel update 2");

                    session.update(cx, |s, _| {
                        if let Some(wwmi) = s
                            .xxmi
                            .packages
                            .iter_mut()
                            .find(|p| p.id == dolphin_domain::XxmiPackageId::Wwmi)
                        {
                            wwmi.latest_version = Some("1.3.0".into());
                            wwmi.update_available = true;
                        }
                    });
                    win.update(cx, |panel, _window, cx| {
                        let rows = panel.focus_rows(cx);
                        assert!(
                            rows.contains(&SettingsRow::XxmiUpdatePackage(
                                dolphin_domain::XxmiPackageId::Wwmi
                            )),
                            "Update must become enabled/focusable when update_available == true"
                        );
                    })
                    .expect("panel update 3");

                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn hud_category_exposes_delete_row_when_installed_or_corrupted_and_confirms_delete() {
        let mock = Arc::new(MockSettingsBackend::new());
        let mock_check = mock.clone();
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, session) = open_test_panel(cx, mock, Vec::new(), Vec::new());

                    // NotInstalled -> no HudDelete
                    win.update(cx, |panel, _window, cx| {
                        panel.select_category(SettingsCategory::DolphinHud, cx);
                        assert!(!panel.focus_rows(cx).contains(&SettingsRow::HudDelete));
                    })
                    .unwrap();

                    // Corrupted -> HudDelete visible
                    session.update(cx, |s, _| {
                        s.dolphin_hud.installed = false;
                        s.dolphin_hud.health = DolphinHudHealth::Corrupted;
                    });
                    win.update(cx, |panel, _window, cx| {
                        assert!(panel.focus_rows(cx).contains(&SettingsRow::HudDelete));
                    })
                    .unwrap();

                    // Running -> HudDelete hidden
                    session.update(cx, |s, _| {
                        s.running_state = RunningState::Running;
                    });
                    win.update(cx, |panel, _window, cx| {
                        assert!(!panel.focus_rows(cx).contains(&SettingsRow::HudDelete));
                    })
                    .unwrap();

                    // Healthy + Idle -> activate HudDelete -> Right -> Confirm -> backend called
                    session.update(cx, |s, _| {
                        s.running_state = RunningState::Idle;
                        s.dolphin_hud.installed = true;
                        s.dolphin_hud.health = DolphinHudHealth::Healthy;
                    });
                    win.update(cx, |panel, window, cx| {
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::HudDelete);
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert!(panel.state.confirm_delete_hud());
                        assert_eq!(panel.inline_prompt_choice, 0);
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        assert_eq!(panel.inline_prompt_choice, 1);
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert!(!panel.state.confirm_delete_hud());
                    })
                    .unwrap();
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;
                cx.update(|cx| {
                    assert_eq!(mock_check.delete_dolphin_hud_count(), 1);
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn xxmi_category_two_step_delete_flow_and_preserved_only_mode() {
        let mock = Arc::new(MockSettingsBackend::new());
        let mock_check = mock.clone();
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, session) = open_test_panel(cx, mock, Vec::new(), Vec::new());

                    // 1. Runtime installed -> 3 choices in ChooseMode
                    session.update(cx, |s, _| {
                        s.xxmi = dolphin_domain::XxmiOverview {
                            enabled: true,
                            nrmm: dolphin_domain::NrmmState::default(),
                            checking_updates: false,
                            last_checked_at: None,
                            packages: dolphin_domain::XxmiPackageId::ALL
                                .into_iter()
                                .map(|id| dolphin_domain::XxmiPackageState {
                                    id,
                                    game_id: id.game_id().map(str::to_string),
                                    display_name: id.display_name().to_string(),
                                    short_code: id.short_code().to_string(),
                                    repo: id.repo().to_string(),
                                    installed: id == dolphin_domain::XxmiPackageId::Libs
                                        || id == dolphin_domain::XxmiPackageId::Gimi,
                                    installed_version: Some("1.0.0".into()),
                                    latest_version: None,
                                    update_available: false,
                                    enabled: false,
                                    busy: false,
                                    error: None,
                                    has_existing_user_data: id
                                        == dolphin_domain::XxmiPackageId::Gimi,
                                })
                                .collect(),
                        };
                    });

                    win.update(cx, |panel, window, cx| {
                        panel.select_category(SettingsCategory::Xxmi, cx);
                        assert!(panel.focus_rows(cx).contains(&SettingsRow::XxmiDelete));
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::XxmiDelete);

                        // Open Step 1 (ChooseMode)
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert_eq!(
                            panel.state.xxmi_delete_prompt(),
                            Some(dolphin_ui_controllers::launcher_settings::XxmiDeletePrompt::ChooseMode)
                        );
                        assert_eq!(panel.inline_prompt_choice, 0);

                        // Right -> choice 1 (Delete XXMI Only) -> Confirm -> Step 2 Confirm(RuntimeOnly)
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert_eq!(
                            panel.state.xxmi_delete_prompt(),
                            Some(dolphin_ui_controllers::launcher_settings::XxmiDeletePrompt::Confirm(
                                dolphin_domain::XxmiDeleteMode::RuntimeOnly
                            ))
                        );

                        // Back -> returns to Step 1 (ChooseMode)
                        panel.handle_gamepad_command(GamepadCommand::Back, window, cx);
                        assert_eq!(
                            panel.state.xxmi_delete_prompt(),
                            Some(dolphin_ui_controllers::launcher_settings::XxmiDeletePrompt::ChooseMode)
                        );

                        // Right x2 -> choice 2 (Clean Remove) -> Confirm -> Step 2 Confirm(CleanRemove)
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert_eq!(
                            panel.state.xxmi_delete_prompt(),
                            Some(dolphin_ui_controllers::launcher_settings::XxmiDeletePrompt::Confirm(
                                dolphin_domain::XxmiDeleteMode::CleanRemove
                            ))
                        );

                        // Right -> Confirm -> triggers delete_xxmi(CleanRemove)
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert_eq!(panel.state.xxmi_delete_prompt(), None);
                    })
                    .unwrap();

                    // 2. Preserved-only mode (no runtime installed, GIMI has existing user data)
                    session.update(cx, |s, _| {
                        for pkg in &mut s.xxmi.packages {
                            pkg.installed = false;
                            pkg.has_existing_user_data =
                                pkg.id == dolphin_domain::XxmiPackageId::Gimi;
                        }
                        s.xxmi.nrmm.installed = false;
                    });
                    win.update(cx, |panel, window, cx| {
                        assert!(panel.focus_rows(cx).contains(&SettingsRow::XxmiDelete));
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::XxmiDelete);
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        // Only 2 choices (Cancel=0, Clean Remove=1)
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert_eq!(
                            panel.state.xxmi_delete_prompt(),
                            Some(dolphin_ui_controllers::launcher_settings::XxmiDeletePrompt::Confirm(
                                dolphin_domain::XxmiDeleteMode::CleanRemove
                            ))
                        );
                        // Step category clears active prompt
                        panel.step_category(-1, cx);
                        assert!(!panel.has_inline_confirmation());
                    })
                    .unwrap();
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;
                cx.update(|cx| {
                    assert_eq!(
                        mock_check.recorded_delete_xxmi(),
                        vec![dolphin_domain::XxmiDeleteMode::CleanRemove]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn xxmi_download_with_existing_user_data_prompts_keep_or_clean() {
        let mock = Arc::new(MockSettingsBackend::new());
        let mock_check = mock.clone();
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, session) = open_test_panel(cx, mock, Vec::new(), Vec::new());
                    session.update(cx, |s, _| {
                        s.xxmi = dolphin_domain::XxmiOverview {
                            enabled: false,
                            nrmm: dolphin_domain::NrmmState::default(),
                            checking_updates: false,
                            last_checked_at: None,
                            packages: dolphin_domain::XxmiPackageId::ALL
                                .into_iter()
                                .map(|id| dolphin_domain::XxmiPackageState {
                                    id,
                                    game_id: id.game_id().map(str::to_string),
                                    display_name: id.display_name().to_string(),
                                    short_code: id.short_code().to_string(),
                                    repo: id.repo().to_string(),
                                    installed: false,
                                    installed_version: None,
                                    latest_version: None,
                                    update_available: false,
                                    enabled: false,
                                    busy: false,
                                    error: None,
                                    has_existing_user_data: id
                                        == dolphin_domain::XxmiPackageId::Gimi,
                                })
                                .collect(),
                        };
                    });

                    win.update(cx, |panel, window, cx| {
                        panel.select_category(SettingsCategory::Xxmi, cx);
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::XxmiDownloadPackage(
                            dolphin_domain::XxmiPackageId::Gimi,
                        ));

                        // Activate Download -> opens reinstall prompt, does NOT download yet
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert_eq!(
                            panel.state.xxmi_reinstall_prompt(),
                            Some(dolphin_domain::XxmiPackageId::Gimi)
                        );
                        assert_eq!(panel.inline_prompt_choice, 0);

                        // Choice 1 -> Use Existing Data (clean = false)
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert_eq!(panel.state.xxmi_reinstall_prompt(), None);

                        // Re-open -> Choice 2 -> Clean Install (clean = true)
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx,
                        );
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                    })
                    .unwrap();
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;
                cx.update(|cx| {
                    assert_eq!(
                        mock_check.recorded_xxmi_downloads(),
                        vec![
                            (dolphin_domain::XxmiPackageId::Gimi, false),
                            (dolphin_domain::XxmiPackageId::Gimi, true),
                        ]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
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
    fn updates_tab_exposes_repair_launcher_row_when_managed_and_triggers_backend() {
        assert!(!SettingsPanel::app_update_show_repair(&AppUpdateStatus {
            managed_install: false,
            operation: AppUpdateOperationState::Idle,
            ..Default::default()
        }));
        assert!(SettingsPanel::app_update_show_repair(&AppUpdateStatus {
            managed_install: true,
            update_available: false,
            operation: AppUpdateOperationState::Idle,
            ..Default::default()
        }));
        assert!(SettingsPanel::app_update_show_repair(&AppUpdateStatus {
            managed_install: true,
            operation: AppUpdateOperationState::Failed("checksum mismatch".into()),
            ..Default::default()
        }));
        assert!(!SettingsPanel::app_update_show_repair(&AppUpdateStatus {
            managed_install: true,
            operation: AppUpdateOperationState::ReadyToRestart,
            ..Default::default()
        }));
        assert!(!SettingsPanel::app_update_show_repair(&AppUpdateStatus {
            managed_install: true,
            operation: AppUpdateOperationState::Downloading {
                bytes_downloaded: 10,
                total_bytes: 100,
                speed_bps: 10,
            },
            ..Default::default()
        }));

        let backend = Arc::new(MockSettingsBackend::new());
        *backend.repair_app_update_result.lock().unwrap() = Ok(AppUpdateStatus {
            managed_install: true,
            update_available: false,
            operation: AppUpdateOperationState::ReadyToRestart,
            ..Default::default()
        });
        let backend_c = Arc::clone(&backend);

        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) =
                    cx.update(|cx| open_test_panel(cx, backend_c, Vec::new(), Vec::new()));
                cx.update(|cx| {
                    session.update(cx, |sess, _| {
                        sess.app_update = AppUpdateStatus {
                            managed_install: true,
                            update_available: false,
                            operation: AppUpdateOperationState::Idle,
                            ..Default::default()
                        };
                    });
                    win.update(cx, |panel, window, cx| {
                        panel.select_category(SettingsCategory::Updates, cx);
                        assert!(panel.focus_rows(cx).contains(&SettingsRow::RepairLauncher));

                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::RepairLauncher);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                    })
                    .unwrap();
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                cx.update(|cx| {
                    assert_eq!(backend.repair_app_update_count(), 1);
                    assert_eq!(
                        session.read(cx).app_update.operation,
                        AppUpdateOperationState::ReadyToRestart
                    );
                    win.update(cx, |panel, _window, cx| {
                        assert!(!panel.focus_rows(cx).contains(&SettingsRow::RepairLauncher));
                    })
                    .unwrap();
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn prefixes_tab_exposes_open_folder_rows_and_opens_resolved_dirs() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "dolphin-settings-prefix-open-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let game_dir = tmp_dir.join("genshin");
        let legacy_dir = tmp_dir.join("SHARED");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::create_dir_all(&legacy_dir).unwrap();

        let game_path = game_dir.to_string_lossy().to_string();
        let legacy_path = legacy_dir.to_string_lossy().to_string();

        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        let game_pfx = PrefixEntryInfo {
            name: "genshin".into(),
            path: game_path.clone(),
            size_bytes: 2_048_000,
            is_shared: false,
            is_legacy: false,
            used_by_install_ids: vec!["genshin".into()],
            per_game_sizes: std::collections::HashMap::new(),
        };
        let legacy = PrefixEntryInfo {
            name: "SHARED".into(),
            path: legacy_path.clone(),
            size_bytes: 512_000,
            is_shared: true,
            is_legacy: true,
            used_by_install_ids: vec![],
            per_game_sizes: std::collections::HashMap::new(),
        };

        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, _) = cx.update(|cx| {
                    open_test_panel(
                        cx,
                        backend_c,
                        vec![game_pfx, legacy],
                        vec![InstallCard {
                            id: "genshin".into(),
                            game_id: "genshin".into(),
                            display_name: "Genshin Impact".into(),
                            icon_path: None,
                            background_image_path: None,
                            installed_version: "1.0.0".into(),
                            latest_version: "1.0.0".into(),
                            sort_order: 0,
                            is_local_game: false,
                            has_custom_background: false,
                            last_played_at: None,
                        }],
                    )
                });
                cx.update(|cx| {
                    win.update(cx, |panel, window, cx| {
                        panel.select_category(SettingsCategory::Storage, cx);
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::StoragePrefixesCard);
                        panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        assert_eq!(
                            panel.focus_rows(cx),
                            vec![
                                SettingsRow::StorageRefresh,
                                SettingsRow::StorageGamesCard,
                                SettingsRow::StorageGamesChangeDir,
                                SettingsRow::StoragePrefixesCard,
                                SettingsRow::StoragePrefixesChangeDir,
                                SettingsRow::StoragePrefixRow("genshin".into()),
                                SettingsRow::StorageLegacyPrefixRow("SHARED".into()),
                            ]
                        );

                        for row in [
                            SettingsRow::StoragePrefixRow("genshin".into()),
                            SettingsRow::StorageLegacyPrefixRow("SHARED".into()),
                        ] {
                            panel.focused_row = Some(row);
                            // Confirm #1 opens row dropdown (index 0 = Open Prefix Folder)
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Confirm,
                                window,
                                cx
                            ));
                            // Confirm #2 executes Open Prefix Folder
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Confirm,
                                window,
                                cx
                            ));
                        }
                    })
                    .unwrap();
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let opened = backend.recorded_open_external();
                assert_eq!(
                    opened,
                    vec![
                        ExternalTarget::OpenDir(game_path),
                        ExternalTarget::OpenDir(legacy_path),
                    ]
                );

                let _ = std::fs::remove_dir_all(&tmp_dir);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn xxmi_per_game_delete_two_step_prompt_invokes_delete_xxmi_package() {
        let mock = Arc::new(MockSettingsBackend::new());
        let mock_check = mock.clone();
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, session) = open_test_panel(cx, mock, Vec::new(), Vec::new());
                    session.update(cx, |s, _| {
                        s.xxmi = dolphin_domain::XxmiOverview {
                            enabled: true,
                            nrmm: dolphin_domain::NrmmState::default(),
                            checking_updates: false,
                            last_checked_at: None,
                            packages: dolphin_domain::XxmiPackageId::ALL
                                .into_iter()
                                .map(|id| dolphin_domain::XxmiPackageState {
                                    id,
                                    game_id: id.game_id().map(str::to_string),
                                    display_name: id.display_name().to_string(),
                                    short_code: id.short_code().to_string(),
                                    repo: id.repo().to_string(),
                                    installed: id == dolphin_domain::XxmiPackageId::Libs
                                        || id == dolphin_domain::XxmiPackageId::Gimi,
                                    installed_version: (id == dolphin_domain::XxmiPackageId::Libs
                                        || id == dolphin_domain::XxmiPackageId::Gimi)
                                        .then(|| "1.0.0".into()),
                                    latest_version: None,
                                    update_available: false,
                                    enabled: false,
                                    busy: false,
                                    error: None,
                                    has_existing_user_data: id
                                        == dolphin_domain::XxmiPackageId::Gimi
                                        || id == dolphin_domain::XxmiPackageId::Srmi,
                                })
                                .collect(),
                        };
                    });

                    win.update(cx, |panel, window, cx| {
                        panel.select_category(SettingsCategory::Xxmi, cx);
                        let rows = panel.focus_rows(cx);
                        assert!(rows.contains(&SettingsRow::XxmiDeletePackage(
                            dolphin_domain::XxmiPackageId::Gimi
                        )));
                        assert!(rows.contains(&SettingsRow::XxmiDeletePackage(
                            dolphin_domain::XxmiPackageId::Srmi
                        )));
                        assert!(!rows.contains(&SettingsRow::XxmiDeletePackage(
                            dolphin_domain::XxmiPackageId::Zzmi
                        )));

                        // 1. Installed package (GIMI) -> ChooseMode -> Confirm(RuntimeOnly) -> Back -> CleanRemove -> execute
                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::XxmiDeletePackage(
                            dolphin_domain::XxmiPackageId::Gimi,
                        ));
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert_eq!(
                            panel.state.xxmi_package_delete_prompt(),
                            Some((
                                dolphin_domain::XxmiPackageId::Gimi,
                                dolphin_ui_controllers::launcher_settings::XxmiDeletePrompt::ChooseMode
                            ))
                        );
                        assert_eq!(panel.inline_prompt_choice, 0);

                        // Right -> Delete GIMI Only (choice 1) -> Confirm
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert_eq!(
                            panel.state.xxmi_package_delete_prompt(),
                            Some((
                                dolphin_domain::XxmiPackageId::Gimi,
                                dolphin_ui_controllers::launcher_settings::XxmiDeletePrompt::Confirm(
                                    dolphin_domain::XxmiDeleteMode::RuntimeOnly
                                )
                            ))
                        );
                        assert_eq!(panel.inline_prompt_choice, 0);

                        // Back -> returns to ChooseMode
                        assert!(panel.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert_eq!(
                            panel.state.xxmi_package_delete_prompt(),
                            Some((
                                dolphin_domain::XxmiPackageId::Gimi,
                                dolphin_ui_controllers::launcher_settings::XxmiDeletePrompt::ChooseMode
                            ))
                        );

                        // Right x2 -> Clean Remove GIMI -> Confirm -> Right -> Confirm
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert_eq!(panel.state.xxmi_package_delete_prompt(), None);

                        // 2. Uninstalled package with old data (SRMI) -> direct Confirm(CleanRemove)
                        panel.focused_row = Some(SettingsRow::XxmiDeletePackage(
                            dolphin_domain::XxmiPackageId::Srmi,
                        ));
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert_eq!(
                            panel.state.xxmi_package_delete_prompt(),
                            Some((
                                dolphin_domain::XxmiPackageId::Srmi,
                                dolphin_ui_controllers::launcher_settings::XxmiDeletePrompt::Confirm(
                                    dolphin_domain::XxmiDeleteMode::CleanRemove
                                )
                            ))
                        );
                        assert_eq!(panel.inline_prompt_choice, 0);

                        // Back closes prompt directly (not ChooseMode) because SRMI is not installed
                        assert!(panel.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert_eq!(panel.state.xxmi_package_delete_prompt(), None);

                        // Re-open -> Right -> Confirm executes CleanRemove for SRMI
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert_eq!(panel.state.xxmi_package_delete_prompt(), None);
                    })
                    .unwrap();
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;
                cx.update(|cx| {
                    assert_eq!(
                        mock_check.recorded_delete_xxmi_packages(),
                        vec![
                            (
                                dolphin_domain::XxmiPackageId::Gimi,
                                dolphin_domain::XxmiDeleteMode::CleanRemove
                            ),
                            (
                                dolphin_domain::XxmiPackageId::Srmi,
                                dolphin_domain::XxmiDeleteMode::CleanRemove
                            ),
                        ]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn about_tab_includes_dolphin_hud_link_and_system_info() {
        let report_with_hud = format_system_info_for_bug_report(
            "0.14.0",
            "abc1234",
            Some("10.0-1"),
            Some("0.9.2"),
        );
        assert!(report_with_hud.contains("Dolphin Launcher: v0.14.0 (abc1234)"));
        assert!(report_with_hud.contains("Dolphin Proton: 10.0-1"));
        assert!(report_with_hud.contains("Dolphin HUD: 0.9.2"));

        let report_without_hud =
            format_system_info_for_bug_report("0.14.0", "", None, None);
        assert!(report_without_hud.contains("Dolphin HUD: Not installed"));

        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    let (win, _) = open_test_panel(cx, backend_c, Vec::new(), Vec::new());
                    win.update(cx, |panel, window, cx| {
                        panel.select_category(SettingsCategory::About, cx);
                        let rows = panel.focus_rows(cx);
                        let proton_idx = rows
                            .iter()
                            .position(|r| *r == SettingsRow::AboutDolphinProton)
                            .expect("AboutDolphinProton present");
                        let hud_idx = rows
                            .iter()
                            .position(|r| *r == SettingsRow::AboutDolphinHud)
                            .expect("AboutDolphinHud present");
                        assert_eq!(hud_idx, proton_idx + 1);

                        panel.active_zone = SettingsFocusZone::Content;
                        panel.focused_row = Some(SettingsRow::AboutDolphinHud);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                    })
                    .unwrap();
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;
                cx.update(|cx| {
                    assert_eq!(
                        backend.recorded_open_external(),
                        vec![ExternalTarget::Url(ABOUT_HUD_REPO_URL.to_string())]
                    );
                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn language_dropdown_captures_back_and_blocks_rail_escape_when_open() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    let dd_entity = win
                        .update(cx, |panel, window, cx| {
                            let lang_idx = panel
                                .focus_rows(cx)
                                .iter()
                                .position(|r| matches!(r, SettingsRow::Language))
                                .expect("Language row present");

                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        for _ in 0..lang_idx {
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx
                            ));
                        }
                        assert_eq!(
                            panel.focused_row.as_ref(),
                            Some(&SettingsRow::Language)
                        );

                        // Confirm opens Language dropdown and captures Back
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.language_dropdown().read(cx).is_open());
                        assert!(panel.is_capturing_back(cx));

                        // Left/Right are absorbed while dropdown is open (never escape to Rail)
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Left),
                            window,
                            cx
                        ));
                        assert!(panel.language_dropdown().read(cx).is_open());
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        assert!(panel.language_dropdown().read(cx).is_open());
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);

                        // Down highlights Bahasa Indonesia (index 1); Confirm applies & closes
                        assert!(panel.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));
                        assert_eq!(panel.language_dropdown().read(cx).highlighted_index, 1);
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(!panel.language_dropdown().read(cx).is_open());
                        assert_eq!(session.read(cx).global_settings.locale, "id_ID");
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);

                        // Re-open, then dismiss_back_capture closes dropdown without jumping to Rail
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.language_dropdown().read(cx).is_open());
                        assert!(panel.dismiss_back_capture(cx));
                        assert!(!panel.language_dropdown().read(cx).is_open());
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);

                        // Re-open, then switching category closes dropdown cleanly
                        assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(panel.language_dropdown().read(cx).is_open());
                        panel.select_category(SettingsCategory::Downloads, cx);
                        assert!(!panel.language_dropdown().read(cx).is_open());
                        panel.select_category(SettingsCategory::General, cx);
                        panel.language_dropdown().clone()
                    })
                    .expect("panel update succeeds");

                    // Direct SelectDropdown on_select (mouse click / Enter) outside panel
                    // update must update locale without re-entrant SelectDropdown panic.
                    cx.update_window(win.into(), |_, window, cx| {
                        dd_entity.update(cx, |dd, cx| {
                            dd.open_menu(cx);
                            dd.highlighted_index = 0; // English
                            assert_eq!(
                                dd.confirm_highlighted(window, cx),
                                Some(AppLocale::EnUs)
                            );
                        });
                    })
                    .expect("window update succeeds");
                    assert!(!dd_entity.read(cx).is_open());
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
                cx.update(|cx| {
                    assert_eq!(session.read(cx).global_settings.locale, "en_US");
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches
                        .iter()
                        .any(|p| p.locale.as_deref() == Some("id_ID")),
                    "expected locale: Some(\"id_ID\") patch, got {patches:?}"
                );
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn ui_scale_and_font_size_rows_step_horizontally_and_emit_patches() {
        let backend = Arc::new(MockSettingsBackend::new());
        let backend_c = Arc::clone(&backend);
        gpui_platform::headless().run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                let (win, session) = cx.update(|cx| {
                    open_test_panel(cx, backend_c, Vec::new(), Vec::new())
                });
                cx.update(|cx| {
                    let (ui_slider, font_slider) = win
                        .update(cx, |panel, window, cx| {
                            let scale_idx = panel
                                .focus_rows(cx)
                                .iter()
                                .position(|r| matches!(r, SettingsRow::UiScale))
                                .expect("UiScale row present");

                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Right),
                                window,
                                cx
                            ));
                            for _ in 0..scale_idx {
                                assert!(panel.handle_gamepad_command(
                                    GamepadCommand::Navigate(Direction::Down),
                                    window,
                                    cx
                                ));
                            }
                            assert_eq!(panel.focused_row.as_ref(), Some(&SettingsRow::UiScale));
                            assert_eq!(session.read(cx).global_settings.ui_scale, UiScale::DEFAULT);

                            // Step Right: 100% -> 105%
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Right),
                                window,
                                cx
                            ));
                            assert_eq!(
                                session.read(cx).global_settings.ui_scale,
                                UiScale::from_percent(105)
                            );
                            assert_eq!(panel.ui_scale_slider.read(cx).value(), 105);

                            // Step Left twice: 105% -> 100% -> 95%
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Left),
                                window,
                                cx
                            ));
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Left),
                                window,
                                cx
                            ));
                            assert_eq!(
                                session.read(cx).global_settings.ui_scale,
                                UiScale::from_percent(95)
                            );

                            // Confirm resets UI Scale to 100%
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Confirm,
                                window,
                                cx
                            ));
                            assert_eq!(session.read(cx).global_settings.ui_scale, UiScale::DEFAULT);

                            // Move down to FontSize and step Right: 100% -> 105%, then Left -> 100%
                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx
                            ));
                            assert_eq!(panel.focused_row.as_ref(), Some(&SettingsRow::FontSize));
                            assert_eq!(
                                session.read(cx).global_settings.font_size,
                                FontSize::DEFAULT
                            );

                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Right),
                                window,
                                cx
                            ));
                            assert_eq!(
                                session.read(cx).global_settings.font_size,
                                FontSize::from_percent(105)
                            );

                            assert!(panel.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Left),
                                window,
                                cx
                            ));
                            assert_eq!(
                                session.read(cx).global_settings.font_size,
                                FontSize::DEFAULT
                            );
                            (panel.ui_scale_slider.clone(), panel.font_size_slider.clone())
                        })
                        .expect("panel update succeeds");

                    // Direct slider mouse step_by must update session without re-entrant panic
                    ui_slider.update(cx, |s, cx| s.step_by(4, cx)); // 100% -> 120%
                    assert_eq!(
                        session.read(cx).global_settings.ui_scale,
                        UiScale::from_percent(120)
                    );
                    font_slider.update(cx, |s, cx| s.step_by(-2, cx)); // 100% -> 90%
                    assert_eq!(
                        session.read(cx).global_settings.font_size,
                        FontSize::from_percent(90)
                    );
                });

                cx.background_executor()
                    .timer(std::time::Duration::from_millis(20))
                    .await;

                let patches = backend.recorded_patches();
                assert!(
                    patches
                        .iter()
                        .any(|p| p.ui_scale == Some(UiScale::from_percent(105))),
                    "expected ui_scale: 105% patch, got {patches:?}"
                );
                assert!(
                    patches
                        .iter()
                        .any(|p| p.ui_scale == Some(UiScale::from_percent(95))),
                    "expected ui_scale: 95% patch, got {patches:?}"
                );
                assert!(
                    patches
                        .iter()
                        .any(|p| p.ui_scale == Some(UiScale::from_percent(120))),
                    "expected ui_scale: 120% patch, got {patches:?}"
                );
                assert!(
                    patches
                        .iter()
                        .any(|p| p.font_size == Some(FontSize::from_percent(105))),
                    "expected font_size: 105% patch, got {patches:?}"
                );
                assert!(
                    patches
                        .iter()
                        .any(|p| p.font_size == Some(FontSize::from_percent(90))),
                    "expected font_size: 90% patch, got {patches:?}"
                );
                cx.update(|cx| cx.quit());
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
fn storage_dropdown_captures_back_steps_items_and_executes_confirm() {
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

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (win, _) = cx.update(|cx| open_test_panel(cx, backend, Vec::new(), vec![card]));
            cx.update(|cx| {
                win.update(cx, |panel, window, cx| {
                    panel.select_category(SettingsCategory::Storage, cx);
                    panel.active_zone = SettingsFocusZone::Content;
                    panel.focused_row = Some(SettingsRow::StorageGameRow("genshin".into()));

                    // Open dropdown
                    assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                    assert!(panel.is_capturing_back(cx));
                    assert_eq!(panel.storage_menu_index, 0);

                    // Down moves to next item (Uninstall Game since no callback wired in test panel)
                    assert!(panel.handle_gamepad_command(
                        GamepadCommand::Navigate(Direction::Down),
                        window,
                        cx
                    ));
                    assert_eq!(panel.storage_menu_index, 1);

                    // Up moves back to Open Game Folder
                    assert!(panel.handle_gamepad_command(
                        GamepadCommand::Navigate(Direction::Up),
                        window,
                        cx
                    ));
                    assert_eq!(panel.storage_menu_index, 0);

                    // Back closes only dropdown and keeps focus in Content
                    assert_eq!(
                        panel.handle_gamepad_command_with_outcome(GamepadCommand::Back, window, cx),
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back)
                    );
                    assert!(panel.storage_open_row_menu.is_none());
                    assert_eq!(panel.active_zone(), SettingsFocusZone::Content);

                    // Classic-mode ESC calls dismiss_back_capture -> must close dropdown without jumping to Rail
                    assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                    assert!(panel.storage_open_row_menu.is_some());
                    assert!(panel.dismiss_back_capture(cx));
                    assert!(panel.storage_open_row_menu.is_none());
                    assert_eq!(panel.active_zone(), SettingsFocusZone::Content);

                    // Reopen, move to Uninstall, confirm -> opens inline uninstall confirmation
                    assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                    assert!(panel.handle_gamepad_command(
                        GamepadCommand::Navigate(Direction::Down),
                        window,
                        cx
                    ));
                    assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                })
                .unwrap();
            });
            cx.background_executor()
                .timer(std::time::Duration::from_millis(10))
                .await;
            cx.update(|cx| {
                win.update(cx, |panel, window, cx| {
                    assert!(panel.has_inline_confirmation());
                    assert!(panel.is_capturing_back(cx));

                    // Up/Down trapped in inline prompt -> ConsumedSilent (Option 4B)
                    assert_eq!(
                        panel.handle_gamepad_command_with_outcome(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ),
                        crate::PanelNavOutcome::ConsumedSilent
                    );
                    assert!(panel.has_inline_confirmation());
                    assert_eq!(
                        panel.handle_gamepad_command_with_outcome(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ),
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                    );
                    assert_eq!(panel.inline_prompt_choice, 1);
                    assert!(panel.handle_gamepad_command(
                        GamepadCommand::Navigate(Direction::Left),
                        window,
                        cx
                    ));
                    assert_eq!(panel.inline_prompt_choice, 0);
                    assert!(panel.handle_gamepad_command(GamepadCommand::Back, window, cx));
                    assert!(!panel.has_inline_confirmation());
                    assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                })
                .unwrap();
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn storage_vertical_nav_skips_sibling_hero_card_straight_to_list() {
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

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (win, _) = cx.update(|cx| open_test_panel(cx, backend, Vec::new(), vec![card]));
            cx.update(|cx| {
                win.update(cx, |panel, window, cx| {
                    panel.select_category(SettingsCategory::Storage, cx);
                    panel.active_zone = SettingsFocusZone::Content;
                    panel.focused_row = Some(SettingsRow::StorageRefresh);

                    // Down: Refresh -> GamesCard -> GamesChangeDir -> first game row (skips Prefixes card!)
                    panel.handle_gamepad_command(GamepadCommand::Navigate(Direction::Down), window, cx);
                    assert_eq!(panel.focused_row_for_test(), Some(&SettingsRow::StorageGamesCard));
                    panel.handle_gamepad_command(GamepadCommand::Navigate(Direction::Down), window, cx);
                    assert_eq!(
                        panel.focused_row_for_test(),
                        Some(&SettingsRow::StorageGamesChangeDir)
                    );
                    panel.handle_gamepad_command(GamepadCommand::Navigate(Direction::Down), window, cx);
                    assert_eq!(
                        panel.focused_row_for_test(),
                        Some(&SettingsRow::StorageGameRow("genshin".into()))
                    );

                    // Up from first game row returns to GamesChangeDir -> GamesCard -> Refresh
                    panel.handle_gamepad_command(GamepadCommand::Navigate(Direction::Up), window, cx);
                    assert_eq!(
                        panel.focused_row_for_test(),
                        Some(&SettingsRow::StorageGamesChangeDir)
                    );
                    panel.handle_gamepad_command(GamepadCommand::Navigate(Direction::Up), window, cx);
                    assert_eq!(panel.focused_row_for_test(), Some(&SettingsRow::StorageGamesCard));
                    panel.handle_gamepad_command(GamepadCommand::Navigate(Direction::Up), window, cx);
                    assert_eq!(panel.focused_row_for_test(), Some(&SettingsRow::StorageRefresh));
                    // Clamped at top of Storage content -> ConsumedSilent
                    assert_eq!(
                        panel.handle_gamepad_command_with_outcome(
                            GamepadCommand::Navigate(Direction::Up),
                            window,
                            cx
                        ),
                        crate::PanelNavOutcome::ConsumedSilent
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
fn local_game_dropdown_back_and_storage_card_switch_emit_expected_outcomes() {
    let backend = Arc::new(MockSettingsBackend::new());

    gpui_platform::headless().run(move |cx: &mut App| {
        cx.spawn(async move |cx| {
            let (win, _) = cx.update(|cx| open_test_panel(cx, backend, Vec::new(), Vec::new()));
            cx.update(|cx| {
                win.update(cx, |panel, window, cx| {
                    panel.select_category(SettingsCategory::LocalGame, cx);
                    panel.local_game_default_proton_dropdown.update(cx, |dd, cx| {
                        dd.open_menu(cx);
                    });
                    assert_eq!(
                        panel.handle_gamepad_command_with_outcome(
                            GamepadCommand::Back,
                            window,
                            cx
                        ),
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back)
                    );

                    // Open language dropdown and hit Up at index 0 -> ConsumedSilent
                    panel.select_category(SettingsCategory::General, cx);
                    panel.language_dropdown.update(cx, |dd, cx| {
                        dd.open_menu(cx);
                    });
                    assert_eq!(
                        panel.handle_gamepad_command_with_outcome(
                            GamepadCommand::Navigate(Direction::Up),
                            window,
                            cx
                        ),
                        crate::PanelNavOutcome::ConsumedSilent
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
                win.update(cx, |panel, window, cx| {
                    let panel_for_cb = cx.entity();
                    panel.set_on_open_game_settings(Rc::new(move |install_id, cx| {
                        // Mimics GamepadShell::open_settings_for_install -> reset_drawer_immediate.
                        panel_for_cb.update(cx, |p, cx| p.reset_state(cx));
                        *opened_cb.borrow_mut() = Some(install_id);
                    }));
                    panel.select_category(SettingsCategory::Storage, cx);
                    panel.storage_open_row_menu = Some("game_genshin".to_string());
                    panel.storage_menu_index = 1; // Game Settings
                    assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                })
                .unwrap();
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
                win.update(cx, |panel, window, cx| {
                    let panel_for_cb = cx.entity();
                    panel.set_on_open_game_settings(Rc::new(move |_, cx| {
                        panel_for_cb.update(cx, |p, cx| p.reset_state(cx));
                        ran_cb.set(true);
                    }));
                    panel.select_category(SettingsCategory::Storage, cx);
                    panel.storage_open_row_menu = Some("game_hsr".to_string());
                    panel.storage_menu_index = 1;
                    assert!(panel.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                })
                .unwrap();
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

                // Even when backend reports Checking, Proton/HUD/Updates rows stay visible.
                session.update(cx, |s, _| {
                    s.app_update.operation = AppUpdateOperationState::Checking;
                    s.native_proton.operation = ProtonOperationState::Checking;
                    s.dolphin_hud.operation = DolphinHudOperationState::Checking;
                });
                win.update(cx, |panel, _, cx| {
                    panel.select_category(SettingsCategory::Updates, cx);
                    assert!(panel.focus_rows(cx).contains(&SettingsRow::CheckForUpdates));
                    panel.select_category(SettingsCategory::Proton, cx);
                    assert!(panel.focus_rows(cx).contains(&SettingsRow::ProtonCheckUpdate));
                    panel.select_category(SettingsCategory::DolphinHud, cx);
                    assert!(panel.focus_rows(cx).contains(&SettingsRow::HudCheckUpdate));
                })
                .unwrap();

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
