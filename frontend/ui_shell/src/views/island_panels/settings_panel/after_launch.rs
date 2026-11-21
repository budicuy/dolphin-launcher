//! Unified After Launch settings state, backend persistence, and segmented selector UI.

use std::sync::Arc;

use gpui::{Context, IntoElement, ParentElement, Styled, div};
use hyperx_domain::{AfterLaunchAction, GlobalSettingsPatch};
use hyperx_components::{Button, ButtonSize, ButtonTone, DesignTokens};

use crate::state::settings_helpers::SettingsSyncDiff;

use super::IslandSettingsPanel;

impl IslandSettingsPanel {
    /// Returns the configured [`AfterLaunchAction`] for launching games.
    pub fn after_launch(&self) -> AfterLaunchAction {
        self.after_launch
    }

    /// Synchronizes After Launch state when global settings arrive from the backend.
    pub(super) fn sync_after_launch_from_diff(&mut self, diff: &SettingsSyncDiff) -> bool {
        if let Some(after_launch) = diff.after_launch {
            self.after_launch = after_launch;
            true
        } else {
            false
        }
    }

    /// Updates and persists [`AfterLaunchAction`] from the segmented After Launch pill.
    pub fn set_after_launch(&mut self, action: AfterLaunchAction, cx: &mut Context<Self>) {
        if self.after_launch == action {
            return;
        }
        self.after_launch = action;
        self.last_synced_settings.after_launch = action;
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
            let patch = GlobalSettingsPatch {
                after_launch: Some(action),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        "Failed to update After Launch setting",
                        true,
                        Some(err.to_string()),
                        "ui::settings",
                    );
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Renders the After Launch settings row (`System Tray` default, `Keep Open`, `Exit Launcher`).
    pub(super) fn render_after_launch_row(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let options = [
            (
                "System Tray",
                "settings_lifecycle_system_tray",
                AfterLaunchAction::SystemTray,
            ),
            (
                "Keep Open",
                "settings_lifecycle_keep_open",
                AfterLaunchAction::KeepOpen,
            ),
            (
                "Exit Launcher",
                "settings_lifecycle_exit",
                AfterLaunchAction::ExitLauncher,
            ),
        ];

        let mut lifecycle_pill = div()
            .p(t.scale.space_xxs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .self_start()
            .gap(t.scale.space_xxs());

        for (label, id, action) in options {
            let active = self.after_launch == action;
            lifecycle_pill = lifecycle_pill.child(
                Button::new(label)
                    .id(id)
                    .tone(if active {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Ghost
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_after_launch(action, cx);
                    })),
            );
        }

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("After Launch"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Hide to system tray while playing to free VRAM/CPU and reopen on exit."),
                    ),
            )
            .child(lifecycle_pill)
    }
}
