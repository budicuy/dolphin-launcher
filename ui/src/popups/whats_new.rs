//! Two-slide post-update "What's New" modal matching the approved v23 visual design.
//!
//! Slide 1 displays the fixed Dolphin-gradient Release Changelog banner and scrollable notes
//! sourced from `SessionEntity::app_update.changelog_history`.
//! Slide 2 displays the Dolphin-gradient Discord card (circular white icon, no shadow,
//! invite copy chip) and 4 clean repository/website links without per-row copy buttons.

use std::sync::Arc;
use std::time::Duration;

use dolphin_backend_api::LauncherBackend;
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::focus::{
    FocusCommand, FocusEngine, FocusGroup, FocusInputMode, FocusNode, FocusNodeId, FocusRole,
    FocusScope, ScopeLayer, is_node_visually_focused,
};
use dolphin_components::tokens::{DesignTokens, RootPalette, ThemeExt};
use dolphin_components::{ActiveLocale, ComponentSfxEvent, FocusScrollArea, LocaleExt};
use dolphin_domain::{ExternalTarget, GlobalSettingsPatch, ReleaseChangelogEntry};
use dolphin_ui_controllers::setup_wizard::normalize_version_tag;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClipboardItem, ColorExt, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Render,
    ScrollHandle, StatefulInteractiveElement, Styled, Task, Window, div, linear_color_stop,
    linear_gradient, svg,
};

use crate::entities::{NavigationEntity, SessionEntity};
use crate::global_hud::settings_panel::{
    ABOUT_DISCORD_URL, ABOUT_GITHUB_URL, ABOUT_HUD_REPO_URL, ABOUT_PROTON_REPO_URL,
    ABOUT_WEBSITE_URL, ChangelogLine, LAUNCHER_RELEASES_URL, format_release_date,
    parse_changelog_lines,
};

/// Focus scope identifier for [`WhatsNewModal`].
pub const WHATS_NEW_SCOPE_ID: &str = "whats_new_modal";

const MODAL_WIDTH_PX: f32 = 520.0;
const SLIDE_BODY_HEIGHT_PX: f32 = 440.0;
const SLIDE_ANIM_DURATION_MS: u64 = 320;
const DISCORD_INVITE_DISPLAY: &str = "discord.gg/MJY5fvG9Z";

fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

fn ui_scale(t: &DesignTokens) -> f32 {
    t.scale.badge_size_px / 18.0
}

fn dolphin_banner_gradient() -> gpui::Background {
    linear_gradient(
        135.0,
        linear_color_stop(RootPalette::WHATS_NEW_GRADIENT_START, 0.0),
        linear_color_stop(RootPalette::ACCENT_PRIMARY, 1.0),
    )
}

fn discord_ink_color() -> gpui::Hsla {
    RootPalette::WHATS_NEW_DISCORD_INK
}

/// Selects the changelog entry matching `current_version` (ignoring leading `v`/`V`),
/// falling back to the first cached entry when no exact match is present.
pub fn select_changelog_entry<'a>(
    history: &'a [ReleaseChangelogEntry],
    current_version: &str,
) -> Option<&'a ReleaseChangelogEntry> {
    let target = normalize_version_tag(current_version);
    if !target.is_empty()
        && let Some(exact) = history
            .iter()
            .find(|entry| normalize_version_tag(&entry.version) == target)
    {
        return Some(exact);
    }
    history.first()
}

/// Two-slide post-update modal displaying release changelog and community links.
pub struct WhatsNewModal {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    focus_handle: FocusHandle,
    scroll_handle: ScrollHandle,
    active_slide: usize,
    slide_progress: f32,
    slide_anim_gen: u64,
    slide_anim_task: Option<Task<()>>,
    scroll_refresh_task: Option<Task<()>>,
    discord_copied: bool,
    copy_reset_task: Option<Task<()>>,
}

impl WhatsNewModal {
    /// Creates a new [`WhatsNewModal`] wired to backend, navigation, and session entities.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            navigation,
            session,
            focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
            active_slide: 0,
            slide_progress: 0.0,
            slide_anim_gen: 0,
            slide_anim_task: None,
            scroll_refresh_task: None,
            discord_copied: false,
            copy_reset_task: None,
        }
    }

    fn schedule_scroll_metrics_refresh(&mut self, cx: &mut Context<Self>) {
        // Defer one frame so GPUI populates ScrollHandle bounds/max_offset and displays the scrollbar thumb immediately.
        self.scroll_refresh_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.scroll_refresh_task = None;
                cx.notify();
            });
        }));
    }

    /// Resets the modal back to Slide 1 and clears temporary copy feedback.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.slide_anim_gen = self.slide_anim_gen.wrapping_add(1);
        self.slide_anim_task = None;
        self.active_slide = 0;
        self.slide_progress = 0.0;
        self.discord_copied = false;
        self.copy_reset_task = None;
        self.scroll_handle
            .set_offset(gpui::point(Pixels::ZERO, Pixels::ZERO));
        self.schedule_scroll_metrics_refresh(cx);
        cx.notify();
    }

    /// Moves keyboard/gamepad focus into the modal scope.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        self.schedule_scroll_metrics_refresh(cx);
        cx.notify();
    }

    /// Returns the currently displayed slide index (`0` = Changelog, `1` = Community & Links).
    pub fn active_slide(&self) -> usize {
        self.active_slide
    }

    /// Returns the animated horizontal slide progress (`0.0` = Slide 1, `1.0` = Slide 2).
    pub fn slide_progress(&self) -> f32 {
        self.slide_progress
    }

    /// Switches between Slide 1 (`0`) and Slide 2 (`1`) with a smooth cubic ease-out slide animation.
    pub fn set_slide(&mut self, idx: usize, cx: &mut Context<Self>) {
        let clamped = idx.min(1);
        if self.active_slide == clamped {
            return;
        }
        self.active_slide = clamped;
        let from = self.slide_progress;
        let to = clamped as f32;
        self.slide_anim_gen = self.slide_anim_gen.wrapping_add(1);
        let gen_id = self.slide_anim_gen;

        if cfg!(test) {
            self.slide_progress = to;
            self.slide_anim_task = None;
            cx.notify();
            return;
        }

        let start = std::time::Instant::now();
        self.slide_anim_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let elapsed_ms = start.elapsed().as_millis() as u64;
                let done = elapsed_ms >= SLIDE_ANIM_DURATION_MS;
                let t = if done {
                    1.0
                } else {
                    elapsed_ms as f32 / SLIDE_ANIM_DURATION_MS as f32
                };
                let eased = ease_out_cubic(t);
                let next_progress = from + (to - from) * eased;
                let keep_going = this
                    .update(cx, |view, cx| {
                        if view.slide_anim_gen != gen_id {
                            return false;
                        }
                        view.slide_progress = if done { to } else { next_progress };
                        if done {
                            view.slide_anim_task = None;
                        }
                        cx.notify();
                        !done
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Dismisses the modal only when on Slide 2 (Slide 1 intentionally blocks `Esc`/backdrop).
    pub fn dismiss_if_allowed(&mut self, cx: &mut Context<Self>) {
        if self.active_slide == 1 {
            self.close_and_persist(cx);
        }
    }

    /// Closes the modal and persists `last_seen_changelog_version` for the active launcher version.
    pub fn close_and_persist(&mut self, cx: &mut Context<Self>) {
        let (version_to_save, already_saved) = {
            let sess = self.session.read(cx);
            let current = normalize_version_tag(&sess.app_update.current_version).to_string();
            let already = !current.is_empty()
                && sess
                    .global_settings
                    .last_seen_changelog_version
                    .as_deref()
                    .map(normalize_version_tag)
                    .is_some_and(|seen| seen == current);
            (current, already)
        };

        if !version_to_save.is_empty() && !already_saved {
            self.session.update(cx, |sess, _| {
                sess.global_settings.last_seen_changelog_version = Some(version_to_save.clone());
            });
            let backend = Arc::clone(&self.backend);
            cx.spawn(async move |_, _| {
                let _ = backend
                    .update_global_settings(GlobalSettingsPatch {
                        last_seen_changelog_version: Some(version_to_save),
                        ..Default::default()
                    })
                    .await;
            })
            .detach();
        }

        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }

    fn open_target(&self, target: ExternalTarget, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        cx.spawn(async move |_, _| {
            let _ = backend.open_external(target).await;
        })
        .detach();
    }

    fn copy_discord_invite(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(ABOUT_DISCORD_URL.to_string()));
        self.discord_copied = true;
        self.copy_reset_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.discord_copied = false;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn render_slide_1(&self, t: &DesignTokens, cx: &mut Context<Self>) -> AnyElement {
        let (current_version, entry) = {
            let sess = self.session.read(cx);
            (
                sess.app_update.current_version.clone(),
                select_changelog_entry(&sess.app_update.changelog_history, &sess.app_update.current_version)
                    .cloned(),
            )
        };

        let display_version = {
            let from_current = normalize_version_tag(&current_version);
            if !from_current.is_empty() {
                from_current.to_string()
            } else {
                entry
                    .as_ref()
                    .map(|e| normalize_version_tag(&e.version).to_string())
                    .unwrap_or_default()
            }
        };

        let date_str = entry
            .as_ref()
            .map(|e| format_release_date(&e.published_at))
            .unwrap_or_default();

        let eyebrow = if date_str.is_empty() {
            cx.tr("whats_new.banner_eyebrow_plain").to_string()
        } else {
            cx.tf("whats_new.banner_eyebrow", &[("date", &date_str)])
        };
        let heading = if display_version.is_empty() {
            cx.tr("whats_new.banner_heading_plain").to_string()
        } else {
            cx.tf("whats_new.banner_heading", &[("version", &display_version)])
        };

        // Fixed Dolphin-gradient hero banner (no logo image, no version pill badge).
        let banner = div()
            .w_full()
            .flex_shrink_0()
            .rounded(t.radius.lg)
            .p(Pixels::from(18.0 * ui_scale(t)))
            .bg(dolphin_banner_gradient())
            .border_1()
            .border_color(gpui::white().opacity(0.16))
            .mb(Pixels::from(18.0 * ui_scale(t)))
            .flex()
            .flex_col()
            .gap(Pixels::from(4.0 * ui_scale(t)))
            .child(
                div()
                    .text_size(Pixels::from(11.0 * ui_scale(t)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(gpui::white().opacity(0.82))
                    .child(eyebrow.to_uppercase()),
            )
            .child(
                div()
                    .text_size(Pixels::from(17.0 * ui_scale(t)))
                    .font_weight(FontWeight::BOLD)
                    .text_color(gpui::white())
                    .child(heading),
            )
            .child(
                div()
                    .text_size(Pixels::from(12.5 * ui_scale(t)))
                    .text_color(gpui::white().opacity(0.90))
                    .child(cx.tr("whats_new.banner_subtitle")),
            );

        let lines = entry
            .as_ref()
            .map(|e| parse_changelog_lines(&e.body))
            .unwrap_or_default();

        let mut changelog_content = div()
            .w_full()
            .flex()
            .flex_col()
            .pr(Pixels::from(12.0 * ui_scale(t)))
            .pb(Pixels::from(18.0 * ui_scale(t)));

        if lines.is_empty() {
            let releases_url = entry
                .as_ref()
                .map(|e| e.html_url.trim())
                .filter(|u| !u.is_empty())
                .unwrap_or(LAUNCHER_RELEASES_URL)
                .to_string();
            let this_open = cx.entity();
            changelog_content = changelog_content.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .text_color(t.colors.text_secondary)
                            .child(cx.tr("whats_new.empty_fallback")),
                    )
                    .child(
                        div().child(
                            Button::new(cx.tr("whats_new.open_github_releases"))
                                .id("whats_new_open_releases_btn")
                                .focus_id("whats_new_open_releases_btn")
                                .tone(ButtonTone::Secondary)
                                .size(ButtonSize::Sm)
                                .icon(
                                    svg()
                                        .path("icons/external-link.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_primary),
                                )
                                .on_activate(move |_, cx| {
                                    this_open.update(cx, |this, cx| {
                                        this.open_target(
                                            ExternalTarget::Url(releases_url.clone()),
                                            cx,
                                        );
                                    });
                                }),
                        ),
                    ),
            );
        } else {
            let mut section_started = false;
            for line in lines {
                match line {
                    ChangelogLine::Heading(heading_text) => {
                        changelog_content = changelog_content.child(
                            div()
                                .when(section_started, |d| {
                                    d.mt(Pixels::from(14.0 * ui_scale(t)))
                                })
                                .mb(Pixels::from(6.0 * ui_scale(t)))
                                .text_size(Pixels::from(11.0 * ui_scale(t)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_muted)
                                .child(heading_text.to_uppercase()),
                        );
                        section_started = true;
                    }
                    ChangelogLine::Bullet(text) => {
                        changelog_content = changelog_content.child(
                            div()
                                .mb(Pixels::from(6.0 * ui_scale(t)))
                                .flex()
                                .items_start()
                                .gap(Pixels::from(9.0 * ui_scale(t)))
                                .child(
                                    div()
                                        .mt(Pixels::from(7.0 * ui_scale(t)))
                                        .size(Pixels::from(5.0 * ui_scale(t)))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(RootPalette::ACCENT_PRIMARY),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(Pixels::from(13.0 * ui_scale(t)))
                                        .line_height(gpui::relative(1.48))
                                        .text_color(t.colors.text_secondary)
                                        .child(text),
                                ),
                        );
                        section_started = true;
                    }
                    ChangelogLine::Text(text) => {
                        changelog_content = changelog_content.child(
                            div()
                                .mb(Pixels::from(6.0 * ui_scale(t)))
                                .text_size(Pixels::from(13.0 * ui_scale(t)))
                                .line_height(gpui::relative(1.48))
                                .text_color(t.colors.text_secondary)
                                .child(text),
                        );
                        section_started = true;
                    }
                }
            }
        }

        let s = ui_scale(t);
        let max_y = f32::from(self.scroll_handle.max_offset().y).max(0.0);
        let viewport_h = f32::from(self.scroll_handle.bounds().size.height).max(0.0);
        let scrollbar_thumb: Option<AnyElement> = if max_y > 1.0 && viewport_h > 1.0 {
            let total_h = viewport_h + max_y;
            let scrolled = (-f32::from(self.scroll_handle.offset().y)).clamp(0.0, max_y);
            let track_pad = 2.0 * s;
            let track_h = (viewport_h - track_pad * 2.0).max(1.0);
            let thumb_h = ((viewport_h / total_h) * track_h).clamp(28.0 * s, track_h);
            let thumb_top = track_pad + (scrolled / max_y) * (track_h - thumb_h).max(0.0);
            Some(
                div()
                    .absolute()
                    .top(Pixels::from(thumb_top))
                    .right(Pixels::from(0.0))
                    .w(Pixels::from(5.0 * s))
                    .h(Pixels::from(thumb_h))
                    .rounded_full()
                    .bg(gpui::white().opacity(0.22))
                    .hover(|st| st.bg(RootPalette::ACCENT_PRIMARY.opacity(0.55)))
                    .into_any_element(),
            )
        } else {
            None
        };

        div()
            .w(Pixels::from(MODAL_WIDTH_PX * s))
            .flex_shrink_0()
            .h(Pixels::from(SLIDE_BODY_HEIGHT_PX * s))
            .px(Pixels::from(20.0 * s))
            .pt(Pixels::from(18.0 * s))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(banner)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .on_scroll_wheel(cx.listener(|_, _, _, cx| {
                        cx.notify();
                    }))
                    .child(
                        FocusScrollArea::new(
                            "whats_new_changelog_scroll",
                            self.scroll_handle.clone(),
                        )
                        .size_full()
                        .child(changelog_content),
                    )
                    .children(scrollbar_thumb),
            )
            .into_any_element()
    }

    fn render_slide_2(
        &self,
        interactive: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let discord_ink = discord_ink_color();
        let this_join = cx.entity();
        let this_copy = cx.entity();
        let copy_label = if self.discord_copied {
            cx.tr("common.copied").to_string()
        } else {
            DISCORD_INVITE_DISPLAY.to_string()
        };

        let discord_join_node = FocusNodeId::from("whats_new_discord_join_btn");
        let join_focused = is_node_visually_focused(cx, &discord_join_node);
        let join_btn_inner = div()
            .id("whats_new_discord_join_btn")
            .px(Pixels::from(14.0 * ui_scale(t)))
            .py(Pixels::from(8.0 * ui_scale(t)))
            .rounded(Pixels::from(8.0 * ui_scale(t)))
            .bg(gpui::white())
            .border_2()
            .border_color(if join_focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            })
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(Pixels::from(6.0 * ui_scale(t)))
            .hover(|s| s.opacity(0.92))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let target = FocusNodeId::from("whats_new_discord_join_btn");
                if !FocusEngine::activate_from_pointer(target, window, cx) {
                    this_join.update(cx, |this, cx| {
                        this.open_target(ExternalTarget::Discord, cx);
                    });
                }
            })
            .child(
                div()
                    .text_size(Pixels::from(12.5 * ui_scale(t)))
                    .font_weight(FontWeight::BOLD)
                    .text_color(discord_ink)
                    .child(cx.tr("whats_new.discord_join")),
            )
            .child(
                svg()
                    .path("icons/external-link.svg")
                    .size(Pixels::from(13.0 * ui_scale(t)))
                    .text_color(discord_ink),
            );
        let this_join_act = cx.entity();
        let join_btn: AnyElement = if interactive {
            FocusNode::new(discord_join_node, FocusRole::Action, join_btn_inner)
                .activate_sfx(Some(ComponentSfxEvent::Confirm))
                .on_activate(move |_, cx| {
                    this_join_act.update(cx, |this, cx| {
                        this.open_target(ExternalTarget::Discord, cx);
                    });
                })
                .into_any_element()
        } else {
            join_btn_inner.into_any_element()
        };

        let discord_copy_node = FocusNodeId::from("whats_new_discord_copy_btn");
        let copy_focused = is_node_visually_focused(cx, &discord_copy_node);
        let copy_btn_inner = div()
            .id("whats_new_discord_copy_btn")
            .px(Pixels::from(10.0 * ui_scale(t)))
            .py(Pixels::from(7.0 * ui_scale(t)))
            .rounded(Pixels::from(8.0 * ui_scale(t)))
            .bg(gpui::black().opacity(0.16))
            .border_1()
            .border_color(if copy_focused {
                t.colors.border_focus
            } else {
                gpui::white().opacity(0.32)
            })
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(Pixels::from(6.0 * ui_scale(t)))
            .hover(|s| s.bg(gpui::black().opacity(0.26)))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let target = FocusNodeId::from("whats_new_discord_copy_btn");
                if !FocusEngine::activate_from_pointer(target, window, cx) {
                    this_copy.update(cx, |this, cx| {
                        this.copy_discord_invite(cx);
                    });
                }
            })
            .child(
                svg()
                    .path(if self.discord_copied {
                        "icons/check.svg"
                    } else {
                        "icons/copy.svg"
                    })
                    .size(Pixels::from(13.0 * ui_scale(t)))
                    .text_color(gpui::white()),
            )
            .child(
                div()
                    .font_family(t.typography.font_mono)
                    .text_size(Pixels::from(12.0 * ui_scale(t)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(gpui::white())
                    .child(copy_label),
            );
        let this_copy_act = cx.entity();
        let copy_btn: AnyElement = if interactive {
            FocusNode::new(discord_copy_node, FocusRole::Action, copy_btn_inner)
                .activate_sfx(Some(ComponentSfxEvent::Confirm))
                .on_activate(move |_, cx| {
                    this_copy_act.update(cx, |this, cx| {
                        this.copy_discord_invite(cx);
                    });
                })
                .into_any_element()
        } else {
            copy_btn_inner.into_any_element()
        };

        // Dolphin-gradient Discord card with circular white icon box (NO shadow).
        let discord_card = div()
            .w_full()
            .rounded(t.radius.lg)
            .p(Pixels::from(18.0 * ui_scale(t)))
            .mb(Pixels::from(16.0 * ui_scale(t)))
            .bg(dolphin_banner_gradient())
            .border_1()
            .border_color(gpui::white().opacity(0.16))
            .flex()
            .flex_col()
            .gap(Pixels::from(12.0 * ui_scale(t)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(Pixels::from(12.0 * ui_scale(t)))
                    .child(
                        div()
                            .size(Pixels::from(46.0 * ui_scale(t)))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(gpui::white())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path("icons/discord-filled.svg")
                                    .size(Pixels::from(24.0 * ui_scale(t)))
                                    .text_color(discord_ink),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(Pixels::from(3.0 * ui_scale(t)))
                            .child(
                                div()
                                    .text_size(Pixels::from(15.5 * ui_scale(t)))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(gpui::white())
                                    .child(cx.tr("whats_new.discord_title")),
                            )
                            .child(
                                div()
                                    .text_size(Pixels::from(12.0 * ui_scale(t)))
                                    .line_height(gpui::relative(1.42))
                                    .text_color(gpui::white().opacity(0.90))
                                    .child(cx.tr("whats_new.discord_desc")),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(Pixels::from(8.0 * ui_scale(t)))
                    .child(join_btn)
                    .child(copy_btn),
            );

        let rows_list = div()
            .w_full()
            .border_t_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .child(self.render_link_row(
                "whats_new_row_launcher",
                "icons/github.svg",
                "Dolphin Launcher",
                "github.com/budicuy/dolphin-launcher",
                ABOUT_GITHUB_URL,
                interactive,
                t,
                cx,
            ))
            .child(self.render_link_row(
                "whats_new_row_proton",
                "icons/github.svg",
                "Dolphin Proton",
                "github.com/budicuy/dolphin-proton",
                ABOUT_PROTON_REPO_URL,
                interactive,
                t,
                cx,
            ))
            .child(self.render_link_row(
                "whats_new_row_hud",
                "icons/github.svg",
                "Dolphin HUD",
                "github.com/budicuy/dolphin-hud",
                ABOUT_HUD_REPO_URL,
                interactive,
                t,
                cx,
            ))
            .child(self.render_link_row(
                "whats_new_row_website",
                "icons/globe.svg",
                cx.tr("whats_new.website_label"),
                "dolphinlauncher.vercel.app",
                ABOUT_WEBSITE_URL,
                interactive,
                t,
                cx,
            ));

        // Slide 2 intentionally has NO scrollbar.
        let s = ui_scale(t);
        div()
            .w(Pixels::from(MODAL_WIDTH_PX * s))
            .flex_shrink_0()
            .h(Pixels::from(SLIDE_BODY_HEIGHT_PX * s))
            .px(Pixels::from(20.0 * s))
            .pt(Pixels::from(18.0 * s))
            .pb(Pixels::from(14.0 * s))
            .flex()
            .flex_col()
            .justify_center()
            .overflow_hidden()
            .child(discord_card)
            .child(rows_list)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_link_row(
        &self,
        id: &'static str,
        icon_path: &'static str,
        title: &'static str,
        display_url: &'static str,
        target_url: &'static str,
        interactive: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let node_id = FocusNodeId::from(id);
        let is_focused = is_node_visually_focused(cx, &node_id);
        let this_click = cx.entity();
        let this_act = cx.entity();
        let click_node = node_id.clone();

        let row = div()
            .id(id)
            .w_full()
            .py(Pixels::from(9.0 * ui_scale(t)))
            .px(Pixels::from(4.0 * ui_scale(t)))
            .border_b_1()
            .border_color(if is_focused {
                t.colors.border_focus
            } else {
                t.colors.border_subtle
            })
            .bg(if is_focused {
                t.colors.bg_surface_hover
            } else {
                t.colors.transparent
            })
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_between()
            .gap(Pixels::from(10.0 * ui_scale(t)))
            .hover(|s| s.bg(t.colors.bg_surface_hover))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                if !FocusEngine::activate_from_pointer(click_node.clone(), window, cx) {
                    this_click.update(cx, |this, cx| {
                        this.open_target(ExternalTarget::Url(target_url.to_string()), cx);
                    });
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(Pixels::from(10.0 * ui_scale(t)))
                    .child(
                        svg()
                            .path(icon_path)
                            .size(Pixels::from(16.0 * ui_scale(t)))
                            .flex_shrink_0()
                            .text_color(t.colors.text_secondary),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(Pixels::from(1.0 * ui_scale(t)))
                            .child(
                                div()
                                    .text_size(Pixels::from(13.0 * ui_scale(t)))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(Pixels::from(11.5 * ui_scale(t)))
                                    .text_color(t.colors.text_muted)
                                    .truncate()
                                    .child(display_url),
                            ),
                    ),
            )
            .child(
                svg()
                    .path("icons/external-link.svg")
                    .size(Pixels::from(13.5 * ui_scale(t)))
                    .flex_shrink_0()
                    .text_color(t.colors.text_muted),
            );

        if !interactive {
            return row.into_any_element();
        }
        FocusNode::new(node_id, FocusRole::Action, row)
            .activate_sfx(Some(ComponentSfxEvent::Confirm))
            .on_activate(move |_, cx| {
                this_act.update(cx, |this, cx| {
                    this.open_target(ExternalTarget::Url(target_url.to_string()), cx);
                });
            })
            .into_any_element()
    }
}

impl Focusable for WhatsNewModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for WhatsNewModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let t = *t;
        let on_slide_2 = self.active_slide == 1;

        let close_btn: AnyElement = if on_slide_2 {
            let this_close = cx.entity();
            let close_node = FocusNodeId::from("whats_new_close_btn");
            let focused = is_node_visually_focused(cx, &close_node);
            let inner = div()
                .id("whats_new_close_btn")
                .size(Pixels::from(28.0 * ui_scale(&t)))
                .rounded(Pixels::from(7.0 * ui_scale(&t)))
                .border_1()
                .border_color(if focused {
                    t.colors.border_focus
                } else {
                    t.colors.transparent
                })
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(t.colors.bg_surface_hover))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let target = FocusNodeId::from("whats_new_close_btn");
                    if !FocusEngine::activate_from_pointer(target, window, cx) {
                        this_close.update(cx, |this, cx| {
                            this.close_and_persist(cx);
                        });
                    }
                })
                .child(
                    svg()
                        .path("icons/x.svg")
                        .size(Pixels::from(14.0 * ui_scale(&t)))
                        .text_color(t.colors.text_muted),
                );
            let this_close_act = cx.entity();
            FocusNode::new(close_node, FocusRole::Action, inner)
                .activate_sfx(Some(ComponentSfxEvent::Back))
                .on_activate(move |_, cx| {
                    this_close_act.update(cx, |this, cx| {
                        this.close_and_persist(cx);
                    });
                })
                .into_any_element()
        } else {
            // Keep identical header height on Slide 1 with close button hidden.
            div()
                .size(Pixels::from(28.0 * ui_scale(&t)))
                .into_any_element()
        };

        let header = div()
            .w_full()
            .px(Pixels::from(20.0 * ui_scale(&t)))
            .py(Pixels::from(15.0 * ui_scale(&t)))
            .border_b_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(Pixels::from(15.0 * ui_scale(&t)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_primary)
                    .child(cx.tr("whats_new.title")),
            )
            .child(close_btn);

        let modal_w = MODAL_WIDTH_PX * ui_scale(&t);
        let slide_body_h = SLIDE_BODY_HEIGHT_PX * ui_scale(&t);
        let slide_1 = self.render_slide_1(&t, cx);
        let slide_2 = self.render_slide_2(on_slide_2, &t, cx);
        let slide_track = div()
            .w(Pixels::from(modal_w * 2.0))
            .h(Pixels::from(slide_body_h))
            .flex()
            .flex_row()
            .flex_shrink_0()
            .ml(Pixels::from(-self.slide_progress * modal_w))
            .child(slide_1)
            .child(slide_2);
        let slide_body = div()
            .w(Pixels::from(modal_w))
            .h(Pixels::from(slide_body_h))
            .overflow_hidden()
            .flex()
            .flex_row()
            .child(slide_track);

        let this_d0 = cx.entity();
        let this_d1 = cx.entity();
        let dot_0_w = 6.0 + 12.0 * (1.0 - self.slide_progress);
        let dot_1_w = 6.0 + 12.0 * self.slide_progress;
        let dots = div()
            .flex()
            .items_center()
            .gap(Pixels::from(6.0 * ui_scale(&t)))
            .child(
                div()
                    .id("whats_new_dot_0")
                    .h(Pixels::from(6.0 * ui_scale(&t)))
                    .w(Pixels::from(dot_0_w * ui_scale(&t)))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if !on_slide_2 {
                        RootPalette::ACCENT_PRIMARY
                    } else {
                        gpui::white().opacity(0.22)
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        this_d0.update(cx, |this, cx| this.set_slide(0, cx));
                    }),
            )
            .child(
                div()
                    .id("whats_new_dot_1")
                    .h(Pixels::from(6.0 * ui_scale(&t)))
                    .w(Pixels::from(dot_1_w * ui_scale(&t)))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if on_slide_2 {
                        RootPalette::ACCENT_PRIMARY
                    } else {
                        gpui::white().opacity(0.22)
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        this_d1.update(cx, |this, cx| this.set_slide(1, cx));
                    }),
            );

        let this_pri = cx.entity();
        let mut foot_btns = div()
            .flex()
            .items_center()
            .gap(Pixels::from(6.0 * ui_scale(&t)));

        if on_slide_2 {
            let this_back = cx.entity();
            foot_btns = foot_btns.child(
                Button::new(cx.tr("common.back"))
                    .id("whats_new_back_btn")
                    .focus_id("whats_new_back_btn")
                    .tone(ButtonTone::Ghost)
                    .size(ButtonSize::Sm)
                    .sfx(Some(ComponentSfxEvent::Back))
                    .on_activate(move |_, cx| {
                        this_back.update(cx, |this, cx| {
                            this.set_slide(0, cx);
                        });
                    }),
            );
        }

        let primary_label = if on_slide_2 {
            cx.tr("common.done")
        } else {
            cx.tr("whats_new.next")
        };
        let primary_btn = Button::new(primary_label)
            .id("whats_new_primary_btn")
            .focus_id("whats_new_primary_btn")
            .tone(ButtonTone::Primary)
            .size(ButtonSize::Sm)
            .sfx(Some(ComponentSfxEvent::Confirm))
            .on_activate(move |_, cx| {
                this_pri.update(cx, |this, cx| {
                    if this.active_slide == 0 {
                        this.set_slide(1, cx);
                    } else {
                        this.close_and_persist(cx);
                    }
                });
            });
        foot_btns = foot_btns.child(primary_btn);

        let footer = div()
            .w_full()
            .px(Pixels::from(20.0 * ui_scale(&t)))
            .py(Pixels::from(13.0 * ui_scale(&t)))
            .border_t_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .justify_between()
            .child(dots)
            .child(foot_btns);

        let modal_card = div()
            .id("whats_new_card")
            .w(Pixels::from(modal_w))
            .bg(t.colors.bg_modal)
            .border_1()
            .border_color(t.colors.border_strong)
            .rounded(Pixels::from(14.0 * ui_scale(&t)))
            .overflow_hidden()
            .shadow_xl()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(slide_body)
            .child(footer);

        let scoped_card = FocusGroup::new("whats_new.body", modal_card);
        let backdrop_entity = cx.entity();
        let back_entity = cx.entity();

        let overlay = div()
            .id("whats_new_backdrop")
            .track_focus(&self.focus_handle)
            .key_context("whats_new_modal")
            .absolute()
            .inset_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(Pixels::from(24.0 * ui_scale(&t)))
            .bg(t.colors.bg_overlay_dim)
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                backdrop_entity.update(cx, |this, cx| {
                    this.dismiss_if_allowed(cx);
                });
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "right" => {
                        this.set_slide(1, cx);
                        cx.stop_propagation();
                    }
                    "left" => {
                        this.set_slide(0, cx);
                        cx.stop_propagation();
                    }
                    "escape" => {
                        this.dismiss_if_allowed(cx);
                        cx.stop_propagation();
                    }
                    "enter" | "space" => {
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Activate,
                            FocusInputMode::Keyboard,
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(scoped_card);

        FocusScope::new(WHATS_NEW_SCOPE_ID, ScopeLayer::Modal, overlay)
            .default_node("whats_new_primary_btn")
            .on_dismiss(move |_, cx| {
                back_entity.update(cx, |this, cx| {
                    this.dismiss_if_allowed(cx);
                });
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolphin_domain::ActivePopup;
    use gpui::AppContext;

    fn sample_entry(version: &str, body: &str) -> ReleaseChangelogEntry {
        ReleaseChangelogEntry {
            version: version.into(),
            title: version.into(),
            body: body.into(),
            published_at: "2026-12-31T00:00:00Z".into(),
            html_url: "https://github.com/budicuy/dolphin-launcher/releases".into(),
            prerelease: false,
        }
    }

    #[test]
    fn select_changelog_entry_matches_normalized_version_then_falls_back_to_first() {
        let history = vec![
            sample_entry("v0.19.0", "### Added\n- Newer"),
            sample_entry("v0.18.1", "### Fixed\n- Exact"),
        ];

        assert_eq!(
            select_changelog_entry(&history, "0.18.1").map(|e| e.version.as_str()),
            Some("v0.18.1")
        );
        assert_eq!(
            select_changelog_entry(&history, "v0.18.1").map(|e| e.version.as_str()),
            Some("v0.18.1")
        );
        assert_eq!(
            select_changelog_entry(&history, "0.17.0").map(|e| e.version.as_str()),
            Some("v0.19.0")
        );
        assert_eq!(select_changelog_entry(&[], "0.18.1"), None);
    }

    #[test]
    fn whats_new_modal_slide_transitions_and_dismiss_rules() {
        let backend = crate::global_hud::settings_panel::test_mock_backend();
        gpui_platform::headless()
            .with_quit_mode(gpui::QuitMode::Explicit)
            .run(move |cx| {
                let backend = Arc::clone(&backend);
                cx.spawn(async move |cx| {
                    cx.update(|cx| {
                        let nav = cx.new(|_| {
                            let mut n = NavigationEntity::new();
                            n.open_popup(ActivePopup::WhatsNew);
                            n
                        });
                        let session = cx.new(|_| {
                            let mut s = SessionEntity::new();
                            s.app_update.current_version = "0.18.1".into();
                            s.global_settings.last_seen_changelog_version = Some("0.18.0".into());
                            s
                        });
                        let modal = cx.new(|cx| {
                            WhatsNewModal::new(Arc::clone(&backend), nav.clone(), session.clone(), cx)
                        });

                        // Slide 1 blocks dismiss and does not persist.
                        modal.update(cx, |m, cx| {
                            assert_eq!(m.active_slide(), 0);
                            m.dismiss_if_allowed(cx);
                        });
                        assert_eq!(nav.read(cx).popup, ActivePopup::WhatsNew);
                        assert_eq!(
                            session
                                .read(cx)
                                .global_settings
                                .last_seen_changelog_version
                                .as_deref(),
                            Some("0.18.0")
                        );

                        // Switching to Slide 2 allows dismiss and persists current version.
                        modal.update(cx, |m, cx| {
                            m.set_slide(1, cx);
                            assert_eq!(m.active_slide(), 1);
                            assert_eq!(m.slide_progress(), 1.0);
                            m.dismiss_if_allowed(cx);
                        });
                        assert_eq!(nav.read(cx).popup, ActivePopup::None);
                        assert_eq!(
                            session
                                .read(cx)
                                .global_settings
                                .last_seen_changelog_version
                                .as_deref(),
                            Some("0.18.1")
                        );

                        // Reset returns to Slide 1 and clears copy state.
                        modal.update(cx, |m, cx| {
                            m.set_slide(1, cx);
                            m.discord_copied = true;
                            m.reset(cx);
                            assert_eq!(m.active_slide(), 0);
                            assert_eq!(m.slide_progress(), 0.0);
                            assert!(!m.discord_copied);
                        });
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
