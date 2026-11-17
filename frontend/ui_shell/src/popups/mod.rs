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

use std::rc::Rc;

use gpui::{
    div, App, ElementId, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Styled, Window,
};
use hyperx_domain::{AddRepoRequest, CreateInstallRequest, EnvPreset, GameSettingTab, RunnerGroup};
use hyperx_ui_kit::button::Button;
use hyperx_ui_kit::toggle_switch::ToggleSwitch;
use hyperx_ui_kit::tokens::ThemeExt;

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
        || url_trimmed.starts_with("http://127.0.0.1")
        || url_trimmed.starts_with("http://localhost");

    if !is_valid_url {
        return Err("Repository URL must use https:// (or localhost http:// for local dev).".into());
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
#[allow(clippy::too_many_arguments)]
pub fn build_download_request(
    game_id: &str,
    install_dir: &str,
    executable_path: &str,
    prefix_dir: &str,
    existing_install: bool,
    skip_hash: bool,
    runner_version: Option<&str>,
) -> CreateInstallRequest {
    CreateInstallRequest {
        game_id: game_id.trim().to_string(),
        install_dir: install_dir.trim().to_string(),
        executable_path: executable_path.trim().to_string(),
        prefix_dir: prefix_dir.trim().to_string(),
        existing_install,
        skip_hash,
        runner_version: runner_version
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        preset_id: None,
        ..CreateInstallRequest::default()
    }
}

/// Option entry for Environment Preset dropdowns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvPresetOption {
    pub id: Option<String>,
    pub label: String,
}

/// Builds ordered preset dropdown choices:
/// optional `Otomatis`, matching `game_id`, `universal-default`, then remaining & custom presets.
pub fn build_preset_dropdown_options(
    presets: &[EnvPreset],
    game_id: &str,
    include_auto: bool,
) -> Vec<EnvPresetOption> {
    let mut out = Vec::new();
    if include_auto {
        out.push(EnvPresetOption {
            id: None,
            label: "Otomatis (Deteksi Game / Universal Default)".to_string(),
        });
    }

    let mut push_preset = |p: &EnvPreset| {
        let tag = if !p.builtin { "[Custom] " } else { "" };
        out.push(EnvPresetOption {
            id: Some(p.id.clone()),
            label: format!("{tag}{}", p.name),
        });
    };

    for p in presets
        .iter()
        .filter(|p| p.game_id.as_deref() == Some(game_id))
    {
        push_preset(p);
    }
    if let Some(univ) = presets
        .iter()
        .find(|p| p.id == "universal-default" && p.game_id.as_deref() != Some(game_id))
    {
        push_preset(univ);
    }
    for p in presets
        .iter()
        .filter(|p| p.game_id.as_deref() != Some(game_id) && p.id != "universal-default")
    {
        push_preset(p);
    }
    out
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
        (Some(idx), _) if idx >= count => Some(if reverse { count - 1 } else { 0 }),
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

/// Extracts installed runner version strings across runner groups.
/// Returns an empty `Vec` when no Proton/Wine runner is installed on disk yet.
pub fn extract_runner_options(runners: &[RunnerGroup]) -> Vec<String> {
    runners
        .iter()
        .flat_map(|g| {
            g.versions
                .iter()
                .filter(|v| v.installed)
                .map(|v| v.version.clone())
        })
        .collect()
}

/// Helper to cycle focus across an ordered slice of [`FocusHandle`]s in a modal.
///
/// Wraps around in either direction using [`next_focus_index`].
/// Synchronizes with the currently focused element (e.g. from mouse clicks)
/// before advancing focus.
/// Returns the new active index, or `None` if `handles` is empty.
pub fn cycle_modal_focus(
    current: &mut Option<usize>,
    handles: &[FocusHandle],
    reverse: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    if handles.is_empty() {
        *current = None;
        return None;
    }
    if let Some(active_pos) = handles.iter().position(|h| h.is_focused(window)) {
        *current = Some(active_pos);
    }
    let next = next_focus_index(*current, handles.len(), reverse)?;
    *current = Some(next);
    if let Some(handle) = handles.get(next) {
        handle.focus(window, cx);
    }
    Some(next)
}

/// Wraps a [`ToggleSwitch`] entity so it participates in modal Tab focus cycling,
/// renders a visible focus ring when active, and toggles on Enter or Space.
pub fn focusable_toggle(
    id: impl Into<ElementId>,
    handle: &FocusHandle,
    toggle: Entity<ToggleSwitch>,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let t = cx.tokens();
    let is_focused = handle.is_focused(window);
    let toggle_for_key = toggle.clone();

    div()
        .id(id)
        .track_focus(handle)
        .rounded(t.radius.full)
        .border_2()
        .border_color(if is_focused {
            t.colors.border_focus
        } else {
            t.colors.transparent
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                toggle_for_key.update(cx, |sw, cx| {
                    sw.toggle(window, cx);
                });
                cx.stop_propagation();
            }
        })
        .child(toggle)
}

/// Wraps an action button to bind its focus handle to the render tree,
/// render a visible focus ring when active, and trigger the action on Enter or Space.
pub fn focusable_button(
    id: impl Into<ElementId>,
    handle: &FocusHandle,
    button: Button,
    window: &Window,
    cx: &App,
    on_trigger: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let t = cx.tokens();
    let is_focused = handle.is_focused(window);
    let trigger = Rc::new(on_trigger);
    let trigger_click = trigger.clone();
    let trigger_key = trigger;

    let button_with_click = button.on_click(move |_event, window, cx| {
        trigger_click(window, cx);
    });

    div()
        .id(id)
        .track_focus(handle)
        .rounded(t.radius.sm)
        .border_2()
        .border_color(if is_focused {
            t.colors.border_focus
        } else {
            t.colors.transparent
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                trigger_key(window, cx);
                cx.stop_propagation();
            }
        })
        .child(button_with_click)
}
