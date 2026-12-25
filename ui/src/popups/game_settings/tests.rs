use super::*;
use dolphin_components::focus::{
    FocusCommand, FocusDirection, FocusEngine, FocusGroupId, FocusInputMode, FocusNodeId,
    FocusScopeId, ScopeLayer, init_focus_engine,
};
use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
use std::sync::{Arc, Mutex};

#[test]
fn gamepad_tab_switching_cycles_all_seven_tabs() {
    let mut ctrl = GameSettingsController::default();
    assert_eq!(ctrl.active_tab, GameSettingTab::Launch);

    assert_eq!(ctrl.step_tab(false), GameSettingTab::Compat);
    assert_eq!(ctrl.step_tab(false), GameSettingTab::Shader);
    assert_eq!(ctrl.step_tab(false), GameSettingTab::Manage);
    assert_eq!(ctrl.step_tab(false), GameSettingTab::Appearance);
    assert_eq!(ctrl.step_tab(false), GameSettingTab::Uninstall);
    assert_eq!(ctrl.step_tab(false), GameSettingTab::Overview);
    assert_eq!(ctrl.step_tab(false), GameSettingTab::Launch);
    assert_eq!(ctrl.step_tab(true), GameSettingTab::Overview);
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
    ) -> dolphin_backend_api::BackendFuture<Result<ShaderCacheInfo, dolphin_domain::BackendError>>
    {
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
    ) -> dolphin_backend_api::BackendFuture<Result<ShaderCacheInfo, dolphin_domain::BackendError>>
    {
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

fn registered_ids(cx: &App, scope_id: &'static str) -> Vec<String> {
    cx.global::<FocusEngine>()
        .scope_nodes(&FocusScopeId::from(scope_id))
        .iter()
        .map(|n| n.id.as_str().to_string())
        .collect()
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
            let (win, nav, session, mock) = cx.update(|cx| {
                init_focus_engine(cx);
                open_test_modal(cx)
            });
            let any_win: gpui::AnyWindowHandle = win.into();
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
                })
                .expect("modal update");
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
                let ids = registered_ids(cx, GAME_SETTINGS_MODAL_SCOPE);
                assert!(ids.iter().any(|id| id == "gs_appearance_provider_steam_btn"));
                assert!(ids.iter().any(|id| id == "gs_appearance_provider_sgdb_btn"));
                assert!(ids.iter().any(|id| id == "gs_appearance_add_sgdb_key_btn"));
            });
            cx.update(|cx| {
                win.update(cx, |modal, _window, cx| {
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

                    // Compatibility tab deep-links to Settings -> Dolphin HUD
                    modal.sync_for_install("inst-1", GameSettingTab::Compat, cx);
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
                })
                .expect("modal update succeeds");
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn graphics_api_dropdown_conditional_focus_patch_and_back_capture() {
    gpui_platform::headless().run(|cx| {
        cx.spawn(async move |cx| {
            let (win, _nav, _session, _mock) = cx.update(|cx| {
                init_focus_engine(cx);
                open_test_modal(cx)
            });
            let any_win: gpui::AnyWindowHandle = win.into();
            cx.update(|cx| {
                win.update(cx, |modal, _window, cx| {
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
                    modal.sync_for_install("hsr-inst", GameSettingTab::Launch, cx);
                })
                .expect("seed hsr");
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
                let ids = registered_ids(cx, GAME_SETTINGS_MODAL_SCOPE);
                assert!(!ids.iter().any(|id| id == "gs_graphics_api_dd"));

                win.update(cx, |modal, _, cx| {
                    modal.sync_for_install("wuwa-inst", GameSettingTab::Launch, cx);
                })
                .expect("switch wuwa");
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
                let ids = registered_ids(cx, GAME_SETTINGS_MODAL_SCOPE);
                assert!(ids.iter().any(|id| id == "gs_graphics_api_dd"));

                win.update(cx, |modal, _, cx| {
                    modal.graphics_api_dropdown().update(cx, |dd, cx| {
                        dd.open_menu(cx);
                    });
                    assert!(modal.is_capturing_back(cx));
                    assert!(modal.dismiss_back_capture(cx));
                    assert!(!modal.graphics_api_dropdown().read(cx).is_open());

                    modal.select_graphics_api(dolphin_domain::GraphicsApi::Dx11, cx);
                    assert_eq!(modal.active_graphics_api, dolphin_domain::GraphicsApi::Dx11);
                    assert_eq!(modal.graphics_api_dropdown().read(cx).selected_index, Some(1));
                })
                .expect("dropdown checks");
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn manage_shader_open_folder_button_tone_is_secondary() {
    assert_eq!(
        super::tabs::shader_tab::shader_open_folder_button_tone(),
        dolphin_components::button::ButtonTone::Secondary
    );
}

#[test]
fn game_settings_tabs_and_body_share_identical_focus_and_sfx_in_desktop_and_embedded() {
    let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
    let sfx_log = Arc::clone(&sfx_events);

    gpui_platform::headless().run(move |cx| {
        let sfx_log = Arc::clone(&sfx_log);
        let sfx_events = Arc::clone(&sfx_events);
        cx.spawn(async move |cx| {
            let (window, nav, _session, _mock) = cx.update(|cx| {
                init_focus_engine(cx);
                let sink_log = Arc::clone(&sfx_log);
                cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                    sink_log.lock().unwrap().push(ev);
                })));
                let res = open_test_modal(cx);
                res.1.update(cx, |n, _| {
                    n.open_popup(dolphin_app_state::ActivePopup::GameSettings {
                        install_id: "inst-1".into(),
                        initial_tab: GameSettingTab::Launch,
                    });
                });
                res
            });
            let any_win: gpui::AnyWindowHandle = window.into();

            // Desktop modal scope + tabs + body
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
                let engine = cx.global::<FocusEngine>();
                let scope = FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE);
                assert_eq!(
                    engine.top_scope_id(),
                    Some(&scope),
                    "desktop GameSettingsModal must mount game_settings_modal scope"
                );
                assert_eq!(engine.top_scope_layer(), Some(ScopeLayer::Modal));
            });

            // Switching tab via Right arrow emits Move SFX
            cx.update(|cx| {
                sfx_events.lock().unwrap().clear();
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Right),
                        FocusInputMode::Keyboard,
                        win,
                        cx,
                    );
                });
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
                assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Move]);
            });

            // CycleTab (RB) emits Move SFX
            cx.update(|cx| {
                sfx_events.lock().unwrap().clear();
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::CycleTab(1),
                        FocusInputMode::Gamepad,
                        win,
                        cx,
                    );
                });
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
                assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Move]);
            });

            // Enter on active tab jumps to game_settings.body with Focus SFX
            cx.update(|cx| {
                sfx_events.lock().unwrap().clear();
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Activate,
                        FocusInputMode::Gamepad,
                        win,
                        cx,
                    );
                });
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
                let active = cx
                    .global::<FocusEngine>()
                    .active_node(&FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE))
                    .map(|n| n.as_str().to_string());
                assert_ne!(active.as_deref(), Some("gs_tab_shader"));
                assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Focus]);
            });

            // Manage tab: Change <-> Open Folder navigates Left/Right
            cx.update(|cx| {
                window
                    .update(cx, |modal, _, cx| {
                        modal.sync_for_install("inst-1", GameSettingTab::Manage, cx);
                    })
                    .unwrap();
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                    let _ = cx
                        .global_mut::<FocusEngine>()
                        .sync_pointer_focus(&FocusNodeId::from("gs_change_install_dir_btn"));
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Right),
                        FocusInputMode::Gamepad,
                        win,
                        cx,
                    );
                });
                let active = cx
                    .global::<FocusEngine>()
                    .active_node(&FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE))
                    .map(|n| n.as_str().to_string());
                assert_eq!(active.as_deref(), Some("gs_open_install_dir_btn"));
            });

            // Shader dropdown Esc closes dropdown ONLY without dismissing modal
            cx.update(|cx| {
                window
                    .update(cx, |modal, _, cx| {
                        modal.sync_for_install("inst-1", GameSettingTab::Shader, cx);
                    })
                    .unwrap();
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                    let _ = cx
                        .global_mut::<FocusEngine>()
                        .sync_pointer_focus(&FocusNodeId::from("gs_shader_size_dd"));
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Activate,
                        FocusInputMode::Keyboard,
                        win,
                        cx,
                    );
                });
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Back,
                        FocusInputMode::Keyboard,
                        win,
                        cx,
                    );
                });
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
                let modal = window.entity(cx).unwrap();
                assert!(!modal.read(cx).shader_cache_size_dropdown().read(cx).is_open());
                assert!(
                    !matches!(nav.read(cx).popup, dolphin_app_state::ActivePopup::None),
                    "Esc inside Shader dropdown must not close modal"
                );
                let _ = FocusGroupId::from("game_settings.body");
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn game_settings_uninstall_inline_confirm_traps_back_before_closing_modal() {
    gpui_platform::headless().run(|cx| {
        cx.spawn(async move |cx| {
            let (window, _nav, _session, _mock) = cx.update(|cx| {
                init_focus_engine(cx);
                open_test_modal(cx)
            });
            let any_win: gpui::AnyWindowHandle = window.into();

            cx.update(|cx| {
                window
                    .update(cx, |modal, _, cx| {
                        modal.sync_for_install("inst-1", GameSettingTab::Shader, cx);
                        modal.request_clear_shader_cache(cx);
                    })
                    .unwrap();
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
                let engine = cx.global::<FocusEngine>();
                assert_eq!(
                    engine.top_scope_id(),
                    Some(&FocusScopeId::from("gs_confirm_overlay"))
                );
                assert_eq!(engine.top_scope_layer(), Some(ScopeLayer::Dialog));
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Back,
                        FocusInputMode::Gamepad,
                        win,
                        cx,
                    );
                });
            });
            cx.update(|cx| {
                let _ = cx.update_window(any_win, |_, win, cx| {
                    let _ = win.draw(cx);
                });
            });
            cx.update(|cx| {
                let modal = window.entity(cx).unwrap();
                assert!(!modal.read(cx).has_confirmation_overlay());
                assert_eq!(
                    cx.global::<FocusEngine>().top_scope_id(),
                    Some(&FocusScopeId::from(GAME_SETTINGS_MODAL_SCOPE))
                );
                cx.quit();
            });
        })
        .detach();
    });
}
