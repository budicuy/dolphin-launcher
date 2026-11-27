//! Minimal ffmpeg sidecar decoder for looping background videos into raw BGRA frames.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

const EMBEDDED_FFMPEG_ZST: &[u8] = include_bytes!("../../../assets/bin/ffmpeg-linux-x86_64.zst");

/// Fixed output width for decoded background video frames.
pub const VIDEO_FRAME_WIDTH: u32 = 1920;
/// Fixed output height for decoded background video frames.
pub const VIDEO_FRAME_HEIGHT: u32 = 1080;

/// Raw decoded BGRA pixel buffer returned by [`VideoFrameSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawBgraFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RawBgraFrame {
    /// Returns expected byte length (`width * height * 4`) if it does not overflow `usize`.
    pub fn expected_byte_len(width: u32, height: u32) -> Option<usize> {
        (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
    }

    /// Validates dimensions and byte length and wraps raw BGRA pixels into [`RawBgraFrame`].
    pub fn from_bgra_bytes(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, String> {
        let expected = Self::expected_byte_len(width, height)
            .ok_or_else(|| "video frame dimensions overflow".to_string())?;
        if width == 0 || height == 0 || pixels.len() != expected {
            return Err(format!(
                "invalid BGRA frame dimensions {width}x{height} for {} bytes",
                pixels.len()
            ));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }
}

/// Cloneable, thread-safe handle to immediately terminate the sidecar `ffmpeg` process.
#[derive(Clone, Default)]
pub struct FfmpegKillHandle {
    child: Arc<Mutex<Option<Child>>>,
}

impl FfmpegKillHandle {
    /// Terminates the sidecar `ffmpeg` process immediately if still running,
    /// and spawns a lightweight reaper thread to wait on it.
    pub fn kill_now(&self) {
        let mut guard = self
            .child
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

/// Trait abstracting a frame-by-frame video decoder for background rendering and testing.
pub trait VideoFrameSource: Send + 'static {
    /// Decodes and returns the next BGRA frame, or `Ok(None)` when the stream ends.
    fn next_frame(&mut self) -> Result<Option<RawBgraFrame>, String>;

    /// Returns an optional handle to immediately kill the underlying decoder process.
    fn kill_handle(&self) -> Option<FfmpegKillHandle> {
        None
    }
}

/// Reads a single raw BGRA frame of `width x height` from `reader`.
/// Returns `Ok(None)` cleanly when EOF occurs at a frame boundary.
pub fn read_raw_bgra_frame<R: Read>(
    reader: &mut R,
    width: u32,
    height: u32,
) -> Result<Option<RawBgraFrame>, String> {
    let byte_len = RawBgraFrame::expected_byte_len(width, height)
        .filter(|&len| width > 0 && height > 0 && len > 0)
        .ok_or_else(|| format!("invalid video frame dimensions {width}x{height}"))?;

    let mut frame_buf = vec![0u8; byte_len];
    let mut read_so_far = 0;
    while read_so_far < byte_len {
        match reader.read(&mut frame_buf[read_so_far..]) {
            Ok(0) => {
                if read_so_far == 0 {
                    return Ok(None);
                }
                return Err(format!(
                    "ffmpeg frame read error: truncated frame ({read_so_far}/{byte_len} bytes)"
                ));
            }
            Ok(n) => read_so_far += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(format!("ffmpeg frame read error: {err}")),
        }
    }

    RawBgraFrame::from_bgra_bytes(width, height, frame_buf).map(Some)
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

/// Builds the `ffmpeg` CLI arguments for 1080p native-FPS looped BGRA decoding.
pub fn build_ffmpeg_args(video_path: &Path) -> Vec<OsString> {
    let vf_filter = format!(
        "scale={}:{}:force_original_aspect_ratio=increase:flags=fast_bilinear,crop={}:{}",
        VIDEO_FRAME_WIDTH, VIDEO_FRAME_HEIGHT, VIDEO_FRAME_WIDTH, VIDEO_FRAME_HEIGHT
    );
    vec![
        OsString::from("-nostdin"),
        OsString::from("-loglevel"),
        OsString::from("error"),
        OsString::from("-threads"),
        OsString::from("4"),
        OsString::from("-re"),
        OsString::from("-stream_loop"),
        OsString::from("-1"),
        OsString::from("-i"),
        video_path.as_os_str().to_os_string(),
        OsString::from("-vf"),
        OsString::from(vf_filter),
        OsString::from("-f"),
        OsString::from("rawvideo"),
        OsString::from("-pix_fmt"),
        OsString::from("bgra"),
        OsString::from("-"),
    ]
}

/// Sidecar `ffmpeg` process streaming looped raw BGRA frames over stdout.
pub struct FfmpegSidecarDecoder {
    child: Arc<Mutex<Option<Child>>>,
    stdout: BufReader<ChildStdout>,
    width: u32,
    height: u32,
}

impl FfmpegSidecarDecoder {
    /// Spawns a looped `ffmpeg` decoder outputting `1920x1080` BGRA frames at native frame rate.
    pub fn spawn(ffmpeg_bin: &Path, video_path: &Path) -> Result<Self, String> {
        let mut child = Command::new(ffmpeg_bin)
            .args(build_ffmpeg_args(video_path))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("failed to spawn ffmpeg sidecar: {err}"))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "ffmpeg sidecar stdout unavailable".to_string())?;
        let byte_len = RawBgraFrame::expected_byte_len(VIDEO_FRAME_WIDTH, VIDEO_FRAME_HEIGHT)
            .ok_or_else(|| "video frame dimensions overflow".to_string())?;

        Ok(Self {
            child: Arc::new(Mutex::new(Some(child))),
            stdout: BufReader::with_capacity(byte_len, stdout),
            width: VIDEO_FRAME_WIDTH,
            height: VIDEO_FRAME_HEIGHT,
        })
    }

    /// Returns a cloneable, thread-safe handle to immediately terminate this sidecar process.
    pub fn kill_handle(&self) -> FfmpegKillHandle {
        FfmpegKillHandle {
            child: Arc::clone(&self.child),
        }
    }
}

impl VideoFrameSource for FfmpegSidecarDecoder {
    fn next_frame(&mut self) -> Result<Option<RawBgraFrame>, String> {
        read_raw_bgra_frame(&mut self.stdout, self.width, self.height)
    }

    fn kill_handle(&self) -> Option<FfmpegKillHandle> {
        Some(self.kill_handle())
    }
}

impl Drop for FfmpegSidecarDecoder {
    fn drop(&mut self) {
        self.kill_handle().kill_now();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn raw_bgra_frame_validates_dimensions_and_byte_length() {
        assert_eq!(
            RawBgraFrame::expected_byte_len(1920, 1080),
            Some(1920 * 1080 * 4)
        );
        assert_eq!(RawBgraFrame::expected_byte_len(u32::MAX, u32::MAX), None);

        let valid =
            RawBgraFrame::from_bgra_bytes(2, 2, vec![10u8; 16]).expect("valid 2x2 BGRA");
        assert_eq!(valid.width, 2);
        assert_eq!(valid.height, 2);
        assert_eq!(valid.pixels.len(), 16);

        assert!(RawBgraFrame::from_bgra_bytes(0, 2, vec![]).is_err());
        assert!(RawBgraFrame::from_bgra_bytes(2, 2, vec![0u8; 12]).is_err());
    }

    #[test]
    fn read_raw_bgra_frame_handles_valid_frames_eof_and_truncated_stream() {
        // 2 frames of 2x1 BGRA (8 bytes each)
        let mut stream = Vec::new();
        stream.extend_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255]);
        stream.extend_from_slice(&[7, 8, 9, 255, 10, 11, 12, 255]);
        let mut cursor = Cursor::new(stream);

        let f1 = read_raw_bgra_frame(&mut cursor, 2, 1)
            .expect("first frame")
            .expect("some frame");
        assert_eq!(f1.pixels, vec![1, 2, 3, 255, 4, 5, 6, 255]);

        let f2 = read_raw_bgra_frame(&mut cursor, 2, 1)
            .expect("second frame")
            .expect("some frame");
        assert_eq!(f2.pixels, vec![7, 8, 9, 255, 10, 11, 12, 255]);

        // Clean EOF at frame boundary
        assert_eq!(read_raw_bgra_frame(&mut cursor, 2, 1).expect("eof"), None);

        // Truncated partial frame returns Err
        let mut truncated = Cursor::new(vec![1u8, 2, 3]);
        assert!(read_raw_bgra_frame(&mut truncated, 2, 1).is_err());
    }

    #[test]
    fn resolve_ffmpeg_binary_prefers_exe_dir_then_bin_then_data_tools() {
        let exe_dir = TempDir::new().expect("exe dir");
        let data_dir = TempDir::new().expect("data dir");

        assert_eq!(
            resolve_ffmpeg_binary(Some(exe_dir.path()), Some(data_dir.path())),
            None
        );

        let tools_ffmpeg = data_dir.path().join("tools").join("ffmpeg");
        fs::create_dir_all(tools_ffmpeg.parent().unwrap()).unwrap();
        fs::write(&tools_ffmpeg, b"stub").unwrap();
        assert_eq!(
            resolve_ffmpeg_binary(Some(exe_dir.path()), Some(data_dir.path())),
            Some(tools_ffmpeg)
        );

        let exe_bin_ffmpeg = exe_dir.path().join("bin").join("ffmpeg");
        fs::create_dir_all(exe_bin_ffmpeg.parent().unwrap()).unwrap();
        fs::write(&exe_bin_ffmpeg, b"stub").unwrap();
        assert_eq!(
            resolve_ffmpeg_binary(Some(exe_dir.path()), Some(data_dir.path())),
            Some(exe_bin_ffmpeg)
        );

        let exe_direct = exe_dir.path().join("ffmpeg");
        fs::write(&exe_direct, b"stub").unwrap();
        assert_eq!(
            resolve_ffmpeg_binary(Some(exe_dir.path()), Some(data_dir.path())),
            Some(exe_direct)
        );
    }

    #[test]
    fn ensure_embedded_ffmpeg_decompresses_executable_elf_binary() {
        let tools_dir = TempDir::new().expect("tools dir");
        let extracted = ensure_embedded_ffmpeg(tools_dir.path()).expect("extract embedded ffmpeg");
        assert!(extracted.is_file());

        let header = fs::read(&extracted).expect("read extracted binary");
        assert!(header.len() > 4);
        assert_eq!(
            &header[..4],
            b"\x7fELF",
            "extracted ffmpeg must be a Linux ELF binary"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&extracted).unwrap().permissions().mode();
            assert_ne!(
                mode & 0o111,
                0,
                "extracted ffmpeg must have executable bits set"
            );
        }

        // Second call reuses existing binary idempotently
        let second = ensure_embedded_ffmpeg(tools_dir.path()).expect("reuse extracted ffmpeg");
        assert_eq!(second, extracted);
    }

    #[test]
    fn build_ffmpeg_args_keeps_1080p_native_fps_with_fast_bilinear_and_threads() {
        let args = build_ffmpeg_args(Path::new("/tmp/test.mp4"));
        let expected: Vec<OsString> = vec![
            "-nostdin",
            "-loglevel",
            "error",
            "-threads",
            "4",
            "-re",
            "-stream_loop",
            "-1",
            "-i",
            "/tmp/test.mp4",
            "-vf",
            "scale=1920:1080:force_original_aspect_ratio=increase:flags=fast_bilinear,crop=1920:1080",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        assert_eq!(args, expected);
    }

    #[test]
    fn kill_handle_is_idempotent_when_empty() {
        let handle = FfmpegKillHandle::default();
        let cloned = handle.clone();
        handle.kill_now();
        cloned.kill_now();
    }
}
