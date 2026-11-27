//! First-run setup screen shown before entering the main launcher when `setup_completed == false`.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, prelude::FluentBuilder, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_components::{
    Button, ButtonSize, ButtonTone, DesignTokens, PathInput, SurfaceCard, SurfacePadding,
    TextInput, ThemeExt, TooltipWrapper,
};
use hyperx_gamepad::{Direction, GamepadCommand, InputMode};
use hyperx_setup_wizard::{SetupSubmitInput, validate_and_build_setup_patch};

use crate::dynamic_island::render_avatar_circle;
use crate::entities::{PRESET_AVATAR_PATHS, ProfileAvatar, SessionEntity, UserProfileStore};
use crate::gamepad::{TwoStageEditState, current_input_mode, cycle_index, scroll_handle_by_gamepad};

fn make_setup_info_badge(
    tooltip_text: impl Into<SharedString>,
    cx: &mut Context<SetupScreen>,
) -> Entity<TooltipWrapper> {
    cx.new(|_| {
        TooltipWrapper::new(
            |_, cx| {
                let t = cx.tokens();
                div()
                    .size(t.scale.icon_md())
                    .rounded(t.radius.full)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_muted)
                    .cursor_pointer()
                    .child("i")
            },
            tooltip_text,
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SetupFocusTarget {
    NameInput,
    AvatarPreset(usize),
    ChoosePhoto,
    ResetAvatar,
    InstallDirText,
    InstallDirBrowse,
    PrefixDirText,
    PrefixDirBrowse,
    CompleteSetup,
}

fn setup_focus_targets() -> Vec<SetupFocusTarget> {
    let mut targets = vec![SetupFocusTarget::NameInput];
    for idx in 0..PRESET_AVATAR_PATHS.len() {
        targets.push(SetupFocusTarget::AvatarPreset(idx));
    }
    targets.push(SetupFocusTarget::ChoosePhoto);
    targets.push(SetupFocusTarget::ResetAvatar);
    targets.push(SetupFocusTarget::InstallDirText);
    targets.push(SetupFocusTarget::InstallDirBrowse);
    targets.push(SetupFocusTarget::PrefixDirText);
    targets.push(SetupFocusTarget::PrefixDirBrowse);
    targets.push(SetupFocusTarget::CompleteSetup);
    targets
}

/// First-run onboarding view configuring user profile, native `HyperX-Proton` status,
/// install/prefix paths, and shared-prefix mode.
pub struct SetupScreen {
    backend: Arc<dyn LauncherBackend>,
    session: Entity<SessionEntity>,
    profile_store: UserProfileStore,
    focus_handle: FocusHandle,
    scroll_handle: ScrollHandle,
    focused_target_idx: Option<usize>,
    edit_state: TwoStageEditState,
    name_input: Entity<TextInput>,
    default_install_dir_input: Entity<PathInput>,
    default_prefix_dir_input: Entity<PathInput>,
    info_profile: Entity<TooltipWrapper>,
    info_proton: Entity<TooltipWrapper>,
    info_install_dir: Entity<TooltipWrapper>,
    info_prefix_dir: Entity<TooltipWrapper>,
    submitting: bool,
    validation_error: Option<String>,
}

impl SetupScreen {
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        session: Entity<SessionEntity>,
        profile_store: UserProfileStore,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_name = session.read(cx).user_profile.display_name.clone();
        let name_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder("Enter display name...");
            if !initial_name.trim().is_empty() {
                input.set_text(initial_name, cx);
            }
            input
        });

        let initial_global = session.read(cx).global_settings.clone();
        let default_install_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_global.default_install_dir, cx);
            input
        });
        let default_prefix_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_global.default_prefix_dir, cx);
            input
        });

        let info_profile = make_setup_info_badge(
            "Set the display name and profile photo shown in the Dynamic Island.",
            cx,
        );
        let info_proton = make_setup_info_badge(
            "Native Arch Linux HyperX-Proton runner for running Windows games directly.",
            cx,
        );
        let info_install_dir = make_setup_info_badge(
            "Default folder where new games are downloaded and installed. Keep the default or change it to match your drive.",
            cx,
        );
        let info_prefix_dir = make_setup_info_badge(
            "Default folder for storing Wine/Proton prefixes (registry, AppData, and Windows dependencies).",
            cx,
        );

        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            session,
            profile_store,
            focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
            focused_target_idx: None,
            edit_state: TwoStageEditState::default(),
            name_input,
            default_install_dir_input,
            default_prefix_dir_input,
            info_profile,
            info_proton,
            info_install_dir,
            info_prefix_dir,
            submitting: false,
            validation_error: None,
        }
    }

    fn pick_custom_avatar(&self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose Profile Photo".into()),
        });
        let session = self.session.clone();
        let store = self.profile_store.clone();
        cx.spawn(async move |_this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.into_iter().next()
            {
                let mut profile = session.read_with(cx, |sess, _| sess.user_profile.clone());
                if store.import_custom_avatar(&path, &mut profile).is_ok() {
                    let _ = store.save(&profile);
                    session.update(cx, |sess, cx| {
                        sess.user_profile = profile;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn select_preset_avatar(&self, preset_path: &str, cx: &mut Context<Self>) {
        let mut profile = self.session.read(cx).user_profile.clone();
        profile.avatar = ProfileAvatar::EmbeddedPreset(preset_path.to_string());
        if self.profile_store.save(&profile).is_ok() {
            self.session.update(cx, |sess, cx| {
                sess.user_profile = profile;
                cx.notify();
            });
        }
    }

    fn reset_avatar(&self, cx: &mut Context<Self>) {
        let mut profile = self.session.read(cx).user_profile.clone();
        profile.avatar = ProfileAvatar::DefaultInitial;
        if self.profile_store.save(&profile).is_ok() {
            self.session.update(cx, |sess, cx| {
                sess.user_profile = profile;
                cx.notify();
            });
        }
    }

    /// Returns `true` when a text input in the setup screen is in two-stage edit mode.
    pub fn is_editing_text(&self) -> bool {
        self.edit_state.is_editing()
    }

    /// Handles gamepad commands for the first-run setup screen.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let t = *cx.tokens();
        match cmd {
            GamepadCommand::ScrollY(delta_y) => {
                scroll_handle_by_gamepad(&self.scroll_handle, delta_y, t.scale.gamepad_scroll_step());
                cx.notify();
                true
            }
            GamepadCommand::Back => {
                if self.edit_state.exit() {
                    self.focus_handle.focus(window, cx);
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            GamepadCommand::Submit => {
                self.submit_setup(cx);
                true
            }
            GamepadCommand::Navigate(dir) => {
                if self.edit_state.is_editing() {
                    return false;
                }
                let targets = setup_focus_targets();
                let delta = match dir {
                    Direction::Up | Direction::Left => -1,
                    Direction::Down | Direction::Right => 1,
                };
                self.focused_target_idx = cycle_index(self.focused_target_idx, targets.len(), delta);
                cx.notify();
                true
            }
            GamepadCommand::Confirm => {
                if self.edit_state.is_editing() {
                    return false;
                }
                let targets = setup_focus_targets();
                let Some(idx) = self.focused_target_idx else {
                    self.focused_target_idx = Some(0);
                    cx.notify();
                    return true;
                };
                let Some(target) = targets.get(idx).copied() else {
                    return false;
                };
                match target {
                    SetupFocusTarget::NameInput => {
                        self.edit_state.enter();
                        self.name_input.read(cx).focus_handle(cx).focus(window, cx);
                        cx.notify();
                    }
                    SetupFocusTarget::AvatarPreset(preset_idx) => {
                        if let Some(preset) = PRESET_AVATAR_PATHS.get(preset_idx) {
                            self.select_preset_avatar(preset, cx);
                        }
                    }
                    SetupFocusTarget::ChoosePhoto => {
                        self.pick_custom_avatar(cx);
                    }
                    SetupFocusTarget::ResetAvatar => {
                        self.reset_avatar(cx);
                    }
                    SetupFocusTarget::InstallDirText => {
                        self.edit_state.enter();
                        self.default_install_dir_input
                            .read(cx)
                            .focus_handle(cx)
                            .focus(window, cx);
                        cx.notify();
                    }
                    SetupFocusTarget::InstallDirBrowse => {
                        self.default_install_dir_input
                            .update(cx, |p, cx| p.browse(cx));
                    }
                    SetupFocusTarget::PrefixDirText => {
                        self.edit_state.enter();
                        self.default_prefix_dir_input
                            .read(cx)
                            .focus_handle(cx)
                            .focus(window, cx);
                        cx.notify();
                    }
                    SetupFocusTarget::PrefixDirBrowse => {
                        self.default_prefix_dir_input
                            .update(cx, |p, cx| p.browse(cx));
                    }
                    SetupFocusTarget::CompleteSetup => {
                        self.submit_setup(cx);
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn submit_setup(&mut self, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let input = SetupSubmitInput {
            display_name: self.name_input.read(cx).text().to_string(),
            default_install_dir: self.default_install_dir_input.read(cx).path(cx).to_string(),
            default_prefix_dir: self.default_prefix_dir_input.read(cx).path(cx).to_string(),
        };

        let validated = match validate_and_build_setup_patch(&input) {
            Ok(res) => res,
            Err(err) => {
                self.validation_error = Some(err);
                cx.notify();
                return;
            }
        };

        self.validation_error = None;
        self.submitting = true;
        cx.notify();

        let mut profile = self.session.read(cx).user_profile.clone();
        let _ = validated.persist_profile_name(&self.profile_store, &mut profile);
        self.session.update(cx, |sess, cx| {
            sess.user_profile = profile;
            cx.notify();
        });

        let backend = Arc::clone(&self.backend);
        let patch = validated.global_settings_patch;
        cx.spawn(async move |this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                let _ = this.update(cx, |view, cx| {
                    view.submitting = false;
                    view.validation_error = Some(err.to_string());
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Focusable for SetupScreen {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SetupScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let sess = self.session.read(cx);
        let profile = sess.user_profile.clone();
        let native_proton = sess.native_proton.clone();

        let proton_badge_text = if native_proton.installed {
            let ver = native_proton.version.as_deref().unwrap_or("Native");
            format!("Installed ({ver})")
        } else {
            "HyperX-Proton not installed".to_string()
        };
        let proton_badge_color = if native_proton.installed {
            t.colors.accent_primary
        } else {
            t.colors.warning
        };

        let gamepad_active = current_input_mode(cx) == InputMode::Gamepad;
        let targets = setup_focus_targets();
        let active_target = if gamepad_active {
            self.focused_target_idx
                .and_then(|idx| targets.get(idx).copied())
        } else {
            None
        };

        let mut preset_row = div().flex().items_center().gap(t.scale.space_xs());
        for (idx, preset) in PRESET_AVATAR_PATHS.iter().enumerate() {
            let preset_owned = (*preset).to_string();
            let is_selected = matches!(
                &profile.avatar,
                ProfileAvatar::EmbeddedPreset(p) if p == preset
            );
            let is_focused = active_target == Some(SetupFocusTarget::AvatarPreset(idx));
            preset_row = preset_row.child(
                div()
                    .id(("setup_avatar_preset", idx))
                    .size(t.scale.control_height_sm())
                    .rounded(t.radius.full)
                    .overflow_hidden()
                    .border_2()
                    .border_color(if is_focused {
                        t.colors.border_focus
                    } else if is_selected {
                        t.colors.accent_primary
                    } else {
                        t.colors.border_subtle
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_preset_avatar(&preset_owned, cx);
                    }))
                    .child(img(*preset).size_full().object_fit(gpui::ObjectFit::Cover)),
            );
        }

        let card = div()
            .id("setup_screen_card")
            .w(t.scale.island_menu_width())
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_handle)
            .p(t.scale.space_xl())
            .rounded(t.radius.xl)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_lg())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.lg())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child("Welcome to HyperX Launcher"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .text_color(t.colors.text_secondary)
                            .child("Complete your profile, storage directories, and Linux runtime before starting."),
                    ),
            )
            .child(
                SurfaceCard::new().padding(SurfacePadding::Md).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(
                                    div()
                                        .text_size(t.typography.sm())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .child("User Profile"),
                                )
                                .child(self.info_profile.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_md())
                                .child(render_avatar_circle(
                                    &profile,
                                    t.scale.control_height_lg(),
                                    t.colors.border_subtle,
                                    &t,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(t.scale.space_xs())
                                        .child(
                                            div()
                                                .rounded(t.radius.md)
                                                .when(
                                                    active_target == Some(SetupFocusTarget::NameInput),
                                                    |s| s.border_2().border_color(t.colors.border_focus),
                                                )
                                                .child(self.name_input.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .flex_wrap()
                                                .gap(t.scale.space_xs())
                                                .child(preset_row)
                                                .child(
                                                    div()
                                                        .rounded(t.radius.md)
                                                        .when(
                                                            active_target
                                                                == Some(SetupFocusTarget::ChoosePhoto),
                                                            |s| {
                                                                s.border_2()
                                                                    .border_color(t.colors.border_focus)
                                                            },
                                                        )
                                                        .child(
                                                            Button::secondary("Choose Photo")
                                                                .size(ButtonSize::Sm)
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.pick_custom_avatar(cx);
                                                                })),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .rounded(t.radius.md)
                                                        .when(
                                                            active_target
                                                                == Some(SetupFocusTarget::ResetAvatar),
                                                            |s| {
                                                                s.border_2()
                                                                    .border_color(t.colors.border_focus)
                                                            },
                                                        )
                                                        .child(
                                                            Button::secondary("Reset")
                                                                .size(ButtonSize::Sm)
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.reset_avatar(cx);
                                                                })),
                                                        ),
                                                ),
                                        ),
                                ),
                        ),
                ),
            )
            .child(
                SurfaceCard::new().padding(SurfacePadding::Md).child(
                    div()
                        .id("setup_native_proton_card")
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .size(t.scale.control_height_sm())
                                        .rounded(t.radius.sm)
                                        .bg(t.colors.accent_soft)
                                        .border_1()
                                        .border_color(t.colors.accent_primary)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            svg()
                                                .path("icons/check.svg")
                                                .size(t.scale.icon_sm())
                                                .text_color(t.colors.accent_primary),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(t.scale.space_xs())
                                                .child(
                                                    div()
                                                        .text_size(t.typography.sm())
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(t.colors.text_primary)
                                                        .child("HyperX-Proton (Native)"),
                                                )
                                                .child(self.info_proton.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .text_color(proton_badge_color)
                                                .child(proton_badge_text),
                                        )
                                        .when(
                                            native_proton.health
                                                == hyperx_domain::ProtonHealth::NotInstalled,
                                            |col| {
                                                col.child(
                                                    div()
                                                        .id("setup_native_proton_auto_download_hint")
                                                        .text_size(t.typography.xs())
                                                        .text_color(t.colors.text_muted)
                                                        .child("HyperX-Proton will be downloaded automatically next to your chosen prefix folder right after setup completes."),
                                                )
                                            },
                                        ),
                                ),
                        ),
                ),
            )
            .child(
                SurfaceCard::new().padding(SurfacePadding::Md).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(t.scale.space_xxs())
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(t.scale.space_xs())
                                        .child(
                                            div()
                                                .text_size(t.typography.sm())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_primary)
                                                .child("Game Install Directory (Optional)"),
                                        )
                                        .child(self.info_install_dir.clone()),
                                )
                                .child(
                                    div()
                                        .rounded(t.radius.md)
                                        .when(
                                            matches!(
                                                active_target,
                                                Some(
                                                    SetupFocusTarget::InstallDirText
                                                        | SetupFocusTarget::InstallDirBrowse
                                                )
                                            ),
                                            |s| s.border_2().border_color(t.colors.border_focus),
                                        )
                                        .child(self.default_install_dir_input.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(t.scale.space_xxs())
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(t.scale.space_xs())
                                        .child(
                                            div()
                                                .text_size(t.typography.sm())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_primary)
                                                .child("Wine / Proton Prefix Location (Optional)"),
                                        )
                                        .child(self.info_prefix_dir.clone()),
                                )
                                .child(
                                    div()
                                        .rounded(t.radius.md)
                                        .when(
                                            matches!(
                                                active_target,
                                                Some(
                                                    SetupFocusTarget::PrefixDirText
                                                        | SetupFocusTarget::PrefixDirBrowse
                                                )
                                            ),
                                            |s| s.border_2().border_color(t.colors.border_focus),
                                        )
                                        .child(self.default_prefix_dir_input.clone()),
                                ),
                        ),
                ),
            )
            .children(self.validation_error.as_ref().map(|err| {
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err.clone())
            }))
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .rounded(t.radius.md)
                            .when(
                                active_target == Some(SetupFocusTarget::CompleteSetup),
                                |s| s.border_2().border_color(t.colors.border_focus),
                            )
                            .child(
                                Button::primary(if self.submitting {
                                    "Menyiapkan..."
                                } else {
                                    "Lanjutkan"
                                })
                                .tone(ButtonTone::Primary)
                                .size(ButtonSize::Md)
                                .disabled(self.submitting)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_setup(cx);
                                })),
                            ),
                    ),
            );

        div()
            .id("setup_screen_root")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(t.scale.space_xl())
            .bg(t.colors.transparent)
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_focus_targets_cycle_and_two_stage_edit_exits_before_noop() {
        let targets = setup_focus_targets();
        assert_eq!(targets.first().copied(), Some(SetupFocusTarget::NameInput));
        assert_eq!(targets.last().copied(), Some(SetupFocusTarget::CompleteSetup));
        assert_eq!(cycle_index(None, targets.len(), 1), Some(0));
        assert_eq!(cycle_index(Some(0), targets.len(), -1), Some(targets.len() - 1));

        let mut edit = TwoStageEditState::default();
        assert!(!edit.is_editing());
        edit.enter();
        assert!(edit.is_editing());
        assert!(edit.exit());
        assert!(!edit.is_editing());
        assert!(!edit.exit());
    }
}
