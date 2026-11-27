//! Unit and GPUI headless tests for `BackgroundStage` and `video_decoder`.

use gpui::{AppContext, QuitMode};
use hyperx_components::tokens::DesignTokens;
use hyperx_ui::assets::HyperxAssetSource;
use hyperx_ui::home_stage::background_stage::BackgroundStage;
use hyperx_video_decoder::{ensure_embedded_ffmpeg, resolve_ffmpeg_binary};

fn create_temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hyperx_bg_stage_test_{}_{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn resolve_ffmpeg_binary_ignores_host_path_and_respects_local_precedence() {
    let root = create_temp_dir("ffmpeg_prio");
    let exe_dir = root.join("exe");
    let exe_bin_dir = exe_dir.join("bin");
    let data_dir = root.join("data");
    let tools_dir = data_dir.join("tools");
    let path_dir = root.join("usr_bin");

    std::fs::create_dir_all(&exe_bin_dir).unwrap();
    std::fs::create_dir_all(&tools_dir).unwrap();
    std::fs::create_dir_all(&path_dir).unwrap();

    let p_path = path_dir.join("ffmpeg");
    let p_tools = tools_dir.join("ffmpeg");
    let p_exe_bin = exe_bin_dir.join("ffmpeg");
    let p_exe = exe_dir.join("ffmpeg");

    // Host $PATH must never be used.
    std::fs::write(&p_path, b"path").unwrap();
    assert_eq!(
        resolve_ffmpeg_binary(Some(&exe_dir), Some(&data_dir)),
        None
    );

    std::fs::write(&p_tools, b"tools").unwrap();
    assert_eq!(
        resolve_ffmpeg_binary(Some(&exe_dir), Some(&data_dir)),
        Some(p_tools.clone())
    );

    std::fs::write(&p_exe_bin, b"exe_bin").unwrap();
    assert_eq!(
        resolve_ffmpeg_binary(Some(&exe_dir), Some(&data_dir)),
        Some(p_exe_bin.clone())
    );

    std::fs::write(&p_exe, b"exe").unwrap();
    assert_eq!(
        resolve_ffmpeg_binary(Some(&exe_dir), Some(&data_dir)),
        Some(p_exe)
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn embedded_ffmpeg_extracts_atomically_reuses_and_runs() {
    use std::os::unix::fs::PermissionsExt;

    let root = create_temp_dir("ffmpeg_embed");
    let tools_dir = root.join("tools");

    let first_path = ensure_embedded_ffmpeg(&tools_dir).expect("extract embedded ffmpeg");
    assert!(first_path.is_file(), "extracted ffmpeg must exist");
    let file_name = first_path.file_name().unwrap().to_string_lossy();
    assert!(
        file_name.starts_with("ffmpeg-"),
        "extracted binary must be versioned by hash: {file_name}"
    );
    let mode = std::fs::metadata(&first_path).unwrap().permissions().mode();
    assert_ne!(mode & 0o111, 0, "extracted ffmpeg must be executable");

    let second_path = ensure_embedded_ffmpeg(&tools_dir).expect("reuse embedded ffmpeg");
    assert_eq!(first_path, second_path);

    let output = std::process::Command::new(&first_path)
        .arg("-version")
        .output()
        .expect("run embedded ffmpeg -version");
    assert!(output.status.success(), "embedded ffmpeg -version must succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("ffmpeg version"), "unexpected -version output: {stdout}");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn background_stage_pure_video_handles_missing_video_without_glitch_transition() {
    let temp_dir = create_temp_dir("pure_video_bg");
    let missing_video = temp_dir.join("nonexistent.webm").to_string_lossy().to_string();

    let app = gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(BackgroundStage::new);

        let initial_transition_id = stage.read(cx).transition_id();
        stage.update(cx, |s, cx| {
            s.set_background_video(Some(missing_video.clone()), cx);
        });

        let stage_check = stage.clone();
        cx.spawn(async move |cx| {
            cx.update(|cx| {
                stage_check.read_with(cx, |s, _| {
                    assert_eq!(s.video_path(), Some(missing_video.as_str()));
                    assert!(
                        !s.has_video_frame(),
                        "missing video must leave video_frame None (renders clean gradient)"
                    );
                    assert!(
                        !s.has_previous_frame(),
                        "missing video must not hold a stale previous_frame"
                    );
                    assert_eq!(
                        s.transition_id(),
                        initial_transition_id,
                        "transition_id must not advance until an actual video frame is ready"
                    );
                });
                assert!(!stage_check.read(cx).is_paused());
                stage_check.update(cx, |s, cx| s.set_paused(true, cx));
                assert!(stage_check.read(cx).is_paused());
                assert!(!stage_check.read(cx).has_previous_frame());
                stage_check.update(cx, |s, cx| s.set_paused(false, cx));
                assert!(!stage_check.read(cx).is_paused());
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn game_focus_controller_transitions() {
    use hyperx_domain::RunningState;
    use hyperx_game_focus::{
        GameFocusController, is_game_focus_active, should_pause_background_video,
        should_pause_clock_ticks,
    };

    assert!(!is_game_focus_active(RunningState::Idle));
    assert!(is_game_focus_active(RunningState::Preparing));
    assert!(should_pause_background_video(RunningState::Launching));
    assert!(should_pause_clock_ticks(RunningState::Running));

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
fn background_stage_decodes_single_static_poster_when_paused_and_uncached() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use hyperx_ui::home_stage::video_surface::VideoFrameSource;

    struct CountingTestSource {
        calls: Arc<AtomicUsize>,
    }

    impl VideoFrameSource for CountingTestSource {
        fn next_frame(&mut self) -> Result<Option<Arc<gpui::RenderImage>>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let px = image::RgbaImage::from_pixel(2, 2, image::Rgba([32, 128, 255, 255]));
            Ok(Some(Arc::new(gpui::RenderImage::new(vec![
                image::Frame::new(px),
            ]))))
        }
    }

    let temp_dir = create_temp_dir("paused_poster");
    let video_a = temp_dir.join("game_a.webm");
    let video_b = temp_dir.join("game_b.webm");
    std::fs::write(&video_a, b"dummy video a").unwrap();
    std::fs::write(&video_b, b"dummy video b").unwrap();
    let video_a_str = video_a.to_string_lossy().to_string();
    let video_b_str = video_b.to_string_lossy().to_string();

    let calls_a = Arc::new(AtomicUsize::new(0));
    let calls_b = Arc::new(AtomicUsize::new(0));
    let calls_a_factory = Arc::clone(&calls_a);
    let calls_b_factory = Arc::clone(&calls_b);
    let video_b_match = video_b_str.clone();

    let app = gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(|cx| {
            let mut st = BackgroundStage::new(cx);
            st.set_frame_source_factory(Arc::new(move |path| {
                let calls = if path.to_string_lossy() == video_b_match {
                    Arc::clone(&calls_b_factory)
                } else {
                    Arc::clone(&calls_a_factory)
                };
                Ok(Box::new(CountingTestSource { calls }))
            }));
            st
        });

        let stage_async = stage.clone();
        let va = video_a_str.clone();
        let vb = video_b_str.clone();
        let calls_a_check = Arc::clone(&calls_a);
        let calls_b_check = Arc::clone(&calls_b);

        cx.spawn(async move |cx| {
            // Case 1: Set paused BEFORE background video arrives (Show Launcher mid-game)
            let t0 = cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    let t0 = s.transition_id();
                    s.set_paused(true, cx);
                    s.set_background_video(Some(va.clone()), cx);
                    t0
                })
            });

            for _ in 0..25 {
                let ready = cx.update(|cx| stage_async.read(cx).has_video_frame());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(15)).await;
            }
            cx.background_executor().timer(Duration::from_millis(30)).await;

            cx.update(|cx| {
                stage_async.read_with(cx, |s, _| {
                    assert!(s.is_paused(), "GameFocus paused flag must stay true");
                    assert!(
                        s.has_video_frame(),
                        "paused BackgroundStage must decode 1 static poster frame when uncached"
                    );
                    assert!(
                        s.transition_id() > t0,
                        "transition_id must advance once the poster frame renders"
                    );
                });
            });
            assert_eq!(
                calls_a_check.load(Ordering::SeqCst),
                1,
                "poster-only fetch for game A must stop after 1 frame and drop decoder immediately"
            );

            // Case 2: Race condition — set_background_video right before set_paused(true) in same turn
            let t1 = cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_paused(false, cx);
                    let t1 = s.transition_id();
                    s.set_background_video(Some(vb.clone()), cx);
                    s.set_paused(true, cx);
                    t1
                })
            });

            for _ in 0..25 {
                let ready = cx.update(|cx| stage_async.read(cx).has_video_frame());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(15)).await;
            }
            cx.background_executor().timer(Duration::from_millis(30)).await;

            cx.update(|cx| {
                stage_async.read_with(cx, |s, _| {
                    assert!(s.is_paused());
                    assert!(
                        s.has_video_frame(),
                        "racing set_paused(true) right after set_background_video must still show static poster"
                    );
                    assert!(s.transition_id() > t1);
                });
                cx.quit();
            });
            assert_eq!(
                calls_b_check.load(Ordering::SeqCst),
                1,
                "game B racing poster fetch must decode exactly 1 frame and stop"
            );
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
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
fn background_stage_does_not_leak_frames_when_occluded_without_render() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use hyperx_ui::home_stage::video_surface::VideoFrameSource;

    struct UnlimitedTestSource {
        calls: Arc<AtomicUsize>,
    }

    impl VideoFrameSource for UnlimitedTestSource {
        fn next_frame(&mut self) -> Result<Option<Arc<gpui::RenderImage>>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let px = image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]));
            Ok(Some(Arc::new(gpui::RenderImage::new(vec![
                image::Frame::new(px),
            ]))))
        }
    }

    let temp_dir = create_temp_dir("occluded_no_leak");
    let video = temp_dir.join("loop.mp4");
    std::fs::write(&video, b"dummy video").unwrap();
    let video_str = video.to_string_lossy().to_string();

    let calls = Arc::new(AtomicUsize::new(0));
    let calls_factory = Arc::clone(&calls);

    let app = gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(|cx| {
            let mut st = BackgroundStage::new(cx);
            st.set_frame_source_factory(Arc::new(move |_| {
                Ok(Box::new(UnlimitedTestSource {
                    calls: Arc::clone(&calls_factory),
                }))
            }));
            st
        });

        let stage_async = stage.clone();
        let calls_check = Arc::clone(&calls);
        cx.spawn(async move |cx| {
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_video(Some(video_str.clone()), cx);
                });
            });

            // Wait ~180ms without ever invoking `render()` (simulates occluded Wayland window)
            cx.background_executor().timer(Duration::from_millis(180)).await;

            cx.update(|cx| {
                stage_async.read_with(cx, |s, _| {
                    assert!(s.has_video_frame(), "first frame must be decoded");
                    assert_eq!(
                        s.retired_frames_len(),
                        0,
                        "unrendered frames must never accumulate in retired_frames"
                    );
                });
                assert!(
                    calls_check.load(Ordering::SeqCst) <= 5,
                    "decoder must pause via render backpressure (bounded by 2-frame pre-decode buffer) when window is occluded"
                );
                // Cleanly stop the background loop before quitting
                stage_async.update(cx, |s, cx| s.set_paused(true, cx));
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}


#[test]
fn background_stage_decodes_static_png_without_spawning_ffmpeg() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let temp_dir = std::env::temp_dir().join(format!(
        "hx_bg_static_img_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let img_path = temp_dir.join("background_image.png");
    let png_bytes: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    std::fs::write(&img_path, png_bytes).unwrap();

    let factory_calls = Arc::new(AtomicUsize::new(0));
    let factory_calls_clone = Arc::clone(&factory_calls);
    let img_path_str = img_path.to_string_lossy().into_owned();

    gpui_platform::application().run(move |cx| {
        let stage = cx.new(|cx| {
            let mut s = BackgroundStage::new(cx);
            s.set_frame_source_factory(Arc::new(move |_| {
                factory_calls_clone.fetch_add(1, Ordering::SeqCst);
                Err("ffmpeg must not be spawned for static images".into())
            }));
            s
        });

        stage.update(cx, |s, cx| {
            s.set_background_video(Some(img_path_str.clone()), cx);
        });

        let stage_async = stage.clone();
        let calls_check = Arc::clone(&factory_calls);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(80)).await;
            cx.update(|cx| {
                stage_async.read_with(cx, |s, _| {
                    assert!(s.has_video_frame(), "static image must decode into video_frame");
                });
                assert_eq!(
                    calls_check.load(Ordering::SeqCst),
                    0,
                    "frame_source_factory (ffmpeg) must not be called for static images"
                );
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn background_stage_presents_rapid_frames_without_50ms_polling_stall() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};
    use gpui::{Context, IntoElement, Render, Window};
    use hyperx_ui::home_stage::video_surface::VideoFrameSource;

    struct FiveFrameSource {
        frames: Vec<Arc<gpui::RenderImage>>,
        idx: usize,
    }

    impl VideoFrameSource for FiveFrameSource {
        fn next_frame(&mut self) -> Result<Option<Arc<gpui::RenderImage>>, String> {
            if self.idx >= self.frames.len() {
                // Hold stream open briefly so the stage doesn't clear video_frame on EOF.
                std::thread::sleep(Duration::from_millis(300));
                return Ok(None);
            }
            let frame = Arc::clone(&self.frames[self.idx]);
            self.idx += 1;
            Ok(Some(frame))
        }
    }

    struct TestHost {
        stage: gpui::Entity<BackgroundStage>,
        renders: Arc<AtomicUsize>,
    }

    impl Render for TestHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.renders.fetch_add(1, Ordering::SeqCst);
            self.stage.clone()
        }
    }

    let temp_dir = create_temp_dir("rapid_frames");
    let video = temp_dir.join("fast.mp4");
    std::fs::write(&video, b"dummy fast video").unwrap();
    let video_str = video.to_string_lossy().to_string();

    let frames: Vec<Arc<gpui::RenderImage>> = (0..5)
        .map(|i| {
            let px = image::RgbaImage::from_pixel(2, 2, image::Rgba([64 + i * 20, 192, 255, 255]));
            Arc::new(gpui::RenderImage::new(vec![image::Frame::new(px)]))
        })
        .collect();
    let fifth_frame = Arc::clone(&frames[4]);
    let frames_for_factory = frames.clone();
    let renders = Arc::new(AtomicUsize::new(0));

    let app = gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(|cx| {
            let mut st = BackgroundStage::new(cx);
            st.set_frame_source_factory(Arc::new(move |_| {
                Ok(Box::new(FiveFrameSource {
                    frames: frames_for_factory.clone(),
                    idx: 0,
                }))
            }));
            st
        });

        let renders_host = Arc::clone(&renders);
        let stage_for_host = stage.clone();
        let window = cx
            .open_window(Default::default(), move |_window, cx| {
                cx.new(|cx| {
                    cx.observe(&stage_for_host, |_, _, cx| cx.notify()).detach();
                    TestHost {
                        stage: stage_for_host,
                        renders: renders_host,
                    }
                })
            })
            .expect("open headless window");

        let start = Instant::now();
        stage.update(cx, |s, cx| {
            s.set_background_video(Some(video_str.clone()), cx);
        });

        let stage_async = stage.clone();
        let renders_check = Arc::clone(&renders);
        let any_window: gpui::AnyWindowHandle = window.into();
        cx.spawn(async move |cx| {
            let mut elapsed = Duration::ZERO;
            let mut reached_fifth = false;
            for _ in 0..40 {
                cx.background_executor().timer(Duration::from_millis(5)).await;
                let is_fifth = cx.update(|cx| {
                    let arena = cx
                        .update_window(any_window, |_, win, app| win.draw(app))
                        .expect("headless draw succeeds");
                    arena.clear(cx);
                    stage_async
                        .read(cx)
                        .current_frame()
                        .is_some_and(|f| Arc::ptr_eq(&f, &fifth_frame))
                });
                if is_fifth {
                    elapsed = start.elapsed();
                    reached_fifth = true;
                    break;
                }
            }
            assert!(reached_fifth, "stage.current_frame() must reach the 5th distinct frame");
            assert!(
                renders_check.load(Ordering::SeqCst) >= 5,
                "at least 5 renders must occur to present all 5 frames (got {})",
                renders_check.load(Ordering::SeqCst)
            );
            assert!(
                elapsed < Duration::from_millis(200),
                "5 frames must be presented in well under 200ms without 50ms polling stall (took {elapsed:?})"
            );
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| s.set_paused(true, cx));
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn background_stage_auto_clears_previous_frame_after_crossfade() {
    use std::sync::Arc;
    use std::time::Duration;
    use hyperx_ui::home_stage::video_surface::VideoFrameSource;

    struct SingleFrameSource;

    impl VideoFrameSource for SingleFrameSource {
        fn next_frame(&mut self) -> Result<Option<Arc<gpui::RenderImage>>, String> {
            let px = image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 100, 50, 255]));
            Ok(Some(Arc::new(gpui::RenderImage::new(vec![
                image::Frame::new(px),
            ]))))
        }
    }

    let temp_dir = create_temp_dir("auto_clear_prev");
    let video_a = temp_dir.join("a.mp4");
    let video_b = temp_dir.join("b.mp4");
    std::fs::write(&video_a, b"dummy a").unwrap();
    std::fs::write(&video_b, b"dummy b").unwrap();
    let video_a_str = video_a.to_string_lossy().to_string();
    let video_b_str = video_b.to_string_lossy().to_string();

    let app = gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(|cx| {
            let mut st = BackgroundStage::new(cx);
            st.set_frame_source_factory(Arc::new(|_| Ok(Box::new(SingleFrameSource))));
            st
        });

        let stage_async = stage.clone();
        cx.spawn(async move |cx| {
            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_video(Some(video_a_str.clone()), cx);
                });
            });

            for _ in 0..25 {
                let ready = cx.update(|cx| stage_async.read(cx).has_video_frame());
                if ready {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }

            cx.update(|cx| {
                stage_async.update(cx, |s, cx| {
                    s.set_background_video(Some(video_b_str.clone()), cx);
                    assert!(
                        s.has_previous_frame(),
                        "has_previous_frame() must be true right after switching from video A to video B"
                    );
                });
            });

            // Wait for 520ms crossfade + 40ms buffer (~620ms total).
            cx.background_executor().timer(Duration::from_millis(620)).await;

            cx.update(|cx| {
                assert!(
                    !stage_async.read(cx).has_previous_frame(),
                    "has_previous_frame() must become false after crossfade cleanup timer fires"
                );
                // Switch back to cached video A (ApplyCachedPoster path).
                stage_async.update(cx, |s, cx| {
                    s.set_background_video(Some(video_a_str.clone()), cx);
                    assert!(
                        s.has_previous_frame(),
                        "has_previous_frame() must be true right after switching back to cached video A"
                    );
                });
            });

            cx.background_executor().timer(Duration::from_millis(620)).await;

            cx.update(|cx| {
                assert!(
                    !stage_async.read(cx).has_previous_frame(),
                    "has_previous_frame() must become false after cached ApplyCachedPoster crossfade cleanup timer fires"
                );
                stage_async.update(cx, |s, cx| s.set_paused(true, cx));
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}
