//! Floating right-click context menu anchored to sidebar game cards.

use std::sync::Arc;

use gpui::{
    Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_domain::{ActivePopup, GameAction, GameSettingTab, InstallId};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::ThemeExt;
use dolphin_gamepad::{Direction, GamepadCommand, InputMode};

use dolphin_home_stage::{clamp_context_menu_y, compute_reordered_ids};
use dolphin_ui_sfx::UiSfxKind;

use crate::entities::{LibraryEntity, NavigationEntity};
use crate::gamepad::{current_input_mode, cycle_index};

const CONTEXT_MENU_ITEM_COUNT: usize = 6;

/// Anchored context menu for game management and reordering.
pub struct InstallContextMenu {
    target_install_id: Option<InstallId>,
    anchor_y: Pixels,
    selected_idx: usize,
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
            selected_idx: 0,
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
        self.selected_idx = 0;
        cx.notify();
    }

    /// Closes this context menu in the navigation state.
    fn close_menu(&self, cx: &mut Context<Self>) {
        NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
            nav.set_context_menu(false);
        });
    }

    fn execute_action(&self, idx: usize, cx: &mut Context<Self>) {
        let Some(target_id) = self.target_install_id.clone() else {
            return;
        };
        if idx < CONTEXT_MENU_ITEM_COUNT {
            crate::play_ui_sfx(cx, UiSfxKind::Confirm);
        }
        match idx {
            0 => {
                let backend = Arc::clone(&self.backend);
                cx.spawn(async move |_entity, _cx| {
                    let _ = backend
                        .trigger_game_action(&target_id, GameAction::Launch)
                        .await;
                })
                .detach();
                self.close_menu(cx);
            }
            1 => {
                NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
                    nav.set_context_menu(false);
                    nav.open_popup(ActivePopup::GameSettings {
                        install_id: target_id,
                        initial_tab: GameSettingTab::Launch,
                    });
                });
            }
            2 => {
                NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
                    nav.set_context_menu(false);
                    nav.open_popup(ActivePopup::GameSettings {
                        install_id: target_id,
                        initial_tab: GameSettingTab::Manage,
                    });
                });
            }
            3 => {
                self.reorder_install(&target_id, -1, cx);
                self.close_menu(cx);
            }
            4 => {
                self.reorder_install(&target_id, 1, cx);
                self.close_menu(cx);
            }
            5 => {
                NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
                    nav.set_context_menu(false);
                    nav.open_popup(ActivePopup::GameSettings {
                        install_id: target_id,
                        initial_tab: GameSettingTab::Uninstall,
                    });
                });
            }
            _ => {}
        }
    }

    fn reorder_install(&self, target_id: &InstallId, delta: isize, cx: &mut Context<Self>) {
        let installs = &self.library.read(cx).installs;
        let ids: Vec<InstallId> = installs.iter().map(|c| c.id.clone()).collect();
        if let Some(pos) = ids.iter().position(|id| id == target_id) {
            let next_pos = pos as isize + delta;
            if next_pos >= 0 && (next_pos as usize) < ids.len() {
                let reordered = compute_reordered_ids(&ids, pos, next_pos as usize);
                let backend = Arc::clone(&self.backend);
                cx.spawn(async move |_entity, _cx| {
                    let _ = backend.reorder_installs(reordered).await;
                })
                .detach();
            }
        }
    }

    /// Handles gamepad commands for the install context menu.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.target_install_id.is_none() {
            return false;
        }
        match cmd {
            GamepadCommand::Navigate(Direction::Up) => {
                if let Some(next) = cycle_index(Some(self.selected_idx), CONTEXT_MENU_ITEM_COUNT, -1) {
                    self.selected_idx = next;
                    crate::play_ui_sfx(cx, UiSfxKind::Move);
                    cx.notify();
                }
                true
            }
            GamepadCommand::Navigate(Direction::Down) => {
                if let Some(next) = cycle_index(Some(self.selected_idx), CONTEXT_MENU_ITEM_COUNT, 1) {
                    self.selected_idx = next;
                    crate::play_ui_sfx(cx, UiSfxKind::Move);
                    cx.notify();
                }
                true
            }
            GamepadCommand::Confirm => {
                self.execute_action(self.selected_idx, cx);
                true
            }
            GamepadCommand::Back | GamepadCommand::OpenContextMenu => {
                crate::play_ui_sfx(cx, UiSfxKind::Back);
                self.close_menu(cx);
                true
            }
            _ => false,
        }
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
                crate::play_ui_sfx(cx, UiSfxKind::Back);
                this.close_menu(cx);
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                crate::play_ui_sfx(cx, UiSfxKind::Back);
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

        let gamepad_active = current_input_mode(cx) == InputMode::Gamepad;
        let selected_idx = self.selected_idx;

        // Action 1: Launch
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
            .when(gamepad_active && selected_idx == 0, |s| {
                s.bg(t.colors.bg_surface_hover)
                    .border_1()
                    .border_color(t.colors.border_focus)
            })
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .child(
                svg()
                    .path("icons/play.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.accent_primary),
            )
            .child("Launch Game")
            .on_click(cx.listener(|this, _, _, cx| {
                this.execute_action(0, cx);
            }));
        menu_card = menu_card.child(launch_btn);

        // Action 2: Settings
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
            .when(gamepad_active && selected_idx == 1, |s| {
                s.bg(t.colors.bg_surface_hover)
                    .border_1()
                    .border_color(t.colors.border_focus)
            })
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .child(
                svg()
                    .path("icons/settings.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.text_secondary),
            )
            .child("Game Settings")
            .on_click(cx.listener(|this, _, _, cx| {
                this.execute_action(1, cx);
            }));
        menu_card = menu_card.child(settings_btn);

        // Action 3: Manage Files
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
            .when(gamepad_active && selected_idx == 2, |s| {
                s.bg(t.colors.bg_surface_hover)
                    .border_1()
                    .border_color(t.colors.border_focus)
            })
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .child(
                svg()
                    .path("icons/folder.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.text_secondary),
            )
            .child("Manage Files")
            .on_click(cx.listener(|this, _, _, cx| {
                this.execute_action(2, cx);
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
            .when(gamepad_active && selected_idx == 3, |s| {
                s.bg(t.colors.bg_surface_hover)
                    .border_1()
                    .border_color(t.colors.border_focus)
            })
            .hover(|s| s.bg(t.colors.bg_surface_hover).text_color(t.colors.text_primary))
            .child("Move Up")
            .on_click(cx.listener(|this, _, _, cx| {
                this.execute_action(3, cx);
            }));
        menu_card = menu_card.child(up_btn);

        // Action 5: Move Down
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
            .when(gamepad_active && selected_idx == 4, |s| {
                s.bg(t.colors.bg_surface_hover)
                    .border_1()
                    .border_color(t.colors.border_focus)
            })
            .hover(|s| s.bg(t.colors.bg_surface_hover).text_color(t.colors.text_primary))
            .child("Move Down")
            .on_click(cx.listener(|this, _, _, cx| {
                this.execute_action(4, cx);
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
            .when(gamepad_active && selected_idx == 5, |s| {
                s.bg(t.colors.bg_surface_hover)
                    .border_1()
                    .border_color(t.colors.border_focus)
            })
            .hover(|s| s.bg(t.colors.danger_soft))
            .child(
                svg()
                    .path("icons/trash.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.danger),
            )
            .child("Uninstall...")
            .on_click(cx.listener(|this, _, _, cx| {
                this.execute_action(5, cx);
            }));
        menu_card = menu_card.child(uninstall_btn);

        backdrop.child(menu_card).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_menu_index_cycles_across_all_items() {
        assert_eq!(cycle_index(Some(0), CONTEXT_MENU_ITEM_COUNT, -1), Some(5));
        assert_eq!(cycle_index(Some(5), CONTEXT_MENU_ITEM_COUNT, 1), Some(0));
        assert_eq!(cycle_index(Some(2), CONTEXT_MENU_ITEM_COUNT, 1), Some(3));
    }
}
