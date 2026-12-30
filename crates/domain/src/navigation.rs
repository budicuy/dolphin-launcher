//! Navigation and UI dialog models for Dolphin Launcher.

pub type GameId = String;
pub type InstallId = String;
pub type JobId = String;

/// Top-level main workspace view in the desktop shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MainView {
    #[default]
    GameStage,
    Library,
}

/// Active popup modals displayed in `PopupModalHost`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ActivePopup {
    #[default]
    None,
    DownloadGame {
        game_id: GameId,
    },
    GameSettings {
        install_id: InstallId,
        initial_tab: GameSettingTab,
    },
    AddLocalGame,
    LocalRuntimeRequired,
    WhatsNew,
}

/// Tabs within the Linux GameSettings modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GameSettingTab {
    Overview,
    #[default]
    Launch,
    Compat,
    LocalRuntime,
    Shader,
    Manage,
    Appearance,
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
