//! Thin GPUI video surface adapter converting `RawBgraFrame` from `hyperx-video-decoder` into `gpui::RenderImage`.

use std::path::Path;
use std::sync::Arc;

use gpui::RenderImage;
pub use hyperx_video_decoder::{
    FfmpegKillHandle, FfmpegSidecarDecoder, RawBgraFrame, VIDEO_FRAME_HEIGHT, VIDEO_FRAME_WIDTH,
    VideoFrameSource as RawVideoFrameSource, find_ffmpeg_binary,
};

/// Converts a decoded [`RawBgraFrame`] into a GPU-uploadable [`gpui::RenderImage`].
pub fn render_image_from_bgra(frame: RawBgraFrame) -> Result<Arc<RenderImage>, String> {
    let pixel_buffer = image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels)
        .ok_or_else(|| "invalid video frame dimensions".to_string())?;
    let image_frame = image::Frame::new(pixel_buffer);
    Ok(Arc::new(RenderImage::new(vec![image_frame])))
}

/// Trait abstracting a GPU-ready frame-by-frame video source for background rendering and testing.
pub trait VideoFrameSource: Send + 'static {
    /// Decodes and returns the next GPU render image, or `Ok(None)` when the stream ends.
    fn next_frame(&mut self) -> Result<Option<Arc<RenderImage>>, String>;

    /// Returns an optional handle to immediately kill the underlying decoder process.
    fn kill_handle(&self) -> Option<FfmpegKillHandle> {
        None
    }
}

/// Adapter wrapping any [`RawVideoFrameSource`] (such as [`FfmpegSidecarDecoder`]) into [`VideoFrameSource`].
pub struct BgraRenderSource<S: RawVideoFrameSource> {
    inner: S,
}

impl<S: RawVideoFrameSource> BgraRenderSource<S> {
    /// Wraps a raw BGRA frame source.
    pub fn new(inner: S) -> Self {
        Self { inner }
    }
}

impl<S: RawVideoFrameSource> VideoFrameSource for BgraRenderSource<S> {
    fn next_frame(&mut self) -> Result<Option<Arc<RenderImage>>, String> {
        match self.inner.next_frame()? {
            Some(raw) => render_image_from_bgra(raw).map(Some),
            None => Ok(None),
        }
    }

    fn kill_handle(&self) -> Option<FfmpegKillHandle> {
        self.inner.kill_handle()
    }
}

/// Spawns the default [`FfmpegSidecarDecoder`] wrapped as a GPU [`VideoFrameSource`].
pub fn spawn_ffmpeg_render_source(video_path: &Path) -> Result<Box<dyn VideoFrameSource>, String> {
    let ffmpeg_bin =
        find_ffmpeg_binary().ok_or_else(|| "embedded ffmpeg binary unavailable".to_string())?;
    let decoder = FfmpegSidecarDecoder::spawn(&ffmpeg_bin, video_path)?;
    Ok(Box::new(BgraRenderSource::new(decoder)))
}
