//! Minimalist Settings panel adapted for the Dynamic Island Menu.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, Context, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{GlobalSettings, GlobalSettingsPatch, RunnerGroup};
use hyperx_ui_kit::{
    Button, ButtonSize, ButtonTone, DesignTokens, PathInput, SelectDropdown, TextInput, ThemeExt,
};

use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;
use crate::state::settings_helpers::{
    compute_runner_sync, compute_settings_sync_diff, settings_runner_options,
    validate_concurrent_downloads, validate_speed_limit_kbps,
};

/// Callback invoked when the user clicks the quick shortcut to open the Proton/Runners tab.
pub type OpenRunnersTabCallback = Rc<dyn Fn(&mut App) + 'static>;

/// Minimalist 4-section launcher settings panel inside Dynamic Island.
pub struct IslandSettingsPanel {
    backend: Arc<dyn LauncherBackend>,
    session: Entity<SessionEntity>,
    runners: Entity<RunnersEntity>,
    on_open_runners: OpenRunnersTabCallback,

    exit_after_launch: bool,
    concurrent_downloads_input: Entity<TextInput>,
    speed_limit_input: Entity<TextInput>,
    default_install_dir_input: Entity<PathInput>,
    default_prefix_dir_input: Entity<PathInput>,
    default_runner_dropdown: Entity<SelectDropdown<String>>,
    downloads_error: Option<SharedString>,

    last_synced_settings: GlobalSettings,
    last_synced_runner_names: Vec<String>,
}

impl IslandSettingsPanel {
    /// Creates a new minimalist `IslandSettingsPanel` with persistent controls.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        session: Entity<SessionEntity>,
        runners: Entity<RunnersEntity>,
        on_open_runners: OpenRunnersTabCallback,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_settings = session.read(cx).global_settings.clone();
        let runner_groups = runners.read(cx).runner_groups.clone();
        let initial_runner_options = settings_runner_options(&runner_groups);
        let initial_runner_names = crate::state::collect_runner_names(&runner_groups);
        let initial_runner_idx = crate::popups::sync_runner_selection_index(
            &initial_runner_options,
            &initial_settings.default_runner,
        );

        let concurrent_downloads_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder("e.g. 2");
            input.set_text(initial_settings.max_concurrent_downloads.to_string(), cx);
            input
        });
        let speed_limit_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder("0 = Unlimited");
            input.set_text(initial_settings.max_download_speed_kbps.to_string(), cx);
            input
        });

        let default_install_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_settings.default_install_dir, cx);
            input
        });
        let default_prefix_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_settings.default_prefix_dir, cx);
            input
        });

        let backend_runner = Arc::clone(&backend);
        let session_runner = session.clone();
        let default_runner_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                initial_runner_options,
                |r| SharedString::from(r.clone()),
                cx,
            )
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
                        let _ = session.update(cx, |sess, cx| {
                            sess.push_notification(
                                "Failed to save default runner",
                                true,
                                Some(err.to_string()),
                                "ui::settings",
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

        cx.observe(&session, |this, sess, cx| {
            let next = sess.read(cx).global_settings.clone();
            this.sync_from_session(&next, cx);
        })
        .detach();
        cx.observe(&runners, |this, runners_ent, cx| {
            let groups = runners_ent.read(cx).runner_groups.clone();
            this.sync_from_runners(&groups, cx);
        })
        .detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            session,
            runners,
            on_open_runners,
            exit_after_launch: initial_settings.exit_after_launch,
            concurrent_downloads_input,
            speed_limit_input,
            default_install_dir_input,
            default_prefix_dir_input,
            default_runner_dropdown,
            downloads_error: None,
            last_synced_settings: initial_settings,
            last_synced_runner_names: initial_runner_names,
        }
    }

    fn sync_from_session(&mut self, next: &GlobalSettings, cx: &mut Context<Self>) {
        let diff = compute_settings_sync_diff(&self.last_synced_settings, next);
        let mut changed = false;

        if let Some(exit_after_launch) = diff.exit_after_launch {
            self.exit_after_launch = exit_after_launch;
            changed = true;
        }
        if let Some(max_concurrent) = diff.max_concurrent_downloads {
            self.concurrent_downloads_input
                .update(cx, |ti, cx| ti.set_text(max_concurrent.to_string(), cx));
            changed = true;
        }
        if let Some(speed_kbps) = diff.max_download_speed_kbps {
            self.speed_limit_input
                .update(cx, |ti, cx| ti.set_text(speed_kbps.to_string(), cx));
            changed = true;
        }
        if let Some(install_dir) = diff.default_install_dir {
            self.default_install_dir_input
                .update(cx, |pi, cx| pi.set_path(install_dir, cx));
            changed = true;
        }
        if let Some(prefix_dir) = diff.default_prefix_dir {
            self.default_prefix_dir_input
                .update(cx, |pi, cx| pi.set_path(prefix_dir, cx));
            changed = true;
        }
        if let Some(runner) = diff.default_runner {
            let groups = &self.runners.read(cx).runner_groups;
            let opts = settings_runner_options(groups);
            let idx = crate::popups::sync_runner_selection_index(&opts, &runner);
            self.default_runner_dropdown
                .update(cx, |dd, cx| dd.set_selected_index(idx, cx));
            changed = true;
        }

        if changed {
            self.last_synced_settings = next.clone();
            cx.notify();
        }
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
            cx.notify();
        }
    }

    /// Updates and persists `exit_after_launch` from the segmented lifecycle pill.
    pub fn set_exit_after_launch(&mut self, exit_after_launch: bool, cx: &mut Context<Self>) {
        if self.exit_after_launch == exit_after_launch {
            return;
        }
        self.exit_after_launch = exit_after_launch;
        self.last_synced_settings.exit_after_launch = exit_after_launch;
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                exit_after_launch: Some(exit_after_launch),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                let _ = session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update launch lifecycle",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Validates and persists concurrent download & bandwidth throttle settings.
    pub fn save_download_settings(&mut self, cx: &mut Context<Self>) {
        let concurrent_raw = self.concurrent_downloads_input.read(cx).text().to_string();
        let speed_raw = self.speed_limit_input.read(cx).text().to_string();

        let concurrent = match validate_concurrent_downloads(&concurrent_raw) {
            Ok(v) => v,
            Err(err) => {
                self.downloads_error = Some(err.into());
                cx.notify();
                return;
            }
        };
        let speed = match validate_speed_limit_kbps(&speed_raw) {
            Ok(v) => v,
            Err(err) => {
                self.downloads_error = Some(err.into());
                cx.notify();
                return;
            }
        };

        self.downloads_error = None;
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                max_concurrent_downloads: Some(concurrent),
                max_download_speed_kbps: Some(speed),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                let _ = session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to save download settings",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Persists default install & wine prefix paths.
    pub fn save_file_paths(&mut self, cx: &mut Context<Self>) {
        let install_dir = self
            .default_install_dir_input
            .read(cx)
            .path(cx)
            .trim()
            .to_string();
        let prefix_dir = self
            .default_prefix_dir_input
            .read(cx)
            .path(cx)
            .trim()
            .to_string();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                default_install_dir: Some(install_dir),
                default_prefix_dir: Some(prefix_dir),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                let _ = session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to save folder paths",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Triggers the callback to switch the Dynamic Island menu directly to the Runners tab.
    pub fn trigger_open_runners(&self, cx: &mut App) {
        (self.on_open_runners)(cx);
    }

    /// Returns whether `exit_after_launch` is currently active.
    pub fn exit_after_launch(&self) -> bool {
        self.exit_after_launch
    }

    /// Returns current inline download validation error, if any.
    pub fn downloads_error(&self) -> Option<&SharedString> {
        self.downloads_error.as_ref()
    }

    /// Accessor for the concurrent downloads input entity.
    pub fn concurrent_downloads_input(&self) -> &Entity<TextInput> {
        &self.concurrent_downloads_input
    }

    /// Accessor for the speed limit input entity.
    pub fn speed_limit_input(&self) -> &Entity<TextInput> {
        &self.speed_limit_input
    }

    /// Accessor for the default install directory input entity.
    pub fn default_install_dir_input(&self) -> &Entity<PathInput> {
        &self.default_install_dir_input
    }

    /// Accessor for the default prefix directory input entity.
    pub fn default_prefix_dir_input(&self) -> &Entity<PathInput> {
        &self.default_prefix_dir_input
    }

    /// Accessor for the default runner dropdown entity.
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

    /// Returns all focus handles owned by child inputs and dropdowns in this panel.
    pub fn active_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        vec![
            self.concurrent_downloads_input.focus_handle(cx),
            self.speed_limit_input.focus_handle(cx),
            self.default_install_dir_input.focus_handle(cx),
            self.default_prefix_dir_input.focus_handle(cx),
            self.default_runner_dropdown.focus_handle(cx),
        ]
    }
}

impl Render for IslandSettingsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        // 1. Appearance & Lifecycle
        let mut swatches = div().flex().items_center().gap(t.scale.space_sm());
        for (idx, &(_name, accent)) in DesignTokens::PRESET_ACCENTS.iter().enumerate() {
            let is_active = t.colors.accent_primary == accent;
            swatches = swatches.child(
                div()
                    .id(ElementId::NamedInteger("island_accent_swatch".into(), idx as u64))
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
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let new_tokens = cx.tokens().with_accent(accent);
                        cx.set_global(new_tokens);
                    })),
            );
        }

        let lifecycle_pill = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.full)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs())
            .child(
                Button::new("Keep Open")
                    .id("settings_lifecycle_keep_open")
                    .tone(if !self.exit_after_launch {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_exit_after_launch(false, cx);
                    })),
            )
            .child(
                Button::new("Exit Launcher")
                    .id("settings_lifecycle_exit")
                    .tone(if self.exit_after_launch {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_exit_after_launch(true, cx);
                    })),
            );

        let appearance_card = div()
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
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Accent Theme"),
                    )
                    .child(swatches),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("After Launch"),
                    )
                    .child(lifecycle_pill),
            );

        // 2. Downloads
        let mut downloads_card = div()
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
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Downloads"),
                    )
                    .child(
                        Button::new("Save")
                            .id("island_settings_save_downloads")
                            .tone(ButtonTone::Primary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_download_settings(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Max Concurrent (1-10)"),
                            )
                            .child(self.concurrent_downloads_input.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("Speed Limit (KB/s, 0 = Unlimited)"),
                            )
                            .child(self.speed_limit_input.clone()),
                    ),
            );

        if let Some(err) = &self.downloads_error {
            downloads_card = downloads_card.child(
                div()
                    .id("island_settings_downloads_error")
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err.clone()),
            );
        }

        // 3. Folders
        let folders_card = div()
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
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Folders"),
                    )
                    .child(
                        Button::new("Save Paths")
                            .id("island_settings_save_paths")
                            .tone(ButtonTone::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_file_paths(cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Default Install Directory"),
                    )
                    .child(self.default_install_dir_input.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Default Prefix Directory"),
                    )
                    .child(self.default_prefix_dir_input.clone()),
            );

        // 4. Compatibility
        let compat_card = div()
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
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Default Runner"),
                    )
                    .child(
                        Button::new("Manage Proton ->")
                            .id("settings_open_runners_btn")
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.trigger_open_runners(cx);
                            })),
                    ),
            )
            .child(self.default_runner_dropdown.clone());

        div()
            .id("island_settings_panel")
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(appearance_card)
            .child(downloads_card)
            .child(folders_card)
            .child(compat_card)
    }
}
