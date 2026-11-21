//! Headless home-stage ViewModels and pure presentation/state logic:
//! overlay button & connectivity presentation, sidebar reorder & dock entries,
//! context menu clamping, and background stage poster LRU/state tracking.
//!
//! Pure Rust with zero GPUI dependencies.

pub mod background;
pub mod context_menu;
pub mod overlays;
pub mod sidebar;

pub use background::*;
pub use context_menu::*;
pub use overlays::*;
pub use sidebar::*;
