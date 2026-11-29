//! Embedded asset source and shared GPU image handle type.

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{AssetSource, RenderImage, SharedString};
use rust_embed::RustEmbed;

/// Embedded asset provider packaging icons and fonts.
#[derive(RustEmbed)]
#[folder = "../assets"]
#[exclude = "ATTRIBUTION.md"]
#[exclude = "app_icons/*"]
pub struct DolphinAssets;

/// Custom asset source implementing [`gpui::AssetSource`] via embedded resources.
#[derive(Clone, Copy, Debug, Default)]
pub struct DolphinAssetSource;

impl AssetSource for DolphinAssetSource {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let clean = path.strip_prefix('/').unwrap_or(path);
        if let Some(file) = DolphinAssets::get(clean) {
            return Ok(Some(file.data));
        }
        if let Some(stripped) = clean.strip_prefix("assets/")
            && let Some(file) = DolphinAssets::get(stripped)
        {
            return Ok(Some(file.data));
        }
        Ok(None)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let clean = path.strip_prefix('/').unwrap_or(path);
        let prefix = clean.strip_prefix("assets/").unwrap_or(clean);
        let mut results = Vec::new();
        for file in DolphinAssets::iter() {
            if prefix.is_empty() || file.starts_with(prefix) {
                results.push(SharedString::from(file.to_string()));
            }
        }
        Ok(results)
    }
}

/// Handle to a decoded GPU-renderable image frame.
pub type CachedImageHandle = Arc<RenderImage>;
