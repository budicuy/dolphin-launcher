//! Modular Menu sub-views hosted inside the expanded Dynamic Island shell.

pub mod downloads_panel;
pub mod runners_panel;
pub mod settings_panel;

pub use downloads_panel::IslandDownloadsPanel;
pub use runners_panel::IslandRunnersPanel;
pub use settings_panel::{IslandSettingsPanel, OpenRunnersTabCallback};

/// Active tab inside [`crate::views::NotificationIsland`]'s `MenuExpanded` state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IslandMenuTab {
    #[default]
    Downloads,
    Runners,
    Settings,
}
