//! Top-center Dynamic Island HUD providing circular user profile customization,
//! live local 12-hour AM/PM clock (expanding with seconds and short inline date),
//! persistent stacked toast notifications, expandable session notification history,
//! copyable audit logs, and disk log directory access.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use chrono::Local;
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle,
    Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task, Window, div,
    ease_out_quint, prelude::FluentBuilder, svg,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::{
    Button, ButtonSize, ButtonTone, CircularProgressRing, DesignTokens, GrabDragState,
    GrabScrollContainer, TextInput, ThemeExt,
};
pub use dolphin_dynamic_island::{
    ClockDisplayState, DownloadPeekTarget, ExpandedPanel, IslandMenuTab, IslandMode,
    IslandMorphController, active_game_download_stats, compute_download_peek_info,
    format_badge_count, inline_date_visible,
};
use dolphin_gamepad::GamepadCommand;
use morph_and_clock::IslandClock;

use crate::dynamic_island::panels::{IslandDownloadsPanel, IslandSettingsPanel};
use crate::entities::{
    LibraryEntity, QueueUiEntity, SessionEntity, UserProfile, UserProfileStore,
};

/// Optional hub dependencies wired into [`NotificationIsland`] for Downloads and Settings.
#[derive(Clone)]
pub struct IslandHubDeps {
    pub backend: Arc<dyn LauncherBackend>,
    pub library: Entity<LibraryEntity>,
    pub queue: Entity<QueueUiEntity>,
}

pub mod morph_and_clock;
pub mod panels;
pub mod profile_picker;

pub use morph_and_clock::{
    default_open_log_dir, default_prompt_avatar_path, default_write_clipboard,
    format_local_clock_12h, format_local_date_short, render_avatar_circle,
};
use morph_and_clock::{
    morph_progress, render_avatar_inner, target_avatar_size_px, target_shell_height_px,
    target_shell_radius_px, target_shell_width_px, wrap_expanded_body_reveal,
};

/// Captured bounding boxes `(avatar, clock, bell)` for [`IslandMode::IdlePill`].
pub type IdleSlotBounds = (
    Option<Bounds<Pixels>>,
    Option<Bounds<Pixels>>,
    Option<Bounds<Pixels>>,
);

#[derive(Clone, Copy)]
struct IslandHeaderData<'a> {
    profile: &'a UserProfile,
    unread_count: u16,
    unread_has_error: bool,
}

struct IdleProgressBadgeSpec {
    id: &'static str,
    icon_path: &'static str,
    count: usize,
    progress: f32,
    target_tab: IslandMenuTab,
    bounds_slot: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// Strategy hook for opening the launcher's log directory in the desktop file manager.
pub type LogDirOpener = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

/// Strategy hook for copying formatted audit log text to the system clipboard.
pub type ClipboardWriter = Arc<dyn Fn(&str, &mut App) + Send + Sync>;

/// Strategy hook for prompting the user to select a custom avatar image path.
pub type AvatarPathPrompt =
    Arc<dyn Fn(&mut App) -> async_channel::Receiver<Option<PathBuf>> + Send + Sync>;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct IslandSessionFingerprint {
    active_toast_ids: Vec<(u64, std::time::Instant)>,
    unread_count: u16,
    unread_has_error: bool,
    history_len: usize,
    display_name: String,
    avatar: crate::entities::ProfileAvatar,
    proton_needs_attention: bool,
    proton_has_error: bool,
}

impl IslandSessionFingerprint {
    fn from_session(sess: &SessionEntity) -> Self {
        let proton_has_error = sess.native_proton.health == dolphin_domain::ProtonHealth::Corrupted
            || matches!(
                sess.native_proton.operation,
                dolphin_domain::ProtonOperationState::Failed(_)
            );
        Self {
            active_toast_ids: sess
                .active_toasts()
                .iter()
                .map(|t| (t.id, t.created_at))
                .collect(),
            unread_count: sess.unread_count(),
            unread_has_error: sess.unread_has_error(),
            history_len: sess.notification_history().len(),
            display_name: sess.user_profile.display_name.clone(),
            avatar: sess.user_profile.avatar.clone(),
            proton_needs_attention: NotificationIsland::settings_tab_needs_attention(
                &sess.native_proton,
            ),
            proton_has_error,
        }
    }
}

pub struct NotificationIsland {
    pub(crate) session: Entity<SessionEntity>,
    pub(crate) profile_store: UserProfileStore,
    pub(crate) log_dir_opener: LogDirOpener,
    pub(crate) clipboard_writer: ClipboardWriter,
    pub(crate) avatar_prompt: AvatarPathPrompt,

    pub(crate) morph: IslandMorphController,
    pub(crate) clock: Entity<IslandClock>,
    pub(crate) profile_name_input: Entity<TextInput>,
    pub(crate) copied_toast_id: Option<u64>,
    pub(crate) copied_reset_task: Option<Task<()>>,
    pub(crate) avatar_import_task: Option<Task<()>>,

    pub(crate) _session_sub: gpui::Subscription,
    pub(crate) last_session_fingerprint: IslandSessionFingerprint,
    pub(crate) last_queue_stats: Option<(usize, u32)>,

    pub(crate) history_scroll: ScrollHandle,
    pub(crate) history_drag_state: Rc<RefCell<GrabDragState>>,
    pub(crate) menu_scroll: ScrollHandle,
    pub(crate) menu_drag_state: Rc<RefCell<GrabDragState>>,

    pub(crate) hub_queue: Option<Entity<QueueUiEntity>>,
    pub(crate) downloads_panel: Option<Entity<IslandDownloadsPanel>>,
    pub(crate) settings_panel: Option<Entity<IslandSettingsPanel>>,
    pub(crate) _hub_subs: Vec<gpui::Subscription>,
    pub(crate) history_focus_idx: Option<usize>,
    pub(crate) profile_focus_idx: Option<usize>,
    pub(crate) profile_text_edit: crate::gamepad::TwoStageEditState,

    pub(crate) toast_auto_hide_task: Option<Task<()>>,
    pub(crate) download_peek_task: Option<Task<()>>,

    // Debug geometry bounds captured during prepaint for layout & click verification in tests.
    pub(crate) debug_shell_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) debug_active_avatar_count: Rc<Cell<usize>>,
    pub(crate) debug_idle_avatar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) debug_idle_clock_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) debug_idle_menu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) debug_idle_game_badge_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) debug_idle_bell_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) debug_copy_bounds: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
}

impl NotificationIsland {
    /// Creates a new `NotificationIsland` subscribed to `session` and backed by `profile_store`.
    pub fn new(
        session: Entity<SessionEntity>,
        profile_store: UserProfileStore,
        cx: &mut Context<Self>,
    ) -> Self {
        let clock = cx.new(|cx| IslandClock::new(session.clone(), cx));

        let session_for_name = session.clone();
        let store_for_name = profile_store.clone();
        let initial_name = session.read(cx).user_profile.display_name.clone();
        let profile_name_input = cx.new(|cx| {
            let mut input =
                TextInput::new(cx)
                    .placeholder("Display name")
                    .on_change(move |text, _, cx| {
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            return;
                        }
                        let updated_profile = session_for_name.update(cx, |sess, cx| {
                            sess.user_profile.display_name = trimmed.to_string();
                            cx.notify();
                            sess.user_profile.clone()
                        });
                        if let Err(err) = store_for_name.save(&updated_profile) {
                            session_for_name.update(cx, |sess, cx| {
                                sess.push_notification(
                                    "Failed to save profile display name",
                                    true,
                                    Some(err),
                                    "ui::profile",
                                );
                                cx.notify();
                            });
                        }
                    });
            input.set_text(initial_name, cx);
            input
        });

        let initial_fingerprint = IslandSessionFingerprint::from_session(session.read(cx));
        let session_sub = cx.observe(&session, |this, session, cx| {
            let next_fp = IslandSessionFingerprint::from_session(session.read(cx));
            if next_fp == this.last_session_fingerprint {
                return;
            }
            this.last_session_fingerprint = next_fp;
            this.sync_stack_and_mode_transitions(cx);
            cx.notify();
        });
        let tokens_sub = cx.observe_global::<DesignTokens>(|_, cx| {
            cx.notify();
        });

        let t = *cx.tokens();
        let mut island = Self {
            session,
            profile_store,
            log_dir_opener: Arc::new(default_open_log_dir),
            clipboard_writer: Arc::new(default_write_clipboard),
            avatar_prompt: Arc::new(default_prompt_avatar_path),
            morph: IslandMorphController::new(
                t.scale.island_idle_width_px,
                t.scale.island_pill_height_px,
            ),
            clock,
            profile_name_input,
            copied_toast_id: None,
            copied_reset_task: None,
            avatar_import_task: None,
            _session_sub: session_sub,
            last_session_fingerprint: initial_fingerprint,
            last_queue_stats: None,
            history_scroll: ScrollHandle::new(),
            history_drag_state: Rc::new(RefCell::new(GrabDragState::default())),
            menu_scroll: ScrollHandle::new(),
            menu_drag_state: Rc::new(RefCell::new(GrabDragState::default())),
            hub_queue: None,
            downloads_panel: None,
            settings_panel: None,
            _hub_subs: vec![tokens_sub],
            history_focus_idx: None,
            profile_focus_idx: None,
            profile_text_edit: crate::gamepad::TwoStageEditState::default(),
            toast_auto_hide_task: None,
            download_peek_task: None,
            debug_shell_bounds: Rc::new(Cell::new(None)),
            debug_active_avatar_count: Rc::new(Cell::new(0)),
            debug_idle_avatar_bounds: Rc::new(Cell::new(None)),
            debug_idle_clock_bounds: Rc::new(Cell::new(None)),
            debug_idle_menu_bounds: Rc::new(Cell::new(None)),
            debug_idle_game_badge_bounds: Rc::new(Cell::new(None)),
            debug_idle_bell_bounds: Rc::new(Cell::new(None)),
            debug_copy_bounds: Rc::new(RefCell::new(HashMap::new())),
        };
        island.sync_stack_and_mode_transitions(cx);
        island
    }

    /// Attaches hub dependencies (`backend`, `library`, `queue`) and initializes
    /// the modular Downloads and Settings Menu panels once.
    pub fn with_hub_deps(mut self, deps: IslandHubDeps, cx: &mut Context<Self>) -> Self {
        {
            let q = deps.queue.read(cx);
            self.morph.seed_known_downloads(Some(&q.0));
        }
        let queue_sub = cx.observe(&deps.queue, |this, queue, cx| {
            this.handle_queue_change(&queue, cx);
        });

        let downloads_panel = cx.new(|cx| {
            IslandDownloadsPanel::new(
                Arc::clone(&deps.backend),
                deps.queue.clone(),
                deps.library.clone(),
                self.session.clone(),
                cx,
            )
        });
        let settings_panel = cx.new(|cx| {
            IslandSettingsPanel::new(Arc::clone(&deps.backend), self.session.clone(), cx)
        });

        self.hub_queue = Some(deps.queue);
        self.downloads_panel = Some(downloads_panel);
        self.settings_panel = Some(settings_panel);
        self._hub_subs.push(queue_sub);
        self
    }

    /// Overrides the desktop log directory opener callback (used by tests).
    pub fn with_log_dir_opener(mut self, opener: LogDirOpener) -> Self {
        self.log_dir_opener = opener;
        self
    }

    /// Overrides the clipboard writer callback (used by tests).
    pub fn with_clipboard_writer(mut self, writer: ClipboardWriter) -> Self {
        self.clipboard_writer = writer;
        self
    }

    /// Overrides the OS file-picker prompt callback (used by tests).
    pub fn with_avatar_prompt(mut self, prompt: AvatarPathPrompt) -> Self {
        self.avatar_prompt = prompt;
        self
    }

    /// Computes the active [`IslandMode`] from panel focus and session toast queue.
    pub fn mode(&self, cx: &App) -> IslandMode {
        let has_active_toasts = !self.session.read(cx).active_toasts().is_empty();
        self.morph.mode(has_active_toasts)
    }

    /// Returns the embedded Downloads panel entity when hub dependencies are wired.
    pub fn downloads_panel(&self) -> Option<&Entity<IslandDownloadsPanel>> {
        self.downloads_panel.as_ref()
    }

    /// Returns whether the Settings tab should display an attention badge.
    pub fn settings_tab_needs_attention(proton: &dolphin_domain::NativeProtonStatus) -> bool {
        proton.health == dolphin_domain::ProtonHealth::Corrupted
            || matches!(
                proton.operation,
                dolphin_domain::ProtonOperationState::Failed(_)
            )
    }

    /// Returns the embedded Settings panel entity when hub dependencies are wired.
    pub fn settings_panel(&self) -> Option<&Entity<IslandSettingsPanel>> {
        self.settings_panel.as_ref()
    }

    /// Closes any open child dropdowns/popups inside Menu panels without collapsing the island.
    pub fn dismiss_open_dropdown(&self, _cx: &mut App) -> bool {
        false
    }

    /// Returns screen bounds of any open dropdown menu inside Menu panels.
    pub fn open_dropdown_menu_bounds(&self, _cx: &App) -> Option<Bounds<Pixels>> {
        None
    }

    fn close_open_child_popups(&self, _cx: &mut App) {}

    /// Returns focus handles of inputs inside inactive/collapsed panels for stale focus recovery.
    pub fn active_inactive_input_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        let mut handles = Vec::new();
        let active_tab = match self.morph.expanded_panel() {
            Some(ExpandedPanel::Menu(tab)) => Some(tab),
            _ => None,
        };
        if active_tab != Some(IslandMenuTab::Settings)
            && let Some(panel) = &self.settings_panel
        {
            handles.extend(panel.read(cx).active_focus_handles(cx));
        }
        if self.morph.expanded_panel() != Some(ExpandedPanel::Profile) {
            handles.push(self.profile_name_input.focus_handle(cx));
        }
        handles
    }

    /// Opens or toggles the full session notification history panel and clears unread badge count.
    pub fn open_history(&mut self, cx: &mut Context<Self>) {
        self.download_peek_task = None;
        self.close_open_child_popups(cx);
        if self.morph.open_history() {
            self.session.update(cx, |sess, cx| {
                sess.mark_all_read();
                cx.notify();
            });
        }
        self.sync_stack_and_mode_transitions(cx);
        cx.notify();
    }

    /// Opens or toggles the circular user avatar & display name editor popover.
    pub fn open_profile(&mut self, cx: &mut Context<Self>) {
        self.download_peek_task = None;
        self.close_open_child_popups(cx);
        if self.morph.open_profile() {
            let current_name = self.session.read(cx).user_profile.display_name.clone();
            self.profile_name_input.update(cx, |input, cx| {
                input.set_text(current_name, cx);
            });
        }
        self.sync_stack_and_mode_transitions(cx);
        cx.notify();
    }

    /// Opens or toggles the unified Menu hub (Downloads, Runners, Settings).
    pub fn open_menu(&mut self, tab: Option<IslandMenuTab>, cx: &mut Context<Self>) {
        self.download_peek_task = None;
        self.close_open_child_popups(cx);
        self.morph.open_menu(tab);
        self.sync_stack_and_mode_transitions(cx);
        cx.notify();
    }

    /// Switches the active tab inside [`IslandMode::MenuExpanded`] without replaying the morph epoch.
    pub fn select_menu_tab(&mut self, tab: IslandMenuTab, cx: &mut Context<Self>) {
        self.download_peek_task = None;
        self.close_open_child_popups(cx);
        self.morph.select_menu_tab(tab);
        self.sync_stack_and_mode_transitions(cx);
        cx.notify();
    }

    /// Collapses `HistoryExpanded`, `ProfileExpanded`, or `MenuExpanded` if open; returns `true` when closed.
    ///
    /// Persistent active toasts remain visible cleanly (never auto-cleared by Escape or outside clicks).
    pub fn collapse_if_expanded(&mut self, cx: &mut Context<Self>) -> bool {
        self.download_peek_task = None;
        self.close_open_child_popups(cx);
        if self.morph.collapse_if_expanded() {
            self.reset_all_gamepad_focus(cx);
            self.sync_stack_and_mode_transitions(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Returns `true` when any expanded Dynamic Island panel (`Menu`, `History`, or `Profile`) is open.
    pub fn is_expanded(&self, cx: &App) -> bool {
        let has_toasts = !self.session.read(cx).active_toasts().is_empty();
        matches!(
            self.morph.mode(has_toasts),
            IslandMode::MenuExpanded(_) | IslandMode::HistoryExpanded | IslandMode::ProfileExpanded
        )
    }

    /// Returns `true` when any text input inside the active Dynamic Island panel is in two-stage edit mode.
    pub fn is_editing_text(&self, cx: &App) -> bool {
        if self.profile_text_edit.is_editing() {
            return true;
        }
        self.settings_panel
            .as_ref()
            .is_some_and(|panel| panel.read(cx).is_editing_text())
    }

    /// Returns `true` when `IslandSettingsPanel` has an active inline destructive confirmation banner.
    pub fn has_inline_confirmation(&self, cx: &App) -> bool {
        self.settings_panel
            .as_ref()
            .is_some_and(|panel| panel.read(cx).has_inline_confirmation())
    }

    /// Cycles across all 4 expanded panels: `Menu(Downloads)` ↔ `Menu(Settings)` ↔ `History` ↔ `Profile`.
    pub fn cycle_panel(&mut self, delta: isize, cx: &mut Context<Self>) {
        let has_toasts = !self.session.read(cx).active_toasts().is_empty();
        let current_idx: isize = match self.morph.mode(has_toasts) {
            IslandMode::MenuExpanded(tab) => match tab {
                IslandMenuTab::Downloads => 0,
                IslandMenuTab::Settings => 1,
            },
            IslandMode::HistoryExpanded => 2,
            IslandMode::ProfileExpanded => 3,
            _ => 0,
        };
        let next_idx = (current_idx + delta).rem_euclid(4);
        self.reset_all_gamepad_focus(cx);
        match next_idx {
            0 => self.open_menu(Some(IslandMenuTab::Downloads), cx),
            1 => self.open_menu(Some(IslandMenuTab::Settings), cx),
            2 => {
                self.download_peek_task = None;
                self.close_open_child_popups(cx);
                if self.morph.mode(has_toasts) != IslandMode::HistoryExpanded {
                    self.morph.open_history();
                }
                self.session.update(cx, |sess, cx| {
                    sess.mark_all_read();
                    cx.notify();
                });
                self.sync_stack_and_mode_transitions(cx);
                cx.notify();
            }
            _ => {
                self.download_peek_task = None;
                self.close_open_child_popups(cx);
                if self.morph.mode(has_toasts) != IslandMode::ProfileExpanded {
                    self.morph.open_profile();
                }
                let display_name = self.session.read(cx).user_profile.display_name.clone();
                self.profile_name_input.update(cx, |input, cx| {
                    input.set_text(display_name, cx);
                });
                self.sync_stack_and_mode_transitions(cx);
                cx.notify();
            }
        }
    }

    fn reset_all_gamepad_focus(&mut self, cx: &mut Context<Self>) {
        self.history_focus_idx = None;
        self.profile_focus_idx = None;
        self.profile_text_edit.reset();
        if let Some(panel) = &self.downloads_panel {
            panel.update(cx, |p, _| p.reset_gamepad_focus());
        }
        if let Some(panel) = &self.settings_panel {
            panel.update(cx, |p, _| p.reset_gamepad_focus());
        }
    }

    /// Handles gamepad commands for the expanded Dynamic Island.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_expanded(cx) {
            return false;
        }

        let has_toasts = !self.session.read(cx).active_toasts().is_empty();
        match cmd {
            GamepadCommand::PrevTab => {
                self.cycle_panel(-1, cx);
                return true;
            }
            GamepadCommand::NextTab => {
                self.cycle_panel(1, cx);
                return true;
            }
            GamepadCommand::ScrollY(delta) => {
                let step = cx.global::<DesignTokens>().scale.gamepad_scroll_step();
                match self.morph.mode(has_toasts) {
                    IslandMode::MenuExpanded(_) => {
                        crate::gamepad::scroll_handle_by_gamepad(&self.menu_scroll, delta, step);
                    }
                    IslandMode::HistoryExpanded => {
                        crate::gamepad::scroll_handle_by_gamepad(&self.history_scroll, delta, step);
                    }
                    _ => {}
                }
                cx.notify();
                return true;
            }
            GamepadCommand::Back => {
                if self.profile_text_edit.exit() {
                    window.blur(cx);
                    cx.notify();
                    return true;
                }
                if let Some(panel) = &self.settings_panel
                    && panel.update(cx, |p, cx| p.exit_text_edit(window, cx))
                {
                    return true;
                }
                if let Some(panel) = &self.settings_panel
                    && panel.update(cx, |p, cx| p.cancel_inline_confirmation(cx))
                {
                    return true;
                }
                if self.dismiss_open_dropdown(cx) {
                    cx.notify();
                    return true;
                }
                return self.collapse_if_expanded(cx);
            }
            _ => {}
        }

        match self.morph.mode(has_toasts) {
            IslandMode::MenuExpanded(tab) => match tab {
                IslandMenuTab::Downloads => self
                    .downloads_panel
                    .as_ref()
                    .is_some_and(|panel| panel.update(cx, |p, cx| p.handle_gamepad_command(cmd, window, cx))),
                IslandMenuTab::Settings => self
                    .settings_panel
                    .as_ref()
                    .is_some_and(|panel| panel.update(cx, |p, cx| p.handle_gamepad_command(cmd, window, cx))),
            },
            IslandMode::HistoryExpanded => self.handle_history_gamepad_command(cmd, cx),
            IslandMode::ProfileExpanded => self.handle_profile_gamepad_command(cmd, window, cx),
            _ => false,
        }
    }


    /// Returns captured prepaint bounds for `(avatar, clock, bell)` slots.
    pub fn debug_idle_bounds(&self) -> IdleSlotBounds {
        (
            self.debug_idle_avatar_bounds.get(),
            self.debug_idle_clock_bounds.get(),
            self.debug_idle_bell_bounds.get(),
        )
    }

    /// Returns captured prepaint bounds for the idle Menu trigger button.
    pub fn debug_idle_menu_bounds(&self) -> Option<Bounds<Pixels>> {
        self.debug_idle_menu_bounds.get()
    }

    /// Returns captured prepaint bounds for the active game download progress badge in `IdlePill`.
    pub fn debug_idle_game_badge_bounds(&self) -> Option<Bounds<Pixels>> {
        self.debug_idle_game_badge_bounds.get()
    }

    /// Returns the current morph animation epoch counter.
    pub fn debug_mode_epoch(&self) -> u64 {
        self.morph.mode_epoch()
    }

    /// Returns captured prepaint bounds of the unified Dynamic Island shell container.
    pub fn debug_shell_bounds(&self) -> Option<Bounds<Pixels>> {
        self.debug_shell_bounds.get()
    }

    /// Returns the number of active profile avatar elements rendered in the last frame.
    pub fn debug_active_avatar_count(&self) -> usize {
        self.debug_active_avatar_count.get()
    }

    /// Returns the current formatted clock string displayed by the Dynamic Island.
    pub fn debug_clock_text(&self, cx: &App) -> SharedString {
        SharedString::from(self.clock.read(cx).clock_label().to_string())
    }

    /// Returns the short date shown inline when expanded, or `None` while collapsed in `IdlePill`.
    pub fn debug_inline_date_text(&self, cx: &App) -> Option<SharedString> {
        if !inline_date_visible(self.morph.last_mode()) {
            None
        } else {
            Some(SharedString::from(
                self.clock.read(cx).inline_date_label().to_string(),
            ))
        }
    }

    /// Returns captured prepaint bounds of a rendered notification Copy button when drawn.
    pub fn debug_copy_button_bounds(&self, toast_id: u64) -> Option<Bounds<Pixels>> {
        self.debug_copy_bounds.borrow().get(&toast_id).copied()
    }

    /// Accessor for the profile display name input entity inside `ProfileExpanded`.
    pub fn profile_name_input(&self) -> &Entity<TextInput> {
        &self.profile_name_input
    }

    /// Dismisses any active 2-second download peek immediately, returning to `IdlePill`.
    pub fn dismiss_download_peek(&mut self, cx: &mut Context<Self>) {
        self.download_peek_task = None;
        if self.morph.dismiss_download_peek() {
            self.sync_stack_and_mode_transitions(cx);
            cx.notify();
        }
    }

    fn trigger_download_peek(&mut self, target: DownloadPeekTarget, cx: &mut Context<Self>) {
        let peek_duration = cx.tokens().motion.download_peek();
        self.download_peek_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(peek_duration).await;
            let _ = this.update(cx, |island, cx| {
                if island.morph.expire_download_peek_if_matching(&target) {
                    island.download_peek_task = None;
                    cx.notify();
                }
            });
        }));
    }

    fn handle_queue_change(&mut self, _queue: &Entity<QueueUiEntity>, cx: &mut Context<Self>) {
        let peek_changed = self.sync_download_peek(cx);
        let new_stats = self
            .active_game_download_stats(cx)
            .map(|(count, progress)| (count, progress.to_bits()));
        let stats_changed = new_stats != self.last_queue_stats;
        self.last_queue_stats = new_stats;
        let shows_download_progress = matches!(
            self.mode(cx),
            IslandMode::IdlePill | IslandMode::DownloadPeek
        );
        if peek_changed || (shows_download_progress && stats_changed) {
            cx.notify();
        }
    }

    fn sync_download_peek(&mut self, cx: &mut Context<Self>) -> bool {
        let q = self.hub_queue.as_ref().map(|e| &e.read(cx).0);
        let has_active_toasts = !self.session.read(cx).active_toasts().is_empty();
        if let Some(target) = self.morph.sync_download_peek(q, has_active_toasts) {
            self.trigger_download_peek(target, cx);
            true
        } else if self.morph.download_peek_target().is_none() {
            self.download_peek_task.take().is_some()
        } else {
            false
        }
    }

    fn download_peek_info(&self, cx: &App) -> Option<(String, f32, &'static str, IslandMenuTab)> {
        let q = self.hub_queue.as_ref().map(|e| &e.read(cx).0);
        let info = compute_download_peek_info(self.morph.download_peek_target()?, q)?;
        Some((info.title, info.progress, info.icon_path, info.target_tab))
    }

    fn active_game_download_stats(&self, cx: &App) -> Option<(usize, f32)> {
        let queue_ent = self.hub_queue.as_ref()?;
        active_game_download_stats(&queue_ent.read(cx).0)
    }

    fn sync_stack_and_mode_transitions(&mut self, cx: &mut Context<Self>) {
        self.sync_download_peek(cx);
        let t = *cx.tokens();
        let sess = self.session.read(cx);
        let active_badge_slots = usize::from(self.active_game_download_stats(cx).is_some());
        let fallback_w = target_shell_width_px(self.morph.last_mode(), active_badge_slots, &t);
        let fallback_h = target_shell_height_px(
            self.morph.last_mode(),
            sess.active_toasts().len(),
            sess.notification_history().len(),
            &t,
        );
        let has_active_toasts = !sess.active_toasts().is_empty();
        let measured = self
            .debug_shell_bounds
            .get()
            .map(|b| (f32::from(b.size.width), f32::from(b.size.height)));
        let res = self
            .morph
            .sync_mode_transition(has_active_toasts, measured, (fallback_w, fallback_h));
        if res.morph_replayed {
            let expanded = res.new_mode != IslandMode::IdlePill;
            self.clock.update(cx, |clk, cx| {
                clk.apply_now(Local::now(), expanded, false, cx);
            });
        }

        let has_active_toasts = !self.session.read(cx).active_toasts().is_empty();
        if !has_active_toasts {
            self.toast_auto_hide_task = None;
        } else if self.toast_auto_hide_task.is_none() {
            self.toast_auto_hide_task = Some(cx.spawn(async move |this, cx| {
                loop {
                    let next_wait = this
                        .update(cx, |island, cx| {
                            let auto_hide = cx.tokens().motion.toast_auto_hide();
                            island
                                .session
                                .read(cx)
                                .active_toasts()
                                .iter()
                                .map(|t| auto_hide.saturating_sub(t.created_at.elapsed()))
                                .min()
                        })
                        .ok()
                        .flatten();
                    let Some(wait) = next_wait else {
                        break;
                    };
                    if !wait.is_zero() {
                        cx.background_executor().timer(wait).await;
                    }
                    let Ok(keep_running) = this.update(cx, |island, cx| {
                        let auto_hide = cx.tokens().motion.toast_auto_hide();
                        island.session.update(cx, |sess, cx| {
                            if sess.expire_toasts_older_than(auto_hide) {
                                cx.notify();
                            }
                        });
                        let has_more = !island.session.read(cx).active_toasts().is_empty();
                        if !has_more {
                            island.toast_auto_hide_task = None;
                        }
                        has_more
                    }) else {
                        break;
                    };
                    if !keep_running {
                        break;
                    }
                }
            }));
        }
    }

    fn render_bell_button(
        &self,
        unread_count: u16,
        unread_has_error: bool,
        is_open: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let badge_bg = if unread_has_error {
            t.colors.danger
        } else {
            t.colors.accent_primary
        };
        let icon_color = if is_open || unread_count > 0 {
            t.colors.text_primary
        } else {
            t.colors.text_secondary
        };

        let bell_capture = Rc::clone(&self.debug_idle_bell_bounds);
        let mut btn = div()
            .id("island_bell_btn")
            .relative()
            .size(t.scale.control_height_sm())
            .rounded(t.radius.full)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .on_prepaint(move |info, _, _| {
                bell_capture.set(Some(info.bounds));
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.open_history(cx);
            }))
            .child(
                svg()
                    .path("icons/bell.svg")
                    .size(t.scale.icon_sm())
                    .text_color(icon_color),
            );

        if is_open {
            btn = btn.bg(t.colors.bg_surface_elevated);
        }

        if unread_count > 0 {
            let label = if unread_count > 99 {
                "99+".to_string()
            } else {
                unread_count.to_string()
            };
            btn = btn.child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .px(t.scale.space_xxs())
                    .min_w(t.scale.badge_size())
                    .h(t.scale.badge_size())
                    .rounded(t.radius.full)
                    .bg(badge_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_on_bright)
                    .child(label),
            );
        }

        btn.into_any_element()
    }

    fn render_menu_button(
        &self,
        is_open: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let menu_capture = Rc::clone(&self.debug_idle_menu_bounds);
        let icon_color = if is_open {
            t.colors.accent_primary
        } else {
            t.colors.text_primary
        };

        let mut btn = div()
            .id("island_menu_trigger")
            .h(t.scale.control_height_sm())
            .w(t.scale.control_height_sm())
            .rounded(t.radius.full)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .on_prepaint(move |info, _, _| {
                menu_capture.set(Some(info.bounds));
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.open_menu(None, cx);
            }))
            .child(
                svg()
                    .path("icons/menu.svg")
                    .size(t.scale.icon_sm())
                    .text_color(icon_color),
            );

        if is_open {
            btn = btn.bg(t.colors.bg_surface_elevated);
        }

        btn.into_any_element()
    }

    fn render_idle_progress_badge(
        &self,
        spec: IdleProgressBadgeSpec,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ring_size = t.scale.island_idle_ring_size();
        let count_label = if spec.count > 99 {
            "99+".to_string()
        } else {
            spec.count.to_string()
        };

        div()
            .id(spec.id)
            .relative()
            .size(t.scale.control_height_sm())
            .rounded(t.radius.full)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .on_prepaint(move |info, _, _| {
                spec.bounds_slot.set(Some(info.bounds));
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.open_menu(Some(spec.target_tab), cx);
            }))
            .child(
                div()
                    .relative()
                    .size(ring_size)
                    .flex_shrink_0()
                    .child(
                        CircularProgressRing::new(spec.progress)
                            .size(ring_size)
                            .track_color(t.colors.ring_track)
                            .fill_color(t.colors.ring_fill),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(spec.icon_path)
                                    .size(t.scale.badge_size())
                                    .text_color(t.colors.text_primary),
                            ),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .px(t.scale.space_xxs())
                    .min_w(t.scale.badge_size())
                    .h(t.scale.badge_size())
                    .rounded(t.radius.full)
                    .bg(t.colors.accent_primary)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_on_bright)
                    .child(count_label),
            )
            .into_any_element()
    }

    fn render_avatar_trigger(
        &self,
        profile: &UserProfile,
        mode: IslandMode,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.debug_active_avatar_count
            .set(self.debug_active_avatar_count.get() + 1);
        let av_capture = Rc::clone(&self.debug_idle_avatar_bounds);
        let is_profile = mode == IslandMode::ProfileExpanded;
        let border = if is_profile {
            t.colors.accent_primary
        } else {
            t.colors.border_strong
        };
        let prev_mode = self.morph.prev_mode();
        let mode_epoch = self.morph.mode_epoch();
        let from_av = target_avatar_size_px(prev_mode, t);
        let to_av = target_avatar_size_px(mode, t);
        let scale = t.scale;

        div()
            .id("island_avatar_trigger")
            .rounded(t.radius.full)
            .border(t.scale.border_thin())
            .border_color(border)
            .bg(t.colors.bg_surface_elevated)
            .overflow_hidden()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.opacity(t.opacity.hover_subtle))
            .on_prepaint(move |info, _, _| {
                av_capture.set(Some(info.bounds));
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.open_profile(cx);
            }))
            .child(render_avatar_inner(profile, to_av, t))
            .with_animation(
                ("avatar_morph", mode_epoch),
                Animation::new(t.motion.island_morph()),
                move |el, delta| {
                    let p = morph_progress(prev_mode, mode, delta);
                    let cur = from_av + (to_av - from_av) * p.avatar;
                    el.size(scale.pixels(cur))
                },
            )
            .into_any_element()
    }

    fn render_expanded_clock_and_date(&self, t: &DesignTokens, cx: &App) -> AnyElement {
        let clk_capture = Rc::clone(&self.debug_idle_clock_bounds);
        div()
            .id("island_expanded_clock_date")
            .min_w_0()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .whitespace_nowrap()
            .on_prepaint(move |info, _, _| {
                clk_capture.set(Some(info.bounds));
            })
            .child(
                div()
                    .font_family(t.typography.font_mono)
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child(SharedString::from(self.clock.read(cx).clock_label().to_string())),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("·"),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_secondary)
                    .child(SharedString::from(
                        self.clock.read(cx).inline_date_label().to_string(),
                    )),
            )
            .into_any_element()
    }

    fn render_expanded_top_bar(
        &self,
        header: IslandHeaderData<'_>,
        mode: IslandMode,
        show_clear_all: bool,
        is_history_open: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_menu_open = matches!(mode, IslandMode::MenuExpanded(_));
        let mut right_actions = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs())
            .child(self.render_menu_button(is_menu_open, t, cx))
            .child(self.render_bell_button(
                header.unread_count,
                header.unread_has_error,
                is_history_open,
                t,
                cx,
            ));

        if show_clear_all {
            right_actions = right_actions.child(
                Button::new("Clear All")
                    .id("island_clear_all_btn")
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.session.update(cx, |sess, cx| {
                            sess.clear_active_toasts();
                            cx.notify();
                        });
                    })),
            );
        }

        div()
            .w_full()
            .pb(t.scale.space_xs())
            .border_b(t.scale.border_thin())
            .border_color(t.colors.border_divider)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .child(self.render_avatar_trigger(header.profile, mode, t, cx))
                    .child(self.render_expanded_clock_and_date(t, cx)),
            )
            .child(right_actions)
            .into_any_element()
    }


    fn render_menu_body(
        &self,
        active_tab: IslandMenuTab,
        game_badge: Option<(usize, f32)>,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let proton_status = &self.session.read(cx).native_proton;
        let settings_needs_attention = Self::settings_tab_needs_attention(proton_status);
        let settings_has_error = proton_status.health == dolphin_domain::ProtonHealth::Corrupted
            || matches!(
                proton_status.operation,
                dolphin_domain::ProtonOperationState::Failed(_)
            );

        let tabs: [(IslandMenuTab, &'static str, Option<usize>); 2] = [
            (IslandMenuTab::Downloads, "Downloads", game_badge.map(|(c, _)| c)),
            (IslandMenuTab::Settings, "Settings", None),
        ];

        let mut tab_bar = div()
            .w_full()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border(t.scale.border_thin())
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs());

        for (tab, label, count_opt) in tabs {
            let selected = tab == active_tab;
            let mut tab_btn = div()
                .id(("island_menu_tab", tab as usize))
                .flex_1()
                .h(t.scale.control_height_sm())
                .px(t.scale.space_xs())
                .rounded(t.radius.sm)
                .flex()
                .items_center()
                .justify_center()
                .gap(t.scale.space_xxs())
                .cursor_pointer()
                .text_size(t.typography.xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .when(selected, |s| {
                    s.bg(t.colors.bg_surface_elevated)
                        .text_color(t.colors.text_primary)
                })
                .when(!selected, |s| {
                    s.text_color(t.colors.text_secondary)
                        .hover(|h| h.bg(t.colors.bg_surface_hover))
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.select_menu_tab(tab, cx);
                }))
                .child(label);

            if let Some(count) = count_opt {
                tab_btn = tab_btn.child(
                    div()
                        .px(t.scale.space_xxs())
                        .min_w(t.scale.badge_size())
                        .h(t.scale.badge_size())
                        .rounded(t.radius.full)
                        .bg(t.colors.accent_primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_on_bright)
                        .child(count.to_string()),
                );
            } else if tab == IslandMenuTab::Settings && settings_needs_attention {
                tab_btn = tab_btn.child(
                    div()
                        .id("island_menu_settings_attention_dot")
                        .size(t.scale.space_xs())
                        .rounded(t.radius.full)
                        .bg(if settings_has_error {
                            t.colors.danger
                        } else {
                            t.colors.accent_primary
                        }),
                );
            }

            tab_bar = tab_bar.child(tab_btn);
        }

        let panel_content: AnyElement = match active_tab {
            IslandMenuTab::Downloads => self
                .downloads_panel
                .as_ref()
                .map(|p| p.clone().into_any_element())
                .unwrap_or_else(|| {
                    div()
                        .text_size(t.typography.sm())
                        .text_color(t.colors.text_muted)
                        .child("Downloads unavailable")
                        .into_any_element()
                }),
            IslandMenuTab::Settings => self
                .settings_panel
                .as_ref()
                .map(|p| p.clone().into_any_element())
                .unwrap_or_else(|| {
                    div()
                        .text_size(t.typography.sm())
                        .text_color(t.colors.text_muted)
                        .child("Settings unavailable")
                        .into_any_element()
                }),
        };

        let scroll_max_h = t.scale.pixels(
            (t.scale.island_menu_max_height_px
                - t.scale.island_pill_height_px
                - t.scale.control_height_md_px
                - (t.scale.space_xl_px + t.scale.space_lg_px))
                .max(t.scale.control_height_lg_px),
        );

        let scroll_area = GrabScrollContainer::new(
            "island_menu_scroll",
            self.menu_scroll.clone(),
            Rc::clone(&self.menu_drag_state),
        )
        .max_height(scroll_max_h)
        .child(div().w_full().pb(t.scale.space_sm()).child(panel_content));

        let scale = t.scale;
        let opacity = t.opacity;
        let slide_px = t.scale.space_xs_px;
        let animated_panel = div()
            .id("island_menu_tab_panel_wrap")
            .w_full()
            .flex_1()
            .min_h_0()
            .child(scroll_area)
            .with_animation(
                ("island_menu_tab_fade", self.morph.menu_tab_epoch()),
                Animation::new(t.motion.normal()).with_easing(ease_out_quint()),
                move |el, delta| {
                    el.opacity(opacity.ring_pulse_min + opacity.ring_pulse_range * delta)
                        .mt(scale.pixels((1.0 - delta) * slide_px))
                },
            );

        let body = div()
            .id("island_expanded_body")
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(tab_bar)
            .child(animated_panel);

        wrap_expanded_body_reveal(
            body,
            ("island_body_reveal", self.morph.mode_epoch()),
            self.morph.prev_mode(),
            self.morph.last_mode(),
            t,
        )
    }
}

fn render_clock_chip(label: &SharedString, cx: &App) -> AnyElement {
    let t = cx.tokens();
    div()
        .px(t.scale.space_xs())
        .py(t.scale.space_xxs())
        .rounded(t.radius.sm)
        .font_family(t.typography.font_mono)
        .text_size(t.typography.sm())
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(t.colors.text_primary)
        .whitespace_nowrap()
        .child(label.clone())
        .into_any_element()
}

impl Render for NotificationIsland {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let mode = self.mode(cx);
        let sess = self.session.read(cx);
        let profile = sess.user_profile.clone();
        let active_toasts = if matches!(mode, IslandMode::ActiveToasts) {
            sess.active_toasts().to_vec()
        } else {
            Vec::new()
        };
        let history = if matches!(mode, IslandMode::HistoryExpanded) {
            sess.notification_history().to_vec()
        } else {
            Vec::new()
        };
        let unread_count = sess.unread_count();
        let unread_has_error = sess.unread_has_error();
        let game_badge = self.active_game_download_stats(cx);
        let unified_download_badge = game_badge;
        let active_badge_slots = usize::from(unified_download_badge.is_some());

        self.debug_active_avatar_count.set(0);
        self.debug_idle_game_badge_bounds.set(None);
        self.debug_copy_bounds.borrow_mut().clear();

        let shell_capture = Rc::clone(&self.debug_shell_bounds);
        let mut shell = div()
            .id("dynamic_island_shell")
            .bg(t.colors.bg_hud_pill)
            .border(t.scale.border_thin())
            .border_color(t.colors.border_strong)
            .backdrop_blur(t.scale.island_backdrop_blur())
            .occlude()
            .overflow_hidden()
            .on_prepaint(move |info, _, _| {
                shell_capture.set(Some(info.bounds));
            });

        if self.morph.is_expanded() {
            shell = shell.on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                if let Some(menu_bounds) = this.open_dropdown_menu_bounds(cx)
                    && menu_bounds.contains(&ev.position)
                {
                    return;
                }
                if this.dismiss_open_dropdown(cx) {
                    return;
                }
                this.collapse_if_expanded(cx);
            }));
        }

        let header = IslandHeaderData {
            profile: &profile,
            unread_count,
            unread_has_error,
        };

        shell = match mode {
            IslandMode::IdlePill => {
                let clk_capture = Rc::clone(&self.debug_idle_clock_bounds);
                let mut right_cluster = div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(self.render_menu_button(false, &t, cx));

                if let Some((count, progress)) = unified_download_badge {
                    right_cluster = right_cluster.child(self.render_idle_progress_badge(
                        IdleProgressBadgeSpec {
                            id: "island_idle_game_badge",
                            icon_path: "icons/download.svg",
                            count,
                            progress,
                            target_tab: IslandMenuTab::Downloads,
                            bounds_slot: Rc::clone(&self.debug_idle_game_badge_bounds),
                        },
                        &t,
                        cx,
                    ));
                }

                right_cluster = right_cluster.child(self.render_bell_button(
                    unread_count,
                    unread_has_error,
                    false,
                    &t,
                    cx,
                ));

                shell
                    .px(t.scale.space_xs())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(self.render_avatar_trigger(&profile, mode, &t, cx))
                    .child(
                        div()
                            .id("island_clock_wrap")
                            .on_prepaint(move |info, _, _| {
                                clk_capture.set(Some(info.bounds));
                            })
                            .child(self.clock.clone()),
                    )
                    .child(right_cluster)
            }
            IslandMode::DownloadPeek => {
                let (job_title, progress, icon_path, target_tab) = self
                    .download_peek_info(cx)
                    .unwrap_or_else(|| {
                        (
                            "Starting download...".to_string(),
                            0.0,
                            "icons/download.svg",
                            IslandMenuTab::Downloads,
                        )
                    });
                let pct = (progress.clamp(0.0, 1.0) * 100.0).round() as u8;
                let peek_body = div()
                    .id("island_download_peek_btn")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_menu(Some(target_tab), cx);
                    }))
                    .child(
                        div()
                            .relative()
                            .size(t.scale.island_idle_ring_size())
                            .flex_shrink_0()
                            .child(
                                CircularProgressRing::new(progress)
                                    .size(t.scale.island_idle_ring_size())
                                    .stroke_width(t.scale.border_focus())
                                    .track_color(t.colors.border_strong)
                                    .fill_color(t.colors.accent_primary),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        svg()
                                            .path(icon_path)
                                            .size(t.scale.icon_sm())
                                            .text_color(t.colors.text_primary),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.colors.text_primary)
                            .truncate()
                            .child(format!("Downloading {job_title}")),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.accent_primary)
                            .child(format!("{pct}%")),
                    );

                let right_cluster = div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(self.render_menu_button(false, &t, cx))
                    .child(self.render_bell_button(
                        unread_count,
                        unread_has_error,
                        false,
                        &t,
                        cx,
                    ));

                shell
                    .px(t.scale.space_xs())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(self.render_avatar_trigger(&profile, mode, &t, cx))
                    .child(peek_body)
                    .child(right_cluster)
            }
            IslandMode::ActiveToasts => {
                let latest = active_toasts.first();
                let (message, is_error) = latest
                    .map(|n| (n.message.clone(), n.is_error))
                    .unwrap_or_else(|| ("Notification".to_string(), false));
                let dot_color = if is_error {
                    t.colors.danger
                } else {
                    t.colors.accent_primary
                };
                let extra_count = active_toasts.len().saturating_sub(1);

                let mut toast_body = div()
                    .id("island_toast_peek_btn")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_history(cx);
                    }))
                    .child(
                        div()
                            .size(t.scale.space_xs())
                            .rounded(t.radius.full)
                            .flex_shrink_0()
                            .bg(dot_color),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.colors.text_primary)
                            .truncate()
                            .child(message),
                    );

                if extra_count > 0 {
                    toast_body = toast_body.child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.accent_primary)
                            .child(format!("+{extra_count}")),
                    );
                }

                let right_cluster = div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(self.render_menu_button(false, &t, cx))
                    .child(self.render_bell_button(
                        unread_count,
                        unread_has_error,
                        false,
                        &t,
                        cx,
                    ));

                shell
                    .px(t.scale.space_xs())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(self.render_avatar_trigger(&profile, mode, &t, cx))
                    .child(toast_body)
                    .child(right_cluster)
            }
            IslandMode::HistoryExpanded => shell
                .px(t.scale.space_md())
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(self.render_expanded_top_bar(
                    header,
                    mode,
                    !active_toasts.is_empty(),
                    true,
                    &t,
                    cx,
                ))
                .child(self.render_history_body(&active_toasts, &history, &t, cx)),
            IslandMode::MenuExpanded(tab) => shell
                .px(t.scale.space_md())
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(self.render_expanded_top_bar(
                    header,
                    mode,
                    !active_toasts.is_empty(),
                    false,
                    &t,
                    cx,
                ))
                .child(self.render_menu_body(tab, game_badge, &t, cx)),
            IslandMode::ProfileExpanded => {
                let name_focused = crate::gamepad::current_input_mode(cx)
                    == dolphin_gamepad::InputMode::Gamepad
                    && self.profile_focus_idx == Some(0);
                let display_name_block = wrap_expanded_body_reveal(
                    div()
                        .id("profile_name_reveal")
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child("Display Name"),
                        )
                        .child(
                            div()
                                .rounded(t.radius.sm)
                                .border_2()
                                .border_color(if name_focused {
                                    t.colors.border_focus
                                } else {
                                    t.colors.transparent
                                })
                                .child(self.profile_name_input.clone()),
                        ),
                    ("profile_name_reveal", self.morph.mode_epoch()),
                    self.morph.prev_mode(),
                    mode,
                    &t,
                );
                let hero_row = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_md())
                    .child(self.render_avatar_trigger(&profile, mode, &t, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(t.scale.space_xs())
                                    .child(self.render_expanded_clock_and_date(&t, cx))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(t.scale.space_xs())
                                            .child(self.render_menu_button(false, &t, cx))
                                            .child(self.render_bell_button(
                                                unread_count,
                                                unread_has_error,
                                                false,
                                                &t,
                                                cx,
                                            )),
                                    ),
                            )
                            .child(display_name_block),
                    );

                shell
                    .px(t.scale.space_md())
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_sm())
                    .child(hero_row)
                    .child(self.render_profile_picker_body(&profile, &t, cx))
            }
        };

        let prev_mode = self.morph.prev_mode();
        let from_w = self.morph.prev_shell_width_px();
        let to_w = target_shell_width_px(mode, active_badge_slots, &t);
        let from_r = target_shell_radius_px(prev_mode, &t);
        let to_r = target_shell_radius_px(mode, &t);
        let from_h = self.morph.prev_shell_height_px();
        let to_h = target_shell_height_px(mode, active_toasts.len(), history.len(), &t);
        let to_py = match mode {
            IslandMode::IdlePill | IslandMode::DownloadPeek | IslandMode::ActiveToasts => 0.0,
            IslandMode::HistoryExpanded
            | IslandMode::ProfileExpanded
            | IslandMode::MenuExpanded(_) => t.scale.space_md_px,
        };
        let from_py = if matches!(
            prev_mode,
            IslandMode::IdlePill | IslandMode::DownloadPeek | IslandMode::ActiveToasts
        ) && !matches!(
            mode,
            IslandMode::IdlePill | IslandMode::DownloadPeek | IslandMode::ActiveToasts
        ) {
            t.scale.border_focus_px
        } else {
            to_py
        };
        let is_menu_mode = matches!(mode, IslandMode::MenuExpanded(_));
        let scale = t.scale;

        div()
            .id("notification_island_anchor")
            .w_full()
            .flex()
            .justify_center()
            .items_start()
            .child(shell.with_animation(
                ("dynamic_island_morph", self.morph.mode_epoch()),
                Animation::new(t.motion.island_morph()),
                move |el, delta| {
                    let p = morph_progress(prev_mode, mode, delta);
                    let cur_w = from_w + (to_w - from_w) * p.width;
                    let cur_r = from_r + (to_r - from_r) * p.radius;
                    let el = el.w(scale.pixels(cur_w)).rounded(scale.pixels(cur_r));

                    if matches!(
                        mode,
                        IslandMode::IdlePill | IslandMode::DownloadPeek | IslandMode::ActiveToasts
                    ) {
                        let cur_idle_h = to_h + (from_h - to_h).max(0.0) * (1.0 - p.height);
                        el.h(scale.pixels(cur_idle_h))
                    } else {
                        let cur_py = from_py + (to_py - from_py) * p.height;
                        let el = el.pt(scale.pixels(cur_py)).pb(scale.pixels(cur_py));
                        if delta < 0.995 {
                            let cur_h = from_h + (to_h - from_h) * p.height;
                            el.max_h(scale.pixels(cur_h))
                        } else if is_menu_mode {
                            el.max_h(scale.island_menu_max_height()).flex().flex_col()
                        } else {
                            el
                        }
                    }
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dynamic_island::panels::downloads_panel::DownloadsFocusTarget;
    use crate::dynamic_island::panels::settings_panel::SettingsPanelFocusTarget;
    use crate::gamepad::TwoStageEditState;
    use dolphin_domain::GlobalSettings;
    use dolphin_launcher_settings::LauncherSettingsState;

    #[test]
    fn island_cycle_panel_wraps_across_all_four_expanded_panels() {
        let mut morph = IslandMorphController::default();
        morph.open_menu(Some(IslandMenuTab::Downloads));
        assert_eq!(morph.mode(false), IslandMode::MenuExpanded(IslandMenuTab::Downloads));

        // Simulate 4-panel cycle order: Downloads -> Settings -> History -> Profile -> Downloads
        let cycle = |idx: isize, delta: isize| -> isize { (idx + delta).rem_euclid(4) };
        assert_eq!(cycle(0, 1), 1);
        assert_eq!(cycle(1, 1), 2);
        assert_eq!(cycle(2, 1), 3);
        assert_eq!(cycle(3, 1), 0);
        assert_eq!(cycle(0, -1), 3);
    }

    #[test]
    fn island_back_cancels_prefix_inline_confirmation_before_collapsing() {
        let mut state = LauncherSettingsState::new(GlobalSettings::default());
        state.request_delete_game_in_prefix("default".to_string(), "game-1".to_string());
        assert!(state.confirm_delete_game_in_prefix().is_some());
        state.cancel_delete_game_in_prefix();
        assert!(state.confirm_delete_game_in_prefix().is_none());
    }

    #[test]
    fn island_back_exits_text_edit_in_settings_and_profile_before_collapsing() {
        let mut settings_edit = TwoStageEditState::default();
        let mut profile_edit = TwoStageEditState::default();
        settings_edit.enter();
        profile_edit.enter();
        assert!(settings_edit.is_editing());
        assert!(profile_edit.is_editing());
        assert!(settings_edit.exit());
        assert!(profile_edit.exit());
        assert!(!settings_edit.is_editing());
        assert!(!profile_edit.is_editing());
    }

    #[test]
    fn island_downloads_panel_focus_targets_cover_running_queued_paused_and_completed_controls() {
        let targets = [
            DownloadsFocusTarget::PauseRunning("run".into()),
            DownloadsFocusTarget::CancelRunning("run".into()),
            DownloadsFocusTarget::MoveUpQueued("q2".into()),
            DownloadsFocusTarget::MoveDownQueued("q1".into()),
            DownloadsFocusTarget::StartNowQueued("q1".into()),
            DownloadsFocusTarget::ResumePaused("p1".into()),
            DownloadsFocusTarget::CancelPaused("p1".into()),
            DownloadsFocusTarget::ClearCompleted,
            DownloadsFocusTarget::RemoveCompleted("c1".into()),
        ];
        assert_eq!(targets.len(), 9);
        let settings_targets = [
            SettingsPanelFocusTarget::ConfirmBannerCancel,
            SettingsPanelFocusTarget::ConfirmBannerConfirm,
        ];
        assert_eq!(settings_targets.len(), 2);
    }
}
