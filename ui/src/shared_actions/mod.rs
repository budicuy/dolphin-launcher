//! Shared game action buttons (`Play` / primary CTA, `Check Update`, `Hide to Tray`) and
//! check-update state tracker reused across both Classic Mode and Gamepad Mode.

use std::sync::Arc;
use std::time::Duration;

use dolphin_backend_api::LauncherBackend;
use dolphin_components::{AppLocale, Button, ButtonSize, ButtonTone, DesignTokens};
use dolphin_domain::{ButtonType, GameAction, InstallId, RunningState};
use dolphin_home_stage::{
    PrimaryActionOverlay, PrimaryButtonPresentation, apply_primary_action_overlay,
    primary_button_presentation,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Task, Window, div, svg,
};

use crate::entities::{LibraryEntity, SessionEntity};

/// Duration to display `"Up to Date"` feedback on the primary CTA after a clean check-update.
pub const UP_TO_DATE_FEEDBACK_DURATION: Duration = Duration::from_secs(3);

/// Shared state tracker for in-flight game update checks and the 3-second `"Up to Date"` feedback.
#[derive(Default)]
pub struct CheckUpdateTracker {
    is_checking: bool,
    checking_install_id: Option<InstallId>,
    up_to_date_install_id: Option<InstallId>,
    up_to_date_reset_task: Option<Task<()>>,
}

impl CheckUpdateTracker {
    /// Creates a new idle tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when any check-update request is currently in flight.
    pub fn is_checking(&self) -> bool {
        self.is_checking
    }

    /// Returns `true` when `install_id` is the install currently being checked.
    pub fn is_checking_install(&self, install_id: &str) -> bool {
        self.is_checking && self.checking_install_id.as_deref() == Some(install_id)
    }

    /// Returns `true` when `install_id` is currently showing `"Up to Date"` feedback.
    pub fn is_up_to_date_install(&self, install_id: &str) -> bool {
        self.up_to_date_install_id.as_deref() == Some(install_id)
    }

    /// Marks `install_id` as actively checking and clears any prior `"Up to Date"` feedback.
    pub fn begin(&mut self, install_id: InstallId) {
        self.is_checking = true;
        self.checking_install_id = Some(install_id);
        self.up_to_date_install_id = None;
        self.up_to_date_reset_task = None;
    }

    /// Clears any active `"Up to Date"` feedback and cancels its pending reset timer.
    pub fn clear_up_to_date(&mut self) {
        self.up_to_date_install_id = None;
        self.up_to_date_reset_task = None;
    }

    /// Clears `"Up to Date"` feedback if the tracked install now reports an available update.
    pub fn clear_up_to_date_if_updated(&mut self, lib: &dolphin_app_state::LibraryState) {
        if let Some(ref up_id) = self.up_to_date_install_id {
            let now_has_update = lib
                .installs
                .iter()
                .find(|c| &c.id == up_id)
                .is_some_and(|c| {
                    dolphin_domain::is_update_available(&c.installed_version, &c.latest_version)
                });
            if now_has_update {
                self.clear_up_to_date();
            }
        }
    }

    /// Computes the [`PrimaryActionOverlay`] for `install_id` given current button & launch state.
    pub fn overlay_for(
        &self,
        install_id: &str,
        button_type: ButtonType,
        running_state: RunningState,
        is_launch_pending: bool,
    ) -> PrimaryActionOverlay {
        let is_checking_or_preparing = self.is_checking_install(install_id)
            || (button_type == ButtonType::Launch
                && (running_state == RunningState::Preparing
                    || (is_launch_pending && running_state == RunningState::Idle)));
        if is_checking_or_preparing {
            PrimaryActionOverlay::CheckingUpdate
        } else if self.is_up_to_date_install(install_id)
            && button_type == ButtonType::Launch
            && running_state == RunningState::Idle
        {
            PrimaryActionOverlay::UpToDate
        } else {
            PrimaryActionOverlay::Normal
        }
    }

    /// Resolves the final [`PrimaryButtonPresentation`] including `"Checking..."` / `"Up to Date"` overlay.
    pub fn resolve_primary_presentation(
        &self,
        install_id: &str,
        button_type: ButtonType,
        running_state: RunningState,
        is_pausing: bool,
        progress: Option<f32>,
        is_launch_pending: bool,
    ) -> PrimaryButtonPresentation {
        let base = primary_button_presentation(button_type, running_state, is_pausing, progress);
        let overlay = self.overlay_for(install_id, button_type, running_state, is_launch_pending);
        apply_primary_action_overlay(base, overlay)
    }

    /// Finalizes a completed check-update request, activating the 3-second `"Up to Date"` overlay
    /// when the request succeeded and no update became available for `checked_id`.
    pub fn finish<V: 'static>(
        &mut self,
        checked_id: &InstallId,
        succeeded: bool,
        library: &Entity<LibraryEntity>,
        cx: &mut Context<V>,
        get_tracker: fn(&mut V) -> &mut CheckUpdateTracker,
    ) {
        self.is_checking = false;
        self.checking_install_id = None;
        if !succeeded {
            return;
        }
        let already_marked_update = library
            .read(cx)
            .installs
            .iter()
            .find(|c| &c.id == checked_id)
            .is_some_and(|c| {
                dolphin_domain::is_update_available(&c.installed_version, &c.latest_version)
            });
        if !already_marked_update {
            self.up_to_date_install_id = Some(checked_id.clone());
            let reset_id = checked_id.clone();
            self.up_to_date_reset_task = Some(cx.spawn(async move |weak_view, cx| {
                cx.background_executor()
                    .timer(UP_TO_DATE_FEEDBACK_DURATION)
                    .await;
                let _ = weak_view.update(cx, |view, cx| {
                    let tracker = get_tracker(view);
                    if tracker.up_to_date_install_id.as_deref() == Some(reset_id.as_str()) {
                        tracker.up_to_date_install_id = None;
                        tracker.up_to_date_reset_task = None;
                        cx.notify();
                    }
                });
            }));
        }
    }
}

/// Returns `true` when the Check Update action must be disabled.
pub fn is_check_update_disabled(
    is_checking_update: bool,
    is_launch_pending: bool,
    button_type: ButtonType,
    running_state: RunningState,
) -> bool {
    is_checking_update
        || is_launch_pending
        || matches!(
            button_type,
            ButtonType::Pause | ButtonType::Resume | ButtonType::Queued
        )
        || running_state != RunningState::Idle
}

/// Dispatches `GameAction::CheckUpdate` on the background executor, pushes an error toast on failure,
/// and invokes `on_complete(view, succeeded, cx)` on the foreground thread.
pub fn spawn_check_update<V: 'static>(
    backend: Arc<dyn LauncherBackend>,
    session: Entity<SessionEntity>,
    target_id: InstallId,
    cx: &mut Context<V>,
    on_complete: impl FnOnce(&mut V, bool, &mut Context<V>) + 'static,
) {
    let task = cx.background_executor().spawn(async move {
        backend
            .trigger_game_action(&target_id, GameAction::CheckUpdate)
            .await
    });
    cx.spawn(async move |weak_self, cx| {
        let succeeded = match task.await {
            Ok(()) => true,
            Err(err) => {
                session.update(cx, |sess, cx| {
                    sess.push_toast(err.to_string(), true);
                    cx.notify();
                });
                false
            }
        };
        let _ = weak_self.update(cx, |this, cx| {
            on_complete(this, succeeded, cx);
        });
    })
    .detach();
}

/// Requests hiding the launcher window to the system tray (silent — no UI SFX).
pub fn trigger_hide_to_tray(session: &Entity<SessionEntity>, cx: &mut App) {
    session.update(cx, |sess, cx| {
        sess.request_hide_to_tray();
        cx.notify();
    });
}

/// Maps a raw English primary button label from `dolphin_home_stage` to the localized string.
pub fn localize_primary_label(raw: &str, locale: AppLocale) -> String {
    if let Some(pct) = raw
        .strip_prefix("Resume (")
        .and_then(|s| s.strip_suffix("%)"))
    {
        return dolphin_i18n::tf(locale, "home.resume_pct", &[("pct", pct)]);
    }
    if let Some(pct) = raw
        .strip_prefix("Pause (")
        .and_then(|s| s.strip_suffix("%)"))
    {
        return dolphin_i18n::tf(locale, "home.pause_pct", &[("pct", pct)]);
    }
    let key = match raw {
        "Checking Update..." => "home.checking_update",
        "Up to Date" => "common.up_to_date",
        "Play" => "home.play",
        "Preparing..." => "home.preparing_ellipsis",
        "Launching..." => "home.launching_ellipsis",
        "End Session" => "home.end_session",
        "Download" => "common.download",
        "Update" => "common.update",
        "Resume" => "common.resume",
        "Pausing..." => "home.pausing_ellipsis",
        "Pause" => "common.pause",
        "Queued" => "common.queued",
        _ => return raw.to_string(),
    };
    dolphin_i18n::tr(locale, key).to_string()
}

/// Visual layout variant for [`render_primary_action_button`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryActionButtonVariant {
    Classic { full_width: bool },
    Gamepad { focused: bool, interactive: bool },
}

/// Renders the shared Primary CTA button (`Play`, `Update`, `Download`, `Install`, `Stop`, etc.).
#[allow(clippy::too_many_arguments)]
pub fn render_primary_action_button(
    id: Option<ElementId>,
    label: impl Into<SharedString>,
    tone: ButtonTone,
    icon_path: Option<&'static str>,
    disabled: bool,
    variant: PrimaryActionButtonVariant,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let label = label.into();
    match variant {
        PrimaryActionButtonVariant::Classic { full_width } => {
            let icon_color = if disabled {
                t.colors.text_muted
            } else {
                match tone {
                    ButtonTone::Yellow => t.colors.text_on_bright,
                    ButtonTone::Muted => t.colors.text_secondary,
                    _ => t.colors.text_on_accent,
                }
            };
            let mut btn = Button::new(label)
                .tone(tone)
                .size(ButtonSize::Lg)
                .full_width(full_width)
                .disabled(disabled)
                .silent()
                .navigable(false)
                .on_click(move |_, window, cx| on_click(window, cx));
            if let Some(id) = id {
                btn = btn.id(id);
            }
            if let Some(icon_path) = icon_path {
                btn = btn.icon(
                    svg()
                        .path(icon_path)
                        .size(t.scale.icon_sm())
                        .text_color(icon_color),
                );
            }
            btn.into_any_element()
        }
        PrimaryActionButtonVariant::Gamepad {
            focused,
            interactive,
        } => {
            let (cta_bg, cta_hover, cta_fg) = match tone {
                ButtonTone::Danger => (
                    t.colors.danger,
                    t.colors.danger_hover,
                    t.colors.text_on_accent,
                ),
                ButtonTone::Green => (
                    t.colors.action_update,
                    t.colors.action_update,
                    t.colors.text_on_accent,
                ),
                ButtonTone::Blue => (
                    t.colors.action_download,
                    t.colors.action_download,
                    t.colors.text_on_accent,
                ),
                ButtonTone::Amber => (
                    t.colors.action_resume,
                    t.colors.action_resume,
                    t.colors.text_on_accent,
                ),
                ButtonTone::Yellow => (
                    t.colors.action_pause,
                    t.colors.action_pause,
                    t.colors.text_on_bright,
                ),
                ButtonTone::Muted => (
                    t.colors.action_queued,
                    t.colors.action_queued,
                    t.colors.text_on_accent,
                ),
                ButtonTone::Primary | ButtonTone::Secondary | ButtonTone::Ghost => (
                    t.colors.accent_primary,
                    t.colors.accent_hover,
                    t.colors.text_on_accent,
                ),
            };
            let el_id = id.unwrap_or_else(|| ElementId::Name("shared-primary-cta".into()));
            div()
                .id(el_id)
                .min_w(t.scale.hud_action_btn_min_width())
                .px(t.scale.space_xl())
                .py(t.scale.space_md())
                .rounded(t.radius.md)
                .border_2()
                .border_color(if focused {
                    t.colors.border_focus
                } else {
                    t.colors.transparent
                })
                .bg(cta_bg)
                .when(focused, |d| d.shadow(crate::gamepad::focus_glow_shadow(t)))
                .when(!disabled && interactive, |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(cta_hover))
                        .on_click(move |_, window, cx| on_click(window, cx))
                })
                .when(disabled, |d| d.opacity(0.65))
                .flex()
                .items_center()
                .justify_center()
                .gap(t.scale.space_sm())
                .when_some(icon_path, |d, path| {
                    d.child(svg().path(path).size(t.scale.icon_sm()).text_color(cta_fg))
                })
                .child(
                    div()
                        .text_size(t.typography.body())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(cta_fg)
                        .child(label),
                )
                .into_any_element()
        }
    }
}

/// Visual layout variant for [`render_check_update_button`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckUpdateButtonVariant {
    /// Square icon-only button used in Classic Mode (wrapped in `TooltipWrapper` by caller).
    ClassicIconOnly,
    /// Labeled console button (`"Check Update"` / `"Checking..."`) with gamepad focus ring.
    GamepadLabeled { focused: bool, interactive: bool },
}

/// Renders the shared Check Update button using the default English locale.
pub fn render_check_update_button(
    id: &'static str,
    is_checking: bool,
    disabled: bool,
    variant: CheckUpdateButtonVariant,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    render_check_update_button_with_locale(
        id,
        is_checking,
        disabled,
        variant,
        on_click,
        AppLocale::EnUs,
        t,
    )
}

/// Resolves the icon color for Check Update buttons so active checks stand out from disabled states.
pub(crate) fn check_update_icon_color(
    is_checking: bool,
    disabled: bool,
    t: &DesignTokens,
) -> gpui::Hsla {
    if is_checking {
        t.colors.accent_primary
    } else if disabled {
        t.colors.text_muted
    } else {
        t.colors.text_primary
    }
}

/// Renders the shared Check Update button localized for `locale`.
pub fn render_check_update_button_with_locale(
    id: &'static str,
    is_checking: bool,
    disabled: bool,
    variant: CheckUpdateButtonVariant,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    locale: AppLocale,
    t: &DesignTokens,
) -> AnyElement {
    let icon_color = check_update_icon_color(is_checking, disabled, t);
    match variant {
        CheckUpdateButtonVariant::ClassicIconOnly => div()
            .id(id)
            .size(t.scale.control_height_lg())
            .flex()
            .items_center()
            .justify_center()
            .bg(if is_checking {
                t.colors.accent_soft
            } else {
                t.colors.bg_surface_elevated
            })
            .border_1()
            .border_color(if is_checking {
                t.colors.accent_primary
            } else {
                t.colors.border_subtle
            })
            .rounded(t.radius.md)
            .child(
                svg()
                    .path("icons/refresh.svg")
                    .size(t.scale.icon_md())
                    .text_color(icon_color),
            )
            .when(disabled, |d| d.cursor_default())
            .when(!disabled, |d| {
                d.cursor_pointer()
                    .hover(|s| {
                        s.bg(t.colors.bg_surface_hover)
                            .border_color(t.colors.border_focus)
                    })
                    .on_click(move |_, window, cx| on_click(window, cx))
            })
            .into_any_element(),
        CheckUpdateButtonVariant::GamepadLabeled {
            focused,
            interactive,
        } => {
            let check_label = if is_checking {
                dolphin_i18n::tr(locale, "common.checking_ellipsis")
            } else {
                dolphin_i18n::tr(locale, "home.check_update")
            };
            div()
                .id(id)
                .px(t.scale.space_lg())
                .py(t.scale.space_md())
                .rounded(t.radius.md)
                .bg(t.colors.bg_surface_elevated)
                .border_2()
                .border_color(if focused {
                    t.colors.border_focus
                } else if is_checking {
                    t.colors.accent_primary
                } else {
                    t.colors.border_subtle
                })
                .when(focused, |d| d.shadow(crate::gamepad::focus_glow_shadow(t)))
                .when(disabled && !is_checking, |d| d.opacity(0.55))
                .when(!disabled && interactive, |d| {
                    d.cursor_pointer()
                        .hover(|s| {
                            s.bg(t.colors.bg_surface_hover)
                                .border_color(t.colors.accent_primary)
                        })
                        .on_click(move |_, window, cx| on_click(window, cx))
                })
                .flex()
                .items_center()
                .justify_center()
                .gap(t.scale.space_sm())
                .child(
                    svg()
                        .path("icons/refresh.svg")
                        .size(t.scale.icon_sm())
                        .text_color(icon_color),
                )
                .child(
                    div()
                        .text_size(t.typography.body())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(if disabled && !is_checking {
                            t.colors.text_muted
                        } else {
                            t.colors.text_primary
                        })
                        .child(check_label),
                )
                .into_any_element()
        }
    }
}

/// Visual layout variant for [`render_hide_to_tray_button`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HideToTrayButtonVariant {
    Classic,
    Gamepad { focused: bool, interactive: bool },
}

/// Renders the shared Hide to Tray button using the default English locale.
pub fn render_hide_to_tray_button(
    id: &'static str,
    variant: HideToTrayButtonVariant,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    render_hide_to_tray_button_with_locale(id, variant, on_click, AppLocale::EnUs, t)
}

/// Renders the shared Hide to Tray button localized for `locale`.
pub fn render_hide_to_tray_button_with_locale(
    id: &'static str,
    variant: HideToTrayButtonVariant,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    locale: AppLocale,
    t: &DesignTokens,
) -> AnyElement {
    let label = dolphin_i18n::tr(locale, "home.hide_to_tray");
    match variant {
        HideToTrayButtonVariant::Classic => Button::secondary(label)
            .id(id)
            .size(ButtonSize::Lg)
            .silent()
            .navigable(false)
            .icon(
                svg()
                    .path("icons/tray.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.text_primary),
            )
            .on_click(move |_, window, cx| on_click(window, cx))
            .into_any_element(),
        HideToTrayButtonVariant::Gamepad {
            focused,
            interactive,
        } => div()
            .id(id)
            .px(t.scale.space_lg())
            .py(t.scale.space_md())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface_elevated)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
            .when(focused, |d| d.shadow(crate::gamepad::focus_glow_shadow(t)))
            .when(interactive, |d| {
                d.cursor_pointer()
                    .hover(|s| {
                        s.bg(t.colors.bg_surface_hover)
                            .border_color(t.colors.accent_primary)
                    })
                    .on_click(move |_, window, cx| on_click(window, cx))
            })
            .flex()
            .items_center()
            .justify_center()
            .gap(t.scale.space_sm())
            .child(
                svg()
                    .path("icons/tray.svg")
                    .size(t.scale.icon_sm())
                    .text_color(t.colors.text_primary),
            )
            .child(
                div()
                    .text_size(t.typography.body())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child(label),
            )
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_update_disabled_respects_busy_and_running_states() {
        assert!(!is_check_update_disabled(
            false,
            false,
            ButtonType::Launch,
            RunningState::Idle
        ));
        assert!(is_check_update_disabled(
            true,
            false,
            ButtonType::Launch,
            RunningState::Idle
        ));
        assert!(is_check_update_disabled(
            false,
            true,
            ButtonType::Launch,
            RunningState::Idle
        ));
        assert!(is_check_update_disabled(
            false,
            false,
            ButtonType::Pause,
            RunningState::Idle
        ));
        assert!(is_check_update_disabled(
            false,
            false,
            ButtonType::Resume,
            RunningState::Idle
        ));
        assert!(is_check_update_disabled(
            false,
            false,
            ButtonType::Queued,
            RunningState::Idle
        ));
        assert!(is_check_update_disabled(
            false,
            false,
            ButtonType::Launch,
            RunningState::Running
        ));
    }

    #[test]
    fn tracker_overlay_transitions_between_normal_checking_and_up_to_date() {
        let mut tracker = CheckUpdateTracker::new();
        assert_eq!(
            tracker.overlay_for("inst-1", ButtonType::Launch, RunningState::Idle, false),
            PrimaryActionOverlay::Normal
        );

        tracker.begin("inst-1".into());
        assert!(tracker.is_checking());
        assert!(tracker.is_checking_install("inst-1"));
        assert!(!tracker.is_checking_install("inst-2"));
        assert_eq!(
            tracker.overlay_for("inst-1", ButtonType::Launch, RunningState::Idle, false),
            PrimaryActionOverlay::CheckingUpdate
        );
        assert_eq!(
            tracker.overlay_for("inst-2", ButtonType::Launch, RunningState::Idle, false),
            PrimaryActionOverlay::Normal
        );

        // Simulated clean completion sets UpToDate only for matching install on Launch + Idle
        tracker.is_checking = false;
        tracker.checking_install_id = None;
        tracker.up_to_date_install_id = Some("inst-1".into());
        assert_eq!(
            tracker.overlay_for("inst-1", ButtonType::Launch, RunningState::Idle, false),
            PrimaryActionOverlay::UpToDate
        );
        assert_eq!(
            tracker.overlay_for("inst-1", ButtonType::Update, RunningState::Idle, false),
            PrimaryActionOverlay::Normal
        );
        assert_eq!(
            tracker.overlay_for("inst-2", ButtonType::Launch, RunningState::Idle, false),
            PrimaryActionOverlay::Normal
        );

        tracker.clear_up_to_date();
        assert!(!tracker.is_up_to_date_install("inst-1"));
    }

    #[test]
    fn shared_action_buttons_construct_for_both_classic_and_gamepad_variants() {
        let t = DesignTokens::default();
        let _p_classic = render_primary_action_button(
            Some(ElementId::Name("action_bar_primary_btn".into())),
            "Play",
            ButtonTone::Primary,
            Some("icons/play.svg"),
            false,
            PrimaryActionButtonVariant::Classic { full_width: true },
            |_, _| {},
            &t,
        );
        let _p_catalog = render_primary_action_button(
            None,
            "Download",
            ButtonTone::Blue,
            None,
            false,
            PrimaryActionButtonVariant::Classic { full_width: false },
            |_, _| {},
            &t,
        );
        let _p_gamepad = render_primary_action_button(
            Some(ElementId::Name("gamepad-detail-primary-cta".into())),
            "Play",
            ButtonTone::Primary,
            Some("icons/play.svg"),
            false,
            PrimaryActionButtonVariant::Gamepad {
                focused: true,
                interactive: true,
            },
            |_, _| {},
            &t,
        );
        let _c_classic = render_check_update_button(
            "action_bar_check_update_btn",
            false,
            false,
            CheckUpdateButtonVariant::ClassicIconOnly,
            |_, _| {},
            &t,
        );
        let _c_gamepad = render_check_update_button(
            "gamepad-detail-check-update-btn",
            true,
            true,
            CheckUpdateButtonVariant::GamepadLabeled {
                focused: false,
                interactive: true,
            },
            |_, _| {},
            &t,
        );
        let _h_classic = render_hide_to_tray_button(
            "action_bar_hide_tray_btn",
            HideToTrayButtonVariant::Classic,
            |_, _| {},
            &t,
        );
        let _h_gamepad = render_hide_to_tray_button(
            "gamepad-detail-hide-to-tray-btn",
            HideToTrayButtonVariant::Gamepad {
                focused: true,
                interactive: true,
            },
            |_, _| {},
            &t,
        );
    }

    #[test]
    fn check_update_icon_color_distinguishes_checking_from_disabled() {
        let t = DesignTokens::default();
        assert_eq!(
            check_update_icon_color(true, true, &t),
            t.colors.accent_primary
        );
        assert_eq!(
            check_update_icon_color(false, true, &t),
            t.colors.text_muted
        );
        assert_eq!(
            check_update_icon_color(false, false, &t),
            t.colors.text_primary
        );
    }
}
