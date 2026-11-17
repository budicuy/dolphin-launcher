//! Add Repository modal popup view with validation and return-transition to `RepoManager`.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, Window, div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{ActivePopup, RepoEntry};
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};
use hyperx_ui_kit::modal::{ModalBackdrop, PopupFrame};
use hyperx_ui_kit::text_input::TextInput;
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use super::{cycle_modal_focus, focusable_button, validate_repo_form};
use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::session::SessionEntity;

/// Modal dialog for adding a new repository manifest source.
pub struct AddRepoModal {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    library: Entity<LibraryEntity>,
    url_input: Entity<TextInput>,
    branch_input: Entity<TextInput>,
    name_input: Entity<TextInput>,
    error_message: Option<String>,
    is_submitting: bool,
    focus_handle: FocusHandle,
    cancel_button_focus: FocusHandle,
    submit_button_focus: FocusHandle,
    focused_control_idx: Option<usize>,
}

impl AddRepoModal {
    /// Creates and initializes the `AddRepoModal` with input controls created once.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        library: Entity<LibraryEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        let focus_handle = cx.focus_handle();
        let cancel_button_focus = cx.focus_handle();
        let submit_button_focus = cx.focus_handle();

        let url_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "https://github.com/... or https://.../manifest.json".into();
            ti
        });

        let branch_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "main (optional)".into();
            ti
        });

        let name_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "Community Catalog (optional)".into();
            ti
        });

        Self {
            backend,
            navigation,
            session,
            library,
            url_input,
            branch_input,
            name_input,
            error_message: None,
            is_submitting: false,
            focus_handle,
            cancel_button_focus,
            submit_button_focus,
            focused_control_idx: None,
        }
    }

    /// Moves initial focus into the repository URL field when the modal opens.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.url_input.read(cx).focus_handle(cx).focus(window, cx);
        self.focused_control_idx = Some(0);
        cx.notify();
    }

    /// Returns the currently tracked focus index inside the modal.
    pub fn focused_control_idx(&self) -> Option<usize> {
        self.focused_control_idx
    }

    /// Returns the URL input focus handle.
    pub fn url_input_focus(&self, cx: &App) -> FocusHandle {
        self.url_input.read(cx).focus_handle(cx)
    }

    /// Returns the branch input focus handle.
    pub fn branch_input_focus(&self, cx: &App) -> FocusHandle {
        self.branch_input.read(cx).focus_handle(cx)
    }

    /// Resets all form fields and error state.
    pub fn reset_form(&mut self, cx: &mut Context<Self>) {
        self.url_input.update(cx, |input, cx| {
            input.set_text(String::new(), cx);
            cx.notify();
        });
        self.branch_input.update(cx, |input, cx| {
            input.set_text(String::new(), cx);
            cx.notify();
        });
        self.name_input.update(cx, |input, cx| {
            input.set_text(String::new(), cx);
            cx.notify();
        });
        self.error_message = None;
        self.is_submitting = false;
        self.focused_control_idx = None;
        cx.notify();
    }

    /// Submits the repository form after rigorous input validation.
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        let url = self.url_input.read(cx).text().to_string();
        let branch = self.branch_input.read(cx).text().to_string();
        let name = self.name_input.read(cx).text().to_string();

        match validate_repo_form(&url, &branch, &name) {
            Err(err_msg) => {
                self.error_message = Some(err_msg);
                cx.notify();
            }
            Ok(req) => {
                self.error_message = None;
                self.is_submitting = true;
                cx.notify();

                let backend = Arc::clone(&self.backend);
                let session = self.session.clone();
                let navigation = self.navigation.clone();
                let library = self.library.clone();

                let task = cx.background_executor().spawn(async move {
                    backend.add_repository(req).await
                });

                cx.spawn(async move |this, cx| {
                    match task.await {
                        Ok(repo_info) => {
                            let _ = this.update(cx, |modal, cx| {
                                modal.is_submitting = false;
                                modal.reset_form(cx);
                                cx.notify();
                            });

                            // Add to local library repository state
                            library.update(cx, |lib, cx| {
                                if !lib.repositories.iter().any(|r| r.id == repo_info.id) {
                                    lib.repositories.push(RepoEntry {
                                        id: repo_info.id.clone(),
                                        name: repo_info.name.clone(),
                                        url: repo_info.url.clone(),
                                        branch: repo_info.branch.clone(),
                                        enabled: true,
                                        game_count: repo_info.game_count,
                                    });
                                }
                                cx.notify();
                            });

                            session.update(cx, |sess, cx| {
                                sess.push_toast(
                                    format!("Repository '{}' added successfully.", repo_info.name),
                                    false,
                                );
                                cx.notify();
                            });

                            // Transition cleanly back to RepoManager
                            navigation.update(cx, |nav, cx| {
                                nav.open_popup(ActivePopup::RepoManager);
                                cx.notify();
                            });
                        }
                        Err(err) => {
                            let _ = this.update(cx, |modal, cx| {
                                modal.is_submitting = false;
                                modal.error_message = Some(format!("Failed to add repository: {err}"));
                                cx.notify();
                            });

                            session.update(cx, |sess, cx| {
                                sess.push_toast(format!("Failed to add repository: {err}"), true);
                                cx.notify();
                            });
                        }
                    }
                })
                .detach();
            }
        }
    }

    /// Cancels or navigates back to `ActivePopup::RepoManager`.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.reset_form(cx);
        self.navigation.update(cx, |nav, cx| {
            nav.open_popup(ActivePopup::RepoManager);
            cx.notify();
        });
        cx.notify();
    }

    /// Cycles focus through inputs and buttons.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let handles = vec![
            self.url_input.read(cx).focus_handle(cx),
            self.branch_input.read(cx).focus_handle(cx),
            self.name_input.read(cx).focus_handle(cx),
            self.cancel_button_focus.clone(),
            self.submit_button_focus.clone(),
        ];
        cycle_modal_focus(&mut self.focused_control_idx, &handles, reverse, window, cx);
        cx.notify();
    }
}

impl Focusable for AddRepoModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AddRepoModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .w_full();

        // Optional inline error banner
        if let Some(ref err) = self.error_message {
            let error_banner = div()
                .p(t.scale.space_sm())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(t.colors.danger)
                .rounded(t.radius.sm)
                .text_size(t.typography.xs())
                .text_color(t.colors.danger)
                .child(err.clone());

            body = body.child(error_banner);
        }

        // Field 1: URL
        let url_field = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child("Repository URL *"),
            )
            .child(self.url_input.clone());

        // Field 2: Branch
        let branch_field = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child("Branch Override (Optional)"),
            )
            .child(self.branch_input.clone());

        // Field 3: Display Name
        let name_field = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child("Catalog Name (Optional)"),
            )
            .child(self.name_input.clone());

        body = body.child(url_field).child(branch_field).child(name_field);

        // Footer action buttons
        let is_submitting = self.is_submitting;

        let entity_cancel = cx.entity().clone();
        let cancel_btn = focusable_button(
            "add_repo_cancel_btn",
            &self.cancel_button_focus,
            Button::secondary("Back to Repositories")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost),
            window,
            cx,
            move |_window, cx| {
                entity_cancel.update(cx, |modal, cx| {
                    modal.cancel(cx);
                });
            },
        );

        let entity_submit = cx.entity().clone();
        let submit_btn = focusable_button(
            "add_repo_submit_btn",
            &self.submit_button_focus,
            Button::primary(if is_submitting { "Adding..." } else { "Add Repository" })
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Primary),
            window,
            cx,
            move |_window, cx| {
                entity_submit.update(cx, |modal, cx| {
                    if !modal.is_submitting {
                        modal.submit(cx);
                    }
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

        let nav_for_close = self.navigation.clone();
        let nav_for_backdrop = self.navigation.clone();

        let frame = PopupFrame::new("Add Repository Source", body)
            .footer(footer)
            .max_width(t.scale.modal_max_width())
            .on_close(move |_window, cx| {
                nav_for_close.update(cx, |nav, cx| {
                    nav.open_popup(ActivePopup::RepoManager);
                    cx.notify();
                });
            });

        div()
            .id("add_repo_modal_root")
            .absolute()
            .inset_0()
            .size_full()
            .track_focus(&self.focus_handle)
            .key_context("add_repo_modal")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.cancel(cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "tab" {
                    this.cycle_focus(event.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "enter" {
                    if !this.cancel_button_focus.is_focused(window) && !this.is_submitting {
                        this.submit(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .child(
                ModalBackdrop::new(frame).on_close(move |_window, cx| {
                    nav_for_backdrop.update(cx, |nav, cx| {
                        nav.open_popup(ActivePopup::RepoManager);
                        cx.notify();
                    });
                }),
            )
    }
}
