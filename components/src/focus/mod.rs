//! Unified spatial focus types and pure 2D navigation solver for `dolphin-components`.
//!
//! This module intentionally avoids hardware or audio backend dependencies (`gilrs`,
//! `dolphin-gamepad`, `dolphin-ui-sfx`) so it remains fast and headlessly testable.

pub mod elements;
pub mod engine;
pub mod solver;

use std::rc::Rc;

use gpui::{App, Bounds, Pixels, SharedString, Window};

use crate::ComponentSfxEvent;

/// Stable identifier for a single focusable interactive node within a scope.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FocusNodeId(pub SharedString);

impl FocusNodeId {
    /// Creates a new [`FocusNodeId`] from any string-like identifier.
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self(id.into())
    }

    /// Returns the underlying string slice.
    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

impl From<&'static str> for FocusNodeId {
    fn from(value: &'static str) -> Self {
        Self(SharedString::from(value))
    }
}

impl From<String> for FocusNodeId {
    fn from(value: String) -> Self {
        Self(SharedString::from(value))
    }
}

impl From<SharedString> for FocusNodeId {
    fn from(value: SharedString) -> Self {
        Self(value)
    }
}

/// Stable identifier for a hierarchical focus scope (base screen, drawer, modal, popup, etc.).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FocusScopeId(pub SharedString);

impl FocusScopeId {
    /// Creates a new [`FocusScopeId`] from any string-like identifier.
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self(id.into())
    }

    /// Returns the underlying string slice.
    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

impl From<&'static str> for FocusScopeId {
    fn from(value: &'static str) -> Self {
        Self(SharedString::from(value))
    }
}

impl From<String> for FocusScopeId {
    fn from(value: String) -> Self {
        Self(SharedString::from(value))
    }
}

impl From<SharedString> for FocusScopeId {
    fn from(value: SharedString) -> Self {
        Self(value)
    }
}

/// Stable identifier for a logical focus group within a scope (e.g. rail vs content pane).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FocusGroupId(pub SharedString);

impl FocusGroupId {
    /// Creates a new [`FocusGroupId`] from any string-like identifier.
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self(id.into())
    }

    /// Returns the underlying string slice.
    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

impl From<&'static str> for FocusGroupId {
    fn from(value: &'static str) -> Self {
        Self(SharedString::from(value))
    }
}

impl From<String> for FocusGroupId {
    fn from(value: String) -> Self {
        Self(SharedString::from(value))
    }
}

impl From<SharedString> for FocusGroupId {
    fn from(value: SharedString) -> Self {
        Self(value)
    }
}

/// Z-ordered scope layer controlling focus trapping and `Back`/`Esc` priority.
/// Higher variants always trap input over lower variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScopeLayer {
    /// Base full-screen view (Setup, Classic Home Stage, Gamepad Home Carousel).
    Base = 1,
    /// Full-screen overlay above the base view (LibraryView, Gamepad DetailView).
    Overlay = 2,
    /// Side drawer (Settings, Downloads, Notifications).
    Drawer = 3,
    /// Modal dialog/wizard (GameSettingsModal, DownloadWizard, LocalRuntimeRequired, AddLocalGame).
    Modal = 4,
    /// Confirmation dialog or lightbox above modals/drawers.
    Dialog = 5,
    /// Floating dropdown or action menu popup above everything interactive.
    Popup = 6,
    /// Startup/transition video overlay capturing confirm/back to skip.
    VideoOverlay = 7,
}

/// Cardinal direction for 2D spatial focus movement and slider adjustment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FocusDirection {
    Up,
    Down,
    Left,
    Right,
}

/// Active input modality governing focus-ring visibility and glyph hints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusInputMode {
    /// Mouse pointer is active; directional focus rings are hidden.
    #[default]
    Pointer,
    /// Keyboard navigation is active; directional focus rings are visible.
    Keyboard,
    /// Gamepad navigation is active; directional focus rings and button hints are visible.
    Gamepad,
}

/// Semantic interactive role of a registered focus node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FocusRole {
    /// Standard button or clickable `ActionCard`.
    Action,
    /// Binary toggle switch.
    Toggle,
    /// Select dropdown trigger button.
    Dropdown,
    /// Context/action menu trigger button.
    MenuTrigger,
    /// Stepped slider with Option B Enter/A-to-grab interaction.
    Slider,
    /// Text/path/number input with two-stage edit capture.
    TextInput,
    /// Mutually exclusive radio selection item.
    Radio,
    /// Tab, filter pill, or sidebar category item.
    Tab,
}

/// Activation behavior for `TabItem` controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabActivationMode {
    /// Moving directional focus onto the tab activates it immediately.
    /// Pressing `Enter`/`A` on an already-active tab jumps into `enter_content_group`.
    #[default]
    ImmediateOnFocus,
    /// Focusing the tab only moves the focus ring; `Enter`/`A` or mouse click activates it.
    ConfirmToActivate,
}

/// Screen-space rectangle used by the pure 2D spatial focus solver.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl FocusRect {
    /// Constructs a [`FocusRect`] directly from coordinates and dimensions.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Converts GPUI window-space [`Bounds<Pixels>`] into a [`FocusRect`].
    pub fn from_bounds(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            w: f32::from(bounds.size.width),
            h: f32::from(bounds.size.height),
        }
    }

    /// Horizontal midpoint of the rectangle.
    pub fn center_x(&self) -> f32 {
        self.x + self.w * 0.5
    }

    /// Vertical midpoint of the rectangle.
    pub fn center_y(&self) -> f32 {
        self.y + self.h * 0.5
    }

    /// Right edge X coordinate.
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge Y coordinate.
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// Optional explicit directional neighbor overrides that take precedence over geometry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FocusNeighbors {
    pub up: Option<FocusNodeId>,
    pub down: Option<FocusNodeId>,
    pub left: Option<FocusNodeId>,
    pub right: Option<FocusNodeId>,
}

impl FocusNeighbors {
    /// Returns the explicit neighbor override for `dir`, if set.
    pub fn get(&self, dir: FocusDirection) -> Option<&FocusNodeId> {
        match dir {
            FocusDirection::Up => self.up.as_ref(),
            FocusDirection::Down => self.down.as_ref(),
            FocusDirection::Left => self.left.as_ref(),
            FocusDirection::Right => self.right.as_ref(),
        }
    }

    /// Sets the explicit neighbor override for `dir`.
    pub fn set(mut self, dir: FocusDirection, target: impl Into<FocusNodeId>) -> Self {
        let target = Some(target.into());
        match dir {
            FocusDirection::Up => self.up = target,
            FocusDirection::Down => self.down = target,
            FocusDirection::Left => self.left = target,
            FocusDirection::Right => self.right = target,
        }
        self
    }
}

/// Target selection policy when crossing from one [`FocusGroupId`] to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpilloverPolicy {
    /// Jump to the target group's last-focused node if still registered; otherwise pick nearest.
    #[default]
    LastFocusedOrNearest,
    /// Always pick the spatially nearest node inside the target group.
    NearestSpatial,
}

/// Cross-group navigation edge triggered when same-group search finds no candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpilloverRule {
    pub dir: FocusDirection,
    pub target_group: FocusGroupId,
    pub policy: SpilloverPolicy,
}

/// High-level command routed from keyboard or gamepad into [`FocusEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusCommand {
    /// Directional spatial navigation (or slider adjustment while grabbed).
    Navigate(FocusDirection),
    /// Primary confirmation (`Enter`, `Space`, or Gamepad `A`).
    Activate,
    /// Back/cancel/dismiss (`Escape` or Gamepad `B`).
    Back,
    /// Bumper/tab cycle (`-1` for previous tab, `+1` for next tab).
    CycleTab(i8),
}

/// Outcome returned by a virtual group handler or floating popup scope handler.
///
/// Handlers never emit SFX directly; [`FocusEngine`] emits the returned cue once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusHandlerOutcome {
    /// Command was not handled; allow default engine handling.
    Ignored,
    /// Command was handled silently (e.g., list boundary or absorbed axis).
    ConsumedSilent,
    /// Command was handled and should emit the specified semantic SFX once.
    Consumed(ComponentSfxEvent),
}

/// Result returned by [`FocusEngine::dispatch_command`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusDispatchResult {
    /// Whether the active scope consumed the command.
    pub handled: bool,
    /// The semantic sound emitted (if any).
    pub sfx: Option<ComponentSfxEvent>,
}

impl FocusDispatchResult {
    /// Unhandled command result.
    pub const IGNORED: Self = Self {
        handled: false,
        sfx: None,
    };

    /// Handled silently without emitting sound.
    pub const SILENT: Self = Self {
        handled: true,
        sfx: None,
    };

    /// Handled with a single semantic sound cue.
    pub const fn with_sfx(sfx: ComponentSfxEvent) -> Self {
        Self {
            handled: true,
            sfx: Some(sfx),
        }
    }
}

/// Semantic sound cues associated with a registered focus node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusNodeSfx {
    /// Sound emitted when directional focus moves onto this node (defaults to `Focus`).
    pub focus_enter: Option<ComponentSfxEvent>,
    /// Sound emitted when activating this node via pointer or keyboard/gamepad (defaults to `Confirm`).
    pub activate: Option<ComponentSfxEvent>,
    /// Sound emitted when releasing a grabbed slider via `Activate` (defaults to `Confirm`).
    pub release_grab: Option<ComponentSfxEvent>,
    /// Sound emitted when a pointer click hits an already-active node (usually `None`).
    pub pointer_reclick_active: Option<ComponentSfxEvent>,
}

impl Default for FocusNodeSfx {
    fn default() -> Self {
        Self {
            focus_enter: Some(ComponentSfxEvent::Focus),
            activate: Some(ComponentSfxEvent::Confirm),
            release_grab: Some(ComponentSfxEvent::Confirm),
            pointer_reclick_active: None,
        }
    }
}

/// Callback closure for silent node activation or focus-change notifications.
pub type FocusCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Callback closure for bumper/tab cycling (`delta = -1 | 1`).
pub type FocusCycleTabCallback = Rc<dyn Fn(i8, &mut Window, &mut App)>;

/// Callback closure for `SteppedSlider` adjustments (`delta = -1 | 1`).
/// Returns `true` only when the slider value actually changed.
pub type FocusAdjustCallback = Rc<dyn Fn(i8, &mut Window, &mut App) -> bool>;

/// Handler for virtual/topological groups such as the Gamepad Mode Home Carousel.
pub type FocusGroupHandler =
    Rc<dyn Fn(FocusCommand, &mut Window, &mut App) -> FocusHandlerOutcome>;

/// Handler for floating `ScopeLayer::Popup` scopes (`SelectDropdown`, `ActionMenu`).
pub type PopupScopeHandler =
    Rc<dyn Fn(FocusCommand, &mut Window, &mut App) -> FocusHandlerOutcome>;

/// Callbacks registered by an interactive primitive during prepaint.
///
/// All callbacks are invoked outside [`FocusEngine`] global borrows (via `window.defer`
/// where needed) and must NOT emit component SFX directly.
#[derive(Clone, Default)]
pub struct FocusNodeCallbacks {
    /// Invoked on primary activation (`Enter`/`Space`/`A`/pointer click).
    pub on_activate: Option<FocusCallback>,
    /// Invoked when directional focus enters this node (used by `ImmediateOnFocus` tabs and sidebar games).
    pub on_focus_change: Option<FocusCallback>,
    /// Invoked for `Left`/`Right` step adjustments while a slider is grabbed (Option B).
    pub on_adjust: Option<FocusAdjustCallback>,
    /// Invoked when entering two-stage edit mode on a `TextInput`.
    pub on_enter_edit: Option<FocusCallback>,
    /// Invoked when exiting two-stage edit mode on a `TextInput`.
    pub on_exit_edit: Option<FocusCallback>,
}

pub use elements::{FocusGroup, FocusNode, FocusScope, FocusScrollArea};
pub use engine::{
    FocusEngine, init_focus_engine, is_node_editing, is_node_grabbed, is_node_visually_focused,
    note_pointer_move, sync_pointer_focus,
};
pub use solver::{SolverNode, SolverResult, resolve_spatial_move, resolve_spatial_move_with_band};
