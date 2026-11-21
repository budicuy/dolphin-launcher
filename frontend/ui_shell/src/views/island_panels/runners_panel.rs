//! Compact Proton / Wine Runner Manager panel for the Dynamic Island Menu.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled,
    Window, div, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{ExternalTarget, GlobalSettingsPatch, RunnerGroup};
use hyperx_components::{
    Button, ButtonSize, ButtonTone, DesignTokens, SelectDropdown, TextInput, ThemeExt,
};

use crate::state::runners::{
    resolve_runner_family_directory, runner_filter_matches, RunnersEntity,
};
use crate::state::session::SessionEntity;
use crate::state::settings_helpers::{compute_runner_sync, settings_runner_options};

/// Dynamic Island Runner / Proton Manager panel with persistent version filter & Default Proton selector.
pub struct IslandRunnersPanel {
    backend: Arc<dyn LauncherBackend>,
    runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    filter_input: Entity<TextInput>,
    default_runner_dropdown: Entity<SelectDropdown<String>>,
    selected_group_index: usize,
    last_synced_runner_names: Vec<String>,
    last_synced_default_runner: String,
    pending_installs: HashSet<String>,
}

impl IslandRunnersPanel {
    /// Creates a new `IslandRunnersPanel` with a persistent search input and default runner dropdown.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        runners: Entity<RunnersEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_default_runner = session.read(cx).global_settings.default_runner.clone();
        let runner_groups = runners.read(cx).runner_groups.clone();
        let initial_runner_options = settings_runner_options(&runner_groups);
        let initial_runner_names = initial_runner_options.clone();
        let initial_runner_idx = crate::popups::sync_runner_selection_index(
            &initial_runner_options,
            &initial_default_runner,
        );

        let filter_input = cx.new(|cx| TextInput::new(cx).placeholder("Filter Proton / Wine..."));
        let backend_runner = Arc::clone(&backend);
        let session_runner = session.clone();
        let default_runner_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                initial_runner_options,
                |r| SharedString::from(r.clone()),
                cx,
            )
            .placeholder("Belum ada Proton terpasang")
            .on_select(move |runner_name: &String, _, cx| {
                let name = runner_name.clone();
                let backend = Arc::clone(&backend_runner);
                let session = session_runner.clone();
                cx.spawn(async move |_this, cx| {
                    let patch = GlobalSettingsPatch {
                        default_runner: Some(name),
                        ..Default::default()
                    };
                    if let Err(err) = backend.update_global_settings(patch).await {
                        session.update(cx, |sess, cx| {
                            sess.push_notification(
                                "Failed to save default runner",
                                true,
                                Some(err.to_string()),
                                "ui::runners",
                            );
                            cx.notify();
                        });
                    }
                })
                .detach();
            });
            dd.set_selected_index(initial_runner_idx, cx);
            dd
        });

        cx.observe(&filter_input, |_, _, cx| cx.notify()).detach();
        cx.observe(&runners, |this, runners_ent, cx| {
            let groups = runners_ent.read(cx).runner_groups.clone();
            this.sync_from_runners(&groups, cx);
            cx.notify();
        })
        .detach();
        cx.observe(&session, |this, sess, cx| {
            let next_default = sess.read(cx).global_settings.default_runner.clone();
            this.sync_default_runner_from_session(&next_default, cx);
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
            default_runner_dropdown,
            selected_group_index: 0,
            last_synced_runner_names: initial_runner_names,
            last_synced_default_runner: initial_default_runner,
            pending_installs: HashSet::new(),
        }
    }

    fn sync_default_runner_from_session(&mut self, next_runner: &str, cx: &mut Context<Self>) {
        if self.last_synced_default_runner == next_runner {
            return;
        }
        self.last_synced_default_runner = next_runner.to_string();
        let groups = &self.runners.read(cx).runner_groups;
        let opts = settings_runner_options(groups);
        let idx = crate::popups::sync_runner_selection_index(&opts, next_runner);
        self.default_runner_dropdown
            .update(cx, |dd, cx| dd.set_selected_index(idx, cx));
    }

    fn sync_from_runners(&mut self, groups: &[RunnerGroup], cx: &mut Context<Self>) {
        let default_runner = &self.session.read(cx).global_settings.default_runner;
        if let Some(update) =
            compute_runner_sync(&self.last_synced_runner_names, groups, default_runner)
        {
            self.last_synced_runner_names = update.names;
            self.default_runner_dropdown.update(cx, |dd, cx| {
                dd.items = update.options;
                dd.set_selected_index(update.selected_index, cx);
            });
        }
    }

    /// Accessor for the default Proton / Wine runner dropdown entity.
    pub fn default_runner_dropdown(&self) -> &Entity<SelectDropdown<String>> {
        &self.default_runner_dropdown
    }

    /// Returns `true` when any nested dropdown popup in this panel is open.
    pub fn has_open_dropdown(&self, cx: &App) -> bool {
        self.default_runner_dropdown.read(cx).is_open()
    }

    /// Returns bounds of the currently open dropdown menu, if rendered.
    pub fn open_dropdown_menu_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        self.default_runner_dropdown.read(cx).menu_bounds()
    }

    /// Closes any open dropdown menus owned by this panel.
    pub fn close_open_popups(&self, cx: &mut App) {
        if self.default_runner_dropdown.read(cx).is_open() {
            self.default_runner_dropdown
                .update(cx, |dd, cx| dd.close(cx));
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
                session.update(cx, |sess, cx| {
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

    /// Returns all focus handles owned by child inputs and dropdowns in this panel.
    pub fn active_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        vec![
            self.filter_input.focus_handle(cx),
            self.default_runner_dropdown.focus_handle(cx),
        ]
    }

    fn install_runner(&mut self, version: String, cx: &mut Context<Self>) {
        if !self.pending_installs.insert(version.clone()) {
            return;
        }
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let version_done = version.clone();
        cx.spawn(async move |this, cx| {
            let res = backend.install_runner(&version).await;
            let _ = this.update(cx, |panel, cx| {
                panel.pending_installs.remove(&version_done);
                cx.notify();
            });
            if let Err(err) = res {
                session.update(cx, |sess, cx| {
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
                session.update(cx, |sess, cx| {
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
        let global = self.session.read(cx).global_settings.clone();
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
            .map(|g| resolve_runner_family_directory(&global.runners_dir, &global.default_install_dir, &g.name))
            .unwrap_or_else(|| resolve_runner_family_directory(&global.runners_dir, &global.default_install_dir, ""));

        let has_installed_proton = groups
            .iter()
            .any(|g| g.versions.iter().any(|v| v.installed));
        let default_proton_warning = if !has_installed_proton {
            Some(
                div()
                    .p(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.warning_soft)
                    .border_1()
                    .border_color(t.colors.warning)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child("Peringatan: Belum ada Proton terpasang. Install Proton terlebih dahulu di bawah ini untuk mengaktifkan Default Proton."),
            )
        } else {
            None
        };

        let default_proton_card = div()
            .p(t.scale.space_sm())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child("Default Proton"),
            )
            .child(self.default_runner_dropdown.clone())
            .children(default_proton_warning);

        let mut root = div()
            .id("island_runners_panel")
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(default_proton_card)
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_xs())
                    .child(group_pills)
                    .child(
                        div()
                            .id("island_runner_open_family_dir")
                            .size(t.scale.control_height_sm())
                            .rounded(t.radius.sm)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.colors.bg_surface_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_runner_directory(family_dir.clone(), cx);
                            }))
                            .child(
                                svg()
                                    .path("icons/folder.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_primary),
                            ),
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
                    let is_pending = self.pending_installs.contains(&version);
                    let pct = (rv.progress.clamp(0.0, 1.0) * 100.0) as u32;

                    let status_text: SharedString = if rv.installed {
                        "Installed".into()
                    } else if rv.downloading {
                        format!("Downloading {pct}%").into()
                    } else if is_pending {
                        "Queued...".into()
                    } else {
                        "Available".into()
                    };

                    let mut actions = div().flex().items_center().gap(t.scale.space_xxs());
                    if rv.installed {
                        actions = actions.child(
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
                    } else if is_pending {
                        actions = actions.child(
                            Button::new("Queued...")
                                .id(("island_runner_queued", idx))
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
