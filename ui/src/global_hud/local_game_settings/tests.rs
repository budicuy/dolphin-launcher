    use super::*;

    fn installed(folder_name: &str, version: Option<&str>) -> dolphin_domain::InstalledProtonInfo {
        dolphin_domain::InstalledProtonInfo {
            folder_name: folder_name.to_string(),
            variant: Some(ProtonVariant::Ge),
            version: version.map(str::to_string),
            path: format!("/tmp/{folder_name}"),
            size_bytes: 0,
        }
    }

    #[test]
    fn find_matching_installed_proton_requires_exact_case_insensitive_match() {
        let status = dolphin_domain::LocalRuntimeStatus {
            installed_protons: vec![
                installed("GE-Proton10-10", None),
                installed("GE-Proton9-25", Some("GE-Proton9-25")),
                installed("  CachyOS-Custom  ", Some("  v10.0  ")),
            ],
            ..Default::default()
        };

        assert!(
            find_matching_installed_proton(&status, "GE-Proton10-1", "GE-Proton10-1").is_none(),
            "GE-Proton10-1 must not match installed GE-Proton10-10"
        );
        assert!(
            find_matching_installed_proton(&status, "GE-Proton9-2", "GE-Proton9-2").is_none(),
            "GE-Proton9-2 must not match installed GE-Proton9-25"
        );
        assert!(
            find_matching_installed_proton(&status, "", "").is_none(),
            "empty tag/display must not match"
        );

        assert_eq!(
            find_matching_installed_proton(&status, "GE-Proton10-10", "GE-Proton10-10")
                .map(|p| p.folder_name.as_str()),
            Some("GE-Proton10-10")
        );
        assert_eq!(
            find_matching_installed_proton(&status, "ge-proton9-25", "other")
                .map(|p| p.folder_name.as_str()),
            Some("GE-Proton9-25")
        );
        assert_eq!(
            find_matching_installed_proton(&status, "other", "ge-proton10-10")
                .map(|p| p.folder_name.as_str()),
            Some("GE-Proton10-10")
        );
        assert_eq!(
            find_matching_installed_proton(&status, " V10.0 ", "")
                .map(|p| p.folder_name.as_str()),
            Some("  CachyOS-Custom  ")
        );
    }

    #[test]
    fn addons_and_steamrt_tabs_focus_controls_instead_of_whole_cards() {
        let addons_src = include_str!("addons.rs");
        let steamrt_src = include_str!("steamrt.rs");
        assert!(
            !addons_src.contains(".row_container("),
            "Add-ons tab must focus buttons/toggles directly, not whole cards"
        );
        assert!(
            !steamrt_src.contains(".row_container("),
            "SteamRT tab must focus buttons directly, not whole cards"
        );
        assert!(!addons_src.contains("focus_control_wrap("));
        assert!(!steamrt_src.contains("focus_control_wrap("));
        assert!(addons_src.contains(".focus_id("));
        assert!(steamrt_src.contains(".focus_id("));
    }

    #[test]
    fn local_game_addons_and_steamrt_focus_controls_directly_with_2d_nav() {
        use std::sync::{Arc, Mutex};

        use dolphin_backend_api::LauncherBackend;
        use dolphin_components::focus::{
            FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
            init_focus_engine,
        };
        use dolphin_components::{ComponentSfxEvent, init_design_system, register_component_sfx};
        use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};

        use crate::entities::{LibraryEntity, SessionEntity};

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                    let (window, events) = cx.update(|cx| {
                        init_design_system(cx);
                        init_focus_engine(cx);
                        let sink = Arc::clone(&events);
                        register_component_sfx(
                            cx,
                            Arc::new(move |ev| sink.lock().unwrap().push(ev)),
                        );
                        let backend: Arc<dyn LauncherBackend> =
                            crate::global_hud::settings_panel::test_mock_backend();
                        let library = cx.new(|_| LibraryEntity::default());
                        let session = cx.new(|_| {
                            let mut s = SessionEntity::default();
                            s.0.local_runtime.status.has_python3 = true;
                            s.0.local_runtime.status.umu_installed = true;
                            s.0.local_runtime.status.anticheat_installed = true;
                            s.0.local_runtime.status.steamrt4_installed = true;
                            s
                        });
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
                                        let mut p =
                                            SettingsPanel::new(backend, library, session, cx);
                                        p.select_category_for_test(SettingsCategory::LocalGame, cx);
                                        p.set_local_game_tab(LocalGameTab::Addons, cx);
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
                                let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                    &FocusNodeId::from("gp_set_local_game_anticheat_btn"),
                                );
                                let _ = FocusEngine::dispatch_command(
                                    FocusCommand::Navigate(FocusDirection::Right),
                                    FocusInputMode::Keyboard,
                                    window,
                                    cx,
                                );
                                assert_eq!(
                                    cx.global::<FocusEngine>()
                                        .active_node(&FocusScopeId::from("settings_panel")),
                                    Some(&FocusNodeId::from("gp_set_local_game_anticheat_rm_btn"))
                                );
                                let _ = FocusEngine::dispatch_command(
                                    FocusCommand::Navigate(FocusDirection::Right),
                                    FocusInputMode::Keyboard,
                                    window,
                                    cx,
                                );
                                assert_eq!(
                                    cx.global::<FocusEngine>()
                                        .active_node(&FocusScopeId::from("settings_panel")),
                                    Some(&FocusNodeId::from(
                                        "gp_set_local_game_anticheat_toggle"
                                    ))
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
                                    Some(&FocusNodeId::from("gp_set_local_game_voices_btn"))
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
                                    Some(&FocusNodeId::from(
                                        "gp_set_local_game_steamrt4_rm_btn"
                                    ))
                                );
                                let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                                    &FocusNodeId::from("gp_set_local_game_tab_addons"),
                                );
                                let _ = FocusEngine::dispatch_command(
                                    FocusCommand::Navigate(FocusDirection::Left),
                                    FocusInputMode::Keyboard,
                                    window,
                                    cx,
                                );
                                assert_eq!(
                                    cx.global::<FocusEngine>()
                                        .active_node(&FocusScopeId::from("settings_panel")),
                                    Some(&FocusNodeId::from("gp_set_local_game_tab_proton"))
                                );
                            })
                            .expect("nav addons");
                        assert_eq!(
                            std::mem::take(&mut *events.lock().unwrap()),
                            vec![
                                ComponentSfxEvent::Focus,
                                ComponentSfxEvent::Focus,
                                ComponentSfxEvent::Focus,
                                ComponentSfxEvent::Focus,
                                ComponentSfxEvent::Move,
                            ]
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }
