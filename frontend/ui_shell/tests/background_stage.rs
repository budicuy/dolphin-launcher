//! Unit and GPUI headless tests for `BackgroundStage` and `video_decoder`.

use gpui::{AppContext, QuitMode};
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_shell::assets::HyperxAssetSource;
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
                cx.quit();
            });
        })
        .detach();
    });

    let _ = std::fs::remove_dir_all(&temp_dir);
}
