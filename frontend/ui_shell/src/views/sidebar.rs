//! Persistent vertical navigation rail with drag-drop reordering, active status, and nav links.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    AppContext, Context, ElementId, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, div, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::InstallId;
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_kit::tooltip::{TooltipPlacement, TooltipWrapper};
use hyperx_ui_kit::ThemeExt;

use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::views::install_context_menu::InstallContextMenu;
use crate::views::{compute_reordered_ids, inner_corner_radius, render_game_icon};

/// Payload attached to dragged game cards during sidebar reordering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraggedInstall {
    pub id: InstallId,
    pub index: usize,
}

/// Floating preview element rendered under the cursor while dragging an install card.
pub struct DragPreviewView {
    display_name: SharedString,
}

impl Render for DragPreviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        div()
            .px(t.scale.space_sm())
            .py(t.scale.space_xs())
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.accent_primary)
            .rounded(t.radius.md)
            .text_size(t.typography.sm())
            .text_color(t.colors.text_primary)
            .child(self.display_name.clone())
    }
}

/// Fixed-width persistent vertical navigation rail.
pub struct Sidebar {
    backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    navigation: Entity<NavigationEntity>,
    install_context_menu: Entity<InstallContextMenu>,
    brand_tooltip: Entity<TooltipWrapper>,
    add_tooltip: Entity<TooltipWrapper>,
    card_tooltips: HashMap<InstallId, Entity<TooltipWrapper>>,
}

impl Sidebar {
    /// Creates a new `Sidebar` entity, registers reactive store observers, and builds persistent tooltips.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        install_context_menu: Entity<InstallContextMenu>,
        cx: &mut Context<Self>,
    ) -> Self {
        let brand_tooltip = Self::build_brand_tooltip(navigation.clone(), cx);
        let add_tooltip = Self::build_add_tooltip(library.clone(), navigation.clone(), cx);

        let mut sidebar = Self {
            backend,
            library: library.clone(),
            navigation: navigation.clone(),
            install_context_menu,
            brand_tooltip,
            add_tooltip,
            card_tooltips: HashMap::new(),
        };

        sidebar.sync_card_tooltips(false, cx);
        sidebar.sync_nav_tooltips(cx);

        cx.observe(&library, |this, _, cx| {
            this.sync_card_tooltips(true, cx);
            Self::notify_tooltip(&this.add_tooltip, cx);
            cx.notify();
        })
        .detach();

        cx.observe(&navigation, |this, _, cx| {
            this.sync_nav_tooltips(cx);
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|this, cx| {
            Self::notify_tooltip(&this.brand_tooltip, cx);
            Self::notify_tooltip(&this.add_tooltip, cx);
            for tip in this.card_tooltips.values() {
                Self::notify_tooltip(tip, cx);
            }
            cx.notify();
        })
        .detach();

        sidebar
    }

    fn notify_tooltip(tooltip: &Entity<TooltipWrapper>, cx: &mut Context<Self>) {
        tooltip.update(cx, |_, cx| {
            cx.notify();
        });
    }

    fn build_brand_tooltip(
        navigation: Entity<NavigationEntity>,
        cx: &mut Context<Self>,
    ) -> Entity<TooltipWrapper> {
        cx.new(|_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let nav = navigation.clone();
                    div()
                        .id("sidebar_brand_mark")
                        .size(t.scale.sidebar_item_size())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius.md)
                        .hover(|s| s.bg(t.colors.bg_surface_hover))
                        .on_click(move |_, _, cx| {
                            NavigationEntity::update_and_notify(&nav, cx, |nav| {
                                nav.close_popup();
                            });
                        })
                        .child(
                            svg()
                                .path("icons/hyperx-logo.svg")
                                .size(t.scale.icon_lg())
                                .text_color(t.colors.accent_primary),
                        )
                },
                "HyperX Launcher",
            )
            .placement(TooltipPlacement::Right)
        })
    }

    fn build_add_tooltip(
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        cx: &mut Context<Self>,
    ) -> Entity<TooltipWrapper> {
        let initial_label = if navigation.read(cx).manifests_drawer_open {
            "Close Game Catalog"
        } else {
            "Add Game / Browse Catalog"
        };
        cx.new(|_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let drawer_open = navigation.read(cx).manifests_drawer_open;
                    let no_installs = library.read(cx).installs.is_empty();
                    let nav = navigation.clone();
                    let mut btn = div()
                        .id("sidebar_add_game_button")
                        .relative()
                        .size(t.scale.sidebar_item_size())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius.md)
                        .my(t.scale.space_xs())
                        .on_click(move |_, _, cx| {
                            NavigationEntity::update_and_notify(&nav, cx, |nav| {
                                nav.toggle_manifests_drawer();
                            });
                        });

                    if drawer_open {
                        btn = btn
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.accent_primary)
                            .child(
                                svg()
                                    .path("icons/x.svg")
                                    .size(t.scale.icon_md())
                                    .text_color(t.colors.accent_primary),
                            );
                    } else {
                        btn = btn
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .hover(|s| {
                                s.bg(t.colors.bg_surface_hover)
                                    .border_color(t.colors.border_focus)
                            })
                            .child(
                                svg()
                                    .path("icons/plus.svg")
                                    .size(t.scale.icon_md())
                                    .text_color(t.colors.text_primary),
                            );
                    }

                    if no_installs && !drawer_open {
                        let dot = div()
                            .id("sidebar_pulsing_cue")
                            .absolute()
                            .top(t.scale.space_xxs())
                            .right(t.scale.space_xxs())
                            .size(t.scale.pulsing_dot_size())
                            .rounded(t.radius.full)
                            .bg(t.colors.accent_primary)
                            .border_1()
                            .border_color(t.colors.accent_glow);
                        btn = btn.child(dot);
                    }
                    btn
                },
                initial_label,
            )
            .placement(TooltipPlacement::Right)
        })
    }

    fn build_card_tooltip(
        &self,
        card_id: InstallId,
        card_name: String,
        cx: &mut Context<Self>,
    ) -> Entity<TooltipWrapper> {
        let library = self.library.clone();
        let navigation = self.navigation.clone();
        let backend = Arc::clone(&self.backend);
        let menu = self.install_context_menu.clone();

        cx.new(|_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let lib_read = library.read(cx);
                    let card_pos = lib_read.installs.iter().position(|c| c.id == card_id);
                    let card_opt = card_pos.and_then(|idx| lib_read.installs.get(idx));
                    let display_name = card_opt
                        .map(|c| c.display_name.clone())
                        .unwrap_or_else(|| card_id.clone());
                    let is_active = lib_read.active_install_id.as_ref() == Some(&card_id);
                    let drag_idx = card_pos.unwrap_or(0);
                    let icon_path = lib_read.icon_for_install(&card_id);

                    let mut card_item = div()
                        .id(ElementId::Name(format!("sidebar_game_{card_id}").into()))
                        .relative()
                        .size(t.scale.sidebar_item_size())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius.md)
                        .overflow_hidden();

                    if is_active {
                        card_item = card_item
                            .bg(t.colors.bg_surface_elevated)
                            .border_2()
                            .border_color(t.colors.accent_primary);
                    } else {
                        card_item = card_item
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .hover(|s| {
                                s.bg(t.colors.bg_surface_hover)
                                    .border_color(t.colors.border_focus)
                            });
                    }

                    let icon_radius = inner_corner_radius(
                        t.radius.md,
                        if is_active {
                            t.scale.border_focus()
                        } else {
                            t.scale.border_thin()
                        },
                    );
                    card_item = card_item.child(render_game_icon(
                        icon_path,
                        t.scale.icon_lg(),
                        icon_radius,
                        &t,
                    ));

                    // Left Click -> Select game
                    let backend_click = Arc::clone(&backend);
                    let id_click = card_id.clone();
                    card_item = card_item.on_click(move |_, _, cx| {
                        let id = id_click.clone();
                        let b = Arc::clone(&backend_click);
                        cx.spawn(async move |_cx| {
                            let _ = b.select_install(&id).await;
                        })
                        .detach();
                    });

                    // Right Click -> Open InstallContextMenu
                    let menu_rmb = menu.clone();
                    let nav_rmb = navigation.clone();
                    let id_rmb = card_id.clone();
                    card_item = card_item.on_mouse_down(
                        MouseButton::Right,
                        move |event: &MouseDownEvent, _win, cx| {
                            cx.stop_propagation();
                            let id = id_rmb.clone();
                            let anchor_y: Pixels = event.position.y;
                            menu_rmb.update(cx, |menu, cx| {
                                menu.set_target(Some(id), anchor_y, cx);
                            });
                            NavigationEntity::update_and_notify(&nav_rmb, cx, |nav| {
                                nav.set_context_menu(true);
                            });
                        },
                    );

                    // Drag and Drop reordering resolving both indices dynamically by install ID
                    let drag_payload = DraggedInstall {
                        id: card_id.clone(),
                        index: drag_idx,
                    };
                    let preview_name = display_name;
                    let backend_drop = Arc::clone(&backend);
                    let lib_drop = library.clone();
                    let target_id = card_id.clone();

                    card_item
                        .on_drag(drag_payload, move |_dragged, _offset, _window, cx| {
                            let name: SharedString = preview_name.clone().into();
                            cx.new(|_| DragPreviewView { display_name: name })
                        })
                        .on_drag_over::<DraggedInstall>(|style, _dragged, _window, cx| {
                            let t = *cx.tokens();
                            style.border_color(t.colors.accent_primary)
                        })
                        .on_drop::<DraggedInstall>(move |dragged: &DraggedInstall, _window, cx| {
                            let current_ids: Vec<InstallId> = lib_drop
                                .read(cx)
                                .installs
                                .iter()
                                .map(|c| c.id.clone())
                                .collect();
                            let Some(from_idx) =
                                current_ids.iter().position(|id| id == &dragged.id)
                            else {
                                return;
                            };
                            let Some(to_idx) = current_ids.iter().position(|id| id == &target_id)
                            else {
                                return;
                            };
                            let reordered = compute_reordered_ids(&current_ids, from_idx, to_idx);
                            if reordered == current_ids {
                                return;
                            }
                            let b = Arc::clone(&backend_drop);
                            cx.spawn(async move |_cx| {
                                let _ = b.reorder_installs(reordered).await;
                            })
                            .detach();
                        })
                },
                card_name,
            )
            .placement(TooltipPlacement::Right)
        })
    }

    fn sync_card_tooltips(&mut self, notify_existing: bool, cx: &mut Context<Self>) {
        let installs: Vec<(InstallId, String)> = self
            .library
            .read(cx)
            .installs
            .iter()
            .map(|c| (c.id.clone(), c.display_name.clone()))
            .collect();

        let valid_ids: HashSet<&str> = installs.iter().map(|(id, _)| id.as_str()).collect();
        self.card_tooltips
            .retain(|id, _| valid_ids.contains(id.as_str()));

        for (id, name) in installs {
            if let Some(existing) = self.card_tooltips.get(&id) {
                existing.update(cx, |tip, cx| {
                    tip.set_text(name, cx);
                    if notify_existing {
                        cx.notify();
                    }
                });
            } else {
                let tooltip = self.build_card_tooltip(id.clone(), name, cx);
                self.card_tooltips.insert(id, tooltip);
            }
        }
    }

    fn sync_nav_tooltips(&self, cx: &mut Context<Self>) {
        let drawer_open = self.navigation.read(cx).manifests_drawer_open;
        let add_label = if drawer_open {
            "Close Game Catalog"
        } else {
            "Add Game / Browse Catalog"
        };
        self.add_tooltip.update(cx, |tip, cx| {
            tip.set_text(add_label, cx);
            cx.notify();
        });
    }
}

impl Render for Sidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let install_ids: Vec<(InstallId, String)> = self
            .library
            .read(cx)
            .installs
            .iter()
            .map(|c| (c.id.clone(), c.display_name.clone()))
            .collect();

        let rail = div()
            .id("persistent_sidebar")
            .w(t.scale.sidebar_width())
            .top_0()
            .bottom_0()
            .left_0()
            .absolute()
            .flex()
            .flex_col()
            .items_center()
            .py(t.scale.space_sm())
            .bg(t.colors.bg_sidebar)
            .border_r_1()
            .border_color(t.colors.border_divider)
            .child(self.brand_tooltip.clone())
            .child(self.add_tooltip.clone())
            .child(
                div()
                    .h(t.scale.border_thin())
                    .w_3_4()
                    .bg(t.colors.border_divider)
                    .my(t.scale.space_xxs()),
            );

        let mut cards_container = div()
            .id("sidebar_game_list")
            .flex_1()
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.scale.space_xs());

        for (card_id, card_name) in install_ids {
            if !self.card_tooltips.contains_key(&card_id) {
                let tooltip = self.build_card_tooltip(card_id.clone(), card_name, cx);
                self.card_tooltips.insert(card_id.clone(), tooltip);
            }
            if let Some(card_tooltip) = self.card_tooltips.get(&card_id) {
                cards_container = cards_container.child(card_tooltip.clone());
            }
        }

        rail.child(cards_container)
    }
}
