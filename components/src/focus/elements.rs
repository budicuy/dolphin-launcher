//! Declarative GPUI wrapper elements that drive ambient top-down prepaint
//! registration into [`FocusEngine`] without adding extra layout boxes.

use std::panic::Location;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, ScrollHandle, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, div,
};

use crate::ComponentSfxEvent;

use super::engine::{FocusEngine, GroupConfig, RegisteredNode, ScopeConfig, init_focus_engine};
use super::{
    FocusAdjustCallback, FocusCallback, FocusDirection, FocusGroupHandler, FocusGroupId,
    FocusNeighbors, FocusNodeCallbacks, FocusNodeId, FocusNodeSfx, FocusRect, FocusRole,
    FocusScopeId, PopupScopeHandler, ScopeLayer, SpilloverPolicy, SpilloverRule,
};

/// Declarative scope boundary bracketing prepaint registration for its descendant subtree.
pub struct FocusScope {
    id: FocusScopeId,
    config: ScopeConfig,
    active: bool,
    popup_text_filter: bool,
    child: AnyElement,
}

impl FocusScope {
    /// Creates a new [`FocusScope`] at `layer` wrapping `child`.
    pub fn new(
        id: impl Into<FocusScopeId>,
        layer: ScopeLayer,
        child: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            config: ScopeConfig {
                layer,
                default_node: None,
                on_dismiss: None,
                on_cycle_tab: None,
                popup_handler: None,
            },
            active: true,
            popup_text_filter: false,
            child: child.into_any_element(),
        }
    }

    /// Controls whether this scope and its descendants register into [`FocusEngine`].
    /// Setting `false` during closing animations keeps painting while suppressing all nested
    /// `FocusGroup` and `FocusNode` registrations so nothing leaks into an enclosing base scope.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Marks whether this `ScopeLayer::Popup` scope currently accepts `Space` for text filtering.
    pub fn popup_text_filter(mut self, active: bool) -> Self {
        self.popup_text_filter = active;
        self
    }

    /// Sets the preferred initial focus node when the scope mounts or repairs focus.
    pub fn default_node(mut self, node_id: impl Into<FocusNodeId>) -> Self {
        self.config.default_node = Some(node_id.into());
        self
    }

    /// Sets the silent dismiss callback invoked on `Back`/`Esc` after edit/grab/back-target checks.
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.config.on_dismiss = Some(Rc::new(handler));
        self
    }

    /// Sets an optional callback for bumper/tab cycling (`-1` prev, `+1` next).
    pub fn on_cycle_tab(mut self, handler: impl Fn(i8, &mut Window, &mut App) + 'static) -> Self {
        self.config.on_cycle_tab = Some(Rc::new(handler));
        self
    }

    /// Sets a custom command handler for floating `ScopeLayer::Popup` scopes.
    pub fn popup_handler(mut self, handler: PopupScopeHandler) -> Self {
        self.config.popup_handler = Some(handler);
        self
    }
}

impl IntoElement for FocusScope {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for FocusScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        init_focus_engine(cx);
        if !self.active {
            cx.global_mut::<FocusEngine>().push_suppress();
            self.child.prepaint(window, cx);
            cx.global_mut::<FocusEngine>().pop_suppress();
            return;
        }
        let schedule_finalize = {
            let engine = cx.global_mut::<FocusEngine>();
            let schedule = engine.begin_scope_prepaint(self.id.clone(), self.config.clone());
            engine.set_popup_text_filter(self.id.clone(), self.popup_text_filter);
            schedule
        };
        if schedule_finalize {
            window.defer(cx, |_window, cx| {
                if let Some(engine) = cx.try_global::<FocusEngine>()
                    && engine.needs_frame_prune()
                {
                    cx.global_mut::<FocusEngine>().prune_unmounted_scopes();
                }
            });
        }
        self.child.prepaint(window, cx);
        let scrolled = cx
            .global_mut::<FocusEngine>()
            .end_scope_prepaint(&self.id);
        if scrolled {
            window.defer(cx, |window, _| window.refresh());
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// Logical focus group assigning group membership, scroll handle, spillover rules,
/// and optional group-level `Back` target to all descendant [`FocusNode`]s.
pub struct FocusGroup {
    config: GroupConfig,
    child: AnyElement,
}

impl FocusGroup {
    /// Creates a new [`FocusGroup`] wrapping `child`.
    pub fn new(id: impl Into<FocusGroupId>, child: impl IntoElement) -> Self {
        Self {
            config: GroupConfig {
                id: id.into(),
                scroll_handle: None,
                spillovers: Vec::new(),
                back_target_group: None,
                virtual_handler: None,
            },
            child: child.into_any_element(),
        }
    }

    /// Associates a vertical [`ScrollHandle`] for automatic scroll-into-view.
    pub fn scroll_handle(mut self, handle: ScrollHandle) -> Self {
        self.config.scroll_handle = Some(handle);
        self
    }

    /// Declares a cross-group spillover rule when same-group search finds no candidate in `dir`.
    pub fn spillover(
        mut self,
        dir: FocusDirection,
        target_group: impl Into<FocusGroupId>,
        policy: SpilloverPolicy,
    ) -> Self {
        self.config.spillovers.push(SpilloverRule {
            dir,
            target_group: target_group.into(),
            policy,
        });
        self
    }

    /// Sets the target group focused by `Back`/`Esc` before dismissing the enclosing scope.
    pub fn back_target(mut self, target_group: impl Into<FocusGroupId>) -> Self {
        self.config.back_target_group = Some(target_group.into());
        self
    }

    /// Sets a virtual/topological handler for non-rectangular groups (e.g. Home Carousel).
    pub fn virtual_handler(mut self, handler: FocusGroupHandler) -> Self {
        self.config.virtual_handler = Some(handler);
        self
    }
}

impl IntoElement for FocusGroup {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for FocusGroup {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        init_focus_engine(cx);
        cx.global_mut::<FocusEngine>()
            .push_group_prepaint(self.config.clone());
        self.child.prepaint(window, cx);
        cx.global_mut::<FocusEngine>().pop_group_prepaint();
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// Low-level registration element capturing painted bounds and attaching callbacks
/// for an interactive control inside the enclosing [`FocusScope`] and [`FocusGroup`].
pub struct FocusNode {
    id: FocusNodeId,
    role: FocusRole,
    sfx: FocusNodeSfx,
    neighbors: FocusNeighbors,
    is_active_item: bool,
    enter_content_group: Option<FocusGroupId>,
    callbacks: FocusNodeCallbacks,
    child: AnyElement,
}

impl FocusNode {
    /// Creates a new [`FocusNode`] wrapping an interactive primitive's element tree.
    pub fn new(id: impl Into<FocusNodeId>, role: FocusRole, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            role,
            sfx: FocusNodeSfx::default(),
            neighbors: FocusNeighbors::default(),
            is_active_item: false,
            enter_content_group: None,
            callbacks: FocusNodeCallbacks::default(),
            child: child.into_any_element(),
        }
    }

    /// Overrides the semantic SFX bundle for this node.
    pub fn sfx(mut self, sfx: FocusNodeSfx) -> Self {
        self.sfx = sfx;
        self
    }

    /// Convenience setter overriding only the activation SFX cue.
    pub fn activate_sfx(mut self, sfx: Option<ComponentSfxEvent>) -> Self {
        self.sfx.activate = sfx;
        self
    }

    /// Convenience setter overriding only the focus-enter SFX cue.
    pub fn focus_enter_sfx(mut self, sfx: Option<ComponentSfxEvent>) -> Self {
        self.sfx.focus_enter = sfx;
        self
    }

    /// Sets explicit directional neighbor overrides.
    pub fn neighbors(mut self, neighbors: FocusNeighbors) -> Self {
        self.neighbors = neighbors;
        self
    }

    /// Marks whether this node represents an already-active tab/radio item.
    pub fn active_item(mut self, is_active: bool) -> Self {
        self.is_active_item = is_active;
        self
    }

    /// Sets the target group jumped to when `Activate` is pressed on an already-active tab.
    pub fn enter_content_group(mut self, group_id: impl Into<FocusGroupId>) -> Self {
        self.enter_content_group = Some(group_id.into());
        self
    }

    /// Sets the silent activation callback invoked by mouse click, `Enter`/`Space`, or `A`.
    pub fn on_activate(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.callbacks.on_activate = Some(Rc::new(handler));
        self
    }

    /// Sets the pre-wrapped silent activation callback.
    pub fn on_activate_rc(mut self, handler: Option<FocusCallback>) -> Self {
        self.callbacks.on_activate = handler;
        self
    }

    /// Sets the silent focus-change callback invoked when directional focus lands here.
    pub fn on_focus_change(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.callbacks.on_focus_change = Some(Rc::new(handler));
        self
    }

    /// Sets the pre-wrapped silent focus-change callback.
    pub fn on_focus_change_rc(mut self, handler: Option<FocusCallback>) -> Self {
        self.callbacks.on_focus_change = handler;
        self
    }

    /// Sets the slider adjustment callback invoked while grabbed (Option B).
    pub fn on_adjust(mut self, handler: FocusAdjustCallback) -> Self {
        self.callbacks.on_adjust = Some(handler);
        self
    }

    /// Sets the callback invoked when entering two-stage text edit mode.
    pub fn on_enter_edit(mut self, handler: FocusCallback) -> Self {
        self.callbacks.on_enter_edit = Some(handler);
        self
    }

    /// Sets the callback invoked when exiting two-stage text edit mode.
    pub fn on_exit_edit(mut self, handler: FocusCallback) -> Self {
        self.callbacks.on_exit_edit = Some(handler);
        self
    }
}

impl IntoElement for FocusNode {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for FocusNode {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(engine) = cx.try_global::<FocusEngine>()
            && let Some((scope_id, group_id, scroll_handle)) = engine.ambient_prepaint_context()
        {
            let registered_scroll_y = scroll_handle
                .as_ref()
                .map(|h| f32::from(h.offset().y))
                .unwrap_or(0.0);
            let node = RegisteredNode {
                id: self.id.clone(),
                scope_id,
                group_id,
                rect: FocusRect::from_bounds(bounds),
                role: self.role,
                sfx: self.sfx,
                neighbors: self.neighbors.clone(),
                scroll_handle,
                registered_scroll_y,
                is_active_item: self.is_active_item,
                enter_content_group: self.enter_content_group.clone(),
                callbacks: self.callbacks.clone(),
            };
            cx.global_mut::<FocusEngine>().register_node(node);
        }
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// Vertically scrollable container that fuses `.overflow_y_scroll().track_scroll(&handle)`
/// with scoped [`FocusEngine`] registration so every descendant [`FocusNode`] automatically
/// tracks focus without separate `FocusGroup::scroll_handle(...)` wiring.
pub struct FocusScrollArea {
    inner: Stateful<Div>,
    handle: ScrollHandle,
}

impl FocusScrollArea {
    /// Creates a new vertically scrollable [`FocusScrollArea`] bound to `handle`.
    pub fn new(id: impl Into<ElementId>, handle: ScrollHandle) -> Self {
        let inner = div().id(id).overflow_y_scroll().track_scroll(&handle);
        Self { inner, handle }
    }
}

impl Styled for FocusScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}

impl ParentElement for FocusScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.inner.extend(elements);
    }
}

impl IntoElement for FocusScrollArea {
    type Element = FocusScrollContext;

    fn into_element(self) -> Self::Element {
        FocusScrollContext {
            inner: self.inner.into_any_element(),
            handle: self.handle,
        }
    }
}

/// Transparent prepaint element backing [`FocusScrollArea`].
pub struct FocusScrollContext {
    inner: AnyElement,
    handle: ScrollHandle,
}

impl IntoElement for FocusScrollContext {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for FocusScrollContext {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        init_focus_engine(cx);
        cx.global_mut::<FocusEngine>()
            .push_scroll_prepaint(self.handle.clone());
        self.inner.prepaint(window, cx);
        cx.global_mut::<FocusEngine>().pop_scroll_prepaint();
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use gpui::{
        AnyWindowHandle, AppContext, Bounds, IntoElement, ParentElement, QuitMode, Render, Styled,
        Window, WindowBounds, WindowOptions, div, size,
    };

    use super::*;
    use crate::focus::{
        FocusCommand, FocusDirection, FocusDispatchResult, FocusInputMode, FocusRole, ScopeLayer,
    };
    use crate::register_component_sfx;
    use crate::tokens::DesignTokens;

    #[test]
    fn headless_prepaint_auto_registers_nested_focus_nodes_inside_scope_and_group() {
        struct HostView;
        impl Render for HostView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                let s = DesignTokens::default().scale;
                FocusScope::new(
                    "test_scope",
                    ScopeLayer::Base,
                    FocusGroup::new(
                        "test_group",
                        div()
                            .flex()
                            .flex_col()
                            .gap(s.pixels(16.0))
                            .child(FocusNode::new(
                                "btn_top",
                                FocusRole::Action,
                                div().w(s.pixels(120.0)).h(s.pixels(40.0)),
                            ))
                            .child(FocusNode::new(
                                "btn_bottom",
                                FocusRole::Action,
                                div().w(s.pixels(120.0)).h(s.pixels(40.0)),
                            )),
                    ),
                )
            }
        }

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        init_focus_engine(cx);
                        let events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
                        let sink_events = Arc::clone(&events);
                        register_component_sfx(
                            cx,
                            Arc::new(move |ev| sink_events.lock().unwrap().push(ev)),
                        );

                        let s = DesignTokens::default().scale;
                        let window: AnyWindowHandle = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(s.pixels(400.0), s.pixels(300.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                |_, cx| cx.new(|_| HostView),
                            )
                            .expect("open window")
                            .into();

                        window
                            .update(cx, |_, window, cx| {
                                let _ = window.draw(cx);
                                let nodes = cx
                                    .global::<FocusEngine>()
                                    .scope_nodes(&FocusScopeId::from("test_scope"));
                                assert_eq!(nodes.len(), 2);
                                assert!(nodes[1].rect.y > nodes[0].rect.y);

                                let res = FocusEngine::dispatch_command(
                                    FocusCommand::Navigate(FocusDirection::Down),
                                    FocusInputMode::Keyboard,
                                    window,
                                    cx,
                                );
                                assert_eq!(
                                    res,
                                    FocusDispatchResult::with_sfx(ComponentSfxEvent::Focus)
                                );
                                assert_eq!(
                                    cx.global::<FocusEngine>()
                                        .active_node(&FocusScopeId::from("test_scope")),
                                    Some(&FocusNodeId::from("btn_bottom"))
                                );
                            })
                            .expect("draw and navigate");

                        assert_eq!(*events.lock().unwrap(), vec![ComponentSfxEvent::Focus]);
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
