//! Floating right-click context menu anchored to sidebar game cards.

use std::sync::Arc;

use gpui::{
    Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render,
    StatefulInteractiveElement, Styled, Window, div, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{ActivePopup, GameAction, GameSettingTab, InstallId};
use hyperx_components::tokens::DesignTokens;
use hyperx_components::ThemeExt;

use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::views::{clamp_context_menu_y, compute_reordered_ids};

/// Anchored context menu for game management and reordering.
pub struct InstallContextMenu {
    target_install_id: Option<InstallId>,
    anchor_y: Pixels,
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    library: Entity<LibraryEntity>,
}

impl InstallContextMenu {
    /// Creates a new `InstallContextMenu` entity and observes library and theme updates.
    pub fn new(
        target_install_id: Option<InstallId>,
        anchor_y: Pixels,
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            target_install_id,
            anchor_y,
            backend,
            navigation,
            library,
        }
    }

    /// Sets the context menu target installation and anchor position.
    pub fn set_target(
        &mut self,
        install_id: Option<InstallId>,
        anchor_y: Pixels,
        cx: &mut Context<Self>,
    ) {
        self.target_install_id = install_id;
        self.anchor_y = anchor_y;
        cx.notify();
    }

    /// Closes this context menu in the navigation state.
    fn close_menu(&self, cx: &mut Context<Self>) {
        NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
            nav.set_context_menu(false);
        });
    }
}

impl Render for InstallContextMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let target_id = match self.target_install_id.clone() {
            Some(id) => id,
            None => return div().id("context_menu_empty").into_any_element(),
        };

        let card_opt = self
            .library
            .read(cx)
            .installs
            .iter()
            .find(|c| c.id == target_id)
            .cloned();

        let display_name = card_opt
            .as_ref()
            .map(|c| c.display_name.clone())
            .unwrap_or_else(|| target_id.to_string());

        // Full-screen backdrop to intercept outside clicks and dismiss
        let backdrop = div()
            .id("context_menu_backdrop")
            .size_full()
            .absolute()
            .inset_0()
            .bg(t.colors.transparent)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_menu(cx);
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_menu(cx);
            }));

        let viewport_height = window.viewport_size().height.as_f32();
        let menu_height = t.scale.context_menu_height_px;
        let margin = t.scale.space_md_px;
        let clamped_y_f32 = clamp_context_menu_y(
            self.anchor_y.as_f32(),
            menu_height,
            viewport_height,
            margin,
        );
        let clamped_y = t.scale.pixels(clamped_y_f32);

        let mut menu_card = div()
            .id("context_menu_card")
            .absolute()
            .left(t.scale.sidebar_width())
            .top(clamped_y)
            .w(t.scale.context_menu_width())
            .bg(t.colors.bg_modal)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.md)
            .p(t.scale.space_xxs())
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            });

        // Header: game name
        let header = div()
            .px(t.scale.space_sm())
            .py(t.scale.space_xs())
            .text_size(t.typography.xs())
            .text_color(t.colors.text_muted)
            .font_weight(gpui::FontWeight::BOLD)
            .child(display_name);
        menu_card = menu_card.child(header);

        // Action 1: Launch
        let id_launch = target_id.clone();
        let backend_launch = Arc::clone(&self.backend);
        let launch_btn = div()
            .id("context_action_launch")
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .px(t.scale.space_sm())
            .py(t.scale.space_xs())
            .rounded(t.radius.sm)
            .text_size(t.typography.sm())
            .text_color(t.colors.text_primary)
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .child(
                svg()
                    .path("icons/play.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.accent_primary),
            )
            .child("Launch Game")
            .on_click(cx.listener(move |this, _, _, cx| {
                let id_clone = id_launch.clone();
                let backend = Arc::clone(&backend_launch);
                cx.spawn(async move |_entity, _cx| {
                    let _ = backend
                        .trigger_game_action(&id_clone, GameAction::Launch)
                        .await;
                })
                .detach();
                this.close_menu(cx);
            }));
        menu_card = menu_card.child(launch_btn);

        // Action 2: Settings
        let id_settings = target_id.clone();
        let settings_btn = div()
            .id("context_action_settings")
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .px(t.scale.space_sm())
            .py(t.scale.space_xs())
            .rounded(t.radius.sm)
            .text_size(t.typography.sm())
            .text_color(t.colors.text_primary)
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .child(
                svg()
                    .path("icons/settings.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.text_secondary),
            )
            .child("Game Settings")
            .on_click(cx.listener(move |this, _, _, cx| {
                let id_clone = id_settings.clone();
                NavigationEntity::update_and_notify(&this.navigation, cx, |nav| {
                    nav.set_context_menu(false);
                    nav.open_popup(ActivePopup::GameSettings {
                        install_id: id_clone,
                        initial_tab: GameSettingTab::General,
                    });
                });
            }));
        menu_card = menu_card.child(settings_btn);

        // Action 3: Manage Files
        let id_files = target_id.clone();
        let files_btn = div()
            .id("context_action_files")
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .px(t.scale.space_sm())
            .py(t.scale.space_xs())
            .rounded(t.radius.sm)
            .text_size(t.typography.sm())
            .text_color(t.colors.text_primary)
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .child(
                svg()
                    .path("icons/folder.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.text_secondary),
            )
            .child("Manage Files")
            .on_click(cx.listener(move |this, _, _, cx| {
                let id_clone = id_files.clone();
                NavigationEntity::update_and_notify(&this.navigation, cx, |nav| {
                    nav.set_context_menu(false);
                    nav.open_popup(ActivePopup::GameSettings {
                        install_id: id_clone,
                        initial_tab: GameSettingTab::Manage,
                    });
                });
            }));
        menu_card = menu_card.child(files_btn);

        // Divider
        menu_card = menu_card.child(
            div()
                .h(t.scale.border_thin())
                .bg(t.colors.border_divider)
                .w_full()
                .my(t.scale.space_xxs()),
        );

        // Action 4: Move Up
        let id_up = target_id.clone();
        let up_btn = div()
            .id("context_action_move_up")
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .px(t.scale.space_sm())
            .py(t.scale.space_xs())
            .rounded(t.radius.sm)
            .text_size(t.typography.sm())
            .text_color(t.colors.text_secondary)
            .hover(|s| s.bg(t.colors.bg_surface_hover).text_color(t.colors.text_primary))
            .child("Move Up")
            .on_click(cx.listener(move |this, _, _, cx| {
                let installs = &this.library.read(cx).installs;
                let ids: Vec<InstallId> = installs.iter().map(|c| c.id.clone()).collect();
                if let Some(pos) = ids.iter().position(|id| id == &id_up)
                    && pos > 0
                {
                    let reordered = compute_reordered_ids(&ids, pos, pos - 1);
                    let backend = Arc::clone(&this.backend);
                    cx.spawn(async move |_entity, _cx| {
                        let _ = backend.reorder_installs(reordered).await;
                    })
                    .detach();
                }
                this.close_menu(cx);
            }));
        menu_card = menu_card.child(up_btn);

        // Action 5: Move Down
        let id_down = target_id.clone();
        let down_btn = div()
            .id("context_action_move_down")
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .px(t.scale.space_sm())
            .py(t.scale.space_xs())
            .rounded(t.radius.sm)
            .text_size(t.typography.sm())
            .text_color(t.colors.text_secondary)
            .hover(|s| s.bg(t.colors.bg_surface_hover).text_color(t.colors.text_primary))
            .child("Move Down")
            .on_click(cx.listener(move |this, _, _, cx| {
                let installs = &this.library.read(cx).installs;
                let ids: Vec<InstallId> = installs.iter().map(|c| c.id.clone()).collect();
                if let Some(pos) = ids.iter().position(|id| id == &id_down)
                    && pos + 1 < ids.len()
                {
                    let reordered = compute_reordered_ids(&ids, pos, pos + 1);
                    let backend = Arc::clone(&this.backend);
                    cx.spawn(async move |_entity, _cx| {
                        let _ = backend.reorder_installs(reordered).await;
                    })
                    .detach();
                }
                this.close_menu(cx);
            }));
        menu_card = menu_card.child(down_btn);

        // Divider
        menu_card = menu_card.child(
            div()
                .h(t.scale.border_thin())
                .bg(t.colors.border_divider)
                .w_full()
                .my(t.scale.space_xxs()),
        );

        // Action 6: Uninstall
        let id_uninstall = target_id.clone();
        let uninstall_btn = div()
            .id("context_action_uninstall")
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .px(t.scale.space_sm())
            .py(t.scale.space_xs())
            .rounded(t.radius.sm)
            .text_size(t.typography.sm())
            .text_color(t.colors.danger)
            .hover(|s| s.bg(t.colors.danger_soft))
            .child(
                svg()
                    .path("icons/trash.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.danger),
            )
            .child("Uninstall...")
            .on_click(cx.listener(move |this, _, _, cx| {
                let id_clone = id_uninstall.clone();
                NavigationEntity::update_and_notify(&this.navigation, cx, |nav| {
                    nav.set_context_menu(false);
                    nav.open_popup(ActivePopup::GameSettings {
                        install_id: id_clone,
                        initial_tab: GameSettingTab::Uninstall,
                    });
                });
            }));
        menu_card = menu_card.child(uninstall_btn);

        backdrop.child(menu_card).into_any_element()
    }
}
