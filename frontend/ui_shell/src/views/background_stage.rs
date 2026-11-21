//! Full-bleed pure-video background viewport stage with seamless frame-hold crossfade animations and hero scrim overlays.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui::{
    Animation, AnimationExt, Context, ElementId, ImageSource, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Window, div, img, linear_color_stop, linear_gradient,
};
use hyperx_components::tokens::DesignTokens;
use hyperx_components::ThemeExt;

use crate::assets::CachedImageHandle;
use crate::views::video_decoder::{
    FfmpegSidecarDecoder, VideoFrameSource, find_ffmpeg_binary,
};

/// Maximum number of decoded first-frame video posters retained in memory.
pub const MAX_VIDEO_POSTER_CACHE: usize = 8;

/// Factory producing a frame source for a background video path (defaulting to the embedded `ffmpeg` sidecar).
pub type FrameSourceFactory =
    Arc<dyn Fn(&Path) -> Result<Box<dyn VideoFrameSource>, String> + Send + Sync>;

fn default_frame_source_factory() -> FrameSourceFactory {
    Arc::new(|video_path: &Path| {
        let ffmpeg_bin =
            find_ffmpeg_binary().ok_or_else(|| "embedded ffmpeg binary unavailable".to_string())?;
        let decoder = FfmpegSidecarDecoder::spawn(&ffmpeg_bin, video_path)?;
        Ok(Box::new(decoder))
    })
}

/// Full-bleed pure-video background view implementing Layer 0 of the launcher Z-stack.
pub struct BackgroundStage {
    video_path: Option<String>,
    previous_frame: Option<CachedImageHandle>,
    video_frame: Option<CachedImageHandle>,
    video_poster_cache: HashMap<String, CachedImageHandle>,
    retired_frames: Vec<CachedImageHandle>,
    transition_id: u64,
    video_generation: u64,
    paused: bool,
    frame_source_factory: FrameSourceFactory,
}

impl BackgroundStage {
    /// Creates a new pure-video background stage view.
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        Self {
            video_path: None,
            previous_frame: None,
            video_frame: None,
            video_poster_cache: HashMap::new(),
            retired_frames: Vec::new(),
            transition_id: 1,
            video_generation: 0,
            paused: false,
            frame_source_factory: default_frame_source_factory(),
        }
    }

    /// Overrides the frame source factory (intended for deterministic headless tests).
    pub fn set_frame_source_factory(&mut self, factory: FrameSourceFactory) {
        self.frame_source_factory = factory;
    }

    fn retire_frame_if_uncached(&mut self, frame: CachedImageHandle) {
        let is_cached_poster = self
            .video_poster_cache
            .values()
            .any(|cached| Arc::ptr_eq(cached, &frame));
        if !is_cached_poster {
            self.retired_frames.push(frame);
        }
    }

    /// Switches the active looping background video with seamless frame-hold crossfade.
    ///
    /// Keeps the last decoded frame of the previous video visible underneath while `ffmpeg`
    /// decodes the first frame of the new video in the background, and only advances
    /// `transition_id` once the new video's first frame is ready.
    pub fn set_background_video(&mut self, video_path: Option<String>, cx: &mut Context<Self>) {
        if self.video_path == video_path {
            return;
        }

        if let Some(prev) = self.previous_frame.take() {
            self.retire_frame_if_uncached(prev);
        }
        if let Some(active_frame) = self.video_frame.take() {
            self.previous_frame = Some(active_frame);
        }

        self.video_path = video_path.clone();
        self.video_generation = self.video_generation.wrapping_add(1);

        if let Some(vp) = video_path
            && Path::new(&vp).is_file()
        {
            if let Some(poster) = self.video_poster_cache.get(&vp).cloned() {
                self.video_frame = Some(poster);
                self.transition_id = self.transition_id.wrapping_add(1);
                if !self.paused {
                    self.start_video_loop(vp, self.video_generation, false, cx);
                }
            } else {
                // Even when paused (e.g. reopened mid-game via System Tray), decode a single static
                // poster frame if uncached so the background remains visible without continuous ffmpeg CPU.
                self.start_video_loop(vp, self.video_generation, self.paused, cx);
            }
        } else {
            self.video_frame = None;
            if let Some(prev) = self.previous_frame.take() {
                self.retire_frame_if_uncached(prev);
            }
        }

        cx.notify();
    }

    /// Pauses or resumes background video decoding (used by Game Focus mode).
    ///
    /// When paused, terminates any active `ffmpeg` sidecar decoder immediately and retains
    /// a single static poster frame (decoding one frame if not yet cached).
    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        if self.paused == paused {
            return;
        }

        self.paused = paused;
        self.video_generation = self.video_generation.wrapping_add(1);

        if paused {
            if let Some(prev) = self.previous_frame.take() {
                self.retire_frame_if_uncached(prev);
            }
            if self.video_frame.is_none()
                && let Some(vp) = self.video_path.clone()
                && Path::new(&vp).is_file()
            {
                if let Some(poster) = self.video_poster_cache.get(&vp).cloned() {
                    self.video_frame = Some(poster);
                    self.transition_id = self.transition_id.wrapping_add(1);
                } else {
                    self.start_video_loop(vp, self.video_generation, true, cx);
                }
            }
        } else if let Some(vp) = self.video_path.clone()
            && Path::new(&vp).is_file()
        {
            self.start_video_loop(vp, self.video_generation, false, cx);
        }

        cx.notify();
    }

    /// Returns whether background video playback is currently paused.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Returns the currently configured video path, if any.
    pub fn video_path(&self) -> Option<&str> {
        self.video_path.as_deref()
    }

    /// Monotonic generation counter tracking video-to-video crossfade transitions.
    pub fn transition_id(&self) -> u64 {
        self.transition_id
    }

    /// Returns whether a previous video frame is retained underneath during a crossfade.
    pub fn has_previous_frame(&self) -> bool {
        self.previous_frame.is_some()
    }

    /// Returns whether a decoded video frame is currently active.
    pub fn has_video_frame(&self) -> bool {
        self.video_frame.is_some()
    }

    /// Starts looping video playback (or single-frame poster fetch when `poster_only == true`)
    /// via the configured frame source factory in the background.
    fn start_video_loop(
        &mut self,
        video_path: String,
        generation: u64,
        poster_only: bool,
        cx: &mut Context<Self>,
    ) {
        let factory = Arc::clone(&self.frame_source_factory);

        cx.spawn(async move |entity, cx| {
            let vp_for_spawn = video_path.clone();
            let decoder_res = cx
                .background_executor()
                .spawn(async move { factory(Path::new(&vp_for_spawn)) })
                .await;

            let Ok(mut decoder) = decoder_res else {
                let _ = entity.update(cx, |this, cx| {
                    if this.video_generation == generation {
                        this.video_frame = None;
                        cx.notify();
                    }
                });
                return;
            };

            let mut cached_poster = false;
            loop {
                let keep_going = entity
                    .read_with(cx, |this, _| {
                        this.video_generation == generation && (poster_only || !this.paused)
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }

                let (dec, frame_res) = cx
                    .background_executor()
                    .spawn(async move {
                        let res = decoder.next_frame();
                        (decoder, res)
                    })
                    .await;
                decoder = dec;

                match frame_res {
                    Ok(Some(frame)) => {
                        let vp_key = video_path.clone();
                        let updated = entity
                            .update(cx, |this, cx| {
                                if this.video_generation == generation
                                    && (poster_only || !this.paused)
                                {
                                    let is_first_frame = this.video_frame.is_none();
                                    if !cached_poster {
                                        if this.video_poster_cache.len() >= MAX_VIDEO_POSTER_CACHE
                                            && !this.video_poster_cache.contains_key(&vp_key)
                                            && let Some(oldest_key) =
                                                this.video_poster_cache.keys().next().cloned()
                                            && let Some(old_poster) =
                                                this.video_poster_cache.remove(&oldest_key)
                                        {
                                            this.retire_frame_if_uncached(old_poster);
                                        }
                                        this.video_poster_cache.insert(vp_key, Arc::clone(&frame));
                                        cached_poster = true;
                                    }
                                    if is_first_frame {
                                        this.transition_id = this.transition_id.wrapping_add(1);
                                    }
                                    if let Some(old_frame) = this.video_frame.replace(frame) {
                                        this.retire_frame_if_uncached(old_frame);
                                    }
                                    cx.notify();
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !updated || poster_only {
                            break;
                        }
                    }
                    Ok(None) | Err(_) => {
                        let _ = entity.update(cx, |this, cx| {
                            if this.video_generation == generation {
                                if let Some(old_frame) = this.video_frame.take() {
                                    this.retire_frame_if_uncached(old_frame);
                                }
                                cx.notify();
                            }
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }
}

impl Render for BackgroundStage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for retired in self.retired_frames.drain(..) {
            let _ = window.drop_image(retired);
        }
        let t = *cx.tokens();

        let mut root = div()
            .id("background_stage")
            .size_full()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .bg(linear_gradient(
                135.0,
                linear_color_stop(t.colors.bg_fallback_start, 0.0),
                linear_color_stop(t.colors.bg_fallback_end, 1.0),
            ));

        // Layer underneath: previous video frame held during crossfade
        if let Some(prev_handle) = self.previous_frame.clone() {
            root = root.child(
                div()
                    .id("background_previous_frame_layer")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .child(img(ImageSource::Render(prev_handle)).size_full()),
            );
        }

        // Foreground: active video with animated crossfade opacity
        if let Some(video_handle) = self.video_frame.clone() {
            let anim_id = ElementId::NamedInteger("bg_crossfade".into(), self.transition_id);
            let duration = t.motion.normal();
            let video_layer = div()
                .id("background_video_layer")
                .size_full()
                .absolute()
                .inset_0()
                .child(img(ImageSource::Render(video_handle)).size_full())
                .with_animation(
                    anim_id,
                    Animation::new(duration),
                    move |el, delta| el.opacity(delta),
                );
            root = root.child(video_layer);
        }

        // Hero scrim overlays for depth, contrast, and readability
        let left_scrim = div()
            .id("hero_scrim_left")
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w_1_2()
            .bg(linear_gradient(
                90.0,
                linear_color_stop(t.colors.bg_overlay_dim, 0.0),
                linear_color_stop(t.colors.transparent, 1.0),
            ));

        let bottom_scrim = div()
            .id("hero_scrim_bottom")
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h_1_3()
            .bg(linear_gradient(
                0.0,
                linear_color_stop(t.colors.bg_overlay_dim, 0.0),
                linear_color_stop(t.colors.transparent, 1.0),
            ));

        root.child(left_scrim).child(bottom_scrim)
    }
}
