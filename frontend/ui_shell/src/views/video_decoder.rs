//! Minimal ffmpeg sidecar decoder for looping background videos into GPUI BGRA frames.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;

use gpui::RenderImage;
use sha2::{Digest, Sha256};

const EMBEDDED_FFMPEG_ZST: &[u8] = include_bytes!("../../../../assets/bin/ffmpeg-linux-x86_64.zst");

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

/// Resolves a local `ffmpeg` binary path without consulting host `$PATH`:
/// 1. `<exe_dir>/ffmpeg`
/// 2. `<exe_dir>/bin/ffmpeg`
/// 3. `<data_dir>/tools/ffmpeg`
pub fn resolve_ffmpeg_binary(
    exe_dir: Option<&Path>,
    data_dir: Option<&Path>,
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

    None
}

fn embedded_ffmpeg_tag() -> String {
    let digest = Sha256::digest(EMBEDDED_FFMPEG_ZST);
    let mut tag = String::with_capacity(8);
    for byte in &digest[..4] {
        let _ = write!(&mut tag, "{byte:02x}");
    }
    tag
}

/// Ensures the embedded minimal `ffmpeg` binary is extracted into `tools_dir`
/// with executable permissions and returns its path.
pub fn ensure_embedded_ffmpeg(tools_dir: &Path) -> Result<PathBuf, String> {
    let tag = embedded_ffmpeg_tag();
    let target = tools_dir.join(format!("ffmpeg-{tag}"));
    if target.is_file() {
        return Ok(target);
    }

    std::fs::create_dir_all(tools_dir)
        .map_err(|err| format!("failed to create tools directory: {err}"))?;

    let tmp_path = tools_dir.join(format!(".ffmpeg-{tag}.{}.tmp", std::process::id()));
    let mut tmp_file = File::create(&tmp_path)
        .map_err(|err| format!("failed to create temp ffmpeg file: {err}"))?;

    if let Err(err) = zstd::stream::copy_decode(EMBEDDED_FFMPEG_ZST, &mut tmp_file) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("failed to decompress embedded ffmpeg: {err}"));
    }

    drop(tmp_file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(err) =
            std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755))
        {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!("failed to chmod embedded ffmpeg: {err}"));
        }
    }

    match std::fs::rename(&tmp_path, &target) {
        Ok(()) => Ok(target),
        Err(err) => {
            let _ = std::fs::remove_file(&tmp_path);
            if target.is_file() {
                Ok(target)
            } else {
                Err(format!("failed to install embedded ffmpeg: {err}"))
            }
        }
    }
}

/// Resolves a bundled local `ffmpeg` binary or extracts the embedded minimal `ffmpeg`
/// into `<XDG_DATA_HOME>/hyperx-launcher/tools/` (never falling back to host `$PATH`).
pub fn find_ffmpeg_binary() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let data_dir = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
        })
        .map(|base| base.join("hyperx-launcher"));

    if let Some(bundled) = resolve_ffmpeg_binary(exe_dir.as_deref(), data_dir.as_deref()) {
        return Some(bundled);
    }

    let tools_dir = data_dir
        .map(|base| base.join("tools"))
        .unwrap_or_else(|| std::env::temp_dir().join("hyperx-launcher-tools"));
    ensure_embedded_ffmpeg(&tools_dir).ok()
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
