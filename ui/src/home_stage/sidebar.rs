//! Persistent vertical game dock rail on the left with grayscale uninstalled icons,
//! drag-drop reordering for installed games, and direct page switching.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, ElementId, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, div, svg,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_domain::{InstallId, MainView};
use dolphin_components::focus::{
    FocusDirection, FocusEngine, FocusGroup, FocusNode, FocusNodeId, FocusRole, SpilloverPolicy,
    is_node_visually_focused,
};
use dolphin_components::tokens::{DesignTokens, csd, focus_glow_shadow};
use dolphin_components::tooltip::{TooltipPlacement, TooltipWrapper};
use dolphin_components::{ActiveLocale, ComponentSfxEvent, LocaleExt, ThemeExt};

use dolphin_app_state::pick_game_icon_path;
use dolphin_home_stage::compute_reordered_ids;

use crate::entities::{LibraryEntity, NavigationEntity};
use crate::home_stage::install_context_menu::InstallContextMenu;
use crate::{inner_corner_radius, render_game_icon_with_grayscale};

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

/// Returns the component SFX event for activating the sidebar Library toggle button.
fn library_toggle_component_sfx(is_library_open: bool, can_show_stage: bool) -> ComponentSfxEvent {
    if is_library_open && can_show_stage {
        ComponentSfxEvent::Back
    } else {
        ComponentSfxEvent::Confirm
    }
}

/// Fixed-width persistent vertical game dock rail on the left.
pub struct Sidebar {
    backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    navigation: Entity<NavigationEntity>,
    install_context_menu: Entity<InstallContextMenu>,
    library_btn_tooltip: Entity<TooltipWrapper>,
    card_tooltips: HashMap<String, Entity<TooltipWrapper>>,
    scroll_handle: ScrollHandle,
}

impl Sidebar {
    /// Creates a new `Sidebar` entity and registers reactive store observers.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        install_context_menu: Entity<InstallContextMenu>,
        cx: &mut Context<Self>,
    ) -> Self {
        let nav_for_lib_btn = navigation.clone();
        let lib_for_lib_btn = library.clone();
        let library_label = cx.tr("library.title");
        let library_btn_tooltip = cx.new(|_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let is_active = nav_for_lib_btn.read(cx).main_view == MainView::Library;
                    let can_show_stage = {
                        let lib = lib_for_lib_btn.read(cx);
                        !lib.installs.is_empty()
                            || lib.active_install_id.is_some()
                            || lib.selected_catalog_game_id.is_some()
                    };
                    let node_id = FocusNodeId::from("sidebar_library_btn");
                    let is_focused = is_node_visually_focused(cx, &node_id);
                    let cell_color = if is_active || is_focused {
                        t.colors.accent_primary
                    } else {
                        t.colors.text_primary
                    };

                    let mut btn = div()
                        .id("sidebar_library_btn")
                        .size(t.scale.sidebar_item_size())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius.md)
                        .cursor_pointer();

                    if is_focused {
                        btn = btn
                            .bg(t.colors.bg_surface_elevated)
                            .border_2()
                            .border_color(t.colors.border_focus)
                            .shadow(focus_glow_shadow(&t));
                    } else if is_active {
                        btn = btn
                            .bg(t.colors.bg_surface_elevated)
                            .border_2()
                            .border_color(t.colors.accent_primary);
                    } else {
                        btn = btn
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .hover(|s| {
                                s.bg(t.colors.bg_surface_hover)
                                    .border_color(t.colors.border_focus)
                            });
                    }

                    let grid_icon = svg()
                        .path("icons/layout-grid.svg")
                        .size(t.scale.icon_md())
                        .text_color(cell_color);

                    let nav_activate = nav_for_lib_btn.clone();
                    let lib_activate = lib_for_lib_btn.clone();
                    let click_id = node_id.clone();
                    let btn = btn.child(grid_icon).on_click(move |_, window, cx| {
                        let _ = FocusEngine::activate_from_pointer(click_id.clone(), window, cx);
                    });

                    // Arriving on Library via directional navigation only emits Focus and does not open it.
                    FocusNode::new(node_id, FocusRole::Action, btn)
                        .focus_enter_sfx(Some(ComponentSfxEvent::Focus))
                        .activate_sfx(Some(library_toggle_component_sfx(
                            is_active,
                            can_show_stage,
                        )))
                        .on_activate(move |_, cx| {
                            let can_show = {
                                let lib = lib_activate.read(cx);
                                !lib.installs.is_empty()
                                    || lib.active_install_id.is_some()
                                    || lib.selected_catalog_game_id.is_some()
                            };
                            let is_open = nav_activate.read(cx).main_view == MainView::Library;
                            NavigationEntity::update_and_notify(&nav_activate, cx, |nav| {
                                if is_open && can_show {
                                    nav.show_game_stage();
                                } else {
                                    nav.open_library();
                                }
                            });
                        })
                },
                library_label,
            )
            .placement(TooltipPlacement::Right)
        });

        let mut sidebar = Self {
            backend,
            library: library.clone(),
            navigation: navigation.clone(),
            install_context_menu,
            library_btn_tooltip,
            card_tooltips: HashMap::new(),
            scroll_handle: ScrollHandle::new(),
        };

        sidebar.sync_card_tooltips(false, cx);

        cx.observe(&library, |this, _, cx| {
            this.sync_card_tooltips(true, cx);
            cx.notify();
        })
        .detach();

        cx.observe(&navigation, |this, _, cx| {
            this.library_btn_tooltip.update(cx, |_, cx| cx.notify());
            for tip in this.card_tooltips.values() {
                tip.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|this, cx| {
            this.library_btn_tooltip.update(cx, |_, cx| cx.notify());
            for tip in this.card_tooltips.values() {
                tip.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        })
        .detach();

        cx.observe_global::<ActiveLocale>(|this, cx| {
            let lib_label = cx.tr("library.title");
            this.library_btn_tooltip
                .update(cx, |tip, cx| tip.set_text(lib_label, cx));
            cx.notify();
        })
        .detach();

        sidebar
    }

    fn build_dock_tooltip(
        &self,
        dock_key: String,
        game_id: String,
        install_id: Option<InstallId>,
        initial_label: String,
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

                    let resolved_install = install_id
                        .as_ref()
                        .and_then(|iid| lib_read.installs.iter().position(|c| &c.id == iid))
                        .or_else(|| lib_read.installs.iter().position(|c| c.game_id == game_id));

                    let (is_installed, is_active, display_name, drag_idx, icon_path, active_iid) =
                        if let Some(pos) = resolved_install {
                            let card = &lib_read.installs[pos];
                            let in_game_stage =
                                navigation.read(cx).main_view == MainView::GameStage;
                            let active =
                                in_game_stage && lib_read.active_install_id.as_ref() == Some(&card.id);
                            let is_really_installed =
                                card.is_local_game || card.installed_version != "0.0.0";
                            let icon = lib_read.icon_for_install(&card.id);
                            (
                                is_really_installed,
                                active,
                                card.display_name.clone(),
                                pos,
                                icon,
                                Some(card.id.clone()),
                            )
                        } else {
                            let cat = lib_read.catalog.iter().find(|g| g.id == game_id);
                            let in_game_stage =
                                navigation.read(cx).main_view == MainView::GameStage;
                            let active = in_game_stage
                                && lib_read.active_install_id.is_none()
                                && lib_read.selected_catalog_game_id.as_deref()
                                    == Some(game_id.as_str());
                            let icon = pick_game_icon_path([cat.and_then(|g| g.icon_url.as_deref())]);
                            let name = cat
                                .map(|g| g.title.clone())
                                .unwrap_or_else(|| game_id.clone());
                            (false, active, name, 0, icon, None)
                        };

                    let node_id = FocusNodeId::new(format!("sidebar_game_{dock_key}"));
                    let is_focused = is_node_visually_focused(cx, &node_id);

                    let mut card_item = div()
                        .id(ElementId::Name(format!("sidebar_game_{dock_key}").into()))
                        .relative()
                        .size(t.scale.sidebar_item_size())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius.md)
                        .overflow_hidden()
                        .cursor_pointer();

                    if is_focused {
                        // Keep focused surface fully opaque (even for uninstalled icons) to avoid glow bleed.
                        card_item = card_item
                            .bg(t.colors.bg_surface_elevated)
                            .border_2()
                            .border_color(t.colors.border_focus)
                            .shadow(focus_glow_shadow(&t));
                    } else if is_active {
                        card_item = card_item
                            .bg(t.colors.bg_surface_elevated)
                            .border_2()
                            .border_color(t.colors.accent_primary);
                    } else {
                        card_item = card_item
                            .bg(t.colors.bg_surface)
                            .border_1()
                            .border_color(t.colors.border_subtle);
                        if !is_installed {
                            card_item = card_item.opacity(0.65).hover(|s| {
                                s.bg(t.colors.bg_surface_hover)
                                    .border_color(t.colors.border_focus)
                                    .opacity(0.95)
                            });
                        } else {
                            card_item = card_item.hover(|s| {
                                s.bg(t.colors.bg_surface_hover)
                                    .border_color(t.colors.border_focus)
                            });
                        }
                    }

                    let icon_radius = inner_corner_radius(
                        t.radius.md,
                        if is_active || is_focused {
                            t.scale.border_focus()
                        } else {
                            t.scale.border_thin()
                        },
                    );
                    card_item = card_item.child(render_game_icon_with_grayscale(
                        icon_path,
                        t.scale.icon_lg(),
                        icon_radius,
                        !is_installed,
                        &t,
                    ));

                    // Left Click -> Switch directly to game page via unified FocusEngine pointer sync.
                    let click_node_id = node_id.clone();
                    card_item = card_item.on_click(move |_, window, cx| {
                        let _ = FocusEngine::activate_from_pointer(click_node_id.clone(), window, cx);
                    });

                    let select_game = {
                        let backend_sel = Arc::clone(&backend);
                        let lib_sel = library.clone();
                        let nav_sel = navigation.clone();
                        let gid_sel = game_id.clone();
                        let iid_sel = active_iid.clone();
                        std::rc::Rc::new(move |_win: &mut Window, cx: &mut gpui::App| {
                            NavigationEntity::update_and_notify(&nav_sel, cx, |nav| {
                                nav.show_game_stage();
                            });
                            if let Some(id) = iid_sel.clone() {
                                lib_sel.update(cx, |lib, cx| {
                                    if lib.select_install_optimistic(&id) {
                                        cx.notify();
                                    }
                                });
                                let b = Arc::clone(&backend_sel);
                                cx.spawn(async move |_cx| {
                                    let _ = b.select_install(&id).await;
                                })
                                .detach();
                            } else {
                                let gid = gid_sel.clone();
                                lib_sel.update(cx, |lib, cx| {
                                    lib.select_catalog_game(gid);
                                    cx.notify();
                                });
                            }
                        })
                    };
                    let on_focus_sel = std::rc::Rc::clone(&select_game);
                    let on_activate_sel = select_game;

                    let card_with_dnd = if let Some(iid) = active_iid {
                        // Right Click -> Open InstallContextMenu
                        let menu_rmb = menu.clone();
                        let nav_rmb = navigation.clone();
                        let id_rmb = iid.clone();
                        card_item = card_item.on_mouse_down(
                            MouseButton::Right,
                            move |event: &MouseDownEvent, _win, cx| {
                                cx.stop_propagation();
                                dolphin_components::emit_component_sfx(
                                    cx,
                                    ComponentSfxEvent::Confirm,
                                );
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

                        // Drag and Drop reordering for installed games
                        let drag_payload = DraggedInstall {
                            id: iid.clone(),
                            index: drag_idx,
                        };
                        let preview_name = display_name;
                        let backend_drop = Arc::clone(&backend);
                        let lib_drop = library.clone();
                        let target_id = iid;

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
                                let Some(to_idx) =
                                    current_ids.iter().position(|id| id == &target_id)
                                else {
                                    return;
                                };
                                let reordered =
                                    compute_reordered_ids(&current_ids, from_idx, to_idx);
                                if reordered == current_ids {
                                    return;
                                }
                                let b = Arc::clone(&backend_drop);
                                cx.spawn(async move |_cx| {
                                    let _ = b.reorder_installs(reordered).await;
                                })
                                .detach();
                            })
                            .into_any_element()
                    } else {
                        card_item.into_any_element()
                    };

                    FocusNode::new(node_id, FocusRole::Tab, card_with_dnd)
                        .active_item(is_active)
                        .enter_content_group("classic.actions")
                        .focus_enter_sfx(Some(ComponentSfxEvent::Move))
                        .activate_sfx(Some(ComponentSfxEvent::Move))
                        .on_focus_change(move |w, cx| on_focus_sel(w, cx))
                        .on_activate(move |w, cx| on_activate_sel(w, cx))
                },
                initial_label,
            )
            .placement(TooltipPlacement::Right)
        })
    }

    fn dock_entries(&self, cx: &Context<Self>) -> Vec<(String, String, Option<InstallId>, String)> {
        let lib_read = self.library.read(cx);
        build_sidebar_dock_entries(&lib_read.installs, &lib_read.catalog)
    }

    fn sync_card_tooltips(&mut self, notify_existing: bool, cx: &mut Context<Self>) {
        let entries = self.dock_entries(cx);
        let valid_keys: HashSet<&str> = entries.iter().map(|(k, _, _, _)| k.as_str()).collect();
        self.card_tooltips
            .retain(|k, _| valid_keys.contains(k.as_str()));

        for (key, gid, iid, label) in entries {
            if let Some(existing) = self.card_tooltips.get(&key) {
                existing.update(cx, |tip, cx| {
                    tip.set_text(label, cx);
                    if notify_existing {
                        cx.notify();
                    }
                });
            } else {
                let tooltip = self.build_dock_tooltip(key.clone(), gid, iid, label, cx);
                self.card_tooltips.insert(key, tooltip);
            }
        }
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let chrome_geom = crate::root_shell::window_chrome::WindowChromeGeometry::from_window(window);
        let radius = csd::corner_radius(&t);
        let [r_tl, _, _, _] = chrome_geom.rounded_corners;
        let entries = self.dock_entries(cx);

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
            .gap(t.scale.space_xs())
            .py(t.scale.space_sm())
            .bg(t.colors.bg_sidebar)
            .when(r_tl, |d| d.rounded_tl(radius))
            .border_r_1()
            .border_color(t.colors.border_divider);

        let top_divider = div()
            .w(t.scale.sidebar_item_size())
            .h(t.scale.border_thin())
            .flex_shrink_0()
            .bg(t.colors.border_divider);

        let mut cards_container = div()
            .id("sidebar_game_list")
            .flex_1()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_handle)
            .flex()
            .flex_col()
            .items_center()
            .gap(t.scale.space_xs());

        for (key, gid, iid, label) in entries {
            if !self.card_tooltips.contains_key(&key) {
                let tooltip = self.build_dock_tooltip(key.clone(), gid, iid, label, cx);
                self.card_tooltips.insert(key.clone(), tooltip);
            }
            if let Some(card_tooltip) = self.card_tooltips.get(&key) {
                cards_container = cards_container.child(card_tooltip.clone());
            }
        }

        let rail_content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_center()
            .gap(t.scale.space_xs())
            .child(self.library_btn_tooltip.clone())
            .child(top_divider)
            .child(cards_container);

        rail.child(
            FocusGroup::new("classic.sidebar", rail_content)
                .scroll_handle(self.scroll_handle.clone())
                .spillover(
                    FocusDirection::Right,
                    "classic.actions",
                    SpilloverPolicy::LastFocusedOrNearest,
                ),
        )
    }
}

fn build_sidebar_dock_entries(
    installs: &[dolphin_domain::InstallCard],
    catalog: &[dolphin_domain::GameEntry],
) -> Vec<(String, String, Option<InstallId>, String)> {
    let mut entries: Vec<(String, String, Option<InstallId>, String)> = installs
        .iter()
        .map(|card| {
            (
                format!("inst:{}", card.id),
                card.game_id.clone(),
                Some(card.id.clone()),
                card.display_name.clone(),
            )
        })
        .collect();

    let installed_game_ids: HashSet<&str> = installs.iter().map(|c| c.game_id.as_str()).collect();
    for game in catalog {
        if !installed_game_ids.contains(game.id.as_str()) {
            entries.push((
                format!("cat:{}", game.id),
                game.id.clone(),
                None,
                game.title.clone(),
            ));
        }
    }

    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_adjacent_index_wraps_around_and_handles_empty_or_single() {
        use crate::gamepad::cycle_index;
        assert_eq!(cycle_index(None, 0, 1), None);
        assert_eq!(cycle_index(Some(0), 1, 1), Some(0));
        assert_eq!(cycle_index(Some(0), 1, -1), Some(0));
        assert_eq!(cycle_index(Some(0), 4, -1), Some(3));
        assert_eq!(cycle_index(Some(3), 4, 1), Some(0));
    }

    #[test]
    fn sidebar_dock_entries_append_uninstalled_catalog_games_without_duplicates() {
        let installs = vec![dolphin_domain::InstallCard {
            id: "hsr-1".to_string(),
            game_id: "hsr".to_string(),
            display_name: "Honkai: Star Rail".to_string(),
            installed_version: "4.2.0".to_string(),
            latest_version: "4.2.0".to_string(),
            icon_path: None,
            background_image_path: None,
            has_custom_background: false,
            sort_order: 0,
            is_local_game: false,
            last_played_at: None,
        }];
        let catalog = vec![
            dolphin_domain::GameEntry {
                id: "hsr".to_string(),
                title: "Honkai: Star Rail".to_string(),
                description: String::new(),
                icon_url: None,
                background_image_path: None,
                latest_version: "4.2.0".to_string(),
                installed: true,
                overview: Default::default(),
                download_size_bytes: 0,
                installed_size_bytes: 0,
            },
            dolphin_domain::GameEntry {
                id: "genshin".to_string(),
                title: "Genshin Impact".to_string(),
                description: String::new(),
                icon_url: None,
                background_image_path: None,
                latest_version: "5.6.0".to_string(),
                installed: false,
                overview: Default::default(),
                download_size_bytes: 0,
                installed_size_bytes: 0,
            },
        ];

        let entries = build_sidebar_dock_entries(&installs, &catalog);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "inst:hsr-1");
        assert_eq!(entries[0].2.as_deref(), Some("hsr-1"));
        assert_eq!(entries[1].0, "cat:genshin");
        assert_eq!(entries[1].1, "genshin");
        assert_eq!(entries[1].2, None);
    }

    #[test]
    fn library_toggle_component_sfx_plays_back_when_closing_and_confirm_when_opening() {
        assert_eq!(
            library_toggle_component_sfx(false, true),
            ComponentSfxEvent::Confirm
        );
        assert_eq!(
            library_toggle_component_sfx(true, false),
            ComponentSfxEvent::Confirm
        );
        assert_eq!(
            library_toggle_component_sfx(true, true),
            ComponentSfxEvent::Back
        );
    }
}
