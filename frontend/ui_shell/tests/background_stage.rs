//! Unit and GPUI headless tests for `BackgroundStage` and `video_decoder`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AppContext, QuitMode};
use hyperx_domain::BackgroundMediaMode;
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_shell::assets::{BackgroundCache, HyperxAssetSource};
use hyperx_ui_shell::views::background_stage::BackgroundStage;
use hyperx_ui_shell::views::video_decoder::resolve_ffmpeg_binary;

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
fn resolve_ffmpeg_binary_respects_precedence_order() {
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

    std::fs::write(&p_path, b"path").unwrap();
    assert_eq!(
        resolve_ffmpeg_binary(
            Some(&exe_dir),
            Some(&data_dir),
            Some(path_dir.to_str().unwrap())
        ),
        Some(p_path.clone())
    );

    std::fs::write(&p_tools, b"tools").unwrap();
    assert_eq!(
        resolve_ffmpeg_binary(
            Some(&exe_dir),
            Some(&data_dir),
            Some(path_dir.to_str().unwrap())
        ),
        Some(p_tools.clone())
    );

    std::fs::write(&p_exe_bin, b"exe_bin").unwrap();
    assert_eq!(
        resolve_ffmpeg_binary(
            Some(&exe_dir),
            Some(&data_dir),
            Some(path_dir.to_str().unwrap())
        ),
        Some(p_exe_bin.clone())
    );

    std::fs::write(&p_exe, b"exe").unwrap();
    assert_eq!(
        resolve_ffmpeg_binary(
            Some(&exe_dir),
            Some(&data_dir),
            Some(path_dir.to_str().unwrap())
        ),
        Some(p_exe)
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn background_stage_loads_disk_image_and_falls_back_when_video_missing() {
    let temp_dir = create_temp_dir("disk_bg");
    let img_path = temp_dir.join("bg.png");

    // Generate a valid 2x2 RGBA PNG on disk
    let mut img = image::RgbaImage::new(2, 2);
    for pixel in img.pixels_mut() {
        *pixel = image::Rgba([25, 110, 220, 255]);
    }
    img.save(&img_path).expect("save test png");

    let img_path_str = img_path.to_string_lossy().to_string();
    let missing_video = temp_dir.join("nonexistent.webm").to_string_lossy().to_string();
    let cache = Arc::new(Mutex::new(BackgroundCache::new(4)));
    let cache_check = Arc::clone(&cache);

    let app = gpui_platform::headless()
        .with_assets(HyperxAssetSource)
        .with_quit_mode(QuitMode::Explicit);
    app.run(move |cx| {
        cx.set_global(DesignTokens::default());
        let stage = cx.new(|cx| BackgroundStage::new(Arc::clone(&cache), None, cx));

        stage.update(cx, |s, cx| {
            s.set_background_media(
                img_path_str.clone(),
                Some(missing_video.clone()),
                BackgroundMediaMode::Video,
                cx,
            );
        });

        let stage_check = stage.clone();
        cx.spawn(async move |cx| {
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while std::time::Instant::now() < deadline {
                if cache_check.lock().unwrap().contains(&img_path_str) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
            }

            cx.update(|cx| {
                stage_check.read_with(cx, |s, _| {
                    assert_eq!(s.current_path(), img_path_str);
                    assert_eq!(s.media_mode(), BackgroundMediaMode::Video);
                    assert!(
                        !s.has_video_frame(),
                        "missing video must fall back cleanly to static image"
                    );
                    assert!(
                        s.has_cached_image(),
                        "disk PNG must be decoded and cached"
                    );
                });
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}
