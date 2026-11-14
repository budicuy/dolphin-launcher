//! Linux settings full page view covering lifecycle, downloads, paths, runners, and about.

use std::sync::Arc;

use gpui::{
    AppContext, Context, ElementId, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Window, div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{GlobalSettings, GlobalSettingsPatch, Route, RunnerGroup};
use hyperx_ui_kit::button::Button;
use hyperx_ui_kit::select_dropdown::SelectDropdown;
use hyperx_ui_kit::text_input::{PathInput, TextInput};
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use super::{
    SettingsCategory, validate_concurrent_downloads, validate_speed_limit_kbps,
};
use crate::popups::sync_runner_selection_index;
use crate::state::navigation::NavigationEntity;
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;

const DEFAULT_FALLBACK_RUNNERS: &[&str] = &[
    "Default Proton",
    "Proton-GE-9-20",
    "Proton-Experimental",
    "Wine-GE-8-26",
    "System Wine",
];

/// Collects all runner version names across runner groups in display order.
pub fn collect_runner_names(runners: &[RunnerGroup]) -> Vec<String> {
    runners
        .iter()
        .flat_map(|g| g.versions.iter().map(|v| v.version.clone()))
        .collect()
}

/// Resolves the global default runner dropdown items, falling back to Linux defaults
/// before backend runner groups have been populated.
pub fn settings_runner_options(runners: &[RunnerGroup]) -> Vec<String> {
    let names = collect_runner_names(runners);
    if names.is_empty() {
        DEFAULT_FALLBACK_RUNNERS
            .iter()
            .map(|name| (*name).to_string())
            .collect()
    } else {
        names
    }
}

/// Field-level diff between previously synced [`GlobalSettings`] and new store state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingsSyncDiff {
    pub exit_after_launch: Option<bool>,
    pub max_concurrent_downloads: Option<u32>,
    pub max_download_speed_kbps: Option<u64>,
    pub default_install_dir: Option<String>,
    pub default_prefix_dir: Option<String>,
    pub default_runner: Option<String>,
}

/// Computes which [`SettingsPage`] child inputs changed relative to the last synced baseline.
pub fn compute_settings_sync_diff(
    previous: &GlobalSettings,
    current: &GlobalSettings,
) -> SettingsSyncDiff {
    SettingsSyncDiff {
        exit_after_launch: (previous.exit_after_launch != current.exit_after_launch)
            .then_some(current.exit_after_launch),
        max_concurrent_downloads: (previous.max_concurrent_downloads
            != current.max_concurrent_downloads)
            .then_some(current.max_concurrent_downloads),
        max_download_speed_kbps: (previous.max_download_speed_kbps
            != current.max_download_speed_kbps)
            .then_some(current.max_download_speed_kbps),
        default_install_dir: (previous.default_install_dir != current.default_install_dir)
            .then(|| current.default_install_dir.clone()),
        default_prefix_dir: (previous.default_prefix_dir != current.default_prefix_dir)
            .then(|| current.default_prefix_dir.clone()),
        default_runner: (previous.default_runner != current.default_runner)
            .then(|| current.default_runner.clone()),
    }
}

/// Updated dropdown options and active index computed when backend runner groups change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerSyncUpdate {
    pub names: Vec<String>,
    pub options: Vec<String>,
    pub selected_index: Option<usize>,
}

/// Returns updated runner dropdown options and selection when runner version names changed.
pub fn compute_runner_sync(
    previous_names: &[String],
    current_groups: &[RunnerGroup],
    target_runner: &str,
) -> Option<RunnerSyncUpdate> {
    let names = collect_runner_names(current_groups);
    if names == previous_names {
        return None;
    }
    let options = if names.is_empty() {
        settings_runner_options(&[])
    } else {
        names.clone()
    };
    let selected_index = sync_runner_selection_index(&options, target_runner);
    Some(RunnerSyncUpdate {
        names,
        options,
        selected_index,
    })
}

/// Application settings page view.
pub struct SettingsPage {
    backend: Arc<dyn LauncherBackend>,
    session: Entity<SessionEntity>,
    runners: Entity<RunnersEntity>,
    navigation: Entity<NavigationEntity>,
    active_category: SettingsCategory,
    exit_after_launch_dropdown: Entity<SelectDropdown<bool>>,
    concurrent_downloads_input: Entity<TextInput>,
    speed_limit_input: Entity<TextInput>,
    default_install_dir_input: Entity<PathInput>,
    default_prefix_dir_input: Entity<PathInput>,
    default_runner_dropdown: Entity<SelectDropdown<String>>,
    last_synced_global_settings: GlobalSettings,
    last_synced_runner_names: Vec<String>,
    focus_handle: FocusHandle,
}

impl SettingsPage {
    /// Creates and initializes the `SettingsPage` with child input controls created once.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        session: Entity<SessionEntity>,
        runners: Entity<RunnersEntity>,
        navigation: Entity<NavigationEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (current_settings, current_runners) = {
            let sess = session.read(cx);
            let runs = runners.read(cx);
            (sess.global_settings.clone(), runs.runner_groups.clone())
        };

        // 1. Exit after launch dropdown (Keep Open / Exit Launcher)
        let backend_for_exit = Arc::clone(&backend);
        let session_for_exit = session.clone();
        let initial_exit = current_settings.exit_after_launch;
        let exit_after_launch_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                vec![false, true],
                |&exit| if exit { "Exit Launcher".into() } else { "Keep Open".into() },
                cx,
            )
            .on_select(move |&exit_val, _window, cx| {
                let backend = Arc::clone(&backend_for_exit);
                let session = session_for_exit.clone();
                let task = cx.background_executor().spawn(async move {
                    backend
                        .update_global_settings(GlobalSettingsPatch {
                            exit_after_launch: Some(exit_val),
                            ..Default::default()
                        })
                        .await
                });
                cx.spawn(async move |_this, cx| {
                    match task.await {
                        Ok(()) => {
                            session.update(cx, |sess, cx| {
                                sess.global_settings.exit_after_launch = exit_val;
                                sess.push_toast("Setting updated: Game exit action saved.", false);
                                cx.notify();
                            });
                        }
                        Err(err) => {
                            session.update(cx, |sess, cx| {
                                sess.push_toast(format!("Failed to save settings: {err}"), true);
                                cx.notify();
                            });
                        }
                    }
                })
                .detach();
            });
            dd.selected_index = Some(if initial_exit { 1 } else { 0 });
            dd
        });

        // 2. Concurrent downloads input
        let concurrent_downloads_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.set_text(current_settings.max_concurrent_downloads.to_string(), cx);
            ti.placeholder = "3".into();
            ti
        });

        // 3. Bandwidth speed limit input
        let speed_limit_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx);
            ti.set_text(current_settings.max_download_speed_kbps.to_string(), cx);
            ti.placeholder = "0 (Unlimited)".into();
            ti
        });

        // 4. Default installation directory path input
        let default_install_dir = current_settings.default_install_dir.clone();
        let default_install_dir_input = cx.new(|cx| {
            let mut pi = PathInput::new(true, cx);
            if !default_install_dir.is_empty() {
                pi.set_path(default_install_dir, cx);
            }
            pi
        });

        // 5. Default prefix directory path input
        let default_prefix_dir = current_settings.default_prefix_dir.clone();
        let default_prefix_dir_input = cx.new(|cx| {
            let mut pi = PathInput::new(true, cx);
            if !default_prefix_dir.is_empty() {
                pi.set_path(default_prefix_dir, cx);
            }
            pi
        });

        // 6. Default runner dropdown
        let initial_runner_names = collect_runner_names(&current_runners);
        let runner_options = settings_runner_options(&current_runners);
        let selected_runner_idx =
            sync_runner_selection_index(&runner_options, &current_settings.default_runner);

        let backend_for_runner = Arc::clone(&backend);
        let session_for_runner = session.clone();
        let default_runner_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                runner_options,
                |r: &String| r.clone().into(),
                cx,
            )
            .on_select(move |runner_val: &String, _window, cx| {
                let backend = Arc::clone(&backend_for_runner);
                let session = session_for_runner.clone();
                let runner_name = runner_val.clone();
                let runner_name_req = runner_name.clone();
                let task = cx.background_executor().spawn(async move {
                    backend
                        .update_global_settings(GlobalSettingsPatch {
                            default_runner: Some(runner_name_req),
                            ..Default::default()
                        })
                        .await
                });
                cx.spawn(async move |_this, cx| {
                    match task.await {
                        Ok(()) => {
                            session.update(cx, |sess, cx| {
                                sess.global_settings.default_runner = runner_name;
                                sess.push_toast("Default runner updated.", false);
                                cx.notify();
                            });
                        }
                        Err(err) => {
                            session.update(cx, |sess, cx| {
                                sess.push_toast(format!("Failed to update runner: {err}"), true);
                                cx.notify();
                            });
                        }
                    }
                })
                .detach();
            });
            dd.selected_index = selected_runner_idx;
            dd
        });

        cx.observe(&session, |this, session_entity, cx| {
            let next_settings = session_entity.read(cx).global_settings.clone();
            this.sync_from_session(&next_settings, cx);
            cx.notify();
        })
        .detach();

        cx.observe(&runners, |this, runners_entity, cx| {
            let groups = runners_entity.read(cx).runner_groups.clone();
            this.sync_from_runners(&groups, cx);
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            session,
            runners,
            navigation,
            active_category: SettingsCategory::General,
            exit_after_launch_dropdown,
            concurrent_downloads_input,
            speed_limit_input,
            default_install_dir_input,
            default_prefix_dir_input,
            default_runner_dropdown,
            last_synced_global_settings: current_settings,
            last_synced_runner_names: initial_runner_names,
            focus_handle: cx.focus_handle(),
        }
    }

    fn sync_from_session(&mut self, next: &GlobalSettings, cx: &mut Context<Self>) {
        let diff = compute_settings_sync_diff(&self.last_synced_global_settings, next);
        if let Some(exit) = diff.exit_after_launch {
            self.exit_after_launch_dropdown.update(cx, |dd, cx| {
                dd.set_selected_index(Some(if exit { 1 } else { 0 }), cx);
            });
        }
        if let Some(concurrent) = diff.max_concurrent_downloads {
            self.concurrent_downloads_input.update(cx, |ti, cx| {
                ti.set_text(concurrent.to_string(), cx);
            });
        }
        if let Some(speed) = diff.max_download_speed_kbps {
            self.speed_limit_input.update(cx, |ti, cx| {
                ti.set_text(speed.to_string(), cx);
            });
        }
        if let Some(install_dir) = diff.default_install_dir {
            self.default_install_dir_input.update(cx, |pi, cx| {
                pi.set_path(install_dir, cx);
            });
        }
        if let Some(prefix_dir) = diff.default_prefix_dir {
            self.default_prefix_dir_input.update(cx, |pi, cx| {
                pi.set_path(prefix_dir, cx);
            });
        }
        if let Some(default_runner) = diff.default_runner {
            self.default_runner_dropdown.update(cx, |dd, cx| {
                let idx = sync_runner_selection_index(&dd.items, &default_runner);
                dd.set_selected_index(idx, cx);
            });
        }
        self.last_synced_global_settings = next.clone();
    }

    fn sync_from_runners(&mut self, groups: &[RunnerGroup], cx: &mut Context<Self>) {
        let target_runner = self.session.read(cx).global_settings.default_runner.clone();
        if let Some(update) = compute_runner_sync(&self.last_synced_runner_names, groups, &target_runner)
        {
            self.default_runner_dropdown.update(cx, |dd, cx| {
                dd.items = update.options;
                dd.set_selected_index(update.selected_index, cx);
            });
            self.last_synced_runner_names = update.names;
        }
    }

    /// Accessor for current active category.
    pub fn active_category(&self) -> SettingsCategory {
        self.active_category
    }

    /// Accessor for exit after launch dropdown entity.
    pub fn exit_after_launch_dropdown(&self) -> &Entity<SelectDropdown<bool>> {
        &self.exit_after_launch_dropdown
    }

    /// Accessor for concurrent downloads input entity.
    pub fn concurrent_downloads_input(&self) -> &Entity<TextInput> {
        &self.concurrent_downloads_input
    }

    /// Accessor for speed limit input entity.
    pub fn speed_limit_input(&self) -> &Entity<TextInput> {
        &self.speed_limit_input
    }

    /// Accessor for default install directory path input entity.
    pub fn default_install_dir_input(&self) -> &Entity<PathInput> {
        &self.default_install_dir_input
    }

    /// Accessor for default prefix directory path input entity.
    pub fn default_prefix_dir_input(&self) -> &Entity<PathInput> {
        &self.default_prefix_dir_input
    }

    /// Accessor for default runner dropdown entity.
    pub fn default_runner_dropdown(&self) -> &Entity<SelectDropdown<String>> {
        &self.default_runner_dropdown
    }

    /// Accessor for runners entity.
    pub fn runners(&self) -> &Entity<RunnersEntity> {
        &self.runners
    }

    /// Switches the active settings category tab.
    pub fn select_category(&mut self, cat: SettingsCategory, cx: &mut Context<Self>) {
        self.active_category = cat;
        cx.notify();
    }

    /// Saves download settings tab inputs after validation.
    fn save_download_settings(&self, cx: &mut Context<Self>) {
        let concurrent_str = self.concurrent_downloads_input.read(cx).text().to_string();
        let speed_str = self.speed_limit_input.read(cx).text().to_string();

        let concurrent = match validate_concurrent_downloads(&concurrent_str) {
            Ok(val) => val,
            Err(err) => {
                self.session.update(cx, |sess, cx| {
                    sess.push_toast(err, true);
                    cx.notify();
                });
                return;
            }
        };

        let speed = match validate_speed_limit_kbps(&speed_str) {
            Ok(val) => val,
            Err(err) => {
                self.session.update(cx, |sess, cx| {
                    sess.push_toast(err, true);
                    cx.notify();
                });
                return;
            }
        };

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx.background_executor().spawn(async move {
            backend
                .update_global_settings(GlobalSettingsPatch {
                    max_concurrent_downloads: Some(concurrent),
                    max_download_speed_kbps: Some(speed),
                    ..Default::default()
                })
                .await
        });

        cx.spawn(async move |_this, cx| {
            match task.await {
                Ok(()) => {
                    session.update(cx, |sess, cx| {
                        sess.global_settings.max_concurrent_downloads = concurrent;
                        sess.global_settings.max_download_speed_kbps = speed;
                        sess.push_toast("Download settings saved successfully.", false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to save settings: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Saves default file paths tab inputs.
    fn save_file_paths(&self, cx: &mut Context<Self>) {
        let install_dir = self.default_install_dir_input.read(cx).path(cx).to_string();
        let prefix_dir = self.default_prefix_dir_input.read(cx).path(cx).to_string();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let install_dir_req = install_dir.clone();
        let prefix_dir_req = prefix_dir.clone();
        let task = cx.background_executor().spawn(async move {
            backend
                .update_global_settings(GlobalSettingsPatch {
                    default_install_dir: Some(install_dir_req),
                    default_prefix_dir: Some(prefix_dir_req),
                    ..Default::default()
                })
                .await
        });

        cx.spawn(async move |_this, cx| {
            match task.await {
                Ok(()) => {
                    session.update(cx, |sess, cx| {
                        sess.global_settings.default_install_dir = install_dir;
                        sess.global_settings.default_prefix_dir = prefix_dir;
                        sess.push_toast("File locations saved successfully.", false);
                        cx.notify();
                    });
                }
                Err(err) => {
                    session.update(cx, |sess, cx| {
                        sess.push_toast(format!("Failed to save paths: {err}"), true);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
}

impl Focusable for SettingsPage {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let mut page = div()
            .id("settings_page_root")
            .track_focus(&self.focus_handle)
            .key_context("settings_page")
            .size_full()
            .flex()
            .bg(t.colors.bg_surface);

        // Left Column: Category Navigation Rail
        let mut nav_rail = div()
            .id("settings_nav_rail")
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
                    .child("Settings"),
            );

        let mut cat_list = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xs());

        for cat in SettingsCategory::all() {
            let category = *cat;
            let is_active = category == self.active_category;

            let item = div()
                .id(ElementId::Name(format!("settings_tab_{:?}", category).into()))
                .px(t.scale.space_md())
                .py(t.scale.space_sm())
                .rounded(t.radius.md)
                .bg(if is_active {
                    t.colors.bg_surface_elevated
                } else {
                    t.colors.transparent
                })
                .border_1()
                .border_color(if is_active {
                    t.colors.border_focus
                } else {
                    t.colors.transparent
                })
                .hover(|s| s.bg(t.colors.bg_surface_hover))
                .cursor_pointer()
                .text_size(t.typography.sm())
                .font_weight(if is_active {
                    gpui::FontWeight::BOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(if is_active {
                    t.colors.accent_primary
                } else {
                    t.colors.text_primary
                })
                .child(category.label())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_category(category, cx);
                }));

            cat_list = cat_list.child(item);
        }

        nav_rail = nav_rail.child(cat_list);
        page = page.child(nav_rail);

        // Right Column: Active Settings Pane
        let mut content = div()
            .id("settings_content_pane")
            .flex_1()
            .h_full()
            .p(t.scale.space_xl())
            .flex()
            .flex_col()
            .gap(t.scale.space_lg())
            .overflow_y_scroll()
            .bg(t.colors.bg_surface);

        match self.active_category {
            SettingsCategory::General => {
                let pane = div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_lg())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.heading())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("General Settings"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .text_color(t.colors.text_secondary)
                                    .child("Application lifecycle and interface appearance"),
                            ),
                    )
                    // Application Lifecycle Section
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Application Lifecycle"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child("Action to take after a game launches"),
                            )
                            .child(self.exit_after_launch_dropdown.clone()),
                    )
                    // Theme Accent Colors Section
                    .child({
                        let mut accent_section = div()
                            .p(t.scale.space_md())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Interface Accent Theme"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child("Choose a signature brand accent color. Updates take effect immediately."),
                            );

                        let mut swatches = div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_md());

                        for (idx, &(name, accent)) in DesignTokens::PRESET_ACCENTS.iter().enumerate() {
                            let is_active = t.colors.accent_primary == accent;
                            let swatch = div()
                                .id(ElementId::NamedInteger("accent_swatch".into(), idx as u64))
                                .w(t.scale.color_swatch_size())
                                .h(t.scale.color_swatch_size())
                                .rounded(t.radius.full)
                                .bg(accent)
                                .border_1()
                                .border_color(if is_active {
                                    t.colors.text_primary
                                } else {
                                    t.colors.border_strong
                                })
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.85))
                                .on_click(cx.listener(move |_this, _, _, cx| {
                                    let new_tokens = cx.tokens().with_accent(accent);
                                    cx.set_global(new_tokens);
                                    cx.notify();
                                }));

                            let labelled_swatch = div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(t.scale.space_xxs())
                                .child(swatch)
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_muted)
                                        .child(name),
                                );

                            swatches = swatches.child(labelled_swatch);
                        }

                        accent_section = accent_section.child(swatches);
                        accent_section
                    })
                    // Locale Section (Phase 1 en_US)
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Language & Localization"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child("Desktop Linux static English language interface."),
                            )
                            .child(
                                div()
                                    .px(t.scale.space_sm())
                                    .py(t.scale.space_xs())
                                    .rounded(t.radius.sm)
                                    .bg(t.colors.bg_input)
                                    .text_size(t.typography.sm())
                                    .text_color(t.colors.text_primary)
                                    .child("English (United States) [en_US]"),
                            ),
                    );
                content = content.child(pane);
            }
            SettingsCategory::Downloads => {
                let pane = div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_lg())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.heading())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Downloads & Bandwidth"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .text_color(t.colors.text_secondary)
                                    .child("Configure concurrent download limits and bandwidth caps"),
                            ),
                    )
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Maximum Concurrent Downloads"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child("Allowed simultaneous game downloads (1 - 10)"),
                            )
                            .child(self.concurrent_downloads_input.clone()),
                    )
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Bandwidth Throttle (KB/s)"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child("Maximum download rate in kilobytes per second (0 for unlimited)"),
                            )
                            .child(self.speed_limit_input.clone()),
                    )
                    .child(
                        div().child(
                            Button::primary("Save Download Settings").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.save_download_settings(cx);
                                },
                            )),
                        ),
                    );
                content = content.child(pane);
            }
            SettingsCategory::Files => {
                let pane = div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_lg())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.heading())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Files & Storage Directories"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .text_color(t.colors.text_secondary)
                                    .child("Default install locations for Linux games and Wine prefixes"),
                            ),
                    )
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Default Game Installation Directory"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child("Path where new game installations will be placed"),
                            )
                            .child(self.default_install_dir_input.clone()),
                    )
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Default Wine/Proton Prefix Directory"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child("Storage path for isolated Wine prefixes"),
                            )
                            .child(self.default_prefix_dir_input.clone()),
                    )
                    .child(
                        div().child(
                            Button::primary("Save File Paths").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.save_file_paths(cx);
                                },
                            )),
                        ),
                    );
                content = content.child(pane);
            }
            SettingsCategory::Compatibility => {
                let pane = div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_lg())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.heading())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Compatibility & Linux Runners"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .text_color(t.colors.text_secondary)
                                    .child("Configure default compatibility tools for running games on Linux"),
                            ),
                    )
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Default Compatibility Runner"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child("The compatibility tool used when no per-game runner override is specified"),
                            )
                            .child(self.default_runner_dropdown.clone()),
                    )
                    .child(
                        div()
                            .p(t.scale.space_md())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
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
                                            .text_size(t.typography.sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .child("Manage Runner Versions"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_secondary)
                                            .child("Download, install, and manage Proton and Wine-GE releases"),
                                    ),
                            )
                            .child(
                                Button::secondary("Open Runners Page").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        NavigationEntity::update_and_notify(
                                            &this.navigation,
                                            cx,
                                            |nav| {
                                                nav.navigate_to(Route::Runners);
                                            },
                                        );
                                    },
                                )),
                            ),
                    );
                content = content.child(pane);
            }
            SettingsCategory::About => {
                let pane = div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_lg())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.heading())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("About HyperX Gaming Launcher"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .text_color(t.colors.text_secondary)
                                    .child("Pure Rust + GPUI Linux Gaming Environment"),
                            ),
                    )
                    .child(
                        div()
                            .p(t.scale.space_lg())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_md())
                            .child(
                                div()
                                    .text_size(t.typography.title())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.accent_primary)
                                    .child("HyperX Gaming Launcher v0.1.0"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .text_color(t.colors.text_secondary)
                                    .child("A high-performance, clean-room gaming launcher engineered specifically for Linux desktop. Built entirely with Rust and GPUI-ce, with zero WebView overhead, zero background system tray daemon, and sub-millisecond UI latency."),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Target Platform: Linux Desktop (x86_64, Wayland / X11)"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Graphics Stack: GPUI Canvas & Vulkan/OpenGL acceleration"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("Lifecycle: Clean exit on close, zero idle daemon RAM"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .child("License: MIT / Apache-2.0"),
                                    ),
                            ),
                    );
                content = content.child(pane);
            }
        }

        page = page.child(content);
        page
    }
}
