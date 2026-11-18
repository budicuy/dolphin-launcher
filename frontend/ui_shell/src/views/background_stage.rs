//! Full-bleed pure-video background viewport stage with seamless frame-hold crossfade animations and hero scrim overlays.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Context, ElementId, ImageSource, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Window, div, img, linear_color_stop, linear_gradient,
};
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_kit::ThemeExt;

use crate::assets::CachedImageHandle;
use crate::views::video_decoder::{
    FfmpegSidecarDecoder, VIDEO_FRAME_FPS, VideoFrameSource, find_ffmpeg_binary,
};

/// Maximum number of decoded first-frame video posters retained in memory.
pub const MAX_VIDEO_POSTER_CACHE: usize = 8;

/// Full-bleed pure-video background view implementing Layer 0 of the launcher Z-stack.
pub struct BackgroundStage {
    video_path: Option<String>,
    previous_frame: Option<CachedImageHandle>,
    video_frame: Option<CachedImageHandle>,
    video_poster_cache: HashMap<String, CachedImageHandle>,
    transition_id: u64,
    video_generation: u64,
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
            transition_id: 1,
            video_generation: 0,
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
            }
            self.start_video_loop(vp, self.video_generation, cx);
        } else {
            self.video_frame = None;
            self.previous_frame = None;
        }

        cx.notify();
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

    /// Starts looping video playback via the sidecar `ffmpeg` decoder in the background.
    fn start_video_loop(
        &mut self,
        video_path: String,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(ffmpeg_bin) = find_ffmpeg_binary() else {
            self.video_frame = None;
            cx.notify();
            return;
        };

        let frame_interval = Duration::from_millis((1000 / VIDEO_FRAME_FPS.max(1)) as u64);

        cx.spawn(async move |entity, cx| {
            let vp_for_spawn = video_path.clone();
            let decoder_res = cx
                .background_executor()
                .spawn(async move { FfmpegSidecarDecoder::spawn(&ffmpeg_bin, Path::new(&vp_for_spawn)) })
                .await;

            let Ok(mut decoder) = decoder_res else {
                return;
            };

            let mut cached_poster = false;
            loop {
                let keep_going = entity
                    .read_with(cx, |this, _| this.video_generation == generation)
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
                                if this.video_generation == generation {
                                    let is_first_frame = this.video_frame.is_none();
                                    if !cached_poster {
                                        if this.video_poster_cache.len() >= MAX_VIDEO_POSTER_CACHE
                                            && !this.video_poster_cache.contains_key(&vp_key)
                                            && let Some(oldest_key) =
                                                this.video_poster_cache.keys().next().cloned()
                                        {
                                            this.video_poster_cache.remove(&oldest_key);
                                        }
                                        this.video_poster_cache.insert(vp_key, Arc::clone(&frame));
                                        cached_poster = true;
                                    }
                                    if is_first_frame {
                                        this.transition_id = this.transition_id.wrapping_add(1);
                                    }
                                    this.video_frame = Some(frame);
                                    cx.notify();
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !updated {
                            break;
                        }
                    }
                    Ok(None) | Err(_) => {
                        let _ = entity.update(cx, |this, cx| {
                            if this.video_generation == generation {
                                this.video_frame = None;
                                cx.notify();
                            }
                        });
                        break;
                    }
                }

                cx.background_executor().timer(frame_interval).await;
            }
        })
        .detach();
    }
}

impl Render for BackgroundStage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
