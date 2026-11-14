//! Repository Manager modal dialog listing manifest catalogs with enable/disable toggles.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, ElementId, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, Styled, Window, div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::ActivePopup;
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};
use hyperx_ui_kit::modal::{ModalBackdrop, PopupFrame};
use hyperx_ui_kit::toggle_switch::ToggleSwitch;
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use super::{cycle_modal_focus, focusable_button, focusable_toggle};
use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::session::SessionEntity;

/// Repository Manager modal popup view.
pub struct RepoManagerModal {
    backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    focus_handle: FocusHandle,
    add_repo_focus: FocusHandle,
    close_focus: FocusHandle,
    focused_control_idx: Option<usize>,
    repo_toggles: Vec<(String, Entity<ToggleSwitch>, FocusHandle)>,
}

impl RepoManagerModal {
    /// Creates a new `RepoManagerModal` and initializes toggle entities for each configured repository.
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
        let add_repo_focus = cx.focus_handle();
        let close_focus = cx.focus_handle();
        let mut modal = Self {
            backend,
            library: library.clone(),
            navigation,
            session,
            focus_handle,
            add_repo_focus,
            close_focus,
            focused_control_idx: None,
            repo_toggles: Vec::new(),
        };

        modal.sync_repos(cx);

        // Keep toggles in sync with library repository mutations
        cx.observe(&library, |this, _, cx| {
            this.sync_repos(cx);
            cx.notify();
        })
        .detach();

        modal
    }

    /// Synchronizes toggle entities with the current repositories in `LibraryEntity`.
    pub fn sync_repos(&mut self, cx: &mut Context<Self>) {
        let repos = self.library.read(cx).repositories.clone();

        // 1. Update existing toggles or create new ones
        for repo in &repos {
            if let Some((_, toggle_entity, _)) =
                self.repo_toggles.iter().find(|(id, _, _)| id == &repo.id)
            {
                toggle_entity.update(cx, |t, cx| {
                    if t.checked != repo.enabled {
                        t.checked = repo.enabled;
                        cx.notify();
                    }
                });
            } else {
                let repo_id = repo.id.clone();
                let backend = Arc::clone(&self.backend);
                let session = self.session.clone();
                let library = self.library.clone();
                let toggle = cx.new(|_| {
                    ToggleSwitch::new(repo.enabled).on_toggle(move |enabled, _window, cx| {
                        let backend = Arc::clone(&backend);
                        let session = session.clone();
                        let library = library.clone();
                        let repo_id_task = repo_id.clone();
                        let repo_id_update = repo_id.clone();
                        let task = cx.background_executor().spawn(async move {
                            backend.toggle_manifest(&repo_id_task, enabled).await
                        });
                        cx.spawn(async move |_this, cx| {
                            match task.await {
                                Ok(()) => {
                                    library.update(cx, |lib, cx| {
                                        if let Some(r) =
                                            lib.repositories.iter_mut().find(|r| r.id == repo_id_update)
                                        {
                                            r.enabled = enabled;
                                        }
                                        cx.notify();
                                    });
                                }
                                Err(err) => {
                                    session.update(cx, |sess, cx| {
                                        sess.push_toast(
                                            format!("Failed to toggle repository: {err}"),
                                            true,
                                        );
                                        cx.notify();
                                    });
                                }
                            }
                        })
                        .detach();
                    })
                });
                let toggle_focus = cx.focus_handle();
                self.repo_toggles
                    .push((repo.id.clone(), toggle, toggle_focus));
            }
        }

        // 2. Retain only active repositories
        self.repo_toggles
            .retain(|(id, _, _)| repos.iter().any(|r| &r.id == id));
    }

    /// Moves initial focus into the repository manager modal when opened.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, _, first_toggle_focus)) = self.repo_toggles.first() {
            first_toggle_focus.focus(window, cx);
        } else {
            self.add_repo_focus.focus(window, cx);
        }
        self.focused_control_idx = Some(0);
        cx.notify();
    }

    /// Closes the repository manager modal returning to None.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }

    /// Opens the Add Repository modal popup.
    pub fn open_add_repo(&mut self, cx: &mut Context<Self>) {
        self.navigation.update(cx, |nav, cx| {
            nav.open_popup(ActivePopup::AddRepo);
            cx.notify();
        });
        cx.notify();
    }

    /// Cycles focus across repository toggles and action buttons with Tab / Shift+Tab.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut handles: Vec<FocusHandle> = self
            .repo_toggles
            .iter()
            .map(|(_, _, focus)| focus.clone())
            .collect();
        handles.push(self.add_repo_focus.clone());
        handles.push(self.close_focus.clone());
        cycle_modal_focus(&mut self.focused_control_idx, &handles, reverse, window, cx);
        cx.notify();
    }
}

impl Focusable for RepoManagerModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RepoManagerModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let repos = self.library.read(cx).repositories.clone();

        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .w_full();

        // Subtitle / description
        body = body.child(
            div()
                .text_size(t.typography.body())
                .text_color(t.colors.text_secondary)
                .child("Manage game catalogs and community manifest sources."),
        );

        // Repositories list container
        let mut list_container = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .w_full();

        if repos.is_empty() {
            list_container = list_container.child(
                div()
                    .p(t.scale.space_lg())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .text_size(t.typography.body())
                    .text_color(t.colors.text_muted)
                    .child("No repositories configured. Click '+ Add Repository' below to add one."),
            );
        } else {
            for repo in &repos {
                let toggle_widget = self
                    .repo_toggles
                    .iter()
                    .find(|(id, _, _)| id == &repo.id)
                    .map(|(_, toggle_entity, toggle_focus)| {
                        focusable_toggle(
                            ElementId::Name(format!("repo_toggle_{}", repo.id).into()),
                            toggle_focus,
                            toggle_entity.clone(),
                            window,
                            cx,
                        )
                    });

                let repo_item = div()
                    .id(ElementId::Name(format!("repo_item_{}", repo.id).into()))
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
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_sm())
                                    .child(
                                        div()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_size(t.typography.body())
                                            .text_color(t.colors.text_primary)
                                            .child(repo.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .px(t.scale.space_xs())
                                            .py(t.scale.space_xxs())
                                            .rounded(t.radius.xs)
                                            .bg(t.colors.bg_surface_elevated)
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child(format!("{} games", repo.game_count)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(format!("{} ({})", repo.url, repo.branch)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_sm())
                            .children(toggle_widget),
                    );

                list_container = list_container.child(repo_item);
            }
        }

        body = body.child(list_container);

        // Footer action row
        let nav_add = self.navigation.clone();
        let add_btn = focusable_button(
            "repo_manager_add_btn",
            &self.add_repo_focus,
            Button::primary("+ Add Repository")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Primary),
            window,
            cx,
            move |_window, cx| {
                nav_add.update(cx, |nav, cx| {
                    nav.open_popup(ActivePopup::AddRepo);
                    cx.notify();
                });
            },
        );

        let nav_close = self.navigation.clone();
        let close_btn = focusable_button(
            "repo_manager_close_btn",
            &self.close_focus,
            Button::secondary("Close")
                .size(ButtonSize::Sm)
                .tone(ButtonTone::Ghost),
            window,
            cx,
            move |_window, cx| {
                nav_close.update(cx, |nav, cx| {
                    nav.close_popup();
                    cx.notify();
                });
            },
        );

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(add_btn)
            .child(close_btn);

        let nav_for_close = self.navigation.clone();
        let nav_for_backdrop = self.navigation.clone();

        let frame = PopupFrame::new("Repository Manager", body)
            .footer(footer)
            .max_width(t.scale.modal_max_width())
            .on_close(move |_window, cx| {
                nav_for_close.update(cx, |nav, cx| {
                    nav.close_popup();
                    cx.notify();
                });
            });

        div()
            .id("repo_manager_modal_root")
            .absolute()
            .inset_0()
            .size_full()
            .track_focus(&self.focus_handle)
            .key_context("repo_manager_modal")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "tab" {
                    this.cycle_focus(event.keystroke.modifiers.shift, window, cx);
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
