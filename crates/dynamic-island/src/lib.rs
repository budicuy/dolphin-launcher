//! Headless Dynamic Island state machine, clock/date formatting, morph curves,
//! menu tabs, and active download badge ViewModel helpers.
//!
//! Pure Rust with zero GPUI dependencies.

pub mod clock;
pub mod mode;
pub mod tabs;

pub use clock::*;
pub use mode::*;
pub use tabs::*;
