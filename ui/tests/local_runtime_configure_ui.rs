//! Headless GPUI integration tests for `Settings → Configure Local Game` (UX v4 Task 4).

mod common;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dolphin_backend_api::{BackendFuture, LauncherBackend};
use dolphin_components::focus::{
    FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
    init_focus_engine,
};
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{
    BackendError, BackendEvent, BootstrapSnapshot, CreateInstallRequest, ExternalTarget,
    GameAction, GamePreflightInfo, GlobalSettingsPatch, InstallSettingPatch, InstalledProtonInfo,
    LocalRuntimeOpState, LocalRuntimeOverview, LocalRuntimeSettings, LocalRuntimeStatus,
    NativeProtonStatus, OptionalPackAction, ProtonVariant, QueueCommand, ReleaseCatalogState,
    RemoteReleaseInfo, ShaderCacheInfo, SteamRtVariant, UninstallOptions, VerifyScope,
};
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::entities::{LibraryEntity, SessionEntity};
use dolphin_ui::gamepad::GamepadInputMode;
use dolphin_ui::global_hud::local_game_settings::{
    LocalGameTab, LocalGameUninstallPrompt, MAX_PROTON_RELEASES_UI,
};
use dolphin_ui::global_hud::settings_panel::{SettingsCategory, SettingsPanel};
use gpui::{
    App, AppContext, Pixels, QuitMode, WindowBounds, WindowOptions, bounds, point, size,
};

struct MockLocalRuntimeBackend {
    inner: common::StubBackend,
    overview: Mutex<LocalRuntimeOverview>,
    open_dir_calls: AtomicUsize,
    remove_umu_calls: AtomicUsize,
    remove_steamrt_calls: Mutex<Vec<SteamRtVariant>>,
    remove_proton_calls: Mutex<Vec<String>>,
    remove_anticheat_calls: AtomicUsize,
    remove_voices_calls: AtomicUsize,
    install_umu_calls: AtomicUsize,
    saved_settings: Mutex<Vec<LocalRuntimeSettings>>,
}

impl MockLocalRuntimeBackend {
    fn new(overview: LocalRuntimeOverview) -> Self {
        Self {
            inner: common::StubBackend::new(),
            overview: Mutex::new(overview),
            open_dir_calls: AtomicUsize::new(0),
            remove_umu_calls: AtomicUsize::new(0),
            remove_steamrt_calls: Mutex::new(Vec::new()),
            remove_proton_calls: Mutex::new(Vec::new()),
            remove_anticheat_calls: AtomicUsize::new(0),
            remove_voices_calls: AtomicUsize::new(0),
            install_umu_calls: AtomicUsize::new(0),
            saved_settings: Mutex::new(Vec::new()),
        }
    }
}

fn ready<T: Send + 'static>(v: T) -> BackendFuture<T> {
    Box::pin(async move { v })
}

impl LauncherBackend for MockLocalRuntimeBackend {
    fn bootstrap(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
        self.inner.bootstrap()
    }
    fn select_install(&self, id: &str) -> BackendFuture<Result<dolphin_domain::InstallDetails, BackendError>> {
        self.inner.select_install(id)
    }
    fn add_install(
        &self,
        req: CreateInstallRequest,
    ) -> BackendFuture<Result<String, BackendError>> {
        self.inner.add_install(req)
    }
    fn reorder_installs(&self, ids: Vec<String>) -> BackendFuture<Result<(), BackendError>> {
        self.inner.reorder_installs(ids)
    }
    fn update_install_setting(
        &self,
        id: &str,
        patch: InstallSettingPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner.update_install_setting(id, patch)
    }
    fn remove_install(
        &self,
        id: &str,
        opts: UninstallOptions,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner.remove_install(id, opts)
    }
    fn resolve_game_preflight(
        &self,
        game_id: &str,
        install_dir: &str,
    ) -> BackendFuture<Result<GamePreflightInfo, BackendError>> {
        self.inner.resolve_game_preflight(game_id, install_dir)
    }
    fn verify_install(
        &self,
        install_id: &str,
        scope: VerifyScope,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner.verify_install(install_id, scope)
    }
    fn manage_optional_package(
        &self,
        install_id: &str,
        package_id: &str,
        action: OptionalPackAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner
            .manage_optional_package(install_id, package_id, action)
    }
    fn trigger_game_action(
        &self,
        install_id: &str,
        action: GameAction,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner.trigger_game_action(install_id, action)
    }
    fn queue_command(&self, cmd: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
        self.inner.queue_command(cmd)
    }
    fn delete_prefix(&self, prefix_name: &str) -> BackendFuture<Result<(), BackendError>> {
        self.inner.delete_prefix(prefix_name)
    }
    fn delete_game_data_in_prefix(
        &self,
        prefix_name: &str,
        install_id: &str,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner
            .delete_game_data_in_prefix(prefix_name, install_id)
    }
    fn update_global_settings(
        &self,
        patch: GlobalSettingsPatch,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.inner.update_global_settings(patch)
    }
    fn open_external(&self, target: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
        self.inner.open_external(target)
    }
    fn check_proton_update(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.inner.check_proton_update()
    }
    fn install_or_update_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.inner.install_or_update_proton()
    }
    fn repair_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
        self.inner.repair_proton()
    }
    fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent> {
        self.inner.subscribe_events()
    }
    fn get_shader_cache_info(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
        self.inner.get_shader_cache_info(install_id)
    }
    fn open_shader_cache_dir(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>> {
        self.inner.open_shader_cache_dir(install_id)
    }
    fn clear_shader_cache(
        &self,
        install_id: &str,
    ) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
        self.inner.clear_shader_cache(install_id)
    }

    fn get_local_runtime_overview(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        let ov = self.overview.lock().unwrap().clone();
        ready(Ok(ov))
    }

    fn open_local_runtime_dir(&self) -> BackendFuture<Result<(), BackendError>> {
        self.open_dir_calls.fetch_add(1, Ordering::SeqCst);
        ready(Ok(()))
    }

    fn install_or_update_umu(&self) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.install_umu_calls.fetch_add(1, Ordering::SeqCst);
        let ov = self.overview.lock().unwrap().clone();
        ready(Ok(ov))
    }

    fn remove_umu(&self) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.remove_umu_calls.fetch_add(1, Ordering::SeqCst);
        let mut ov = self.overview.lock().unwrap();
        ov.status.umu_installed = false;
        ov.status.umu_version = None;
        ov.status.recompute_readiness();
        ready(Ok(ov.clone()))
    }

    fn remove_steamrt(
        &self,
        variant: SteamRtVariant,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.remove_steamrt_calls.lock().unwrap().push(variant);
        let mut ov = self.overview.lock().unwrap();
        match variant {
            SteamRtVariant::SteamRt4 => ov.status.steamrt4_installed = false,
            SteamRtVariant::SteamRt3 => ov.status.steamrt3_installed = false,
        }
        ov.status.recompute_readiness();
        ready(Ok(ov.clone()))
    }

    fn remove_proton(
        &self,
        folder_name: String,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.remove_proton_calls
            .lock()
            .unwrap()
            .push(folder_name.clone());
        let mut ov = self.overview.lock().unwrap();
        ov.status
            .installed_protons
            .retain(|p| p.folder_name != folder_name);
        ov.status.recompute_readiness();
        ready(Ok(ov.clone()))
    }

    fn remove_anticheat(&self) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.remove_anticheat_calls.fetch_add(1, Ordering::SeqCst);
        let mut ov = self.overview.lock().unwrap();
        ov.status.anticheat_installed = false;
        ready(Ok(ov.clone()))
    }

    fn remove_voices(&self) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.remove_voices_calls.fetch_add(1, Ordering::SeqCst);
        let mut ov = self.overview.lock().unwrap();
        ov.status.voices_installed = false;
        ready(Ok(ov.clone()))
    }

    fn update_local_runtime_settings(
        &self,
        settings: LocalRuntimeSettings,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.saved_settings.lock().unwrap().push(settings.clone());
        let mut ov = self.overview.lock().unwrap();
        ov.settings = settings;
        ready(Ok(ov.clone()))
    }
}

fn sample_ready_overview(release_count: usize) -> LocalRuntimeOverview {
    let mut status = LocalRuntimeStatus {
        runtime_dir: "/home/tester/.local/share/dolphin-launcher/local-runtime".to_string(),
        has_python3: true,
        umu_installed: true,
        umu_version: Some("v1.4.4-patch".to_string()),
        umu_latest_version: Some("1.4.4-patch".to_string()),
        steamrt4_installed: true,
        steamrt3_installed: true,
        installed_protons: vec![
            InstalledProtonInfo {
                folder_name: "GE-Proton11-3".to_string(),
                variant: Some(ProtonVariant::Ge),
                version: Some("GE-Proton11-3".to_string()),
                path: "/home/tester/.local/share/dolphin-launcher/local-runtime/Steam/compatibilitytools.d/GE-Proton11-3".to_string(),
                size_bytes: 507_900_000,
            },
            InstalledProtonInfo {
                folder_name: "Proton-CachyOS-11.0".to_string(),
                variant: Some(ProtonVariant::CachyOs),
                version: Some("cachyos-11.0".to_string()),
                path: "/home/tester/.local/share/dolphin-launcher/local-runtime/Steam/compatibilitytools.d/Proton-CachyOS-11.0".to_string(),
                size_bytes: 512_000_000,
            },
        ],
        anticheat_installed: true,
        voices_installed: true,
        total_size_bytes: 2_600_000_000,
        ..Default::default()
    };
    status.recompute_readiness();
    assert!(status.is_ready);
    assert!(!status.is_umu_outdated());

    let entries = (0..release_count)
        .map(|i| {
            let tag = format!("GE-Proton11-{}", 100 - i);
            RemoteReleaseInfo {
                tag_name: tag.clone(),
                display_name: if i == 0 {
                    "GE-Proton11-3".to_string()
                } else {
                    tag
                },
                asset_name: format!("GE-Proton11-{}.tar.gz", 100 - i),
                download_url: "https://example.invalid/release.tar.gz".to_string(),
                size_bytes: 500_000_000,
                published_at: "2026-12-20T00:00:00Z".to_string(),
            }
        })
        .collect();

    let mut releases = BTreeMap::new();
    releases.insert(
        ProtonVariant::Ge,
        ReleaseCatalogState {
            entries,
            fetched_at_unix: 1_700_000_000,
            next_refresh_in_secs: 600,
            is_stale: false,
            error_notice: None,
        },
    );

    LocalRuntimeOverview {
        status,
        settings: LocalRuntimeSettings {
            default_proton_name: Some("GE-Proton11-3".to_string()),
            default_steamrt: SteamRtVariant::SteamRt4,
            default_anticheat_enabled: false,
            default_voices_enabled: true,
        },
        op_state: LocalRuntimeOpState::Idle,
        releases,
        umu_refresh_in_secs: 0,
        components_refresh_in_secs: 0,
    }
}

fn test_window_options() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds(
            point(Pixels::from(0.0), Pixels::from(0.0)),
            size(Pixels::from(1280.0), Pixels::from(800.0)),
        ))),
        ..Default::default()
    }
}

async fn flush_tasks(cx: &mut gpui::AsyncApp) {
    for _ in 0..4 {
        cx.background_executor()
            .timer(Duration::from_millis(15))
            .await;
    }
}

#[test]
fn configure_local_game_label_and_zero_refresh_references() {
    let source = concat!(
        include_str!("../src/global_hud/local_game_settings/mod.rs"),
        include_str!("../src/global_hud/local_game_settings/helpers.rs"),
        include_str!("../src/global_hud/local_game_settings/proton_builds.rs"),
        include_str!("../src/global_hud/local_game_settings/addons.rs"),
        include_str!("../src/global_hud/local_game_settings/steamrt.rs"),
    );
    for forbidden in [
        "refresh_local_runtime_releases",
        "next_refresh_in_secs",
        "umu_refresh_in_secs",
        "components_refresh_in_secs",
        "action_refresh",
        "refresh_cooldown",
        "rate_limit_notice",
        "proton_available_empty",
    ] {
        assert!(
            !source.contains(forbidden),
            "local_game_settings.rs must not reference `{forbidden}`"
        );
    }

    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    assert_eq!(SettingsCategory::LocalGame.label(), "Configure Local Game");
                    assert_eq!(
                        SettingsCategory::LocalGame.localized_label(cx),
                        "Configure Local Game"
                    );
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn umu_up_to_date_hides_update_and_outdated_shows_update() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            let ov = sample_ready_overview(4);
            let backend = Arc::new(MockLocalRuntimeBackend::new(ov.clone()));
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    let lib = cx.new(|_| LibraryEntity::new());
                    let sess = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ov);
                        s
                    });
                    let win = cx
                        .open_window(test_window_options(), |_w, cx| {
                            init_focus_engine(cx);
                            cx.new(|cx| SettingsPanel::new(backend.clone(), lib, sess.clone(), cx))
                        })
                        .expect("open window");
                    let scope = FocusScopeId::from("settings_panel");
                    let has_node = |cx: &App, id: &str| {
                        cx.global::<FocusEngine>()
                            .scope_nodes(&scope)
                            .iter()
                            .any(|n| n.id.as_str() == id)
                    };

                    win.update(cx, |p, _, cx| {
                        p.focus_local_game(cx);
                    })
                    .unwrap();
                    let _ = cx.update_window(win.into(), |_, window, cx| window.draw(cx));
                    assert!(!has_node(cx, "gp_set_local_game_umu_update_btn"));
                    assert!(has_node(cx, "gp_set_local_game_umu_repair_btn"));
                    assert!(has_node(cx, "gp_set_local_game_umu_uninstall_btn"));

                    // Now simulate outdated umu-run
                    sess.update(cx, |s, cx| {
                        s.local_runtime.status.umu_version = Some("1.4.3".to_string());
                        s.local_runtime.status.umu_latest_version = Some("1.4.4-patch".to_string());
                        cx.notify();
                    });
                    let _ = cx.update_window(win.into(), |_, window, cx| window.draw(cx));
                    assert!(has_node(cx, "gp_set_local_game_umu_update_btn"));
                    assert!(has_node(cx, "gp_set_local_game_umu_repair_btn"));
                    assert!(has_node(cx, "gp_set_local_game_umu_uninstall_btn"));

                    // Now simulate not installed
                    sess.update(cx, |s, cx| {
                        s.local_runtime.status.umu_installed = false;
                        s.local_runtime.status.umu_version = None;
                        cx.notify();
                    });
                    let _ = cx.update_window(win.into(), |_, window, cx| window.draw(cx));
                    assert!(has_node(cx, "gp_set_local_game_umu_install_btn"));
                    assert!(!has_node(cx, "gp_set_local_game_umu_repair_btn"));
                    assert!(!has_node(cx, "gp_set_local_game_umu_uninstall_btn"));

                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn copy_path_open_folder_tabs_and_max_eight_releases() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            let ov = sample_ready_overview(12);
            let expected_dir = ov.status.runtime_dir.clone();
            let backend = Arc::new(MockLocalRuntimeBackend::new(ov.clone()));

            cx.spawn(async move |cx| {
                let (win, panel) = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    init_focus_engine(cx);
                    let lib = cx.new(|_| LibraryEntity::new());
                    let sess = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ov);
                        s
                    });
                    let mut created = None;
                    let win = cx
                        .open_window(test_window_options(), |_w, cx| {
                            let e = cx.new(|cx| SettingsPanel::new(backend.clone(), lib, sess.clone(), cx));
                            created = Some(e.clone());
                            e
                        })
                        .expect("open window");
                    let panel = created.unwrap();
                    win.update(cx, |p, _, cx| {
                        p.focus_local_game(cx);
                    })
                    .unwrap();
                    let _ = cx.update_window(win.into(), |_, window, cx| window.draw(cx));
                    (win, panel)
                });
                let scope = FocusScopeId::from("settings_panel");

                // Copy Path via FocusEngine Activate
                cx.update(|cx| {
                    assert!(!panel.read(cx).local_game_path_copied());
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                            &FocusNodeId::from("gp_set_local_game_copy_path_btn"),
                        );
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Activate,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    assert!(panel.read(cx).local_game_path_copied());
                    if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        assert_eq!(clip, expected_dir);
                    }
                });
                let source = concat!(
                    include_str!("../src/global_hud/local_game_settings/mod.rs"),
                    include_str!("../src/global_hud/local_game_settings/helpers.rs"),
                    include_str!("../src/global_hud/local_game_settings/proton_builds.rs"),
                    include_str!("../src/global_hud/local_game_settings/addons.rs"),
                    include_str!("../src/global_hud/local_game_settings/steamrt.rs"),
                );
                assert!(
                    source.contains("cx.write_to_clipboard(ClipboardItem::new_string(path))"),
                    "Copy Path must call cx.write_to_clipboard(ClipboardItem::new_string(path))"
                );

                // Open Folder via FocusEngine Activate
                cx.update(|cx| {
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                            &FocusNodeId::from("gp_set_local_game_open_folder_btn"),
                        );
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Activate,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    });
                });
                flush_tasks(cx).await;
                assert_eq!(backend.open_dir_calls.load(Ordering::SeqCst), 1);

                // Max 8 Proton releases even when backend returned 12
                cx.update(|cx| {
                    assert_eq!(panel.read(cx).local_game_tab(), LocalGameTab::ProtonBuilds);
                    let release_nodes = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&scope)
                        .iter()
                        .filter(|n| {
                            n.id.as_str().starts_with("gp_set_local_game_inst_rel_")
                                || n.id.as_str().starts_with("gp_set_local_game_rm_proton_")
                        })
                        .count();
                    assert_eq!(release_nodes, MAX_PROTON_RELEASES_UI);
                    assert_eq!(MAX_PROTON_RELEASES_UI, 8);
                });

                // Switch to Add-ons tab
                cx.update(|cx| {
                    win.update(cx, |p, _, cx| {
                        p.set_local_game_tab(LocalGameTab::Addons, cx);
                    })
                    .unwrap();
                    let _ = cx.update_window(win.into(), |_, window, cx| window.draw(cx));
                    let ids: Vec<_> = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&scope)
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    for expected in [
                        "gp_set_local_game_anticheat_btn",
                        "gp_set_local_game_anticheat_rm_btn",
                        "gp_set_local_game_anticheat_toggle",
                        "gp_set_local_game_voices_btn",
                        "gp_set_local_game_voices_rm_btn",
                        "gp_set_local_game_voices_toggle",
                    ] {
                        assert!(ids.iter().any(|id| id == expected), "missing {expected}");
                    }
                });

                // Switch to Legacy SteamRT3 tab
                cx.update(|cx| {
                    win.update(cx, |p, _, cx| {
                        p.set_local_game_tab(LocalGameTab::LegacySteamRt3, cx);
                    })
                    .unwrap();
                    let _ = cx.update_window(win.into(), |_, window, cx| window.draw(cx));
                    let ids: Vec<_> = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&scope)
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    for expected in [
                        "gp_set_local_game_default_proton_dd",
                        "gp_set_local_game_default_steamrt_dd",
                        "gp_set_local_game_steamrt4_repair_btn",
                        "gp_set_local_game_steamrt4_rm_btn",
                        "gp_set_local_game_steamrt3_btn",
                        "gp_set_local_game_steamrt3_rm_btn",
                    ] {
                        assert!(ids.iter().any(|id| id == expected), "missing {expected}");
                    }
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn dropdowns_toggles_and_uninstall_confirmation_dialog_work() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            let ov = sample_ready_overview(4);
            let backend = Arc::new(MockLocalRuntimeBackend::new(ov.clone()));

            cx.spawn(async move |cx| {
                let (win, panel_entity, sess) = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    let lib = cx.new(|_| LibraryEntity::new());
                    let sess = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ov);
                        s
                    });
                    let backend_for_win = backend.clone();
                    let lib_for_win = lib.clone();
                    let sess_for_win = sess.clone();
                    let mut created: Option<gpui::Entity<SettingsPanel>> = None;
                    let win = cx
                        .open_window(test_window_options(), |_w, cx| {
                            let e = cx.new(|cx| {
                                SettingsPanel::new(backend_for_win, lib_for_win, sess_for_win, cx)
                            });
                            created = Some(e.clone());
                            e
                        })
                        .expect("open SettingsPanel window");
                    let panel_entity = created.unwrap();
                    panel_entity.update(cx, |p, cx| p.focus_local_game(cx));
                    (win, panel_entity, sess)
                });

                // Default Proton SelectDropdown items & FocusEngine Popup back capture
                cx.update(|cx| {
                    init_focus_engine(cx);
                    assert_eq!(
                        panel_entity
                            .read(cx)
                            .local_game_default_proton_dropdown()
                            .read(cx)
                            .items
                            .len(),
                        2
                    );
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                        let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                            &FocusNodeId::from("gp_set_local_game_default_proton_dd"),
                        );
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Activate,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    assert!(panel_entity.read(cx).local_game_default_proton_dropdown().read(cx).is_open());
                    assert!(panel_entity.read(cx).is_capturing_back(cx));
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Back,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    assert!(!panel_entity.read(cx).local_game_default_proton_dropdown().read(cx).is_open());
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                        let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                            &FocusNodeId::from("gp_set_local_game_default_proton_dd"),
                        );
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Activate,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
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
                    });
                });
                flush_tasks(cx).await;
                assert_eq!(
                    backend
                        .saved_settings
                        .lock()
                        .unwrap()
                        .last()
                        .unwrap()
                        .default_proton_name
                        .as_deref(),
                    Some("Proton-CachyOS-11.0")
                );

                // ToggleSwitches disable when addon uninstalled, enable when installed
                cx.update(|cx| {
                    assert!(
                        !panel_entity
                            .read(cx)
                            .local_game_anticheat_toggle()
                            .read(cx)
                            .disabled
                    );
                    assert!(
                        !panel_entity
                            .read(cx)
                            .local_game_voices_toggle()
                            .read(cx)
                            .disabled
                    );
                    assert!(
                        panel_entity
                            .read(cx)
                            .local_game_voices_toggle()
                            .read(cx)
                            .checked
                    );
                    sess.update(cx, |s, cx| {
                        s.local_runtime.status.anticheat_installed = false;
                        cx.notify();
                    });
                });
                flush_tasks(cx).await;
                cx.update(|cx| {
                    assert!(
                        panel_entity
                            .read(cx)
                            .local_game_anticheat_toggle()
                            .read(cx)
                            .disabled
                    );
                    sess.update(cx, |s, cx| {
                        s.local_runtime.status.anticheat_installed = true;
                        cx.notify();
                    });
                });
                flush_tasks(cx).await;

                // Uninstall confirmation: umu-run via FocusEngine button activation & Dialog Back
                cx.update(|cx| {
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                        let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                            &FocusNodeId::from("gp_set_local_game_umu_uninstall_btn"),
                        );
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Activate,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    assert!(panel_entity.read(cx).has_inline_confirmation());
                    assert_eq!(
                        panel_entity.read(cx).local_game_uninstall_prompt(),
                        Some(&LocalGameUninstallPrompt::Umu)
                    );
                    assert_eq!(backend.remove_umu_calls.load(Ordering::SeqCst), 0);
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Back,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    assert!(!panel_entity.read(cx).has_inline_confirmation());
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                    });
                });
                cx.update(|cx| {
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                            &FocusNodeId::from("gp_set_local_game_umu_uninstall_btn"),
                        );
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Activate,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    assert!(
                        panel_entity.read(cx).has_inline_confirmation(),
                        "expected inline confirmation open after Activate on uninstall btn"
                    );
                    let _ = cx.update_window(win.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                        let confirm_scope = FocusScopeId::from("settings_inline_confirm");
                        let moved = FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Right),
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                        assert!(
                            moved.handled,
                            "Right must move from cancel to confirm, top={:?}, active={:?}",
                            cx.global::<FocusEngine>().top_scope_id(),
                            cx.global::<FocusEngine>().active_node(&confirm_scope)
                        );
                        assert_eq!(
                            cx.global::<FocusEngine>()
                                .active_node(&confirm_scope)
                                .map(|n| n.as_str()),
                            Some("gp_set_confirm_exec_btn")
                        );
                        let activated = FocusEngine::dispatch_command(
                            FocusCommand::Activate,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                        assert!(activated.handled, "Activate on confirm must be handled");
                    });
                });
                flush_tasks(cx).await;
                assert_eq!(backend.remove_umu_calls.load(Ordering::SeqCst), 1);

                // Render smoke across all 3 tabs + active progress + failed state
                win.update(cx, |panel, window, cx| {
                    for tab in LocalGameTab::ALL {
                        panel.set_local_game_tab(tab, cx);
                        let _ = gpui::Render::render(panel, window, cx);
                    }
                    sess.update(cx, |s, cx| {
                        s.local_runtime.op_state = LocalRuntimeOpState::Downloading {
                            target: "steamrt4".to_string(),
                            downloaded_bytes: 400,
                            total_bytes: Some(1000),
                            message: String::new(),
                        };
                        cx.notify();
                    });
                    let _ = gpui::Render::render(panel, window, cx);
                    sess.update(cx, |s, cx| {
                        s.local_runtime.op_state = LocalRuntimeOpState::Failed {
                            message: "network error".to_string(),
                        };
                        cx.notify();
                    });
                    let _ = gpui::Render::render(panel, window, cx);
                    cx.quit();
                })
                .unwrap();
            })
            .detach();
        });
}


#[test]
fn default_proton_and_steamrt_dropdown_with_download_and_2d_left_right_nav() {
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            let mut ov = sample_ready_overview(4);
            ov.status.installed_protons.clear();
            ov.status.steamrt4_installed = false;
            ov.status.steamrt3_installed = false;
            ov.status.recompute_readiness();
            let backend = Arc::new(MockLocalRuntimeBackend::new(ov.clone()));

            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    let lib = cx.new(|_| LibraryEntity::new());
                    let sess = cx.new(|_| {
                        let mut s = SessionEntity::new();
                        s.set_local_runtime(ov);
                        s
                    });
                    let backend_w = backend.clone();
                    let win = cx
                        .open_window(test_window_options(), |_w, cx| {
                            init_focus_engine(cx);
                            cx.new(|cx| SettingsPanel::new(backend_w, lib, sess, cx))
                        })
                        .expect("open SettingsPanel window");
                    win.update(cx, |p, _, cx| {
                        p.focus_local_game(cx);
                    })
                    .expect("focus local game");
                    let _ = cx.update_window(win.into(), |_, window, cx| window.draw(cx));
                    win
                });

                let scope = FocusScopeId::from("settings_panel");
                win.update(cx, |panel, window, cx| {
                    let proton_dd = panel.local_game_default_proton_dropdown().read(cx);
                    assert!(proton_dd.items.len() <= 4);
                    assert!(!proton_dd.items.is_empty());

                    let steamrt_dd = panel.local_game_default_steamrt_dropdown().read(cx);
                    assert_eq!(
                        steamrt_dd.items,
                        vec![SteamRtVariant::SteamRt4, SteamRtVariant::SteamRt3]
                    );

                    let ids: Vec<_> = cx
                        .global::<FocusEngine>()
                        .scope_nodes(&scope)
                        .iter()
                        .map(|n| n.id.as_str().to_string())
                        .collect();
                    for expected in [
                        "gp_set_local_game_default_proton_dd",
                        "gp_set_local_game_default_proton_download_btn",
                        "gp_set_local_game_default_steamrt_dd",
                        "gp_set_local_game_default_steamrt_download_btn",
                        "gp_set_local_game_tab_proton_builds",
                    ] {
                        assert!(ids.iter().any(|id| id == expected), "missing {expected}");
                    }

                    // Verify 2D Left/Right navigation across top segmented tabs.
                    let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                        &FocusNodeId::from("gp_set_local_game_tab_proton_builds"),
                    );
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Right),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(
                        cx.global::<FocusEngine>().active_node(&scope),
                        Some(&FocusNodeId::from("gp_set_local_game_tab_addons"))
                    );
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Right),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(
                        cx.global::<FocusEngine>().active_node(&scope),
                        Some(&FocusNodeId::from("gp_set_local_game_tab_legacy_steamrt3"))
                    );
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Left),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(
                        cx.global::<FocusEngine>().active_node(&scope),
                        Some(&FocusNodeId::from("gp_set_local_game_tab_addons"))
                    );

                    // Verify Left/Right navigation on Default Proton -> Download button.
                    let _ = cx.global_mut::<FocusEngine>().sync_pointer_focus(
                        &FocusNodeId::from("gp_set_local_game_default_proton_dd"),
                    );
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Right),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(
                        cx.global::<FocusEngine>().active_node(&scope),
                        Some(&FocusNodeId::from(
                            "gp_set_local_game_default_proton_download_btn"
                        ))
                    );

                    let _ = gpui::Render::render(panel, window, cx);
                    cx.quit();
                })
                .unwrap();
            })
            .detach();
        });
}
