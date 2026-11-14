//! Persistent 64px vertical sidebar with drag-drop reordering, active status, and nav links.

use std::sync::Arc;

use gpui::{
    AppContext, Context, ElementId, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, div, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{InstallId, Route};
use hyperx_ui_kit::charts::CircularProgressRing;
use hyperx_ui_kit::tooltip::TooltipWrapper;
use hyperx_ui_kit::ThemeExt;

use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::queue::QueueUiEntity;
use crate::views::compute_reordered_ids;
use crate::views::install_context_menu::InstallContextMenu;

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

/// Fixed 64px persistent vertical navigation rail.
pub struct Sidebar {
    backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    navigation: Entity<NavigationEntity>,
    queue: Entity<QueueUiEntity>,
    install_context_menu: Entity<InstallContextMenu>,
}

impl Sidebar {
    /// Creates a new `Sidebar` entity.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        queue: Entity<QueueUiEntity>,
        install_context_menu: Entity<InstallContextMenu>,
    ) -> Self {
        Self {
            backend,
            library,
            navigation,
            queue,
            install_context_menu,
        }
    }
}

impl Render for Sidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let library_read = self.library.read(cx);
        let installs = library_read.installs.clone();
        let active_id = library_read.active_install_id.clone();
        let no_installs = installs.is_empty();

        let nav_read = self.navigation.read(cx);
        let active_route = nav_read.route;
        let drawer_open = nav_read.manifests_drawer_open;

        let queue_read = self.queue.read(cx);
        let running_job_count = if queue_read.snapshot.running.is_some() {
            1
        } else {
            0
        };
        let active_jobs_count = running_job_count + queue_read.snapshot.queued.len();
        let total_progress = queue_read
            .snapshot
            .running
            .as_ref()
            .map(|job| job.progress)
            .unwrap_or(0.0);

        let mut rail = div()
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

        // Top Brand Mark
        let nav_brand = self.navigation.clone();
        let brand_tooltip = cx.new(|_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let nav = nav_brand.clone();
                    div()
                        .id("sidebar_brand_mark")
                        .size(t.scale.sidebar_item_size())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius.md)
                        .hover(|s| s.bg(t.colors.bg_surface_hover))
                        .on_click(move |_, _, cx| {
                            nav.update(cx, |nav, _| {
                                nav.navigate_to(Route::Home);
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
        });
        rail = rail.child(brand_tooltip);

        // Add Game / Toggle Manifests Drawer button
        let nav_drawer = self.navigation.clone();
        let add_tooltip = cx.new(move |_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let nav = nav_drawer.clone();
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
                            nav.update(cx, |nav, _| {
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
                if drawer_open {
                    "Close Game Catalog"
                } else {
                    "Add Game / Browse Catalog"
                },
            )
        });
        rail = rail.child(add_tooltip);

        // Divider
        rail = rail.child(
            div()
                .h(t.scale.border_thin())
                .w_3_4()
                .bg(t.colors.border_divider)
                .my(t.scale.space_xxs()),
        );

        // Middle: Game Cards List with drag-drop reordering
        let mut cards_container = div()
            .id("sidebar_game_list")
            .flex_1()
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.scale.space_xs());

        for (idx, card) in installs.iter().enumerate() {
            let is_active = Some(&card.id) == active_id.as_ref();
            let card_id = card.id.clone();
            let card_name = card.display_name.clone();

            let nav_card = self.navigation.clone();
            let backend_card = Arc::clone(&self.backend);
            let menu_card = self.install_context_menu.clone();
            let lib_card = self.library.clone();
            let card_id_for_tip = card_id.clone();
            let card_name_for_tip = card_name.clone();

            let card_tooltip = cx.new(move |_| {
                TooltipWrapper::new(
                    move |_, cx| {
                        let t = *cx.tokens();
                        let initial = card_name_for_tip
                            .chars()
                            .next()
                            .map(|c| c.to_uppercase().to_string())
                            .unwrap_or_else(|| "G".to_string());

                        let mut card_item = div()
                            .id(ElementId::Name(format!("sidebar_game_{}", card_id_for_tip).into()))
                            .relative()
                            .size(t.scale.sidebar_item_size())
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(t.radius.md);

                        if is_active {
                            card_item = card_item
                                .bg(t.colors.bg_surface_elevated)
                                .border_1()
                                .border_color(t.colors.accent_primary)
                                .text_color(t.colors.text_primary);

                            let active_indicator = div()
                                .id("active_game_strip")
                                .absolute()
                                .left_0()
                                .top(t.scale.space_xs())
                                .bottom(t.scale.space_xs())
                                .w(t.scale.space_xxs())
                                .bg(t.colors.accent_primary)
                                .rounded_r(t.radius.xs);
                            card_item = card_item.child(active_indicator);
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

                        let letter_icon = div()
                            .text_size(t.typography.body())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(if is_active {
                                t.colors.text_primary
                            } else {
                                t.colors.text_secondary
                            })
                            .child(initial);
                        card_item = card_item.child(letter_icon);

                        // Left Click -> Select game
                        let nav_click = nav_card.clone();
                        let backend_click = Arc::clone(&backend_card);
                        let id_click = card_id_for_tip.clone();
                        card_item = card_item.on_click(move |_, _, cx| {
                            let id = id_click.clone();
                            nav_click.update(cx, |nav, _| {
                                nav.navigate_to(Route::Home);
                            });
                            let b = Arc::clone(&backend_click);
                            cx.spawn(async move |_cx| {
                                let _ = b.select_install(&id).await;
                            })
                            .detach();
                        });

                        // Right Click -> Open InstallContextMenu
                        let menu_rmb = menu_card.clone();
                        let nav_rmb = nav_card.clone();
                        let id_rmb = card_id_for_tip.clone();
                        card_item = card_item.on_mouse_down(
                            MouseButton::Right,
                            move |event: &MouseDownEvent, _win, cx| {
                                cx.stop_propagation();
                                let id = id_rmb.clone();
                                let anchor_y: Pixels = event.position.y;
                                menu_rmb.update(cx, |menu, cx| {
                                    menu.set_target(Some(id), anchor_y, cx);
                                });
                                nav_rmb.update(cx, |nav, _| {
                                    nav.set_context_menu(true);
                                });
                            },
                        );

                        // Drag and Drop reordering
                        let drag_payload = DraggedInstall {
                            id: card_id_for_tip.clone(),
                            index: idx,
                        };
                        let preview_name = card_name_for_tip.clone();
                        let backend_drop = Arc::clone(&backend_card);
                        let lib_drop = lib_card.clone();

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
                                let current_installs = &lib_drop.read(cx).installs;
                                let current_ids: Vec<InstallId> =
                                    current_installs.iter().map(|c| c.id.clone()).collect();
                                let reordered =
                                    compute_reordered_ids(&current_ids, dragged.index, idx);
                                let b = Arc::clone(&backend_drop);
                                cx.spawn(async move |_cx| {
                                    let _ = b.reorder_installs(reordered).await;
                                })
                                .detach();
                            })
                    },
                    card_name,
                )
            });

            cards_container = cards_container.child(card_tooltip);
        }

        rail = rail.child(cards_container);

        // Bottom Nav Stack
        let mut bottom_nav = div()
            .id("sidebar_bottom_nav")
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.scale.space_xs())
            .pt(t.scale.space_xs())
            .border_t_1()
            .border_color(t.colors.border_divider);

        // 1. Downloads nav button with CircularProgressRing and badge
        let is_downloads_active = active_route == Route::Downloads;
        let nav_dl = self.navigation.clone();
        let dl_label = if active_jobs_count > 0 {
            format!("Downloads ({active_jobs_count} active)")
        } else {
            "Downloads".to_string()
        };

        let downloads_tooltip = cx.new(move |_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let nav = nav_dl.clone();
                    let mut btn = div()
                        .id("nav_downloads_button")
                        .relative()
                        .size(t.scale.sidebar_item_size())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius.md)
                        .on_click(move |_, _, cx| {
                            nav.update(cx, |nav, _| {
                                nav.navigate_to(Route::Downloads);
                            });
                        });

                    if is_downloads_active {
                        btn = btn
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.accent_primary);
                    } else {
                        btn = btn.hover(|s| s.bg(t.colors.bg_surface_hover));
                    }

                    if active_jobs_count > 0 {
                        btn = btn.child(
                            CircularProgressRing::new(total_progress)
                                .size(t.scale.ring_size())
                                .track_color(t.colors.ring_track)
                                .fill_color(t.colors.ring_fill),
                        );

                        let badge = div()
                            .id("downloads_badge")
                            .absolute()
                            .top(t.scale.space_xxs())
                            .right(t.scale.space_xxs())
                            .size(t.scale.badge_size())
                            .rounded(t.radius.full)
                            .bg(t.colors.accent_primary)
                            .text_color(t.colors.text_on_accent)
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::BOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(active_jobs_count.to_string());
                        btn = btn.child(badge);
                    } else {
                        btn = btn.child(
                            svg()
                                .path("icons/download.svg")
                                .size(t.scale.icon_md())
                                .text_color(if is_downloads_active {
                                    t.colors.accent_primary
                                } else {
                                    t.colors.text_secondary
                                }),
                        );
                    }
                    btn
                },
                dl_label,
            )
        });
        bottom_nav = bottom_nav.child(downloads_tooltip);

        // 2. Runners nav button
        let is_runners_active = active_route == Route::Runners;
        let nav_run = self.navigation.clone();
        let runners_tooltip = cx.new(move |_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let nav = nav_run.clone();
                    let mut btn = div()
                        .id("nav_runners_button")
                        .size(t.scale.sidebar_item_size())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius.md)
                        .on_click(move |_, _, cx| {
                            nav.update(cx, |nav, _| {
                                nav.navigate_to(Route::Runners);
                            });
                        });

                    if is_runners_active {
                        btn = btn
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.accent_primary);
                    } else {
                        btn = btn.hover(|s| s.bg(t.colors.bg_surface_hover));
                    }

                    btn = btn.child(
                        svg()
                            .path("icons/cpu.svg")
                            .size(t.scale.icon_md())
                            .text_color(if is_runners_active {
                                t.colors.accent_primary
                            } else {
                                t.colors.text_secondary
                            }),
                    );
                    btn
                },
                "Runners & Compatibility",
            )
        });
        bottom_nav = bottom_nav.child(runners_tooltip);

        // 3. Settings nav button
        let is_settings_active = active_route == Route::Settings;
        let nav_sett = self.navigation.clone();
        let settings_tooltip = cx.new(move |_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let nav = nav_sett.clone();
                    let mut btn = div()
                        .id("nav_settings_button")
                        .size(t.scale.sidebar_item_size())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius.md)
                        .on_click(move |_, _, cx| {
                            nav.update(cx, |nav, _| {
                                nav.navigate_to(Route::Settings);
                            });
                        });

                    if is_settings_active {
                        btn = btn
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.accent_primary);
                    } else {
                        btn = btn.hover(|s| s.bg(t.colors.bg_surface_hover));
                    }

                    btn = btn.child(
                        svg()
                            .path("icons/settings.svg")
                            .size(t.scale.icon_md())
                            .text_color(if is_settings_active {
                                t.colors.accent_primary
                            } else {
                                t.colors.text_secondary
                            }),
                    );
                    btn
                },
                "Settings",
            )
        });
        bottom_nav = bottom_nav.child(settings_tooltip);

        rail.child(bottom_nav)
    }
}
