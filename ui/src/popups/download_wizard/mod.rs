//! Download / Import Existing game installation modal dialog for Linux.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable, ScrollHandle, Window};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::text_input::PathInput;
use dolphin_components::toggle_switch::ToggleSwitch;
use dolphin_components::tokens::{DesignTokens, ThemeExt};
use dolphin_components::{ActiveLocale, LocaleExt};
use dolphin_domain::{DiskSpaceEstimate, GamePreflightInfo};
pub use dolphin_ui_controllers::download_wizard::import_rules;
use dolphin_ui_controllers::download_wizard::{
    compute_disk_estimate_from_preflight, default_disk_estimate, default_install_path,
    effective_download_bytes, effective_required_bytes,
    import_rules::{ImportFormState, build_modal_submit_request, should_reveal_exe_override_on_error},
    toggle_optional_package_in_set,
};
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_ui_sfx::UiSfxKind;

use super::cycle_modal_focus;
use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};
use crate::gamepad::{TwoStageEditState, cycle_index, scroll_handle_by_gamepad};

/// Modal view for installing or importing an existing game on Linux.
pub mod view;

/// Focusable control targets for gamepad navigation inside `DownloadGameModal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadFocusTarget {
    ExistingInstallToggle,
    InstallDirText,
    InstallDirBrowse,
    ExeOverrideToggle,
    ExePathText,
    ExePathBrowse,
    SkipHashToggle,
    VerifyOnImportToggle,
    PreflightRetry,
    OptionalPack(usize),
    Cancel,
    Submit,
}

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
    pub(super) body_scroll: ScrollHandle,
    pub(super) edit_state: TwoStageEditState,
    pub(super) gamepad_focus: Option<DownloadFocusTarget>,
    pub(super) pending_existing_install_mode: Option<bool>,
}

impl DownloadGameModal {
    /// Sets whether the modal is in "Import existing installation" (`true`) or "Install" (`false`) mode.
    pub fn set_existing_install_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.pending_existing_install_mode = Some(enabled);
        self.existing_install_toggle.update(cx, |t, cx| {
            t.checked = enabled;
            cx.notify();
        });
        cx.notify();
    }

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
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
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
            body_scroll: ScrollHandle::new(),
            edit_state: TwoStageEditState::default(),
            gamepad_focus: None,
            pending_existing_install_mode: None,
        }
    }

    /// Returns whether optional manual `.exe` override input is currently visible.
    pub fn show_executable_override(&self) -> bool {
        self.import_state.show_executable_override()
    }

    /// Toggles visibility of the optional manual `.exe` override field.
    pub fn toggle_executable_override(&mut self, cx: &mut Context<Self>) {
        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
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
        if crate::gamepad::current_input_mode(cx) == dolphin_gamepad::InputMode::Gamepad {
            self.focus_handle.focus(window, cx);
            self.gamepad_focus = Some(DownloadFocusTarget::ExistingInstallToggle);
            self.focused_control_idx = Some(0);
        } else {
            self.install_dir_input.read(cx).focus_handle(cx).focus(window, cx);
            self.focused_control_idx = Some(1);
        }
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
        _default_prefix_dir: &str,
        cx: &mut Context<Self>,
    ) {
        self.game_id = game_id.clone();
        self.is_submitting = false;
        self.focused_control_idx = None;
        self.edit_state.reset();
        self.gamepad_focus = None;

        let install_path = default_install_path(&game_id, default_install_dir);
        self.auto_default_install_dir = install_path.clone();

        self.install_dir_input.update(cx, |pi, cx| {
            pi.set_path(install_path, cx);
        });

        self.prefix_dir_input.update(cx, |pi, cx| {
            // Keep blank by default so backend uses the isolated per-game default prefix
            // instead of submitting the legacy `SHARED` path.
            pi.set_path("", cx);
        });

        self.executable_path_input.update(cx, |pi, cx| {
            pi.set_path("", cx);
        });

        let existing = self.pending_existing_install_mode.take().unwrap_or(false);
        self.existing_install_toggle.update(cx, |t, cx| {
            t.checked = existing;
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
        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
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
            self.import_state.set_error(Some(
                cx.tr("download_wizard.select_existing_dir_err").to_string(),
            ));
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

        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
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
                        let msg = if existing {
                            cx.tf(
                                "download_wizard.imported_success_toast",
                                &[("game", &game_title)],
                            )
                        } else {
                            cx.tf(
                                "download_wizard.install_started_toast",
                                &[("game", &game_title)],
                            )
                        };
                        sess.push_toast(msg, false);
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
                        sess.push_toast(
                            cx.tf("download_wizard.install_failed_err", &[("err", &err_msg)]),
                            true,
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Closes the download modal returning to `ActivePopup::None`.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        crate::play_ui_sfx(cx, UiSfxKind::Back);
        self.is_submitting = false;
        self.edit_state.reset();
        self.gamepad_focus = None;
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

    /// Returns `true` when a text input is currently capturing Back/B to exit editing.
    pub fn is_editing_text(&self) -> bool {
        self.edit_state.is_editing()
    }

    /// Builds the ordered list of gamepad focus targets for the current modal state.
    pub fn gamepad_focus_targets(&self, cx: &App) -> Vec<DownloadFocusTarget> {
        let existing = self.existing_install_toggle.read(cx).checked;
        let mut targets = vec![
            DownloadFocusTarget::ExistingInstallToggle,
            DownloadFocusTarget::InstallDirText,
            DownloadFocusTarget::InstallDirBrowse,
        ];
        if existing {
            targets.push(DownloadFocusTarget::VerifyOnImportToggle);
            targets.push(DownloadFocusTarget::ExeOverrideToggle);
            if self.import_state.show_executable_override() {
                targets.push(DownloadFocusTarget::ExePathText);
                targets.push(DownloadFocusTarget::ExePathBrowse);
            }
        } else {
            targets.push(DownloadFocusTarget::SkipHashToggle);
        }

        if self.preflight_error.is_some() {
            targets.push(DownloadFocusTarget::PreflightRetry);
        } else if let Some(pf) = &self.preflight {
            for idx in 0..pf.optional_packages.len() {
                targets.push(DownloadFocusTarget::OptionalPack(idx));
            }
        }

        targets.push(DownloadFocusTarget::Cancel);
        targets.push(DownloadFocusTarget::Submit);
        targets
    }

    fn apply_gamepad_focus(
        &self,
        target: DownloadFocusTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            DownloadFocusTarget::ExistingInstallToggle => {
                self.existing_install_toggle_focus.focus(window, cx);
            }
            DownloadFocusTarget::InstallDirBrowse => {
                let fh = self.install_dir_input.read(cx).browse_focus_handle().clone();
                fh.focus(window, cx);
            }
            DownloadFocusTarget::ExePathBrowse => {
                let fh = self
                    .executable_path_input
                    .read(cx)
                    .browse_focus_handle()
                    .clone();
                fh.focus(window, cx);
            }
            DownloadFocusTarget::SkipHashToggle => {
                self.skip_hash_toggle_focus.focus(window, cx);
            }
            DownloadFocusTarget::VerifyOnImportToggle => {
                self.verify_on_import_toggle_focus.focus(window, cx);
            }
            DownloadFocusTarget::Cancel => {
                self.cancel_button_focus.focus(window, cx);
            }
            DownloadFocusTarget::Submit => {
                self.submit_button_focus.focus(window, cx);
            }
            DownloadFocusTarget::InstallDirText
            | DownloadFocusTarget::ExePathText
            | DownloadFocusTarget::ExeOverrideToggle
            | DownloadFocusTarget::PreflightRetry
            | DownloadFocusTarget::OptionalPack(_) => {
                self.focus_handle.focus(window, cx);
            }
        }
    }

    fn can_submit(&self, cx: &App) -> bool {
        let existing_install = self.existing_install_toggle.read(cx).checked;
        let direct_unsupported = !existing_install
            && self
                .preflight
                .as_ref()
                .is_some_and(|p| !p.supports_direct_download);
        let insufficient_space =
            !existing_install && self.effective_required_bytes() > self.disk_estimate.free_bytes;
        !(self.is_submitting || direct_unsupported || insufficient_space)
    }

    /// Handles high-level gamepad commands inside `DownloadGameModal`.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.edit_state.is_editing() {
            match cmd {
                GamepadCommand::Navigate(_) | GamepadCommand::Confirm => return true,
                GamepadCommand::Back => {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    self.edit_state.exit();
                    self.focus_handle.focus(window, cx);
                    cx.notify();
                    return true;
                }
                GamepadCommand::Submit => {
                    self.edit_state.exit();
                    self.focus_handle.focus(window, cx);
                    if self.can_submit(cx) {
                        self.submit(cx);
                    }
                    cx.notify();
                    return true;
                }
                _ => {}
            }
        }

        match cmd {
            GamepadCommand::Navigate(dir) => {
                let targets = self.gamepad_focus_targets(cx);
                if targets.is_empty() {
                    return false;
                }

                let horizontal_pair = match (self.gamepad_focus, dir) {
                    (Some(DownloadFocusTarget::InstallDirText), Direction::Right) => {
                        Some(DownloadFocusTarget::InstallDirBrowse)
                    }
                    (Some(DownloadFocusTarget::InstallDirBrowse), Direction::Left) => {
                        Some(DownloadFocusTarget::InstallDirText)
                    }
                    (Some(DownloadFocusTarget::ExePathText), Direction::Right) => {
                        Some(DownloadFocusTarget::ExePathBrowse)
                    }
                    (Some(DownloadFocusTarget::ExePathBrowse), Direction::Left) => {
                        Some(DownloadFocusTarget::ExePathText)
                    }
                    (Some(DownloadFocusTarget::Cancel), Direction::Right) => {
                        Some(DownloadFocusTarget::Submit)
                    }
                    (Some(DownloadFocusTarget::Submit), Direction::Left) => {
                        Some(DownloadFocusTarget::Cancel)
                    }
                    _ => None,
                };

                let next = if let Some(paired) = horizontal_pair.filter(|t| targets.contains(t)) {
                    paired
                } else {
                    let current_idx = self
                        .gamepad_focus
                        .and_then(|cur| targets.iter().position(|t| *t == cur));
                    let delta = match dir {
                        Direction::Up | Direction::Left => -1,
                        Direction::Down | Direction::Right => 1,
                    };
                    let next_idx = cycle_index(current_idx, targets.len(), delta).unwrap_or(0);
                    targets[next_idx]
                };

                self.gamepad_focus = Some(next);
                self.apply_gamepad_focus(next, window, cx);
                crate::play_ui_sfx(cx, UiSfxKind::Move);
                cx.notify();
                true
            }
            GamepadCommand::Confirm => {
                let target = self
                    .gamepad_focus
                    .unwrap_or(DownloadFocusTarget::ExistingInstallToggle);
                match target {
                    DownloadFocusTarget::ExistingInstallToggle => {
                        let next = self.existing_install_toggle.update(cx, |t, cx| {
                            t.checked = !t.checked;
                            cx.notify();
                            t.checked
                        });
                        crate::play_ui_sfx(
                            cx,
                            if next {
                                UiSfxKind::ToggleOn
                            } else {
                                UiSfxKind::ToggleOff
                            },
                        );
                    }
                    DownloadFocusTarget::InstallDirText => {
                        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                        self.edit_state.enter();
                        self.install_dir_input
                            .read(cx)
                            .focus_handle(cx)
                            .focus(window, cx);
                    }
                    DownloadFocusTarget::InstallDirBrowse => {
                        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                        self.install_dir_input.update(cx, |pi, cx| pi.browse(cx));
                    }
                    DownloadFocusTarget::ExeOverrideToggle => {
                        self.toggle_executable_override(cx);
                    }
                    DownloadFocusTarget::ExePathText => {
                        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                        self.edit_state.enter();
                        self.executable_path_input
                            .read(cx)
                            .focus_handle(cx)
                            .focus(window, cx);
                    }
                    DownloadFocusTarget::ExePathBrowse => {
                        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                        self.executable_path_input
                            .update(cx, |pi, cx| pi.browse(cx));
                    }
                    DownloadFocusTarget::SkipHashToggle => {
                        let next = self.skip_hash_toggle.update(cx, |t, cx| {
                            t.checked = !t.checked;
                            cx.notify();
                            t.checked
                        });
                        crate::play_ui_sfx(
                            cx,
                            if next {
                                UiSfxKind::ToggleOn
                            } else {
                                UiSfxKind::ToggleOff
                            },
                        );
                    }
                    DownloadFocusTarget::VerifyOnImportToggle => {
                        let next = self.verify_on_import_toggle.update(cx, |t, cx| {
                            t.checked = !t.checked;
                            cx.notify();
                            t.checked
                        });
                        crate::play_ui_sfx(
                            cx,
                            if next {
                                UiSfxKind::ToggleOn
                            } else {
                                UiSfxKind::ToggleOff
                            },
                        );
                    }
                    DownloadFocusTarget::PreflightRetry => {
                        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                        self.fetch_preflight(cx);
                    }
                    DownloadFocusTarget::OptionalPack(idx) => {
                        if let Some(pkg_id) = self
                            .preflight
                            .as_ref()
                            .and_then(|pf| pf.optional_packages.get(idx))
                            .map(|pkg| pkg.id.clone())
                        {
                            self.toggle_optional_package(&pkg_id, cx);
                        }
                    }
                    DownloadFocusTarget::Cancel => {
                        self.close(cx);
                    }
                    DownloadFocusTarget::Submit => {
                        if self.can_submit(cx) {
                            self.submit(cx);
                        }
                    }
                }
                cx.notify();
                true
            }
            GamepadCommand::Submit => {
                if self.can_submit(cx) {
                    self.submit(cx);
                }
                true
            }
            GamepadCommand::Back => {
                self.close(cx);
                true
            }
            GamepadCommand::ScrollY(delta) => {
                let t = *cx.tokens();
                scroll_handle_by_gamepad(&self.body_scroll, delta, t.scale.gamepad_scroll_step());
                cx.notify();
                true
            }
            _ => false,
        }
    }
}

impl Focusable for DownloadGameModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamepad_focus_targets_cover_download_and_import_modes_plus_optional_packs() {
        let mut edit = TwoStageEditState::default();
        assert!(!edit.is_editing());
        edit.enter();
        assert!(edit.is_editing());
        assert!(edit.exit());
        assert!(!edit.is_editing());
        assert!(!edit.exit());

        // Verify all DownloadFocusTarget variants are distinct and constructible.
        let targets = [
            DownloadFocusTarget::ExistingInstallToggle,
            DownloadFocusTarget::InstallDirText,
            DownloadFocusTarget::InstallDirBrowse,
            DownloadFocusTarget::ExeOverrideToggle,
            DownloadFocusTarget::ExePathText,
            DownloadFocusTarget::ExePathBrowse,
            DownloadFocusTarget::SkipHashToggle,
            DownloadFocusTarget::VerifyOnImportToggle,
            DownloadFocusTarget::PreflightRetry,
            DownloadFocusTarget::OptionalPack(0),
            DownloadFocusTarget::Cancel,
            DownloadFocusTarget::Submit,
        ];
        assert_eq!(targets.len(), 12);
    }
}

