//! Unit and GPUI headless tests for image-only `BackgroundStage`, `poster_cache`, and `game-focus`.

mod common;

use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext, Context, IntoElement, QuitMode, Render, Window};
use dolphin_components::tokens::DesignTokens;
use dolphin_ui::assets::DolphinAssetSource;
use dolphin_ui::gamepad_mode::poster_cache::load_poster_blocking;
use dolphin_ui::home_stage::background_stage::{BackgroundStage, MAX_BACKGROUND_IMAGE_CACHE};

fn create_temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "dolphin_bg_stage_test_{}_{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_solid_png(path: &std::path::Path, width: u32, height: u32, rgba: [u8; 4]) {
    let img = image::RgbaImage::from_pixel(width, height, image::Rgba(rgba));
    img.save(path).expect("save solid png");
}

#[test]
fn background_stage_handles_missing_image_without_glitch_transition() {
    let temp_dir = create_temp_dir("missing_image_bg");
    let missing_img = temp_dir.join("nonexistent.webp").to_string_lossy().to_string();

    let app = gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);

        let initial_transition_id = stage.read(cx).transition_id();
        stage.update(cx, |s, cx| {
            s.set_background_image(Some(missing_img.clone()), cx);
        });

        let stage_check = stage.clone();
        cx.spawn(async move |cx| {
            cx.update(|cx| {
                stage_check.read_with(cx, |s, _| {
                    assert_eq!(s.image_path(), Some(missing_img.as_str()));
                    assert!(
                        !s.has_active_image(),
                        "missing image must leave active_image None (renders clean gradient)"
                    );
                    assert!(
                        !s.has_previous_image(),
                        "missing image must not hold a stale previous_image"
                    );
                    assert_eq!(
                        s.transition_id(),
                        initial_transition_id,
                        "transition_id must not advance when image is missing"
                    );
                });
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn background_stage_decodes_static_png_caches_and_crossfades_cleanly() {
    struct TestHost {
        stage: gpui::Entity<BackgroundStage>,
    }

    impl Render for TestHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.stage.clone()
        }
    }

    let temp_dir = create_temp_dir("image_crossfade_lru");
    let png_a = temp_dir.join("a.png");
    let png_b = temp_dir.join("b.png");
    write_solid_png(&png_a, 8, 8, [255, 64, 64, 255]);
    write_solid_png(&png_b, 8, 8, [64, 128, 255, 255]);
    let path_a = png_a.to_string_lossy().to_string();
    let path_b = png_b.to_string_lossy().to_string();

    let extra_paths: Vec<String> = (0..=MAX_BACKGROUND_IMAGE_CACHE)
        .map(|i| {
            let p = temp_dir.join(format!("extra_{i}.png"));
            write_solid_png(&p, 4, 4, [(i as u8).wrapping_mul(10), 200, 100, 255]);
            p.to_string_lossy().to_string()
        })
        .collect();

    let app = gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);
        let stage_for_host = stage.clone();
        let window = cx
            .open_window(Default::default(), move |_window, cx| {
                cx.new(|cx| {
                    cx.observe(&stage_for_host, |_, _, cx| cx.notify()).detach();
                    TestHost {
                        stage: stage_for_host,
                    }
                })
            })
            .expect("open headless window");
        let any_window: gpui::AnyWindowHandle = window.into();

        let stage_async = stage.clone();
        cx.spawn(async move |cx| {
            let t0 = cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    let t0 = s.transition_id();
                    s.set_background_image(Some(path_a.clone()), cx);
                    t0
                })
            });

            for _ in 0..30 {
                let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            let handle_a = cx.update(|cx| {
                let arena = cx
                    .update_window(any_window, |_, win, app| win.draw(app))
                    .expect("draw A");
                arena.clear(cx);
                let s = stage_async.read(cx);
                assert!(s.has_active_image(), "PNG A must decode into active_image");
                assert!(s.transition_id() > t0, "transition_id must advance for PNG A");
                s.current_image().expect("current_image A")
            });

            // Switch to uncached PNG B: must hold A in previous_image during decode, then crossfade.
            let t_before_b = cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    let tid = s.transition_id();
                    s.set_background_image(Some(path_b.clone()), cx);
                    assert!(
                        s.has_previous_image(),
                        "previous_image (A) must be held during async decode of B to avoid flash"
                    );
                    assert!(!s.has_active_image());
                    tid
                })
            });

            for _ in 0..30 {
                let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            cx.update(|cx| {
                let arena = cx
                    .update_window(any_window, |_, win, app| win.draw(app))
                    .expect("draw B");
                arena.clear(cx);
                let s = stage_async.read(cx);
                assert!(s.has_active_image(), "PNG B must be active");
                assert!(s.has_previous_image(), "PNG A must remain underneath during 520ms crossfade");
                assert!(s.transition_id() > t_before_b);
            });

            // Wait for 520ms crossfade + 40ms cleanup timer (~620ms).
            cx.background_executor().timer(Duration::from_millis(620)).await;

            cx.update(|cx| {
                assert!(
                    !stage_async.read(cx).has_previous_image(),
                    "previous_image must auto-clear after crossfade cleanup"
                );
            });

            // Switch back to cached PNG A: instant LRU hit without async decode!
            let t_before_cached_a = cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    let tid = s.transition_id();
                    s.set_background_image(Some(path_a.clone()), cx);
                    assert!(s.has_active_image(), "cached A must be immediately active");
                    assert!(s.has_previous_image(), "B must be held in previous_image for crossfade");
                    assert!(s.transition_id() > tid, "cached LRU hit must advance transition_id immediately");
                    let cur = s.current_image().expect("cached current_image A");
                    assert!(Arc::ptr_eq(&cur, &handle_a), "cached A must reuse exact RenderImage handle");
                    tid
                })
            });
            assert!(t_before_cached_a > 0);

            cx.background_executor().timer(Duration::from_millis(620)).await;
            cx.update(|cx| {
                assert!(!stage_async.read(cx).has_previous_image());
            });

            // Overflow the 12-entry LRU cache to verify evicted uploaded frames enter retired_frames and drain on render().
            for extra in &extra_paths {
                cx.update(|cx| {
                    stage_async.update(cx, |s, cx| {
                        s.set_background_image(Some(extra.clone()), cx);
                    });
                });
                for _ in 0..30 {
                    let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                    if ready {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_millis(10)).await;
                }
                cx.update(|cx| {
                    let arena = cx
                        .update_window(any_window, |_, win, app| win.draw(app))
                        .expect("draw extra");
                    arena.clear(cx);
                });
            }

            cx.update(|cx| {
                assert_eq!(
                    stage_async.read(cx).retired_frames_len(),
                    0,
                    "render() must drain retired_frames via window.drop_image()"
                );
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn background_stage_toggles_detail_focus_dim_cleanly() {
    struct TestHost {
        stage: gpui::Entity<BackgroundStage>,
    }

    impl Render for TestHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.stage.clone()
        }
    }

    let app = gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);
        let stage_for_host = stage.clone();
        let window = cx
            .open_window(Default::default(), move |_window, cx| {
                cx.new(|cx| {
                    cx.observe(&stage_for_host, |_, _, cx| cx.notify()).detach();
                    TestHost {
                        stage: stage_for_host,
                    }
                })
            })
            .expect("open headless window");
        let any_window: gpui::AnyWindowHandle = window.into();

        let stage_async = stage.clone();
        cx.spawn(async move |cx| {
            cx.update(|cx| {
                assert!(!stage_async.read(cx).is_detail_focus_active());

                stage_async.update(cx, |s, cx| s.set_detail_focus(true, cx));
                assert!(stage_async.read(cx).is_detail_focus_active());
                let arena = cx
                    .update_window(any_window, |_, win, app| win.draw(app))
                    .expect("draw with detail focus active");
                arena.clear(cx);

                stage_async.update(cx, |s, cx| s.set_detail_focus(false, cx));
                assert!(!stage_async.read(cx).is_detail_focus_active());
                let arena = cx
                    .update_window(any_window, |_, win, app| win.draw(app))
                    .expect("draw with detail focus cleared");
                arena.clear(cx);

                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn poster_cache_returns_none_for_missing_or_corrupt_image_and_resizes_valid_png() {
    let temp_dir = create_temp_dir("poster_cache");
    let missing = temp_dir.join("missing.webp");
    let corrupt = temp_dir.join("corrupt.png");
    let valid_large = temp_dir.join("large.png");

    std::fs::write(&corrupt, b"not a valid png image").unwrap();
    write_solid_png(&valid_large, 1440, 900, [10, 20, 30, 255]);

    assert!(load_poster_blocking(None).is_none());
    assert!(load_poster_blocking(Some(missing)).is_none());
    assert!(load_poster_blocking(Some(corrupt)).is_none());

    let handle = load_poster_blocking(Some(valid_large)).expect("valid PNG must decode");
    let size = handle.size(0);
    assert!(
        u32::from(size.width) <= 720,
        "poster width must be capped to <= 720px (got {:?})",
        size.width
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn game_focus_controller_transitions() {
    use dolphin_domain::RunningState;
    use dolphin_ui_controllers::game_focus::{
        GameFocusController, is_game_focus_active, should_pause_clock_ticks,
        should_pause_queue_downloads,
    };

    assert!(!is_game_focus_active(RunningState::Idle));
    assert!(is_game_focus_active(RunningState::Preparing));
    assert!(should_pause_clock_ticks(RunningState::Running));
    assert!(should_pause_queue_downloads(RunningState::Launching, false));
    assert!(!should_pause_queue_downloads(RunningState::Launching, true));

    let mut ctrl = GameFocusController::new();
    assert!(!ctrl.is_active());
    assert_eq!(ctrl.sync_running_state(RunningState::Idle), None);
    assert_eq!(ctrl.sync_running_state(RunningState::Preparing), Some(true));
    assert!(ctrl.is_active());
    assert_eq!(ctrl.sync_running_state(RunningState::Running), None);
    assert_eq!(ctrl.sync_running_state(RunningState::Idle), Some(false));
    assert!(!ctrl.is_active());
}

#[test]
fn ui_shell_views_have_no_infinite_repeat_animations() {
    fn walk_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read views dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                walk_rs(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    let views_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk_rs(&views_dir, &mut files);
    files.sort();
    assert!(!files.is_empty());

    for file in files {
        let src = std::fs::read_to_string(&file).expect("read view file");
        for (idx, line) in src.lines().enumerate() {
            assert!(
                !line.contains(".repeat("),
                "Infinite .repeat() animation detected in {}:{} (causes continuous 60fps GPU/CPU redraws): {}",
                file.display(),
                idx + 1,
                line.trim()
            );
        }
    }
}

#[test]
fn background_stage_holds_active_image_across_rapid_uncached_switches() {
    let temp_dir = create_temp_dir("rapid_uncached");
    let png_a = temp_dir.join("a.png");
    let png_b = temp_dir.join("b.png");
    let png_c = temp_dir.join("c.png");
    write_solid_png(&png_a, 8, 8, [255, 0, 0, 255]);
    write_solid_png(&png_b, 8, 8, [0, 255, 0, 255]);
    write_solid_png(&png_c, 8, 8, [0, 0, 255, 255]);
    let path_a = png_a.to_string_lossy().to_string();
    let path_b = png_b.to_string_lossy().to_string();
    let path_c = png_c.to_string_lossy().to_string();

    let app = gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);
        let stage_async = stage.clone();

        cx.spawn(async move |cx| {
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_a.clone()), cx);
                });
            });

            for _ in 0..30 {
                let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            let handle_a = cx.update(|cx| stage_async.read(cx).current_image().expect("A ready"));

            // Rapidly switch A -> B (uncached) -> C (uncached) before B finishes decoding.
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_b.clone()), cx);
                    assert!(s.has_previous_image(), "A must be held while B decodes");
                    s.set_background_image(Some(path_c.clone()), cx);
                    assert!(
                        s.has_previous_image(),
                        "A must STILL be held when switching to C while B was decoding (no empty flash)"
                    );
                    let cur = s.current_image().expect("current_image falls back to held A");
                    assert!(Arc::ptr_eq(&cur, &handle_a));
                });
            });

            for _ in 0..30 {
                let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            cx.update(|cx| {
                let s = stage_async.read(cx);
                assert!(s.has_active_image(), "C must decode into active_image");
                assert_eq!(s.image_path(), Some(path_c.as_str()));
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn background_stage_clears_previous_image_on_corrupt_decode() {
    let temp_dir = create_temp_dir("corrupt_decode");
    let png_a = temp_dir.join("a.png");
    let corrupt_b = temp_dir.join("corrupt_b.png");
    write_solid_png(&png_a, 8, 8, [255, 128, 0, 255]);
    std::fs::write(&corrupt_b, b"corrupt image bytes").unwrap();
    let path_a = png_a.to_string_lossy().to_string();
    let path_b = corrupt_b.to_string_lossy().to_string();

    let app = gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);
        let stage_async = stage.clone();

        cx.spawn(async move |cx| {
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_a.clone()), cx);
                });
            });

            for _ in 0..30 {
                let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_b.clone()), cx);
                });
            });

            // Wait briefly for corrupt decode task to finish and clear previous_image.
            cx.background_executor().timer(Duration::from_millis(50)).await;

            cx.update(|cx| {
                let s = stage_async.read(cx);
                assert!(!s.has_active_image(), "corrupt decode must leave active_image None");
                assert!(
                    !s.has_previous_image(),
                    "corrupt decode must clear previous_image so stale artwork is not stuck"
                );
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn gamepad_shell_preserves_detail_behind_settings_drawer_and_clears_on_install_removal() {
    use common::StubBackend;
    use gpui::WindowOptions;
    use dolphin_backend_api::LauncherBackend;
    use dolphin_ui_controllers::gamepad_ui::GamepadSurface;
    use dolphin_ui::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
    use dolphin_ui::gamepad_mode::GamepadShell;
    use dolphin_ui_sfx::UiSfxEngine;

    let backend: Arc<dyn LauncherBackend> = Arc::new(StubBackend::new());
    gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                let snapshot = backend.bootstrap().await.expect("bootstrap succeeds");
                let (shell_win, stage, library) = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let navigation = cx.new(|_| NavigationEntity::default());
                    let library = cx.new(|_| {
                        let mut lib = LibraryEntity::default();
                        lib.apply_bootstrap(&snapshot);
                        lib
                    });
                    let queue = cx.new(|_| QueueUiEntity::default());
                    let session = cx.new(|_| SessionEntity::default());
                    let stage = cx.new(BackgroundStage::new);
                    let stage_w = stage.clone();
                    let lib_w = library.clone();
                    let backend_w = Arc::clone(&backend);

                    let shell_win = cx
                        .open_window(WindowOptions::default(), move |_window, cx| {
                            cx.new(|cx| {
                                let mut s = GamepadShell::new(
                                    backend_w,
                                    navigation,
                                    lib_w,
                                    queue,
                                    session,
                                    Arc::new(UiSfxEngine::noop()),
                                    cx,
                                );
                                s.attach_background_stage(stage_w, cx);
                                s
                            })
                        })
                        .expect("open GamepadShell window");

                    let any_win: gpui::AnyWindowHandle = shell_win.into();
                    let _ = cx.update_window(any_win, |_, window, cx| {
                        let _ = window.draw(cx);
                    });

                    // 1. Enter Detail -> detail_focus_active becomes true (flush deferred on_activate)
                    let _ = cx.update_window(any_win, |_, window, cx| {
                        let res = dolphin_components::focus::FocusEngine::dispatch_command(
                            dolphin_components::focus::FocusCommand::Activate,
                            dolphin_components::focus::FocusInputMode::Gamepad,
                            window,
                            cx,
                        );
                        assert!(res.handled);
                    });

                    (shell_win, stage, library)
                });

                cx.update(|cx| {
                    shell_win
                        .update(cx, |shell, _, _| {
                            assert_eq!(shell.active_surface(), GamepadSurface::Detail);
                        })
                        .unwrap();
                    assert!(stage.read(cx).is_detail_focus_active());
                });

                // Wait for Expanding morph (480ms) to finish before opening SettingsDrawer.
                cx.background_executor().timer(Duration::from_millis(540)).await;

                cx.update(|cx| {
                    // 2. Open SettingsDrawer from Detail via global HUD toggle -> detail_focus_active stays true
                    shell_win
                        .update(cx, |shell, _, cx| {
                            shell
                                .global_hud()
                                .update(cx, |hud, cx| hud.toggle_drawer(dolphin_ui::global_hud::GlobalDrawer::Settings, cx));
                        })
                        .unwrap();
                });
                cx.update(|cx| {
                    assert_eq!(shell_win.entity(cx).unwrap().read(cx).active_surface(), GamepadSurface::SettingsDrawer);
                    assert!(
                        stage.read(cx).is_detail_focus_active(),
                        "opening SettingsDrawer from Detail must preserve Layer 0 detail focus dim"
                    );

                    // 3. Close SettingsDrawer -> returns to Detail with detail_focus_active still true
                    shell_win
                        .update(cx, |shell, _, cx| {
                            shell
                                .global_hud()
                                .update(cx, |hud, cx| hud.toggle_drawer(dolphin_ui::global_hud::GlobalDrawer::Settings, cx));
                        })
                        .unwrap();
                });
                cx.update(|cx| {
                    assert_eq!(shell_win.entity(cx).unwrap().read(cx).active_surface(), GamepadSurface::Detail);
                    assert!(stage.read(cx).is_detail_focus_active());

                    // 4. Open SettingsDrawer again, then remove active install -> detail_focus_active must clear
                    shell_win
                        .update(cx, |shell, _, cx| {
                            shell
                                .global_hud()
                                .update(cx, |hud, cx| hud.toggle_drawer(dolphin_ui::global_hud::GlobalDrawer::Settings, cx));
                        })
                        .unwrap();
                });
                cx.update(|cx| {
                    assert_eq!(shell_win.entity(cx).unwrap().read(cx).active_surface(), GamepadSurface::SettingsDrawer);

                    library.update(cx, |lib, cx| {
                        lib.installs.retain(|i| i.id != "genshin");
                        cx.notify();
                    });
                });

                cx.background_executor().timer(Duration::from_millis(20)).await;

                cx.update(|cx| {
                    assert!(
                        !stage.read(cx).is_detail_focus_active(),
                        "removing opened install while drawer is open must clear Layer 0 detail focus dim"
                    );
                    shell_win
                        .update(cx, |shell, _, cx| {
                            shell
                                .global_hud()
                                .update(cx, |hud, cx| hud.toggle_drawer(dolphin_ui::global_hud::GlobalDrawer::Settings, cx));
                        })
                        .unwrap();
                });
                cx.update(|cx| {
                    assert_eq!(shell_win.entity(cx).unwrap().read(cx).active_surface(), GamepadSurface::Home);
                    cx.quit();
                });
            })
            .detach();
        });
}

#[test]
fn background_stage_image_for_path_never_returns_stale_previous_image() {
    let temp_dir = create_temp_dir("image_for_path_safe");
    let png_a = temp_dir.join("a.png");
    let png_b = temp_dir.join("b.png");
    write_solid_png(&png_a, 8, 8, [255, 0, 0, 255]);
    write_solid_png(&png_b, 8, 8, [0, 255, 0, 255]);
    let path_a = png_a.to_string_lossy().to_string();
    let path_b = png_b.to_string_lossy().to_string();

    let app = gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);
        let stage_async = stage.clone();

        cx.spawn(async move |cx| {
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_a.clone()), cx);
                });
            });

            for _ in 0..30 {
                let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            let handle_a = cx.update(|cx| {
                let s = stage_async.read(cx);
                let h = s.image_for_path(&path_a).expect("path_a should resolve");
                assert!(s.image_for_path(&path_b).is_none(), "uncached path_b must return None");
                h
            });

            // Switch to uncached B: previous_image holds A, active_image is None while decoding.
            // image_for_path(&path_b) MUST return None instead of falling back to A!
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_b.clone()), cx);
                    assert!(s.has_previous_image());
                    assert!(
                        s.image_for_path(&path_b).is_none(),
                        "image_for_path must never fall back to stale previous_image of another game"
                    );
                    let cached_a = s
                        .image_for_path(&path_a)
                        .expect("path_a remains accessible via non-mutating LRU peek");
                    assert!(Arc::ptr_eq(&cached_a, &handle_a));
                });
            });

            for _ in 0..30 {
                let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            cx.update(|cx| {
                let s = stage_async.read(cx);
                assert!(s.image_for_path(&path_b).is_some(), "decoded path_b must resolve");
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn background_stage_set_ambient_paused_toggles_and_is_idempotent() {
    let app = gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);
        let notify_count = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let notify_count_obs = std::rc::Rc::clone(&notify_count);
        cx.observe(&stage, move |_, _| {
            notify_count_obs.set(notify_count_obs.get() + 1);
        })
        .detach();

        cx.spawn(async move |cx| {
            cx.update(|cx| {
                assert!(!stage.read(cx).is_ambient_paused());
                stage.update(cx, |s, cx| s.set_ambient_paused(false, cx));
            });
            assert_eq!(notify_count.get(), 0, "idempotent false must not notify");

            cx.update(|cx| {
                stage.update(cx, |s, cx| s.set_ambient_paused(true, cx));
                assert!(stage.read(cx).is_ambient_paused());
            });
            assert_eq!(notify_count.get(), 1, "changing to true must notify once");

            cx.update(|cx| {
                stage.update(cx, |s, cx| s.set_ambient_paused(true, cx));
            });
            assert_eq!(notify_count.get(), 1, "idempotent true must not notify");

            cx.update(|cx| {
                stage.update(cx, |s, cx| s.set_ambient_paused(false, cx));
                assert!(!stage.read(cx).is_ambient_paused());
            });
            assert_eq!(notify_count.get(), 2, "changing back to false must notify once");

            cx.update(|cx| {
                cx.quit();
            });
        })
        .detach();
    });
}

#[test]
fn background_stage_prewarm_populates_cache_without_overwriting_active_image() {
    let temp_dir = create_temp_dir("prewarm_bg");
    let png_a = temp_dir.join("a.png");
    let png_b = temp_dir.join("b.png");
    let png_c = temp_dir.join("c.png");
    let missing = temp_dir.join("missing.png");
    write_solid_png(&png_a, 8, 8, [255, 0, 0, 255]);
    write_solid_png(&png_b, 8, 8, [0, 255, 0, 255]);
    write_solid_png(&png_c, 8, 8, [0, 0, 255, 255]);
    let path_a = png_a.to_string_lossy().to_string();
    let path_b = png_b.to_string_lossy().to_string();
    let path_c = png_c.to_string_lossy().to_string();
    let path_missing = missing.to_string_lossy().to_string();

    let app = gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);
        let stage_async = stage.clone();

        cx.spawn(async move |cx| {
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_a.clone()), cx);
                });
            });

            for _ in 0..30 {
                let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            let handle_a = cx.update(|cx| {
                let handle = stage_async.read(cx).current_image().expect("A decoded");
                stage_async.update(cx, |s, cx| {
                    s.prewarm_background_images(
                        vec![
                            path_a.clone(),
                            path_b.clone(),
                            path_c.clone(),
                            path_missing.clone(),
                        ],
                        cx,
                    );
                });
                handle
            });

            for _ in 0..50 {
                let prewarmed = cx.update(|cx| {
                    let s = stage_async.read(cx);
                    s.image_for_path(&path_b).is_some() && s.image_for_path(&path_c).is_some()
                });
                if prewarmed {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            cx.update(|cx| {
                let s = stage_async.read(cx);
                assert_eq!(s.image_path(), Some(path_a.as_str()));
                let cur = s.current_image().expect("A still active");
                assert!(
                    Arc::ptr_eq(&cur, &handle_a),
                    "prewarming must not overwrite active_image"
                );
                assert!(s.image_for_path(&path_b).is_some(), "B must be prewarmed");
                assert!(s.image_for_path(&path_c).is_some(), "C must be prewarmed");
                assert!(s.image_for_path(&path_missing).is_none());

                // Switching to B must now be a synchronous cache hit.
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_b.clone()), cx);
                    assert!(
                        s.has_active_image(),
                        "prewarmed B must activate synchronously without async decode"
                    );
                });
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn background_stage_retries_decode_when_missing_file_appears_at_same_path() {
    let temp_dir = create_temp_dir("retry_missing_file");
    let png_later = temp_dir.join("later.png");
    let path_later = png_later.to_string_lossy().to_string();

    let app = gpui_platform::headless()
        .with_assets(DolphinAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);
        let stage_async = stage.clone();

        cx.spawn(async move |cx| {
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_later.clone()), cx);
                    assert!(!s.has_active_image());
                });
            });

            write_solid_png(&png_later, 8, 8, [32, 160, 220, 255]);

            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_image(Some(path_later.clone()), cx);
                });
            });

            for _ in 0..30 {
                let ready = cx.update(|cx| stage_async.read(cx).has_active_image());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            cx.update(|cx| {
                assert!(
                    stage_async.read(cx).has_active_image(),
                    "calling set_background_image with the same path once the file appears must decode it"
                );
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}
