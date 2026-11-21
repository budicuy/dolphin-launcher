//! Download / Import Existing game installation modal dialog for Linux.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable, Window};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{format_prefix_folder_name, DiskSpaceEstimate, GamePreflightInfo};
use hyperx_components::select_dropdown::SelectDropdown;
use hyperx_components::text_input::PathInput;
use hyperx_components::toggle_switch::ToggleSwitch;
use hyperx_components::tokens::DesignTokens;

use super::{
    build_preset_dropdown_options, cycle_modal_focus, extract_runner_options, EnvPresetOption,
};
use crate::state::navigation::NavigationEntity;
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;

static SUFFIX_COUNTER: AtomicU64 = AtomicU64::new(1);

fn generate_10_digit_suffix() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(123456789);
    let counter = SUFFIX_COUNTER.fetch_add(0x9e3779b97f4a7c15, Ordering::Relaxed);
    let mut x = nanos ^ counter;
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 31;
    (x % 9_000_000_000) + 1_000_000_000
}

/// Independent rules and state helpers for folder-first Existing Game Import flows.
pub mod import_rules;
/// Modal view for installing or importing an existing game on Linux.
pub mod view;

use import_rules::{build_modal_submit_request, should_reveal_exe_override_on_error, ImportFormState};

pub struct DownloadGameModal {
    pub(super) backend: Arc<dyn LauncherBackend>,
    pub(super) navigation: Entity<NavigationEntity>,
    pub(super) session: Entity<SessionEntity>,
    pub(super) runners: Entity<RunnersEntity>,
    pub(super) game_id: String,
    pub(super) install_dir_input: Entity<PathInput>,
    pub(super) executable_path_input: Entity<PathInput>,
    pub(super) prefix_dir_input: Entity<PathInput>,
    pub(super) auto_default_install_dir: String,
    pub(super) runner_dropdown: Entity<SelectDropdown<String>>,
    pub(super) preset_dropdown: Entity<SelectDropdown<EnvPresetOption>>,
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
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        runners: Entity<RunnersEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        let focus_handle = cx.focus_handle();

        let install_dir_input = cx.new(|cx| PathInput::new(true, cx));
        let executable_path_input = cx.new(|cx| PathInput::new(false, cx));
        let prefix_dir_input = cx.new(|cx| PathInput::new(true, cx));

        let runner_options = extract_runner_options(&runners.read(cx).runner_groups);

        let runner_dropdown = cx.new(|cx| {
            let has_options = !runner_options.is_empty();
            let mut dd = SelectDropdown::new(
                runner_options,
                |v: &String| v.clone().into(),
                cx,
            )
            .placeholder("Belum ada Proton terpasang");
            dd.selected_index = has_options.then_some(0);
            dd
        });

        let preset_options =
            build_preset_dropdown_options(&session.read(cx).env_presets, "", true);
        let preset_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                preset_options,
                |o: &EnvPresetOption| o.label.clone().into(),
                cx,
            )
            .placeholder("Otomatis (Deteksi Game / Universal Default)");
            dd.selected_index = (!dd.items.is_empty()).then_some(0);
            dd
        });

        let existing_install_toggle = cx.new(|_| ToggleSwitch::new(false));
        let skip_hash_toggle = cx.new(|_| ToggleSwitch::new(false));

        for toggle in [&existing_install_toggle, &skip_hash_toggle] {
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

        cx.observe(&runners, |this, _, cx| {
            this.sync_runner_options(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&session, |this, _, cx| {
            this.sync_preset_options(cx);
            cx.notify();
        })
        .detach();

        // Default Linux disk space estimate stub (e.g. 45 GB required, 120 GB free)
        let disk_estimate = DiskSpaceEstimate {
            used_bytes: 0,
            required_bytes: 45 * 1024 * 1024 * 1024,
            free_bytes: 120 * 1024 * 1024 * 1024,
        };

        let existing_install_toggle_focus = cx.focus_handle();
        let skip_hash_toggle_focus = cx.focus_handle();
        let verify_on_import_toggle_focus = cx.focus_handle();
        let cancel_button_focus = cx.focus_handle();
        let submit_button_focus = cx.focus_handle();
        let verify_on_import_toggle = cx.new(|_| ToggleSwitch::new(false));

        Self {
            backend,
            navigation,
            session,
            runners,
            game_id: String::new(),
            install_dir_input,
            executable_path_input,
            prefix_dir_input,
            auto_default_install_dir: String::new(),
            runner_dropdown,
            preset_dropdown,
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

    /// Synchronizes available compatibility runner choices from `RunnersEntity`.
    fn sync_runner_options(&mut self, cx: &mut Context<Self>) {
        let runner_options = extract_runner_options(&self.runners.read(cx).runner_groups);
        self.runner_dropdown.update(cx, |dd, cx| {
            dd.items = runner_options;
            if dd.items.is_empty() {
                dd.selected_index = None;
            } else if dd.selected_index.is_none_or(|i| i >= dd.items.len()) {
                dd.selected_index = Some(0);
            }
            cx.notify();
        });
    }

    /// Synchronizes available environment preset choices from `SessionEntity`.
    fn sync_preset_options(&mut self, cx: &mut Context<Self>) {
        let preset_options =
            build_preset_dropdown_options(&self.session.read(cx).env_presets, &self.game_id, true);
        self.preset_dropdown.update(cx, |dd, cx| {
            let current_id = dd.selected_item().and_then(|o| o.id.clone());
            dd.items = preset_options;
            if dd.items.is_empty() {
                dd.selected_index = None;
            } else if let Some(cid) = current_id
                && let Some(pos) = dd.items.iter().position(|o| o.id.as_ref() == Some(&cid))
            {
                dd.selected_index = Some(pos);
            } else {
                dd.selected_index = Some(0);
            }
            cx.notify();
        });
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
        use_shared_prefix: bool,
        cx: &mut Context<Self>,
    ) {
        self.game_id = game_id.clone();
        self.is_submitting = false;
        self.focused_control_idx = None;

        self.sync_runner_options(cx);
        self.sync_preset_options(cx);

        let install_path = if default_install_dir.is_empty() {
            format!("/home/games/{}", game_id)
        } else {
            format!("{}/{}", default_install_dir.trim_end_matches('/'), game_id)
        };
        self.auto_default_install_dir = install_path.clone();

        let prefix_path = if use_shared_prefix {
            if default_prefix_dir.is_empty() {
                "/home/prefixes/SHARED".to_string()
            } else {
                format!("{}/SHARED", default_prefix_dir.trim_end_matches('/'))
            }
        } else {
            let digits = generate_10_digit_suffix();
            let folder_name = format_prefix_folder_name(&game_id, digits);
            if default_prefix_dir.is_empty() {
                format!("/home/prefixes/{}", folder_name)
            } else {
                format!("{}/{}", default_prefix_dir.trim_end_matches('/'), folder_name)
            }
        };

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
            t.checked = false;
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
                        let used = info
                            .total_disk_bytes
                            .saturating_sub(info.available_disk_bytes);
                        modal.disk_estimate = DiskSpaceEstimate {
                            used_bytes: used,
                            required_bytes: info.required_disk_bytes,
                            free_bytes: info.available_disk_bytes,
                        };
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
        let Some(pf) = &self.preflight else {
            return self.disk_estimate.required_bytes;
        };
        let extra: u64 = pf
            .optional_packages
            .iter()
            .filter(|p| self.selected_optional_packages.contains(&p.id))
            .map(|p| p.required_disk_bytes)
            .sum();
        pf.required_disk_bytes.saturating_add(extra)
    }

    /// Computes total network download size including selected optional audio packs.
    pub fn effective_download_bytes(&self) -> u64 {
        let Some(pf) = &self.preflight else {
            return 0;
        };
        let extra: u64 = pf
            .optional_packages
            .iter()
            .filter(|p| self.selected_optional_packages.contains(&p.id))
            .map(|p| p.download_size_bytes)
            .sum();
        pf.download_size_bytes.saturating_add(extra)
    }

    /// Toggles selection of an optional audio package.
    pub fn toggle_optional_package(&mut self, pkg_id: &str, cx: &mut Context<Self>) {
        if !self.selected_optional_packages.remove(pkg_id) {
            self.selected_optional_packages.insert(pkg_id.to_string());
        }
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
        let selected_runner = self
            .runner_dropdown
            .read(cx)
            .selected_item()
            .cloned();
        let preset_id = self
            .preset_dropdown
            .read(cx)
            .selected_item()
            .and_then(|o| o.id.clone());
        let selected_optional: Vec<String> = self.selected_optional_packages.iter().cloned().collect();

        let req = build_modal_submit_request(
            &self.game_id,
            &install_dir,
            &executable_path,
            &prefix_dir,
            existing,
            skip_hash,
            verify_on_import,
            selected_runner.as_deref(),
            preset_id,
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
            self.runner_dropdown.read(cx).focus_handle(cx),
            self.preset_dropdown.read(cx).focus_handle(cx),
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

