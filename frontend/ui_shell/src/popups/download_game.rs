//! Download / Import Existing game installation modal dialog for Linux.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, Styled, Window, div,
    prelude::FluentBuilder, relative,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{format_prefix_folder_name, DiskSpaceEstimate, GamePreflightInfo};
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};
use hyperx_ui_kit::modal::{ModalBackdrop, PopupFrame};
use hyperx_ui_kit::select_dropdown::SelectDropdown;
use hyperx_ui_kit::text_input::PathInput;
use hyperx_ui_kit::toggle_switch::ToggleSwitch;
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use super::{
    build_download_request, build_preset_dropdown_options, cycle_modal_focus,
    extract_runner_options, focusable_button, focusable_toggle, EnvPresetOption,
};
use crate::formatting::format_bytes;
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

fn parent_dir_of_path(path: &str) -> Option<String> {
    let trimmed = path.trim();
    let (parent, _) = trimmed
        .rsplit_once('/')
        .or_else(|| trimmed.rsplit_once('\\'))?;
    (!parent.is_empty()).then(|| parent.to_string())
}

/// Modal view for installing or importing an existing game on Linux.
pub struct DownloadGameModal {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    runners: Entity<RunnersEntity>,
    game_id: String,
    install_dir_input: Entity<PathInput>,
    executable_path_input: Entity<PathInput>,
    prefix_dir_input: Entity<PathInput>,
    auto_default_install_dir: String,
    runner_dropdown: Entity<SelectDropdown<String>>,
    preset_dropdown: Entity<SelectDropdown<EnvPresetOption>>,
    existing_install_toggle: Entity<ToggleSwitch>,
    skip_hash_toggle: Entity<ToggleSwitch>,
    verify_on_import_toggle: Entity<ToggleSwitch>,
    disk_estimate: DiskSpaceEstimate,
    preflight: Option<GamePreflightInfo>,
    is_loading_preflight: bool,
    preflight_error: Option<String>,
    selected_optional_packages: HashSet<String>,
    preflight_generation: u64,
    is_submitting: bool,
    focus_handle: FocusHandle,
    existing_install_toggle_focus: FocusHandle,
    skip_hash_toggle_focus: FocusHandle,
    verify_on_import_toggle_focus: FocusHandle,
    cancel_button_focus: FocusHandle,
    submit_button_focus: FocusHandle,
    focused_control_idx: Option<usize>,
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

        cx.observe(&executable_path_input, |this, _, cx| {
            this.sync_install_dir_from_executable(cx);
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

    fn sync_install_dir_from_executable(&mut self, cx: &mut Context<Self>) {
        let exe = self.executable_path_input.read(cx).path(cx).trim().to_string();
        if !(exe.ends_with(".exe") || exe.ends_with(".EXE")) {
            return;
        }
        let current_install = self.install_dir_input.read(cx).path(cx).trim().to_string();
        let is_default = current_install.is_empty() || current_install == self.auto_default_install_dir;
        if let Some(parent) = parent_dir_of_path(&exe).filter(|_| is_default) {
            self.install_dir_input.update(cx, |pi, cx| {
                pi.set_path(parent, cx);
            });
        }
    }

    /// Sets the executable path and synchronizes the installation directory if applicable.
    pub fn set_executable_path(&mut self, path: impl Into<String>, cx: &mut Context<Self>) {
        self.executable_path_input.update(cx, |pi, cx| {
            pi.set_path(path, cx);
        });
        self.sync_install_dir_from_executable(cx);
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
        let skip_hash = self.skip_hash_toggle.read(cx).checked;
        let selected_runner = self
            .runner_dropdown
            .read(cx)
            .selected_item()
            .cloned();

        let mut req = build_download_request(
            &self.game_id,
            &install_dir,
            &executable_path,
            &prefix_dir,
            existing,
            skip_hash,
            selected_runner.as_deref(),
        );
        req.preset_id = self
            .preset_dropdown
            .read(cx)
            .selected_item()
            .and_then(|o| o.id.clone());
        req.verify_on_import = existing && self.verify_on_import_toggle.read(cx).checked;
        req.selected_optional_packages = if existing {
            Vec::new()
        } else {
            self.selected_optional_packages.iter().cloned().collect()
        };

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
                    let _ = this.update(cx, |modal, cx| {
                        modal.is_submitting = false;
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to install game: {err}"), true);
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
        ];
        if existing {
            handles.push(self.executable_path_input.read(cx).focus_handle(cx));
        }
        handles.extend(vec![
            self.install_dir_input.read(cx).focus_handle(cx),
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

impl Render for DownloadGameModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let existing_install = self.existing_install_toggle.read(cx).checked;
        let is_submitting = self.is_submitting;

        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .w_full();

        // 1. Import Existing toggle card
        let existing_card = div()
            .p(t.scale.space_md())
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.md)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_size(t.typography.body())
                            .text_color(t.colors.text_primary)
                            .child("Import Existing Installation"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Point to already installed files to skip downloading game archives."),
                    ),
            )
            .child(focusable_toggle(
                "download_existing_install_toggle",
                &self.existing_install_toggle_focus,
                self.existing_install_toggle.clone(),
                window,
                cx,
            ));

        body = body.child(existing_card);

        // 1.5 Executable Path (.exe) - visible when existing_install is true
        if existing_install {
            let exe_path_row = div()
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs())
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_secondary)
                        .child("Game Executable Path (.exe) *"),
                )
                .child(self.executable_path_input.clone());

            body = body.child(exe_path_row);
        }

        // 2. Installation Path
        let install_path_row = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(if existing_install {
                        "Existing Game Directory *"
                    } else {
                        "Target Installation Directory *"
                    }),
            )
            .child(self.install_dir_input.clone());

        body = body.child(install_path_row);

        // 3. Prefix Path
        let prefix_path_row = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child("Wine / Proton Prefix Directory *"),
            )
            .child(self.prefix_dir_input.clone());

        body = body.child(prefix_path_row);

        // 4. Linux Runner Selector
        let has_installed_runner = !self.runner_dropdown.read(cx).items.is_empty();
        let runner_warning = if !has_installed_runner {
            Some(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child("Belum ada Proton terpasang. Install Proton dari tab Proton terlebih dahulu."),
            )
        } else {
            None
        };
        let runner_row = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child("Compatibility Runner (Linux)"),
            )
            .child(self.runner_dropdown.clone())
            .children(runner_warning);

        body = body.child(runner_row);

        // 4.5 Environment Preset Selector & Verify Toggle (when existing_install is true)
        if existing_install {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_secondary)
                            .child("Environment Preset (Opsional / Manual Fallback)"),
                    )
                    .child(self.preset_dropdown.clone()),
            );

            body = body.child(
                div()
                    .p(t.scale.space_sm())
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.md)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Verify & Sync Version Now"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Optional: verify files and sync latest version state right after import."),
                            ),
                    )
                    .child(focusable_toggle(
                        "download_verify_on_import_toggle",
                        &self.verify_on_import_toggle_focus,
                        self.verify_on_import_toggle.clone(),
                        window,
                        cx,
                    )),
            );
        }

        // 5 & 6. Direct download preflight, Optional Audio Packs, Skip Hash, and Disk space estimate
        if !existing_install {
            if self.is_loading_preflight {
                body = body.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child("Fetching game manifest & sizing..."),
                );
            } else if let Some(err) = &self.preflight_error {
                body = body.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.warning)
                        .child(format!("Preflight check unavailable: {err}")),
                );
            } else if let Some(pf) = &self.preflight {
                if !pf.supports_direct_download {
                    body = body.child(
                        div()
                            .p(t.scale.space_sm())
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.warning)
                            .rounded(t.radius.md)
                            .text_size(t.typography.xs())
                            .text_color(t.colors.warning)
                            .child("Direct download is not supported for this game yet. Please enable 'Import Existing Installation' above."),
                    );
                }

                if !pf.optional_packages.is_empty() {
                    let mut packs_box = div()
                        .p(t.scale.space_sm())
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .rounded(t.radius.md)
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_secondary)
                                .child("Optional Packs (Audio / Quality)"),
                        );

                    for (idx, pkg) in pf.optional_packages.iter().enumerate() {
                        let pkg_id = pkg.id.clone();
                        let is_selected = self.selected_optional_packages.contains(&pkg_id);
                        packs_box = packs_box.child(
                            div()
                                .id(("optional_audio_pack", idx))
                                .px(t.scale.space_sm())
                                .py(t.scale.space_xs())
                                .rounded(t.radius.sm)
                                .bg(if is_selected {
                                    t.colors.bg_surface_elevated
                                } else {
                                    t.colors.transparent
                                })
                                .border_1()
                                .border_color(if is_selected {
                                    t.colors.accent_primary
                                } else {
                                    t.colors.border_subtle
                                })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_between()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_optional_package(&pkg_id, cx);
                                    }),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_primary)
                                        .child(format!(
                                            "{} {}",
                                            if is_selected { "[x]" } else { "[ ]" },
                                            pkg.label
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .child(format_bytes(pkg.download_size_bytes)),
                                ),
                        );
                    }

                    body = body.child(packs_box);
                }
            }

            let flags_row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_sm())
                        .child(focusable_toggle(
                            "download_skip_hash_toggle",
                            &self.skip_hash_toggle_focus,
                            self.skip_hash_toggle.clone(),
                            window,
                            cx,
                        ))
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child("Skip Hash Verification"),
                        ),
                );

            body = body.child(flags_row);

            let req_bytes = self.effective_required_bytes();
            let dl_bytes = self.effective_download_bytes();
            let free_bytes = self.disk_estimate.free_bytes;
            let used_bytes = self.disk_estimate.used_bytes;
            let insufficient_space = req_bytes > free_bytes;
            let deficit_bytes = req_bytes.saturating_sub(free_bytes);

            let req_label = if dl_bytes > 0 {
                format!(
                    "Required: {} (Download: {})",
                    format_bytes(req_bytes),
                    format_bytes(dl_bytes)
                )
            } else {
                format!("Required: {}", format_bytes(req_bytes))
            };

            let bar_element = if insufficient_space {
                div()
                    .w_full()
                    .h(t.scale.disk_bar_height())
                    .bg(t.colors.danger)
                    .rounded(t.radius.xs)
                    .overflow_hidden()
            } else {
                let total_disk = if used_bytes > 0 {
                    used_bytes.saturating_add(free_bytes).max(req_bytes).max(1)
                } else {
                    req_bytes.saturating_add(free_bytes).max(1)
                };
                let used_ratio = (used_bytes as f32 / total_disk as f32).clamp(0.0, 1.0);
                let game_ratio = (req_bytes as f32 / total_disk as f32)
                    .clamp(0.02, (1.0 - used_ratio).max(0.02));

                div()
                    .w_full()
                    .h(t.scale.disk_bar_height())
                    .bg(t.colors.bg_surface_elevated)
                    .rounded(t.radius.xs)
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .when(used_bytes > 0, |el| {
                        el.child(
                            div()
                                .h_full()
                                .w(relative(used_ratio))
                                .bg(t.colors.info),
                        )
                    })
                    .child(
                        div()
                            .h_full()
                            .w(relative(game_ratio))
                            .bg(t.colors.success),
                    )
            };

            let mut disk_section = div()
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(if insufficient_space {
                    t.colors.danger
                } else {
                    t.colors.border_subtle
                })
                .rounded(t.radius.md)
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .when(insufficient_space, |el| {
                                    el.child(
                                        div()
                                            .px(t.scale.space_xxs())
                                            .rounded(t.radius.xs)
                                            .bg(t.colors.danger)
                                            .text_size(t.typography.xs())
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.colors.text_on_accent)
                                            .child("!"),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(if insufficient_space {
                                            t.colors.danger
                                        } else {
                                            t.colors.text_secondary
                                        })
                                        .child(req_label),
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(if insufficient_space {
                                    t.colors.danger
                                } else {
                                    t.colors.text_muted
                                })
                                .child(format!("Available: {}", format_bytes(free_bytes))),
                        ),
                )
                .child(bar_element);

            if insufficient_space {
                disk_section = disk_section.child(
                    div()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.danger)
                        .child(format!(
                            "! Insufficient disk space: need {} more to install.",
                            format_bytes(deficit_bytes)
                        )),
                );
            } else {
                let remaining_free = free_bytes.saturating_sub(req_bytes);
                disk_section = disk_section.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .when(used_bytes > 0, |el| {
                                    el.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(t.scale.space_xxs())
                                            .child(
                                                div()
                                                    .size(t.scale.space_xs())
                                                    .rounded(t.radius.xs)
                                                    .bg(t.colors.info),
                                            )
                                            .child(
                                                div()
                                                    .text_size(t.typography.xs())
                                                    .text_color(t.colors.text_muted)
                                                    .child(format!("Used: {}", format_bytes(used_bytes))),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(t.scale.space_xxs())
                                        .child(
                                            div()
                                                .size(t.scale.space_xs())
                                                .rounded(t.radius.xs)
                                                .bg(t.colors.success),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .text_color(t.colors.text_muted)
                                                .child(format!("Game: {}", format_bytes(req_bytes))),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(format!("After install: {} free", format_bytes(remaining_free))),
                        ),
                );
            }

            body = body.child(disk_section);
        }

        // Footer buttons
        let submit_label = if is_submitting {
            "Processing..."
        } else if existing_install {
            "Import Game"
        } else {
            "Start Download"
        };

        let entity_cancel = cx.entity().clone();
        let cancel_btn = focusable_button(
            "download_game_cancel_btn",
            &self.cancel_button_focus,
            Button::secondary("Cancel")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost),
            window,
            cx,
            move |_window, cx| {
                entity_cancel.update(cx, |this, cx| {
                    this.close(cx);
                });
            },
        );

        let direct_unsupported = !existing_install
            && self
                .preflight
                .as_ref()
                .is_some_and(|p| !p.supports_direct_download);
        let insufficient_space =
            !existing_install && self.effective_required_bytes() > self.disk_estimate.free_bytes;

        let entity = cx.entity().clone();
        let submit_btn = focusable_button(
            "download_game_submit_btn",
            &self.submit_button_focus,
            Button::primary(submit_label)
                .size(ButtonSize::Sm)
                .disabled(is_submitting || direct_unsupported || insufficient_space)
                .tone(if existing_install {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Blue
                }),
            window,
            cx,
            move |_window, cx| {
                if direct_unsupported || insufficient_space {
                    return;
                }
                entity.update(cx, |this, cx| {
                    this.submit(cx);
                });
            },
        );

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_sm())
            .w_full()
            .child(cancel_btn)
            .child(submit_btn);

        let title = if self.game_id.is_empty() {
            "Install Game".to_string()
        } else {
            format!("Install Game: {}", self.game_id)
        };

        let entity_for_close = cx.entity().clone();
        let entity_for_backdrop = cx.entity().clone();

        let frame = PopupFrame::new(title, body)
            .footer(footer)
            .max_width(t.scale.modal_max_width())
            .on_close(move |_window, cx| {
                entity_for_close.update(cx, |this, cx| {
                    this.close(cx);
                });
            });

        div()
            .id("download_game_modal_root")
            .absolute()
            .inset_0()
            .size_full()
            .track_focus(&self.focus_handle)
            .key_context("download_game_modal")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "tab" {
                    this.cycle_focus(event.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "enter" {
                    let cancel_focused = this.cancel_button_focus.is_focused(window);
                    let input_focused = this
                        .install_dir_input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                        || this
                            .prefix_dir_input
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                    let existing = this.existing_install_toggle.read(cx).checked;
                    let direct_unsupported = !existing
                        && this
                            .preflight
                            .as_ref()
                            .is_some_and(|p| !p.supports_direct_download);
                    let insufficient_space =
                        !existing && this.effective_required_bytes() > this.disk_estimate.free_bytes;
                    if input_focused
                        && !cancel_focused
                        && !this.is_submitting
                        && !direct_unsupported
                        && !insufficient_space
                    {
                        this.submit(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(
                ModalBackdrop::new(frame).on_close(move |_window, cx| {
                    entity_for_backdrop.update(cx, |this, cx| {
                        this.close(cx);
                    });
                }),
            )
    }
}
