//! Full Linux desktop pages: Downloads & Queue, Runners & Compatibility, and Settings.

pub mod downloads_page;
pub mod runners_page;
pub mod settings_page;

pub use downloads_page::DownloadsPage;
pub use runners_page::RunnersPage;
pub use settings_page::SettingsPage;
pub use crate::formatting::{
    format_bytes, format_bytes_compact, format_eta, format_speed, format_speed_bps,
};
pub use crate::state::{
    move_job_down, move_job_up, reorder_queue_jobs, runner_family_directory,
    runner_filter_matches, runner_version_directory, runners_base_directory,
    validate_concurrent_downloads, validate_speed_limit_kbps,
};

/// Primary settings navigation categories for Linux desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsCategory {
    General,
    Downloads,
    Files,
    Compatibility,
    About,
}

impl SettingsCategory {
    /// Returns all available Linux settings categories in order.
    pub const fn all() -> &'static [Self] {
        &[
            Self::General,
            Self::Downloads,
            Self::Files,
            Self::Compatibility,
            Self::About,
        ]
    }

    /// User-facing label for category sidebar item.
    pub const fn label(&self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Downloads => "Downloads",
            Self::Files => "Files & Paths",
            Self::Compatibility => "Compatibility",
            Self::About => "About HyperX",
        }
    }
}
