//! Persistent vertical game dock rail on the left with grayscale uninstalled icons,
//! drag-drop reordering for installed games, and direct page switching.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    AppContext, Context, ElementId, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, div,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_domain::InstallId;
use dolphin_components::tokens::DesignTokens;
use dolphin_components::tooltip::{TooltipPlacement, TooltipWrapper};
use dolphin_components::ThemeExt;

use dolphin_app_state::pick_game_icon_path;
use dolphin_home_stage::compute_reordered_ids;

use crate::entities::{LibraryEntity, NavigationEntity};
use crate::gamepad::cycle_index;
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

/// Fixed-width persistent vertical game dock rail on the left.
pub struct Sidebar {
    backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    navigation: Entity<NavigationEntity>,
    install_context_menu: Entity<InstallContextMenu>,
    card_tooltips: HashMap<String, Entity<TooltipWrapper>>,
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
        let mut sidebar = Self {
            backend,
            library: library.clone(),
            navigation: navigation.clone(),
            install_context_menu,
            card_tooltips: HashMap::new(),
        };

        sidebar.sync_card_tooltips(false, cx);

        cx.observe(&library, |this, _, cx| {
            this.sync_card_tooltips(true, cx);
            cx.notify();
        })
        .detach();

        cx.observe(&navigation, |_, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|this, cx| {
            for tip in this.card_tooltips.values() {
                tip.update(cx, |_, cx| cx.notify());
            }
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
                            let active = lib_read.active_install_id.as_ref() == Some(&card.id);
                            let icon = lib_read.icon_for_install(&card.id);
                            (
                                true,
                                active,
                                card.display_name.clone(),
                                pos,
                                icon,
                                Some(card.id.clone()),
                            )
                        } else {
                            let cat = lib_read.catalog.iter().find(|g| g.id == game_id);
                            let active = lib_read.active_install_id.is_none()
                                && lib_read.selected_catalog_game_id.as_deref()
                                    == Some(game_id.as_str());
                            let icon = pick_game_icon_path([cat.and_then(|g| g.icon_url.as_deref())]);
                            let name = cat
                                .map(|g| g.title.clone())
                                .unwrap_or_else(|| game_id.clone());
                            (false, active, name, 0, icon, None)
                        };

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
                    card_item = card_item.child(render_game_icon_with_grayscale(
                        icon_path,
                        t.scale.icon_lg(),
                        icon_radius,
                        !is_installed,
                        &t,
                    ));

                    // Left Click -> Switch directly to game page (installed or uninstalled)
                    let backend_click = Arc::clone(&backend);
                    let lib_click = library.clone();
                    let gid_click = game_id.clone();
                    let iid_click = active_iid.clone();
                    card_item = card_item.on_click(move |_, _, cx| {
                        if let Some(id) = iid_click.clone() {
                            let b = Arc::clone(&backend_click);
                            cx.spawn(async move |_cx| {
                                let _ = b.select_install(&id).await;
                            })
                            .detach();
                        } else {
                            let gid = gid_click.clone();
                            lib_click.update(cx, |lib, cx| {
                                lib.select_catalog_game(gid);
                                cx.notify();
                            });
                        }
                    });

                    if let Some(iid) = active_iid {
                        // Right Click -> Open InstallContextMenu
                        let menu_rmb = menu.clone();
                        let nav_rmb = navigation.clone();
                        let id_rmb = iid.clone();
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
                    } else {
                        card_item
                    }
                },
                initial_label,
            )
            .placement(TooltipPlacement::Right)
        })
    }

    fn dock_entries(&self, cx: &Context<Self>) -> Vec<(String, String, Option<InstallId>, String)> {
        let lib_read = self.library.read(cx);
        let mut items = Vec::new();
        let mut installed_gids = HashSet::new();

        for card in &lib_read.installs {
            installed_gids.insert(card.game_id.clone());
            items.push((
                format!("inst:{}", card.id),
                card.game_id.clone(),
                Some(card.id.clone()),
                card.display_name.clone(),
            ));
        }

        for entry in &lib_read.catalog {
            if !installed_gids.contains(&entry.id) {
                items.push((
                    format!("cat:{}", entry.id),
                    entry.id.clone(),
                    None,
                    format!("{} (Not Installed)", entry.title),
                ));
            }
        }

        items
    }

    /// Selects the adjacent game in the sidebar dock (installed games followed by uninstalled catalog games).
    pub fn select_adjacent_game(&self, delta: isize, cx: &mut Context<Self>) -> bool {
        let entries = self.dock_entries(cx);
        if entries.is_empty() {
            return false;
        }

        let current_idx = {
            let lib_read = self.library.read(cx);
            if let Some(active_id) = lib_read.active_install_id.as_ref() {
                entries
                    .iter()
                    .position(|(_, _, iid, _)| iid.as_ref() == Some(active_id))
            } else if let Some(active_gid) = lib_read.selected_catalog_game_id.as_ref() {
                entries
                    .iter()
                    .position(|(_, gid, iid, _)| iid.is_none() && gid == active_gid)
            } else {
                None
            }
        };

        let Some(next_idx) = cycle_index(current_idx, entries.len(), delta) else {
            return false;
        };

        let (_, gid, iid, _) = entries[next_idx].clone();
        if let Some(id) = iid {
            let backend = Arc::clone(&self.backend);
            cx.spawn(async move |_entity, _cx| {
                let _ = backend.select_install(&id).await;
            })
            .detach();
        } else {
            self.library.update(cx, |lib, cx| {
                lib.select_catalog_game(gid);
                cx.notify();
            });
        }
        true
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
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
            .py(t.scale.space_sm())
            .bg(t.colors.bg_sidebar)
            .border_r_1()
            .border_color(t.colors.border_divider);

        let mut cards_container = div()
            .id("sidebar_game_list")
            .flex_1()
            .w_full()
            .overflow_y_scroll()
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

        rail.child(cards_container)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_adjacent_index_wraps_around_and_handles_empty_or_single() {
        assert_eq!(cycle_index(None, 0, 1), None);
        assert_eq!(cycle_index(Some(0), 1, 1), Some(0));
        assert_eq!(cycle_index(Some(0), 1, -1), Some(0));
        assert_eq!(cycle_index(Some(0), 4, -1), Some(3));
        assert_eq!(cycle_index(Some(3), 4, 1), Some(0));
    }
}
