use gpui::{
    AnyElement, Context, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
    div, svg,
};
use hyperx_components::{Button, ButtonSize, ButtonTone, DesignTokens};

use crate::entities::{PRESET_AVATAR_PATHS, ProfileAvatar, UserProfile};

use super::NotificationIsland;
use super::morph_and_clock::{render_avatar_circle, wrap_expanded_body_reveal};

impl NotificationIsland {
    /// Launches the OS/mock file prompt to import and downscale a custom circular profile photo.
    pub fn choose_custom_avatar(&mut self, cx: &mut Context<Self>) {
        let rx = (self.avatar_prompt)(cx);
        self.avatar_import_task = Some(cx.spawn(async move |this, cx| {
            let Ok(Some(source_path)) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |island, cx| {
                let mut profile = island.session.read(cx).user_profile.clone();
                match island
                    .profile_store
                    .import_custom_avatar(&source_path, &mut profile)
                {
                    Ok(_) => {
                        island.session.update(cx, |sess, cx| {
                            sess.set_user_profile(profile);
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        island.morph.collapse_if_expanded();
                        island.session.update(cx, |sess, cx| {
                            sess.push_notification(
                                "Failed to load profile photo",
                                true,
                                Some(err),
                                "ui::profile",
                            );
                            cx.notify();
                        });
                    }
                }
                island.sync_stack_and_mode_transitions(cx);
                cx.notify();
            });
        }));
    }

    /// Selects a built-in embedded preset image path as the active circular profile avatar.
    pub fn select_preset_avatar(&mut self, asset_path: &str, cx: &mut Context<Self>) {
        let mut profile = self.session.read(cx).user_profile.clone();
        profile.avatar = ProfileAvatar::EmbeddedPreset(asset_path.to_string());
        if let Err(err) = self.profile_store.save(&profile) {
            self.session.update(cx, |sess, cx| {
                sess.push_notification(
                    "Failed to save preset avatar",
                    true,
                    Some(err),
                    "ui::profile",
                );
                cx.notify();
            });
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.set_user_profile(profile);
            cx.notify();
        });
        cx.notify();
    }

    /// Resets the profile avatar back to [`ProfileAvatar::DefaultInitial`] and removes custom files.
    pub fn reset_profile_avatar(&mut self, cx: &mut Context<Self>) {
        let mut profile = self.session.read(cx).user_profile.clone();
        if let Err(err) = self.profile_store.reset_avatar(&mut profile) {
            self.session.update(cx, |sess, cx| {
                sess.push_notification(
                    "Failed to reset profile avatar",
                    true,
                    Some(err),
                    "ui::profile",
                );
                cx.notify();
            });
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.set_user_profile(profile);
            cx.notify();
        });
        cx.notify();
    }

    pub(super) fn render_profile_picker_body(
        &self,
        profile: &UserProfile,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut presets_row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.scale.space_xs())
            .child({
                let is_default = matches!(profile.avatar, ProfileAvatar::DefaultInitial);
                let border = if is_default {
                    t.colors.accent_primary
                } else {
                    t.colors.border_subtle
                };
                div()
                    .id("island_preset_default")
                    .size(t.scale.avatar_preset())
                    .rounded(t.radius.full)
                    .border(t.scale.border_thin())
                    .border_color(border)
                    .bg(t.colors.accent_soft)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.reset_profile_avatar(cx);
                    }))
                    .child(
                        svg()
                            .path("icons/user.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    )
            });

        for (idx, preset_path) in PRESET_AVATAR_PATHS.iter().enumerate() {
            let asset_str = (*preset_path).to_string();
            let selected = matches!(
                &profile.avatar,
                ProfileAvatar::EmbeddedPreset(active) if active == preset_path
            );
            let border = if selected {
                t.colors.accent_primary
            } else {
                t.colors.border_subtle
            };
            let click_path = asset_str.clone();
            presets_row = presets_row.child(
                div()
                    .id(("island_preset_btn", idx))
                    .rounded(t.radius.full)
                    .cursor_pointer()
                    .hover(move |s| s.opacity(t.opacity.hover_subtle))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.select_preset_avatar(&click_path, cx);
                    }))
                    .child(render_avatar_circle(
                        &UserProfile {
                            display_name: profile.display_name.clone(),
                            avatar: ProfileAvatar::EmbeddedPreset(asset_str),
                        },
                        t.scale.avatar_preset(),
                        border,
                        t,
                    )),
            );
        }

        wrap_expanded_body_reveal(
            div()
                .id("island_expanded_body")
                .w_full()
                .pt(t.scale.space_xs())
                .border_t(t.scale.border_thin())
                .border_color(t.colors.border_divider)
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_secondary)
                        .child("Preset Avatars"),
                )
                .child(presets_row)
                .child(
                    div()
                        .w_full()
                        .pt(t.scale.space_xs())
                        .border_t(t.scale.border_thin())
                        .border_color(t.colors.border_divider)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_xs())
                        .child(
                            Button::new("Choose Photo...")
                                .id("island_choose_photo_btn")
                                .tone(ButtonTone::Primary)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.choose_custom_avatar(cx);
                                })),
                        )
                        .child(
                            Button::new("Reset Default")
                                .id("island_reset_profile_btn")
                                .tone(ButtonTone::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.reset_profile_avatar(cx);
                                })),
                        ),
                ),
            ("island_body_reveal", self.morph.mode_epoch()),
            self.morph.prev_mode(),
            self.morph.last_mode(),
            t,
        )
    }
}
