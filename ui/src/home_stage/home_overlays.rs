//! HomeStage HUD overlays: LimitedBanner, GameInfoOverlay, SessionStatusOverlay, and ActionBar.

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, ElementId, Entity, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window,
    div, img, relative, svg,
};
pub use dolphin_app_state::{
    format_bytes, format_bytes_compact, format_gb, format_speed, format_speed_bps,
    pick_game_icon_path,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::{
    ActiveLocale, ComponentSfxEvent, LocaleExt, ThemeExt, TooltipPlacement, TooltipWrapper,
};
use dolphin_domain::{
    ActivePopup, AfterLaunchAction, BackendError, ButtonType, ConnectivityStatus, GameAction,
    GameEntry, GameSettingTab, InstallCard, InstallDetails, InstallId, InstallSettings,
    QueueCommand, RunningState,
};
pub use dolphin_home_stage::overlays::{
    ActiveActionState, ConnectivityBannerInfo, PrimaryActionOverlay, PrimaryButtonPresentation,
    apply_primary_action_overlay, clamped_percent, connectivity_banner_info,
    format_install_version_badge, map_button_tone, primary_button_presentation,
    resolve_active_action_state, should_show_hide_to_tray_button,
};

use dolphin_components::button::ButtonTone;
use dolphin_components::focus::{
    FocusDirection, FocusEngine, FocusGroup, FocusNode, FocusNodeId, FocusRole, SpilloverPolicy,
    is_node_visually_focused,
};
use dolphin_components::tokens::{DesignTokens, focus_glow_shadow};
use crate::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use crate::render_game_icon_badge;
use crate::shared_actions::{
    CheckUpdateButtonVariant, CheckUpdateTracker, HideToTrayButtonVariant,
    PrimaryActionButtonVariant, is_check_update_disabled, localize_primary_label,
    render_check_update_button, render_hide_to_tray_button_with_locale,
    render_primary_action_button, spawn_check_update, trigger_hide_to_tray,
};

pub struct HomeOverlaysView {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    session: Entity<SessionEntity>,
    check_update_tooltip: Entity<TooltipWrapper>,
    check_update: CheckUpdateTracker,
    pending_launches: HashSet<InstallId>,
    preflighted_catalog_games: HashSet<String>,
}

impl HomeOverlaysView {
    /// Creates a new [`HomeOverlaysView`] observing library, queue, and session stores.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&library, |this, lib, cx| {
            let lib_read = lib.read(cx);
            this.check_update.clear_up_to_date_if_updated(lib_read);
            let pending_preflight = if lib_read.active_install().is_none() {
                lib_read
                    .active_catalog_entry()
                    .filter(|g| g.download_size_bytes == 0)
                    .map(|g| g.id.clone())
            } else {
                None
            };
            if let Some(gid) = pending_preflight {
                this.ensure_catalog_preflight(&gid, cx);
            }
            this.check_update_tooltip.update(cx, |_, cx| cx.notify());
            cx.notify();
        })
        .detach();

        cx.observe(&queue, |this, _, cx| {
            this.check_update_tooltip.update(cx, |_, cx| cx.notify());
            cx.notify();
        })
        .detach();

        cx.observe(&session, |this, sess, cx| {
            let sess_read = sess.read(cx);
            this.pending_launches
                .retain(|id| sess_read.running_state_for(id) == RunningState::Idle);
            let active_not_idle = this
                .library
                .read(cx)
                .active_install_id
                .as_deref()
                .is_some_and(|id| sess_read.running_state_for(id) != RunningState::Idle);
            if active_not_idle {
                this.check_update.clear_up_to_date();
            }
            this.check_update_tooltip.update(cx, |_, cx| cx.notify());
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|this, cx| {
            this.check_update_tooltip.update(cx, |_, cx| cx.notify());
            cx.notify();
        })
        .detach();

        cx.observe_global::<ActiveLocale>(|this, cx| {
            let tip_text = cx.tr("home.check_update");
            this.check_update_tooltip
                .update(cx, |tip, cx| tip.set_text(tip_text, cx));
            cx.notify();
        })
        .detach();

        let weak_view = cx.weak_entity();
        let check_update_label = cx.tr("home.check_update");
        let check_update_tooltip = cx.new(|_| {
            TooltipWrapper::new(
                move |_, cx| {
                    let t = *cx.tokens();
                    let Some(view) = weak_view.upgrade() else {
                        return div().into_any_element();
                    };
                    let (is_checking, is_launch_pending, install_id, btn_type, running) = {
                        let this = view.read(cx);
                        let lib = this.library.read(cx);
                        let queue = this.queue.read(cx);
                        let sess = this.session.read(cx);
                        if let Some(card) = lib.active_install() {
                            let action_state =
                                resolve_active_action_state(card, None, None, queue);
                            (
                                this.check_update.is_checking(),
                                this.pending_launches.contains(&card.id),
                                Some(card.id.clone()),
                                action_state.button_type,
                                sess.running_state_for(&card.id),
                            )
                        } else {
                            (
                                this.check_update.is_checking(),
                                false,
                                None,
                                ButtonType::Launch,
                                RunningState::Idle,
                            )
                        }
                    };

                    let disabled = install_id.is_none()
                        || is_check_update_disabled(
                            is_checking,
                            is_launch_pending,
                            btn_type,
                            running,
                        );

                    let view_for_click = view.clone();
                    let target_id = install_id.unwrap_or_default();
                    let node_id = FocusNodeId::from("classic.action.check_update");
                    let is_focused = !disabled && is_node_visually_focused(cx, &node_id);
                    let click_id = node_id.clone();
                    let view_for_activate = view.clone();
                    let target_for_activate = target_id.clone();
                    let btn = render_check_update_button(
                        "action_bar_check_update_btn",
                        is_checking,
                        disabled,
                        CheckUpdateButtonVariant::ClassicIconOnly,
                        move |window, cx| {
                            if !FocusEngine::activate_from_pointer(click_id.clone(), window, cx) {
                                let target_id = target_id.clone();
                                view_for_click.update(cx, |this, cx| {
                                    this.start_check_update(target_id, true, cx);
                                });
                            }
                        },
                        &t,
                    );
                    let wrapped = div()
                        .rounded(t.radius.md)
                        .when(is_focused, |d| {
                            d.bg(t.colors.bg_surface_elevated)
                                .border_2()
                                .border_color(t.colors.border_focus)
                                .shadow(focus_glow_shadow(&t))
                        })
                        .child(btn);
                    if disabled {
                        wrapped.into_any_element()
                    } else {
                        FocusNode::new(node_id, FocusRole::Action, wrapped)
                            .activate_sfx(Some(ComponentSfxEvent::Confirm))
                            .on_activate(move |_, cx| {
                                let target_id = target_for_activate.clone();
                                view_for_activate.update(cx, |this, cx| {
                                    this.start_check_update(target_id, false, cx);
                                });
                            })
                            .into_any_element()
                    }
                },
                check_update_label,
            )
            .placement(TooltipPlacement::Top)
        });

        Self {
            backend,
            navigation,
            library,
            queue,
            session,
            check_update_tooltip,
            check_update: CheckUpdateTracker::new(),
            pending_launches: HashSet::new(),
            preflighted_catalog_games: HashSet::new(),
        }
    }

    fn ensure_catalog_preflight(&mut self, game_id: &str, cx: &mut Context<Self>) {
        if self.preflighted_catalog_games.insert(game_id.to_string()) {
            let backend = Arc::clone(&self.backend);
            let gid = game_id.to_string();
            cx.background_executor()
                .spawn(async move {
                    let _ = backend.resolve_game_preflight(&gid, "").await;
                })
                .detach();
        }
    }

    /// Wraps a Classic Home action control in an opaque focus ring driven by [`FocusEngine`].
    fn action_focus_wrap(
        &self,
        node_id: &FocusNodeId,
        t: &DesignTokens,
        cx: &App,
        child: impl IntoElement,
    ) -> gpui::Div {
        let focused = is_node_visually_focused(cx, node_id);
        div()
            .rounded(t.radius.md)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            })
            .when(focused, |d| {
                d.bg(t.colors.bg_surface_elevated)
                    .shadow(focus_glow_shadow(t))
            })
            .child(child)
    }

    /// Spawns a backend future on GPUI's background executor and reports errors via session toast.
    fn dispatch_backend_future<F>(&self, cx: &mut Context<Self>, fut: F)
    where
        F: Future<Output = Result<(), BackendError>> + Send + 'static,
    {
        let session = self.session.clone();
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |_this, cx| {
            if let Err(err) = task.await {
                session.update(cx, |sess, cx| {
                    sess.push_toast(err.to_string(), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Mutates [`NavigationEntity`] and notifies shell observers so drawers and popups update immediately.
    fn update_navigation<F>(&self, cx: &mut Context<Self>, mutate: F)
    where
        F: FnOnce(&mut NavigationEntity),
    {
        self.navigation.update(cx, |nav, cx| {
            mutate(nav);
            cx.notify();
        });
    }

    fn render_limited_banner(
        &self,
        banner: ConnectivityBannerInfo,
        connectivity: ConnectivityStatus,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = *cx.tokens();
        let (title, message) = match connectivity {
            ConnectivityStatus::Slow => (
                cx.tr("home.connectivity_slow_title"),
                cx.tr("home.connectivity_slow_msg"),
            ),
            ConnectivityStatus::Limited => (
                cx.tr("home.connectivity_limited_title"),
                cx.tr("home.connectivity_limited_msg"),
            ),
            ConnectivityStatus::Offline => (
                cx.tr("home.connectivity_offline_title"),
                cx.tr("home.connectivity_offline_msg"),
            ),
            ConnectivityStatus::Online => (banner.title, banner.message),
        };
        let (bg_color, border_color, accent_color) = if banner.is_critical {
            (t.colors.danger_soft, t.colors.danger, t.colors.danger)
        } else {
            (t.colors.warning_soft, t.colors.warning, t.colors.warning)
        };

        div()
            .id("limited_connectivity_banner")
            .max_w(t.scale.hud_banner_max_width())
            .px(t.scale.space_md())
            .py(t.scale.space_sm())
            .bg(bg_color)
            .border_1()
            .border_color(border_color)
            .rounded(t.radius.md)
            .flex()
            .items_start()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .mt(t.scale.space_xxs())
                    .size(t.scale.pulsing_dot_size())
                    .rounded(t.radius.full)
                    .bg(accent_color),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child(message),
                    ),
            )
    }

    fn render_top_left_brand_and_banner(
        &self,
        banner_opt: Option<ConnectivityBannerInfo>,
        connectivity: ConnectivityStatus,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = *cx.tokens();
        let show_brand_logo = self.session.read(cx).global_settings.show_brand_logo;
        let mut cluster = div()
            .id("home_overlays_top_brand_cluster")
            .flex()
            .flex_col()
            .items_start()
            .gap(t.scale.space_sm());

        if show_brand_logo {
            cluster = cluster.child(
                div()
                    .id("home_overlays_brand_logo")
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        img("logo/logo-horizontal.png")
                            .w(t.scale.home_brand_logo_width())
                            .h(t.scale.home_brand_logo_height())
                            .object_fit(ObjectFit::Contain),
                    ),
            );
        }

        if let Some(banner) = banner_opt {
            cluster = cluster.child(self.render_limited_banner(banner, connectivity, cx));
        }

        cluster
    }

    fn render_game_info_overlay(
        &self,
        card: &InstallCard,
        details: Option<&InstallDetails>,
        _settings: Option<&InstallSettings>,
        catalog_entry: Option<&GameEntry>,
        action_state: &ActiveActionState,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = *cx.tokens();

        let title = details
            .map(|d| d.display_name.clone())
            .unwrap_or_else(|| card.display_name.clone());
        let installed_ver = details
            .map(|d| d.version.clone())
            .unwrap_or_else(|| card.installed_version.clone());
        let latest_ver = details
            .and_then(|d| d.latest_version.clone())
            .unwrap_or_else(|| card.latest_version.clone());
        let has_update = dolphin_domain::is_update_available(&installed_ver, &latest_ver);

        let description = catalog_entry
            .map(|g| g.description.clone())
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| cx.tr("home.default_managed_desc").to_string());

        let icon_path = pick_game_icon_path([
            card.icon_path.as_deref(),
            details.and_then(|d| d.icon_url.as_deref()),
            catalog_entry.and_then(|g| g.icon_url.as_deref()),
        ]);

        let is_installed = installed_ver != "0.0.0";
        let catalog_latest = catalog_entry
            .map(|g| g.latest_version.as_str())
            .unwrap_or("")
            .trim();
        let effective_latest_ver = if !latest_ver.trim().is_empty() && latest_ver.trim() != "0.0.0" {
            latest_ver.trim()
        } else if !catalog_latest.is_empty() && catalog_latest != "0.0.0" {
            catalog_latest
        } else {
            ""
        };
        let version_label = if card.is_local_game || installed_ver.eq_ignore_ascii_case("local") {
            Some(cx.tr("common.local").to_string())
        } else if is_installed {
            Some(format_install_version_badge(&installed_ver))
        } else if !effective_latest_ver.is_empty() {
            Some(format_install_version_badge(effective_latest_ver))
        } else {
            None
        };

        let publisher = catalog_entry
            .and_then(|g| g.overview.publisher.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let mut header_meta = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xs());

        let mut has_meta_segment = false;
        let push_sep = |row: gpui::Div, has_prev: bool| -> gpui::Div {
            if has_prev {
                row.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child("\u{00b7}"),
                )
            } else {
                row
            }
        };

        if let Some(pub_name) = publisher {
            header_meta = header_meta.child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.colors.text_secondary)
                    .child(pub_name.to_string()),
            );
            has_meta_segment = true;
        }

        if let Some(ver) = version_label {
            header_meta = push_sep(header_meta, has_meta_segment).child(
                div()
                    .text_size(t.typography.xs())
                    .font_family(t.typography.font_mono)
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.colors.text_secondary)
                    .child(ver),
            );
            has_meta_segment = true;
        }

        let (size_bytes, size_icon) = if action_state.total_bytes > 0 {
            (action_state.total_bytes, "icons/download.svg")
        } else if is_installed {
            let installed_bytes = details
                .map(|d| d.installed_size_bytes)
                .filter(|&b| b > 0)
                .unwrap_or(0);
            (installed_bytes, "icons/folder.svg")
        } else {
            let download_bytes = catalog_entry
                .map(|g| {
                    if g.download_size_bytes > 0 {
                        g.download_size_bytes
                    } else {
                        g.installed_size_bytes
                    }
                })
                .unwrap_or(0);
            (download_bytes, "icons/download.svg")
        };

        if size_bytes > 0 {
            header_meta = push_sep(header_meta, has_meta_segment).child(
                div()
                    .id("game_info_download_size_pill")
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xxs())
                    .child(
                        svg()
                            .path(size_icon)
                            .size(t.typography.xs())
                            .text_color(t.colors.text_muted),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_family(t.typography.font_mono)
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.colors.text_secondary)
                            .child(format_gb(size_bytes)),
                    ),
            );
            has_meta_segment = true;
        }

        if !is_installed {
            header_meta = push_sep(header_meta, has_meta_segment).child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("common.not_installed")),
            );
        } else if has_update {
            header_meta = push_sep(header_meta, has_meta_segment).child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.action_update)
                    .child(cx.tf("home.update_ready_badge", &[("version", latest_ver.as_str())])),
            );
        }

        div()
            .id("game_info_overlay")
            .max_w(t.scale.hud_info_max_width())
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_md())
                    .child(render_game_icon_badge(
                        icon_path,
                        t.scale.hud_game_icon_size(),
                        t.radius.lg,
                        t.scale.icon_lg(),
                        t.colors.bg_hud_pill,
                        &t,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.hero())
                                    .line_height(gpui::relative(1.05))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(title),
                            )
                            .child(header_meta),
                    ),
            )
            .child(
                div()
                    .text_size(t.typography.body())
                    .text_color(t.colors.text_secondary)
                    .child(description),
            )
    }

    fn resolve_primary_presentation(
        &self,
        card: &InstallCard,
        action_state: &ActiveActionState,
        running_state: RunningState,
    ) -> PrimaryButtonPresentation {
        self.check_update.resolve_primary_presentation(
            &card.id,
            action_state.button_type,
            running_state,
            action_state.is_pausing,
            action_state.progress,
            self.pending_launches.contains(&card.id),
        )
    }

    fn render_action_bar(
        &self,
        card: &InstallCard,
        action_state: &ActiveActionState,
        game_running_state: RunningState,
        global_running_state: RunningState,
        after_launch: AfterLaunchAction,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = *cx.tokens();
        let install_id = card.id.clone();

        let presentation =
            self.resolve_primary_presentation(card, action_state, game_running_state);

        let mut container = div()
            .id("home_action_bar")
            .flex()
            .flex_col()
            .items_end()
            .gap(t.scale.space_sm());

        // Live progress & speed readout pill when a job is active or paused
        if let Some(job_title) = &action_state.active_job_title {
            let pct = action_state.progress.map(clamped_percent).unwrap_or(0);
            let frac = action_state
                .progress
                .map(|p| if p.is_nan() { 0.0 } else { p.clamp(0.0, 1.0) })
                .unwrap_or(0.0);

            let right_readout = if let Some(speed) = action_state.speed_bps {
                let pct_str = pct.to_string();
                let speed_str = format_speed_bps(speed);
                cx.tf("home.progress_speed", &[("pct", &pct_str), ("speed", &speed_str)])
            } else if action_state.button_type == ButtonType::Queued {
                cx.tr("common.queued").to_string()
            } else {
                let pct_str = pct.to_string();
                cx.tf("home.progress_paused", &[("pct", &pct_str)])
            };

            let bytes_readout = if action_state.total_bytes > 0 {
                format!(
                    "{} / {}",
                    format_bytes_compact(action_state.bytes_downloaded),
                    format_bytes_compact(action_state.total_bytes)
                )
            } else {
                String::new()
            };

            let fill_color = match action_state.button_type {
                ButtonType::Pause => t.colors.action_pause,
                ButtonType::Resume => t.colors.action_resume,
                _ => t.colors.accent_primary,
            };

            let title_readout = match action_state.active_job_phase.as_deref() {
                Some(phase) if !phase.is_empty() => format!("{job_title} · {phase}"),
                _ => job_title.clone(),
            };

            let mut telemetry_pill = div()
                .id("action_bar_live_telemetry")
                .min_w(t.scale.hud_telemetry_min_width())
                .px(t.scale.space_md())
                .py(t.scale.space_sm())
                .bg(t.colors.bg_hud_pill)
                .border_1()
                .border_color(t.colors.border_subtle)
                .rounded(t.radius.md)
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_md())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(title_readout),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .font_family(t.typography.font_mono)
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.colors.text_secondary)
                                .child(right_readout),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(t.scale.hud_progress_bar_height())
                        .bg(t.colors.ring_track)
                        .rounded(t.radius.full)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(frac))
                                .bg(fill_color)
                                .rounded(t.radius.full),
                        ),
                );

            if !bytes_readout.is_empty() {
                telemetry_pill = telemetry_pill.child(
                    div()
                        .flex()
                        .justify_end()
                        .text_size(t.typography.xs())
                        .font_family(t.typography.font_mono)
                        .text_color(t.colors.text_muted)
                        .child(bytes_readout),
                );
            }

            container = container.child(telemetry_pill);
        }

        // Action buttons row: [Settings Gear] [Primary Action Button]
        let mut buttons_row = div()
            .id("action_bar_buttons_row")
            .flex()
            .items_center()
            .gap(t.scale.space_sm());

        let id_settings = install_id.clone();
        let settings_node_id = FocusNodeId::from("classic.action.settings");
        let settings_click_id = settings_node_id.clone();
        let settings_entity_act = cx.entity();
        let settings_gear_btn = div()
            .id("action_bar_settings_btn")
            .size(t.scale.control_height_lg())
            .flex()
            .items_center()
            .justify_center()
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.md)
            .cursor_pointer()
            .hover(|s| {
                s.bg(t.colors.bg_surface_hover)
                    .border_color(t.colors.border_focus)
            })
            .child(
                svg()
                    .path("icons/settings.svg")
                    .size(t.scale.icon_md())
                    .text_color(t.colors.text_primary),
            )
            .on_click(move |_, window, cx| {
                let _ = FocusEngine::activate_from_pointer(settings_click_id.clone(), window, cx);
            });
        buttons_row = buttons_row.child(
            FocusNode::new(
                settings_node_id.clone(),
                FocusRole::Action,
                self.action_focus_wrap(&settings_node_id, &t, cx, settings_gear_btn),
            )
            .activate_sfx(Some(ComponentSfxEvent::Confirm))
            .on_activate(move |_, cx| {
                let target_id = id_settings.clone();
                settings_entity_act.update(cx, |this, cx| {
                    this.update_navigation(cx, |nav| {
                        nav.open_popup(ActivePopup::GameSettings {
                            install_id: target_id,
                            initial_tab: GameSettingTab::Launch,
                        });
                    });
                });
            }),
        );
        let is_local_game = self
            .library
            .read(cx)
            .active_install()
            .is_some_and(|card| card.is_local_game);
        if !is_local_game {
            buttons_row = buttons_row.child(self.check_update_tooltip.clone());
        }

        let id_primary = install_id;
        let job_id_opt = action_state.active_job_id.clone();
        let planned_action = presentation.action;
        let primary_entity = cx.entity();
        let primary_entity_act = cx.entity();
        let primary_node_id = FocusNodeId::from("classic.action.primary");
        let primary_click_id = primary_node_id.clone();
        let primary_sfx = match planned_action {
            Some(GameAction::Launch) => Some(ComponentSfxEvent::Play),
            Some(GameAction::Cancel) => Some(ComponentSfxEvent::Back),
            Some(_) => Some(ComponentSfxEvent::Confirm),
            None => None,
        };
        let id_primary_act = id_primary.clone();
        let job_id_act = job_id_opt.clone();

        let primary_label = localize_primary_label(&presentation.label, cx.locale());
        let primary_btn = render_primary_action_button(
            Some(ElementId::Name("action_bar_primary_btn".into())),
            primary_label,
            presentation.tone,
            Some(presentation.icon_path),
            presentation.disabled,
            PrimaryActionButtonVariant::Classic { full_width: true },
            move |window, cx| {
                if !FocusEngine::activate_from_pointer(primary_click_id.clone(), window, cx) {
                    let Some(action) = planned_action else {
                        return;
                    };
                    let id_primary = id_primary.clone();
                    let job_id_opt = job_id_opt.clone();
                    primary_entity.update(cx, |this, cx| {
                        this.execute_primary_action(&id_primary, action, job_id_opt, true, cx);
                    });
                }
            },
            &t,
        );

        if should_show_hide_to_tray_button(
            action_state.button_type,
            global_running_state,
            after_launch,
        ) {
            let sess_tray = self.session.clone();
            let sess_tray_act = self.session.clone();
            let tray_node_id = FocusNodeId::from("classic.action.hide_tray");
            let tray_click_id = tray_node_id.clone();
            let hide_tray_btn = render_hide_to_tray_button_with_locale(
                "action_bar_hide_tray_btn",
                HideToTrayButtonVariant::Classic,
                move |window, cx| {
                    if !FocusEngine::activate_from_pointer(tray_click_id.clone(), window, cx) {
                        trigger_hide_to_tray(&sess_tray, cx);
                    }
                },
                cx.locale(),
                &t,
            );
            buttons_row = buttons_row.child(
                FocusNode::new(
                    tray_node_id.clone(),
                    FocusRole::Action,
                    self.action_focus_wrap(&tray_node_id, &t, cx, hide_tray_btn),
                )
                .activate_sfx(Some(ComponentSfxEvent::Confirm))
                .on_activate(move |_, cx| {
                    trigger_hide_to_tray(&sess_tray_act, cx);
                }),
            );
        }

        let primary_wrapped = self.action_focus_wrap(
            &primary_node_id,
            &t,
            cx,
            div()
                .min_w(t.scale.hud_action_btn_min_width())
                .child(primary_btn),
        );
        if presentation.disabled {
            buttons_row = buttons_row.child(primary_wrapped);
        } else {
            buttons_row = buttons_row.child(
                FocusNode::new(primary_node_id, FocusRole::Action, primary_wrapped)
                    .activate_sfx(primary_sfx)
                    .on_activate(move |_, cx| {
                        let Some(action) = planned_action else {
                            return;
                        };
                        let id_primary = id_primary_act.clone();
                        let job_id_opt = job_id_act.clone();
                        primary_entity_act.update(cx, |this, cx| {
                            this.execute_primary_action(&id_primary, action, job_id_opt, false, cx);
                        });
                    }),
            );
        }

        let focused_actions = FocusGroup::new("classic.actions", buttons_row)
            .spillover(
                FocusDirection::Left,
                "classic.sidebar",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .spillover(
                FocusDirection::Up,
                "classic.topbar",
                SpilloverPolicy::LastFocusedOrNearest,
            );

        container.child(focused_actions)
    }

    fn start_check_update(
        &mut self,
        target_id: InstallId,
        emit_sfx: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.check_update.is_checking() || self.pending_launches.contains(&target_id) {
            return false;
        }
        if emit_sfx {
            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
        }
        self.check_update.begin(target_id.clone());
        self.check_update_tooltip.update(cx, |_, cx| cx.notify());
        cx.notify();

        let checked_id = target_id.clone();
        spawn_check_update(
            Arc::clone(&self.backend),
            self.session.clone(),
            target_id,
            cx,
            move |this, succeeded, cx| {
                let library = this.library.clone();
                this.check_update
                    .finish(&checked_id, succeeded, &library, cx, |v| &mut v.check_update);
                this.check_update_tooltip.update(cx, |_, cx| cx.notify());
                cx.notify();
            },
        );
        true
    }

    fn execute_primary_action(
        &mut self,
        install_id: &InstallId,
        action: GameAction,
        job_id_opt: Option<String>,
        emit_sfx: bool,
        cx: &mut Context<Self>,
    ) {
        match (action, job_id_opt) {
            (GameAction::Download, _) => {
                if emit_sfx {
                    dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                }
                let lib = self.library.read(cx);
                let game_id = lib
                    .installs
                    .iter()
                    .find(|i| &i.id == install_id)
                    .map(|i| i.game_id.clone())
                    .or_else(|| lib.selected_catalog_game_id.clone())
                    .unwrap_or_else(|| install_id.clone());
                self.update_navigation(cx, |nav| {
                    nav.open_popup(ActivePopup::DownloadGame { game_id });
                });
            }
            (GameAction::Launch, _) => {
                if self.pending_launches.contains(install_id) || self.check_update.is_checking() {
                    return;
                }
                if emit_sfx {
                    dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Play);
                }
                self.pending_launches.insert(install_id.clone());
                self.check_update.clear_up_to_date();
                self.check_update_tooltip.update(cx, |_, cx| cx.notify());
                cx.notify();

                let launched_id = install_id.clone();
                let fut = self.backend.trigger_game_action(install_id, GameAction::Launch);
                let session = self.session.clone();
                let tooltip = self.check_update_tooltip.clone();
                let task = cx.background_executor().spawn(fut);
                cx.spawn(async move |weak_self, cx| {
                    if let Err(err) = task.await {
                        session.update(cx, |sess, cx| {
                            sess.push_toast(err.to_string(), true);
                            cx.notify();
                        });
                    }
                    let _ = weak_self.update(cx, |this, cx| {
                        this.pending_launches.remove(&launched_id);
                        cx.notify();
                    });
                    tooltip.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            (GameAction::Pause, Some(job_id)) => {
                if emit_sfx {
                    dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                }
                let fut = self.backend.queue_command(QueueCommand::Pause(job_id));
                self.dispatch_backend_future(cx, fut);
            }
            (GameAction::Resume, Some(job_id)) => {
                if emit_sfx {
                    dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                }
                let fut = self.backend.queue_command(QueueCommand::Resume(job_id));
                self.dispatch_backend_future(cx, fut);
            }
            _ => {
                if emit_sfx {
                    let sfx = match action {
                        GameAction::Cancel => ComponentSfxEvent::Back,
                        _ => ComponentSfxEvent::Confirm,
                    };
                    dolphin_components::emit_component_sfx(cx, sfx);
                }
                let fut = self.backend.trigger_game_action(install_id, action);
                self.dispatch_backend_future(cx, fut);
            }
        }
    }

    /// Triggers the primary CTA action for the active installed or catalog game.
    pub fn trigger_primary_action(&mut self, cx: &mut Context<Self>) -> bool {
        let active_install = self.library.read(cx).active_install().cloned();
        if let Some(card) = active_install {
            let action_state = resolve_active_action_state(&card, None, None, self.queue.read(cx));
            let running_state = self.session.read(cx).running_state_for(&card.id);
            let presentation =
                self.resolve_primary_presentation(&card, &action_state, running_state);
            if presentation.disabled {
                return false;
            }
            let Some(action) = presentation.action else {
                return false;
            };
            self.execute_primary_action(&card.id, action, action_state.active_job_id, true, cx);
            return true;
        }

        let cat_entry_opt = self.library.read(cx).active_catalog_entry().cloned();
        if let Some(cat_entry) = cat_entry_opt {
            let synthetic_card = InstallCard {
                id: cat_entry.id.clone(),
                game_id: cat_entry.id.clone(),
                display_name: cat_entry.title.clone(),
                installed_version: "0.0.0".to_string(),
                latest_version: cat_entry.latest_version.clone(),
                icon_path: cat_entry.icon_url.clone(),
                background_image_path: cat_entry.background_image_path.clone(),
                sort_order: 0,
                is_local_game: false,
                has_custom_background: false,
                last_played_at: None,
            };
            let action_state =
                resolve_active_action_state(&synthetic_card, None, None, self.queue.read(cx));
            if action_state.active_job_id.is_some() {
                let running_state = self.session.read(cx).running_state_for(&synthetic_card.id);
                let presentation = self.resolve_primary_presentation(
                    &synthetic_card,
                    &action_state,
                    running_state,
                );
                if presentation.disabled {
                    return false;
                }
                let Some(action) = presentation.action else {
                    return false;
                };
                self.execute_primary_action(
                    &synthetic_card.id,
                    action,
                    action_state.active_job_id,
                    true,
                    cx,
                );
                return true;
            }
            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
            self.update_navigation(cx, |nav| {
                nav.open_popup(ActivePopup::DownloadGame {
                    game_id: cat_entry.id,
                });
            });
            return true;
        }

        false
    }

    /// Triggers a check-for-update action on the active installed game.
    /// Returns `false` safely without panicking when no installed game is active
    /// or when update checking is disabled by active download/queue/running state.
    pub fn trigger_check_update(&mut self, cx: &mut Context<Self>) -> bool {
        if self.check_update.is_checking() {
            return false;
        }
        let Some(card) = self.library.read(cx).active_install().cloned() else {
            return false;
        };
        let is_launch_pending = self.pending_launches.contains(&card.id);
        if is_launch_pending {
            return false;
        }
        let action_state = resolve_active_action_state(&card, None, None, self.queue.read(cx));
        let is_queued = self
            .queue
            .read(cx)
            .snapshot
            .queued
            .iter()
            .any(|j| j.install_id == card.id);
        let running = self.session.read(cx).running_state_for(&card.id);
        if is_queued
            || is_check_update_disabled(
                self.check_update.is_checking(),
                is_launch_pending,
                action_state.button_type,
                running,
            )
        {
            return false;
        }
        self.start_check_update(card.id, true, cx)
    }

    /// Opens Game Settings for the active installed game.
    /// Returns `false` safely without panicking when no installed game is active.
    pub fn open_active_game_settings(&self, cx: &mut Context<Self>) -> bool {
        let Some(install_id) = self.library.read(cx).active_install_id.clone() else {
            return false;
        };
        dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
        self.update_navigation(cx, |nav| {
            nav.open_popup(ActivePopup::GameSettings {
                install_id,
                initial_tab: GameSettingTab::Launch,
            });
        });
        true
    }

    /// Returns the label of the current primary CTA button for `GamepadHintBar`.
    pub fn primary_cta_label(&self, cx: &App) -> SharedString {
        let lib_read = self.library.read(cx);
        if let Some(card) = lib_read.active_install() {
            let action_state = resolve_active_action_state(card, None, None, self.queue.read(cx));
            let running_state = self.session.read(cx).running_state_for(&card.id);
            let raw = self
                .resolve_primary_presentation(card, &action_state, running_state)
                .label;
            return localize_primary_label(&raw, cx.locale()).into();
        }
        if let Some(cat_entry) = lib_read.active_catalog_entry() {
            let synthetic_card = InstallCard {
                id: cat_entry.id.clone(),
                game_id: cat_entry.id.clone(),
                display_name: cat_entry.title.clone(),
                installed_version: "0.0.0".to_string(),
                latest_version: cat_entry.latest_version.clone(),
                icon_path: cat_entry.icon_url.clone(),
                background_image_path: cat_entry.background_image_path.clone(),
                sort_order: 0,
                is_local_game: false,
                has_custom_background: false,
                last_played_at: None,
            };
            let action_state =
                resolve_active_action_state(&synthetic_card, None, None, self.queue.read(cx));
            if action_state.active_job_id.is_some() {
                let running_state = self.session.read(cx).running_state_for(&synthetic_card.id);
                let raw = self
                    .resolve_primary_presentation(&synthetic_card, &action_state, running_state)
                    .label;
                return localize_primary_label(&raw, cx.locale()).into();
            }
            return cx.tr("common.download").into();
        }
        "".into()
    }
}

impl Render for HomeOverlaysView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let session_read = self.session.read(cx);
        let connectivity = session_read.connectivity;
        let global_running_state = session_read.running_state;
        let after_launch = session_read.global_settings.after_launch;
        let banner_opt = connectivity_banner_info(connectivity);

        let library_read = self.library.read(cx);
        let active_card_opt = library_read.active_install().cloned();

        if active_card_opt.is_none()
            && let Some(cat_entry) = library_read.active_catalog_entry().cloned()
        {
            if cat_entry.download_size_bytes == 0 {
                self.ensure_catalog_preflight(&cat_entry.id, cx);
            }
            let synthetic_card = InstallCard {
                id: cat_entry.id.clone(),
                game_id: cat_entry.id.clone(),
                display_name: cat_entry.title.clone(),
                installed_version: "0.0.0".to_string(),
                latest_version: cat_entry.latest_version.clone(),
                icon_path: cat_entry.icon_url.clone(),
                background_image_path: cat_entry.background_image_path.clone(),
                sort_order: 0,
                is_local_game: false,
                has_custom_background: false,
                last_played_at: None,
            };
            let queue_read = self.queue.read(cx);
            let mut action_state =
                resolve_active_action_state(&synthetic_card, None, None, queue_read);
            if action_state.active_job_id.is_none() {
                action_state.button_type = ButtonType::Download;
            }

            let top_row = div()
                .id("home_overlays_top_row")
                .w_full()
                .flex()
                .items_start()
                .justify_between()
                .gap(t.scale.space_lg())
                .child(self.render_top_left_brand_and_banner(banner_opt, connectivity, cx));

            let game_info = self.render_game_info_overlay(
                &synthetic_card,
                None,
                None,
                Some(&cat_entry),
                &action_state,
                cx,
            );

            let action_el = if action_state.active_job_id.is_some() {
                let game_running_state =
                    self.session.read(cx).running_state_for(&synthetic_card.id);
                self.render_action_bar(
                    &synthetic_card,
                    &action_state,
                    game_running_state,
                    global_running_state,
                    after_launch,
                    cx,
                )
                .into_any_element()
            } else {
                let nav_import = self.navigation.clone();
                let gid_import = cat_entry.id.clone();
                let import_node_id = FocusNodeId::from("classic.action.import");
                let import_click_id = import_node_id.clone();
                let import_btn = div()
                    .id("classic_catalog_import_btn")
                    .h(t.scale.control_height_lg())
                    .px(t.scale.space_lg())
                    .bg(t.colors.bg_hud_pill)
                    .border_1()
                    .border_color(t.colors.border_strong)
                    .rounded(t.radius.md)
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(t.colors.bg_surface_hover)
                            .border_color(t.colors.accent_primary)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(t.scale.space_xs())
                    .on_click(move |_, window, cx| {
                        let _ = FocusEngine::activate_from_pointer(
                            import_click_id.clone(),
                            window,
                            cx,
                        );
                    })
                    .child(
                        svg()
                            .path("icons/folder.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_primary),
                    )
                    .child(
                        div()
                            .text_size(t.typography.body())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(cx.tr("common.import")),
                    );

                let nav_dl = self.navigation.clone();
                let gid_dl = cat_entry.id.clone();
                let dl_node_id = FocusNodeId::from("classic.action.primary");
                let dl_click_id = dl_node_id.clone();
                let catalog_actions = div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .child(
                        FocusNode::new(
                            import_node_id.clone(),
                            FocusRole::Action,
                            self.action_focus_wrap(&import_node_id, &t, cx, import_btn),
                        )
                        .activate_sfx(Some(ComponentSfxEvent::Confirm))
                        .on_activate(move |_, cx| {
                            let gid = gid_import.clone();
                            NavigationEntity::update_and_notify(&nav_import, cx, |nav| {
                                nav.request_download_import_mode();
                                nav.open_popup(ActivePopup::DownloadGame { game_id: gid });
                            });
                        }),
                    )
                    .child(
                        FocusNode::new(
                            dl_node_id.clone(),
                            FocusRole::Action,
                            self.action_focus_wrap(
                                &dl_node_id,
                                &t,
                                cx,
                                render_primary_action_button(
                                    None,
                                    cx.tr("common.download"),
                                    ButtonTone::Blue,
                                    None,
                                    false,
                                    PrimaryActionButtonVariant::Classic { full_width: false },
                                    move |window, cx| {
                                        let _ = FocusEngine::activate_from_pointer(
                                            dl_click_id.clone(),
                                            window,
                                            cx,
                                        );
                                    },
                                    &t,
                                ),
                            ),
                        )
                        .activate_sfx(Some(ComponentSfxEvent::Confirm))
                        .on_activate(move |_, cx| {
                            let gid = gid_dl.clone();
                            NavigationEntity::update_and_notify(&nav_dl, cx, |nav| {
                                nav.open_popup(ActivePopup::DownloadGame { game_id: gid });
                            });
                        }),
                    );
                FocusGroup::new("classic.actions", catalog_actions)
                    .spillover(
                        FocusDirection::Left,
                        "classic.sidebar",
                        SpilloverPolicy::LastFocusedOrNearest,
                    )
                    .spillover(
                        FocusDirection::Up,
                        "classic.topbar",
                        SpilloverPolicy::LastFocusedOrNearest,
                    )
                    .into_any_element()
            };

            let bottom_row = div()
                .id("home_overlays_bottom_row")
                .w_full()
                .flex()
                .items_end()
                .justify_between()
                .gap(t.scale.space_xl())
                .child(game_info)
                .child(action_el);

            return div()
                .id("home_overlays_root")
                .size_full()
                .relative()
                .p(t.scale.space_xl())
                .flex()
                .flex_col()
                .justify_between()
                .child(top_row)
                .child(bottom_row);
        }

        let card_opt = active_card_opt
            .or_else(|| library_read.installs.first().cloned());

        let Some(card) = card_opt else {
            return div()
                .id("home_overlays_root")
                .size_full()
                .relative()
                .p(t.scale.space_xl())
                .child(self.render_top_left_brand_and_banner(banner_opt, connectivity, cx));
        };

        let details_opt = library_read.details.get(&card.id).cloned();
        let settings_opt = library_read.settings.get(&card.id).cloned();
        let catalog_entry_opt = library_read
            .catalog
            .iter()
            .find(|g| g.id == card.game_id)
            .cloned();

        let action_state = {
            let queue_read = self.queue.read(cx);
            resolve_active_action_state(
                &card,
                details_opt.as_ref(),
                settings_opt.as_ref(),
                queue_read,
            )
        };

        let mut root = div()
            .id("home_overlays_root")
            .size_full()
            .relative()
            .p(t.scale.space_xl())
            .flex()
            .flex_col()
            .justify_between();

        // Top HUD row: Horizontal Brand Logo + optional LimitedBanner (left)
        let top_row = div()
            .id("home_overlays_top_row")
            .w_full()
            .flex()
            .items_start()
            .justify_between()
            .gap(t.scale.space_lg())
            .child(self.render_top_left_brand_and_banner(banner_opt, connectivity, cx));

        // Bottom HUD row: GameInfoOverlay (left) & ActionBar (right)
        let game_info = self.render_game_info_overlay(
            &card,
            details_opt.as_ref(),
            settings_opt.as_ref(),
            catalog_entry_opt.as_ref(),
            &action_state,
            cx,
        );
        let game_running_state = self.session.read(cx).running_state_for(&card.id);
        let action_bar = self.render_action_bar(
            &card,
            &action_state,
            game_running_state,
            global_running_state,
            after_launch,
            cx,
        );

        let bottom_row = div()
            .id("home_overlays_bottom_row")
            .w_full()
            .flex()
            .items_end()
            .justify_between()
            .gap(t.scale.space_xl())
            .child(game_info)
            .child(action_bar);

        root = root.child(top_row).child(bottom_row);
        root
    }
}
