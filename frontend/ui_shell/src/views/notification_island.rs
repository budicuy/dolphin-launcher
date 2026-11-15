//! Top-center Dynamic Island HUD providing circular user profile customization,
//! live local 12-hour AM/PM clock (expanding with seconds and short inline date),
//! persistent stacked toast notifications, expandable session notification history,
//! copyable audit logs, and disk log directory access.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Datelike, Local, Timelike};
use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Bounds, ClipboardItem, Context, Entity,
    FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement, PathPromptOptions, Pixels, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Task, Window, div, ease_out_quint, img,
    prelude::FluentBuilder, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_ui_kit::{
    Button, ButtonSize, ButtonTone, CircularProgressRing, DesignTokens, GrabDragState,
    GrabScrollContainer, TextInput, ThemeExt, TooltipPlacement, TooltipWrapper,
};

use crate::state::library::LibraryEntity;
use crate::state::logger::format_copyable_log;
use crate::state::profile::{PRESET_AVATAR_PATHS, ProfileAvatar, UserProfile, UserProfileStore};
use crate::state::queue::QueueUiEntity;
use crate::state::runners::RunnersEntity;
use crate::state::session::{SessionEntity, ToastNotification};
use crate::views::inner_corner_radius;
use crate::views::island_panels::{
    IslandDownloadsPanel, IslandMenuTab, IslandRunnersPanel, IslandSettingsPanel,
};

/// Optional hub dependencies wired into [`NotificationIsland`] for Downloads, Runners, and Settings.
#[derive(Clone)]
pub struct IslandHubDeps {
    pub backend: Arc<dyn LauncherBackend>,
    pub library: Entity<LibraryEntity>,
    pub queue: Entity<QueueUiEntity>,
    pub runners: Entity<RunnersEntity>,
}

/// Active visual state of [`NotificationIsland`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IslandMode {
    #[default]
    IdlePill,
    DownloadPeek,
    ActiveToasts,
    HistoryExpanded,
    ProfileExpanded,
    MenuExpanded(IslandMenuTab),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExpandedPanel {
    History,
    Profile,
    Menu(IslandMenuTab),
}

/// Snapshot describing visible sharp vs blurred older stack items (also used by tests).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IslandStackSnapshot {
    pub sharp_ids: Vec<u64>,
    pub blurred_ids: Vec<u64>,
    pub older_hidden_count: usize,
}

/// Captured bounding boxes `(avatar, clock, bell)` for [`IslandMode::IdlePill`].
pub type IdleSlotBounds = (
    Option<Bounds<Pixels>>,
    Option<Bounds<Pixels>>,
    Option<Bounds<Pixels>>,
);

#[derive(Clone, Copy)]
struct IslandHeaderData<'a> {
    profile: &'a UserProfile,
    unread_count: usize,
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

/// Maximum number of sharp foreground toast cards visible at once.
const MAX_SHARP_TOASTS: usize = 3;

/// Maximum number of blurred deck cards rendered beneath slot #3.
const MAX_BLURRED_DECK_LAYERS: usize = 2;

/// Duration before an active popup toast automatically hides back to the idle pill.
const TOAST_AUTO_HIDE_DURATION: Duration = Duration::from_secs(2);

/// Duration before a newly started game download peek automatically returns to the idle pill.
const DOWNLOAD_PEEK_DURATION: Duration = Duration::from_secs(2);

/// Default desktop implementation for opening `dir` via `xdg-open` without backend mock events.
pub fn default_open_log_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("Failed to prepare log directory '{}': {err}", dir.display()))?;
    Command::new("xdg-open")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Failed to open log directory '{}': {err}", dir.display()))
}

/// Default clipboard writer delegating directly to GPUI's platform clipboard.
pub fn default_write_clipboard(text: &str, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
}

/// Default OS file-picker prompt for custom profile photos via `cx.prompt_for_paths`.
pub fn default_prompt_avatar_path(cx: &mut App) -> async_channel::Receiver<Option<PathBuf>> {
    let (tx, rx) = async_channel::bounded(1);
    let os_rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Select profile avatar image".into()),
    });
    cx.background_executor()
        .spawn(async move {
            let chosen = match os_rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = tx.send(chosen).await;
        })
        .detach();
    rx
}

/// Formats a local datetime in 12-hour `AM/PM` format.
///
/// Uses compact `%-I:%M %p` (e.g. `9:05 AM`) when `include_seconds` is `false`,
/// and `%-I:%M:%S %p` (e.g. `9:05:03 AM`) when `include_seconds` is `true`.
pub fn format_local_clock_12h(now: DateTime<Local>, include_seconds: bool) -> String {
    let fmt = if include_seconds {
        "%-I:%M:%S %p"
    } else {
        "%-I:%M %p"
    };
    now.format(fmt).to_string()
}

/// Formats a concise local date without weekday (e.g. `16 Nov 2026`).
pub fn format_local_date_short(now: DateTime<Local>) -> String {
    now.format("%-d %b %Y").to_string()
}

fn target_shell_width_px(mode: IslandMode, active_badge_slots: usize, t: &DesignTokens) -> f32 {
    match mode {
        IslandMode::IdlePill => {
            t.scale.island_idle_width_px
                + (active_badge_slots as f32 * t.scale.island_idle_badge_slot_px)
        }
        IslandMode::DownloadPeek => t.scale.island_expanded_width_px,
        IslandMode::ActiveToasts => t.scale.island_toast_width_px,
        IslandMode::HistoryExpanded | IslandMode::ProfileExpanded => {
            t.scale.island_expanded_width_px
        }
        IslandMode::MenuExpanded(_) => t.scale.island_menu_width_px,
    }
}

fn target_shell_radius_px(mode: IslandMode, t: &DesignTokens) -> f32 {
    match mode {
        IslandMode::IdlePill | IslandMode::DownloadPeek => f32::from(t.radius.xl),
        IslandMode::ActiveToasts
        | IslandMode::HistoryExpanded
        | IslandMode::ProfileExpanded
        | IslandMode::MenuExpanded(_) => f32::from(t.radius.lg),
    }
}

fn target_shell_height_px(
    mode: IslandMode,
    active_count: usize,
    history_count: usize,
    t: &DesignTokens,
) -> f32 {
    match mode {
        IslandMode::IdlePill | IslandMode::DownloadPeek => t.scale.island_pill_height_px,
        IslandMode::ProfileExpanded => {
            t.scale.avatar_lg_px * 3.0 + t.scale.island_pill_height_px + t.scale.space_md_px
        }
        IslandMode::MenuExpanded(_) => t.scale.island_menu_max_height_px,
        IslandMode::ActiveToasts => {
            let sharp_cards = active_count.clamp(1, MAX_SHARP_TOASTS) as f32;
            let deck_extra = if active_count > MAX_SHARP_TOASTS {
                t.scale.toast_card_max_height_px + t.scale.space_xl_px
            } else {
                0.0
            };
            t.scale.island_pill_height_px
                + t.scale.space_xl_px
                + sharp_cards * (t.scale.toast_card_max_height_px - t.scale.space_xs_px)
                + deck_extra
        }
        IslandMode::HistoryExpanded => {
            let base = t.scale.island_pill_height_px
                + t.scale.control_height_sm_px
                + t.scale.space_xl_px * 2.0;
            if history_count == 0 {
                base + t.scale.control_height_lg_px * 1.5
            } else {
                let items_h = (history_count as f32
                    * (t.scale.toast_card_max_height_px - t.scale.space_xs_px))
                    .min(t.scale.island_history_max_height_px);
                base + items_h
            }
        }
    }
}

fn phase_progress_ease_out(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return 1.0;
    }
    let u = ((t - start) / (end - start)).clamp(0.0, 1.0);
    let inv = 1.0 - u;
    1.0 - inv * inv * inv
}

fn phase_progress_ease_in_out(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return 1.0;
    }
    let u = ((t - start) / (end - start)).clamp(0.0, 1.0);
    if u < 0.5 {
        4.0 * u * u * u
    } else {
        1.0 - (-2.0 * u + 2.0).powi(3) / 2.0
    }
}

struct IslandMorphProgress {
    width: f32,
    height: f32,
    radius: f32,
    avatar: f32,
    body_fade: f32,
}

fn morph_progress(prev_mode: IslandMode, mode: IslandMode, delta: f32) -> IslandMorphProgress {
    if prev_mode == IslandMode::IdlePill && mode != IslandMode::IdlePill {
        // Widen horizontally left & right first, then expand downward and reveal content cleanly.
        IslandMorphProgress {
            width: phase_progress_ease_in_out(delta, 0.00, 0.50),
            height: phase_progress_ease_out(delta, 0.44, 1.00),
            radius: phase_progress_ease_in_out(delta, 0.12, 0.72),
            avatar: phase_progress_ease_out(delta, 0.44, 0.96),
            body_fade: phase_progress_ease_out(delta, 0.48, 0.96),
        }
    } else if prev_mode != IslandMode::IdlePill && mode == IslandMode::IdlePill {
        // Pull vertical/avatar upward smoothly first, then draw horizontal edges back to center pill.
        IslandMorphProgress {
            width: phase_progress_ease_in_out(delta, 0.40, 1.00),
            height: phase_progress_ease_in_out(delta, 0.00, 0.56),
            radius: phase_progress_ease_in_out(delta, 0.35, 0.95),
            avatar: phase_progress_ease_in_out(delta, 0.00, 0.48),
            body_fade: 1.0,
        }
    } else {
        // Glide calmly between expanded panels without collapsing through idle pill height.
        IslandMorphProgress {
            width: phase_progress_ease_in_out(delta, 0.00, 0.72),
            height: phase_progress_ease_in_out(delta, 0.04, 0.92),
            radius: 1.0,
            avatar: phase_progress_ease_in_out(delta, 0.05, 0.85),
            body_fade: phase_progress_ease_out(delta, 0.00, 0.75),
        }
    }
}

fn wrap_expanded_body_reveal(
    element: gpui::Stateful<gpui::Div>,
    anim_id: (&'static str, u64),
    prev_mode: IslandMode,
    mode: IslandMode,
    t: &DesignTokens,
) -> AnyElement {
    element
        .with_animation(
            anim_id,
            Animation::new(t.motion.island_morph()),
            move |el, delta| {
                let p = morph_progress(prev_mode, mode, delta);
                el.opacity(p.body_fade)
            },
        )
        .into_any_element()
}

fn target_avatar_size_px(mode: IslandMode, t: &DesignTokens) -> f32 {
    match mode {
        IslandMode::ProfileExpanded => t.scale.avatar_lg_px,
        IslandMode::IdlePill
        | IslandMode::DownloadPeek
        | IslandMode::ActiveToasts
        | IslandMode::HistoryExpanded
        | IslandMode::MenuExpanded(_) => t.scale.avatar_sm_px,
    }
}

fn render_avatar_inner(profile: &UserProfile, avatar_size_px: f32, t: &DesignTokens) -> AnyElement {
    let inner_radius = inner_corner_radius(t.radius.full, t.scale.border_thin());
    let icon_size = t.scale.pixels(avatar_size_px * 0.48);
    let initial_size = t
        .scale
        .pixels((avatar_size_px * 0.42).max(t.typography.xs_px));

    match &profile.avatar {
        ProfileAvatar::CustomFile(path) if path.is_file() => img(path.clone())
            .size_full()
            .rounded(inner_radius)
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        ProfileAvatar::EmbeddedPreset(asset_path) if !asset_path.trim().is_empty() => {
            if asset_path.ends_with(".svg") {
                svg()
                    .path(asset_path.clone())
                    .size(icon_size)
                    .text_color(t.colors.accent_primary)
                    .into_any_element()
            } else {
                img(asset_path.clone())
                    .size_full()
                    .rounded(inner_radius)
                    .object_fit(ObjectFit::Cover)
                    .into_any_element()
            }
        }
        ProfileAvatar::CustomFile(_)
        | ProfileAvatar::DefaultInitial
        | ProfileAvatar::EmbeddedPreset(_) => div()
            .size_full()
            .rounded(inner_radius)
            .bg(t.colors.accent_soft)
            .flex()
            .items_center()
            .justify_center()
            .text_size(initial_size)
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(t.colors.text_primary)
            .child(profile.initial_char())
            .into_any_element(),
    }
}

/// Shared circular avatar renderer reused across Dynamic Island avatar surfaces and presets.
pub fn render_avatar_circle(
    profile: &UserProfile,
    size: Pixels,
    border_color: Hsla,
    t: &DesignTokens,
) -> AnyElement {
    div()
        .size(size)
        .flex_shrink_0()
        .rounded(t.radius.full)
        .border(t.scale.border_thin())
        .border_color(border_color)
        .bg(t.colors.bg_surface_elevated)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(render_avatar_inner(profile, f32::from(size), t))
        .into_any_element()
}

/// Unified top-center Dynamic Island HUD component.
pub struct NotificationIsland {
    session: Entity<SessionEntity>,
    profile_store: UserProfileStore,
    log_dir_opener: LogDirOpener,
    clipboard_writer: ClipboardWriter,
    avatar_prompt: AvatarPathPrompt,

    expanded_panel: Option<ExpandedPanel>,
    profile_name_input: Entity<TextInput>,
    copied_toast_id: Option<u64>,
    copied_reset_task: Option<Task<()>>,
    avatar_import_task: Option<Task<()>>,

    last_clock_hms: (u32, u32, u32),
    last_clock_date_key: (i32, u32, u32),
    clock_label: SharedString,
    inline_date_label: SharedString,
    clock_tooltip: Entity<TooltipWrapper>,
    _clock_task: Task<()>,
    _session_sub: gpui::Subscription,

    toast_scrolls: HashMap<u64, (ScrollHandle, Rc<RefCell<GrabDragState>>)>,
    history_scroll: ScrollHandle,
    history_drag_state: Rc<RefCell<GrabDragState>>,
    menu_scroll: ScrollHandle,
    menu_drag_state: Rc<RefCell<GrabDragState>>,

    hub_queue: Option<Entity<QueueUiEntity>>,
    hub_runners: Option<Entity<RunnersEntity>>,
    downloads_panel: Option<Entity<IslandDownloadsPanel>>,
    runners_panel: Option<Entity<IslandRunnersPanel>>,
    settings_panel: Option<Entity<IslandSettingsPanel>>,
    last_menu_tab: IslandMenuTab,
    _hub_subs: Vec<gpui::Subscription>,

    previous_slot_by_id: HashMap<u64, usize>,
    promoted_ids: HashSet<u64>,
    prev_mode: IslandMode,
    prev_shell_width_px: f32,
    prev_shell_height_px: f32,
    last_mode: IslandMode,
    mode_epoch: u64,
    menu_tab_epoch: u64,
    promotion_epoch: u64,
    toast_auto_hide_task: Option<Task<()>>,
    known_download_job_ids: HashSet<String>,
    download_peek_job_id: Option<String>,
    download_peek_task: Option<Task<()>>,

    // Debug geometry bounds captured during prepaint for layout & click verification in tests.
    debug_shell_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    debug_active_avatar_count: Rc<Cell<usize>>,
    debug_idle_avatar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    debug_idle_clock_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    debug_idle_menu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    debug_idle_game_badge_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    debug_idle_runner_badge_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    debug_idle_bell_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    debug_copy_bounds: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
}

impl NotificationIsland {
    /// Creates a new `NotificationIsland` subscribed to `session` and backed by `profile_store`.
    pub fn new(
        session: Entity<SessionEntity>,
        profile_store: UserProfileStore,
        cx: &mut Context<Self>,
    ) -> Self {
        let now = Local::now();
        let initial_clock: SharedString = format_local_clock_12h(now, false).into();
        let initial_date: SharedString = format_local_date_short(now).into();
        let clock_tooltip = cx.new(|_| {
            let label = initial_clock.clone();
            TooltipWrapper::new(
                move |_, cx| render_clock_chip(&label, cx),
                initial_date.clone(),
            )
            .placement(TooltipPlacement::Bottom)
        });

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

        let session_sub = cx.observe(&session, |this, _, cx| {
            this.sync_stack_and_mode_transitions(cx);
            cx.notify();
        });
        let tokens_sub = cx.observe_global::<DesignTokens>(|this, cx| {
            this.clock_tooltip.update(cx, |_, cx| cx.notify());
            cx.notify();
        });

        let clock_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(()) = this.update(cx, |island, cx| {
                    island.sync_clock_tick(cx);
                }) else {
                    break;
                };
            }
        });

        let mut island = Self {
            session,
            profile_store,
            log_dir_opener: Arc::new(default_open_log_dir),
            clipboard_writer: Arc::new(default_write_clipboard),
            avatar_prompt: Arc::new(default_prompt_avatar_path),
            expanded_panel: None,
            profile_name_input,
            copied_toast_id: None,
            copied_reset_task: None,
            avatar_import_task: None,
            last_clock_hms: (now.hour(), now.minute(), now.second()),
            last_clock_date_key: (now.year(), now.month(), now.day()),
            clock_label: initial_clock,
            inline_date_label: initial_date,
            clock_tooltip,
            _clock_task: clock_task,
            _session_sub: session_sub,
            toast_scrolls: HashMap::new(),
            history_scroll: ScrollHandle::new(),
            history_drag_state: Rc::new(RefCell::new(GrabDragState::default())),
            menu_scroll: ScrollHandle::new(),
            menu_drag_state: Rc::new(RefCell::new(GrabDragState::default())),
            hub_queue: None,
            hub_runners: None,
            downloads_panel: None,
            runners_panel: None,
            settings_panel: None,
            last_menu_tab: IslandMenuTab::Downloads,
            _hub_subs: vec![tokens_sub],
            previous_slot_by_id: HashMap::new(),
            promoted_ids: HashSet::new(),
            prev_mode: IslandMode::IdlePill,
            prev_shell_width_px: cx.tokens().scale.island_idle_width_px,
            prev_shell_height_px: cx.tokens().scale.island_pill_height_px,
            last_mode: IslandMode::IdlePill,
            mode_epoch: 0,
            menu_tab_epoch: 0,
            promotion_epoch: 0,
            toast_auto_hide_task: None,
            known_download_job_ids: HashSet::new(),
            download_peek_job_id: None,
            download_peek_task: None,
            debug_shell_bounds: Rc::new(Cell::new(None)),
            debug_active_avatar_count: Rc::new(Cell::new(0)),
            debug_idle_avatar_bounds: Rc::new(Cell::new(None)),
            debug_idle_clock_bounds: Rc::new(Cell::new(None)),
            debug_idle_menu_bounds: Rc::new(Cell::new(None)),
            debug_idle_game_badge_bounds: Rc::new(Cell::new(None)),
            debug_idle_runner_badge_bounds: Rc::new(Cell::new(None)),
            debug_idle_bell_bounds: Rc::new(Cell::new(None)),
            debug_copy_bounds: Rc::new(RefCell::new(HashMap::new())),
        };
        island.sync_stack_and_mode_transitions(cx);
        island
    }

    /// Attaches hub dependencies (`backend`, `library`, `queue`, `runners`) and initializes
    /// the modular Downloads, Runners, and Settings Menu panels once.
    pub fn with_hub_deps(mut self, deps: IslandHubDeps, cx: &mut Context<Self>) -> Self {
        {
            let q = deps.queue.read(cx);
            self.known_download_job_ids = q
                .snapshot
                .running
                .iter()
                .chain(q.snapshot.queued.iter())
                .map(|job| job.id.clone())
                .collect();
        }
        let queue_sub = cx.observe(&deps.queue, |this, queue, cx| {
            this.handle_queue_change(&queue, cx);
            cx.notify();
        });
        let runners_sub = cx.observe(&deps.runners, |_, _, cx| cx.notify());

        let downloads_panel = cx.new(|cx| {
            IslandDownloadsPanel::new(
                Arc::clone(&deps.backend),
                deps.queue.clone(),
                deps.library.clone(),
                self.session.clone(),
                cx,
            )
        });
        let runners_panel = cx.new(|cx| {
            IslandRunnersPanel::new(
                Arc::clone(&deps.backend),
                deps.runners.clone(),
                self.session.clone(),
                cx,
            )
        });
        let settings_panel = cx.new(|cx| {
            IslandSettingsPanel::new(Arc::clone(&deps.backend), self.session.clone(), cx)
        });

        self.hub_queue = Some(deps.queue);
        self.hub_runners = Some(deps.runners);
        self.downloads_panel = Some(downloads_panel);
        self.runners_panel = Some(runners_panel);
        self.settings_panel = Some(settings_panel);
        self._hub_subs.push(queue_sub);
        self._hub_subs.push(runners_sub);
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
        match self.expanded_panel {
            Some(ExpandedPanel::History) => IslandMode::HistoryExpanded,
            Some(ExpandedPanel::Profile) => IslandMode::ProfileExpanded,
            Some(ExpandedPanel::Menu(tab)) => IslandMode::MenuExpanded(tab),
            None => {
                if !self.session.read(cx).active_toasts.is_empty() {
                    IslandMode::ActiveToasts
                } else if self.download_peek_job_id.is_some() {
                    IslandMode::DownloadPeek
                } else {
                    IslandMode::IdlePill
                }
            }
        }
    }

    /// Returns the currently selected menu tab (remembered across collapses).
    pub fn active_menu_tab(&self) -> IslandMenuTab {
        self.last_menu_tab
    }

    /// Returns the embedded Downloads panel entity when hub dependencies are wired.
    pub fn downloads_panel(&self) -> Option<&Entity<IslandDownloadsPanel>> {
        self.downloads_panel.as_ref()
    }

    /// Returns the embedded Runners/Proton panel entity when hub dependencies are wired.
    pub fn runners_panel(&self) -> Option<&Entity<IslandRunnersPanel>> {
        self.runners_panel.as_ref()
    }

    /// Returns the embedded Settings panel entity when hub dependencies are wired.
    pub fn settings_panel(&self) -> Option<&Entity<IslandSettingsPanel>> {
        self.settings_panel.as_ref()
    }

    /// Closes any open child dropdowns/popups inside Menu panels without collapsing the island.
    pub fn dismiss_open_dropdown(&self, cx: &mut App) -> bool {
        if matches!(self.expanded_panel, Some(ExpandedPanel::Menu(IslandMenuTab::Runners)))
            && let Some(panel) = &self.runners_panel
            && panel.read(cx).has_open_dropdown(cx)
        {
            panel.update(cx, |p, cx| p.close_open_popups(cx));
            return true;
        }
        false
    }

    /// Returns screen bounds of any open dropdown menu inside the runners panel so outside-click
    /// checks can avoid collapsing the island when clicking a deferred dropdown overlay item.
    pub fn open_dropdown_menu_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        if matches!(self.expanded_panel, Some(ExpandedPanel::Menu(IslandMenuTab::Runners)))
            && let Some(panel) = &self.runners_panel
        {
            return panel.read(cx).open_dropdown_menu_bounds(cx);
        }
        None
    }

    fn close_open_child_popups(&self, cx: &mut App) {
        if let Some(panel) = &self.runners_panel {
            panel.update(cx, |p, cx| p.close_open_popups(cx));
        }
    }

    /// Returns focus handles of inputs inside inactive/collapsed panels for stale focus recovery.
    pub fn active_inactive_input_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        let mut handles = Vec::new();
        let active_tab = match self.expanded_panel {
            Some(ExpandedPanel::Menu(tab)) => Some(tab),
            _ => None,
        };
        if active_tab != Some(IslandMenuTab::Runners)
            && let Some(panel) = &self.runners_panel
        {
            handles.extend(panel.read(cx).active_focus_handles(cx));
        }
        if active_tab != Some(IslandMenuTab::Settings)
            && let Some(panel) = &self.settings_panel
        {
            handles.extend(panel.read(cx).active_focus_handles(cx));
        }
        if self.expanded_panel != Some(ExpandedPanel::Profile) {
            handles.push(self.profile_name_input.focus_handle(cx));
        }
        handles
    }

    /// Opens or toggles the full session notification history panel and clears unread badge count.
    pub fn open_history(&mut self, cx: &mut Context<Self>) {
        self.clear_download_peek();
        self.close_open_child_popups(cx);
        if self.expanded_panel == Some(ExpandedPanel::History) {
            self.expanded_panel = None;
        } else {
            self.expanded_panel = Some(ExpandedPanel::History);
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
        self.clear_download_peek();
        self.close_open_child_popups(cx);
        if self.expanded_panel == Some(ExpandedPanel::Profile) {
            self.expanded_panel = None;
        } else {
            let current_name = self.session.read(cx).user_profile.display_name.clone();
            self.profile_name_input.update(cx, |input, cx| {
                input.set_text(current_name, cx);
            });
            self.expanded_panel = Some(ExpandedPanel::Profile);
        }
        self.sync_stack_and_mode_transitions(cx);
        cx.notify();
    }

    /// Opens or toggles the unified Menu hub (Downloads, Runners, Settings).
    pub fn open_menu(&mut self, tab: Option<IslandMenuTab>, cx: &mut Context<Self>) {
        self.clear_download_peek();
        self.close_open_child_popups(cx);
        match (self.expanded_panel, tab) {
            (Some(ExpandedPanel::Menu(_)), None) => {
                self.expanded_panel = None;
            }
            (Some(ExpandedPanel::Menu(current)), Some(target)) if current == target => {
                self.expanded_panel = None;
            }
            _ => {
                let target = tab.unwrap_or(self.last_menu_tab);
                self.last_menu_tab = target;
                self.expanded_panel = Some(ExpandedPanel::Menu(target));
            }
        }
        self.sync_stack_and_mode_transitions(cx);
        cx.notify();
    }

    /// Switches the active tab inside [`IslandMode::MenuExpanded`] without replaying the morph epoch.
    pub fn select_menu_tab(&mut self, tab: IslandMenuTab, cx: &mut Context<Self>) {
        self.clear_download_peek();
        self.close_open_child_popups(cx);
        if self.last_menu_tab != tab {
            self.menu_tab_epoch = self.menu_tab_epoch.wrapping_add(1);
        }
        self.last_menu_tab = tab;
        self.expanded_panel = Some(ExpandedPanel::Menu(tab));
        self.sync_stack_and_mode_transitions(cx);
        cx.notify();
    }

    /// Collapses `HistoryExpanded`, `ProfileExpanded`, or `MenuExpanded` if open; returns `true` when closed.
    ///
    /// Persistent active toasts remain visible cleanly (never auto-cleared by Escape or outside clicks).
    pub fn collapse_if_expanded(&mut self, cx: &mut Context<Self>) -> bool {
        self.clear_download_peek();
        self.close_open_child_popups(cx);
        if self.expanded_panel.take().is_some() {
            self.sync_stack_and_mode_transitions(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Opens `session.log_dir_path` in the local file manager; reports non-recursive error notification on failure.
    pub fn trigger_open_log_dir(&mut self, cx: &mut Context<Self>) {
        let log_dir = self.session.read(cx).log_dir_path.clone();
        if let Err(err) = (self.log_dir_opener)(&log_dir) {
            self.session.update(cx, |sess, cx| {
                sess.push_notification(
                    "Failed to open log directory",
                    true,
                    Some(err),
                    "ui::log_dir",
                );
                cx.notify();
            });
        }
    }

    /// Copies the complete formatted audit log of notification `id` without triggering a recursive toast.
    pub fn copy_notification_log(&mut self, id: u64, cx: &mut Context<Self>) {
        let formatted = {
            let sess = self.session.read(cx);
            let target = sess
                .active_toasts
                .iter()
                .find(|t| t.id == id)
                .or_else(|| sess.notification_history.iter().find(|t| t.id == id));
            target.map(|toast| format_copyable_log(toast, sess.current_log_file().as_deref()))
        };

        let Some(text) = formatted else {
            return;
        };

        (self.clipboard_writer)(&text, cx);
        self.copied_toast_id = Some(id);
        self.copied_reset_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |island, cx| {
                if island.copied_toast_id == Some(id) {
                    island.copied_toast_id = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Launches the OS/mock file prompt to import and downscale a custom circular profile photo.
    pub fn choose_custom_avatar(&mut self, cx: &mut Context<Self>) {
        let rx = (self.avatar_prompt)(cx);
        self.avatar_import_task = Some(cx.spawn(async move |this, cx| {
            let Ok(Some(source_path)) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |island, cx| {
                let mut profile = island.session.read(cx).user_profile.clone();
                match island
                    .profile_store
                    .import_custom_avatar(&source_path, &mut profile)
                {
                    Ok(_) => {
                        island.session.update(cx, |sess, cx| {
                            sess.set_user_profile(profile);
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        island.expanded_panel = None;
                        island.session.update(cx, |sess, cx| {
                            sess.push_notification(
                                "Failed to load profile photo",
                                true,
                                Some(err),
                                "ui::profile",
                            );
                            cx.notify();
                        });
                    }
                }
                island.sync_stack_and_mode_transitions(cx);
                cx.notify();
            });
        }));
    }

    /// Selects a built-in embedded preset image path as the active circular profile avatar.
    pub fn select_preset_avatar(&mut self, asset_path: &str, cx: &mut Context<Self>) {
        let mut profile = self.session.read(cx).user_profile.clone();
        profile.avatar = ProfileAvatar::EmbeddedPreset(asset_path.to_string());
        if let Err(err) = self.profile_store.save(&profile) {
            self.session.update(cx, |sess, cx| {
                sess.push_notification(
                    "Failed to save preset avatar",
                    true,
                    Some(err),
                    "ui::profile",
                );
                cx.notify();
            });
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.set_user_profile(profile);
            cx.notify();
        });
        cx.notify();
    }

    /// Resets the profile avatar back to [`ProfileAvatar::DefaultInitial`] and removes custom files.
    pub fn reset_profile_avatar(&mut self, cx: &mut Context<Self>) {
        let mut profile = self.session.read(cx).user_profile.clone();
        if let Err(err) = self.profile_store.reset_avatar(&mut profile) {
            self.session.update(cx, |sess, cx| {
                sess.push_notification(
                    "Failed to reset profile avatar",
                    true,
                    Some(err),
                    "ui::profile",
                );
                cx.notify();
            });
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.set_user_profile(profile);
            cx.notify();
        });
        cx.notify();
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

    /// Returns captured prepaint bounds for the active runner download progress badge in `IdlePill`.
    pub fn debug_idle_runner_badge_bounds(&self) -> Option<Bounds<Pixels>> {
        self.debug_idle_runner_badge_bounds.get()
    }

    /// Returns the current morph animation epoch counter.
    pub fn debug_mode_epoch(&self) -> u64 {
        self.mode_epoch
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
    pub fn debug_clock_text(&self) -> SharedString {
        self.clock_label.clone()
    }

    /// Returns the short date shown inline when expanded, or `None` while collapsed in `IdlePill`.
    pub fn debug_inline_date_text(&self) -> Option<SharedString> {
        if self.last_mode == IslandMode::IdlePill {
            None
        } else {
            Some(self.inline_date_label.clone())
        }
    }

    /// Returns a snapshot of sharp vs blurred stack IDs for verification.
    pub fn debug_stack_snapshot(&self, cx: &App) -> IslandStackSnapshot {
        let active = &self.session.read(cx).active_toasts;
        IslandStackSnapshot {
            sharp_ids: active.iter().take(MAX_SHARP_TOASTS).map(|t| t.id).collect(),
            blurred_ids: active.iter().skip(MAX_SHARP_TOASTS).map(|t| t.id).collect(),
            older_hidden_count: active.len().saturating_sub(MAX_SHARP_TOASTS),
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

    fn apply_clock_now(
        &mut self,
        now: DateTime<Local>,
        is_expanded: bool,
        update_tooltip: bool,
        cx: &mut Context<Self>,
    ) {
        self.last_clock_hms = (now.hour(), now.minute(), now.second());
        self.last_clock_date_key = (now.year(), now.month(), now.day());

        let clock_text: SharedString = format_local_clock_12h(now, is_expanded).into();
        let date_text: SharedString = format_local_date_short(now).into();
        self.clock_label = clock_text;
        self.inline_date_label = date_text.clone();

        if update_tooltip {
            let idle_clock_text: SharedString = format_local_clock_12h(now, false).into();
            self.clock_tooltip.update(cx, |tip, cx| {
                tip.set_text(date_text, cx);
                tip.set_content_builder(move |_, cx| render_clock_chip(&idle_clock_text, cx), cx);
            });
        }
    }

    fn sync_clock_tick(&mut self, cx: &mut Context<Self>) {
        let now = Local::now();
        let is_expanded = self.mode(cx) != IslandMode::IdlePill;
        let hms = (now.hour(), now.minute(), now.second());
        let date_key = (now.year(), now.month(), now.day());
        let minute_or_day_changed = (hms.0, hms.1)
            != (self.last_clock_hms.0, self.last_clock_hms.1)
            || date_key != self.last_clock_date_key;

        let time_changed = if is_expanded {
            hms != self.last_clock_hms
        } else {
            minute_or_day_changed
        };

        if !time_changed {
            return;
        }

        self.apply_clock_now(now, is_expanded, minute_or_day_changed, cx);
        cx.notify();
    }

    /// Dismisses any active 2-second download peek immediately, returning to `IdlePill`.
    pub fn dismiss_download_peek(&mut self, cx: &mut Context<Self>) {
        if self.download_peek_job_id.is_some() {
            self.clear_download_peek();
            self.sync_stack_and_mode_transitions(cx);
            cx.notify();
        }
    }

    fn clear_download_peek(&mut self) {
        self.download_peek_job_id = None;
        self.download_peek_task = None;
    }

    fn trigger_download_peek(&mut self, job_id: String, cx: &mut Context<Self>) {
        self.download_peek_job_id = Some(job_id.clone());
        self.download_peek_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DOWNLOAD_PEEK_DURATION).await;
            let _ = this.update(cx, |island, cx| {
                if island.download_peek_job_id.as_deref() == Some(job_id.as_str()) {
                    island.clear_download_peek();
                    cx.notify();
                }
            });
        }));
    }

    fn handle_queue_change(&mut self, _queue: &Entity<QueueUiEntity>, cx: &mut Context<Self>) {
        self.sync_download_peek(cx);
    }

    fn sync_download_peek(&mut self, cx: &mut Context<Self>) {
        let Some(queue) = self.hub_queue.as_ref() else {
            return;
        };
        let q = queue.read(cx);
        let current_ids: HashSet<String> = q
            .snapshot
            .running
            .iter()
            .chain(q.snapshot.queued.iter())
            .map(|job| job.id.clone())
            .collect();

        let new_job_id = q
            .snapshot
            .running
            .iter()
            .chain(q.snapshot.queued.iter())
            .find(|job| !self.known_download_job_ids.contains(&job.id))
            .map(|job| job.id.clone());

        self.known_download_job_ids = current_ids;

        if let Some(peek_id) = self.download_peek_job_id.as_deref()
            && !self.known_download_job_ids.contains(peek_id)
        {
            self.clear_download_peek();
        }

        if let Some(job_id) = new_job_id
            && self.expanded_panel.is_none()
            && self.session.read(cx).active_toasts.is_empty()
        {
            self.trigger_download_peek(job_id, cx);
        }
    }

    fn download_peek_info(&self, cx: &App) -> Option<(String, f32)> {
        let target_id = self.download_peek_job_id.as_deref()?;
        let queue_ent = self.hub_queue.as_ref()?;
        let q = queue_ent.read(cx);
        let job = q
            .snapshot
            .running
            .iter()
            .chain(q.snapshot.queued.iter())
            .find(|j| j.id == target_id)
            .or(q.snapshot.running.as_ref())?;
        let progress = q.live_progress_for(&job.id, job.progress).clamp(0.0, 1.0);
        Some((job.title.clone(), progress))
    }

    fn active_game_download_stats(&self, cx: &App) -> Option<(usize, f32)> {
        let queue_ent = self.hub_queue.as_ref()?;
        let q = queue_ent.read(cx);
        let active_count = usize::from(q.snapshot.running.is_some()) + q.snapshot.queued.len();
        if active_count == 0 {
            return None;
        }
        let progress = q
            .snapshot
            .running
            .as_ref()
            .map(|j| q.live_progress_for(&j.id, j.progress))
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        Some((active_count, progress))
    }

    fn active_runner_download_stats(&self, cx: &App) -> Option<(usize, f32)> {
        let runners_ent = self.hub_runners.as_ref()?;
        let r = runners_ent.read(cx);
        let mut active_count = 0usize;
        let mut progress_sum = 0.0f32;
        for group in &r.runner_groups {
            for ver in &group.versions {
                if ver.downloading && !ver.installed {
                    active_count += 1;
                    progress_sum += ver.progress.clamp(0.0, 1.0);
                }
            }
        }
        if active_count == 0 {
            return None;
        }
        Some((active_count, (progress_sum / active_count as f32).clamp(0.0, 1.0)))
    }

    fn sync_stack_and_mode_transitions(&mut self, cx: &mut Context<Self>) {
        self.sync_download_peek(cx);
        let next_mode = self.mode(cx);
        let same_menu_family = matches!(
            (self.last_mode, next_mode),
            (IslandMode::MenuExpanded(_), IslandMode::MenuExpanded(_))
        );
        if next_mode != self.last_mode {
            if same_menu_family {
                self.last_mode = next_mode;
            } else {
                let t = *cx.tokens();
                let sess = self.session.read(cx);
                let active_badge_slots = usize::from(self.active_game_download_stats(cx).is_some())
                    + usize::from(self.active_runner_download_stats(cx).is_some());
                let fallback_w = target_shell_width_px(self.last_mode, active_badge_slots, &t);
                let fallback_h = target_shell_height_px(
                    self.last_mode,
                    sess.active_toasts.len(),
                    sess.notification_history.len(),
                    &t,
                );
                self.prev_mode = self.last_mode;
                self.prev_shell_width_px = self
                    .debug_shell_bounds
                    .get()
                    .map(|b| f32::from(b.size.width))
                    .unwrap_or(fallback_w);
                self.prev_shell_height_px = self
                    .debug_shell_bounds
                    .get()
                    .map(|b| f32::from(b.size.height))
                    .unwrap_or(fallback_h);
                self.last_mode = next_mode;
                self.mode_epoch = self.mode_epoch.wrapping_add(1);
                self.apply_clock_now(Local::now(), next_mode != IslandMode::IdlePill, false, cx);
            }
        }

        let active_ids: Vec<u64> = self
            .session
            .read(cx)
            .active_toasts
            .iter()
            .map(|t| t.id)
            .collect();
        let active_set: HashSet<u64> = active_ids.iter().copied().collect();

        self.toast_scrolls.retain(|id, _| active_set.contains(id));
        for &id in &active_ids {
            self.toast_scrolls.entry(id).or_insert_with(|| {
                (
                    ScrollHandle::new(),
                    Rc::new(RefCell::new(GrabDragState::default())),
                )
            });
        }

        let mut newly_promoted = false;
        let mut next_slots = HashMap::with_capacity(active_ids.len());
        let mut new_promoted = HashSet::new();
        for (idx, id) in active_ids.iter().copied().enumerate() {
            next_slots.insert(id, idx);
            if idx < MAX_SHARP_TOASTS
                && self
                    .previous_slot_by_id
                    .get(&id)
                    .is_some_and(|prev_idx| *prev_idx >= MAX_SHARP_TOASTS)
            {
                new_promoted.insert(id);
                newly_promoted = true;
            }
        }
        self.previous_slot_by_id = next_slots;
        if newly_promoted {
            self.promoted_ids = new_promoted;
            self.promotion_epoch = self.promotion_epoch.wrapping_add(1);
        } else {
            self.promoted_ids.retain(|id| active_set.contains(id));
        }

        if active_ids.is_empty() {
            self.toast_auto_hide_task = None;
        } else if self.toast_auto_hide_task.is_none() {
            self.toast_auto_hide_task = Some(cx.spawn(async move |this, cx| {
                loop {
                    let next_wait = this
                        .update(cx, |island, cx| {
                            island
                                .session
                                .read(cx)
                                .active_toasts
                                .iter()
                                .map(|t| TOAST_AUTO_HIDE_DURATION.saturating_sub(t.created_at.elapsed()))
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
                        let expired = island.session.update(cx, |sess, cx| {
                            let changed = sess.expire_toasts_older_than(TOAST_AUTO_HIDE_DURATION);
                            if changed {
                                cx.notify();
                            }
                            changed
                        });
                        let has_more = !island.session.read(cx).active_toasts.is_empty();
                        if expired {
                            cx.notify();
                        }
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
        unread_count: usize,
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
        let prev_mode = self.prev_mode;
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
            .hover(|s| s.opacity(0.9))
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
                ("avatar_morph", self.mode_epoch),
                Animation::new(t.motion.island_morph()),
                move |el, delta| {
                    let p = morph_progress(prev_mode, mode, delta);
                    let cur = from_av + (to_av - from_av) * p.avatar;
                    el.size(scale.pixels(cur))
                },
            )
            .into_any_element()
    }

    fn render_expanded_clock_and_date(&self, t: &DesignTokens) -> AnyElement {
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
                    .child(self.clock_label.clone()),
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
                    .child(self.inline_date_label.clone()),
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
                    .child(self.render_expanded_clock_and_date(t)),
            )
            .child(right_actions)
            .into_any_element()
    }

    fn render_notification_card(
        &self,
        toast: &ToastNotification,
        in_history: bool,
        allow_dismiss: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toast_id = toast.id;
        let accent = if toast.is_error {
            t.colors.danger
        } else {
            t.colors.accent_primary
        };
        let card_bg = if toast.is_error {
            t.colors.danger_soft
        } else {
            t.colors.bg_surface
        };
        let border = if toast.is_error {
            t.colors.danger
        } else {
            t.colors.border_subtle
        };

        let is_copied = self.copied_toast_id == Some(toast_id);
        let mut header_actions = div().flex().items_center().gap(t.scale.space_xxs());

        if toast.is_error || in_history {
            let copy_bounds_map = Rc::clone(&self.debug_copy_bounds);
            let copy_label = if is_copied { "Copied ✓" } else { "Copy" };
            header_actions = header_actions.child(
                div()
                    .id(("island_copy_wrap", toast_id))
                    .on_prepaint(move |info, window, _| {
                        let clipped = info.bounds.intersect(&window.content_mask().bounds);
                        if !clipped.is_empty() {
                            copy_bounds_map.borrow_mut().insert(toast_id, clipped);
                        }
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        Button::new(copy_label)
                            .id(("island_copy_btn", toast_id))
                            .tone(if is_copied {
                                ButtonTone::Green
                            } else {
                                ButtonTone::Secondary
                            })
                            .size(ButtonSize::Sm)
                            .icon(
                                svg()
                                    .path("icons/copy.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_primary)
                                    .into_any_element(),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.copy_notification_log(toast_id, cx);
                            })),
                    ),
            );
        }

        if allow_dismiss {
            header_actions = header_actions.child(
                div()
                    .id(("island_dismiss_wrap", toast_id))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .id(("island_dismiss_btn", toast_id))
                            .size(t.scale.control_height_sm())
                            .rounded(t.radius.sm)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.colors.bg_surface_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.session.update(cx, |sess, cx| {
                                    sess.dismiss_active_toast(toast_id);
                                    cx.notify();
                                });
                            }))
                            .child(
                                svg()
                                    .path("icons/x.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_secondary),
                            ),
                    ),
            );
        }

        let body: AnyElement = if let Some((handle, drag_state)) = self.toast_scrolls.get(&toast_id)
            && !in_history
        {
            GrabScrollContainer::new(
                ("toast_body_scroll", toast_id),
                handle.clone(),
                Rc::clone(drag_state),
            )
            .max_height(t.scale.toast_card_max_height())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .text_color(t.colors.text_primary)
                    .child(toast.message.clone()),
            )
            .into_any_element()
        } else {
            div()
                .w_full()
                .text_size(t.typography.sm())
                .text_color(t.colors.text_primary)
                .child(toast.message.clone())
                .into_any_element()
        };

        div()
            .id(("island_toast_card", toast_id))
            .w_full()
            .p(t.scale.space_sm())
            .rounded(t.radius.md)
            .bg(card_bg)
            .border(t.scale.border_thin())
            .border_color(border)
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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .size(t.scale.pulsing_dot_size())
                                    .rounded(t.radius.full)
                                    .bg(accent),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child(toast.source.clone()),
                            ),
                    )
                    .child(header_actions),
            )
            .child(body)
            .into_any_element()
    }

    fn render_active_toasts_body(
        &self,
        active_toasts: &[ToastNotification],
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut sharp_cards = div().w_full().flex().flex_col().gap(t.scale.space_xs());
        for toast in active_toasts.iter().take(MAX_SHARP_TOASTS) {
            let card = self.render_notification_card(toast, false, true, t, cx);
            if self.promoted_ids.contains(&toast.id) {
                let blur_max = t.scale.toast_stack_blur_px;
                let peek = t.scale.toast_stack_peek_offset_px;
                let scale = t.scale;
                sharp_cards = sharp_cards.child(div().w_full().child(card).with_animation(
                    ("toast_promote", toast.id.wrapping_add(self.promotion_epoch)),
                    Animation::new(t.motion.normal()).with_easing(ease_out_quint()),
                    move |el, delta| {
                        let inv = (1.0 - delta).clamp(0.0, 1.0);
                        el.blur(scale.pixels(inv * blur_max))
                            .opacity(0.68 + 0.32 * delta)
                            .mt(scale.pixels(inv * peek))
                    },
                ));
            } else {
                sharp_cards = sharp_cards.child(card);
            }
        }

        let older_count = active_toasts.len().saturating_sub(MAX_SHARP_TOASTS);
        let mut body = div()
            .id("island_expanded_body")
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(sharp_cards);

        if older_count > 0 {
            let mut deck = div()
                .id("island_blurred_deck")
                .relative()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs());

            for (layer_idx, older) in active_toasts
                .iter()
                .skip(MAX_SHARP_TOASTS)
                .take(MAX_BLURRED_DECK_LAYERS)
                .enumerate()
            {
                let inset = t
                    .scale
                    .pixels(t.scale.toast_stack_inset_step_px * (layer_idx + 1) as f32);
                let layer_opacity = if layer_idx == 0 { 0.72 } else { 0.48 };
                deck = deck.child(
                    div()
                        .id(("island_blurred_card", older.id))
                        .mx(inset)
                        .p(t.scale.space_xs())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface)
                        .border(t.scale.border_thin())
                        .border_color(t.colors.border_subtle)
                        .max_h(t.scale.toast_card_max_height())
                        .blur(t.scale.toast_stack_blur())
                        .opacity(layer_opacity)
                        .overflow_hidden()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child(older.message.clone()),
                );
            }

            deck = deck.child(
                div()
                    .w_full()
                    .mt(t.scale.toast_stack_peek_offset())
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("island_older_chip")
                            .px(t.scale.space_sm())
                            .py(t.scale.space_xxs())
                            .rounded(t.radius.full)
                            .bg(t.colors.bg_surface_elevated)
                            .border(t.scale.border_thin())
                            .border_color(t.colors.border_strong)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.colors.bg_surface_hover))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_history(cx);
                            }))
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(format!("+{older_count} older")),
                    ),
            );

            body = body.child(deck);
        }

        wrap_expanded_body_reveal(
            body,
            ("island_body_reveal", self.mode_epoch),
            self.prev_mode,
            self.last_mode,
            t,
        )
    }

    fn render_history_body(
        &self,
        active_toasts: &[ToastNotification],
        history: &[ToastNotification],
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut list = GrabScrollContainer::new(
            "island_history_scroll",
            self.history_scroll.clone(),
            Rc::clone(&self.history_drag_state),
        )
        .max_height(t.scale.island_history_max_height());

        if history.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .py(t.scale.space_lg())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.sm())
                    .text_color(t.colors.text_muted)
                    .child("No notifications yet in this session."),
            );
        } else {
            for item in history {
                list = list.child(
                    div()
                        .pb(t.scale.space_xs())
                        .child(self.render_notification_card(item, true, false, t, cx)),
                );
            }
        }

        let mut footer = div()
            .w_full()
            .pt(t.scale.space_xs())
            .border_t(t.scale.border_thin())
            .border_color(t.colors.border_divider)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_xs())
            .child(
                Button::new("Open Log Dir")
                    .id("island_open_log_dir_btn")
                    .tone(ButtonTone::Secondary)
                    .size(ButtonSize::Sm)
                    .icon(
                        svg()
                            .path("icons/folder.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary)
                            .into_any_element(),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.trigger_open_log_dir(cx);
                    })),
            );

        let mut right_footer = div().flex().items_center().gap(t.scale.space_xs());
        if !active_toasts.is_empty() {
            right_footer = right_footer.child(
                Button::new("Clear Active")
                    .id("island_history_clear_active_btn")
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
        right_footer = right_footer.child(
            Button::new("Clear History")
                .id("island_history_clear_all_btn")
                .tone(ButtonTone::Danger)
                .size(ButtonSize::Sm)
                .disabled(history.is_empty())
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.session.update(cx, |sess, cx| {
                        sess.clear_history();
                        cx.notify();
                    });
                })),
        );
        footer = footer.child(right_footer);

        wrap_expanded_body_reveal(
            div()
                .id("island_expanded_body")
                .w_full()
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(list)
                .child(footer),
            ("island_body_reveal", self.mode_epoch),
            self.prev_mode,
            self.last_mode,
            t,
        )
    }

    fn render_profile_picker_body(
        &self,
        profile: &UserProfile,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut presets_row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.scale.space_xs())
            .child({
                let is_default = matches!(profile.avatar, ProfileAvatar::DefaultInitial);
                let border = if is_default {
                    t.colors.accent_primary
                } else {
                    t.colors.border_subtle
                };
                div()
                    .id("island_preset_default")
                    .size(t.scale.avatar_preset())
                    .rounded(t.radius.full)
                    .border(t.scale.border_thin())
                    .border_color(border)
                    .bg(t.colors.accent_soft)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.reset_profile_avatar(cx);
                    }))
                    .child(
                        svg()
                            .path("icons/user.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    )
            });

        for (idx, preset_path) in PRESET_AVATAR_PATHS.iter().enumerate() {
            let asset_str = (*preset_path).to_string();
            let selected = matches!(
                &profile.avatar,
                ProfileAvatar::EmbeddedPreset(active) if active == preset_path
            );
            let border = if selected {
                t.colors.accent_primary
            } else {
                t.colors.border_subtle
            };
            let click_path = asset_str.clone();
            presets_row = presets_row.child(
                div()
                    .id(("island_preset_btn", idx))
                    .rounded(t.radius.full)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.select_preset_avatar(&click_path, cx);
                    }))
                    .child(render_avatar_circle(
                        &UserProfile {
                            display_name: profile.display_name.clone(),
                            avatar: ProfileAvatar::EmbeddedPreset(asset_str),
                        },
                        t.scale.avatar_preset(),
                        border,
                        t,
                    )),
            );
        }

        wrap_expanded_body_reveal(
            div()
                .id("island_expanded_body")
                .w_full()
                .pt(t.scale.space_xs())
                .border_t(t.scale.border_thin())
                .border_color(t.colors.border_divider)
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child("Preset Avatars"),
                )
                .child(presets_row)
                .child(
                    div()
                        .w_full()
                        .pt(t.scale.space_xs())
                        .border_t(t.scale.border_thin())
                        .border_color(t.colors.border_divider)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_xs())
                        .child(
                            Button::new("Choose Photo...")
                                .id("island_choose_photo_btn")
                                .tone(ButtonTone::Primary)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.choose_custom_avatar(cx);
                                })),
                        )
                        .child(
                            Button::new("Reset Default")
                                .id("island_reset_profile_btn")
                                .tone(ButtonTone::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.reset_profile_avatar(cx);
                                })),
                        ),
                ),
            ("island_body_reveal", self.mode_epoch),
            self.prev_mode,
            self.last_mode,
            t,
        )
    }

    fn render_menu_body(
        &self,
        active_tab: IslandMenuTab,
        game_badge: Option<(usize, f32)>,
        runner_badge: Option<(usize, f32)>,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs: [(IslandMenuTab, &'static str, Option<usize>); 3] = [
            (IslandMenuTab::Downloads, "Unduhan", game_badge.map(|(c, _)| c)),
            (IslandMenuTab::Runners, "Proton", runner_badge.map(|(c, _)| c)),
            (IslandMenuTab::Settings, "Settingan", None),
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
            IslandMenuTab::Runners => self
                .runners_panel
                .as_ref()
                .map(|p| p.clone().into_any_element())
                .unwrap_or_else(|| {
                    div()
                        .text_size(t.typography.sm())
                        .text_color(t.colors.text_muted)
                        .child("Proton manager unavailable")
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
                - t.scale.space_xl_px)
                .max(t.scale.control_height_lg_px),
        );

        let scroll_area = GrabScrollContainer::new(
            "island_menu_scroll",
            self.menu_scroll.clone(),
            Rc::clone(&self.menu_drag_state),
        )
        .max_height(scroll_max_h)
        .child(panel_content);

        let scale = t.scale;
        let slide_px = t.scale.space_xs_px;
        let animated_panel = div()
            .id("island_menu_tab_panel_wrap")
            .w_full()
            .flex_1()
            .min_h_0()
            .child(scroll_area)
            .with_animation(
                ("island_menu_tab_fade", self.menu_tab_epoch),
                Animation::new(t.motion.normal()).with_easing(ease_out_quint()),
                move |el, delta| {
                    el.opacity(0.15 + 0.85 * delta)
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
            ("island_body_reveal", self.mode_epoch),
            self.prev_mode,
            self.last_mode,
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
        self.sync_stack_and_mode_transitions(cx);
        let t = *cx.tokens();
        let sess = self.session.read(cx);
        let profile = sess.user_profile.clone();
        let active_toasts = sess.active_toasts.clone();
        let history = sess.notification_history.clone();
        let unread_count = sess.unread_count;
        let unread_has_error = sess.unread_has_error();
        let mode = self.mode(cx);
        let game_badge = self.active_game_download_stats(cx);
        let runner_badge = self.active_runner_download_stats(cx);
        let active_badge_slots =
            usize::from(game_badge.is_some()) + usize::from(runner_badge.is_some());

        self.debug_active_avatar_count.set(0);
        self.debug_idle_game_badge_bounds.set(None);
        self.debug_idle_runner_badge_bounds.set(None);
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

        if self.expanded_panel.is_some() {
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

                if let Some((count, progress)) = game_badge {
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

                if let Some((count, progress)) = runner_badge {
                    right_cluster = right_cluster.child(self.render_idle_progress_badge(
                        IdleProgressBadgeSpec {
                            id: "island_idle_runner_badge",
                            icon_path: "icons/cpu.svg",
                            count,
                            progress,
                            target_tab: IslandMenuTab::Runners,
                            bounds_slot: Rc::clone(&self.debug_idle_runner_badge_bounds),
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
                            .child(self.clock_tooltip.clone()),
                    )
                    .child(right_cluster)
            }
            IslandMode::DownloadPeek => {
                let (job_title, progress) = self
                    .download_peek_info(cx)
                    .unwrap_or_else(|| ("Starting download...".to_string(), 0.0));
                let pct = (progress * 100.0).round() as u32;
                let peek_body = div()
                    .id("island_download_peek_btn")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_menu(Some(IslandMenuTab::Downloads), cx);
                    }))
                    .child(
                        div()
                            .relative()
                            .w(t.scale.island_idle_ring_size())
                            .h(t.scale.island_idle_ring_size())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                CircularProgressRing::new(progress)
                                    .size(t.scale.island_idle_ring_size())
                                    .stroke_width(t.scale.border_focus())
                                    .track_color(t.colors.border_strong)
                                    .fill_color(t.colors.accent_primary),
                            )
                            .child(
                                svg()
                                    .path("icons/download.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_primary),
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
            IslandMode::ActiveToasts => shell
                .px(t.scale.space_sm())
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(self.render_expanded_top_bar(header, mode, true, false, &t, cx))
                .child(self.render_active_toasts_body(&active_toasts, &t, cx)),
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
                .child(self.render_menu_body(tab, game_badge, runner_badge, &t, cx)),
            IslandMode::ProfileExpanded => {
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
                        .child(self.profile_name_input.clone()),
                    ("profile_name_reveal", self.mode_epoch),
                    self.prev_mode,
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
                                    .child(self.render_expanded_clock_and_date(&t))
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

        let prev_mode = self.prev_mode;
        let from_w = self.prev_shell_width_px;
        let to_w = target_shell_width_px(mode, active_badge_slots, &t);
        let from_r = target_shell_radius_px(prev_mode, &t);
        let to_r = target_shell_radius_px(mode, &t);
        let from_h = self.prev_shell_height_px;
        let to_h = target_shell_height_px(mode, active_toasts.len(), history.len(), &t);
        let to_py = match mode {
            IslandMode::IdlePill | IslandMode::DownloadPeek => 0.0,
            IslandMode::ActiveToasts => t.scale.space_sm_px,
            IslandMode::HistoryExpanded
            | IslandMode::ProfileExpanded
            | IslandMode::MenuExpanded(_) => t.scale.space_md_px,
        };
        let from_py = if matches!(prev_mode, IslandMode::IdlePill | IslandMode::DownloadPeek)
            && !matches!(mode, IslandMode::IdlePill | IslandMode::DownloadPeek)
        {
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
                ("dynamic_island_morph", self.mode_epoch),
                Animation::new(t.motion.island_morph()),
                move |el, delta| {
                    let p = morph_progress(prev_mode, mode, delta);
                    let cur_w = from_w + (to_w - from_w) * p.width;
                    let cur_r = from_r + (to_r - from_r) * p.radius;
                    let el = el.w(scale.pixels(cur_w)).rounded(scale.pixels(cur_r));

                    if matches!(mode, IslandMode::IdlePill | IslandMode::DownloadPeek) {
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
