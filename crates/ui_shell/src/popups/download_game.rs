//! Download / Import Existing game installation modal dialog for Linux.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, Window, div, relative,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::DiskSpaceEstimate;
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};
use hyperx_ui_kit::modal::{ModalBackdrop, PopupFrame};
use hyperx_ui_kit::select_dropdown::SelectDropdown;
use hyperx_ui_kit::text_input::PathInput;
use hyperx_ui_kit::toggle_switch::ToggleSwitch;
use hyperx_ui_kit::tokens::ThemeExt;

use super::{build_download_request, cycle_modal_focus};
use crate::formatting::format_bytes;
use crate::state::navigation::NavigationEntity;
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;

/// Modal view for installing or importing an existing game on Linux.
pub struct DownloadGameModal {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    runners: Entity<RunnersEntity>,
    game_id: String,
    install_dir_input: Entity<PathInput>,
    prefix_dir_input: Entity<PathInput>,
    runner_dropdown: Entity<SelectDropdown<String>>,
    existing_install_toggle: Entity<ToggleSwitch>,
    skip_hash_toggle: Entity<ToggleSwitch>,
    ignore_updates_toggle: Entity<ToggleSwitch>,
    disk_estimate: DiskSpaceEstimate,
    is_submitting: bool,
    focus_handle: FocusHandle,
    cancel_button_focus: FocusHandle,
    submit_button_focus: FocusHandle,
    focused_control_idx: usize,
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
        let focus_handle = cx.focus_handle();

        let install_dir_input = cx.new(|cx| PathInput::new(true, cx));
        let prefix_dir_input = cx.new(|cx| PathInput::new(true, cx));

        let current_runners = runners.read(cx).runner_groups.clone();
        let mut runner_options: Vec<String> = current_runners
            .iter()
            .flat_map(|g| g.versions.iter().map(|v| v.version.clone()))
            .collect();
        if runner_options.is_empty() {
            runner_options = vec![
                "Proton-GE-9-20".into(),
                "Proton-Experimental".into(),
                "Wine-GE-8-26".into(),
                "System Wine".into(),
            ];
        }

        let runner_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                runner_options,
                |v: &String| v.clone().into(),
                cx,
            );
            dd.selected_index = Some(0);
            dd
        });

        let existing_install_toggle = cx.new(|_| ToggleSwitch::new(false));
        let skip_hash_toggle = cx.new(|_| ToggleSwitch::new(false));
        let ignore_updates_toggle = cx.new(|_| ToggleSwitch::new(false));

        // Default Linux disk space estimate stub (e.g. 45 GB required, 120 GB free)
        let disk_estimate = DiskSpaceEstimate {
            used_bytes: 0,
            required_bytes: 45 * 1024 * 1024 * 1024,
            free_bytes: 120 * 1024 * 1024 * 1024,
        };

        let cancel_button_focus = cx.focus_handle();
        let submit_button_focus = cx.focus_handle();

        Self {
            backend,
            navigation,
            session,
            runners,
            game_id: String::new(),
            install_dir_input,
            prefix_dir_input,
            runner_dropdown,
            existing_install_toggle,
            skip_hash_toggle,
            ignore_updates_toggle,
            disk_estimate,
            is_submitting: false,
            focus_handle,
            cancel_button_focus,
            submit_button_focus,
            focused_control_idx: 0,
        }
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
        self.focused_control_idx = 0;

        let current_runners = self.runners.read(cx).runner_groups.clone();
        let mut runner_options: Vec<String> = current_runners
            .iter()
            .flat_map(|g| g.versions.iter().map(|v| v.version.clone()))
            .collect();
        if runner_options.is_empty() {
            runner_options = vec![
                "Proton-GE-9-20".into(),
                "Proton-Experimental".into(),
                "Wine-GE-8-26".into(),
                "System Wine".into(),
            ];
        }
        self.runner_dropdown.update(cx, |dd, cx| {
            dd.items = runner_options;
            if dd.selected_index.is_none() {
                dd.selected_index = Some(0);
            }
            cx.notify();
        });

        let install_path = if default_install_dir.is_empty() {
            format!("/home/games/{}", game_id)
        } else {
            format!("{}/{}", default_install_dir.trim_end_matches('/'), game_id)
        };

        let prefix_path = if default_prefix_dir.is_empty() {
            format!("/home/prefixes/{}", game_id)
        } else {
            format!("{}/{}", default_prefix_dir.trim_end_matches('/'), game_id)
        };

        self.install_dir_input.update(cx, |pi, cx| {
            pi.set_path(install_path, cx);
        });

        self.prefix_dir_input.update(cx, |pi, cx| {
            pi.set_path(prefix_path, cx);
        });

        self.existing_install_toggle.update(cx, |t, cx| {
            t.checked = false;
            cx.notify();
        });
        self.skip_hash_toggle.update(cx, |t, cx| {
            t.checked = false;
            cx.notify();
        });
        self.ignore_updates_toggle.update(cx, |t, cx| {
            t.checked = false;
            cx.notify();
        });

        cx.notify();
    }

    /// Submits the download or existing game import request.
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        if self.is_submitting {
            return;
        }

        let install_dir = self.install_dir_input.read(cx).path(cx).to_string();
        let prefix_dir = self.prefix_dir_input.read(cx).path(cx).to_string();
        let existing = self.existing_install_toggle.read(cx).checked;
        let skip_hash = self.skip_hash_toggle.read(cx).checked;
        let ignore_updates = self.ignore_updates_toggle.read(cx).checked;

        let req = build_download_request(
            &self.game_id,
            &install_dir,
            &prefix_dir,
            existing,
            skip_hash,
            ignore_updates,
        );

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

    /// Cycles focus through inputs and buttons with Tab / Shift+Tab.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let handles = vec![
            self.install_dir_input.read(cx).focus_handle(cx),
            self.prefix_dir_input.read(cx).focus_handle(cx),
            self.runner_dropdown.read(cx).focus_handle(cx),
            self.cancel_button_focus.clone(),
            self.submit_button_focus.clone(),
        ];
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(self.existing_install_toggle.clone());

        body = body.child(existing_card);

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
            .child(self.runner_dropdown.clone());

        body = body.child(runner_row);

        // 5. Advanced Flags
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
                    .child(self.skip_hash_toggle.clone())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child("Skip Hash Verification"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .child(self.ignore_updates_toggle.clone())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child("Ignore Updates"),
                    ),
            );

        body = body.child(flags_row);

        // 6. Disk space estimate section
        let total_est = (self.disk_estimate.required_bytes + self.disk_estimate.free_bytes).max(1);
        let ratio = (self.disk_estimate.required_bytes as f32 / total_est as f32).clamp(0.05, 0.95);

        let disk_section = div()
            .p(t.scale.space_md())
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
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
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child(format!(
                                "Required: {}",
                                format_bytes(self.disk_estimate.required_bytes)
                            )),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(format!(
                                "Available: {}",
                                format_bytes(self.disk_estimate.free_bytes)
                            )),
                    ),
            )
            .child(
                // Usage ratio bar
                div()
                    .w_full()
                    .h(t.scale.disk_bar_height())
                    .bg(t.colors.bg_surface_elevated)
                    .rounded(t.radius.xs)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(ratio))
                            .rounded(t.radius.xs)
                            .bg(t.colors.accent_primary),
                    ),
            );

        body = body.child(disk_section);

        // Footer buttons
        let submit_label = if is_submitting {
            "Processing..."
        } else if existing_install {
            "Import Game"
        } else {
            "Start Download"
        };

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.scale.space_sm())
            .w_full()
            .child(
                Button::secondary("Cancel")
                    .size(ButtonSize::Sm)
                    .tone(ButtonTone::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close(cx);
                    })),
            )
            .child(
                Button::primary(submit_label)
                    .size(ButtonSize::Sm)
                    .tone(if existing_install {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Blue
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.submit(cx);
                    })),
            );

        let title = if self.game_id.is_empty() {
            "Install Game".to_string()
        } else {
            format!("Install Game: {}", self.game_id)
        };

        let nav_for_close = self.navigation.clone();
        let nav_for_backdrop = self.navigation.clone();

        let frame = PopupFrame::new(title, body)
            .footer(footer)
            .max_width(t.scale.modal_max_width())
            .on_close(move |_window, cx| {
                nav_for_close.update(cx, |nav, cx| {
                    nav.close_popup();
                    cx.notify();
                });
            });

        div()
            .id("download_game_modal_root")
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
                    if this.focused_control_idx == 3 {
                        this.close(cx);
                    } else if this.focused_control_idx == 4 {
                        this.submit(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(
                ModalBackdrop::new(frame).on_close(move |_window, cx| {
                    nav_for_backdrop.update(cx, |nav, cx| {
                        nav.close_popup();
                        cx.notify();
                    });
                }),
            )
    }
}
