//! Linux compatibility runners management full page view.

use std::ops::Range;
use std::sync::Arc;

use gpui::{
    App, AppContext, Context, ElementId, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Window, div,
    uniform_list,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::RunnerVersion;
use hyperx_ui_kit::button::{Button, ButtonTone};
use hyperx_ui_kit::text_input::TextInput;
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use super::runner_filter_matches;
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;

/// Linux compatibility runner manager page view.
pub struct RunnersPage {
    backend: Arc<dyn LauncherBackend>,
    runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    filter_input: Entity<TextInput>,
    selected_group_index: usize,
    focus_handle: FocusHandle,
}

impl RunnersPage {
    /// Creates a new `RunnersPage` with a persistent filter box entity.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        runners: Entity<RunnersEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.placeholder = "Filter runner versions (e.g. Proton-GE, Wine)...".into();
            ti
        });

        cx.observe(&runners, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe(&filter_input, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            runners,
            session,
            filter_input,
            selected_group_index: 0,
            focus_handle: cx.focus_handle(),
        }
    }

    /// Accessor for the filter input entity.
    pub fn filter_input(&self) -> &Entity<TextInput> {
        &self.filter_input
    }

    /// Selects active runner group index.
    pub fn select_group(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.selected_group_index = idx;
        cx.notify();
    }

    /// Dispatches runner installation task.
    fn install_runner(&self, version: String, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let ver_label = version.clone();
        let task = cx.background_executor().spawn(async move {
            backend.install_runner(&version).await
        });
        cx.spawn(async move |_this, cx| {
            match task.await {
                Ok(()) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Runner {ver_label} install initiated."), false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to install runner: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Dispatches runner removal task.
    fn remove_runner(&self, version: String, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let ver_label = version.clone();
        let task = cx.background_executor().spawn(async move {
            backend.remove_runner(&version).await
        });
        cx.spawn(async move |_this, cx| {
            match task.await {
                Ok(()) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Runner {ver_label} removed."), false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to remove runner: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
}

impl Focusable for RunnersPage {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RunnersPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let runners_read = self.runners.read(cx);
        let groups = &runners_read.runner_groups;
        let query = self.filter_input.read(cx).text().to_string();

        let active_group = groups.get(self.selected_group_index);

        let mut page = div()
            .id("runners_page_root")
            .track_focus(&self.focus_handle)
            .key_context("runners_page")
            .size_full()
            .flex()
            .bg(t.colors.bg_surface);

        // Left Column: Runner Group Sidebar
        let mut group_nav = div()
            .id("runners_group_nav")
            .w(t.scale.page_sidebar_width())
            .h_full()
            .p(t.scale.space_lg())
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .bg(t.colors.bg_sidebar)
            .border_r_1()
            .border_color(t.colors.border_subtle)
            .child(
                div()
                    .text_size(t.typography.title())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child("Compatibility"),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Linux Runner Families"),
            );

        let mut group_list = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xs());

        for (idx, group) in groups.iter().enumerate() {
            let is_selected = idx == self.selected_group_index;
            let group_btn = div()
                .id(ElementId::NamedInteger("runner_group_item".into(), idx as u64))
                .p(t.scale.space_sm())
                .rounded(t.radius.md)
                .bg(if is_selected {
                    t.colors.bg_surface_elevated
                } else {
                    t.colors.transparent
                })
                .border_1()
                .border_color(if is_selected {
                    t.colors.border_focus
                } else {
                    t.colors.transparent
                })
                .hover(|s| s.bg(t.colors.bg_surface_hover))
                .cursor_pointer()
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs())
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .font_weight(if is_selected {
                            gpui::FontWeight::BOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .text_color(if is_selected {
                            t.colors.accent_primary
                        } else {
                            t.colors.text_primary
                        })
                        .child(group.name.clone()),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child(format!("{} versions", group.versions.len())),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_group(idx, cx);
                }));

            group_list = group_list.child(group_btn);
        }

        group_nav = group_nav.child(group_list);
        page = page.child(group_nav);

        // Right Column: Version Catalog
        let mut content = div()
            .id("runners_content_pane")
            .flex_1()
            .h_full()
            .p(t.scale.space_xl())
            .flex()
            .flex_col()
            .gap(t.scale.space_lg())
            .bg(t.colors.bg_surface);

        if let Some(group) = active_group {
            let group_title = group.name.clone();
            let group_desc = group.description.clone();

            let header = div()
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.heading())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_primary)
                        .child(group_title),
                )
                .child(
                    div()
                        .text_size(t.typography.sm())
                        .text_color(t.colors.text_secondary)
                        .child(group_desc),
                );
            content = content.child(header);

            // Filter box
            let filter_box = div()
                .w_full()
                .child(self.filter_input.clone());
            content = content.child(filter_box);

            // Filtered versions
            let matching_versions: Vec<RunnerVersion> = group
                .versions
                .iter()
                .filter(|v| runner_filter_matches(v, &query))
                .cloned()
                .collect();

            if matching_versions.is_empty() {
                let empty_match = div()
                    .p(t.scale.space_xl())
                    .rounded(t.radius.lg)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.body())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("No matching runner releases"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .text_color(t.colors.text_secondary)
                            .child("Try clearing or broadening your search filter."),
                    );
                content = content.child(empty_match);
            } else {
                let count = matching_versions.len();
                let versions_copy = matching_versions.clone();
                let page_entity = cx.entity();

                let list = uniform_list(
                    "runners_uniform_version_list",
                    count,
                    move |range: Range<usize>, _window: &mut Window, cx: &mut App| {
                        let t = cx.tokens();
                        range
                            .map(|i| {
                                let v = &versions_copy[i];
                                let ver_name = v.version.clone();
                                let is_installed = v.installed;
                                let is_downloading = v.downloading;
                                let progress = v.progress;
                                let page_entity_inst = page_entity.clone();
                                let page_entity_rm = page_entity.clone();

                                let ver_name_inst = ver_name.clone();
                                let ver_name_rm = ver_name.clone();

                                div()
                                    .id(ElementId::NamedInteger("runner_ver_item".into(), i as u64))
                                    .p(t.scale.space_sm())
                                    .mb(t.scale.space_xs())
                                    .rounded(t.radius.md)
                                    .bg(t.colors.bg_surface_elevated)
                                    .border_1()
                                    .border_color(t.colors.border_subtle)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(t.scale.space_md())
                                            .child(
                                                div()
                                                    .text_size(t.typography.body())
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.colors.text_primary)
                                                    .child(ver_name),
                                            )
                                            .child(if is_installed {
                                                div()
                                                    .px(t.scale.space_xs())
                                                    .py(t.scale.space_xxs())
                                                    .rounded(t.radius.xs)
                                                    .bg(t.colors.bg_input)
                                                    .border_1()
                                                    .border_color(t.colors.success)
                                                    .text_size(t.typography.xs())
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t.colors.success)
                                                    .child("Installed ✓")
                                            } else if is_downloading {
                                                div()
                                                    .px(t.scale.space_xs())
                                                    .py(t.scale.space_xxs())
                                                    .rounded(t.radius.xs)
                                                    .bg(t.colors.accent_soft)
                                                    .border_1()
                                                    .border_color(t.colors.accent_primary)
                                                    .text_size(t.typography.xs())
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t.colors.accent_primary)
                                                    .child(format!("Downloading {:.0}%", progress * 100.0))
                                            } else {
                                                div()
                                                    .px(t.scale.space_xs())
                                                    .py(t.scale.space_xxs())
                                                    .rounded(t.radius.xs)
                                                    .bg(t.colors.bg_input)
                                                    .border_1()
                                                    .border_color(t.colors.border_subtle)
                                                    .text_size(t.typography.xs())
                                                    .text_color(t.colors.text_muted)
                                                    .child("Available")
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(t.scale.space_sm())
                                            .child(if is_installed {
                                                Button::new("Remove").tone(ButtonTone::Danger).on_click(
                                                    move |_, _win, cx| {
                                                        let ver = ver_name_rm.clone();
                                                        page_entity_rm.update(cx, |this, cx| {
                                                            this.remove_runner(ver, cx);
                                                        });
                                                    },
                                                )
                                            } else if is_downloading {
                                                Button::secondary("Downloading...").disabled(true)
                                            } else {
                                                Button::primary("Install").on_click(
                                                    move |_event, _win, cx| {
                                                        let ver = ver_name_inst.clone();
                                                        page_entity_inst.update(cx, |this, cx| {
                                                            this.install_runner(ver, cx);
                                                        });
                                                    },
                                                )
                                            }),
                                    )
                            })
                            .collect()
                    },
                )
                .flex_1();

                content = content.child(list);
            }
        } else {
            let empty_groups = div()
                .p(t.scale.space_xxl())
                .rounded(t.radius.lg)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_subtle)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(t.scale.space_sm())
                .child(
                    div()
                        .text_size(t.typography.title())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_primary)
                        .child("No Compatibility Runners Available"),
                )
                .child(
                    div()
                        .text_size(t.typography.body())
                        .text_color(t.colors.text_secondary)
                        .child("Check network connectivity or backend runner catalog configuration."),
                );
            content = content.child(empty_groups);
        }

        page = page.child(content);
        page
    }
}
