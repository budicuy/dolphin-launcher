//! Minimal ffmpeg sidecar decoder for looping background videos into GPUI BGRA frames.

use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;

use gpui::RenderImage;

/// Fixed output width for decoded background video frames.
pub const VIDEO_FRAME_WIDTH: u32 = 1920;
/// Fixed output height for decoded background video frames.
pub const VIDEO_FRAME_HEIGHT: u32 = 1080;
/// Target playback frame rate for background video loops.
pub const VIDEO_FRAME_FPS: u32 = 24;

/// Trait abstracting a frame-by-frame video decoder for background rendering and testing.
pub trait VideoFrameSource: Send + 'static {
    /// Decodes and returns the next BGRA frame, or `Ok(None)` when the stream ends.
    fn next_frame(&mut self) -> Result<Option<Arc<RenderImage>>, String>;
}

/// Resolves the `ffmpeg` binary path using HyperX Launcher's precedence order:
/// 1. `<exe_dir>/ffmpeg`
/// 2. `<exe_dir>/bin/ffmpeg`
/// 3. `<data_dir>/tools/ffmpeg`
/// 4. `$PATH/ffmpeg`
pub fn resolve_ffmpeg_binary(
    exe_dir: Option<&Path>,
    data_dir: Option<&Path>,
    path_env: Option<&str>,
) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        let direct = dir.join("ffmpeg");
        if direct.is_file() {
            return Some(direct);
        }
        let in_bin = dir.join("bin").join("ffmpeg");
        if in_bin.is_file() {
            return Some(in_bin);
        }
    }

    if let Some(data) = data_dir {
        let in_tools = data.join("tools").join("ffmpeg");
        if in_tools.is_file() {
            return Some(in_tools);
        }
    }

    if let Some(path_str) = path_env {
        for entry in std::env::split_paths(path_str) {
            let candidate = entry.join("ffmpeg");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Convenience helper resolving `ffmpeg` from the current executable directory,
/// XDG data directory, and `PATH` environment variable.
pub fn find_ffmpeg_binary() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let data_dir = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
        })
        .map(|base| base.join("hyperx-launcher"));
    let path_env = std::env::var("PATH").ok();
    resolve_ffmpeg_binary(exe_dir.as_deref(), data_dir.as_deref(), path_env.as_deref())
}

/// Sidecar `ffmpeg` process streaming looped raw BGRA frames over stdout.
pub struct FfmpegSidecarDecoder {
    child: Option<Child>,
    stdout: BufReader<ChildStdout>,
    width: u32,
    height: u32,
    byte_len: usize,
}

impl FfmpegSidecarDecoder {
    /// Spawns a looped `ffmpeg` decoder outputting `1920x1080` 24fps BGRA frames.
    pub fn spawn(ffmpeg_bin: &Path, video_path: &Path) -> Result<Self, String> {
        let vf_filter = format!(
            "scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},fps={}",
            VIDEO_FRAME_WIDTH,
            VIDEO_FRAME_HEIGHT,
            VIDEO_FRAME_WIDTH,
            VIDEO_FRAME_HEIGHT,
            VIDEO_FRAME_FPS
        );

        let mut child = Command::new(ffmpeg_bin)
            .arg("-nostdin")
            .arg("-loglevel")
            .arg("error")
            .arg("-stream_loop")
            .arg("-1")
            .arg("-i")
            .arg(video_path)
            .arg("-vf")
            .arg(&vf_filter)
            .arg("-f")
            .arg("rawvideo")
            .arg("-pix_fmt")
            .arg("bgra")
            .arg("-")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("failed to spawn ffmpeg sidecar: {err}"))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "ffmpeg sidecar stdout unavailable".to_string())?;
        let byte_len = (VIDEO_FRAME_WIDTH as usize) * (VIDEO_FRAME_HEIGHT as usize) * 4;

        Ok(Self {
            child: Some(child),
            stdout: BufReader::with_capacity(byte_len, stdout),
            width: VIDEO_FRAME_WIDTH,
            height: VIDEO_FRAME_HEIGHT,
            byte_len,
        })
    }
}

impl VideoFrameSource for FfmpegSidecarDecoder {
    fn next_frame(&mut self) -> Result<Option<Arc<RenderImage>>, String> {
        let mut frame_buf = vec![0u8; self.byte_len];
        match self.stdout.read_exact(&mut frame_buf) {
            Ok(()) => {
                let pixel_buffer =
                    image::RgbaImage::from_raw(self.width, self.height, frame_buf)
                        .ok_or_else(|| "invalid video frame dimensions".to_string())?;
                let frame = image::Frame::new(pixel_buffer);
                Ok(Some(Arc::new(RenderImage::new(vec![frame]))))
            }
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
            Err(err) => Err(format!("ffmpeg frame read error: {err}")),
        }
    }
}

impl Drop for FfmpegSidecarDecoder {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}
