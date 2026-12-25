//! Full-stage Library page with real-time search, category filters, and visual game cards.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, ColorExt, Context, ElementId, Entity, Focusable,
    InteractiveElement, IntoElement, ObjectFit, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, linear_color_stop,
    linear_gradient, point, svg,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::{ActiveLocale, LocaleExt, ThemeExt};
use dolphin_components::button::{Button, ButtonSize};
use dolphin_components::text_input::TextInput;
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{GlobalSettingsPatch, InstallId, LibraryLayoutMode};
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_local_game::library_filter::{LibraryFilter, LibraryGridItem, filter_library_items};
use dolphin_ui_sfx::UiSfxKind;

use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};
use crate::gamepad::{
    FocusBoundsMap, TwoStageEditState, focus_glow_shadow, new_focus_bounds_map,
    record_focus_bounds, scroll_handle_by_gamepad, scroll_rect_into_view, should_show_focus_ring,
};
use crate::{inner_corner_radius, render_game_icon_badge_with_grayscale};

/// Shared open/close animation duration (ms) for Library overlay across Desktop and Gamepad modes.
pub const LIBRARY_OVERLAY_ANIM_MS: f32 = 180.0;
/// Shared vertical slide offset (px) for Library overlay across Desktop and Gamepad modes.
pub const LIBRARY_OVERLAY_SLIDE_PX: f32 = 24.0;

/// Computes `(opacity, translate_y_px)` for the shared Library open/close slide-fade transition.
pub fn compute_library_overlay_anim(elapsed_ms: f32, opening: bool) -> (f32, f32) {
    let t = (elapsed_ms / LIBRARY_OVERLAY_ANIM_MS).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    if opening {
        (eased, LIBRARY_OVERLAY_SLIDE_PX * (1.0 - eased))
    } else {
        (1.0 - eased, LIBRARY_OVERLAY_SLIDE_PX * eased)
    }
}

const FILTER_OPTIONS: [(LibraryFilter, &str, &str); 4] = [
    (LibraryFilter::All, "All", "library.filter_all"),
    (LibraryFilter::Installed, "Installed", "library.filter_installed"),
    (LibraryFilter::Local, "Local", "library.filter_local"),
    (LibraryFilter::Catalog, "Catalog", "library.filter_catalog"),
];

const LAYOUT_OPTIONS: [(LibraryLayoutMode, &str, &str); 3] = [
    (LibraryLayoutMode::Grid, "Grid", "icons/layout-grid.svg"),
    (LibraryLayoutMode::Table, "Table", "icons/table.svg"),
    (LibraryLayoutMode::List, "List", "icons/list.svg"),
];

/// Focusable control target within [`LibraryView`] during gamepad navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFocusTarget {
    AddLocalGame,
    SearchInput,
    Filter(LibraryFilter),
    Layout(LibraryLayoutMode),
    ClearSearch,
    Card(usize),
}

impl std::hash::Hash for LibraryFocusTarget {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Filter(filter) => {
                let tag: u8 = match filter {
                    LibraryFilter::All => 0,
                    LibraryFilter::Installed => 1,
                    LibraryFilter::Local => 2,
                    LibraryFilter::Catalog => 3,
                };
                tag.hash(state);
            }
            Self::Layout(mode) => {
                let tag: u8 = match mode {
                    LibraryLayoutMode::Grid => 0,
                    LibraryLayoutMode::Table => 1,
                    LibraryLayoutMode::List => 2,
                };
                tag.hash(state);
            }
            Self::Card(idx) => idx.hash(state),
            Self::AddLocalGame | Self::SearchInput | Self::ClearSearch => {}
        }
    }
}

/// Callback invoked when a game card is selected in gamepad overlay mode.
pub type LibraryGameSelectCallback =
    Rc<dyn Fn(Option<InstallId>, String, &mut Window, &mut App)>;

/// Result of handling a gamepad command inside [`LibraryView`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryGamepadOutcome {
    pub handled: bool,
    pub selected_game: Option<(Option<InstallId>, String)>,
}

impl LibraryGamepadOutcome {
    const fn unhandled() -> Self {
        Self {
            handled: false,
            selected_game: None,
        }
    }

    const fn handled() -> Self {
        Self {
            handled: true,
            selected_game: None,
        }
    }

    fn selected(install_id: Option<InstallId>, game_id: String) -> Self {
        Self {
            handled: true,
            selected_game: Some((install_id, game_id)),
        }
    }
}

/// Builds 2D spatial focus rows for [`LibraryView`].
fn build_library_focus_rows(
    card_count: usize,
    grid_cols: u16,
    has_query: bool,
) -> Vec<Vec<LibraryFocusTarget>> {
    let mut rows = vec![
        vec![LibraryFocusTarget::AddLocalGame],
        vec![
            LibraryFocusTarget::SearchInput,
            LibraryFocusTarget::Filter(LibraryFilter::All),
            LibraryFocusTarget::Filter(LibraryFilter::Installed),
            LibraryFocusTarget::Filter(LibraryFilter::Local),
            LibraryFocusTarget::Filter(LibraryFilter::Catalog),
            LibraryFocusTarget::Layout(LibraryLayoutMode::Grid),
            LibraryFocusTarget::Layout(LibraryLayoutMode::Table),
            LibraryFocusTarget::Layout(LibraryLayoutMode::List),
        ],
    ];

    if card_count > 0 {
        let cols = usize::from(grid_cols.max(1));
        let mut idx = 0;
        while idx < card_count {
            let end = (idx + cols).min(card_count);
            rows.push((idx..end).map(LibraryFocusTarget::Card).collect());
            idx = end;
        }
    } else if has_query {
        rows.push(vec![LibraryFocusTarget::ClearSearch]);
    }

    rows
}

/// Steps 2D focus across `rows` in `dir`, clamping column index when moving between rows of different widths.
fn step_library_focus_2d(
    rows: &[Vec<LibraryFocusTarget>],
    current: Option<LibraryFocusTarget>,
    dir: Direction,
) -> Option<LibraryFocusTarget> {
    if rows.is_empty() {
        return None;
    }

    let Some(cur) = current else {
        return rows.first().and_then(|r| r.first()).copied();
    };

    let Some((row_idx, col_idx)) = rows.iter().enumerate().find_map(|(r, row)| {
        row.iter()
            .position(|target| *target == cur)
            .map(|c| (r, c))
    }) else {
        return rows.first().and_then(|r| r.first()).copied();
    };

    match dir {
        Direction::Left => Some(rows[row_idx][col_idx.saturating_sub(1)]),
        Direction::Right => {
            let max_col = rows[row_idx].len().saturating_sub(1);
            Some(rows[row_idx][(col_idx + 1).min(max_col)])
        }
        Direction::Up => {
            let next_row = row_idx.saturating_sub(1);
            let max_col = rows[next_row].len().saturating_sub(1);
            Some(rows[next_row][col_idx.min(max_col)])
        }
        Direction::Down => {
            let next_row = (row_idx + 1).min(rows.len().saturating_sub(1));
            let max_col = rows[next_row].len().saturating_sub(1);
            Some(rows[next_row][col_idx.min(max_col)])
        }
    }
}

/// Clamps an existing focus target when the filtered card count or search query changes.
fn clamp_library_focus(
    current: Option<LibraryFocusTarget>,
    card_count: usize,
    has_query: bool,
) -> Option<LibraryFocusTarget> {
    match current {
        None => None,
        Some(LibraryFocusTarget::Card(idx)) => {
            if card_count > 0 {
                Some(LibraryFocusTarget::Card(idx.min(card_count - 1)))
            } else if has_query {
                Some(LibraryFocusTarget::ClearSearch)
            } else {
                Some(LibraryFocusTarget::SearchInput)
            }
        }
        Some(LibraryFocusTarget::ClearSearch) => {
            if card_count == 0 && has_query {
                Some(LibraryFocusTarget::ClearSearch)
            } else {
                Some(LibraryFocusTarget::SearchInput)
            }
        }
        other => other,
    }
}

/// Computes responsive `(columns, card_height_px)` for the Library card grid so cards
/// always fill the full available width without leaving trailing empty space on wide/fullscreen windows.
fn compute_library_grid_layout(
    viewport_width_px: f32,
    sidebar_width_px: f32,
    horizontal_padding_px: f32,
    min_card_width_px: f32,
    gap_px: f32,
) -> (u16, f32) {
    let available = (viewport_width_px - sidebar_width_px - horizontal_padding_px * 2.0).max(0.0);
    let cols = if available <= min_card_width_px {
        1
    } else {
        (((available + gap_px) / (min_card_width_px + gap_px)).floor() as u16).clamp(1, 8)
    };
    let col_width = if cols > 0 {
        ((available - gap_px * f32::from(cols.saturating_sub(1))) / f32::from(cols))
            .max(min_card_width_px)
    } else {
        min_card_width_px
    };
    let card_height = (col_width * 0.58).clamp(min_card_width_px * 0.54, min_card_width_px * 0.78);
    (cols, card_height)
}

/// Full-stage Library workspace showing installed, local, and catalog games.
pub struct LibraryView {
    backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    search_input: Entity<TextInput>,
    active_filter: LibraryFilter,
    gamepad_overlay_mode: bool,
    on_game_selected: Option<LibraryGameSelectCallback>,
    focused_target: Option<LibraryFocusTarget>,
    focus_bounds: FocusBoundsMap<LibraryFocusTarget>,
    scroll_handle: ScrollHandle,
    pending_scroll_to_focus: bool,
    search_edit_state: TwoStageEditState,
    last_grid_cols: u16,
}

impl LibraryView {
    /// Creates a new `LibraryView` observing library, session, and theme updates for Desktop Mode.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_internal(backend, library, navigation, session, false, None, cx)
    }

    /// Creates a new `LibraryView` configured for Gamepad Mode overlay with 2D navigation
    /// and a custom selection callback instead of navigating to Desktop Game Stage.
    pub fn new_for_gamepad_overlay(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        on_game_selected: LibraryGameSelectCallback,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_internal(
            backend,
            library,
            navigation,
            session,
            true,
            Some(on_game_selected),
            cx,
        )
    }

    fn new_internal(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        gamepad_overlay_mode: bool,
        on_game_selected: Option<LibraryGameSelectCallback>,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_placeholder = cx.tr("library.search_placeholder");
        let search_input = cx.new(|cx| TextInput::new(cx).placeholder(search_placeholder));

        cx.observe(&search_input, |this, _, cx| {
            if this.focused_target.is_some() {
                this.clamp_focus_to_current_items(cx);
            }
            cx.notify();
        })
        .detach();

        cx.observe(&library, |this, _, cx| {
            if this.focused_target.is_some() {
                this.clamp_focus_to_current_items(cx);
            }
            cx.notify();
        })
        .detach();

        cx.observe(&session, |_, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|_, cx| {
            cx.notify();
        })
        .detach();

        cx.observe_global::<ActiveLocale>(|this, cx| {
            let placeholder = cx.tr("library.search_placeholder");
            this.search_input
                .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
            cx.notify();
        })
        .detach();

        Self {
            backend,
            library,
            navigation,
            session,
            search_input,
            active_filter: LibraryFilter::All,
            gamepad_overlay_mode,
            on_game_selected,
            focused_target: None,
            focus_bounds: new_focus_bounds_map(),
            scroll_handle: ScrollHandle::new(),
            pending_scroll_to_focus: false,
            search_edit_state: TwoStageEditState::default(),
            last_grid_cols: 4,
        }
    }

    fn filtered_items(&self, cx: &App) -> Vec<LibraryGridItem> {
        let query = self.search_input.read(cx).text().to_string();
        let lib = self.library.read(cx);
        filter_library_items(&lib.installs, &lib.catalog, self.active_filter, &query)
    }

    fn clamp_focus_to_current_items(&mut self, cx: &App) {
        let items = self.filtered_items(cx);
        let has_query = !self.search_input.read(cx).text().trim().is_empty();
        self.focused_target = clamp_library_focus(self.focused_target, items.len(), has_query);
    }

    /// Resets search, filter, scroll, and initial gamepad focus when opening the Library overlay.
    pub fn reset_for_overlay_open(&mut self, cx: &mut Context<Self>) {
        self.search_input.update(cx, |input, cx| {
            input.set_text("", cx);
        });
        self.active_filter = LibraryFilter::All;
        self.search_edit_state.reset();
        self.scroll_handle
            .set_offset(point(gpui::Pixels::ZERO, gpui::Pixels::ZERO));
        let item_count = self.filtered_items(cx).len();
        self.focused_target = Some(if item_count > 0 {
            LibraryFocusTarget::Card(0)
        } else {
            LibraryFocusTarget::AddLocalGame
        });
        self.pending_scroll_to_focus = false;
        cx.notify();
    }

    /// Clears gamepad focus and exits text-editing state when closing the Library overlay.
    pub fn clear_gamepad_focus(&mut self, cx: &mut Context<Self>) {
        self.focused_target = None;
        self.search_edit_state.reset();
        self.pending_scroll_to_focus = false;
        cx.notify();
    }

    /// Returns `true` while the search input is being edited via gamepad Two-Stage Edit
    /// or currently focused by mouse click.
    pub fn is_capturing_back(&self, window: &Window, cx: &App) -> bool {
        self.search_edit_state.is_editing() || self.search_input.focus_handle(cx).is_focused(window)
    }

    fn ensure_focused_visible(
        &mut self,
        target: LibraryFocusTarget,
        rows: &[Vec<LibraryFocusTarget>],
    ) -> bool {
        match target {
            LibraryFocusTarget::AddLocalGame
            | LibraryFocusTarget::SearchInput
            | LibraryFocusTarget::Filter(_)
            | LibraryFocusTarget::Layout(_) => {
                self.scroll_handle
            .set_offset(point(gpui::Pixels::ZERO, gpui::Pixels::ZERO));
                self.pending_scroll_to_focus = false;
                true
            }
            LibraryFocusTarget::ClearSearch | LibraryFocusTarget::Card(_) => {
                let bounds_map = self.focus_bounds.borrow();
                let Some(rect) = bounds_map.get(&target) else {
                    return false;
                };
                // Card rows start at index 2 (after AddLocalGame and Search/Filter rows).
                let is_first_card_row = rows.get(2).is_some_and(|r| r.contains(&target));
                let is_last_row = rows.last().is_some_and(|r| r.contains(&target));
                if scroll_rect_into_view(
                    &self.scroll_handle,
                    *rect,
                    is_first_card_row,
                    is_last_row,
                    28.0,
                ) {
                    self.pending_scroll_to_focus = false;
                    true
                } else {
                    false
                }
            }
        }
    }

    fn activate_game_item(
        &self,
        install_id: Option<InstallId>,
        game_id: String,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.gamepad_overlay_mode {
            if let Some(cb) = &self.on_game_selected {
                cb(install_id, game_id, window, cx);
            }
            return;
        }

        NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
            nav.show_game_stage();
        });
        if let Some(iid) = install_id {
            let b = Arc::clone(&self.backend);
            cx.spawn(async move |_cx| {
                let _ = b.select_install(&iid).await;
            })
            .detach();
        } else {
            self.library.update(cx, |lib, cx| {
                lib.select_catalog_game(game_id);
                cx.notify();
            });
        }
    }

    /// Handles gamepad navigation, scrolling, confirmation, and search-edit exit for the Library overlay.
    ///
    /// When a game card is confirmed in `gamepad_overlay_mode`, the selection is returned in
    /// [`LibraryGamepadOutcome::selected_game`] instead of invoking `on_game_selected` re-entrantly,
    /// so the caller (`GamepadShell`) can handle the transition after releasing its `LibraryView` lease.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> LibraryGamepadOutcome {
        if cmd == GamepadCommand::Back && self.is_capturing_back(window, cx) {
            self.search_edit_state.exit();
            window.blur(cx);
            crate::play_ui_sfx(cx, UiSfxKind::Back);
            cx.notify();
            return LibraryGamepadOutcome::handled();
        }

        if self.is_capturing_back(window, cx) {
            return LibraryGamepadOutcome::handled();
        }

        match cmd {
            GamepadCommand::Navigate(dir) => {
                let items = self.filtered_items(cx);
                let has_query = !self.search_input.read(cx).text().trim().is_empty();
                let effective_cols = if self.active_layout(cx) == LibraryLayoutMode::Grid {
                    self.last_grid_cols
                } else {
                    1
                };
                let rows = build_library_focus_rows(items.len(), effective_cols, has_query);
                let next = step_library_focus_2d(&rows, self.focused_target, dir);
                if next != self.focused_target {
                    self.focused_target = next;
                    crate::play_ui_sfx(cx, UiSfxKind::Move);
                    if let Some(target) = next {
                        self.pending_scroll_to_focus = true;
                        let _ = self.ensure_focused_visible(target, &rows);
                    }
                    cx.notify();
                }
                LibraryGamepadOutcome::handled()
            }
            GamepadCommand::Confirm => match self.focused_target {
                Some(LibraryFocusTarget::AddLocalGame) => {
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    crate::popups::open_add_local_game_or_gate(
                        &self.navigation,
                        &self.session,
                        cx,
                    );
                    LibraryGamepadOutcome::handled()
                }
                Some(LibraryFocusTarget::SearchInput) => {
                    crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                    self.search_edit_state.enter();
                    self.search_input.focus_handle(cx).focus(window, cx);
                    cx.notify();
                    LibraryGamepadOutcome::handled()
                }
                Some(LibraryFocusTarget::Filter(filter)) => {
                    crate::play_ui_sfx(cx, UiSfxKind::Move);
                    self.active_filter = filter;
                    self.clamp_focus_to_current_items(cx);
                    cx.notify();
                    LibraryGamepadOutcome::handled()
                }
                Some(LibraryFocusTarget::Layout(mode)) => {
                    crate::play_ui_sfx(cx, UiSfxKind::Move);
                    self.set_layout_mode(mode, cx);
                    LibraryGamepadOutcome::handled()
                }
                Some(LibraryFocusTarget::ClearSearch) => {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    self.search_input.update(cx, |input, cx| {
                        input.set_text("", cx);
                    });
                    self.clamp_focus_to_current_items(cx);
                    cx.notify();
                    LibraryGamepadOutcome::handled()
                }
                Some(LibraryFocusTarget::Card(idx)) => {
                    let items = self.filtered_items(cx);
                    if let Some(item) = items.get(idx) {
                        if self.gamepad_overlay_mode {
                            return LibraryGamepadOutcome::selected(
                                item.install_id.clone(),
                                item.game_id.clone(),
                            );
                        }
                        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                        self.activate_game_item(
                            item.install_id.clone(),
                            item.game_id.clone(),
                            window,
                            cx,
                        );
                    }
                    LibraryGamepadOutcome::handled()
                }
                None => LibraryGamepadOutcome::unhandled(),
            },
            GamepadCommand::ScrollY(delta) => {
                let step = cx.tokens().scale.gamepad_scroll_step();
                scroll_handle_by_gamepad(&self.scroll_handle, delta, step);
                cx.notify();
                LibraryGamepadOutcome::handled()
            }
            _ => LibraryGamepadOutcome::unhandled(),
        }
    }

    fn active_layout(&self, cx: &App) -> LibraryLayoutMode {
        self.session.read(cx).global_settings.library_layout
    }

    fn set_layout_mode(&mut self, mode: LibraryLayoutMode, cx: &mut Context<Self>) {
        if self.active_layout(cx) == mode {
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.global_settings.library_layout = mode;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let patch = GlobalSettingsPatch {
            library_layout: Some(mode),
            ..Default::default()
        };
        cx.background_executor()
            .spawn(async move {
                let _ = backend.update_global_settings(patch).await;
            })
            .detach();
        if self.focused_target.is_some() {
            self.clamp_focus_to_current_items(cx);
        }
        cx.notify();
    }

    fn resolve_item_extra(&self, item: &LibraryGridItem, cx: &App) -> (String, String, String) {
        let lib = self.library.read(cx);
        let details = item
            .install_id
            .as_deref()
            .and_then(|iid| lib.details.get(iid));
        let catalog = lib.catalog.iter().find(|g| g.id == item.game_id);

        let publisher = if item.is_local_game && catalog.is_none() {
            cx.tr("home.overview_local_game").to_string()
        } else {
            catalog
                .and_then(|g| g.overview.publisher.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("\u{2014}")
                .to_string()
        };

        let description = if item.is_local_game && catalog.is_none() {
            cx.tr("home.local_game_desc").to_string()
        } else {
            catalog
                .map(|g| g.description.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| cx.tr("home.default_managed_desc").to_string())
        };

        let size_bytes = if item.is_installed {
            details.map(|d| d.installed_size_bytes).unwrap_or(0)
        } else {
            catalog
                .map(|g| {
                    if g.download_size_bytes > 0 {
                        g.download_size_bytes
                    } else {
                        g.installed_size_bytes
                    }
                })
                .unwrap_or(0)
        };
        let size_label = if size_bytes > 0 {
            dolphin_app_state::format_gb(size_bytes)
        } else {
            "\u{2014}".to_string()
        };

        (publisher, description, size_label)
    }

    fn render_status_badge(item: &LibraryGridItem, t: &DesignTokens, cx: &App) -> AnyElement {
        let (status_label, status_bg, status_fg) = if item.is_local_game {
            (
                cx.tr("common.local"),
                t.colors.accent_primary,
                t.colors.text_on_accent,
            )
        } else if item.is_installed {
            (
                if item.version_label.trim().is_empty() {
                    cx.tr("common.installed")
                } else {
                    item.version_label.as_str()
                },
                t.colors.success,
                t.colors.text_on_accent,
            )
        } else {
            (
                cx.tr("library.filter_catalog"),
                t.colors.bg_surface_elevated,
                t.colors.text_on_accent,
            )
        };

        div()
            .px(t.scale.space_xs())
            .py(t.scale.pixels(2.0))
            .rounded(t.radius.sm)
            .bg(status_bg)
            .border_1()
            .border_color(t.colors.border_subtle)
            .text_size(t.typography.xs())
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(status_fg)
            .child(status_label.to_string())
            .into_any_element()
    }

    fn render_card(
        &self,
        index: usize,
        item: LibraryGridItem,
        card_height_px: f32,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = *cx.tokens();
        let card_height = gpui::Pixels::from(card_height_px);
        let border_w = if focused {
            t.scale.pixels(2.0)
        } else {
            t.scale.border_thin()
        };
        let inner_radius = inner_corner_radius(t.radius.lg, border_w);

        let bg_layer = match item
            .background_image_path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            Some(path) => {
                let image = if Path::new(path).is_absolute() {
                    img(PathBuf::from(path))
                } else {
                    img(path.to_string())
                };
                image
                    .size_full()
                    .rounded(inner_radius)
                    .object_fit(ObjectFit::Cover)
                    .grayscale(!item.is_installed)
                    .into_any_element()
            }
            None if item.is_local_game => img("backgrounds/setup-wall.jpg")
                .size_full()
                .rounded(inner_radius)
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size_full()
                .rounded(inner_radius)
                .bg(linear_gradient(
                    135.0,
                    linear_color_stop(t.colors.bg_surface_elevated, 0.0),
                    linear_color_stop(t.colors.bg_canvas, 1.0),
                ))
                .into_any_element(),
        };

        let status_badge = Self::render_status_badge(&item, &t, cx);

        let icon_badge = render_game_icon_badge_with_grayscale(
            item.icon_path.as_deref(),
            t.scale.control_height_md(),
            t.radius.md,
            t.scale.icon_md(),
            t.colors.bg_surface_elevated,
            !item.is_installed,
            &t,
        );

        let backend_click = Arc::clone(&self.backend);
        let lib_click = self.library.clone();
        let nav_click = self.navigation.clone();
        let overlay_mode = self.gamepad_overlay_mode;
        let on_game_selected = self.on_game_selected.clone();
        let install_id = item.install_id.clone();
        let game_id = item.game_id.clone();
        let bounds_map = Rc::clone(&self.focus_bounds);

        let mut card = div()
            .id(ElementId::Name(format!("library_card_{}", item.id).into()))
            .relative()
            .w_full()
            .h(card_height)
            .rounded(t.radius.lg)
            .overflow_hidden()
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
            .cursor_pointer()
            .hover(|s| s.border_color(t.colors.accent_primary));

        if focused {
            card = card.border_2().shadow(focus_glow_shadow(&t));
        }

        card.on_prepaint(move |info, _, _| {
            record_focus_bounds(&bounds_map, LibraryFocusTarget::Card(index), info.bounds);
        })
        .child(
            div()
                .absolute()
                .inset_0()
                .size_full()
                .rounded(inner_radius)
                .child(bg_layer),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .size_full()
                .rounded(inner_radius)
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(t.colors.transparent, 0.2),
                    linear_color_stop(t.colors.bg_canvas, 0.95),
                )),
        )
        .child(
            div()
                .relative()
                .size_full()
                .p(t.scale.space_md())
                .flex()
                .flex_col()
                .justify_between()
                .child(
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .child(status_badge),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_sm())
                        .child(icon_badge)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_size(t.typography.body())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(item.title),
                        ),
                ),
        )
        .on_click(move |_, window, cx| {
            if overlay_mode {
                if let Some(cb) = &on_game_selected {
                    cb(install_id.clone(), game_id.clone(), window, cx);
                }
                return;
            }
            crate::play_ui_sfx(cx, UiSfxKind::Confirm);
            NavigationEntity::update_and_notify(&nav_click, cx, |nav| {
                nav.show_game_stage();
            });
            if let Some(iid) = install_id.clone() {
                let b = Arc::clone(&backend_click);
                cx.spawn(async move |_cx| {
                    let _ = b.select_install(&iid).await;
                })
                .detach();
            } else {
                let gid = game_id.clone();
                lib_click.update(cx, |lib, cx| {
                    lib.select_catalog_game(gid);
                    cx.notify();
                });
            }
        })
    }

    fn render_table_row(
        &self,
        index: usize,
        item: LibraryGridItem,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *cx.tokens();
        let (publisher, _, size_label) = self.resolve_item_extra(&item, cx);
        let status_badge = Self::render_status_badge(&item, &t, cx);
        let icon_badge = render_game_icon_badge_with_grayscale(
            item.icon_path.as_deref(),
            t.scale.control_height_sm(),
            t.radius.sm,
            t.scale.icon_sm(),
            t.colors.bg_surface_elevated,
            !item.is_installed,
            &t,
        );

        let backend_click = Arc::clone(&self.backend);
        let lib_click = self.library.clone();
        let nav_click = self.navigation.clone();
        let overlay_mode = self.gamepad_overlay_mode;
        let on_game_selected = self.on_game_selected.clone();
        let install_id = item.install_id.clone();
        let game_id = item.game_id.clone();
        let bounds_map = Rc::clone(&self.focus_bounds);

        let mut row = div()
            .id(ElementId::Name(format!("library_table_row_{}", item.id).into()))
            .w_full()
            .px(t.scale.space_md())
            .py(t.scale.space_sm())
            .rounded(t.radius.md)
            .bg(if focused {
                t.colors.bg_surface_hover
            } else {
                t.colors.bg_surface.opacity(0.75)
            })
            .border_1()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
            .hover(|s| {
                s.bg(t.colors.bg_surface_hover)
                    .border_color(t.colors.accent_primary)
            })
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(t.scale.space_md());

        if focused {
            row = row.border_2().shadow(focus_glow_shadow(&t));
        }

        row.on_prepaint(move |info, _, _| {
            record_focus_bounds(&bounds_map, LibraryFocusTarget::Card(index), info.bounds);
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(t.scale.space_sm())
                .child(icon_badge)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(t.typography.body())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(item.title),
                ),
        )
        .child(
            div()
                .w(t.scale.pixels(180.0))
                .flex_shrink_0()
                .truncate()
                .text_size(t.typography.xs())
                .text_color(t.colors.text_secondary)
                .child(publisher),
        )
        .child(
            div()
                .w(t.scale.pixels(110.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(status_badge),
        )
        .child(
            div()
                .w(t.scale.pixels(96.0))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .text_size(t.typography.xs())
                .font_family(t.typography.font_mono)
                .text_color(t.colors.text_secondary)
                .child(size_label),
        )
        .on_click(move |_, window, cx| {
            if overlay_mode {
                if let Some(cb) = &on_game_selected {
                    cb(install_id.clone(), game_id.clone(), window, cx);
                }
                return;
            }
            crate::play_ui_sfx(cx, UiSfxKind::Confirm);
            NavigationEntity::update_and_notify(&nav_click, cx, |nav| {
                nav.show_game_stage();
            });
            if let Some(iid) = install_id.clone() {
                let b = Arc::clone(&backend_click);
                cx.spawn(async move |_cx| {
                    let _ = b.select_install(&iid).await;
                })
                .detach();
            } else {
                let gid = game_id.clone();
                lib_click.update(cx, |lib, cx| {
                    lib.select_catalog_game(gid);
                    cx.notify();
                });
            }
        })
        .into_any_element()
    }

    fn render_list_row(
        &self,
        index: usize,
        item: LibraryGridItem,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *cx.tokens();
        let (publisher, description, size_label) = self.resolve_item_extra(&item, cx);
        let status_badge = Self::render_status_badge(&item, &t, cx);
        let icon_badge = render_game_icon_badge_with_grayscale(
            item.icon_path.as_deref(),
            t.scale.hud_game_icon_size(),
            t.radius.md,
            t.scale.icon_md(),
            t.colors.bg_surface_elevated,
            !item.is_installed,
            &t,
        );

        let backend_click = Arc::clone(&self.backend);
        let lib_click = self.library.clone();
        let nav_click = self.navigation.clone();
        let overlay_mode = self.gamepad_overlay_mode;
        let on_game_selected = self.on_game_selected.clone();
        let install_id = item.install_id.clone();
        let game_id = item.game_id.clone();
        let bounds_map = Rc::clone(&self.focus_bounds);

        let mut row = div()
            .id(ElementId::Name(format!("library_list_row_{}", item.id).into()))
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.lg)
            .bg(if focused {
                t.colors.bg_surface_hover
            } else {
                t.colors.bg_surface.opacity(0.80)
            })
            .border_1()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
            .hover(|s| {
                s.bg(t.colors.bg_surface_hover)
                    .border_color(t.colors.accent_primary)
            })
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(t.scale.space_md());

        if focused {
            row = row.border_2().shadow(focus_glow_shadow(&t));
        }

        row.on_prepaint(move |info, _, _| {
            record_focus_bounds(&bounds_map, LibraryFocusTarget::Card(index), info.bounds);
        })
        .child(icon_badge)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .child(
                            div()
                                .truncate()
                                .text_size(t.typography.body())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(item.title),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child("\u{00b7}"),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child(publisher),
                        ),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(description),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .font_family(t.typography.font_mono)
                        .text_color(t.colors.text_secondary)
                        .child(size_label),
                )
                .child(status_badge),
        )
        .on_click(move |_, window, cx| {
            if overlay_mode {
                if let Some(cb) = &on_game_selected {
                    cb(install_id.clone(), game_id.clone(), window, cx);
                }
                return;
            }
            crate::play_ui_sfx(cx, UiSfxKind::Confirm);
            NavigationEntity::update_and_notify(&nav_click, cx, |nav| {
                nav.show_game_stage();
            });
            if let Some(iid) = install_id.clone() {
                let b = Arc::clone(&backend_click);
                cx.spawn(async move |_cx| {
                    let _ = b.select_install(&iid).await;
                })
                .detach();
            } else {
                let gid = game_id.clone();
                lib_click.update(cx, |lib, cx| {
                    lib.select_catalog_game(gid);
                    cx.notify();
                });
            }
        })
        .into_any_element()
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let viewport_w: f32 = window.viewport_size().width.into();
        let sidebar_w: f32 = if self.gamepad_overlay_mode {
            0.0
        } else {
            t.scale.sidebar_width().into()
        };
        let pad_x: f32 = t.scale.space_xl().into();
        let min_card_w: f32 = t.scale.pixels(268.0).into();
        let gap_px: f32 = t.scale.space_md().into();
        let (grid_cols, card_height_px) =
            compute_library_grid_layout(viewport_w, sidebar_w, pad_x, min_card_w, gap_px);
        self.last_grid_cols = grid_cols;

        let query = self.search_input.read(cx).text().to_string();
        let has_query = !query.trim().is_empty();
        let items = {
            let lib = self.library.read(cx);
            filter_library_items(&lib.installs, &lib.catalog, self.active_filter, &query)
        };

        let active_layout = self.active_layout(cx);
        let effective_cols = if active_layout == LibraryLayoutMode::Grid {
            grid_cols
        } else {
            1
        };

        if self.pending_scroll_to_focus {
            if let Some(target) = self.focused_target {
                let rows = build_library_focus_rows(items.len(), effective_cols, has_query);
                let _ = self.ensure_focused_visible(target, &rows);
            } else {
                self.pending_scroll_to_focus = false;
            }
        }
        self.focus_bounds.borrow_mut().clear();

        let show_focus = should_show_focus_ring(cx);

        let mut filter_pills = div().flex().items_center().gap(t.scale.space_xs());
        for (filter, filter_id, label_key) in FILTER_OPTIONS {
            let selected = self.active_filter == filter;
            let focused =
                show_focus && self.focused_target == Some(LibraryFocusTarget::Filter(filter));
            let bounds_map = Rc::clone(&self.focus_bounds);
            let mut pill = div()
                .id(ElementId::Name(format!("library_filter_{filter_id}").into()))
                .px(t.scale.space_md())
                .h(t.scale.control_height_sm())
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius.full)
                .border_1()
                .text_size(t.typography.xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .cursor_pointer()
                .child(cx.tr(label_key));

            if selected {
                pill = pill
                    .bg(t.colors.accent_soft)
                    .border_color(t.colors.accent_primary)
                    .text_color(t.colors.accent_primary);
            } else {
                pill = pill
                    .bg(t.colors.bg_surface)
                    .border_color(t.colors.border_subtle)
                    .text_color(t.colors.text_secondary)
                    .hover(|s| {
                        s.bg(t.colors.bg_surface_hover)
                            .border_color(t.colors.border_focus)
                    });
            }

            if focused {
                pill = pill
                    .bg(t.colors.bg_surface)
                    .border_2()
                    .border_color(t.colors.border_focus)
                    .shadow(focus_glow_shadow(&t));
            }

            pill = pill
                .on_prepaint(move |info, _, _| {
                    record_focus_bounds(&bounds_map, LibraryFocusTarget::Filter(filter), info.bounds);
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Move);
                    this.active_filter = filter;
                    if this.focused_target.is_some() {
                        this.clamp_focus_to_current_items(cx);
                    }
                    cx.notify();
                }));
            filter_pills = filter_pills.child(pill);
        }

        let nav_for_add = self.navigation.clone();
        let session_for_add = self.session.clone();
        let add_local_focused =
            show_focus && self.focused_target == Some(LibraryFocusTarget::AddLocalGame);
        let add_local_bounds = Rc::clone(&self.focus_bounds);
        let add_local_btn = Button::primary(cx.tr("library.add_local_game"))
            .id("library_add_local_game_btn")
            .size(ButtonSize::Md)
            .on_click(move |_, _, cx| {
                crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                crate::popups::open_add_local_game_or_gate(
                    &nav_for_add,
                    &session_for_add,
                    cx,
                );
            });
        let mut add_local_wrap = div()
            .id("library_add_local_game_wrap")
            .rounded(t.radius.md)
            .border_2()
            .border_color(if add_local_focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            })
            .on_prepaint(move |info, _, _| {
                record_focus_bounds(
                    &add_local_bounds,
                    LibraryFocusTarget::AddLocalGame,
                    info.bounds,
                );
            })
            .child(add_local_btn);
        if add_local_focused {
            add_local_wrap = add_local_wrap
                .bg(t.colors.bg_surface)
                .shadow(focus_glow_shadow(&t));
        }

        let search_focused =
            show_focus && self.focused_target == Some(LibraryFocusTarget::SearchInput);
        let search_bounds = Rc::clone(&self.focus_bounds);
        let mut search_wrap = div()
            .id("library_search_input_wrap")
            .w(t.scale.pixels(320.0))
            .max_w_full()
            .rounded(t.radius.md)
            .border_2()
            .border_color(if search_focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            })
            .on_prepaint(move |info, _, _| {
                record_focus_bounds(&search_bounds, LibraryFocusTarget::SearchInput, info.bounds);
            })
            .child(self.search_input.clone());
        if search_focused {
            search_wrap = search_wrap
                .bg(t.colors.bg_surface)
                .shadow(focus_glow_shadow(&t));
        }

        let mut layout_switcher = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xxs())
            .p(t.scale.pixels(2.0))
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface.opacity(0.85))
            .border_1()
            .border_color(t.colors.border_subtle);

        for (mode, label, icon_path) in LAYOUT_OPTIONS {
            let selected = active_layout == mode;
            let focused =
                show_focus && self.focused_target == Some(LibraryFocusTarget::Layout(mode));
            let bounds_map = Rc::clone(&self.focus_bounds);
            let mut btn = div()
                .id(ElementId::Name(format!("library_layout_{label}").into()))
                .size(t.scale.control_height_sm())
                .rounded(t.radius.sm)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .border_1()
                .border_color(if selected {
                    t.colors.accent_primary
                } else {
                    t.colors.transparent
                })
                .bg(if selected {
                    t.colors.accent_soft
                } else {
                    t.colors.transparent
                })
                .hover(|s| {
                    if selected {
                        s
                    } else {
                        s.bg(t.colors.bg_surface_hover)
                    }
                })
                .child(
                    svg()
                        .path(icon_path)
                        .size(t.scale.icon_sm())
                        .text_color(if selected {
                            t.colors.accent_primary
                        } else {
                            t.colors.text_secondary
                        }),
                );

            if focused {
                btn = btn
                    .bg(t.colors.bg_surface)
                    .border_2()
                    .border_color(t.colors.border_focus)
                    .shadow(focus_glow_shadow(&t));
            }

            btn = btn
                .on_prepaint(move |info, _, _| {
                    record_focus_bounds(&bounds_map, LibraryFocusTarget::Layout(mode), info.bounds);
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Move);
                    this.set_layout_mode(mode, cx);
                }));
            layout_switcher = layout_switcher.child(btn);
        }

        let right_controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.scale.space_md())
            .child(filter_pills)
            .child(layout_switcher);

        let header = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .text_size(t.typography.title())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child(cx.tr("library.title")),
                    )
                    .child(add_local_wrap),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(search_wrap)
                    .child(right_controls),
            );

        let content = if items.is_empty() {
            let trimmed = query.trim().to_string();
            let search_input = self.search_input.clone();
            let mut empty_box = div()
                .id("library_empty_state")
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(t.scale.space_md())
                .py(t.scale.space_xl());

            if !trimmed.is_empty() {
                let clear_focused =
                    show_focus && self.focused_target == Some(LibraryFocusTarget::ClearSearch);
                let clear_bounds = Rc::clone(&self.focus_bounds);
                let mut clear_wrap = div()
                    .id("library_clear_search_wrap")
                    .rounded(t.radius.md)
                    .border_2()
                    .border_color(if clear_focused {
                        t.colors.border_focus
                    } else {
                        t.colors.transparent
                    })
                    .on_prepaint(move |info, _, _| {
                        record_focus_bounds(
                            &clear_bounds,
                            LibraryFocusTarget::ClearSearch,
                            info.bounds,
                        );
                    })
                    .child(
                        Button::secondary(cx.tr("library.clear_search"))
                            .id("library_clear_search_btn")
                            .size(ButtonSize::Md)
                            .on_click(move |_, _, cx| {
                                crate::play_ui_sfx(cx, UiSfxKind::Back);
                                search_input.update(cx, |input, cx| {
                                    input.set_text("", cx);
                                });
                            }),
                    );
                if clear_focused {
                    clear_wrap = clear_wrap
                        .bg(t.colors.bg_surface)
                        .shadow(focus_glow_shadow(&t));
                }

                empty_box = empty_box
                    .child(
                        div()
                            .text_size(t.typography.body())
                            .text_color(t.colors.text_secondary)
                            .child(cx.tf("library.empty_search", &[("query", &trimmed)])),
                    )
                    .child(clear_wrap);
            } else {
                empty_box = empty_box.child(
                    div()
                        .text_size(t.typography.body())
                        .text_color(t.colors.text_secondary)
                        .child(cx.tr("library.empty_category")),
                );
            }
            empty_box.into_any_element()
        } else {
            let bottom_pad = if self.gamepad_overlay_mode {
                t.scale.space_xl() + t.scale.space_lg()
            } else {
                t.scale.space_xl()
            };
            match active_layout {
                LibraryLayoutMode::Grid => {
                    let mut grid = div()
                        .id("library_cards_grid")
                        .w_full()
                        .grid()
                        .grid_cols(grid_cols)
                        .gap(t.scale.space_md())
                        .pb(bottom_pad);
                    for (index, item) in items.into_iter().enumerate() {
                        let focused = show_focus
                            && self.focused_target == Some(LibraryFocusTarget::Card(index));
                        grid =
                            grid.child(self.render_card(index, item, card_height_px, focused, cx));
                    }
                    grid.into_any_element()
                }
                LibraryLayoutMode::Table => {
                    let table_header = div()
                        .w_full()
                        .px(t.scale.space_md())
                        .py(t.scale.space_xs())
                        .flex()
                        .items_center()
                        .gap(t.scale.space_md())
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_muted)
                        .child(div().flex_1().min_w_0().child(cx.tr("library.col_game")))
                        .child(div().w(t.scale.pixels(180.0)).flex_shrink_0().child(cx.tr("library.col_publisher")))
                        .child(div().w(t.scale.pixels(110.0)).flex_shrink_0().child(cx.tr("library.col_version")))
                        .child(
                            div()
                                .w(t.scale.pixels(96.0))
                                .flex_shrink_0()
                                .flex()
                                .justify_end()
                                .child(cx.tr("library.col_size")),
                        );

                    let mut table = div()
                        .id("library_cards_table")
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .pb(bottom_pad)
                        .child(table_header);
                    for (index, item) in items.into_iter().enumerate() {
                        let focused = show_focus
                            && self.focused_target == Some(LibraryFocusTarget::Card(index));
                        table = table.child(self.render_table_row(index, item, focused, cx));
                    }
                    table.into_any_element()
                }
                LibraryLayoutMode::List => {
                    let mut list = div()
                        .id("library_cards_list")
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_sm())
                        .pb(bottom_pad);
                    for (index, item) in items.into_iter().enumerate() {
                        let focused = show_focus
                            && self.focused_target == Some(LibraryFocusTarget::Card(index));
                        list = list.child(self.render_list_row(index, item, focused, cx));
                    }
                    list.into_any_element()
                }
            }
        };

        div()
            .id("library_view_root")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(t.colors.bg_canvas)
            // Layer 1: Setup screen wall background dimmed & blurred
            .child(
                img("backgrounds/setup-wall.jpg")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .backdrop_blur(t.scale.pixels(4.0))
                    .bg(t.colors.bg_canvas.opacity(0.18)),
            )
            // Layer 2: Foreground Library header & scrollable content
            .child(
                div()
                    .relative()
                    .size_full()
                    .pt(t.scale.control_height_lg() + t.scale.space_lg())
                    .px(t.scale.space_xl())
                    .pb(t.scale.space_lg())
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_lg())
                    .child(header)
                    .child(
                        div()
                            .id("library_view_scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .child(content),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use dolphin_gamepad::Direction;
    use dolphin_local_game::library_filter::LibraryFilter;

    use super::{
        LibraryFocusTarget, build_library_focus_rows, clamp_library_focus,
        compute_library_grid_layout, step_library_focus_2d,
    };

    #[test]
    fn compute_library_grid_layout_scales_columns_responsively_across_viewports() {
        let (cols_compact, h_compact) =
            compute_library_grid_layout(960.0, 64.0, 32.0, 268.0, 16.0);
        let (cols_medium, _) = compute_library_grid_layout(1024.0, 64.0, 32.0, 268.0, 16.0);
        let (cols_hd, _) = compute_library_grid_layout(1280.0, 64.0, 32.0, 268.0, 16.0);
        let (cols_fhd, h_fhd) = compute_library_grid_layout(1920.0, 64.0, 32.0, 268.0, 16.0);
        let (cols_qhd, _) = compute_library_grid_layout(2560.0, 64.0, 32.0, 268.0, 16.0);

        assert_eq!(cols_compact, 2);
        assert_eq!(cols_medium, 3);
        assert_eq!(cols_hd, 4);
        assert!(cols_fhd >= 6, "1080p fullscreen should fit at least 6 columns, got {cols_fhd}");
        assert!(cols_qhd >= 8, "1440p fullscreen should clamp cleanly at 8 columns, got {cols_qhd}");
        assert!(h_compact >= 140.0 && h_fhd >= 140.0);
    }

    #[test]
    fn library_focus_rows_include_header_filters_and_card_grid_rows() {
        let rows = build_library_focus_rows(5, 3, false);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], vec![LibraryFocusTarget::AddLocalGame]);
        assert_eq!(
            rows[1],
            vec![
                LibraryFocusTarget::SearchInput,
                LibraryFocusTarget::Filter(LibraryFilter::All),
                LibraryFocusTarget::Filter(LibraryFilter::Installed),
                LibraryFocusTarget::Filter(LibraryFilter::Local),
                LibraryFocusTarget::Filter(LibraryFilter::Catalog),
                LibraryFocusTarget::Layout(dolphin_domain::LibraryLayoutMode::Grid),
                LibraryFocusTarget::Layout(dolphin_domain::LibraryLayoutMode::Table),
                LibraryFocusTarget::Layout(dolphin_domain::LibraryLayoutMode::List),
            ]
        );
        assert_eq!(
            rows[2],
            vec![
                LibraryFocusTarget::Card(0),
                LibraryFocusTarget::Card(1),
                LibraryFocusTarget::Card(2),
            ]
        );
        assert_eq!(
            rows[3],
            vec![LibraryFocusTarget::Card(3), LibraryFocusTarget::Card(4)]
        );
    }

    #[test]
    fn library_focus_2d_navigation_moves_across_rows_and_clamps_columns() {
        let rows = build_library_focus_rows(5, 3, false);

        // Down from AddLocalGame -> SearchInput
        assert_eq!(
            step_library_focus_2d(&rows, Some(LibraryFocusTarget::AddLocalGame), Direction::Down),
            Some(LibraryFocusTarget::SearchInput)
        );
        // Right across filter row
        assert_eq!(
            step_library_focus_2d(&rows, Some(LibraryFocusTarget::SearchInput), Direction::Right),
            Some(LibraryFocusTarget::Filter(LibraryFilter::All))
        );
        // Down from rightmost filter (col 4) -> clamps to last col (col 2) of card row 0
        assert_eq!(
            step_library_focus_2d(
                &rows,
                Some(LibraryFocusTarget::Filter(LibraryFilter::Catalog)),
                Direction::Down
            ),
            Some(LibraryFocusTarget::Card(2))
        );
        // Down from Card(2) (col 2) -> clamps to Card(4) (col 1) in shorter bottom row
        assert_eq!(
            step_library_focus_2d(&rows, Some(LibraryFocusTarget::Card(2)), Direction::Down),
            Some(LibraryFocusTarget::Card(4))
        );
        // Up from Card(4) (col 1) -> Card(1)
        assert_eq!(
            step_library_focus_2d(&rows, Some(LibraryFocusTarget::Card(4)), Direction::Up),
            Some(LibraryFocusTarget::Card(1))
        );
    }

    #[test]
    fn library_focus_empty_state_with_query_exposes_clear_search_row() {
        let rows_with_query = build_library_focus_rows(0, 3, true);
        assert_eq!(rows_with_query.len(), 3);
        assert_eq!(rows_with_query[2], vec![LibraryFocusTarget::ClearSearch]);

        let rows_without_query = build_library_focus_rows(0, 3, false);
        assert_eq!(rows_without_query.len(), 2);
    }

    #[test]
    fn library_focus_clamps_out_of_bounds_card_index_on_filter_change() {
        // Card(5) when only 2 cards remain -> clamps to Card(1)
        assert_eq!(
            clamp_library_focus(Some(LibraryFocusTarget::Card(5)), 2, false),
            Some(LibraryFocusTarget::Card(1))
        );
        // Card(0) when 0 cards remain with query -> ClearSearch
        assert_eq!(
            clamp_library_focus(Some(LibraryFocusTarget::Card(0)), 0, true),
            Some(LibraryFocusTarget::ClearSearch)
        );
        // Card(0) when 0 cards remain without query -> SearchInput
        assert_eq!(
            clamp_library_focus(Some(LibraryFocusTarget::Card(0)), 0, false),
            Some(LibraryFocusTarget::SearchInput)
        );
        // ClearSearch when query cleared -> SearchInput
        assert_eq!(
            clamp_library_focus(Some(LibraryFocusTarget::ClearSearch), 3, false),
            Some(LibraryFocusTarget::SearchInput)
        );
    }
}
