//! Shared Global HUD module owned by `RootShell` and reused across Classic Mode and Gamepad Mode.
//!
//! Renders the top vignette scrim, top-right floating badge chips (Downloads, Settings,
//! Notifications, 12h clock), and the 3 overlay drawers (`Downloads`, `Settings`, `Notifications`).

pub mod downloads_panel;
pub mod drawers;
pub mod notifications_panel;
pub mod settings_panel;
pub mod top_bar;

use std::sync::Arc;
use std::time::Duration;

use dolphin_backend_api::LauncherBackend;
use dolphin_components::{DesignTokens, ThemeExt};
use dolphin_domain::RunningState;
use dolphin_gamepad::GamepadCommand;
use dolphin_ui_sfx::UiSfxKind;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, IntoElement, ParentElement, Pixels, Render,
    Styled, Task, Window, div,
};

use crate::entities::{LibraryEntity, QueueUiEntity, SessionEntity};
use crate::gamepad::GamepadInputMode;

pub use self::downloads_panel::{DownloadsFocusTarget, DownloadsPanel};
pub use self::notifications_panel::{NotificationsFocusTarget, NotificationsPanel};
pub use self::settings_panel::{SettingsCategory, SettingsFocusZone, SettingsPanel, SettingsRow};
use self::drawers::{
    render_downloads_drawer, render_notifications_drawer, render_settings_drawer,
};
use self::top_bar::{
    GITHUB_REPO_URL, compute_download_ring_progress, pending_download_count,
    render_top_right_badges, total_settings_update_badge_count,
};

/// Active overlay drawer managed by [`GlobalHud`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalDrawer {
    Downloads,
    Settings,
    Notifications,
}

/// RootShell-owned shared HUD component rendering the top scrim, top-right floating badges,
/// and the single shared instance of `DownloadsPanel`, `SettingsPanel`, and `NotificationsPanel`.
pub struct GlobalHud {
    session: Entity<SessionEntity>,
    queue: Entity<QueueUiEntity>,
    downloads_panel: Entity<DownloadsPanel>,
    settings_panel: Entity<SettingsPanel>,
    notifications_panel: Entity<NotificationsPanel>,
    active_drawer: Option<GlobalDrawer>,
    closing_drawer: Option<GlobalDrawer>,
    drawer_anim_gen: usize,
    drawer_timer_task: Option<Task<()>>,
    is_gamepad_mode: bool,
    interactions_blocked: bool,
    _clock_task: Task<()>,
}

impl GlobalHud {
    /// Creates a new [`GlobalHud`] owning the single shared instances of all 3 HUD panels
    /// and a 1-minute idle-aware clock refresh timer.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let downloads_panel = cx.new({
            let backend = Arc::clone(&backend);
            let queue = queue.clone();
            let library = library.clone();
            let session = session.clone();
            move |cx| DownloadsPanel::new(backend, queue, library, session, cx)
        });

        let settings_panel = cx.new({
            let backend = Arc::clone(&backend);
            let library = library.clone();
            let session = session.clone();
            move |cx| SettingsPanel::new(backend, library, session, cx)
        });

        let notifications_panel = cx.new({
            let session = session.clone();
            move |cx| NotificationsPanel::new(session, cx)
        });

        cx.observe(&queue, |_, _, cx| cx.notify()).detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<GamepadInputMode>(|_, cx| cx.notify())
            .detach();

        let clock_session = session.clone();
        let clock_task = cx.spawn(async move |weak_self, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let is_idle =
                    clock_session.read_with(cx, |s, _| s.running_state == RunningState::Idle);
                if is_idle {
                    let _ = weak_self.update(cx, |_, cx| cx.notify());
                }
            }
        });

        let is_gamepad_mode = session.read(cx).global_settings.gamepad_mode_ui;

        Self {
            session,
            queue,
            downloads_panel,
            settings_panel,
            notifications_panel,
            active_drawer: None,
            closing_drawer: None,
            drawer_anim_gen: 0,
            drawer_timer_task: None,
            is_gamepad_mode,
            interactions_blocked: false,
            _clock_task: clock_task,
        }
    }

    /// Sets the active mode layout (`bottom_inset` for drawers).
    /// Idempotent: does not notify when unchanged.
    pub fn set_mode_layout(&mut self, is_gamepad_mode: bool, cx: &mut Context<Self>) {
        if self.is_gamepad_mode == is_gamepad_mode {
            return;
        }
        self.is_gamepad_mode = is_gamepad_mode;
        cx.notify();
    }

    /// Blocks top-right chip clicks while Gamepad Mode detail-card morphing is in progress.
    /// Idempotent: does not notify when unchanged.
    pub fn set_interactions_blocked(&mut self, blocked: bool, cx: &mut Context<Self>) {
        if self.interactions_blocked == blocked {
            return;
        }
        self.interactions_blocked = blocked;
        cx.notify();
    }

    /// Returns the currently open drawer, if any.
    pub fn active_drawer(&self) -> Option<GlobalDrawer> {
        self.active_drawer
    }

    /// Returns `true` when any drawer is currently open.
    pub fn is_drawer_open(&self) -> bool {
        self.active_drawer.is_some()
    }

    /// Opens the requested drawer idempotently and plays `UiSfxKind::Confirm`.
    /// No-op (without SFX or `cx.notify()`) if the drawer is already active.
    pub fn open_drawer(&mut self, drawer: GlobalDrawer, cx: &mut Context<Self>) {
        if self.active_drawer == Some(drawer) {
            return;
        }
        if let Some(prev) = self.active_drawer {
            self.reset_panel_on_close(prev, cx);
        }
        match drawer {
            GlobalDrawer::Downloads => {
                self.downloads_panel
                    .update(cx, |p, _| p.reset_gamepad_focus());
            }
            GlobalDrawer::Settings => {
                self.settings_panel.update(cx, |p, cx| p.on_drawer_opened(cx));
            }
            GlobalDrawer::Notifications => {
                self.notifications_panel
                    .update(cx, |p, _| p.reset_gamepad_focus());
                self.session.update(cx, |s, cx| {
                    s.mark_all_read();
                    cx.notify();
                });
            }
        }
        self.active_drawer = Some(drawer);
        self.closing_drawer = None;
        self.drawer_timer_task = None;
        self.drawer_anim_gen = self.drawer_anim_gen.wrapping_add(1);
        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
        cx.notify();
    }

    /// Opens the Settings drawer and focuses `General & UI` → `SteamGridDbApiKey`.
    pub fn open_settings_at_steamgriddb(&mut self, cx: &mut Context<Self>) {
        self.open_drawer(GlobalDrawer::Settings, cx);
        self.settings_panel
            .update(cx, |p, cx| p.focus_steamgriddb_api_key(cx));
    }

    /// Toggles the requested drawer: closes it if already active, otherwise opens it.
    pub fn toggle_drawer(&mut self, drawer: GlobalDrawer, cx: &mut Context<Self>) {
        if self.active_drawer == Some(drawer) {
            self.close_drawer(cx);
        } else {
            self.open_drawer(drawer, cx);
        }
    }

    /// Closes the active drawer with slide-out animation and plays `UiSfxKind::Back`.
    /// Idempotent: no-op (without SFX or `cx.notify()`) if no drawer is open.
    pub fn close_drawer(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.active_drawer.take() else {
            return;
        };
        self.reset_panel_on_close(prev, cx);
        self.closing_drawer = Some(prev);
        self.drawer_anim_gen = self.drawer_anim_gen.wrapping_add(1);
        let dur = cx.global::<DesignTokens>().motion.drawer_slide();
        self.drawer_timer_task = Some(cx.spawn(async move |weak_self, cx| {
            cx.background_executor().timer(dur).await;
            let _ = weak_self.update(cx, |this, cx| {
                this.closing_drawer = None;
                this.drawer_timer_task = None;
                cx.notify();
            });
        }));
        crate::play_ui_sfx(cx, UiSfxKind::Back);
        cx.notify();
    }

    /// Immediately closes any active or animating drawer without animation or SFX
    /// (used when switching between Classic Mode and Gamepad Mode).
    pub fn reset_drawer_immediate(&mut self, cx: &mut Context<Self>) {
        self.active_drawer = None;
        self.closing_drawer = None;
        self.drawer_timer_task = None;
        self.downloads_panel
            .update(cx, |p, _| p.reset_gamepad_focus());
        self.settings_panel.update(cx, |p, _| p.reset_state());
        self.notifications_panel
            .update(cx, |p, _| p.reset_gamepad_focus());
        cx.notify();
    }

    /// Returns `true` when the active drawer's panel should capture `Back` / `Esc`
    /// before closing the drawer.
    pub fn is_capturing_back(&self, cx: &App) -> bool {
        matches!(self.active_drawer, Some(GlobalDrawer::Settings))
            && self.settings_panel.read(cx).is_capturing_back()
    }

    /// Returns `true` when an embedded `TextInput` inside the active drawer is being edited.
    pub fn is_editing_text(&self, cx: &App) -> bool {
        matches!(self.active_drawer, Some(GlobalDrawer::Settings))
            && self.settings_panel.read(cx).is_editing_text()
    }

    /// Returns `true` when the active drawer has an open inline destructive confirmation banner.
    pub fn has_inline_confirmation(&self, cx: &App) -> bool {
        matches!(self.active_drawer, Some(GlobalDrawer::Settings))
            && self.settings_panel.read(cx).has_inline_confirmation()
    }

    /// Returns focus handles of embedded `TextInput`s that are currently hidden because the
    /// Settings drawer is closed or switched away from `SettingsCategory::General`, allowing
    /// `RootShell` to reclaim stale window focus.
    pub fn stale_input_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        let settings_general_visible = self.active_drawer == Some(GlobalDrawer::Settings)
            && self.settings_panel.read(cx).active_category() == SettingsCategory::General;
        if settings_general_visible {
            Vec::new()
        } else {
            self.settings_panel.read(cx).text_input_focus_handles(cx)
        }
    }

    /// Handles `Esc` when a drawer is open, respecting strict inner-to-outer priority:
    /// 1. Exit active `TextInput` edit mode (without closing drawer)
    /// 2. Dismiss inline confirmation / step back from Content to Rail (without closing drawer)
    /// 3. Close the active drawer
    pub fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(drawer) = self.active_drawer else {
            return false;
        };
        if drawer == GlobalDrawer::Settings {
            if self
                .settings_panel
                .update(cx, |p, cx| p.exit_text_edit(window, cx))
            {
                crate::play_ui_sfx(cx, UiSfxKind::Back);
                cx.notify();
                return true;
            }
            if self
                .settings_panel
                .update(cx, |p, cx| p.dismiss_back_capture(cx))
            {
                crate::play_ui_sfx(cx, UiSfxKind::Back);
                cx.notify();
                return true;
            }
        }
        self.close_drawer(cx);
        true
    }

    /// Routes a `GamepadCommand` to the currently active drawer, returning `true` if handled.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(drawer) = self.active_drawer else {
            return false;
        };
        match drawer {
            GlobalDrawer::Downloads => {
                if cmd == GamepadCommand::Back {
                    self.close_drawer(cx);
                    return true;
                }
                let handled = self
                    .downloads_panel
                    .update(cx, |p, cx| p.handle_gamepad_command(cmd, window, cx));
                if handled {
                    Self::play_panel_command_sfx(cmd, cx);
                }
                handled
            }
            GlobalDrawer::Notifications => {
                if cmd == GamepadCommand::Back {
                    self.close_drawer(cx);
                    return true;
                }
                let handled = self
                    .notifications_panel
                    .update(cx, |p, cx| p.handle_gamepad_command(cmd, window, cx));
                if handled {
                    Self::play_panel_command_sfx(cmd, cx);
                }
                handled
            }
            GlobalDrawer::Settings => {
                let handled = self
                    .settings_panel
                    .update(cx, |p, cx| p.handle_gamepad_command(cmd, window, cx));
                if handled {
                    Self::play_panel_command_sfx(cmd, cx);
                    return true;
                }
                if cmd == GamepadCommand::Back {
                    self.close_drawer(cx);
                    return true;
                }
                false
            }
        }
    }

    /// Returns a reference to the shared [`DownloadsPanel`] entity.
    pub fn downloads_panel(&self) -> &Entity<DownloadsPanel> {
        &self.downloads_panel
    }

    /// Returns a reference to the shared [`SettingsPanel`] entity.
    pub fn settings_panel(&self) -> &Entity<SettingsPanel> {
        &self.settings_panel
    }

    /// Returns a reference to the shared [`NotificationsPanel`] entity.
    pub fn notifications_panel(&self) -> &Entity<NotificationsPanel> {
        &self.notifications_panel
    }

    fn reset_panel_on_close(&self, drawer: GlobalDrawer, cx: &mut Context<Self>) {
        match drawer {
            GlobalDrawer::Downloads => {
                self.downloads_panel
                    .update(cx, |p, _| p.reset_gamepad_focus());
            }
            GlobalDrawer::Settings => {
                self.settings_panel.update(cx, |p, cx| p.on_drawer_opened(cx));
            }
            GlobalDrawer::Notifications => {
                self.notifications_panel
                    .update(cx, |p, _| p.reset_gamepad_focus());
            }
        }
    }

    fn play_panel_command_sfx(cmd: GamepadCommand, cx: &App) {
        match cmd {
            GamepadCommand::Navigate(_) => crate::play_ui_sfx(cx, UiSfxKind::Move),
            GamepadCommand::Confirm => crate::play_ui_sfx(cx, UiSfxKind::Confirm),
            GamepadCommand::Back => crate::play_ui_sfx(cx, UiSfxKind::Back),
            _ => {}
        }
    }
}

impl Render for GlobalHud {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let queue = self.queue.read(cx);
        let sess = self.session.read(cx);

        let active_download_count = pending_download_count(&queue.snapshot);
        let download_progress = compute_download_ring_progress(queue);
        let settings_update_count =
            total_settings_update_badge_count(&sess.native_proton, &sess.app_update);
        let notification_count = sess.notification_history().len();

        let bottom_inset = if self.is_gamepad_mode {
            t.scale.gamepad_guide_bar_height()
        } else {
            Pixels::ZERO
        };

        let hud_dl = cx.entity();
        let hud_set = cx.entity();
        let hud_notif = cx.entity();
        let hud_github = cx.entity();

        let has_drawer = self.active_drawer.is_some() || self.closing_drawer.is_some();

        // When no drawer is open or closing, avoid `.inset_0()` so pointer events pass through
        // cleanly to Classic Mode (`Sidebar`, `HomeOverlaysView`, `LibraryView`) and `GamepadShell`.
        let mut root = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .when(has_drawer, |d| d.bottom_0())
            .child(render_top_right_badges(
                active_download_count,
                download_progress,
                settings_update_count,
                notification_count,
                move |_, cx| {
                    hud_dl.update(cx, |this, cx| {
                        if this.interactions_blocked
                            || this.active_drawer.is_some()
                            || this.closing_drawer.is_some()
                        {
                            return;
                        }
                        this.toggle_drawer(GlobalDrawer::Downloads, cx);
                    });
                },
                move |_, cx| {
                    hud_set.update(cx, |this, cx| {
                        if this.interactions_blocked
                            || this.active_drawer.is_some()
                            || this.closing_drawer.is_some()
                        {
                            return;
                        }
                        this.toggle_drawer(GlobalDrawer::Settings, cx);
                    });
                },
                move |_, cx| {
                    hud_notif.update(cx, |this, cx| {
                        if this.interactions_blocked
                            || this.active_drawer.is_some()
                            || this.closing_drawer.is_some()
                        {
                            return;
                        }
                        this.toggle_drawer(GlobalDrawer::Notifications, cx);
                    });
                },
                move |_, cx| {
                    let blocked = hud_github.read(cx);
                    if blocked.interactions_blocked
                        || blocked.active_drawer.is_some()
                        || blocked.closing_drawer.is_some()
                    {
                        return;
                    }
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    let _ = std::process::Command::new("xdg-open")
                        .arg(GITHUB_REPO_URL)
                        .spawn();
                },
                &t,
            ));

        let show_downloads = self.active_drawer == Some(GlobalDrawer::Downloads)
            || self.closing_drawer == Some(GlobalDrawer::Downloads);
        if show_downloads {
            let closing = self.closing_drawer == Some(GlobalDrawer::Downloads);
            let hud_close = cx.entity();
            root = root.child(render_downloads_drawer(
                &self.downloads_panel,
                self.drawer_anim_gen,
                closing,
                bottom_inset,
                move |_, cx| {
                    hud_close.update(cx, |this, cx| {
                        this.close_drawer(cx);
                    });
                },
                &t,
                cx,
            ));
        }

        let show_settings = self.active_drawer == Some(GlobalDrawer::Settings)
            || self.closing_drawer == Some(GlobalDrawer::Settings);
        if show_settings {
            let closing = self.closing_drawer == Some(GlobalDrawer::Settings);
            let hud_close = cx.entity();
            root = root.child(render_settings_drawer(
                &self.settings_panel,
                self.drawer_anim_gen,
                closing,
                bottom_inset,
                move |_, cx| {
                    hud_close.update(cx, |this, cx| {
                        this.close_drawer(cx);
                    });
                },
                &t,
            ));
        }

        let show_notifications = self.active_drawer == Some(GlobalDrawer::Notifications)
            || self.closing_drawer == Some(GlobalDrawer::Notifications);
        if show_notifications {
            let closing = self.closing_drawer == Some(GlobalDrawer::Notifications);
            let hud_close = cx.entity();
            root = root.child(render_notifications_drawer(
                &self.notifications_panel,
                self.drawer_anim_gen,
                closing,
                bottom_inset,
                move |_, cx| {
                    hud_close.update(cx, |this, cx| {
                        this.close_drawer(cx);
                    });
                },
                &t,
                cx,
            ));
        }

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolphin_app_state::{LibraryState, QueueState, SessionState};
    use dolphin_gamepad::Direction;
    use gpui::{WindowBounds, WindowOptions, bounds, point, size};

    #[test]
    fn stale_input_focus_handles_reports_hidden_input_when_leaving_general_category() {
        gpui_platform::headless().run(move |cx| {
            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    let backend = settings_panel::test_mock_backend();
                    let library = cx.new(|_| LibraryEntity(LibraryState::default()));
                    let queue = cx.new(|_| QueueUiEntity(QueueState::default()));
                    let session = cx.new(|_| SessionEntity(SessionState::default()));
                    let opts = WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds(
                            point(Pixels::ZERO, Pixels::ZERO),
                            size(Pixels::from(1280.0), Pixels::from(720.0)),
                        ))),
                        ..Default::default()
                    };
                    cx.open_window(opts, |_, cx| {
                        cx.new(|cx| GlobalHud::new(backend, library, queue, session, cx))
                    })
                    .expect("open GlobalHud test window")
                });

                cx.update(|cx| {
                    win.update(cx, |hud, window, cx| {
                        // Drawer closed -> input is hidden -> stale handle reported
                        assert_eq!(hud.stale_input_focus_handles(cx).len(), 1);

                        // Open Settings drawer on General -> input is visible -> no stale handles
                        hud.open_drawer(GlobalDrawer::Settings, cx);
                        assert!(hud.stale_input_focus_handles(cx).is_empty());

                        // Navigate to SteamGridDbApiKey (index 4) & enter text edit
                        assert!(hud.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        for _ in 0..4 {
                            assert!(hud.handle_gamepad_command(
                                GamepadCommand::Navigate(Direction::Down),
                                window,
                                cx
                            ));
                        }
                        assert!(hud.handle_gamepad_command(GamepadCommand::Confirm, window, cx));
                        assert!(hud.is_editing_text(cx));

                        // Exit edit -> step back to Rail -> move to Downloads category
                        assert!(hud.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert!(!hud.is_editing_text(cx));
                        assert!(hud.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert!(hud.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Down),
                            window,
                            cx
                        ));

                        assert_eq!(
                            hud.settings_panel().read(cx).active_category(),
                            SettingsCategory::Downloads
                        );
                        assert!(!hud.is_editing_text(cx));
                        assert_eq!(hud.stale_input_focus_handles(cx).len(), 1);
                    })
                    .expect("update GlobalHud window");
                });

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn open_settings_at_steamgriddb_opens_drawer_and_focuses_key_row() {
        gpui_platform::headless().run(move |cx| {
            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    cx.set_global(GamepadInputMode::default());
                    let backend = settings_panel::test_mock_backend();
                    let library = cx.new(|_| LibraryEntity(LibraryState::default()));
                    let queue = cx.new(|_| QueueUiEntity(QueueState::default()));
                    let session = cx.new(|_| SessionEntity(SessionState::default()));
                    let opts = WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds(
                            point(Pixels::ZERO, Pixels::ZERO),
                            size(Pixels::from(1280.0), Pixels::from(720.0)),
                        ))),
                        ..Default::default()
                    };
                    cx.open_window(opts, |_, cx| {
                        cx.new(|cx| GlobalHud::new(backend, library, queue, session, cx))
                    })
                    .expect("open GlobalHud test window")
                });

                cx.update(|cx| {
                    win.update(cx, |hud, _window, cx| {
                        assert_eq!(hud.active_drawer(), None);
                        hud.open_settings_at_steamgriddb(cx);
                        assert_eq!(hud.active_drawer(), Some(GlobalDrawer::Settings));
                        let panel = hud.settings_panel().read(cx);
                        assert_eq!(panel.active_category(), SettingsCategory::General);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        assert!(panel.is_capturing_back());
                    })
                    .expect("update GlobalHud window");
                });

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }
}
