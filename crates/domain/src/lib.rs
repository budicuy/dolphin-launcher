//! `dolphin-domain`: Pure-Rust UI-first domain models and state machines for Dolphin Launcher.
//!
//! Zero external runtime dependencies (`std` only).

pub mod button;
pub mod catalog;
pub mod events;
pub mod helpers;
pub mod library;
pub mod local_runtime;
pub mod navigation;
pub mod queue;
pub mod settings;
pub mod xxmi;

pub use button::*;
pub use catalog::*;
pub use events::*;
pub use helpers::*;
pub use library::*;
pub use local_runtime::*;
pub use navigation::*;
pub use queue::*;
pub use settings::*;
pub use xxmi::*;
