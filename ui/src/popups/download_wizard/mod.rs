//! Download / Import Existing game installation modal dialog for Linux.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable, Window};
use hyperx_backend_api::LauncherBackend;
use hyperx_components::text_input::PathInput;
use hyperx_components::toggle_switch::ToggleSwitch;
use hyperx_components::tokens::DesignTokens;
use hyperx_domain::{DiskSpaceEstimate, GamePreflightInfo};
pub use hyperx_download_wizard::import_rules;
use hyperx_download_wizard::{
    compute_disk_estimate_from_preflight, default_disk_estimate, default_install_path,
    effective_download_bytes, effective_required_bytes,
    import_rules::{ImportFormState, build_modal_submit_request, should_reveal_exe_override_on_error},
    resolve_default_prefix_path, toggle_optional_package_in_set,
};

use super::cycle_modal_focus;
use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};

/// Modal view for installing or importing an existing game on Linux.
pub mod view;

pub struct DownloadGameModal {
    pub(super) backend: Arc<dyn LauncherBackend>,
    pub(super) library: Entity<LibraryEntity>,
    pub(super) navigation: Entity<NavigationEntity>,
    pub(super) session: Entity<SessionEntity>,
    pub(super) game_id: String,
    pub(super) install_dir_input: Entity<PathInput>,
    pub(super) executable_path_input: Entity<PathInput>,
    pub(super) prefix_dir_input: Entity<PathInput>,
    pub(super) auto_default_install_dir: String,
    pub(super) existing_install_toggle: Entity<ToggleSwitch>,
    pub(super) skip_hash_toggle: Entity<ToggleSwitch>,
    pub(super) verify_on_import_toggle: Entity<ToggleSwitch>,
    pub(super) import_state: ImportFormState,
    pub(super) disk_estimate: DiskSpaceEstimate,
    pub(super) preflight: Option<GamePreflightInfo>,
    pub(super) is_loading_preflight: bool,
    pub(super) preflight_error: Option<String>,
    pub(super) selected_optional_packages: HashSet<String>,
    pub(super) preflight_generation: u64,
    pub(super) is_submitting: bool,
    pub(super) focus_handle: FocusHandle,
    pub(super) existing_install_toggle_focus: FocusHandle,
    pub(super) skip_hash_toggle_focus: FocusHandle,
    pub(super) verify_on_import_toggle_focus: FocusHandle,
    pub(super) cancel_button_focus: FocusHandle,
    pub(super) submit_button_focus: FocusHandle,
    pub(super) focused_control_idx: Option<usize>,
}

impl DownloadGameModal {
    /// Creates a new `DownloadGameModal` allocating all child entities once.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        let focus_handle = cx.focus_handle();

        let install_dir_input = cx.new(|cx| PathInput::new(true, cx));
        let executable_path_input = cx.new(|cx| PathInput::new(false, cx));
        let prefix_dir_input = cx.new(|cx| PathInput::new(true, cx));

        let existing_install_toggle = cx.new(|_| ToggleSwitch::new(false));
        let skip_hash_toggle = cx.new(|_| ToggleSwitch::new(false));
        let verify_on_import_toggle = cx.new(|_| ToggleSwitch::new(true));

        for toggle in [
            &existing_install_toggle,
            &skip_hash_toggle,
            &verify_on_import_toggle,
        ] {
            cx.observe(toggle, |_, _, cx| cx.notify()).detach();
        }

        cx.observe(&install_dir_input, |this, _, cx| {
            this.import_state.set_error(None);
            cx.notify();
        })
        .detach();

        cx.observe(&executable_path_input, |this, _, cx| {
            this.import_state.set_error(None);
            cx.notify();
        })
        .detach();

        cx.observe(&session, |_, _, cx| {
            cx.notify();
        })
        .detach();

        let disk_estimate = default_disk_estimate();

        let existing_install_toggle_focus = cx.focus_handle();
        let skip_hash_toggle_focus = cx.focus_handle();
        let verify_on_import_toggle_focus = cx.focus_handle();
        let cancel_button_focus = cx.focus_handle();
        let submit_button_focus = cx.focus_handle();

        Self {
            backend,
            library,
            navigation,
            session,
            game_id: String::new(),
            install_dir_input,
            executable_path_input,
            prefix_dir_input,
            auto_default_install_dir: String::new(),
            existing_install_toggle,
            skip_hash_toggle,
            verify_on_import_toggle,
            import_state: ImportFormState::default(),
            disk_estimate,
            preflight: None,
            is_loading_preflight: false,
            preflight_error: None,
            selected_optional_packages: HashSet::new(),
            preflight_generation: 0,
            is_submitting: false,
            focus_handle,
            existing_install_toggle_focus,
            skip_hash_toggle_focus,
            verify_on_import_toggle_focus,
            cancel_button_focus,
            submit_button_focus,
            focused_control_idx: None,
        }
    }

    /// Returns whether optional manual `.exe` override input is currently visible.
    pub fn show_executable_override(&self) -> bool {
        self.import_state.show_executable_override()
    }

    /// Toggles visibility of the optional manual `.exe` override field.
    pub fn toggle_executable_override(&mut self, cx: &mut Context<Self>) {
        self.import_state.toggle_exe_override();
        cx.notify();
    }

    /// Sets the optional executable override path without modifying `install_dir_input`.
    pub fn set_executable_path(&mut self, path: impl Into<String>, cx: &mut Context<Self>) {
        self.executable_path_input.update(cx, |pi, cx| {
            pi.set_path(path, cx);
        });
        self.import_state.set_error(None);
        cx.notify();
    }

    /// Returns the executable path input entity (for reactive testing).
    pub fn executable_path_input(&self) -> &Entity<PathInput> {
        &self.executable_path_input
    }

    /// Returns the install directory input entity.
    pub fn install_dir_input(&self) -> &Entity<PathInput> {
        &self.install_dir_input
    }

    /// Returns the prefix directory input entity.
    pub fn prefix_dir_input(&self) -> &Entity<PathInput> {
        &self.prefix_dir_input
    }

    /// Moves initial focus into the install directory field when opened.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.install_dir_input.read(cx).focus_handle(cx).focus(window, cx);
        self.focused_control_idx = Some(1);
        cx.notify();
    }

    /// Returns the existing install toggle entity (for reactive testing).
    pub fn existing_install_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.existing_install_toggle
    }

    /// Configures the active target game and populates default installation and prefix paths.
    pub fn set_game(
        &mut self,
        game_id: String,
        default_install_dir: &str,
        default_prefix_dir: &str,
        cx: &mut Context<Self>,
    ) {
        self.game_id = game_id.clone();
        self.is_submitting = false;
        self.focused_control_idx = None;

        let install_path = default_install_path(&game_id, default_install_dir);
        self.auto_default_install_dir = install_path.clone();

        let prefix_path = resolve_default_prefix_path(default_prefix_dir);

        self.install_dir_input.update(cx, |pi, cx| {
            pi.set_path(install_path, cx);
        });

        self.prefix_dir_input.update(cx, |pi, cx| {
            pi.set_path(prefix_path, cx);
        });

        self.executable_path_input.update(cx, |pi, cx| {
            pi.set_path("", cx);
        });

        self.existing_install_toggle.update(cx, |t, cx| {
            t.checked = false;
            cx.notify();
        });
        self.skip_hash_toggle.update(cx, |t, cx| {
            t.checked = false;
            cx.notify();
        });
        self.verify_on_import_toggle.update(cx, |t, cx| {
            t.checked = true;
            cx.notify();
        });
        self.import_state.reset();
        self.selected_optional_packages.clear();
        self.preflight = None;
        self.preflight_error = None;
        self.fetch_preflight(cx);

        cx.notify();
    }

    /// Fetches direct-download preflight sizing and optional audio packs for the active game.
    pub fn fetch_preflight(&mut self, cx: &mut Context<Self>) {
        self.preflight_generation = self.preflight_generation.wrapping_add(1);
        let generation = self.preflight_generation;
        self.is_loading_preflight = true;
        self.preflight_error = None;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let game_id = self.game_id.clone();
        let install_dir = self.install_dir_input.read(cx).path(cx).to_string();

        let task = cx
            .background_executor()
            .spawn(async move { backend.resolve_game_preflight(&game_id, &install_dir).await });

        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |modal, cx| {
                if modal.preflight_generation != generation {
                    return;
                }
                modal.is_loading_preflight = false;
                match res {
                    Ok(info) => {
                        modal.disk_estimate = compute_disk_estimate_from_preflight(&info);
                        modal.preflight = Some(info);
                        modal.preflight_error = None;
                    }
                    Err(err) => {
                        modal.preflight = None;
                        modal.preflight_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Computes total required disk space including selected optional audio packs.
    pub fn effective_required_bytes(&self) -> u64 {
        effective_required_bytes(
            self.preflight.as_ref(),
            &self.disk_estimate,
            &self.selected_optional_packages,
        )
    }

    /// Computes total network download size including selected optional audio packs.
    pub fn effective_download_bytes(&self) -> u64 {
        effective_download_bytes(self.preflight.as_ref(), &self.selected_optional_packages)
    }

    /// Toggles selection of an optional package (audio or quality pack).
    pub fn toggle_optional_package(&mut self, pkg_id: &str, cx: &mut Context<Self>) {
        toggle_optional_package_in_set(&mut self.selected_optional_packages, pkg_id);
        cx.notify();
    }

    /// Submits the download or existing game import request.
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if self.is_submitting {
            return;
        }

        let install_dir = self.install_dir_input.read(cx).path(cx).to_string();
        let executable_path = self.executable_path_input.read(cx).path(cx).to_string();
        let prefix_dir = self.prefix_dir_input.read(cx).path(cx).to_string();
        let existing = self.existing_install_toggle.read(cx).checked;
        if existing && !self.import_state.is_import_ready(&install_dir) {
            self.import_state
                .set_error(Some("Please select an existing game directory.".to_string()));
            cx.notify();
            return;
        }

        let skip_hash = self.skip_hash_toggle.read(cx).checked;
        let verify_on_import = self.verify_on_import_toggle.read(cx).checked;
        let selected_optional: Vec<String> = self.selected_optional_packages.iter().cloned().collect();

        let req = build_modal_submit_request(
            &self.game_id,
            &install_dir,
            &executable_path,
            &prefix_dir,
            existing,
            skip_hash,
            verify_on_import,
            &selected_optional,
            &self.import_state,
        );

        self.import_state.set_error(None);
        self.is_submitting = true;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let navigation = self.navigation.clone();
        let game_title = self.game_id.clone();

        let task = cx.background_executor().spawn(async move {
            backend.add_install(req).await
        });

        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(_install_id) => {
                    let _ = this.update(cx, |modal, cx| {
                        modal.is_submitting = false;
                        modal.import_state.reset();
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast(
                            if existing {
                                format!("Existing installation of '{game_title}' imported successfully.")
                            } else {
                                format!("Installation started for '{game_title}'.")
                            },
                            false,
                        );
                        cx.notify();
                    });

                    navigation.update(cx, |nav, cx| {
                        nav.close_popup();
                        cx.notify();
                    });
                }
                Err(err) => {
                    let err_msg = err.to_string();
                    let _ = this.update(cx, |modal, cx| {
                        modal.is_submitting = false;
                        if existing && should_reveal_exe_override_on_error(&err_msg) {
                            modal.import_state.reveal_exe_override(Some(err_msg.clone()));
                        } else {
                            modal.import_state.set_error(Some(err_msg.clone()));
                        }
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to install game: {err_msg}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Closes the download modal returning to `ActivePopup::None`.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.is_submitting = false;
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }

    /// Cycles focus through inputs, toggles, dropdown, and buttons with Tab / Shift+Tab.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let existing = self.existing_install_toggle.read(cx).checked;
        let mut handles = vec![
            self.existing_install_toggle_focus.clone(),
            self.install_dir_input.read(cx).focus_handle(cx),
        ];
        if existing && self.import_state.show_executable_override() {
            handles.push(self.executable_path_input.read(cx).focus_handle(cx));
        }
        handles.extend(vec![
            self.prefix_dir_input.read(cx).focus_handle(cx),
        ]);
        if existing {
            handles.push(self.verify_on_import_toggle_focus.clone());
        } else {
            handles.push(self.skip_hash_toggle_focus.clone());
        }
        handles.extend(vec![
            self.cancel_button_focus.clone(),
            self.submit_button_focus.clone(),
        ]);
        cycle_modal_focus(&mut self.focused_control_idx, &handles, reverse, window, cx);
        cx.notify();
    }
}

impl Focusable for DownloadGameModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

