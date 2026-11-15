//! Compact Proton / Wine Runner Manager panel for the Dynamic Island Menu.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::ExternalTarget;
use hyperx_ui_kit::{Button, ButtonSize, ButtonTone, DesignTokens, TextInput, ThemeExt};

use crate::state::runners::{
    RunnersEntity, runner_family_directory, runner_filter_matches, runner_version_directory,
};
use crate::state::session::SessionEntity;

/// Dynamic Island Runner / Proton Manager panel with persistent version filter.
pub struct IslandRunnersPanel {
    backend: Arc<dyn LauncherBackend>,
    runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    filter_input: Entity<TextInput>,
    selected_group_index: usize,
}

impl IslandRunnersPanel {
    /// Creates a new `IslandRunnersPanel` with a persistent search input.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        runners: Entity<RunnersEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_input = cx.new(|cx| TextInput::new(cx).placeholder("Filter Proton / Wine..."));
        cx.observe(&filter_input, |_, _, cx| cx.notify()).detach();
        cx.observe(&runners, |_, _, cx| cx.notify()).detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            runners,
            session,
            filter_input,
            selected_group_index: 0,
        }
    }

    /// Accessor for the persistent version filter input entity.
    pub fn filter_input(&self) -> &Entity<TextInput> {
        &self.filter_input
    }

    /// Selects a runner family group tab by index.
    pub fn select_group(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.selected_group_index = idx;
        cx.notify();
    }

    /// Opens a runner directory using the backend external opener.
    pub fn open_runner_directory(&self, dir_path: String, cx: &mut App) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |cx| {
            if let Err(err) = backend.open_external(ExternalTarget::OpenDir(dir_path)).await {
                let _ = session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to open runner folder",
                        true,
                        Some(err.to_string()),
                        "ui::runners",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Returns all focus handles owned by child inputs in this panel.
    pub fn active_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        vec![self.filter_input.focus_handle(cx)]
    }

    fn install_runner(&self, version: String, cx: &mut App) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |cx| {
            if let Err(err) = backend.install_runner(&version).await {
                let _ = session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Runner install failed",
                        true,
                        Some(err.to_string()),
                        "ui::runners",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn remove_runner(&self, version: String, cx: &mut App) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |cx| {
            if let Err(err) = backend.remove_runner(&version).await {
                let _ = session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Runner removal failed",
                        true,
                        Some(err.to_string()),
                        "ui::runners",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for IslandRunnersPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let groups = self.runners.read(cx).runner_groups.clone();
        let default_install_dir = self
            .session
            .read(cx)
            .global_settings
            .default_install_dir
            .clone();
        let filter_query = self.filter_input.read(cx).text().to_string();

        let safe_group_idx = if groups.is_empty() {
            0
        } else {
            self.selected_group_index.min(groups.len() - 1)
        };
        let active_group = groups.get(safe_group_idx);

        let mut group_pills = div().flex().flex_wrap().items_center().gap(t.scale.space_xs());
        for (idx, group) in groups.iter().enumerate() {
            let selected = idx == safe_group_idx;
            group_pills = group_pills.child(
                div()
                    .id(("island_runner_group", idx))
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xxs())
                    .rounded(t.radius.full)
                    .border_1()
                    .border_color(if selected {
                        t.colors.accent_primary
                    } else {
                        t.colors.border_subtle
                    })
                    .bg(if selected {
                        t.colors.bg_surface_elevated
                    } else {
                        t.colors.bg_surface
                    })
                    .text_size(t.typography.xs())
                    .font_weight(if selected {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .text_color(if selected {
                        t.colors.text_primary
                    } else {
                        t.colors.text_secondary
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_group(idx, cx);
                    }))
                    .child(group.name.clone()),
            );
        }

        let family_dir = active_group
            .map(|g| runner_family_directory(&default_install_dir, &g.name))
            .unwrap_or_else(|| runner_family_directory(&default_install_dir, ""));

        let mut root = div()
            .id("island_runners_panel")
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_xs())
                    .child(group_pills)
                    .child(
                        Button::new("Open Dir")
                            .id("island_runner_open_family_dir")
                            .tone(ButtonTone::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_runner_directory(family_dir.clone(), cx);
                            })),
                    ),
            )
            .child(self.filter_input.clone());

        if let Some(group) = active_group {
            let filtered: Vec<_> = group
                .versions
                .iter()
                .filter(|v| runner_filter_matches(v, &filter_query))
                .cloned()
                .collect();

            if filtered.is_empty() {
                root = root.child(
                    div()
                        .p(t.scale.space_md())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child("No runner versions match your filter."),
                );
            } else {
                let mut list = div().flex().flex_col().gap(t.scale.space_xs());
                for (idx, rv) in filtered.into_iter().enumerate() {
                    let version = rv.version.clone();
                    let install_ver = version.clone();
                    let remove_ver = version.clone();
                    let version_dir =
                        runner_version_directory(&default_install_dir, &group.name, &version);
                    let pct = (rv.progress.clamp(0.0, 1.0) * 100.0) as u32;

                    let status_text: SharedString = if rv.installed {
                        "Installed".into()
                    } else if rv.downloading {
                        format!("Downloading {pct}%").into()
                    } else {
                        "Available".into()
                    };

                    let mut actions = div().flex().items_center().gap(t.scale.space_xxs());
                    if rv.installed {
                        actions = actions
                            .child(
                                Button::new("Folder")
                                    .id(("island_runner_open_ver", idx))
                                    .tone(ButtonTone::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_runner_directory(version_dir.clone(), cx);
                                    })),
                            )
                            .child(
                                Button::new("Remove")
                                    .id(("island_runner_remove", idx))
                                    .tone(ButtonTone::Danger)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.remove_runner(remove_ver.clone(), cx);
                                    })),
                            );
                    } else if rv.downloading {
                        actions = actions.child(
                            Button::new("Downloading...")
                                .id(("island_runner_downloading", idx))
                                .tone(ButtonTone::Secondary)
                                .size(ButtonSize::Sm)
                                .disabled(true),
                        );
                    } else {
                        actions = actions.child(
                            Button::new("Install")
                                .id(("island_runner_install", idx))
                                .tone(ButtonTone::Primary)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.install_runner(install_ver.clone(), cx);
                                })),
                        );
                    }

                    let mut card = div()
                        .p(t.scale.space_xs())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_primary)
                                                .truncate()
                                                .child(version),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .text_color(if rv.installed {
                                                    t.colors.accent_primary
                                                } else {
                                                    t.colors.text_muted
                                                })
                                                .child(status_text),
                                        ),
                                )
                                .child(actions),
                        );

                    if rv.downloading {
                        card = card.child(
                            div()
                                .w_full()
                                .h(t.scale.hud_progress_bar_height())
                                .rounded(t.radius.full)
                                .bg(t.colors.ring_track)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(rv.progress.clamp(0.0, 1.0)))
                                        .bg(t.colors.accent_primary),
                                ),
                        );
                    }

                    list = list.child(card);
                }
                root = root.child(list);
            }
        } else {
            root = root.child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("No compatibility runner groups available yet."),
            );
        }

        root
    }
}
