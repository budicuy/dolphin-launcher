//! Navigation and UI dialog models for HyperX Gaming Launcher.

pub type GameId = String;
pub type InstallId = String;
pub type JobId = String;

/// Top-level full page routes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Route {
    #[default]
    Home,
    Downloads,
    Runners,
    Settings,
}

/// Active popup modals displayed in `PopupModalHost`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ActivePopup {
    #[default]
    None,
    RepoManager,
    AddRepo,
    DownloadGame {
        game_id: GameId,
    },
    GameSettings {
        install_id: InstallId,
        initial_tab: GameSettingTab,
    },
}

/// Tabs within the Linux GameSettings modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GameSettingTab {
    #[default]
    General,
    Launch,
    Xxmi,
    Fps,
    Compat,
    Manage,
    Uninstall,
}

/// Request for a modal confirmation/destructive prompt dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogRequest {
    pub title: String,
    pub message: String,
    pub is_destructive: bool,
}

impl DialogRequest {
    /// Creates a confirmation dialog request.
    pub fn confirm(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            is_destructive: false,
        }
    }

    /// Creates a destructive confirmation dialog request (e.g. for uninstalls).
    pub fn destructive(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            is_destructive: true,
        }
    }
}
