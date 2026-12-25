//! Floating right-click context menu anchored to sidebar game cards.

use std::sync::Arc;

use gpui::{
    Anchor, Context, Entity, FocusHandle, InteractiveElement, IntoElement, Pixels, Render, Window,
    div, point,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_domain::{ActivePopup, GameAction, GameSettingTab, InstallId};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::{ActionMenuItem, ActionMenuPanel, ActiveLocale, LocaleExt, ThemeExt};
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
    focus_handle: FocusHandle,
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
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
            .detach();

        Self {
            target_install_id,
            anchor_y,
            selected_idx: 0,
            focus_handle: cx.focus_handle(),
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

        let gamepad_active = current_input_mode(cx) == InputMode::Gamepad;
        let selected_idx = self.selected_idx;
        let entity = cx.entity();

        let make_item = |idx: usize,
                         id: &'static str,
                         label: &'static str,
                         icon_path: Option<&'static str>,
                         icon_color: Option<gpui::Hsla>,
                         muted: bool,
                         danger: bool,
                         divider_before: bool| {
            let entity = entity.clone();
            let mut item = ActionMenuItem::new(label, move |_, cx| {
                entity.update(cx, |this, cx| this.execute_action(idx, cx));
            })
            .id(id)
            .muted(muted)
            .danger(danger)
            .divider_before(divider_before);
            if let Some(path) = icon_path {
                item = item.icon(path);
            }
            if let Some(color) = icon_color {
                item = item.icon_color(color);
            }
            item
        };

        let items = vec![
            make_item(
                0,
                "context_action_launch",
                cx.tr("home.ctx_launch_game"),
                Some("icons/play.svg"),
                Some(t.colors.accent_primary),
                false,
                false,
                false,
            ),
            make_item(
                1,
                "context_action_settings",
                cx.tr("home.ctx_game_settings"),
                Some("icons/settings.svg"),
                Some(t.colors.text_secondary),
                false,
                false,
                false,
            ),
            make_item(
                2,
                "context_action_files",
                cx.tr("home.ctx_manage_files"),
                Some("icons/folder.svg"),
                Some(t.colors.text_secondary),
                false,
                false,
                false,
            ),
            make_item(
                3,
                "context_action_move_up",
                cx.tr("home.ctx_move_up"),
                None,
                None,
                true,
                false,
                true,
            ),
            make_item(
                4,
                "context_action_move_down",
                cx.tr("home.ctx_move_down"),
                None,
                None,
                true,
                false,
                false,
            ),
            make_item(
                5,
                "context_action_uninstall",
                cx.tr("home.ctx_uninstall"),
                Some("icons/trash.svg"),
                Some(t.colors.danger),
                false,
                true,
                true,
            ),
        ];

        let dismiss_entity = entity.clone();
        let nav_entity = entity.clone();
        let confirm_entity = entity;

        ActionMenuPanel::new("context_menu_card", items)
            .anchor_at(Anchor::TopLeft, point(t.scale.sidebar_width(), clamped_y))
            .width(t.scale.context_menu_width())
            .header(display_name)
            .highlighted_index(Some(selected_idx), gamepad_active)
            .track_focus(self.focus_handle.clone())
            .on_dismiss(move |_, cx| {
                dismiss_entity.update(cx, |this, cx| {
                    crate::play_ui_sfx(cx, UiSfxKind::Back);
                    this.close_menu(cx);
                });
            })
            .on_navigate(move |delta, _, cx| {
                nav_entity.update(cx, |this, cx| {
                    if let Some(next) =
                        cycle_index(Some(this.selected_idx), CONTEXT_MENU_ITEM_COUNT, delta)
                    {
                        this.selected_idx = next;
                        crate::play_ui_sfx(cx, UiSfxKind::Move);
                        cx.notify();
                    }
                });
            })
            .on_confirm(move |_, cx| {
                confirm_entity.update(cx, |this, cx| {
                    this.execute_action(this.selected_idx, cx);
                });
            })
            .into_any_element()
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
