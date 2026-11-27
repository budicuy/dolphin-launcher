//! Shared UI gamepad primitives: input mode state, pointer jitter threshold,
//! two-stage text edit state, scroll/index helpers, and contextual hint builder.

use gpui::{App, Global, Pixels, Point, ScrollHandle};
use hyperx_components::{GamepadGlyph, GamepadHint};
use hyperx_gamepad::InputMode;

/// Global input mode state tracking whether the user is navigating via pointer or gamepad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GamepadInputMode {
    pub mode: InputMode,
    pub last_gamepad_pointer_pos: Option<Point<Pixels>>,
}

impl Default for GamepadInputMode {
    fn default() -> Self {
        Self {
            mode: InputMode::Pointer,
            last_gamepad_pointer_pos: None,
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
    changed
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
    DynamicIsland {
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

/// Builds contextual gamepad button hints for the given UI surface.
pub fn build_gamepad_hints(ctx: GamepadHintContext<'_>) -> Vec<GamepadHint> {
    match ctx {
        GamepadHintContext::SetupScreen { editing_text } => {
            let back_label = if editing_text {
                "Done Editing"
            } else {
                "Back"
            };
            vec![
                GamepadHint::new(GamepadGlyph::DPad, "Navigate"),
                GamepadHint::new(GamepadGlyph::ButtonA, "Select"),
                GamepadHint::new(GamepadGlyph::ButtonB, back_label),
            ]
        }
        GamepadHintContext::DynamicIsland {
            editing_text,
            has_inline_confirm,
        } => {
            let back_label = if has_inline_confirm {
                "Cancel"
            } else if editing_text {
                "Done Editing"
            } else {
                "Collapse"
            };
            vec![
                GamepadHint::new(GamepadGlyph::DPad, "Navigate"),
                GamepadHint::new(GamepadGlyph::Bumpers, "Switch Tab"),
                GamepadHint::new(GamepadGlyph::ButtonA, "Select"),
                GamepadHint::new(GamepadGlyph::ButtonB, back_label),
            ]
        }
        GamepadHintContext::DialogOverlay => vec![
            GamepadHint::new(GamepadGlyph::DPad, "Navigate"),
            GamepadHint::new(GamepadGlyph::ButtonA, "Confirm"),
            GamepadHint::new(GamepadGlyph::ButtonB, "Cancel"),
        ],
        GamepadHintContext::GameSettingsConfirm => vec![
            GamepadHint::new(GamepadGlyph::DPad, "Select"),
            GamepadHint::new(GamepadGlyph::ButtonA, "Confirm"),
            GamepadHint::new(GamepadGlyph::ButtonB, "Cancel"),
        ],
        GamepadHintContext::GameSettings { editing_text } => {
            let back_label = if editing_text {
                "Done Editing"
            } else {
                "Close"
            };
            vec![
                GamepadHint::new(GamepadGlyph::DPad, "Navigate"),
                GamepadHint::new(GamepadGlyph::Bumpers, "Switch Tab"),
                GamepadHint::new(GamepadGlyph::RightStick, "Scroll"),
                GamepadHint::new(GamepadGlyph::ButtonA, "Edit"),
                GamepadHint::new(GamepadGlyph::ButtonB, back_label),
            ]
        }
        GamepadHintContext::DownloadWizard { editing_text } => {
            let back_label = if editing_text {
                "Done Editing"
            } else {
                "Cancel"
            };
            vec![
                GamepadHint::new(GamepadGlyph::DPad, "Navigate"),
                GamepadHint::new(GamepadGlyph::ButtonA, "Select"),
                GamepadHint::new(GamepadGlyph::ButtonB, back_label),
            ]
        }
        GamepadHintContext::ContextMenu => vec![
            GamepadHint::new(GamepadGlyph::DPad, "Navigate"),
            GamepadHint::new(GamepadGlyph::ButtonA, "Select"),
            GamepadHint::new(GamepadGlyph::ButtonB, "Close"),
        ],
        GamepadHintContext::HomeStage {
            has_installed_game,
            primary_label,
        } => {
            let mut hints = vec![
                GamepadHint::new(GamepadGlyph::DPad, "Switch Game"),
                GamepadHint::new(GamepadGlyph::ButtonA, primary_label.to_string()),
            ];
            if has_installed_game {
                hints.push(GamepadHint::new(GamepadGlyph::ButtonX, "Settings"));
                hints.push(GamepadHint::new(GamepadGlyph::ButtonY, "Check Update"));
                hints.push(GamepadHint::new(GamepadGlyph::View, "Actions"));
            }
            hints.push(GamepadHint::new(GamepadGlyph::Bumpers, "Island"));
            hints
        }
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
                .any(|h| h.glyph == GamepadGlyph::Bumpers && h.label == "Island")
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

        let island_confirm = build_gamepad_hints(GamepadHintContext::DynamicIsland {
            editing_text: false,
            has_inline_confirm: true,
        });
        assert!(
            island_confirm
                .iter()
                .any(|h| h.glyph == GamepadGlyph::ButtonB && h.label == "Cancel")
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
}
