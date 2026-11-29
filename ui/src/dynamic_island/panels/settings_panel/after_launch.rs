//! Unified After Launch settings state, backend persistence, and segmented selector UI.

use std::sync::Arc;

use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div,
};
use dolphin_components::{Button, ButtonSize, ButtonTone, DesignTokens};
use dolphin_domain::AfterLaunchAction;
use dolphin_launcher_settings::after_launch_options;

use crate::gamepad::record_focus_bounds;

use super::{IslandSettingsPanel, SettingsPanelFocusTarget};

impl IslandSettingsPanel {
    /// Returns the configured [`AfterLaunchAction`] for launching games.
    pub fn after_launch(&self) -> AfterLaunchAction {
        self.state.after_launch()
    }

    /// Updates and persists [`AfterLaunchAction`] from the segmented After Launch pill.
    pub fn set_after_launch(&mut self, action: AfterLaunchAction, cx: &mut Context<Self>) {
        let Some(patch) = self.state.set_after_launch(action) else {
            return;
        };
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |_this, cx| {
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

        for (idx, &(label, id, action)) in after_launch_options().iter().enumerate() {
            let active = self.state.after_launch() == action;
            let target = SettingsPanelFocusTarget::AfterLaunchOption(idx);
            let focused = self.is_target_focused(&target, cx);
            let bounds_map = std::rc::Rc::clone(&self.focus_bounds);
            let mut option_wrap = div()
                .id(ElementId::NamedInteger(
                    "island_after_launch_focus".into(),
                    idx as u64,
                ))
                .rounded(t.radius.sm)
                .border_2()
                .border_color(if focused {
                    t.colors.border_focus
                } else {
                    t.colors.transparent
                });
            if focused {
                option_wrap = option_wrap.shadow(crate::gamepad::focus_glow_shadow(t));
            }
            lifecycle_pill = lifecycle_pill.child(
                option_wrap
                    .on_prepaint(move |info, _, _| {
                        record_focus_bounds(&bounds_map, target.clone(), info.bounds);
                    })
                    .child(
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
                    ),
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
