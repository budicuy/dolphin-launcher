//! `hyperx-ui-shell`: UI state management, asset sourcing, background caching, and views.

pub mod assets;
pub mod formatting;
pub mod game_focus;
pub mod popups;
pub mod state;
pub mod views;

// Re-export core backend and UI kit foundations consumed across shell views.
pub use hyperx_backend_api as backend;
pub use hyperx_components as ui_kit;
