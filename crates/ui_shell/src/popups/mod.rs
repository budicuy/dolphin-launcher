//! Modal popups, dialog overlay, and validation helpers for HyperX Gaming Launcher.

pub mod add_repo;
pub mod dialog_overlay;
pub mod download_game;
pub mod game_settings;
pub mod repo_manager;

pub use add_repo::AddRepoModal;
pub use dialog_overlay::DialogOverlay;
pub use download_game::DownloadGameModal;
pub use game_settings::GameSettingsModal;
pub use repo_manager::RepoManagerModal;

use gpui::{App, FocusHandle, Window};
use hyperx_domain::{AddRepoRequest, CreateInstallRequest, GameSettingTab};

/// Complete canonical list of all 7 Linux GameSettings tabs.
pub const GAME_SETTING_TABS: [GameSettingTab; 7] = [
    GameSettingTab::General,
    GameSettingTab::Launch,
    GameSettingTab::Xxmi,
    GameSettingTab::Fps,
    GameSettingTab::Compat,
    GameSettingTab::Manage,
    GameSettingTab::Uninstall,
];

/// Validates manifest repository addition form fields.
pub fn validate_repo_form(url: &str, branch: &str, name: &str) -> Result<AddRepoRequest, String> {
    let url_trimmed = url.trim();
    if url_trimmed.is_empty() {
        return Err("Repository URL cannot be empty.".into());
    }

    let is_valid_url = url_trimmed.starts_with("https://")
        || url_trimmed.starts_with("http://")
        || url_trimmed.starts_with("git@");

    if !is_valid_url {
        return Err("Repository URL must use https://, http://, or git@ scheme.".into());
    }

    let branch_trimmed = branch.trim();
    let branch_opt = if branch_trimmed.is_empty() {
        None
    } else {
        Some(branch_trimmed.to_string())
    };

    let name_trimmed = name.trim();
    let name_opt = if name_trimmed.is_empty() {
        None
    } else {
        Some(name_trimmed.to_string())
    };

    Ok(AddRepoRequest {
        url: url_trimmed.to_string(),
        branch: branch_opt,
        name: name_opt,
    })
}

/// Builds a structured installation creation request.
pub fn build_download_request(
    game_id: &str,
    install_dir: &str,
    prefix_dir: &str,
    existing_install: bool,
    skip_hash: bool,
    ignore_updates: bool,
) -> CreateInstallRequest {
    CreateInstallRequest {
        game_id: game_id.trim().to_string(),
        install_dir: install_dir.trim().to_string(),
        prefix_dir: prefix_dir.trim().to_string(),
        existing_install,
        skip_hash,
        ignore_updates,
    }
}

/// Strictly gates confirmation of destructive game uninstallation.
pub fn can_confirm_uninstall(ack_checked: bool) -> bool {
    ack_checked
}

/// Focus scoping helper computing the next index under Tab / Shift+Tab wrap-around.
pub fn next_focus_index(current: Option<usize>, count: usize, reverse: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }

    match (current, reverse) {
        (None, false) => Some(0),
        (None, true) => Some(count - 1),
        (Some(idx), false) => Some((idx + 1) % count),
        (Some(idx), true) => Some(if idx == 0 { count - 1 } else { idx - 1 }),
    }
}

/// Resolves the selected dropdown index for a target runner version.
/// Returns exact matching index if found, or index 0 if target is not found but options exist,
/// or None if options is empty.
pub fn sync_runner_selection_index(options: &[String], target: &str) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    let target_trimmed = target.trim();
    if target_trimmed.is_empty() {
        return Some(0);
    }
    options
        .iter()
        .position(|opt| opt == target_trimmed)
        .or(Some(0))
}

/// Helper to cycle focus across an ordered slice of [`FocusHandle`]s in a modal.
///
/// Wraps around in either direction using [`next_focus_index`].
/// Returns the new active index, or `None` if `handles` is empty.
pub fn cycle_modal_focus(
    current: &mut usize,
    handles: &[FocusHandle],
    reverse: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    if handles.is_empty() {
        return None;
    }
    let next = next_focus_index(Some(*current), handles.len(), reverse)?;
    *current = next;
    if let Some(handle) = handles.get(next) {
        handle.focus(window, cx);
    }
    Some(next)
}
