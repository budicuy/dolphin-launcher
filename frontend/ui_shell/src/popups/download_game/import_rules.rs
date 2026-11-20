//! Independent rules and state for folder-first Existing Game Import flows.

use hyperx_domain::CreateInstallRequest;

use crate::popups::build_download_request;

/// Tracks optional manual `.exe` override visibility and import validation errors.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportFormState {
    manual_exe_override: bool,
    error_message: Option<String>,
}

impl ImportFormState {
    /// Resets import override and validation state when switching games.
    pub fn reset(&mut self) {
        self.manual_exe_override = false;
        self.error_message = None;
    }

    /// Returns `true` when the optional executable override input should be shown.
    pub fn show_executable_override(&self) -> bool {
        self.manual_exe_override
    }

    /// Toggles the optional executable override section.
    pub fn toggle_exe_override(&mut self) {
        self.manual_exe_override = !self.manual_exe_override;
        self.error_message = None;
    }

    /// Forces the executable override section open (for example, on ambiguous folder detection).
    pub fn reveal_exe_override(&mut self, error: Option<String>) {
        self.manual_exe_override = true;
        self.error_message = error;
    }

    /// Updates or clears the current inline validation/backend error message.
    pub fn set_error(&mut self, error: Option<String>) {
        self.error_message = error;
    }

    /// Returns the inline error message to surface inside the modal, if any.
    pub fn error_message(&self) -> Option<&str> {
        self.error_message.as_deref()
    }

    /// Returns `true` when the minimum required folder input is non-empty for import.
    pub fn is_import_ready(&self, install_dir: &str) -> bool {
        !install_dir.trim().is_empty()
    }
}

/// Returns `true` when a backend error indicates manual `.exe` disambiguation/selection is needed.
pub fn should_reveal_exe_override_on_error(err_msg: &str) -> bool {
    err_msg.to_ascii_lowercase().contains("executable")
}

/// Builds a [`CreateInstallRequest`] honoring folder-first semantics: omits `executable_path`
/// unless `existing_install` is active with manual executable override enabled.
#[allow(clippy::too_many_arguments)]
pub fn build_modal_submit_request(
    game_id: &str,
    install_dir: &str,
    executable_override: &str,
    prefix_dir: &str,
    existing_install: bool,
    skip_hash: bool,
    verify_on_import: bool,
    runner_version: Option<&str>,
    preset_id: Option<String>,
    selected_optional_packages: &[String],
    rules: &ImportFormState,
) -> CreateInstallRequest {
    let exe_arg = if existing_install && rules.show_executable_override() {
        executable_override
    } else {
        ""
    };
    let mut req = build_download_request(
        game_id,
        install_dir,
        exe_arg,
        prefix_dir,
        existing_install,
        skip_hash,
        runner_version,
    );
    req.preset_id = preset_id;
    req.verify_on_import = existing_install && verify_on_import;
    req.selected_optional_packages = if existing_install {
        Vec::new()
    } else {
        selected_optional_packages.to_vec()
    };
    req
}
