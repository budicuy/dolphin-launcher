//! Shared UI gamepad primitives: input mode state, pointer jitter threshold,
//! two-stage text edit state, scroll/index helpers, and contextual hint builder.

use gpui::{App, Bounds, Global, Pixels, Point, ScrollHandle};
use dolphin_components::focus::{
    FocusCommand, FocusDirection, FocusEngine, ScopeLayer, init_focus_engine,
};
use dolphin_components::{GamepadGlyph, GamepadHint};
use dolphin_gamepad::{Direction, GamepadCommand, InputMode};

/// Converts a `dolphin-gamepad` cardinal direction into a `dolphin-components` [`FocusDirection`].
pub const fn to_focus_direction(dir: Direction) -> FocusDirection {
    match dir {
        Direction::Up => FocusDirection::Up,
        Direction::Down => FocusDirection::Down,
        Direction::Left => FocusDirection::Left,
        Direction::Right => FocusDirection::Right,
    }
}

/// Converts a `dolphin-gamepad` command into a [`FocusCommand`] handled by [`FocusEngine`].
/// Global shortcut commands (`Submit`, `CheckUpdate`, `OpenSettings`, `OpenContextMenu`) and
/// raw stick scroll (`ScrollY`) return `None` because the shell handles them separately.
pub const fn to_focus_command(cmd: GamepadCommand) -> Option<FocusCommand> {
    match cmd {
        GamepadCommand::Navigate(dir) => Some(FocusCommand::Navigate(to_focus_direction(dir))),
        GamepadCommand::Confirm => Some(FocusCommand::Activate),
        GamepadCommand::Back => Some(FocusCommand::Back),
        GamepadCommand::PrevTab => Some(FocusCommand::CycleTab(-1)),
        GamepadCommand::NextTab => Some(FocusCommand::CycleTab(1)),
        GamepadCommand::OpenSettings
        | GamepadCommand::CheckUpdate
        | GamepadCommand::OpenContextMenu
        | GamepadCommand::Submit
        | GamepadCommand::ScrollY(_) => None,
    }
}

/// Returns `true` when global single-key shortcuts (`Tab`, `D`, `N`, `L`) may fire.
/// Blocked whenever [`FocusEngine`] is capturing text/slider-grab or a modal/dialog/popup scope is open.
pub fn allow_global_shortcuts(cx: &App) -> bool {
    let Some(engine) = cx.try_global::<FocusEngine>() else {
        return true;
    };
    if engine.is_capturing_text_or_grab() {
        return false;
    }
    engine
        .top_scope_layer()
        .is_none_or(|layer| layer < ScopeLayer::Modal)
}

/// Forwards pointer motion to both [`FocusEngine`] and legacy [`GamepadInputMode`] during the
/// incremental migration phases so focus rings hide consistently after moving `>= threshold_px`.
pub fn note_unified_pointer_move(pos: Point<Pixels>, threshold_px: f32, cx: &mut App) -> bool {
    init_focus_engine(cx);
    let engine_changed = cx
        .global_mut::<FocusEngine>()
        .note_pointer_move(pos, threshold_px);

    let mut legacy_changed = false;
    if current_input_mode(cx) == InputMode::Gamepad {
        let last_pos = cx
            .try_global::<GamepadInputMode>()
            .and_then(|s| s.last_gamepad_pointer_pos);
        if last_pos.is_none() {
            set_input_mode(InputMode::Gamepad, Some(pos), cx);
        } else if should_switch_to_pointer(last_pos, pos, threshold_px) {
            legacy_changed = set_input_mode(InputMode::Pointer, None, cx);
        }
    }
    engine_changed || legacy_changed
}

/// Global input mode state tracking whether the user is navigating via pointer or gamepad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GamepadInputMode {
    pub mode: InputMode,
    pub last_gamepad_pointer_pos: Option<Point<Pixels>>,
    pub directional_focus_visible: bool,
}

impl Default for GamepadInputMode {
    fn default() -> Self {
        Self {
            mode: InputMode::Pointer,
            last_gamepad_pointer_pos: None,
            directional_focus_visible: false,
        }
    }
}

impl Global for GamepadInputMode {}

/// Registers `GamepadInputMode` as a GPUI global if not already present.
pub fn init_gamepad_input_mode(cx: &mut App) {
    if cx.try_global::<GamepadInputMode>().is_none() {
        cx.set_global(GamepadInputMode::default());
    }
}

/// Returns the active `InputMode`, defaulting to `InputMode::Pointer` when the global is absent.
pub fn current_input_mode(cx: &App) -> InputMode {
    cx.try_global::<GamepadInputMode>()
        .map(|state| state.mode)
        .unwrap_or(InputMode::Pointer)
}

/// Updates the global `InputMode` and optional pointer position, auto-initializing if needed.
/// Returns `true` if `mode` changed.
pub fn set_input_mode(
    mode: InputMode,
    pointer_pos: Option<Point<Pixels>>,
    cx: &mut App,
) -> bool {
    init_gamepad_input_mode(cx);
    let state = cx.global_mut::<GamepadInputMode>();
    let changed = state.mode != mode;
    state.mode = mode;
    state.last_gamepad_pointer_pos = pointer_pos;
    match mode {
        InputMode::Gamepad => state.directional_focus_visible = true,
        InputMode::Pointer => state.directional_focus_visible = false,
    }
    changed
}

/// Explicitly toggles directional focus ring visibility (e.g. for keyboard navigation).
/// Returns `true` if the visibility flag changed.
pub fn set_directional_focus_visible(visible: bool, cx: &mut App) -> bool {
    init_gamepad_input_mode(cx);
    let state = cx.global_mut::<GamepadInputMode>();
    let changed = state.directional_focus_visible != visible;
    state.directional_focus_visible = visible;
    changed
}

/// Returns `true` when focus rings should be rendered (gamepad mode or directional focus active).
pub fn should_show_focus_ring(cx: &App) -> bool {
    cx.try_global::<GamepadInputMode>()
        .map(|state| state.mode == InputMode::Gamepad || state.directional_focus_visible)
        .unwrap_or(false)
}

/// Returns `true` when pointer movement from `last_pos` to `next_pos` meets or exceeds `threshold_px`.
/// Returns `false` when `last_pos` is `None` so the first move after entering gamepad mode is ignored.
pub fn should_switch_to_pointer(
    last_pos: Option<Point<Pixels>>,
    next_pos: Point<Pixels>,
    threshold_px: f32,
) -> bool {
    let Some(last) = last_pos else {
        return false;
    };
    let dx = f32::from(next_pos.x) - f32::from(last.x);
    let dy = f32::from(next_pos.y) - f32::from(last.y);
    (dx * dx + dy * dy) >= (threshold_px * threshold_px)
}

/// Tracks whether a focused text input is currently capturing B-button / Back to exit editing
/// before closing the enclosing modal or panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TwoStageEditState {
    editing: bool,
}

impl TwoStageEditState {
    pub fn is_editing(&self) -> bool {
        self.editing
    }

    pub fn enter(&mut self) {
        self.editing = true;
    }

    pub fn exit(&mut self) -> bool {
        if self.editing {
            self.editing = false;
            true
        } else {
            false
        }
    }

    pub fn reset(&mut self) {
        self.editing = false;
    }
}

/// Scrolls a GPUI `ScrollHandle` vertically by `delta_y * step_px`, clamping within `[-max_offset.height, 0]`.
pub fn scroll_handle_by_gamepad(handle: &ScrollHandle, delta_y: i8, step_px: Pixels) {
    if delta_y == 0 {
        return;
    }
    let mut offset = handle.offset();
    let step = f32::from(step_px) * f32::from(delta_y);
    let max_y = f32::from(handle.max_offset().y);
    let next_y = if max_y > 0.0 {
        (f32::from(offset.y) - step).clamp(-max_y, 0.0)
    } else {
        0.0
    };
    offset.y = Pixels::from(next_y);
    handle.set_offset(offset);
}

pub use dolphin_components::tokens::focus_glow_shadow;

/// Pure calculation for the next vertical scroll offset `y` (in `[-max_y, 0.0]`) to keep
/// `rect` comfortably inside `[vp_top, vp_top + vp_h]`, snapping cleanly to top/bottom on first/last row.
#[allow(clippy::too_many_arguments)]
pub fn compute_scroll_offset_for_rect(
    cur_y: f32,
    max_y: f32,
    vp_top: f32,
    vp_h: f32,
    rect: FocusRect,
    is_first_row: bool,
    is_last_row: bool,
    margin_px: f32,
) -> Option<f32> {
    if vp_h <= 0.0 || max_y <= 0.0 {
        return None;
    }

    let target = if is_first_row {
        0.0
    } else if is_last_row && rect.bottom() > vp_top + vp_h - margin_px {
        -max_y
    } else {
        let effective_margin = margin_px.min((vp_h - rect.h).max(0.0) * 0.45);
        if rect.y < vp_top + effective_margin {
            (cur_y + (vp_top + effective_margin - rect.y)).clamp(-max_y, 0.0)
        } else if rect.bottom() > vp_top + vp_h - effective_margin {
            (cur_y - (rect.bottom() - (vp_top + vp_h - effective_margin))).clamp(-max_y, 0.0)
        } else {
            cur_y
        }
    };

    Some(target)
}

/// Scrolls `handle` vertically so `rect` stays comfortably inside the viewport.
/// Returns `false` when layout bounds are not yet painted so callers can defer scrolling.
pub fn scroll_rect_into_view(
    handle: &ScrollHandle,
    rect: FocusRect,
    is_first_row: bool,
    is_last_row: bool,
    margin_px: f32,
) -> bool {
    let vp = handle.bounds();
    let vp_top = f32::from(vp.origin.y);
    let vp_h = f32::from(vp.size.height);
    let max_y = f32::from(handle.max_offset().y);
    let cur_y = f32::from(handle.offset().y);

    match compute_scroll_offset_for_rect(
        cur_y,
        max_y,
        vp_top,
        vp_h,
        rect,
        is_first_row,
        is_last_row,
        margin_px,
    ) {
        Some(next_y) => {
            if (next_y - cur_y).abs() > 0.5 {
                let mut offset = handle.offset();
                offset.y = Pixels::from(next_y);
                handle.set_offset(offset);
            }
            true
        }
        None => false,
    }
}

/// Cycles an optional index over `0..len` with wrap-around, returning `None` when `len == 0`.
pub fn cycle_index(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let len_i = len as isize;
    let next = match current {
        None => {
            if delta >= 0 {
                0
            } else {
                len - 1
            }
        }
        Some(idx) => (idx as isize + delta).rem_euclid(len_i) as usize,
    };
    Some(next)
}

/// Surface context used to build contextual `GamepadHintBar` entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamepadHintContext<'a> {
    SetupScreen {
        editing_text: bool,
    },
    GlobalDrawer {
        editing_text: bool,
        has_inline_confirm: bool,
    },
    DialogOverlay,
    GameSettingsConfirm,
    GameSettings {
        editing_text: bool,
    },
    DownloadWizard {
        editing_text: bool,
    },
    ContextMenu,
    HomeStage {
        has_installed_game: bool,
        primary_label: &'a str,
    },
}

/// Builds contextual gamepad button hints for the given UI surface in English.
pub fn build_gamepad_hints(ctx: GamepadHintContext<'_>) -> Vec<GamepadHint> {
    build_gamepad_hints_for_locale(ctx, dolphin_i18n::AppLocale::EnUs)
}

/// Builds contextual gamepad button hints for the given UI surface and locale.
pub fn build_gamepad_hints_for_locale(
    ctx: GamepadHintContext<'_>,
    locale: dolphin_i18n::AppLocale,
) -> Vec<GamepadHint> {
    let t = |key: &str| dolphin_i18n::tr(locale, key);
    match ctx {
        GamepadHintContext::SetupScreen { editing_text } => {
            let back_label = if editing_text {
                t("nav.done_editing")
            } else {
                t("nav.back")
            };
            vec![
                GamepadHint::new(GamepadGlyph::DPad, t("nav.navigate")),
                GamepadHint::new(GamepadGlyph::ButtonA, t("nav.select")),
                GamepadHint::new(GamepadGlyph::ButtonB, back_label),
            ]
        }
        GamepadHintContext::GlobalDrawer {
            editing_text,
            has_inline_confirm,
        } => {
            let back_label = if has_inline_confirm {
                t("nav.cancel")
            } else if editing_text {
                t("nav.done_editing")
            } else {
                t("nav.close")
            };
            vec![
                GamepadHint::new(GamepadGlyph::DPad, t("nav.navigate")),
                GamepadHint::new(GamepadGlyph::Bumpers, t("nav.switch_tab")),
                GamepadHint::new(GamepadGlyph::ButtonA, t("nav.select")),
                GamepadHint::new(GamepadGlyph::ButtonB, back_label),
            ]
        }
        GamepadHintContext::DialogOverlay => vec![
            GamepadHint::new(GamepadGlyph::DPad, t("nav.navigate")),
            GamepadHint::new(GamepadGlyph::ButtonA, t("nav.confirm")),
            GamepadHint::new(GamepadGlyph::ButtonB, t("nav.cancel")),
        ],
        GamepadHintContext::GameSettingsConfirm => vec![
            GamepadHint::new(GamepadGlyph::DPad, t("nav.select")),
            GamepadHint::new(GamepadGlyph::ButtonA, t("nav.confirm")),
            GamepadHint::new(GamepadGlyph::ButtonB, t("nav.cancel")),
        ],
        GamepadHintContext::GameSettings { editing_text } => {
            let back_label = if editing_text {
                t("nav.done_editing")
            } else {
                t("nav.close")
            };
            vec![
                GamepadHint::new(GamepadGlyph::DPad, t("nav.navigate")),
                GamepadHint::new(GamepadGlyph::Bumpers, t("nav.switch_tab")),
                GamepadHint::new(GamepadGlyph::RightStick, t("nav.scroll")),
                GamepadHint::new(GamepadGlyph::ButtonA, t("nav.edit")),
                GamepadHint::new(GamepadGlyph::ButtonB, back_label),
            ]
        }
        GamepadHintContext::DownloadWizard { editing_text } => {
            let back_label = if editing_text {
                t("nav.done_editing")
            } else {
                t("nav.cancel")
            };
            vec![
                GamepadHint::new(GamepadGlyph::DPad, t("nav.navigate")),
                GamepadHint::new(GamepadGlyph::ButtonA, t("nav.select")),
                GamepadHint::new(GamepadGlyph::ButtonB, back_label),
            ]
        }
        GamepadHintContext::ContextMenu => vec![
            GamepadHint::new(GamepadGlyph::DPad, t("nav.navigate")),
            GamepadHint::new(GamepadGlyph::ButtonA, t("nav.select")),
            GamepadHint::new(GamepadGlyph::ButtonB, t("nav.close")),
        ],
        GamepadHintContext::HomeStage {
            has_installed_game,
            primary_label,
        } => {
            let mut hints = vec![
                GamepadHint::new(GamepadGlyph::DPad, t("nav.switch_game")),
                GamepadHint::new(GamepadGlyph::ButtonA, primary_label.to_string()),
            ];
            if has_installed_game {
                hints.push(GamepadHint::new(GamepadGlyph::ButtonX, t("nav.settings")));
                hints.push(GamepadHint::new(GamepadGlyph::ButtonY, t("nav.check_update")));
                hints.push(GamepadHint::new(GamepadGlyph::View, t("nav.actions")));
            }
            hints.push(GamepadHint::new(GamepadGlyph::Bumpers, t("nav.drawers")));
            hints
        }
    }
}

/// Screen-space or synthesized layout rectangle for 2D spatial focus navigation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl FocusRect {
    pub fn from_bounds(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            w: f32::from(bounds.size.width),
            h: f32::from(bounds.size.height),
        }
    }

    pub fn center_x(&self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn center_y(&self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

pub type FocusBoundsMap<K> = std::rc::Rc<std::cell::RefCell<std::collections::HashMap<K, FocusRect>>>;

pub fn new_focus_bounds_map<K>() -> FocusBoundsMap<K> {
    std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashMap::new()))
}

pub fn record_focus_bounds<K: Eq + std::hash::Hash>(
    map: &FocusBoundsMap<K>,
    key: K,
    bounds: Bounds<Pixels>,
) {
    map.borrow_mut().insert(key, FocusRect::from_bounds(bounds));
}

/// Synthesizes fallback 2D rectangles from logical rows (`y = r * 100`, `h = 60`, `w = 1000 / cols`).
pub fn synthesize_grid_rects<K: Eq + std::hash::Hash + Clone>(
    rows: &[Vec<K>],
) -> std::collections::HashMap<K, FocusRect> {
    let mut rects = std::collections::HashMap::new();
    for (r, row) in rows.iter().enumerate() {
        let n = row.len();
        if n == 0 {
            continue;
        }
        let col_w = 1000.0 / n as f32;
        let y = r as f32 * 100.0;
        for (c, key) in row.iter().enumerate() {
            rects.insert(
                key.clone(),
                FocusRect {
                    x: c as f32 * col_w,
                    y,
                    w: col_w,
                    h: 60.0,
                },
            );
        }
    }
    rects
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpatialNavResult<K> {
    Moved(K),
    Stayed,
    Boundary(Direction),
}

fn interval_distance(a_start: f32, a_end: f32, b_start: f32, b_end: f32) -> f32 {
    if a_end < b_start {
        b_start - a_end
    } else if b_end < a_start {
        a_start - b_end
    } else {
        0.0
    }
}

/// Console/W3C-style 2D spatial focus navigation across logical rows and optional live bounds.
pub fn navigate_spatial_2d<K: Eq + std::hash::Hash + Clone>(
    current: Option<&K>,
    rows: &[Vec<K>],
    live_bounds: &std::collections::HashMap<K, FocusRect>,
    dir: Direction,
) -> SpatialNavResult<K> {
    let valid_targets: Vec<K> = rows.iter().flat_map(|row| row.iter().cloned()).collect();
    if valid_targets.is_empty() {
        return SpatialNavResult::Stayed;
    }

    let Some(cur_key) = current.filter(|k| valid_targets.contains(k)) else {
        let initial = match dir {
            Direction::Up | Direction::Left => valid_targets.last().expect("non-empty"),
            Direction::Down | Direction::Right => valid_targets.first().expect("non-empty"),
        };
        return SpatialNavResult::Moved(initial.clone());
    };

    let use_live = live_bounds.contains_key(cur_key)
        && valid_targets
            .iter()
            .filter(|k| live_bounds.contains_key(*k))
            .count()
            >= 2;

    let synthesized;
    let rects = if use_live {
        live_bounds
    } else {
        synthesized = synthesize_grid_rects(rows);
        &synthesized
    };

    let Some(cur) = rects.get(cur_key) else {
        return SpatialNavResult::Stayed;
    };

    let mut best: Option<(f32, &K)> = None;
    for cand_key in &valid_targets {
        if cand_key == cur_key {
            continue;
        }
        let Some(cand) = rects.get(cand_key) else {
            continue;
        };

        let score = match dir {
            Direction::Up => {
                if cand.center_y() >= cur.center_y() - 2.0 {
                    continue;
                }
                let primary = (cur.y - cand.bottom()).max(0.0)
                    + (cur.center_y() - cand.center_y()) * 0.01;
                let ortho = interval_distance(cur.x, cur.right(), cand.x, cand.right());
                let center_tie = (cand.center_x() - cur.center_x()).abs();
                primary + ortho * 2.5 + center_tie * 0.05
            }
            Direction::Down => {
                if cand.center_y() <= cur.center_y() + 2.0 {
                    continue;
                }
                let primary = (cand.y - cur.bottom()).max(0.0)
                    + (cand.center_y() - cur.center_y()) * 0.01;
                let ortho = interval_distance(cur.x, cur.right(), cand.x, cand.right());
                let center_tie = (cand.center_x() - cur.center_x()).abs();
                primary + ortho * 2.5 + center_tie * 0.05
            }
            Direction::Left => {
                let vertical_overlap =
                    cand.y < cur.bottom() - 2.0 && cand.bottom() > cur.y + 2.0;
                if !vertical_overlap || cand.center_x() >= cur.center_x() - 2.0 {
                    continue;
                }
                let primary = (cur.x - cand.right()).max(0.0)
                    + (cur.center_x() - cand.center_x()) * 0.01;
                let ortho = interval_distance(cur.y, cur.bottom(), cand.y, cand.bottom());
                let center_tie = (cand.center_y() - cur.center_y()).abs();
                primary + ortho * 2.5 + center_tie * 0.05
            }
            Direction::Right => {
                let vertical_overlap =
                    cand.y < cur.bottom() - 2.0 && cand.bottom() > cur.y + 2.0;
                if !vertical_overlap || cand.center_x() <= cur.center_x() + 2.0 {
                    continue;
                }
                let primary = (cand.x - cur.right()).max(0.0)
                    + (cand.center_x() - cur.center_x()) * 0.01;
                let ortho = interval_distance(cur.y, cur.bottom(), cand.y, cand.bottom());
                let center_tie = (cand.center_y() - cur.center_y()).abs();
                primary + ortho * 2.5 + center_tie * 0.05
            }
        };

        if best.is_none_or(|(best_score, _)| score < best_score) {
            best = Some((score, cand_key));
        }
    }

    match best {
        Some((_, next_key)) => SpatialNavResult::Moved(next_key.clone()),
        None => SpatialNavResult::Boundary(dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;

    #[test]
    fn pointer_move_threshold_ignores_micro_jitter_under_8px_and_switches_at_8px() {
        let origin = point(Pixels::from(100.0), Pixels::from(200.0));
        assert!(!should_switch_to_pointer(None, origin, 8.0));
        assert!(!should_switch_to_pointer(
            Some(origin),
            point(Pixels::from(105.0), Pixels::from(205.0)),
            8.0
        ));
        assert!(should_switch_to_pointer(
            Some(origin),
            point(Pixels::from(108.0), Pixels::from(200.0)),
            8.0
        ));
        assert!(should_switch_to_pointer(
            Some(origin),
            point(Pixels::from(106.0), Pixels::from(206.0)),
            8.0
        ));
    }

    #[test]
    fn two_stage_edit_state_exits_editing_before_closing() {
        let mut state = TwoStageEditState::default();
        assert!(!state.is_editing());
        assert!(!state.exit());

        state.enter();
        assert!(state.is_editing());
        assert!(state.exit());
        assert!(!state.is_editing());
        assert!(!state.exit());

        state.enter();
        state.reset();
        assert!(!state.is_editing());
    }

    #[test]
    fn cycle_index_wraps_forward_and_backward_and_handles_empty() {
        assert_eq!(cycle_index(None, 0, 1), None);
        assert_eq!(cycle_index(Some(0), 0, -1), None);
        assert_eq!(cycle_index(None, 3, 1), Some(0));
        assert_eq!(cycle_index(None, 3, -1), Some(2));
        assert_eq!(cycle_index(Some(0), 3, 1), Some(1));
        assert_eq!(cycle_index(Some(2), 3, 1), Some(0));
        assert_eq!(cycle_index(Some(0), 3, -1), Some(2));
    }

    #[test]
    fn build_gamepad_hints_matches_each_surface_context() {
        let home_installed = build_gamepad_hints(GamepadHintContext::HomeStage {
            has_installed_game: true,
            primary_label: "Play",
        });
        assert!(
            home_installed
                .iter()
                .any(|h| h.glyph == GamepadGlyph::ButtonA && h.label == "Play")
        );
        assert!(home_installed.iter().any(|h| h.glyph == GamepadGlyph::ButtonX));
        assert!(
            home_installed
                .iter()
                .any(|h| h.glyph == GamepadGlyph::Bumpers && h.label == "Drawers")
        );

        let home_catalog = build_gamepad_hints(GamepadHintContext::HomeStage {
            has_installed_game: false,
            primary_label: "Install",
        });
        assert!(
            home_catalog
                .iter()
                .any(|h| h.glyph == GamepadGlyph::ButtonA && h.label == "Install")
        );
        assert!(!home_catalog.iter().any(|h| h.glyph == GamepadGlyph::ButtonX));

        let gs_normal = build_gamepad_hints(GamepadHintContext::GameSettings {
            editing_text: false,
        });
        assert!(
            gs_normal
                .iter()
                .any(|h| h.glyph == GamepadGlyph::ButtonB && h.label == "Close")
        );

        let gs_editing = build_gamepad_hints(GamepadHintContext::GameSettings {
            editing_text: true,
        });
        assert!(
            gs_editing
                .iter()
                .any(|h| h.glyph == GamepadGlyph::ButtonB && h.label == "Done Editing")
        );

        let gs_confirm = build_gamepad_hints(GamepadHintContext::GameSettingsConfirm);
        assert!(gs_confirm.iter().any(|h| h.glyph == GamepadGlyph::ButtonA));
        assert!(gs_confirm.iter().any(|h| h.glyph == GamepadGlyph::ButtonB));

        let drawer_confirm = build_gamepad_hints(GamepadHintContext::GlobalDrawer {
            editing_text: false,
            has_inline_confirm: true,
        });
        assert!(
            drawer_confirm
                .iter()
                .any(|h| h.glyph == GamepadGlyph::ButtonB && h.label == "Cancel")
        );

        let drawer_editing = build_gamepad_hints(GamepadHintContext::GlobalDrawer {
            editing_text: true,
            has_inline_confirm: false,
        });
        assert!(
            drawer_editing
                .iter()
                .any(|h| h.glyph == GamepadGlyph::ButtonB && h.label == "Done Editing")
        );

        let drawer_default = build_gamepad_hints(GamepadHintContext::GlobalDrawer {
            editing_text: false,
            has_inline_confirm: false,
        });
        assert!(
            drawer_default
                .iter()
                .any(|h| h.glyph == GamepadGlyph::ButtonB && h.label == "Close")
        );

        let setup = build_gamepad_hints(GamepadHintContext::SetupScreen {
            editing_text: false,
        });
        assert!(!setup.is_empty());

        let dialog = build_gamepad_hints(GamepadHintContext::DialogOverlay);
        assert!(!dialog.is_empty());

        let menu = build_gamepad_hints(GamepadHintContext::ContextMenu);
        assert!(!menu.is_empty());
    }

    #[test]
    fn scroll_handle_by_gamepad_clamps_to_zero_when_not_scrollable() {
        let handle = ScrollHandle::new();
        scroll_handle_by_gamepad(&handle, 1, Pixels::from(40.0));
        assert_eq!(handle.offset().y, Pixels::ZERO);

        scroll_handle_by_gamepad(&handle, -1, Pixels::from(40.0));
        assert_eq!(handle.offset().y, Pixels::ZERO);
    }

    #[test]
    fn should_show_focus_ring_tracks_input_mode_and_directional_focus() {
        gpui_platform::headless().run(|cx: &mut App| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    init_gamepad_input_mode(cx);
                    assert!(!should_show_focus_ring(cx));

                    // Switching to Gamepad enables directional_focus_visible and shows focus ring
                    assert!(set_input_mode(InputMode::Gamepad, None, cx));
                    assert!(should_show_focus_ring(cx));

                    // Switching to Pointer clears directional_focus_visible and hides focus ring
                    assert!(set_input_mode(InputMode::Pointer, None, cx));
                    assert!(!should_show_focus_ring(cx));

                    // Keyboard directional navigation can show focus ring even in Pointer mode
                    assert!(set_directional_focus_visible(true, cx));
                    assert!(!set_directional_focus_visible(true, cx));
                    assert!(should_show_focus_ring(cx));

                    // Pointer activity resets directional_focus_visible
                    set_input_mode(InputMode::Pointer, None, cx);
                    assert!(!should_show_focus_ring(cx));

                    cx.quit();
                });
            })
            .detach();
        });
    }

    #[test]
    fn spatial_2d_multi_column_row_and_horizontal_boundaries() {
        // Row 0: [Swatch0, Swatch1, Swatch2, Swatch3]
        // Row 1: [Save]
        let rows = vec![vec![0, 1, 2, 3], vec![4]];
        let empty_bounds = std::collections::HashMap::new();

        // Entry from None
        assert_eq!(
            navigate_spatial_2d(None, &rows, &empty_bounds, Direction::Down),
            SpatialNavResult::Moved(0)
        );
        assert_eq!(
            navigate_spatial_2d(None, &rows, &empty_bounds, Direction::Up),
            SpatialNavResult::Moved(4)
        );

        // Move right across swatches, then hit Boundary(Right) without wrapping/jumping rows
        assert_eq!(
            navigate_spatial_2d(Some(&0), &rows, &empty_bounds, Direction::Right),
            SpatialNavResult::Moved(1)
        );
        assert_eq!(
            navigate_spatial_2d(Some(&3), &rows, &empty_bounds, Direction::Right),
            SpatialNavResult::Boundary(Direction::Right)
        );
        assert_eq!(
            navigate_spatial_2d(Some(&0), &rows, &empty_bounds, Direction::Left),
            SpatialNavResult::Boundary(Direction::Left)
        );

        // Single item on row 1 hits Left/Right boundaries instead of jumping to row 0
        assert_eq!(
            navigate_spatial_2d(Some(&4), &rows, &empty_bounds, Direction::Left),
            SpatialNavResult::Boundary(Direction::Left)
        );
        assert_eq!(
            navigate_spatial_2d(Some(&4), &rows, &empty_bounds, Direction::Right),
            SpatialNavResult::Boundary(Direction::Right)
        );

        // Up/Down boundaries at top and bottom edges
        assert_eq!(
            navigate_spatial_2d(Some(&1), &rows, &empty_bounds, Direction::Up),
            SpatialNavResult::Boundary(Direction::Up)
        );
        assert_eq!(
            navigate_spatial_2d(Some(&4), &rows, &empty_bounds, Direction::Down),
            SpatialNavResult::Boundary(Direction::Down)
        );
    }

    #[test]
    fn spatial_2d_wide_button_above_two_narrow_buttons() {
        // Row 0: [Wide]
        // Row 1: [LeftBtn, RightBtn]
        let rows = vec![vec!["wide"], vec!["left", "right"]];
        let empty_bounds = std::collections::HashMap::new();

        // Both LeftBtn and RightBtn go Up to Wide
        assert_eq!(
            navigate_spatial_2d(Some(&"left"), &rows, &empty_bounds, Direction::Up),
            SpatialNavResult::Moved("wide")
        );
        assert_eq!(
            navigate_spatial_2d(Some(&"right"), &rows, &empty_bounds, Direction::Up),
            SpatialNavResult::Moved("wide")
        );

        // Live bounds override grid: Wide positioned on the right side prefers RightBtn
        let mut live = std::collections::HashMap::new();
        live.insert(
            "wide",
            FocusRect {
                x: 600.0,
                y: 0.0,
                w: 300.0,
                h: 50.0,
            },
        );
        live.insert(
            "left",
            FocusRect {
                x: 0.0,
                y: 100.0,
                w: 400.0,
                h: 50.0,
            },
        );
        live.insert(
            "right",
            FocusRect {
                x: 500.0,
                y: 100.0,
                w: 400.0,
                h: 50.0,
            },
        );
        assert_eq!(
            navigate_spatial_2d(Some(&"wide"), &rows, &live, Direction::Down),
            SpatialNavResult::Moved("right")
        );
    }

    #[test]
    fn focus_glow_shadow_returns_magenta_outer_glow() {
        let t = dolphin_components::tokens::DesignTokens::default();
        let shadows = focus_glow_shadow(&t);
        assert!(!shadows.is_empty());
        assert!(shadows[0].blur_radius > gpui::Pixels::ZERO);
    }

    #[test]
    fn compute_scroll_offset_for_rect_handles_scroll_snap_noop_and_unscrollable() {
        // Unscrollable or unpainted viewport returns None
        assert_eq!(
            compute_scroll_offset_for_rect(
                0.0,
                0.0,
                0.0,
                400.0,
                FocusRect {
                    x: 0.0,
                    y: 50.0,
                    w: 100.0,
                    h: 40.0,
                },
                false,
                false,
                24.0,
            ),
            None
        );
        assert_eq!(
            compute_scroll_offset_for_rect(
                0.0,
                300.0,
                0.0,
                0.0,
                FocusRect {
                    x: 0.0,
                    y: 50.0,
                    w: 100.0,
                    h: 40.0,
                },
                false,
                false,
                24.0,
            ),
            None
        );

        // First row snaps cleanly to 0.0
        assert_eq!(
            compute_scroll_offset_for_rect(
                -120.0,
                300.0,
                100.0,
                400.0,
                FocusRect {
                    x: 0.0,
                    y: 120.0,
                    w: 100.0,
                    h: 40.0,
                },
                true,
                false,
                24.0,
            ),
            Some(0.0)
        );

        // Last row below bottom margin snaps cleanly to -max_y
        assert_eq!(
            compute_scroll_offset_for_rect(
                -100.0,
                300.0,
                100.0,
                400.0,
                FocusRect {
                    x: 0.0,
                    y: 460.0,
                    w: 100.0,
                    h: 40.0,
                },
                false,
                true,
                24.0,
            ),
            Some(-300.0)
        );

        // Element below viewport scrolls down
        assert_eq!(
            compute_scroll_offset_for_rect(
                -50.0,
                300.0,
                100.0,
                400.0,
                FocusRect {
                    x: 0.0,
                    y: 470.0,
                    w: 100.0,
                    h: 40.0,
                },
                false,
                false,
                24.0,
            ),
            Some(-84.0)
        );

        // Element above viewport scrolls up
        assert_eq!(
            compute_scroll_offset_for_rect(
                -150.0,
                300.0,
                100.0,
                400.0,
                FocusRect {
                    x: 0.0,
                    y: 90.0,
                    w: 100.0,
                    h: 40.0,
                },
                false,
                false,
                24.0,
            ),
            Some(-116.0)
        );

        // Element comfortably in the middle is a no-op
        assert_eq!(
            compute_scroll_offset_for_rect(
                -100.0,
                300.0,
                100.0,
                400.0,
                FocusRect {
                    x: 0.0,
                    y: 250.0,
                    w: 100.0,
                    h: 40.0,
                },
                false,
                false,
                24.0,
            ),
            Some(-100.0)
        );
    }

    #[test]
    fn to_focus_command_maps_directions_confirm_back_and_bumpers() {
        use dolphin_components::focus::{FocusCommand, FocusDirection};
        use dolphin_gamepad::GamepadCommand;

        assert_eq!(
            to_focus_command(GamepadCommand::Navigate(Direction::Up)),
            Some(FocusCommand::Navigate(FocusDirection::Up))
        );
        assert_eq!(
            to_focus_command(GamepadCommand::Navigate(Direction::Down)),
            Some(FocusCommand::Navigate(FocusDirection::Down))
        );
        assert_eq!(
            to_focus_command(GamepadCommand::Navigate(Direction::Left)),
            Some(FocusCommand::Navigate(FocusDirection::Left))
        );
        assert_eq!(
            to_focus_command(GamepadCommand::Navigate(Direction::Right)),
            Some(FocusCommand::Navigate(FocusDirection::Right))
        );
        assert_eq!(
            to_focus_command(GamepadCommand::Confirm),
            Some(FocusCommand::Activate)
        );
        assert_eq!(
            to_focus_command(GamepadCommand::Back),
            Some(FocusCommand::Back)
        );
        assert_eq!(
            to_focus_command(GamepadCommand::PrevTab),
            Some(FocusCommand::CycleTab(-1))
        );
        assert_eq!(
            to_focus_command(GamepadCommand::NextTab),
            Some(FocusCommand::CycleTab(1))
        );
        assert_eq!(to_focus_command(GamepadCommand::ScrollY(1)), None);
        assert_eq!(to_focus_command(GamepadCommand::Submit), None);
    }

    #[test]
    fn global_shortcut_gate_blocks_single_keys_when_focus_engine_captures_text_or_grab() {
        use dolphin_components::focus::{
            FocusCommand, FocusEngine, FocusInputMode, FocusNodeCallbacks, FocusNodeId,
            FocusNodeSfx, FocusRect, FocusRole, FocusScopeId, ScopeLayer, engine::RegisteredNode,
            engine::ScopeConfig, init_focus_engine,
        };
        use gpui::{AppContext, QuitMode};

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    let window = cx.update(|cx| {
                        init_focus_engine(cx);
                        assert!(allow_global_shortcuts(cx));

                        cx.open_window(gpui::WindowOptions::default(), |_, cx| {
                            cx.new(|_| gpui::Empty)
                        })
                        .expect("open window")
                    });
                    cx.update(|cx| {
                        let engine = cx.global_mut::<FocusEngine>();
                        engine.begin_scope_prepaint(
                            FocusScopeId::from("lib"),
                            ScopeConfig {
                                layer: ScopeLayer::Overlay,
                                default_node: Some(FocusNodeId::from("search")),
                                on_dismiss: None,
                                on_cycle_tab: None,
                                popup_handler: None,
                            },
                        );
                        engine.register_node(RegisteredNode {
                            id: FocusNodeId::from("search"),
                            scope_id: FocusScopeId::from("lib"),
                            group_id: None,
                            rect: FocusRect::new(0.0, 0.0, 100.0, 32.0),
                            role: FocusRole::TextInput,
                            sfx: FocusNodeSfx::default(),
                            neighbors: Default::default(),
                            scroll_handle: None,
                            is_active_item: false,
                            enter_content_group: None,
                            callbacks: FocusNodeCallbacks::default(),
                        });
                        engine.end_scope_prepaint(&FocusScopeId::from("lib"));
                        assert!(allow_global_shortcuts(cx));

                        let _ = window.update(cx, |_, window, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Keyboard,
                                window,
                                cx,
                            );
                        });
                        assert!(!allow_global_shortcuts(cx));
                        cx.global_mut::<FocusEngine>().exit_text_edit(None);
                        assert!(allow_global_shortcuts(cx));

                        // Modal or Popup layer blocks global single-key shortcuts.
                        let engine = cx.global_mut::<FocusEngine>();
                        engine.begin_scope_prepaint(
                            FocusScopeId::from("modal"),
                            ScopeConfig {
                                layer: ScopeLayer::Modal,
                                default_node: None,
                                on_dismiss: None,
                                on_cycle_tab: None,
                                popup_handler: None,
                            },
                        );
                        engine.end_scope_prepaint(&FocusScopeId::from("modal"));
                        assert!(!allow_global_shortcuts(cx));
                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn pointer_move_syncs_focus_engine_and_legacy_input_mode_together() {
        use dolphin_components::focus::{FocusEngine, FocusInputMode, init_focus_engine};
        use gpui::QuitMode;

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        init_gamepad_input_mode(cx);
                        init_focus_engine(cx);
                        set_input_mode(InputMode::Gamepad, None, cx);
                        cx.global_mut::<FocusEngine>()
                            .set_input_mode(FocusInputMode::Gamepad);

                        // Anchor move + jitter under 8px keeps both modes visible.
                        assert!(!note_unified_pointer_move(
                            point(Pixels::from(100.0), Pixels::from(100.0)),
                            8.0,
                            cx
                        ));
                        assert!(!note_unified_pointer_move(
                            point(Pixels::from(104.0), Pixels::from(104.0)),
                            8.0,
                            cx
                        ));
                        assert!(should_show_focus_ring(cx));
                        assert!(cx.global::<FocusEngine>().should_show_focus_ring());

                        // Move >= 8px hides focus rings in both systems.
                        assert!(note_unified_pointer_move(
                            point(Pixels::from(110.0), Pixels::from(100.0)),
                            8.0,
                            cx
                        ));
                        assert!(!should_show_focus_ring(cx));
                        assert!(!cx.global::<FocusEngine>().should_show_focus_ring());
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
