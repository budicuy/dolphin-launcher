//! Full-bleed background viewport stage with GPU texture caching and hero scrim overlays.

use std::sync::{Arc, Mutex};

use gpui::{
    Context, ImageSource, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window,
    div, img, linear_color_stop, linear_gradient,
};
use hyperx_ui_kit::ThemeExt;

use crate::assets::{BackgroundCache, CachedImageHandle, HyperxAssets};
use crate::views::resolve_background_asset_path;

/// Full-bleed background view implementing Layer 0 of the launcher Z-stack.
pub struct BackgroundStage {
    current_path: String,
    cached_image: Option<CachedImageHandle>,
    cache: Arc<Mutex<BackgroundCache>>,
}

impl BackgroundStage {
    /// Creates a new background stage view with initial asset path resolution.
    pub fn new(
        cache: Arc<Mutex<BackgroundCache>>,
        initial_path: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let path = initial_path.unwrap_or_else(|| resolve_background_asset_path(None, None));
        let mut this = Self {
            current_path: path.clone(),
            cached_image: None,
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

    /// Loads image bytes from cache or embedded assets asynchronously without blocking the UI thread.
    fn load_texture(&mut self, path: &str, cx: &mut Context<Self>) {
        // Fast path: check in-memory LRU cache
        if let Ok(mut cache_lock) = self.cache.lock()
            && let Some(handle) = cache_lock.get(path)
        {
            self.cached_image = Some(handle);
            cx.notify();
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
                let handle_res = {
                    if let Ok(mut lock) = cache.lock() {
                        lock.insert_or_decode_bytes(&path_owned, &bytes)
                    } else {
                        Err("Cache lock poisoned".to_string())
                    }
                };

                if let Ok(handle) = handle_res {
                    let _ = entity.update(cx, |this, cx| {
                        if this.current_path == path_owned {
                            this.cached_image = Some(handle);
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

        if let Some(image_handle) = self.cached_image.clone() {
            root = root.child(
                div()
                    .id("background_image_layer")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .child(img(ImageSource::Render(image_handle)).size_full()),
            );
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
