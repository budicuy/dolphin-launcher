//! HomeStage HUD overlays: LimitedBanner, GameInfoOverlay, SessionStatusOverlay, and ActionBar.

pub mod presentation;

use std::future::Future;
use std::sync::Arc;

use gpui::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, relative, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{
    ActivePopup, AfterLaunchAction, BackendError, ButtonType, GameAction, GameEntry,
    GameSettingTab, InstallCard, InstallDetails, InstallSettings, QueueCommand, RunningState,
};
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_kit::ThemeExt;

pub use crate::formatting::{
    format_bytes, format_bytes_compact, format_gb, format_speed, format_speed_bps,
};
pub use presentation::{
    ActiveActionState, ConnectivityBannerInfo, PrimaryButtonPresentation,
    connectivity_banner_info, format_install_version_badge, map_button_tone,
    primary_button_presentation, resolve_active_action_state, should_show_hide_to_tray_button,
};
use presentation::clamped_percent;

use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::queue::QueueUiEntity;
use crate::state::session::SessionEntity;
use crate::views::{pick_game_icon_path, render_game_icon_badge};

pub struct HomeOverlaysView {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    session: Entity<SessionEntity>,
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
        cx.observe(&library, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe(&queue, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe(&session, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            navigation,
            library,
            queue,
            session,
        }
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
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = *cx.tokens();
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
                            .child(banner.title),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child(banner.message),
                    ),
            )
    }

    fn render_empty_library(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *cx.tokens();

        div()
            .id("home_empty_library_prompt")
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(t.scale.space_md())
            .p(t.scale.space_xxl())
            .child(
                div()
                    .px(t.scale.space_xl())
                    .py(t.scale.space_xl())
                    .bg(t.colors.bg_hud_pill)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.xl)
                    .max_w(t.scale.modal_max_width())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(t.scale.space_md())
                    .child(
                        svg()
                            .path("icons/hyperx-logo.svg")
                            .size(t.scale.hud_game_icon_size())
                            .text_color(t.colors.accent_primary),
                    )
                    .child(
                        div()
                            .text_size(t.typography.hero())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child("Welcome to HyperX"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.body())
                            .text_color(t.colors.text_secondary)
                            .child(
                                "No game installations configured yet. Open the catalog to download or import an existing Linux installation.",
                            ),
                    )
                    .child(
                        div().pt(t.scale.space_xs()).child(
                            Button::primary("Open Catalog")
                                .id("empty_library_open_catalog_btn")
                                .size(ButtonSize::Lg)
                                .icon(
                                    svg()
                                        .path("icons/plus.svg")
                                        .size(t.scale.icon_sm())
                                        .text_color(t.colors.text_on_accent),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let first_game_id = this
                                        .library
                                        .read(cx)
                                        .catalog
                                        .first()
                                        .map(|e| e.id.clone())
                                        .unwrap_or_else(|| "genshin".to_string());
                                    this.update_navigation(cx, |nav| {
                                        nav.open_popup(hyperx_domain::ActivePopup::DownloadGame {
                                            game_id: first_game_id,
                                        });
                                    });
                                })),
                        ),
                    ),
            )
    }

    fn render_game_info_overlay(
        &self,
        card: &InstallCard,
        details: Option<&InstallDetails>,
        settings: Option<&InstallSettings>,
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
        let has_update = installed_ver != latest_ver && installed_ver != "0.0.0";

        let description = catalog_entry
            .map(|g| g.description.clone())
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| {
                "Linux compatibility installation managed by HyperX Gaming Launcher.".to_string()
            });

        let icon_path = pick_game_icon_path([
            card.icon_path.as_deref(),
            details.and_then(|d| d.icon_url.as_deref()),
            catalog_entry.and_then(|g| g.icon_url.as_deref()),
        ]);

        let is_installed = installed_ver != "0.0.0";
        let version_label = if is_installed {
            format_install_version_badge(&installed_ver)
        } else {
            "Not Installed".to_string()
        };

        let version_pill = div()
            .px(t.scale.space_sm())
            .py(t.scale.space_xxs())
            .bg(t.colors.bg_hud_pill)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.full)
            .text_size(t.typography.xs())
            .font_family(t.typography.font_mono)
            .text_color(t.colors.text_primary)
            .child(version_label);

        let mut header_meta = div()
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .child(version_pill);

        if has_update {
            header_meta = header_meta.child(
                div()
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xxs())
                    .bg(t.colors.bg_hud_pill)
                    .border_1()
                    .border_color(t.colors.action_update)
                    .rounded(t.radius.full)
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.action_update)
                    .child(format!("Update v{latest_ver} ready")),
            );
        }

        if is_installed
            && let Some(runner) = settings
                .map(|s| s.runner_version.trim())
                .filter(|r| !r.is_empty())
        {
            header_meta = header_meta.child(
                div()
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xxs())
                    .bg(t.colors.bg_hud_pill)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.full)
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xxs())
                    .child(
                        svg()
                            .path("icons/cpu.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.accent_primary),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_secondary)
                            .child(runner.to_string()),
                    ),
            );
        }

        if action_state.total_bytes > 0 || is_installed {
            let (size_bytes, size_icon) = if action_state.total_bytes > 0 {
                (action_state.total_bytes, "icons/download.svg")
            } else {
                let installed_bytes = details
                    .map(|d| d.installed_size_bytes)
                    .filter(|&b| b > 0)
                    .unwrap_or(0);
                (installed_bytes, "icons/folder.svg")
            };
            if size_bytes > 0 {
                header_meta = header_meta.child(
                    div()
                        .id("game_info_download_size_pill")
                        .px(t.scale.space_sm())
                        .py(t.scale.space_xxs())
                        .bg(t.colors.bg_hud_pill)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .rounded(t.radius.full)
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xxs())
                        .child(
                            svg()
                                .path(size_icon)
                                .size(t.scale.icon_sm())
                                .text_color(t.colors.accent_primary),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .font_family(t.typography.font_mono)
                                .text_color(t.colors.text_secondary)
                                .child(format_gb(size_bytes)),
                        ),
                );
            }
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
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .text_size(t.typography.hero())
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

    fn render_action_bar(
        &self,
        card: &InstallCard,
        action_state: &ActiveActionState,
        running_state: RunningState,
        after_launch: AfterLaunchAction,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = *cx.tokens();
        let install_id = card.id.clone();

        let presentation = primary_button_presentation(
            action_state.button_type,
            running_state,
            action_state.is_pausing,
            action_state.progress,
        );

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
                format!("{pct}% · {}", format_speed_bps(speed))
            } else if action_state.button_type == ButtonType::Queued {
                "Queued".to_string()
            } else {
                format!("{pct}% · Paused")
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
                                .child(job_title.clone()),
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
            .on_click(cx.listener(move |this, _, _, cx| {
                let target_id = id_settings.clone();
                this.update_navigation(cx, |nav| {
                    nav.open_popup(ActivePopup::GameSettings {
                        install_id: target_id,
                        initial_tab: GameSettingTab::General,
                    });
                });
            }));
        buttons_row = buttons_row.child(settings_gear_btn);

        let icon_color = if presentation.disabled {
            t.colors.text_muted
        } else {
            match presentation.tone {
                ButtonTone::Yellow => t.colors.text_on_bright,
                ButtonTone::Muted => t.colors.text_secondary,
                _ => t.colors.text_on_accent,
            }
        };

        let id_primary = install_id;
        let job_id_opt = action_state.active_job_id.clone();
        let planned_action = presentation.action;

        let primary_btn = Button::new(presentation.label)
            .id("action_bar_primary_btn")
            .tone(presentation.tone)
            .size(ButtonSize::Lg)
            .full_width(true)
            .disabled(presentation.disabled)
            .icon(
                svg()
                    .path(presentation.icon_path)
                    .size(t.scale.icon_sm())
                    .text_color(icon_color),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let Some(action) = planned_action else {
                    return;
                };
                match (action, job_id_opt.clone()) {
                    (GameAction::Pause, Some(job_id)) => {
                        let fut = this.backend.queue_command(QueueCommand::Pause(job_id));
                        this.dispatch_backend_future(cx, fut);
                    }
                    (GameAction::Resume, Some(job_id)) => {
                        let fut = this.backend.queue_command(QueueCommand::Resume(job_id));
                        this.dispatch_backend_future(cx, fut);
                    }
                    _ => {
                        let fut = this.backend.trigger_game_action(&id_primary, action);
                        this.dispatch_backend_future(cx, fut);
                    }
                }
            }));

        if should_show_hide_to_tray_button(action_state.button_type, running_state, after_launch) {
            let hide_tray_btn = Button::secondary("Hide to Tray")
                .id("action_bar_hide_tray_btn")
                .size(ButtonSize::Lg)
                .icon(
                    svg()
                        .path("icons/tray.svg")
                        .size(t.scale.icon_sm())
                        .text_color(t.colors.text_primary),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session.update(cx, |sess, cx| {
                        sess.request_hide_to_tray();
                        cx.notify();
                    });
                }));
            buttons_row = buttons_row.child(hide_tray_btn);
        }

        buttons_row = buttons_row.child(
            div()
                .min_w(t.scale.hud_action_btn_min_width())
                .child(primary_btn),
        );

        container.child(buttons_row)
    }
}

impl Render for HomeOverlaysView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let session_read = self.session.read(cx);
        let connectivity = session_read.connectivity;
        let running_state = session_read.running_state;
        let after_launch = session_read.global_settings.after_launch;
        let banner_opt = connectivity_banner_info(connectivity);

        let library_read = self.library.read(cx);
        let active_card_opt = library_read.active_install().cloned();

        if active_card_opt.is_none()
            && let Some(cat_entry) = library_read.active_catalog_entry().cloned()
        {
            let synthetic_card = InstallCard {
                id: cat_entry.id.clone(),
                game_id: cat_entry.id.clone(),
                display_name: cat_entry.title.clone(),
                installed_version: "0.0.0".to_string(),
                latest_version: cat_entry.latest_version.clone(),
                icon_path: cat_entry.icon_url.clone(),
                background_video_path: cat_entry.background_video_path.clone(),
                sort_order: 0,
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
                .child(if let Some(banner) = banner_opt {
                    self.render_limited_banner(banner, cx).into_any_element()
                } else {
                    div().id("home_overlays_top_spacer").into_any_element()
                });

            let game_info = self.render_game_info_overlay(
                &synthetic_card,
                None,
                None,
                Some(&cat_entry),
                &action_state,
                cx,
            );

            let action_el = if action_state.active_job_id.is_some() {
                self.render_action_bar(
                    &synthetic_card,
                    &action_state,
                    running_state,
                    after_launch,
                    cx,
                )
                .into_any_element()
            } else {
                let nav_dl = self.navigation.clone();
                let gid_dl = cat_entry.id.clone();
                Button::primary("Download")
                    .size(ButtonSize::Lg)
                    .tone(ButtonTone::Blue)
                    .on_click(move |_, _, cx| {
                        let gid = gid_dl.clone();
                        NavigationEntity::update_and_notify(&nav_dl, cx, |nav| {
                            nav.open_popup(ActivePopup::DownloadGame { game_id: gid });
                        });
                    })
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

        let installs_empty = library_read.installs.is_empty();

        if installs_empty {
            let mut empty_stage = div()
                .id("home_overlays_root")
                .size_full()
                .relative()
                .child(self.render_empty_library(cx));

            if let Some(banner) = banner_opt {
                empty_stage = empty_stage.child(
                    div()
                        .id("limited_banner_anchor")
                        .absolute()
                        .top(t.scale.space_md())
                        .left(t.scale.space_xl())
                        .child(self.render_limited_banner(banner, cx)),
                );
            }
            return empty_stage;
        }

        let card_opt = active_card_opt
            .or_else(|| library_read.installs.first().cloned());

        let Some(card) = card_opt else {
            return div().id("home_overlays_root").size_full();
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

        // Top HUD row: LimitedBanner (left) & active SessionStatusOverlay (right)
        let mut top_row = div()
            .id("home_overlays_top_row")
            .w_full()
            .flex()
            .items_start()
            .justify_between()
            .gap(t.scale.space_lg());

        if let Some(banner) = banner_opt {
            top_row = top_row.child(self.render_limited_banner(banner, cx));
        } else {
            top_row = top_row.child(div().id("home_overlays_top_spacer"));
        }

        // Bottom HUD row: GameInfoOverlay (left) & ActionBar (right)
        let game_info = self.render_game_info_overlay(
            &card,
            details_opt.as_ref(),
            settings_opt.as_ref(),
            catalog_entry_opt.as_ref(),
            &action_state,
            cx,
        );
        let action_bar = self.render_action_bar(
            &card,
            &action_state,
            running_state,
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
