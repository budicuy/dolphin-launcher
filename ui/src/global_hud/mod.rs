//! Shared Global HUD module owned by `RootShell` and reused across Classic Mode and Gamepad Mode.
//!
//! Renders the top vignette scrim, top-right floating badge chips (Downloads, Settings,
//! Notifications, 12h clock), and the 3 overlay drawers (`Downloads`, `Settings`, `Notifications`).

pub mod downloads_panel;
pub mod drawers;
pub mod local_game_settings;
pub mod notifications_panel;
pub mod settings_panel;
pub mod top_bar;

use std::sync::Arc;
use std::time::Duration;

use dolphin_backend_api::LauncherBackend;
use dolphin_components::{ActiveLocale, DesignTokens, LocaleExt, ThemeExt};
use dolphin_domain::RunningState;
use dolphin_gamepad::GamepadCommand;
use dolphin_ui_sfx::UiSfxKind;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Pixels, Render, StatefulInteractiveElement, Styled, StyledImage, Task, Window, div,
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
    GITHUB_REPO_URL, OFFICIAL_WEBSITE_URL, compute_download_ring_progress, pending_download_count,
    render_top_right_badges, total_settings_update_badge_count,
};

/// Active overlay drawer managed by [`GlobalHud`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalDrawer {
    Downloads,
    Settings,
    Notifications,
}

type CloseWindowCallback = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;
type OpenGameSettingsCallback = std::rc::Rc<dyn Fn(String, &mut App)>;

/// RootShell-owned shared HUD component rendering the top scrim, top-right floating badges,
/// and the single shared instance of `DownloadsPanel`, `SettingsPanel`, and `NotificationsPanel`.
pub struct GlobalHud {
    backend: Arc<dyn LauncherBackend>,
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
    hud_preview_lightbox_open: bool,
    on_close_window: Option<CloseWindowCallback>,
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
            let hud_weak = cx.entity().downgrade();
            move |cx| {
                let mut panel = SettingsPanel::new(backend, library, session, cx);
                panel.set_on_request_close(move |_window, cx| {
                    let _ = hud_weak.update(cx, |hud, cx| {
                        hud.close_drawer(cx);
                    });
                });
                panel
            }
        });

        let notifications_panel = cx.new({
            let backend = Arc::clone(&backend);
            let session = session.clone();
            move |cx| NotificationsPanel::new(backend, session, cx)
        });

        cx.observe(&queue, |_, _, cx| cx.notify()).detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe(&settings_panel, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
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
            backend,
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
            hud_preview_lightbox_open: false,
            on_close_window: None,
            _clock_task: clock_task,
        }
    }

    /// Sets the callback invoked when the user clicks the native CSD Close (`×`) button.
    pub fn set_on_close_window(&mut self, callback: CloseWindowCallback) {
        self.on_close_window = Some(callback);
    }

    /// Sets the callback invoked when Storage row action requests opening Game Settings.
    pub fn set_on_open_game_settings(
        &mut self,
        callback: OpenGameSettingsCallback,
        cx: &mut Context<Self>,
    ) {
        self.settings_panel.update(cx, |panel, _| {
            panel.set_on_open_game_settings(callback);
        });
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

    /// Opens the Settings drawer and focuses the `Dolphin HUD` category.
    pub fn open_settings_at_dolphin_hud(&mut self, cx: &mut Context<Self>) {
        self.open_drawer(GlobalDrawer::Settings, cx);
        self.settings_panel
            .update(cx, |p, cx| p.focus_dolphin_hud(cx));
    }

    /// Opens the Settings drawer and focuses the `Setup Local Game` category.
    pub fn open_settings_at_local_game(&mut self, cx: &mut Context<Self>) {
        self.open_drawer(GlobalDrawer::Settings, cx);
        self.settings_panel
            .update(cx, |p, cx| p.focus_local_game(cx));
    }

    /// Returns `true` when any preview lightbox (Dolphin HUD or Local Game Guide) is currently open.
    pub fn is_hud_preview_lightbox_open(&self, cx: &gpui::App) -> bool {
        self.hud_preview_lightbox_open
            || ((self.active_drawer == Some(GlobalDrawer::Settings)
                || self.closing_drawer == Some(GlobalDrawer::Settings))
                && (self.settings_panel.read(cx).is_hud_preview_lightbox_open()
                    || self
                        .settings_panel
                        .read(cx)
                        .is_local_game_guide_lightbox_open()))
    }

    /// Returns `(title, image_path)` for the active preview lightbox, if any.
    pub fn active_preview_lightbox(&self, cx: &gpui::App) -> Option<(String, &'static str)> {
        if self.hud_preview_lightbox_open {
            return Some((
                format!("Dolphin HUD — {}", cx.tr("settings.hud_overlay_overview")),
                "previews/dolphin-hud-preview.png",
            ));
        }
        if self.active_drawer == Some(GlobalDrawer::Settings)
            || self.closing_drawer == Some(GlobalDrawer::Settings)
        {
            let panel = self.settings_panel.read(cx);
            if panel.is_hud_preview_lightbox_open() {
                return Some((
                    format!("Dolphin HUD — {}", cx.tr("settings.hud_overlay_overview")),
                    "previews/dolphin-hud-preview.png",
                ));
            }
            if panel.is_local_game_guide_lightbox_open() {
                return Some((
                    cx.tr("local_runtime.guide_overview_title").to_string(),
                    "previews/local-game-guide.png",
                ));
            }
        }
        None
    }

    /// Opens the frameless full-window Dolphin HUD preview lightbox (usable with or without Settings drawer open).
    pub fn open_hud_preview_lightbox(&mut self, cx: &mut Context<Self>) {
        if !self.hud_preview_lightbox_open {
            self.hud_preview_lightbox_open = true;
            cx.notify();
        }
    }

    /// Closes any open preview lightbox (Dolphin HUD or Local Game Guide).
    pub fn close_hud_preview_lightbox(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        if self.hud_preview_lightbox_open {
            self.hud_preview_lightbox_open = false;
            changed = true;
        }
        self.settings_panel.update(cx, |p, cx| {
            p.close_hud_preview_lightbox(cx);
            p.close_local_game_guide_lightbox(cx);
        });
        if changed {
            cx.notify();
        }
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
        self.settings_panel.update(cx, |p, cx| p.reset_state(cx));
        self.notifications_panel
            .update(cx, |p, _| p.reset_gamepad_focus());
        cx.notify();
    }

    /// Returns `true` when the active drawer's panel should capture `Back` / `Esc`
    /// before closing the drawer.
    pub fn is_capturing_back(&self, cx: &App) -> bool {
        matches!(self.active_drawer, Some(GlobalDrawer::Settings))
            && self.settings_panel.read(cx).is_capturing_back(cx)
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
        if self.hud_preview_lightbox_open {
            if matches!(cmd, GamepadCommand::Back | GamepadCommand::Confirm) {
                self.close_hud_preview_lightbox(cx);
                Self::play_panel_command_sfx(GamepadCommand::Back, cx);
            }
            return true;
        }
        let Some(drawer) = self.active_drawer else {
            return false;
        };
        match drawer {
            GlobalDrawer::Downloads => {
                if cmd == GamepadCommand::Back {
                    self.close_drawer(cx);
                    return true;
                }
                let outcome = self
                    .downloads_panel
                    .update(cx, |p, cx| p.handle_gamepad_command_with_outcome(cmd, window, cx));
                if let Some(kind) = outcome.sfx() {
                    crate::play_ui_sfx(cx, kind);
                }
                outcome.is_handled()
            }
            GlobalDrawer::Notifications => {
                if cmd == GamepadCommand::Back {
                    self.close_drawer(cx);
                    return true;
                }
                let outcome = self
                    .notifications_panel
                    .update(cx, |p, cx| p.handle_gamepad_command_with_outcome(cmd, window, cx));
                if let Some(kind) = outcome.sfx() {
                    crate::play_ui_sfx(cx, kind);
                }
                outcome.is_handled()
            }
            GlobalDrawer::Settings => {
                let outcome = self
                    .settings_panel
                    .update(cx, |p, cx| p.handle_gamepad_command_with_outcome(cmd, window, cx));
                if outcome.is_handled() {
                    if let Some(kind) = outcome.sfx() {
                        crate::play_ui_sfx(cx, kind);
                    }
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let chrome_geom = crate::root_shell::window_chrome::WindowChromeGeometry::from_window(window);
        let close_cb = self.on_close_window.clone();
        let window_controls_el = crate::root_shell::window_chrome::render_window_controls(
            chrome_geom,
            true,
            move |window, cx| {
                if let Some(ref cb) = close_cb {
                    cb(window, cx);
                } else {
                    window.remove_window();
                    cx.quit();
                }
            },
            &t,
        );
        let queue = self.queue.read(cx);
        let sess = self.session.read(cx);

        let active_download_count = pending_download_count(&queue.snapshot);
        let download_progress = compute_download_ring_progress(queue);
        let settings_update_count = total_settings_update_badge_count(
            &sess.native_proton,
            &sess.dolphin_hud,
            &sess.app_update,
        );
        let notification_count = sess.notification_history().len();

        let bottom_inset = if self.is_gamepad_mode {
            t.scale.gamepad_guide_bar_height()
        } else {
            Pixels::ZERO
        };

        let hud_dl = cx.entity();
        let hud_set = cx.entity();
        let hud_notif = cx.entity();
        let hud_website = cx.entity();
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
                    let blocked = hud_website.read(cx);
                    if blocked.interactions_blocked
                        || blocked.active_drawer.is_some()
                        || blocked.closing_drawer.is_some()
                    {
                        return;
                    }
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    let backend = Arc::clone(&blocked.backend);
                    cx.spawn(async move |_| {
                        let _ = backend
                            .open_external(dolphin_domain::ExternalTarget::Url(
                                OFFICIAL_WEBSITE_URL.to_string(),
                            ))
                            .await;
                    })
                    .detach();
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
                    let backend = Arc::clone(&blocked.backend);
                    cx.spawn(async move |_| {
                        let _ = backend
                            .open_external(dolphin_domain::ExternalTarget::Url(
                                GITHUB_REPO_URL.to_string(),
                            ))
                            .await;
                    })
                    .detach();
                },
                window_controls_el,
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
                cx,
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

/// Renders the blurred preview lightbox above drawers and modals while keeping
/// the bottom navigation guide bar visible (`bottom_inset`).
pub fn render_image_preview_lightbox(
    title: impl Into<gpui::SharedString>,
    image_path: &'static str,
    bottom_inset: Pixels,
    on_close: impl Fn(&mut Window, &mut App) + Clone + 'static,
    t: &DesignTokens,
) -> gpui::AnyElement {
    let title = title.into();
    let on_close_backdrop = on_close.clone();
    let on_close_btn = on_close.clone();
    let on_close_scope = on_close;
    let backdrop = div()
        .id("global-hud-preview-lightbox-backdrop")
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(bottom_inset)
        .backdrop_blur(t.scale.drawer_backdrop_blur())
        .bg(t.colors.bg_drawer_backdrop)
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p(t.scale.space_xl())
        .cursor_pointer()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            dolphin_components::emit_component_sfx(
                cx,
                dolphin_components::ComponentSfxEvent::Back,
            );
            on_close_backdrop(window, cx);
        })
        .child(
            div()
                .id("global-hud-preview-lightbox-frame")
                .w(Pixels::from(940.0))
                .max_w(gpui::relative(0.80))
                .p(t.scale.space_md())
                .rounded(t.radius.lg)
                .bg(t.colors.bg_canvas)
                .border_1()
                .border_color(t.colors.border_strong)
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .cursor_default()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .text_size(t.typography.sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(title),
                        )
                        .child(
                            dolphin_components::Button::new("")
                                .id("global-hud-preview-lightbox-close")
                                .focus_id("hud_preview_lightbox_close")
                                .tone(dolphin_components::ButtonTone::Secondary)
                                .size(dolphin_components::ButtonSize::Sm)
                                .sfx(Some(dolphin_components::ComponentSfxEvent::Back))
                                .icon(
                                    gpui::svg()
                                        .path("icons/x.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_primary),
                                )
                                .on_activate(move |window, cx| {
                                    on_close_btn(window, cx);
                                }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(Pixels::from(512.0))
                        .max_h(gpui::relative(0.72))
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface_elevated)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .overflow_hidden()
                        .child(
                            gpui::img(image_path)
                                .size_full()
                                .rounded(t.radius.md)
                                .object_fit(gpui::ObjectFit::Contain),
                        ),
                ),
        );

    let on_close_handler = on_close_scope.clone();
    dolphin_components::focus::FocusScope::new(
        "hud_preview_lightbox",
        dolphin_components::focus::ScopeLayer::Dialog,
        backdrop,
    )
    .default_node("hud_preview_lightbox_close")
    .popup_handler(std::rc::Rc::new(move |cmd, window, cx| match cmd {
        dolphin_components::focus::FocusCommand::Back => {
            let cb = on_close_handler.clone();
            window.defer(cx, move |window, cx| cb(window, cx));
            if let Some(_engine) = cx.try_global::<dolphin_components::focus::FocusEngine>() {
                cx.global_mut::<dolphin_components::focus::FocusEngine>()
                    .unmount_scope(&dolphin_components::focus::FocusScopeId::from(
                        "hud_preview_lightbox",
                    ));
            }
            dolphin_components::focus::FocusHandlerOutcome::Consumed(
                dolphin_components::ComponentSfxEvent::Back,
            )
        }
        _ => dolphin_components::focus::FocusHandlerOutcome::ConsumedSilent,
    }))
    .on_dismiss(move |window, cx| {
        on_close_scope(window, cx);
    })
    .into_any_element()
}

/// Renders the blurred Dolphin HUD preview lightbox above drawers and modals while keeping
/// the bottom navigation guide bar visible (`bottom_inset`).
pub fn render_hud_preview_lightbox(
    bottom_inset: Pixels,
    on_close: impl Fn(&mut Window, &mut App) + Clone + 'static,
    t: &DesignTokens,
    cx: &App,
) -> gpui::AnyElement {
    render_image_preview_lightbox(
        format!("Dolphin HUD — {}", cx.tr("settings.hud_overlay_overview")),
        "previews/dolphin-hud-preview.png",
        bottom_inset,
        on_close,
        t,
    )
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

                        // Navigate to SteamGridDbApiKey & enter text edit
                        let key_idx = hud
                            .settings_panel()
                            .read(cx)
                            .focus_rows(cx)
                            .iter()
                            .position(|r| matches!(r, SettingsRow::SteamGridDbApiKey))
                            .expect("SteamGridDbApiKey row present");
                        assert!(hud.handle_gamepad_command(
                            GamepadCommand::Navigate(Direction::Right),
                            window,
                            cx
                        ));
                        for _ in 0..key_idx {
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
                        assert!(panel.is_capturing_back(cx));
                    })
                    .expect("update GlobalHud window");
                });

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn open_settings_at_dolphin_hud_opens_drawer_on_dolphin_hud_category() {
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
                        hud.open_settings_at_dolphin_hud(cx);
                        assert_eq!(hud.active_drawer(), Some(GlobalDrawer::Settings));
                        let panel = hud.settings_panel().read(cx);
                        assert_eq!(panel.active_category(), SettingsCategory::DolphinHud);
                        assert_eq!(panel.active_zone(), SettingsFocusZone::Content);
                        assert!(!panel.is_hud_preview_lightbox_open());
                    })
                    .expect("update GlobalHud window");
                    win.update(cx, |hud, window, cx| {
                        hud.settings_panel()
                            .update(cx, |p, cx| p.open_hud_preview_lightbox(cx));
                        assert!(hud.settings_panel().read(cx).is_hud_preview_lightbox_open());
                        assert!(hud.settings_panel().read(cx).is_capturing_back(cx));
                        assert!(hud.handle_gamepad_command(GamepadCommand::Back, window, cx));
                        assert!(!hud.settings_panel().read(cx).is_hud_preview_lightbox_open());
                    })
                    .expect("toggle lightbox");
                });

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }
}
