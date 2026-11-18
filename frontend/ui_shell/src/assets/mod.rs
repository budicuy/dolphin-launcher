//! Embedded asset source and shared GPU image handle type.

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{AssetSource, RenderImage, SharedString};
use rust_embed::RustEmbed;

/// Embedded asset provider packaging icons and fonts (excluding unused `dev_bg/*` artwork).
#[derive(RustEmbed)]
#[folder = "../../assets"]
#[exclude = "dev_bg/*"]
#[exclude = "ATTRIBUTION.md"]
pub struct HyperxAssets;

/// Custom asset source implementing [`gpui::AssetSource`] via embedded resources.
#[derive(Clone, Copy, Debug, Default)]
pub struct HyperxAssetSource;

impl AssetSource for HyperxAssetSource {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let clean = path.strip_prefix('/').unwrap_or(path);
        if let Some(file) = HyperxAssets::get(clean) {
            return Ok(Some(file.data));
        }
        if let Some(stripped) = clean.strip_prefix("assets/")
            && let Some(file) = HyperxAssets::get(stripped)
        {
            return Ok(Some(file.data));
        }
        Ok(None)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let clean = path.strip_prefix('/').unwrap_or(path);
        let prefix = clean.strip_prefix("assets/").unwrap_or(clean);
        let mut results = Vec::new();
        for file in HyperxAssets::iter() {
            if prefix.is_empty() || file.starts_with(prefix) {
                results.push(SharedString::from(file.to_string()));
            }
        }
        Ok(results)
    }
}

/// Handle to a decoded GPU-renderable image frame.
pub type CachedImageHandle = Arc<RenderImage>;
