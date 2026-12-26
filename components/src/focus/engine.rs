//! Global [`FocusEngine`] state machine managing hierarchical focus scopes,
//! prepaint auto-registration, Option B slider grab, two-stage text editing,
//! group-level `Back` targets, mouse coexistence, and unified SFX dispatch.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::{App, Global, Pixels, Point, ScrollHandle, Window};

use crate::ComponentSfxEvent;

use super::solver::{SolverNode, SolverResult, resolve_spatial_move_with_band};
use super::{
    FocusCallback, FocusCommand, FocusCycleTabCallback, FocusDirection, FocusDispatchResult,
    FocusGroupHandler, FocusGroupId, FocusInputMode, FocusNeighbors, FocusNodeCallbacks,
    FocusNodeId, FocusNodeSfx, FocusRect, FocusRole, FocusScopeId, PopupScopeHandler, ScopeLayer,
    SpilloverRule,
};

const SLIDER_STEP_SFX_COOLDOWN: Duration = Duration::from_millis(65);
const DEFAULT_SCROLL_MARGIN_PX: f32 = 24.0;
const SAME_ROW_SCROLL_TOLERANCE_PX: f32 = 12.0;

/// Metadata describing a registered [`super::FocusScope`] during prepaint.
#[derive(Clone)]
pub struct ScopeConfig {
    pub layer: ScopeLayer,
    pub default_node: Option<FocusNodeId>,
    pub on_dismiss: Option<FocusCallback>,
    pub on_cycle_tab: Option<FocusCycleTabCallback>,
    pub popup_handler: Option<PopupScopeHandler>,
}

/// Metadata describing a registered [`super::FocusGroup`] during prepaint.
#[derive(Clone)]
pub struct GroupConfig {
    pub id: FocusGroupId,
    pub scroll_handle: Option<ScrollHandle>,
    pub spillovers: Vec<SpilloverRule>,
    pub back_target_group: Option<FocusGroupId>,
    pub virtual_handler: Option<FocusGroupHandler>,
}

/// Full runtime record of an enabled interactive control registered during prepaint.
#[derive(Clone)]
pub struct RegisteredNode {
    pub id: FocusNodeId,
    pub scope_id: FocusScopeId,
    pub group_id: Option<FocusGroupId>,
    pub rect: FocusRect,
    pub role: FocusRole,
    pub sfx: FocusNodeSfx,
    pub neighbors: FocusNeighbors,
    pub scroll_handle: Option<ScrollHandle>,
    /// Scroll offset (`offset().y`) observed when `rect` was registered during prepaint.
    /// Lets immediate pre-draw scrolling compensate for prior `set_offset` calls in the same frame.
    pub registered_scroll_y: f32,
    pub is_active_item: bool,
    pub enter_content_group: Option<FocusGroupId>,
    pub callbacks: FocusNodeCallbacks,
}

impl RegisteredNode {
    fn to_solver_node(&self) -> SolverNode {
        SolverNode {
            id: self.id.clone(),
            group_id: self.group_id.clone(),
            rect: self.rect,
            neighbors: self.neighbors.clone(),
        }
    }
}

struct ScopeState {
    layer: ScopeLayer,
    push_seq: u64,
    default_node: Option<FocusNodeId>,
    on_dismiss: Option<FocusCallback>,
    on_cycle_tab: Option<FocusCycleTabCallback>,
    popup_handler: Option<PopupScopeHandler>,
    return_target: Option<(FocusScopeId, FocusNodeId)>,
    nodes: Vec<RegisteredNode>,
    groups: HashMap<FocusGroupId, GroupConfig>,
    active_node: Option<FocusNodeId>,
    grabbed_node: Option<FocusNodeId>,
    editing_node: Option<FocusNodeId>,
    group_last_focus: HashMap<FocusGroupId, FocusNodeId>,
    last_active_group: Option<FocusGroupId>,
    last_active_rect: Option<FocusRect>,
    sticky_x: Option<f32>,
}

impl ScopeState {
    fn new(config: ScopeConfig, push_seq: u64) -> Self {
        Self {
            layer: config.layer,
            push_seq,
            default_node: config.default_node,
            on_dismiss: config.on_dismiss,
            on_cycle_tab: config.on_cycle_tab,
            popup_handler: config.popup_handler,
            return_target: None,
            nodes: Vec::new(),
            groups: HashMap::new(),
            active_node: None,
            grabbed_node: None,
            editing_node: None,
            group_last_focus: HashMap::new(),
            last_active_group: None,
            last_active_rect: None,
            sticky_x: None,
        }
    }

    fn find_node(&self, id: &FocusNodeId) -> Option<&RegisteredNode> {
        self.nodes.iter().find(|n| &n.id == id)
    }

    fn set_active(&mut self, node: &RegisteredNode) {
        self.active_node = Some(node.id.clone());
        self.last_active_group = node.group_id.clone();
        self.last_active_rect = Some(node.rect);
        if let Some(ref gid) = node.group_id {
            self.group_last_focus.insert(gid.clone(), node.id.clone());
        }
    }

    fn repair_active(&mut self) {
        if let Some(ref cur_id) = self.active_node
            && let Some(node) = self.find_node(cur_id).cloned()
        {
            self.set_active(&node);
            return;
        }

        // When repairing a previously focused node (not initial mount), stay in the
        // same group if it still has surviving nodes so disabling/unmounting a row in
        // `settings.content` never teleports focus back to the rail. If the entire
        // group unmounted (e.g., switching wizard steps), fall back to `default_node` first.
        if let Some(prev_rect) = self.last_active_rect {
            if let Some(ref gid) = self.last_active_group {
                if let Some(last_id) = self.group_last_focus.get(gid)
                    && let Some(node) = self.find_node(last_id).cloned()
                {
                    self.set_active(&node);
                    return;
                }
                if let Some(nearest_in_group) = self
                    .nodes
                    .iter()
                    .filter(|n| n.group_id.as_ref() == Some(gid))
                    .min_by(|a, b| {
                        dist_sq(prev_rect, a.rect).total_cmp(&dist_sq(prev_rect, b.rect))
                    })
                    .cloned()
                {
                    self.set_active(&nearest_in_group);
                    return;
                }
            } else if let Some(nearest) = self
                .nodes
                .iter()
                .min_by(|a, b| dist_sq(prev_rect, a.rect).total_cmp(&dist_sq(prev_rect, b.rect)))
                .cloned()
            {
                self.set_active(&nearest);
                return;
            }
        }

        if let Some(ref def_id) = self.default_node
            && let Some(node) = self.find_node(def_id).cloned()
        {
            self.set_active(&node);
            return;
        }

        if let Some(first) = self.nodes.first().cloned() {
            self.set_active(&first);
        } else {
            self.active_node = None;
        }
    }

    fn spillover_map(&self) -> HashMap<FocusGroupId, Vec<SpilloverRule>> {
        self.groups
            .iter()
            .filter(|(_, g)| !g.spillovers.is_empty())
            .map(|(id, g)| (id.clone(), g.spillovers.clone()))
            .collect()
    }

    fn pick_group_target(&self, group_id: &FocusGroupId) -> Option<RegisteredNode> {
        let group_nodes: Vec<&RegisteredNode> = self
            .nodes
            .iter()
            .filter(|n| n.group_id.as_ref() == Some(group_id))
            .collect();
        if group_nodes.is_empty() {
            return None;
        }
        if let Some(last_id) = self.group_last_focus.get(group_id)
            && let Some(found) = group_nodes.iter().find(|n| &n.id == last_id)
        {
            return Some((*found).clone());
        }
        Some(group_nodes[0].clone())
    }
}

fn dist_sq(a: FocusRect, b: FocusRect) -> f32 {
    let dx = a.center_x() - b.center_x();
    let dy = a.center_y() - b.center_y();
    dx * dx + dy * dy
}

fn pointer_exceeded_threshold(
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

/// Centralized focus engine stored in GPUI global state.
#[derive(Default)]
pub struct FocusEngine {
    input_mode: FocusInputMode,
    last_gamepad_pointer_pos: Option<Point<Pixels>>,
    scopes: HashMap<FocusScopeId, ScopeState>,
    next_push_seq: u64,
    seen_scopes_this_frame: HashSet<FocusScopeId>,
    popup_text_filter_scopes: HashSet<FocusScopeId>,
    frame_finalize_scheduled: bool,
    suppress_depth: usize,
    prepaint_scope_stack: Vec<FocusScopeId>,
    prepaint_group_stack: Vec<(FocusScopeId, GroupConfig)>,
    prepaint_scroll_stack: Vec<(FocusScopeId, ScrollHandle)>,
    current_frame_nodes: HashMap<FocusScopeId, Vec<RegisteredNode>>,
    current_frame_groups: HashMap<FocusScopeId, HashMap<FocusGroupId, GroupConfig>>,
    pending_scroll: Option<(FocusScopeId, FocusNodeId)>,
    last_slider_sfx_at: Option<Instant>,
}

impl Global for FocusEngine {}

impl FocusEngine {
    /// Creates a fresh [`FocusEngine`] in pointer mode.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the active input modality.
    pub fn input_mode(&self) -> FocusInputMode {
        self.input_mode
    }

    /// Returns `true` when directional focus rings should be rendered.
    pub fn should_show_focus_ring(&self) -> bool {
        self.input_mode != FocusInputMode::Pointer
    }

    /// Updates pointer position and switches to [`FocusInputMode::Pointer`] once movement
    /// meets or exceeds `threshold_px`. Returns `true` if focus-ring visibility changed.
    pub fn note_pointer_move(&mut self, pos: Point<Pixels>, threshold_px: f32) -> bool {
        if self.input_mode == FocusInputMode::Pointer {
            self.last_gamepad_pointer_pos = Some(pos);
            return false;
        }
        if self.last_gamepad_pointer_pos.is_none() {
            // Ignore the first move after entering keyboard/gamepad mode so cursor rest jitter
            // does not immediately dismiss focus rings.
            self.last_gamepad_pointer_pos = Some(pos);
            return false;
        }
        if pointer_exceeded_threshold(self.last_gamepad_pointer_pos, pos, threshold_px) {
            self.input_mode = FocusInputMode::Pointer;
            self.last_gamepad_pointer_pos = Some(pos);
            return true;
        }
        false
    }

    /// Sets the active input mode explicitly without clearing `active_node`.
    pub fn set_input_mode(&mut self, mode: FocusInputMode) -> bool {
        let changed = self.input_mode != mode;
        self.input_mode = mode;
        if mode != FocusInputMode::Pointer {
            self.last_gamepad_pointer_pos = None;
        }
        changed
    }

    /// Returns `true` when `node_id` is the active node in the topmost scope.
    pub fn is_active(&self, scope_id: &FocusScopeId, node_id: &FocusNodeId) -> bool {
        self.top_scope_id() == Some(scope_id)
            && self
                .scopes
                .get(scope_id)
                .and_then(|s| s.active_node.as_ref())
                == Some(node_id)
    }

    /// Returns `true` when `node_id` should render a visible focus ring.
    pub fn is_visually_focused(&self, scope_id: &FocusScopeId, node_id: &FocusNodeId) -> bool {
        self.should_show_focus_ring() && self.is_active(scope_id, node_id)
    }

    /// Returns `true` when `node_id` is the active node in the topmost scope and rings are visible.
    pub fn is_node_visually_focused(&self, node_id: &FocusNodeId) -> bool {
        if !self.should_show_focus_ring() {
            return false;
        }
        let Some(top_id) = self.top_scope_id() else {
            return false;
        };
        self.scopes
            .get(top_id)
            .and_then(|s| s.active_node.as_ref())
            == Some(node_id)
    }

    /// Returns `true` when `node_id` is currently grabbed in Option B slider mode.
    pub fn is_grabbed(&self, node_id: &FocusNodeId) -> bool {
        self.top_scope_id()
            .and_then(|id| self.scopes.get(id))
            .and_then(|s| s.grabbed_node.as_ref())
            == Some(node_id)
    }

    /// Returns `true` when `node_id` is currently capturing text input.
    pub fn is_editing(&self, node_id: &FocusNodeId) -> bool {
        self.scopes
            .values()
            .any(|s| s.editing_node.as_ref() == Some(node_id))
    }

    /// Returns `true` when the topmost scope currently has an active `TextInput` edit session.
    pub fn is_capturing_text(&self) -> bool {
        self.top_scope_id()
            .and_then(|id| self.scopes.get(id))
            .is_some_and(|s| s.editing_node.is_some())
    }

    /// Returns `true` when text editing or Option B slider grab is active on the topmost scope.
    pub fn is_capturing_text_or_grab(&self) -> bool {
        self.top_scope_id()
            .and_then(|id| self.scopes.get(id))
            .is_some_and(|s| s.editing_node.is_some() || s.grabbed_node.is_some())
    }

    /// Returns `true` if at least one [`super::FocusScope`] is currently mounted.
    pub fn has_active_scope(&self) -> bool {
        !self.scopes.is_empty()
    }

    /// Returns the ID of the topmost mounted scope by [`ScopeLayer`] priority.
    pub fn top_scope_id(&self) -> Option<&FocusScopeId> {
        self.scopes
            .iter()
            .max_by_key(|(_, state)| (state.layer, state.push_seq))
            .map(|(id, _)| id)
    }

    /// Returns the [`ScopeLayer`] of the topmost mounted scope.
    pub fn top_scope_layer(&self) -> Option<ScopeLayer> {
        self.top_scope_id()
            .and_then(|id| self.scopes.get(id))
            .map(|s| s.layer)
    }

    /// Returns the active node ID of `scope_id`, if mounted.
    pub fn active_node(&self, scope_id: &FocusScopeId) -> Option<&FocusNodeId> {
        self.scopes
            .get(scope_id)
            .and_then(|s| s.active_node.as_ref())
    }

    /// Returns all currently registered nodes for `scope_id`.
    pub fn scope_nodes(&self, scope_id: &FocusScopeId) -> &[RegisteredNode] {
        self.scopes
            .get(scope_id)
            .map(|s| s.nodes.as_slice())
            .unwrap_or(&[])
    }

    /// Begins prepaint registration for a [`super::FocusScope`].
    ///
    /// Returns `true` when the caller should schedule a deferred [`Self::prune_unmounted_scopes`]
    /// call via `window.defer` after all deferred popups finish prepainting.
    pub fn begin_scope_prepaint(&mut self, scope_id: FocusScopeId, config: ScopeConfig) -> bool {
        let should_schedule = !self.frame_finalize_scheduled;
        if should_schedule {
            self.frame_finalize_scheduled = true;
        }
        self.seen_scopes_this_frame.insert(scope_id.clone());

        if let Some(existing) = self.scopes.get_mut(&scope_id) {
            existing.layer = config.layer;
            existing.default_node = config.default_node;
            existing.on_dismiss = config.on_dismiss;
            existing.on_cycle_tab = config.on_cycle_tab;
            existing.popup_handler = config.popup_handler;
        } else {
            let return_target = self.top_scope_id().cloned().and_then(|prev_id| {
                let prev = self.scopes.get(&prev_id)?;
                if config.layer > prev.layer {
                    let active = prev.active_node.clone()?;
                    Some((prev_id, active))
                } else {
                    None
                }
            });
            self.next_push_seq += 1;
            let mut state = ScopeState::new(config, self.next_push_seq);
            state.return_target = return_target;
            self.scopes.insert(scope_id.clone(), state);
        }

        self.prepaint_scope_stack.push(scope_id.clone());
        self.current_frame_nodes.insert(scope_id.clone(), Vec::new());
        self.current_frame_groups
            .insert(scope_id, HashMap::new());
        should_schedule
    }

    /// Returns `true` when a deferred [`Self::prune_unmounted_scopes`] pass is pending.
    pub fn needs_frame_prune(&self) -> bool {
        self.frame_finalize_scheduled
    }

    /// Pushes an ambient registration-suppression guard so closing subtrees keep painting
    /// without registering descendant groups or nodes into enclosing scopes.
    pub fn push_suppress(&mut self) {
        self.suppress_depth += 1;
    }

    /// Pops an ambient registration-suppression guard started by [`Self::push_suppress`].
    pub fn pop_suppress(&mut self) {
        self.suppress_depth = self.suppress_depth.saturating_sub(1);
    }

    /// Marks whether `scope_id` (when topmost `ScopeLayer::Popup`) accepts `Space` for text filtering.
    pub fn set_popup_text_filter(&mut self, scope_id: FocusScopeId, active: bool) {
        if active {
            self.popup_text_filter_scopes.insert(scope_id);
        } else {
            self.popup_text_filter_scopes.remove(&scope_id);
        }
    }

    /// Returns `true` when the topmost scope is a `Popup` whose text filter currently accepts `Space`.
    pub fn top_popup_accepts_text_filter(&self) -> bool {
        let Some(top_id) = self.top_scope_id() else {
            return false;
        };
        self.scopes
            .get(top_id)
            .is_some_and(|s| s.layer == ScopeLayer::Popup)
            && self.popup_text_filter_scopes.contains(top_id)
    }

    /// Pushes a [`super::FocusGroup`] context onto the transient prepaint stack.
    pub fn push_group_prepaint(&mut self, group: GroupConfig) {
        if self.suppress_depth > 0 {
            return;
        }
        if let Some(scope_id) = self.prepaint_scope_stack.last().cloned() {
            self.current_frame_groups
                .entry(scope_id.clone())
                .or_default()
                .insert(group.id.clone(), group.clone());
            self.prepaint_group_stack.push((scope_id, group));
        }
    }

    /// Pops the current [`super::FocusGroup`] context from the transient prepaint stack.
    pub fn pop_group_prepaint(&mut self) {
        if self.suppress_depth > 0 {
            return;
        }
        if let Some(scope_id) = self.prepaint_scope_stack.last()
            && self
                .prepaint_group_stack
                .last()
                .is_some_and(|(owner, _)| owner == scope_id)
        {
            self.prepaint_group_stack.pop();
        }
    }

    /// Pushes a [`ScrollHandle`] from [`super::FocusScrollArea`] onto the transient prepaint stack,
    /// scoped strictly to the innermost active [`super::FocusScope`].
    pub fn push_scroll_prepaint(&mut self, handle: ScrollHandle) {
        if self.suppress_depth > 0 {
            return;
        }
        if let Some(scope_id) = self.prepaint_scope_stack.last().cloned() {
            self.prepaint_scroll_stack.push((scope_id, handle));
        }
    }

    /// Pops the current [`super::FocusScrollArea`] [`ScrollHandle`] from the transient prepaint stack.
    pub fn pop_scroll_prepaint(&mut self) {
        if self.suppress_depth > 0 {
            return;
        }
        if let Some(scope_id) = self.prepaint_scope_stack.last()
            && self
                .prepaint_scroll_stack
                .last()
                .is_some_and(|(owner, _)| owner == scope_id)
        {
            self.prepaint_scroll_stack.pop();
        }
    }

    /// Returns the ambient scope, group ID, and scroll handle at the top of the prepaint stack.
    /// Only entries owned by the innermost active scope are visible so nested dialog scopes never
    /// inherit an enclosing pane's group or scroll handle.
    pub fn ambient_prepaint_context(
        &self,
    ) -> Option<(FocusScopeId, Option<FocusGroupId>, Option<ScrollHandle>)> {
        if self.suppress_depth > 0 {
            return None;
        }
        let scope_id = self.prepaint_scope_stack.last()?.clone();
        let scoped_groups = self
            .prepaint_group_stack
            .iter()
            .rev()
            .take_while(|(owner, _)| owner == &scope_id);
        let mut group_id = None;
        let mut scroll_handle = self
            .prepaint_scroll_stack
            .iter()
            .rev()
            .take_while(|(owner, _)| owner == &scope_id)
            .next()
            .map(|(_, handle)| handle.clone());
        for (_, g) in scoped_groups {
            if group_id.is_none() {
                group_id = Some(g.id.clone());
            }
            if scroll_handle.is_none() {
                scroll_handle = g.scroll_handle.clone();
            }
            if group_id.is_some() && scroll_handle.is_some() {
                break;
            }
        }
        Some((scope_id, group_id, scroll_handle))
    }

    /// Registers an interactive node inside the currently prepainting scope and group.
    pub fn register_node(&mut self, node: RegisteredNode) {
        if self.suppress_depth > 0 {
            return;
        }
        self.current_frame_nodes
            .entry(node.scope_id.clone())
            .or_default()
            .push(node);
    }

    /// Completes prepaint registration for `scope_id`, pruning unmounted nodes, clearing stale
    /// grab/edit states, repairing focus, and scrolling the active node into view if requested.
    ///
    /// Returns `true` iff a deferred `pending_scroll` actually modified a `ScrollHandle` offset,
    /// signaling [`super::FocusScope::prepaint`] to schedule a post-prepaint `window.refresh()`.
    pub fn end_scope_prepaint(&mut self, scope_id: &FocusScopeId) -> bool {
        if self.prepaint_scope_stack.last() == Some(scope_id) {
            self.prepaint_scope_stack.pop();
        }
        let nodes = self.current_frame_nodes.remove(scope_id).unwrap_or_default();
        let groups = self
            .current_frame_groups
            .remove(scope_id)
            .unwrap_or_default();

        let mut scrolled = false;
        if let Some(scope) = self.scopes.get_mut(scope_id) {
            scope.nodes = nodes;
            scope.groups = groups;

            if scope
                .editing_node
                .as_ref()
                .is_some_and(|id| scope.find_node(id).is_none())
            {
                scope.editing_node = None;
            }
            if scope
                .grabbed_node
                .as_ref()
                .is_some_and(|id| scope.find_node(id).is_none())
            {
                scope.grabbed_node = None;
            }
            scope.repair_active();

            if let Some((ref target_scope, ref target_node)) = self.pending_scroll
                && target_scope == scope_id
            {
                if let Some(node) = scope.find_node(target_node)
                    && let Some(ref handle) = node.scroll_handle
                {
                    let (is_first, is_last) = vertical_row_extremes(&scope.nodes, node);
                    scrolled = scroll_rect_into_view(
                        handle,
                        node.rect,
                        is_first,
                        is_last,
                        DEFAULT_SCROLL_MARGIN_PX,
                    );
                }
                // Always clear pending_scroll once the target scope completes prepaint so
                // deferred refreshes cannot loop even when the node sits inside margins or
                // has no scroll handle.
                self.pending_scroll = None;
            }
        }
        scrolled
    }

    /// Immediately removes a closing scope (e.g. a popup dismissing) and restores its
    /// `return_target` on the underlying scope without waiting for the next deferred prune.
    pub fn unmount_scope(&mut self, scope_id: &FocusScopeId) {
        self.seen_scopes_this_frame.remove(scope_id);
        self.popup_text_filter_scopes.remove(scope_id);
        if let Some(removed) = self.scopes.remove(scope_id)
            && let Some((ret_scope_id, ret_node_id)) = removed.return_target
            && let Some(scope) = self.scopes.get_mut(&ret_scope_id)
            && let Some(node) = scope.find_node(&ret_node_id).cloned()
        {
            scope.set_active(&node);
        }
    }

    /// Prunes scopes that did not render in the latest frame and restores `return_focus`
    /// onto the underlying scope when a higher-layer scope unmounts.
    pub fn prune_unmounted_scopes(&mut self) {
        self.frame_finalize_scheduled = false;
        if self.prepaint_scope_stack.is_empty() {
            self.prepaint_scroll_stack.clear();
        }
        let stale_ids: Vec<FocusScopeId> = self
            .scopes
            .keys()
            .filter(|id| !self.seen_scopes_this_frame.contains(*id))
            .cloned()
            .collect();

        let mut restore_target: Option<(FocusScopeId, FocusNodeId)> = None;
        let mut highest_removed: Option<(ScopeLayer, u64)> = None;

        for id in stale_ids {
            self.popup_text_filter_scopes.remove(&id);
            if let Some(removed) = self.scopes.remove(&id) {
                let rank = (removed.layer, removed.push_seq);
                if highest_removed.is_none_or(|prev| rank > prev) {
                    highest_removed = Some(rank);
                    restore_target = removed.return_target;
                }
            }
        }

        if let Some((ret_scope_id, ret_node_id)) = restore_target
            && let Some(scope) = self.scopes.get_mut(&ret_scope_id)
            && let Some(node) = scope.find_node(&ret_node_id).cloned()
        {
            scope.set_active(&node);
        }

        self.seen_scopes_this_frame.clear();
    }

    /// Moves focus explicitly into `group_id` inside `scope_id`.
    pub fn focus_group(&mut self, scope_id: &FocusScopeId, group_id: &FocusGroupId) -> bool {
        let Some(scope) = self.scopes.get_mut(scope_id) else {
            return false;
        };
        let Some(target) = scope.pick_group_target(group_id) else {
            return false;
        };
        scope.set_active(&target);
        scope.sticky_x = None;
        self.pending_scroll = Some((scope_id.clone(), target.id));
        true
    }

    /// Moves focus directly to `node_id` inside `scope_id` without changing `input_mode`.
    pub fn set_active_node(&mut self, scope_id: &FocusScopeId, node_id: &FocusNodeId) -> bool {
        let Some(scope) = self.scopes.get_mut(scope_id) else {
            return false;
        };
        let Some(target) = scope.find_node(node_id).cloned() else {
            return false;
        };
        scope.set_active(&target);
        scope.sticky_x = None;
        self.pending_scroll = Some((scope_id.clone(), target.id));
        true
    }

    /// Explicitly marks `node_id` as currently editing text (e.g. after mouse click inside input).
    pub fn enter_text_edit(&mut self, node_id: &FocusNodeId) -> bool {
        for scope in self.scopes.values_mut() {
            if let Some(node) = scope.find_node(node_id).cloned() {
                scope.set_active(&node);
                scope.grabbed_node = None;
                scope.editing_node = Some(node.id);
                return true;
            }
        }
        false
    }

    /// Clears text edit state for `node_id` (or whichever node is editing if `None`).
    pub fn exit_text_edit(&mut self, node_id: Option<&FocusNodeId>) -> bool {
        let mut exited = false;
        for scope in self.scopes.values_mut() {
            let matches = match (scope.editing_node.as_ref(), node_id) {
                (Some(_), None) => true,
                (Some(active), Some(target)) => active == target,
                _ => false,
            };
            if matches {
                scope.editing_node = None;
                exited = true;
            }
        }
        exited
    }

    /// Synchronizes focus on pointer click without showing the focus ring and returns the
    /// matching [`RegisteredNode`] if registered in any mounted scope.
    pub fn sync_pointer_focus(&mut self, node_id: &FocusNodeId) -> Option<RegisteredNode> {
        self.input_mode = FocusInputMode::Pointer;
        self.last_gamepad_pointer_pos = None;

        // Prefer topmost scope when duplicate IDs ever occur across layers.
        let ordered_ids: Vec<FocusScopeId> = {
            let mut entries: Vec<_> = self
                .scopes
                .iter()
                .map(|(id, s)| (id.clone(), s.layer, s.push_seq))
                .collect();
            entries.sort_by_key(|(_, layer, seq)| std::cmp::Reverse((*layer, *seq)));
            entries.into_iter().map(|(id, _, _)| id).collect()
        };

        for scope_id in ordered_ids {
            if let Some(scope) = self.scopes.get_mut(&scope_id)
                && let Some(node) = scope.find_node(node_id).cloned()
            {
                if scope.editing_node.as_ref() != Some(&node.id) {
                    scope.editing_node = None;
                }
                if scope.grabbed_node.as_ref() != Some(&node.id) {
                    scope.grabbed_node = None;
                }
                scope.set_active(&node);
                scope.sticky_x = None;
                return Some(node);
            }
        }
        None
    }

    fn can_emit_slider_sfx(&mut self, now: Instant) -> bool {
        if self
            .last_slider_sfx_at
            .is_some_and(|prev| now.saturating_duration_since(prev) < SLIDER_STEP_SFX_COOLDOWN)
        {
            return false;
        }
        self.last_slider_sfx_at = Some(now);
        true
    }

    /// Synchronizes focus on pointer click, emits its single semantic SFX cue, and invokes
    /// `on_activate` via `window.defer` outside any global borrow.
    pub fn activate_from_pointer(
        node_id: FocusNodeId,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        init_focus_engine(cx);
        let Some(node) = cx.global_mut::<FocusEngine>().sync_pointer_focus(&node_id) else {
            return false;
        };

        let sfx = if node.is_active_item {
            node.sfx.pointer_reclick_active
        } else {
            node.sfx.activate
        };
        if let Some(event) = sfx {
            crate::emit_component_sfx(cx, event);
        }
        if let Some(cb) = node.callbacks.on_activate {
            window.defer(cx, move |window, cx| cb(window, cx));
        }
        window.refresh();
        true
    }

    /// Dispatches a keyboard or gamepad [`FocusCommand`] to the topmost active scope.
    ///
    /// All callbacks run via `window.defer` after releasing the [`FocusEngine`] borrow so
    /// re-entrant GPUI entity updates cannot panic.
    pub fn dispatch_command(
        cmd: FocusCommand,
        input_mode: FocusInputMode,
        window: &mut Window,
        cx: &mut App,
    ) -> FocusDispatchResult {
        init_focus_engine(cx);
        let (top_id, popup_handler) = {
            let engine = cx.global_mut::<FocusEngine>();
            engine.set_input_mode(input_mode);
            let Some(top_id) = engine.top_scope_id().cloned() else {
                return FocusDispatchResult::IGNORED;
            };
            let popup_handler = engine.scopes.get(&top_id).and_then(|s| s.popup_handler.clone());
            (top_id, popup_handler)
        };

        if let Some(handler) = popup_handler {
            match handler(cmd, window, cx) {
                super::FocusHandlerOutcome::Consumed(sfx) => {
                    crate::emit_component_sfx(cx, sfx);
                    window.refresh();
                    return FocusDispatchResult::with_sfx(sfx);
                }
                super::FocusHandlerOutcome::ConsumedSilent => {
                    window.refresh();
                    return FocusDispatchResult::SILENT;
                }
                super::FocusHandlerOutcome::Ignored => {}
            }
        }

        // Check active two-stage text edit mode first.
        let editing_exit_cb = {
            let engine = cx.global_mut::<FocusEngine>();
            let scope = engine.scopes.get_mut(&top_id);
            if let Some(scope) = scope
                && let Some(edit_id) = scope.editing_node.clone()
            {
                if cmd == FocusCommand::Back {
                    let exit_cb = scope
                        .find_node(&edit_id)
                        .and_then(|n| n.callbacks.on_exit_edit.clone());
                    scope.editing_node = None;
                    Some(exit_cb)
                } else {
                    return FocusDispatchResult::IGNORED;
                }
            } else {
                None
            }
        };
        if let Some(exit_cb) = editing_exit_cb {
            crate::emit_component_sfx(cx, ComponentSfxEvent::Back);
            if let Some(cb) = exit_cb {
                window.defer(cx, move |window, cx| cb(window, cx));
            }
            window.refresh();
            return FocusDispatchResult::with_sfx(ComponentSfxEvent::Back);
        }

        // Check active Option B slider grab mode.
        let grab_state = {
            let engine = cx.global::<FocusEngine>();
            engine
                .scopes
                .get(&top_id)
                .and_then(|s| {
                    let gid = s.grabbed_node.as_ref()?;
                    s.find_node(gid).cloned()
                })
        };
        if let Some(grab_node) = grab_state {
            return Self::dispatch_grabbed_slider(&top_id, grab_node, cmd, window, cx);
        }

        match cmd {
            FocusCommand::CycleTab(delta) => {
                let cycle_cb = cx
                    .global::<FocusEngine>()
                    .scopes
                    .get(&top_id)
                    .and_then(|s| s.on_cycle_tab.clone());
                if let Some(cb) = cycle_cb {
                    crate::emit_component_sfx(cx, ComponentSfxEvent::Move);
                    window.defer(cx, move |window, cx| cb(delta, window, cx));
                    window.refresh();
                    FocusDispatchResult::with_sfx(ComponentSfxEvent::Move)
                } else {
                    FocusDispatchResult::IGNORED
                }
            }
            FocusCommand::Back => Self::dispatch_back(&top_id, window, cx),
            FocusCommand::Activate => Self::dispatch_activate(&top_id, window, cx),
            FocusCommand::Navigate(dir) => Self::dispatch_navigate(&top_id, dir, window, cx),
        }
    }

    fn dispatch_grabbed_slider(
        top_id: &FocusScopeId,
        grab_node: RegisteredNode,
        cmd: FocusCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> FocusDispatchResult {
        match cmd {
            FocusCommand::Navigate(FocusDirection::Left | FocusDirection::Right) => {
                let delta = if cmd == FocusCommand::Navigate(FocusDirection::Left) {
                    -1
                } else {
                    1
                };
                let changed = grab_node
                    .callbacks
                    .on_adjust
                    .as_ref()
                    .is_some_and(|cb| cb(delta, window, cx));
                if !changed {
                    return FocusDispatchResult::SILENT;
                }
                let emit = cx
                    .global_mut::<FocusEngine>()
                    .can_emit_slider_sfx(Instant::now());
                window.refresh();
                if emit {
                    crate::emit_component_sfx(cx, ComponentSfxEvent::Focus);
                    FocusDispatchResult::with_sfx(ComponentSfxEvent::Focus)
                } else {
                    FocusDispatchResult::SILENT
                }
            }
            FocusCommand::Navigate(FocusDirection::Up | FocusDirection::Down)
            | FocusCommand::CycleTab(_) => FocusDispatchResult::SILENT,
            FocusCommand::Activate => {
                if let Some(scope) = cx.global_mut::<FocusEngine>().scopes.get_mut(top_id) {
                    scope.grabbed_node = None;
                }
                let sfx = grab_node.sfx.release_grab;
                if let Some(event) = sfx {
                    crate::emit_component_sfx(cx, event);
                }
                window.refresh();
                FocusDispatchResult {
                    handled: true,
                    sfx,
                }
            }
            FocusCommand::Back => {
                if let Some(scope) = cx.global_mut::<FocusEngine>().scopes.get_mut(top_id) {
                    scope.grabbed_node = None;
                }
                crate::emit_component_sfx(cx, ComponentSfxEvent::Back);
                window.refresh();
                FocusDispatchResult::with_sfx(ComponentSfxEvent::Back)
            }
        }
    }

    fn dispatch_back(
        top_id: &FocusScopeId,
        window: &mut Window,
        cx: &mut App,
    ) -> FocusDispatchResult {
        enum BackAction {
            JumpedToGroup,
            Dismiss(FocusCallback),
            None,
        }

        let action = {
            let engine = cx.global_mut::<FocusEngine>();
            let Some(scope) = engine.scopes.get_mut(top_id) else {
                return FocusDispatchResult::IGNORED;
            };
            let back_group = scope
                .active_node
                .as_ref()
                .and_then(|id| scope.find_node(id))
                .and_then(|n| n.group_id.as_ref())
                .and_then(|gid| scope.groups.get(gid))
                .and_then(|g| g.back_target_group.clone());

            if let Some(target_gid) = back_group
                && let Some(target_node) = scope.pick_group_target(&target_gid)
            {
                scope.set_active(&target_node);
                scope.sticky_x = None;
                let (had_metrics, _changed) = scroll_node_into_view_now(scope, &target_node);
                engine.pending_scroll = if had_metrics {
                    None
                } else {
                    Some((top_id.clone(), target_node.id))
                };
                BackAction::JumpedToGroup
            } else if let Some(dismiss) = scope.on_dismiss.clone() {
                BackAction::Dismiss(dismiss)
            } else {
                BackAction::None
            }
        };

        match action {
            BackAction::JumpedToGroup => {
                crate::emit_component_sfx(cx, ComponentSfxEvent::Back);
                window.refresh();
                FocusDispatchResult::with_sfx(ComponentSfxEvent::Back)
            }
            BackAction::Dismiss(dismiss) => {
                crate::emit_component_sfx(cx, ComponentSfxEvent::Back);
                window.defer(cx, move |window, cx| dismiss(window, cx));
                window.refresh();
                FocusDispatchResult::with_sfx(ComponentSfxEvent::Back)
            }
            BackAction::None => FocusDispatchResult::IGNORED,
        }
    }

    fn dispatch_activate(
        top_id: &FocusScopeId,
        window: &mut Window,
        cx: &mut App,
    ) -> FocusDispatchResult {
        let Some(node) = cx
            .global::<FocusEngine>()
            .scopes
            .get(top_id)
            .and_then(|s| s.active_node.as_ref().and_then(|id| s.find_node(id)).cloned())
        else {
            return FocusDispatchResult::IGNORED;
        };

        match node.role {
            FocusRole::Slider => {
                if let Some(scope) = cx.global_mut::<FocusEngine>().scopes.get_mut(top_id) {
                    scope.grabbed_node = Some(node.id);
                }
                crate::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                window.refresh();
                FocusDispatchResult::with_sfx(ComponentSfxEvent::Confirm)
            }
            FocusRole::TextInput => {
                if let Some(scope) = cx.global_mut::<FocusEngine>().scopes.get_mut(top_id) {
                    scope.editing_node = Some(node.id);
                }
                crate::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                if let Some(cb) = node.callbacks.on_enter_edit {
                    window.defer(cx, move |window, cx| cb(window, cx));
                }
                window.refresh();
                FocusDispatchResult::with_sfx(ComponentSfxEvent::Confirm)
            }
            FocusRole::Tab if node.is_active_item && node.enter_content_group.is_some() => {
                let target_group = node.enter_content_group.expect("checked is_some");
                let jumped = {
                    let engine = cx.global_mut::<FocusEngine>();
                    if let Some(scope) = engine.scopes.get_mut(top_id)
                        && let Some(target_node) = scope.pick_group_target(&target_group)
                    {
                        scope.set_active(&target_node);
                        scope.sticky_x = None;
                        let (had_metrics, _changed) =
                            scroll_node_into_view_now(scope, &target_node);
                        engine.pending_scroll = if had_metrics {
                            None
                        } else {
                            Some((top_id.clone(), target_node.id))
                        };
                        true
                    } else {
                        false
                    }
                };
                if jumped {
                    crate::emit_component_sfx(cx, ComponentSfxEvent::Focus);
                    window.refresh();
                    FocusDispatchResult::with_sfx(ComponentSfxEvent::Focus)
                } else {
                    FocusDispatchResult::SILENT
                }
            }
            FocusRole::Radio if node.is_active_item => FocusDispatchResult::SILENT,
            _ => {
                let sfx = node.sfx.activate;
                if let Some(event) = sfx {
                    crate::emit_component_sfx(cx, event);
                }
                if let Some(cb) = node.callbacks.on_activate {
                    window.defer(cx, move |window, cx| cb(window, cx));
                }
                window.refresh();
                FocusDispatchResult {
                    handled: true,
                    sfx,
                }
            }
        }
    }

    fn dispatch_navigate(
        top_id: &FocusScopeId,
        dir: FocusDirection,
        window: &mut Window,
        cx: &mut App,
    ) -> FocusDispatchResult {
        let virtual_handler = {
            let engine = cx.global::<FocusEngine>();
            engine.scopes.get(top_id).and_then(|s| {
                let active_id = s.active_node.as_ref()?;
                let node = s.find_node(active_id)?;
                let gid = node.group_id.as_ref()?;
                s.groups.get(gid)?.virtual_handler.clone()
            })
        };
        if let Some(handler) = virtual_handler {
            match handler(FocusCommand::Navigate(dir), window, cx) {
                super::FocusHandlerOutcome::Consumed(sfx) => {
                    crate::emit_component_sfx(cx, sfx);
                    window.refresh();
                    return FocusDispatchResult::with_sfx(sfx);
                }
                super::FocusHandlerOutcome::ConsumedSilent => {
                    window.refresh();
                    return FocusDispatchResult::SILENT;
                }
                super::FocusHandlerOutcome::Ignored => {}
            }
        }

        let band_px = cx
            .try_global::<crate::tokens::DesignTokens>()
            .map_or(16.0, |t| f32::from(t.scale.space_md()));
        let moved = {
            let engine = cx.global_mut::<FocusEngine>();
            let Some(scope) = engine.scopes.get_mut(top_id) else {
                return FocusDispatchResult::IGNORED;
            };
            let Some(cur_id) = scope.active_node.clone() else {
                return FocusDispatchResult::IGNORED;
            };
            let cur_rect = scope.find_node(&cur_id).map(|n| n.rect);
            let solver_nodes: Vec<SolverNode> =
                scope.nodes.iter().map(RegisteredNode::to_solver_node).collect();
            let spillovers = scope.spillover_map();
            let sticky_x = match dir {
                FocusDirection::Up | FocusDirection::Down => {
                    scope.sticky_x.or_else(|| cur_rect.map(|r| r.center_x()))
                }
                FocusDirection::Left | FocusDirection::Right => None,
            };

            match resolve_spatial_move_with_band(
                &cur_id,
                &solver_nodes,
                &spillovers,
                &scope.group_last_focus,
                sticky_x,
                dir,
                band_px,
            ) {
                SolverResult::Moved {
                    target,
                    crossed_group,
                } => {
                    let Some(target_node) = scope.find_node(&target).cloned() else {
                        return FocusDispatchResult::SILENT;
                    };
                    scope.sticky_x = match dir {
                        FocusDirection::Up | FocusDirection::Down if !crossed_group => sticky_x,
                        _ => None,
                    };
                    scope.set_active(&target_node);
                    let (had_metrics, _changed) = scroll_node_into_view_now(scope, &target_node);
                    engine.pending_scroll = if had_metrics {
                        None
                    } else {
                        Some((top_id.clone(), target_node.id.clone()))
                    };
                    Some(target_node)
                }
                SolverResult::Boundary(_) => None,
            }
        };

        let Some(target_node) = moved else {
            return FocusDispatchResult::SILENT;
        };

        let emit = target_node.sfx.focus_enter;
        if let Some(event) = emit {
            crate::emit_component_sfx(cx, event);
        }
        if !target_node.is_active_item
            && let Some(cb) = target_node.callbacks.on_focus_change
        {
            window.defer(cx, move |window, cx| cb(window, cx));
        }
        window.refresh();
        FocusDispatchResult {
            handled: true,
            sfx: emit,
        }
    }
}

fn vertical_row_extremes(nodes: &[RegisteredNode], target: &RegisteredNode) -> (bool, bool) {
    let mut min_y = target.rect.center_y();
    let mut max_y = target.rect.center_y();
    for node in nodes {
        if node.group_id == target.group_id {
            min_y = min_y.min(node.rect.center_y());
            max_y = max_y.max(node.rect.center_y());
        }
    }
    let is_first = (target.rect.center_y() - min_y).abs() <= SAME_ROW_SCROLL_TOLERANCE_PX;
    let is_last = (max_y - target.rect.center_y()).abs() <= SAME_ROW_SCROLL_TOLERANCE_PX;
    (is_first, is_last)
}

/// Attempts an immediate scroll-into-view using the viewport metrics captured on the last frame.
/// Returns `(had_viewport_metrics, offset_changed)`.
fn scroll_node_into_view_now(scope: &ScopeState, target: &RegisteredNode) -> (bool, bool) {
    let Some(ref handle) = target.scroll_handle else {
        return (false, false);
    };
    let vp_h = f32::from(handle.bounds().size.height);
    let max_y = f32::from(handle.max_offset().y);
    if vp_h <= 0.0 || max_y <= 0.0 {
        return (false, false);
    }
    let (is_first, is_last) = vertical_row_extremes(&scope.nodes, target);
    let mut eff_rect = target.rect;
    eff_rect.y += f32::from(handle.offset().y) - target.registered_scroll_y;
    let changed = scroll_rect_into_view(
        handle,
        eff_rect,
        is_first,
        is_last,
        DEFAULT_SCROLL_MARGIN_PX,
    );
    (true, changed)
}

fn scroll_rect_into_view(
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
        Some(next_y) if (next_y - cur_y).abs() > 0.5 => {
            let mut offset = handle.offset();
            offset.y = Pixels::from(next_y);
            handle.set_offset(offset);
            true
        }
        _ => false,
    }
}

/// Ensures [`FocusEngine`] is registered as a GPUI global.
pub fn init_focus_engine(cx: &mut App) {
    if cx.try_global::<FocusEngine>().is_none() {
        cx.set_global(FocusEngine::new());
    }
}

/// Convenience query: returns `true` when `node_id` is visually focused in the topmost scope.
pub fn is_node_visually_focused(cx: &App, node_id: &FocusNodeId) -> bool {
    cx.try_global::<FocusEngine>()
        .is_some_and(|e| e.is_node_visually_focused(node_id))
}

/// Convenience query: returns `true` when `node_id` is currently grabbed (Option B slider).
pub fn is_node_grabbed(cx: &App, node_id: &FocusNodeId) -> bool {
    cx.try_global::<FocusEngine>()
        .is_some_and(|e| e.is_grabbed(node_id))
}

/// Convenience query: returns `true` when `node_id` is currently editing text.
pub fn is_node_editing(cx: &App, node_id: &FocusNodeId) -> bool {
    cx.try_global::<FocusEngine>()
        .is_some_and(|e| e.is_editing(node_id))
}

/// Convenience wrapper forwarding pointer movement into [`FocusEngine`].
pub fn note_pointer_move(cx: &mut App, pos: Point<Pixels>, threshold_px: f32) -> bool {
    init_focus_engine(cx);
    cx.global_mut::<FocusEngine>()
        .note_pointer_move(pos, threshold_px)
}

/// Convenience wrapper syncing pointer click focus into [`FocusEngine`].
pub fn sync_pointer_focus(cx: &mut App, node_id: &FocusNodeId) -> Option<RegisteredNode> {
    init_focus_engine(cx);
    cx.global_mut::<FocusEngine>().sync_pointer_focus(node_id)
}

/// Pure vertical scroll offset helper matching viewport clamping and edge snapping rules.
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

    let effective_margin = margin_px.min((vp_h - rect.h).max(0.0) * 0.45);
    let top_snap_keeps_visible =
        rect.bottom() + (0.0 - cur_y) <= vp_top + vp_h - effective_margin;
    let bottom_snap_keeps_visible = rect.y + (-max_y - cur_y) >= vp_top + effective_margin;

    let target = if is_first_row && top_snap_keeps_visible {
        0.0
    } else if is_last_row
        && rect.bottom() > vp_top + vp_h - margin_px
        && bottom_snap_keeps_visible
    {
        -max_y
    } else if rect.y < vp_top + effective_margin {
        (cur_y + (vp_top + effective_margin - rect.y)).clamp(-max_y, 0.0)
    } else if rect.bottom() > vp_top + vp_h - effective_margin {
        (cur_y - (rect.bottom() - (vp_top + vp_h - effective_margin))).clamp(-max_y, 0.0)
    } else {
        cur_y
    };

    Some(target)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use super::super::SpilloverPolicy;

    use gpui::{
        AppContext, Bounds, IntoElement, QuitMode, Render, Window, WindowBounds, WindowOptions,
        div, point, size,
    };

    use super::*;
    use crate::register_component_sfx;
    use crate::tokens::DesignTokens;

    fn run_with_engine(
        f: impl FnOnce(
            gpui::AnyWindowHandle,
            &mut gpui::AsyncApp,
            Arc<Mutex<Vec<ComponentSfxEvent>>>,
        ) + 'static,
    ) {
        struct EmptyView;
        impl Render for EmptyView {
            fn render(&mut self, _w: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
                div()
            }
        }

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                cx.spawn(async move |cx| {
                    let (window, events) = cx.update(|cx| {
                        init_focus_engine(cx);
                        let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                        let sink_events = Arc::clone(&events);
                        register_component_sfx(
                            cx,
                            Arc::new(move |ev| sink_events.lock().unwrap().push(ev)),
                        );
                        let s = DesignTokens::default().scale;
                        let window: gpui::AnyWindowHandle = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(s.pixels(800.0), s.pixels(600.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                |_, cx| cx.new(|_| EmptyView),
                            )
                            .expect("open test window")
                            .into();
                        (window, events)
                    });
                    f(window, cx, events);
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
    }

    fn take_events(events: &Arc<Mutex<Vec<ComponentSfxEvent>>>) -> Vec<ComponentSfxEvent> {
        std::mem::take(&mut *events.lock().unwrap())
    }

    fn make_node(
        scope: &str,
        group: Option<&str>,
        id: &str,
        rect: FocusRect,
        role: FocusRole,
        callbacks: FocusNodeCallbacks,
    ) -> RegisteredNode {
        RegisteredNode {
            id: FocusNodeId::new(id.to_string()),
            scope_id: FocusScopeId::new(scope.to_string()),
            group_id: group.map(|g| FocusGroupId::new(g.to_string())),
            rect,
            role,
            sfx: FocusNodeSfx::default(),
            neighbors: FocusNeighbors::default(),
            scroll_handle: None,
            registered_scroll_y: 0.0,
            is_active_item: false,
            enter_content_group: None,
            callbacks,
        }
    }

    #[test]
    fn scope_layer_stack_traps_back_and_restores_trigger_focus() {
        run_with_engine(|win, cx, events| {
            let popup_dismissed = Arc::new(Mutex::new(false));
            let drawer_dismissed = Arc::new(Mutex::new(false));
            let pd = Arc::clone(&popup_dismissed);
            let dd = Arc::clone(&drawer_dismissed);

            cx.update(|cx| {
                win.update(cx, |_, window, cx| {
                    cx.global_mut::<FocusEngine>().begin_scope_prepaint(
                        FocusScopeId::from("drawer"),
                        ScopeConfig {
                            layer: ScopeLayer::Drawer,
                            default_node: Some(FocusNodeId::from("trigger_btn")),
                            on_dismiss: Some(Rc::new(move |_, _| *dd.lock().unwrap() = true)),
                            on_cycle_tab: None,
                            popup_handler: None,
                        },
                    );
                    cx.global_mut::<FocusEngine>().register_node(make_node(
                        "drawer",
                        Some("body"),
                        "other_btn",
                        FocusRect::new(0.0, 0.0, 100.0, 40.0),
                        FocusRole::Action,
                        FocusNodeCallbacks::default(),
                    ));
                    cx.global_mut::<FocusEngine>().register_node(make_node(
                        "drawer",
                        Some("body"),
                        "trigger_btn",
                        FocusRect::new(0.0, 60.0, 100.0, 40.0),
                        FocusRole::MenuTrigger,
                        FocusNodeCallbacks::default(),
                    ));
                    cx.global_mut::<FocusEngine>()
                        .end_scope_prepaint(&FocusScopeId::from("drawer"));

                    // Mount higher-layer Popup above Drawer.
                    cx.global_mut::<FocusEngine>().begin_scope_prepaint(
                        FocusScopeId::from("popup"),
                        ScopeConfig {
                            layer: ScopeLayer::Popup,
                            default_node: Some(FocusNodeId::from("menu_0")),
                            on_dismiss: Some(Rc::new(move |_, _| *pd.lock().unwrap() = true)),
                            on_cycle_tab: None,
                            popup_handler: None,
                        },
                    );
                    cx.global_mut::<FocusEngine>().register_node(make_node(
                        "popup",
                        None,
                        "menu_0",
                        FocusRect::new(120.0, 60.0, 160.0, 32.0),
                        FocusRole::Action,
                        FocusNodeCallbacks::default(),
                    ));
                    cx.global_mut::<FocusEngine>()
                        .end_scope_prepaint(&FocusScopeId::from("popup"));

                    let res = FocusEngine::dispatch_command(
                        FocusCommand::Back,
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(res, FocusDispatchResult::with_sfx(ComponentSfxEvent::Back));
                })
                .expect("update");
            });

            assert!(*popup_dismissed.lock().unwrap());
            assert!(!*drawer_dismissed.lock().unwrap());
            assert_eq!(take_events(&events), vec![ComponentSfxEvent::Back]);

            // Simulate popup unmounted on next frame and verify trigger focus restored.
            cx.update(|cx| {
                win.update(cx, |_, _window, cx| {
                    cx.global_mut::<FocusEngine>().begin_scope_prepaint(
                        FocusScopeId::from("drawer"),
                        ScopeConfig {
                            layer: ScopeLayer::Drawer,
                            default_node: Some(FocusNodeId::from("other_btn")),
                            on_dismiss: None,
                            on_cycle_tab: None,
                            popup_handler: None,
                        },
                    );
                    cx.global_mut::<FocusEngine>().register_node(make_node(
                        "drawer",
                        Some("body"),
                        "other_btn",
                        FocusRect::new(0.0, 0.0, 100.0, 40.0),
                        FocusRole::Action,
                        FocusNodeCallbacks::default(),
                    ));
                    cx.global_mut::<FocusEngine>().register_node(make_node(
                        "drawer",
                        Some("body"),
                        "trigger_btn",
                        FocusRect::new(0.0, 60.0, 100.0, 40.0),
                        FocusRole::MenuTrigger,
                        FocusNodeCallbacks::default(),
                    ));
                    cx.global_mut::<FocusEngine>()
                        .end_scope_prepaint(&FocusScopeId::from("drawer"));
                    cx.global_mut::<FocusEngine>().prune_unmounted_scopes();
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("drawer")),
                        Some(&FocusNodeId::from("trigger_btn"))
                    );
                })
                .expect("restore");
            });
        });
    }

    #[test]
    fn settings_group_back_target_implements_two_step_escape() {
        run_with_engine(|win, cx, events| {
            let dismissed = Arc::new(Mutex::new(false));
            let d = Arc::clone(&dismissed);
            cx.update(|cx| {
                win.update(cx, |_, window, cx| {
                    let engine = cx.global_mut::<FocusEngine>();
                    engine.begin_scope_prepaint(
                        FocusScopeId::from("settings"),
                        ScopeConfig {
                            layer: ScopeLayer::Drawer,
                            default_node: Some(FocusNodeId::from("content_item")),
                            on_dismiss: Some(Rc::new(move |_, _| *d.lock().unwrap() = true)),
                            on_cycle_tab: None,
                            popup_handler: None,
                        },
                    );
                    engine.push_group_prepaint(GroupConfig {
                        id: FocusGroupId::from("rail"),
                        scroll_handle: None,
                        spillovers: vec![SpilloverRule {
                            dir: FocusDirection::Right,
                            target_group: FocusGroupId::from("content"),
                            policy: SpilloverPolicy::LastFocusedOrNearest,
                        }],
                        back_target_group: None,
                        virtual_handler: None,
                    });
                    engine.register_node(make_node(
                        "settings",
                        Some("rail"),
                        "rail_general",
                        FocusRect::new(0.0, 0.0, 180.0, 40.0),
                        FocusRole::Tab,
                        FocusNodeCallbacks::default(),
                    ));
                    engine.pop_group_prepaint();

                    engine.push_group_prepaint(GroupConfig {
                        id: FocusGroupId::from("content"),
                        scroll_handle: None,
                        spillovers: vec![SpilloverRule {
                            dir: FocusDirection::Left,
                            target_group: FocusGroupId::from("rail"),
                            policy: SpilloverPolicy::LastFocusedOrNearest,
                        }],
                        back_target_group: Some(FocusGroupId::from("rail")),
                        virtual_handler: None,
                    });
                    engine.register_node(make_node(
                        "settings",
                        Some("content"),
                        "content_item",
                        FocusRect::new(220.0, 0.0, 300.0, 40.0),
                        FocusRole::Toggle,
                        FocusNodeCallbacks::default(),
                    ));
                    engine.pop_group_prepaint();
                    engine.end_scope_prepaint(&FocusScopeId::from("settings"));

                    // First Back returns to rail without dismissing drawer.
                    let first = FocusEngine::dispatch_command(
                        FocusCommand::Back,
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(first, FocusDispatchResult::with_sfx(ComponentSfxEvent::Back));
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("settings")),
                        Some(&FocusNodeId::from("rail_general"))
                    );
                })
                .expect("first back");
            });
            assert!(!*dismissed.lock().unwrap());

            cx.update(|cx| {
                win.update(cx, |_, window, cx| {
                    // Second Back dismisses drawer.
                    let second = FocusEngine::dispatch_command(
                        FocusCommand::Back,
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(
                        second,
                        FocusDispatchResult::with_sfx(ComponentSfxEvent::Back)
                    );
                })
                .expect("second back");
            });
            assert!(*dismissed.lock().unwrap());
            assert_eq!(
                take_events(&events),
                vec![ComponentSfxEvent::Back, ComponentSfxEvent::Back]
            );
        });
    }

    #[test]
    fn slider_option_b_grab_adjust_and_keep_live_value_on_release() {
        run_with_engine(|win, cx, events| {
            let value = Arc::new(Mutex::new(100i32));
            let val_for_cb = Arc::clone(&value);
            let dismissed = Arc::new(Mutex::new(false));
            let d = Arc::clone(&dismissed);

            cx.update(|cx| {
                win.update(cx, |_, window, cx| {
                    let engine = cx.global_mut::<FocusEngine>();
                    engine.begin_scope_prepaint(
                        FocusScopeId::from("settings"),
                        ScopeConfig {
                            layer: ScopeLayer::Drawer,
                            default_node: Some(FocusNodeId::from("ui_scale")),
                            on_dismiss: Some(Rc::new(move |_, _| *d.lock().unwrap() = true)),
                            on_cycle_tab: None,
                            popup_handler: None,
                        },
                    );
                    engine.register_node(make_node(
                        "settings",
                        Some("content"),
                        "ui_scale",
                        FocusRect::new(220.0, 0.0, 200.0, 40.0),
                        FocusRole::Slider,
                        FocusNodeCallbacks {
                            on_adjust: Some(Rc::new(move |delta, _, _| {
                                let mut v = val_for_cb.lock().unwrap();
                                let next = (*v + i32::from(delta) * 10).clamp(80, 110);
                                if next != *v {
                                    *v = next;
                                    true
                                } else {
                                    false
                                }
                            })),
                            ..Default::default()
                        },
                    ));
                    engine.register_node(make_node(
                        "settings",
                        Some("content"),
                        "reset_btn",
                        FocusRect::new(440.0, 0.0, 80.0, 40.0),
                        FocusRole::Action,
                        FocusNodeCallbacks::default(),
                    ));
                    engine.end_scope_prepaint(&FocusScopeId::from("settings"));

                    // Ungrabbed Right moves to sibling reset button; Left moves back.
                    let r = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Right),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(r, FocusDispatchResult::with_sfx(ComponentSfxEvent::Focus));
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("settings")),
                        Some(&FocusNodeId::from("reset_btn"))
                    );
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Left),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );

                    // Activate grabs slider.
                    let g = FocusEngine::dispatch_command(
                        FocusCommand::Activate,
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(g, FocusDispatchResult::with_sfx(ComponentSfxEvent::Confirm));
                    assert!(cx.global::<FocusEngine>().is_grabbed(&FocusNodeId::from("ui_scale")));

                    // Grabbed Right steps 100 -> 110 (Focus), then 110 -> clamped (silent).
                    let s1 = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Right),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(s1, FocusDispatchResult::with_sfx(ComponentSfxEvent::Focus));
                    let s2 = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Right),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(s2, FocusDispatchResult::SILENT);

                    // Up/Down absorbed silently while grabbed.
                    let u = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Up),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(u, FocusDispatchResult::SILENT);

                    // Back releases grab keeping live value (110) without closing scope.
                    let b = FocusEngine::dispatch_command(
                        FocusCommand::Back,
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(b, FocusDispatchResult::with_sfx(ComponentSfxEvent::Back));
                    assert!(!cx.global::<FocusEngine>().is_grabbed(&FocusNodeId::from("ui_scale")));
                })
                .expect("slider flow");
            });

            assert_eq!(*value.lock().unwrap(), 110);
            assert!(!*dismissed.lock().unwrap());
            assert_eq!(
                take_events(&events),
                vec![
                    ComponentSfxEvent::Focus,
                    ComponentSfxEvent::Focus,
                    ComponentSfxEvent::Confirm,
                    ComponentSfxEvent::Focus,
                    ComponentSfxEvent::Back,
                ]
            );
        });
    }

    #[test]
    fn text_input_two_stage_edit_captures_navigation_and_exits_before_dismiss() {
        run_with_engine(|win, cx, events| {
            let entered = Arc::new(Mutex::new(false));
            let exited = Arc::new(Mutex::new(false));
            let dismissed = Arc::new(Mutex::new(false));
            let e_in = Arc::clone(&entered);
            let e_out = Arc::clone(&exited);
            let d = Arc::clone(&dismissed);

            cx.update(|cx| {
                win.update(cx, |_, window, cx| {
                    let engine = cx.global_mut::<FocusEngine>();
                    engine.begin_scope_prepaint(
                        FocusScopeId::from("library"),
                        ScopeConfig {
                            layer: ScopeLayer::Overlay,
                            default_node: Some(FocusNodeId::from("search")),
                            on_dismiss: Some(Rc::new(move |_, _| *d.lock().unwrap() = true)),
                            on_cycle_tab: None,
                            popup_handler: None,
                        },
                    );
                    engine.register_node(make_node(
                        "library",
                        Some("toolbar"),
                        "search",
                        FocusRect::new(0.0, 0.0, 240.0, 36.0),
                        FocusRole::TextInput,
                        FocusNodeCallbacks {
                            on_enter_edit: Some(Rc::new(move |_, _| *e_in.lock().unwrap() = true)),
                            on_exit_edit: Some(Rc::new(move |_, _| *e_out.lock().unwrap() = true)),
                            ..Default::default()
                        },
                    ));
                    engine.register_node(make_node(
                        "library",
                        Some("toolbar"),
                        "filter_all",
                        FocusRect::new(260.0, 0.0, 60.0, 36.0),
                        FocusRole::Tab,
                        FocusNodeCallbacks::default(),
                    ));
                    engine.end_scope_prepaint(&FocusScopeId::from("library"));

                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Activate,
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert!(cx.global::<FocusEngine>().is_capturing_text());

                    // Arrows do not move spatial focus while editing text.
                    let nav = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Right),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(nav, FocusDispatchResult::IGNORED);
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("library")),
                        Some(&FocusNodeId::from("search"))
                    );

                    // Back exits edit mode without dismissing overlay.
                    let back = FocusEngine::dispatch_command(
                        FocusCommand::Back,
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(back, FocusDispatchResult::with_sfx(ComponentSfxEvent::Back));
                    assert!(!cx.global::<FocusEngine>().is_capturing_text());
                })
                .expect("text edit flow");
            });

            assert!(*entered.lock().unwrap());
            assert!(*exited.lock().unwrap());
            assert!(!*dismissed.lock().unwrap());
            assert_eq!(
                take_events(&events),
                vec![ComponentSfxEvent::Confirm, ComponentSfxEvent::Back]
            );
        });
    }

    #[test]
    fn end_scope_prepaint_prunes_unmounted_nodes_and_repairs_focus_and_grab_state() {
        run_with_engine(|win, cx, _events| {
            cx.update(|cx| {
                win.update(cx, |_, window, cx| {
                    let engine = cx.global_mut::<FocusEngine>();
                    engine.begin_scope_prepaint(
                        FocusScopeId::from("s"),
                        ScopeConfig {
                            layer: ScopeLayer::Drawer,
                            default_node: Some(FocusNodeId::from("a")),
                            on_dismiss: None,
                            on_cycle_tab: None,
                            popup_handler: None,
                        },
                    );
                    engine.register_node(make_node(
                        "s",
                        None,
                        "a",
                        FocusRect::new(0.0, 0.0, 100.0, 40.0),
                        FocusRole::Slider,
                        FocusNodeCallbacks::default(),
                    ));
                    engine.register_node(make_node(
                        "s",
                        None,
                        "b",
                        FocusRect::new(0.0, 60.0, 100.0, 40.0),
                        FocusRole::Action,
                        FocusNodeCallbacks::default(),
                    ));
                    engine.end_scope_prepaint(&FocusScopeId::from("s"));

                    // Grab "a".
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Activate,
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert!(cx.global::<FocusEngine>().is_grabbed(&FocusNodeId::from("a")));

                    // Next frame: "a" unmounted, only "b" survives.
                    let engine = cx.global_mut::<FocusEngine>();
                    engine.begin_scope_prepaint(
                        FocusScopeId::from("s"),
                        ScopeConfig {
                            layer: ScopeLayer::Drawer,
                            default_node: Some(FocusNodeId::from("a")),
                            on_dismiss: None,
                            on_cycle_tab: None,
                            popup_handler: None,
                        },
                    );
                    engine.register_node(make_node(
                        "s",
                        None,
                        "b",
                        FocusRect::new(0.0, 60.0, 100.0, 40.0),
                        FocusRole::Action,
                        FocusNodeCallbacks::default(),
                    ));
                    engine.end_scope_prepaint(&FocusScopeId::from("s"));

                    assert!(!cx.global::<FocusEngine>().is_grabbed(&FocusNodeId::from("a")));
                    assert_eq!(
                        cx.global::<FocusEngine>().active_node(&FocusScopeId::from("s")),
                        Some(&FocusNodeId::from("b"))
                    );
                })
                .expect("prune");
            });
        });
    }

    #[test]
    fn pointer_move_threshold_and_click_sync_preserve_focus_without_hover_noise() {
        run_with_engine(|win, cx, events| {
            let clicks = Arc::new(Mutex::new(0usize));
            let c = Arc::clone(&clicks);
            cx.update(|cx| {
                win.update(cx, |_, window, cx| {
                    let engine = cx.global_mut::<FocusEngine>();
                    engine.begin_scope_prepaint(
                        FocusScopeId::from("s"),
                        ScopeConfig {
                            layer: ScopeLayer::Base,
                            default_node: Some(FocusNodeId::from("n1")),
                            on_dismiss: None,
                            on_cycle_tab: None,
                            popup_handler: None,
                        },
                    );
                    engine.register_node(make_node(
                        "s",
                        Some("g"),
                        "n1",
                        FocusRect::new(0.0, 0.0, 100.0, 40.0),
                        FocusRole::Action,
                        FocusNodeCallbacks::default(),
                    ));
                    engine.register_node(make_node(
                        "s",
                        Some("g"),
                        "n2",
                        FocusRect::new(0.0, 60.0, 100.0, 40.0),
                        FocusRole::Action,
                        FocusNodeCallbacks {
                            on_activate: Some(Rc::new(move |_, _| *c.lock().unwrap() += 1)),
                            ..Default::default()
                        },
                    ));
                    engine.register_node(make_node(
                        "s",
                        Some("g"),
                        "n3",
                        FocusRect::new(0.0, 120.0, 100.0, 40.0),
                        FocusRole::Action,
                        FocusNodeCallbacks::default(),
                    ));
                    engine.end_scope_prepaint(&FocusScopeId::from("s"));

                    // Enter keyboard mode, then jitter < 8px keeps focus ring visible.
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Down),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    let s = DesignTokens::default().scale;
                    assert!(cx.global::<FocusEngine>().should_show_focus_ring());
                    assert!(!note_pointer_move(cx, point(s.pixels(10.0), s.pixels(10.0)), 8.0));
                    assert!(!note_pointer_move(cx, point(s.pixels(14.0), s.pixels(14.0)), 8.0));
                    assert!(cx.global::<FocusEngine>().should_show_focus_ring());

                    // Move >= 8px switches to Pointer and hides ring without clearing active_node.
                    assert!(note_pointer_move(cx, point(s.pixels(20.0), s.pixels(10.0)), 8.0));
                    assert!(!cx.global::<FocusEngine>().should_show_focus_ring());
                    assert_eq!(
                        cx.global::<FocusEngine>().active_node(&FocusScopeId::from("s")),
                        Some(&FocusNodeId::from("n2"))
                    );

                    // Click n2 syncs active_node and emits single Confirm.
                    assert!(FocusEngine::activate_from_pointer(
                        FocusNodeId::from("n2"),
                        window,
                        cx
                    ));
                    // Subsequent Down resumes from n2 -> n3.
                    let _ = FocusEngine::dispatch_command(
                        FocusCommand::Navigate(FocusDirection::Down),
                        FocusInputMode::Keyboard,
                        window,
                        cx,
                    );
                    assert_eq!(
                        cx.global::<FocusEngine>().active_node(&FocusScopeId::from("s")),
                        Some(&FocusNodeId::from("n3"))
                    );
                })
                .expect("pointer sync");
            });

            assert_eq!(*clicks.lock().unwrap(), 1);
            assert_eq!(
                take_events(&events),
                vec![
                    ComponentSfxEvent::Focus,
                    ComponentSfxEvent::Confirm,
                    ComponentSfxEvent::Focus,
                ]
            );
        });
    }

    #[test]
    fn repair_active_prefers_same_group_and_nearest_rect_over_default_node() {
        let mut engine = FocusEngine::new();
        let scope_id = FocusScopeId::from("settings_panel");
        engine.begin_scope_prepaint(
            scope_id.clone(),
            ScopeConfig {
                layer: ScopeLayer::Drawer,
                default_node: Some(FocusNodeId::from("rail_general")),
                on_dismiss: None,
                on_cycle_tab: None,
                popup_handler: None,
            },
        );
        engine.push_group_prepaint(GroupConfig {
            id: FocusGroupId::from("rail"),
            scroll_handle: None,
            spillovers: Vec::new(),
            back_target_group: None,
            virtual_handler: None,
        });
        engine.register_node(make_node(
            "settings_panel",
            Some("rail"),
            "rail_general",
            FocusRect::new(0.0, 0.0, 180.0, 40.0),
            FocusRole::Tab,
            FocusNodeCallbacks::default(),
        ));
        engine.pop_group_prepaint();
        engine.push_group_prepaint(GroupConfig {
            id: FocusGroupId::from("content"),
            scroll_handle: None,
            spillovers: Vec::new(),
            back_target_group: Some(FocusGroupId::from("rail")),
            virtual_handler: None,
        });
        engine.register_node(make_node(
            "settings_panel",
            Some("content"),
            "row_a",
            FocusRect::new(220.0, 40.0, 300.0, 40.0),
            FocusRole::Action,
            FocusNodeCallbacks::default(),
        ));
        engine.register_node(make_node(
            "settings_panel",
            Some("content"),
            "row_b",
            FocusRect::new(220.0, 120.0, 300.0, 40.0),
            FocusRole::Action,
            FocusNodeCallbacks::default(),
        ));
        engine.pop_group_prepaint();
        engine.end_scope_prepaint(&scope_id);

        assert!(engine.set_active_node(&scope_id, &FocusNodeId::from("row_b")));

        // Frame 2: `row_b` unmounts/disables while `rail_general` (default_node) remains mounted.
        engine.begin_scope_prepaint(
            scope_id.clone(),
            ScopeConfig {
                layer: ScopeLayer::Drawer,
                default_node: Some(FocusNodeId::from("rail_general")),
                on_dismiss: None,
                on_cycle_tab: None,
                popup_handler: None,
            },
        );
        engine.push_group_prepaint(GroupConfig {
            id: FocusGroupId::from("rail"),
            scroll_handle: None,
            spillovers: Vec::new(),
            back_target_group: None,
            virtual_handler: None,
        });
        engine.register_node(make_node(
            "settings_panel",
            Some("rail"),
            "rail_general",
            FocusRect::new(0.0, 0.0, 180.0, 40.0),
            FocusRole::Tab,
            FocusNodeCallbacks::default(),
        ));
        engine.pop_group_prepaint();
        engine.push_group_prepaint(GroupConfig {
            id: FocusGroupId::from("content"),
            scroll_handle: None,
            spillovers: Vec::new(),
            back_target_group: Some(FocusGroupId::from("rail")),
            virtual_handler: None,
        });
        engine.register_node(make_node(
            "settings_panel",
            Some("content"),
            "row_a",
            FocusRect::new(220.0, 40.0, 300.0, 40.0),
            FocusRole::Action,
            FocusNodeCallbacks::default(),
        ));
        engine.pop_group_prepaint();
        engine.end_scope_prepaint(&scope_id);

        assert_eq!(
            engine.active_node(&scope_id),
            Some(&FocusNodeId::from("row_a"))
        );
    }

    #[test]
    fn nested_scope_does_not_inherit_outer_group_or_scroll_handle() {
        let mut engine = FocusEngine::new();
        let outer = FocusScopeId::from("outer");
        let inner = FocusScopeId::from("inner_dialog");
        let outer_scroll = ScrollHandle::new();

        engine.begin_scope_prepaint(
            outer,
            ScopeConfig {
                layer: ScopeLayer::Drawer,
                default_node: None,
                on_dismiss: None,
                on_cycle_tab: None,
                popup_handler: None,
            },
        );
        engine.push_group_prepaint(GroupConfig {
            id: FocusGroupId::from("settings.content"),
            scroll_handle: Some(outer_scroll),
            spillovers: Vec::new(),
            back_target_group: None,
            virtual_handler: None,
        });
        engine.begin_scope_prepaint(
            inner,
            ScopeConfig {
                layer: ScopeLayer::Dialog,
                default_node: None,
                on_dismiss: None,
                on_cycle_tab: None,
                popup_handler: None,
            },
        );

        let ctx = engine
            .ambient_prepaint_context()
            .expect("inner scope active");
        assert_eq!(ctx.0, FocusScopeId::from("inner_dialog"));
        assert_eq!(ctx.1, None);
        assert!(ctx.2.is_none());
    }

    #[test]
    fn suppress_blocks_closing_subtree_from_leaking_nodes_into_base_scope() {
        let mut engine = FocusEngine::new();
        let base = FocusScopeId::from("base");
        engine.begin_scope_prepaint(
            base.clone(),
            ScopeConfig {
                layer: ScopeLayer::Base,
                default_node: Some(FocusNodeId::from("home_btn")),
                on_dismiss: None,
                on_cycle_tab: None,
                popup_handler: None,
            },
        );
        engine.register_node(make_node(
            "base",
            None,
            "home_btn",
            FocusRect::new(0.0, 0.0, 100.0, 40.0),
            FocusRole::Action,
            FocusNodeCallbacks::default(),
        ));
        engine.push_suppress();
        engine.push_group_prepaint(GroupConfig {
            id: FocusGroupId::from("closing.group"),
            scroll_handle: None,
            spillovers: Vec::new(),
            back_target_group: None,
            virtual_handler: None,
        });
        assert!(engine.ambient_prepaint_context().is_none());
        engine.register_node(make_node(
            "base",
            Some("closing.group"),
            "closing_btn",
            FocusRect::new(200.0, 0.0, 100.0, 40.0),
            FocusRole::Action,
            FocusNodeCallbacks::default(),
        ));
        engine.pop_group_prepaint();
        engine.pop_suppress();
        engine.end_scope_prepaint(&base);

        let ids: Vec<&str> = engine
            .scope_nodes(&base)
            .iter()
            .map(|n| n.id.as_str())
            .collect();
        assert_eq!(ids, vec!["home_btn"]);
    }

    #[test]
    fn compute_scroll_offset_never_snaps_focused_node_offscreen_past_tall_banner_or_footer() {
        // First row sits below a tall banner: snapping to 0.0 would push rect to y=420 (off-screen below 200).
        let first_below_banner = compute_scroll_offset_for_rect(
            -400.0,
            600.0,
            0.0,
            200.0,
            FocusRect::new(0.0, 20.0, 100.0, 40.0),
            true,
            false,
            24.0,
        )
        .expect("valid viewport");
        assert!(
            first_below_banner < -350.0,
            "first row must not snap to 0.0 and scroll off-screen; got {first_below_banner}"
        );

        // Last row sits above tall expanded changelog text: snapping to -600.0 would push rect to y=-330.
        let last_above_footer = compute_scroll_offset_for_rect(
            -100.0,
            600.0,
            0.0,
            200.0,
            FocusRect::new(0.0, 170.0, 100.0, 40.0),
            false,
            true,
            24.0,
        )
        .expect("valid viewport");
        assert!(
            last_above_footer > -200.0,
            "last row must not snap to -600.0 and scroll off-screen; got {last_above_footer}"
        );

        // Normal top/bottom snaps still work when the row remains visible within margins.
        assert_eq!(
            compute_scroll_offset_for_rect(
                -10.0,
                600.0,
                0.0,
                200.0,
                FocusRect::new(0.0, 10.0, 100.0, 40.0),
                true,
                false,
                24.0,
            ),
            Some(0.0)
        );
        assert_eq!(
            compute_scroll_offset_for_rect(
                -550.0,
                600.0,
                0.0,
                200.0,
                FocusRect::new(0.0, 180.0, 100.0, 40.0),
                false,
                true,
                24.0,
            ),
            Some(-600.0)
        );
    }
}
