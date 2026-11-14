//! Full-bleed background viewport stage with GPU texture caching, crossfade animations, and hero scrim overlays.

use std::sync::{Arc, Mutex};

use gpui::{
    Animation, AnimationExt, Context, ElementId, ImageSource, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Window, div, img, linear_color_stop, linear_gradient,
};
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_kit::ThemeExt;

use crate::assets::{decode_and_downscale_image, BackgroundCache, CachedImageHandle, HyperxAssets};
use crate::views::resolve_background_asset_path;

/// Full-bleed background view implementing Layer 0 of the launcher Z-stack.
pub struct BackgroundStage {
    current_path: String,
    cached_image: Option<CachedImageHandle>,
    previous_image: Option<CachedImageHandle>,
    transition_id: u64,
    cache: Arc<Mutex<BackgroundCache>>,
}

impl BackgroundStage {
    /// Creates a new background stage view with initial asset path resolution.
    pub fn new(
        cache: Arc<Mutex<BackgroundCache>>,
        initial_path: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        let path = initial_path.unwrap_or_else(|| resolve_background_asset_path(None, None));
        let mut this = Self {
            current_path: path.clone(),
            cached_image: None,
            previous_image: None,
            transition_id: 1,
            cache,
        };
        this.load_texture(&path, cx);
        this
    }

    /// Sets or updates the active background image path and triggers async loading.
    pub fn set_background(&mut self, path: String, cx: &mut Context<Self>) {
        if self.current_path != path {
            self.current_path = path.clone();
            self.load_texture(&path, cx);
        }
    }

    /// Returns the currently active asset path key.
    pub fn current_path(&self) -> &str {
        &self.current_path
    }

    /// Monotonic generation counter tracking background crossfade transitions.
    pub fn transition_id(&self) -> u64 {
        self.transition_id
    }

    /// Returns whether a previous image is retained underneath during a crossfade.
    pub fn has_previous_image(&self) -> bool {
        self.previous_image.is_some()
    }

    /// Loads image bytes from cache or embedded assets asynchronously without blocking the UI thread.
    fn load_texture(&mut self, path: &str, cx: &mut Context<Self>) {
        // Fast path: check in-memory LRU cache
        if let Ok(mut cache_lock) = self.cache.lock()
            && let Some(handle) = cache_lock.get(path)
        {
            if self.cached_image.as_ref() != Some(&handle) {
                self.previous_image = self.cached_image.take();
                self.cached_image = Some(handle);
                self.transition_id = self.transition_id.wrapping_add(1);
                cx.notify();
            }
            return;
        }

        let path_owned = path.to_string();
        let cache = Arc::clone(&self.cache);

        cx.spawn(async move |entity, cx| {
            let clean = path_owned.strip_prefix('/').unwrap_or(&path_owned);
            let bytes_opt = HyperxAssets::get(clean)
                .map(|f| f.data.to_vec())
                .or_else(|| {
                    let stripped = clean.strip_prefix("assets/").unwrap_or(clean);
                    HyperxAssets::get(stripped).map(|f| f.data.to_vec())
                });

            if let Some(bytes) = bytes_opt {
                // Decode/downscale off the UI thread without holding the cache mutex.
                let decoded_res = cx
                    .background_executor()
                    .spawn(async move { decode_and_downscale_image(&bytes) })
                    .await;

                if let Ok(handle) = decoded_res {
                    if let Ok(mut lock) = cache.lock() {
                        lock.insert(path_owned.clone(), Arc::clone(&handle));
                    }
                    let _ = entity.update(cx, |this, cx| {
                        if this.current_path == path_owned
                            && this.cached_image.as_ref() != Some(&handle)
                        {
                            this.previous_image = this.cached_image.take();
                            this.cached_image = Some(handle);
                            this.transition_id = this.transition_id.wrapping_add(1);
                            cx.notify();
                        }
                    });
                }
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

        // Layer underneath: previous image (if any) during crossfade
        if let Some(prev_handle) = self.previous_image.clone() {
            root = root.child(
                div()
                    .id("background_previous_image_layer")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .child(img(ImageSource::Render(prev_handle)).size_full()),
            );
        }

        // Foreground: active image with animated crossfade opacity
        if let Some(image_handle) = self.cached_image.clone() {
            let anim_id = ElementId::NamedInteger("bg_crossfade".into(), self.transition_id);
            let duration = t.motion.normal();

            let foreground_layer = div()
                .id("background_image_layer")
                .size_full()
                .absolute()
                .inset_0()
                .child(img(ImageSource::Render(image_handle)).size_full())
                .with_animation(
                    anim_id,
                    Animation::new(duration),
                    move |el, delta| el.opacity(delta),
                );

            root = root.child(foreground_layer);
        }

        // Hero scrim overlays for depth, contrast, and readability
        // 1. Left scrim shielding text and sidebar edge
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

        // 2. Bottom scrim providing deep contrast for action bars and telemetry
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

        // 3. Top scrim for window title/controls area
        let top_scrim = div()
            .id("hero_scrim_top")
            .absolute()
            .left_0()
            .right_0()
            .top_0()
            .h(t.scale.control_height_lg())
            .bg(linear_gradient(
                180.0,
                linear_color_stop(t.colors.bg_hero_scrim, 0.0),
                linear_color_stop(t.colors.transparent, 1.0),
            ));

        root.child(left_scrim).child(bottom_scrim).child(top_scrim)
    }
}
