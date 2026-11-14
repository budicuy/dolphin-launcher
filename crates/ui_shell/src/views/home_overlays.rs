//! HomeStage HUD overlays: LimitedBanner, GameInfoOverlay, PlayStatsOverlay, and ActionBar.

use std::future::Future;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, relative, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{
    ActivePopup, BackendError, ButtonDetermineInput, ButtonType, ConnectivityStatus, GameAction,
    GameEntry, GameSettingTab, InstallCard, InstallDetails, InstallSettings, JobId, QueueCommand,
    RunningState, determine_button_type,
};
use hyperx_ui_kit::ThemeExt;
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};

use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::queue::{QueueState, QueueUiEntity};
use crate::state::session::SessionEntity;

const SECS_PER_DAY: i64 = 86_400;
const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Formats a total playtime duration in seconds into concise English copy.
pub fn format_playtime(total_seconds: u64) -> String {
    let total_minutes = total_seconds / 60;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;

    let minute_label = if minutes == 1 { "minute" } else { "minutes" };
    let hour_label = if hours == 1 { "hour" } else { "hours" };

    if hours == 0 {
        format!("{minutes} {minute_label}")
    } else if minutes == 0 {
        format!("{hours} {hour_label}")
    } else {
        format!("{hours} {hour_label} {minutes} {minute_label}")
    }
}

/// Formats an optional Unix timestamp in seconds relative to `now_unix_ts` in pure `std`.
///
/// Produces `"Never"`, `"Today"`, `"Yesterday"`, or `"Mon DD, YYYY"` in UTC.
pub fn format_last_played(unix_ts: Option<i64>, now_unix_ts: i64) -> String {
    let Some(ts) = unix_ts else {
        return "Never".to_string();
    };

    let ts_day = ts.div_euclid(SECS_PER_DAY);
    let now_day = now_unix_ts.div_euclid(SECS_PER_DAY);

    match now_day.saturating_sub(ts_day) {
        0 => "Today".to_string(),
        1 => "Yesterday".to_string(),
        _ => format_utc_civil_date(ts_day),
    }
}

/// Converts days since the Unix epoch into `"Mon DD, YYYY"` using proleptic Gregorian arithmetic.
fn format_utc_civil_date(days_since_epoch: i64) -> String {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };

    let month_idx = (month - 1).clamp(0, 11) as usize;
    let month_name = MONTH_NAMES[month_idx];
    format!("{month_name} {day:02}, {year}")
}

/// Formats throughput in bytes per second into human-readable decimal units.
pub fn format_speed_bps(bytes_per_sec: u64) -> String {
    if bytes_per_sec == 0 {
        return "0 B/s".to_string();
    }
    if bytes_per_sec < 1_000 {
        return format!("{bytes_per_sec} B/s");
    }
    if bytes_per_sec < 1_000_000 {
        return format!("{:.1} KB/s", bytes_per_sec as f64 / 1_000.0);
    }
    if bytes_per_sec < 1_000_000_000 {
        return format!("{:.1} MB/s", bytes_per_sec as f64 / 1_000_000.0);
    }
    format!("{:.2} GB/s", bytes_per_sec as f64 / 1_000_000_000.0)
}

fn format_bytes_compact(bytes: u64) -> String {
    if bytes < 1_000 {
        return format!("{bytes} B");
    }
    if bytes < 1_000_000 {
        return format!("{:.1} KB", bytes as f64 / 1_000.0);
    }
    if bytes < 1_000_000_000 {
        return format!("{:.1} MB", bytes as f64 / 1_000_000.0);
    }
    format!("{:.1} GB", bytes as f64 / 1_000_000_000.0)
}

fn clamped_percent(fraction: f32) -> u32 {
    if fraction.is_nan() {
        return 0;
    }
    (fraction.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// Maps domain [`ButtonType`] to its semantic [`ButtonTone`] from `DesignTokens`.
pub fn map_button_tone(button_type: ButtonType) -> ButtonTone {
    match button_type {
        ButtonType::Launch => ButtonTone::Primary,
        ButtonType::Download => ButtonTone::Blue,
        ButtonType::Update => ButtonTone::Green,
        ButtonType::Resume => ButtonTone::Amber,
        ButtonType::Pause => ButtonTone::Yellow,
        ButtonType::Queued => ButtonTone::Muted,
    }
}

/// Resolved visual state and click action for the primary HUD action button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimaryButtonPresentation {
    pub label: String,
    pub tone: ButtonTone,
    pub icon_path: &'static str,
    pub disabled: bool,
    pub action: Option<GameAction>,
}

/// Computes label, tone, icon, disabled state, and backend action for the primary button.
pub fn primary_button_presentation(
    button_type: ButtonType,
    running_state: RunningState,
    is_pausing: bool,
    progress: Option<f32>,
) -> PrimaryButtonPresentation {
    let tone = map_button_tone(button_type);
    match button_type {
        ButtonType::Launch => match running_state {
            RunningState::Idle => PrimaryButtonPresentation {
                label: "Play".to_string(),
                tone,
                icon_path: "icons/play.svg",
                disabled: false,
                action: Some(GameAction::Launch),
            },
            RunningState::Preparing => PrimaryButtonPresentation {
                label: "Preparing...".to_string(),
                tone,
                icon_path: "icons/play.svg",
                disabled: true,
                action: None,
            },
            RunningState::Launching => PrimaryButtonPresentation {
                label: "Launching...".to_string(),
                tone,
                icon_path: "icons/play.svg",
                disabled: true,
                action: None,
            },
            RunningState::Running => PrimaryButtonPresentation {
                label: "Running".to_string(),
                tone,
                icon_path: "icons/play.svg",
                disabled: true,
                action: None,
            },
        },
        ButtonType::Download => PrimaryButtonPresentation {
            label: "Download".to_string(),
            tone,
            icon_path: "icons/download.svg",
            disabled: false,
            action: Some(GameAction::Download),
        },
        ButtonType::Update => PrimaryButtonPresentation {
            label: "Update".to_string(),
            tone,
            icon_path: "icons/refresh.svg",
            disabled: false,
            action: Some(GameAction::Update),
        },
        ButtonType::Resume => {
            let label = match progress {
                Some(p) => format!("Resume ({}%)", clamped_percent(p)),
                None => "Resume".to_string(),
            };
            PrimaryButtonPresentation {
                label,
                tone,
                icon_path: "icons/play.svg",
                disabled: false,
                action: Some(GameAction::Resume),
            }
        }
        ButtonType::Pause => {
            if is_pausing {
                PrimaryButtonPresentation {
                    label: "Pausing...".to_string(),
                    tone,
                    icon_path: "icons/pause.svg",
                    disabled: true,
                    action: None,
                }
            } else {
                let label = match progress {
                    Some(p) => format!("Pause ({}%)", clamped_percent(p)),
                    None => "Pause".to_string(),
                };
                PrimaryButtonPresentation {
                    label,
                    tone,
                    icon_path: "icons/pause.svg",
                    disabled: false,
                    action: Some(GameAction::Pause),
                }
            }
        }
        ButtonType::Queued => PrimaryButtonPresentation {
            label: "Queued".to_string(),
            tone,
            icon_path: "icons/download.svg",
            disabled: true,
            action: None,
        },
    }
}

/// Banner metadata displayed for non-online connectivity conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectivityBannerInfo {
    pub title: &'static str,
    pub message: &'static str,
    pub is_critical: bool,
}

/// Returns tailored banner metadata when connectivity is degraded or offline.
pub fn connectivity_banner_info(status: ConnectivityStatus) -> Option<ConnectivityBannerInfo> {
    match status {
        ConnectivityStatus::Online => None,
        ConnectivityStatus::Slow => Some(ConnectivityBannerInfo {
            title: "Slow Connection",
            message: "Network throughput is degraded. Downloads and updates may take longer than usual.",
            is_critical: false,
        }),
        ConnectivityStatus::Limited => Some(ConnectivityBannerInfo {
            title: "Limited Connectivity",
            message: "Connection is restricted. Background downloads are throttled until full access returns.",
            is_critical: false,
        }),
        ConnectivityStatus::Offline => Some(ConnectivityBannerInfo {
            title: "Offline Mode",
            message: "No network connection detected. Active downloads are paused; installed games can still be launched.",
            is_critical: true,
        }),
    }
}

/// Resolved live queue and button state for the active installation on HomeStage.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveActionState {
    pub button_type: ButtonType,
    pub active_job_id: Option<JobId>,
    pub active_job_title: Option<String>,
    pub progress: Option<f32>,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub speed_bps: Option<u64>,
    pub is_pausing: bool,
}

/// Combines install metadata, user settings, and live queue telemetry into button and progress state.
pub fn resolve_active_action_state(
    card: &InstallCard,
    details: Option<&InstallDetails>,
    settings: Option<&InstallSettings>,
    queue: &QueueState,
) -> ActiveActionState {
    let install_id = &card.id;
    let running_job = queue
        .snapshot
        .running
        .as_ref()
        .filter(|job| &job.install_id == install_id);
    let queued_job = queue
        .snapshot
        .queued
        .iter()
        .find(|job| &job.install_id == install_id);
    let paused_job = queue
        .snapshot
        .paused_jobs
        .iter()
        .find(|job| &job.install_id == install_id);

    let is_downloading = running_job.is_some();
    let is_queued = queued_job.is_some();
    let has_paused = paused_job.is_some();
    let is_pausing = queue
        .snapshot
        .pausing_installs
        .iter()
        .any(|id| id == install_id);

    let (active_job_id, active_job_title, progress, bytes_downloaded, total_bytes, speed_bps) =
        if let Some(job) = running_job {
            let live = queue.progress_by_job_id.get(&job.id);
            let prog = live.map(|s| s.progress).unwrap_or(job.progress);
            let dl = live
                .map(|s| s.bytes_downloaded)
                .unwrap_or(job.bytes_downloaded);
            let total = live.map(|s| s.total_bytes).unwrap_or(job.total_bytes);
            let speed = live.map(|s| s.speed_bps).unwrap_or(job.speed_bps);
            (
                Some(job.id.clone()),
                Some(job.title.clone()),
                Some(prog),
                dl,
                total,
                Some(speed),
            )
        } else if let Some(job) = queued_job {
            (
                Some(job.id.clone()),
                Some(job.title.clone()),
                Some(job.progress),
                job.bytes_downloaded,
                job.total_bytes,
                None,
            )
        } else if let Some(job) = paused_job {
            (
                Some(job.id.clone()),
                Some(job.title.clone()),
                Some(job.progress),
                job.bytes_downloaded,
                job.total_bytes,
                None,
            )
        } else {
            (None, None, None, 0, 0, None)
        };

    let installed_ver = details
        .map(|d| d.version.as_str())
        .unwrap_or(card.installed_version.as_str());
    let latest_ver = details
        .and_then(|d| d.latest_version.as_deref())
        .unwrap_or(card.latest_version.as_str());
    let ignore_updates = details
        .map(|d| d.ignore_updates)
        .or_else(|| settings.map(|s| s.ignore_updates))
        .unwrap_or(false);

    let has_install = installed_ver != "0.0.0" || has_paused;

    let button_type = determine_button_type(ButtonDetermineInput {
        has_install,
        installed_version: Some(installed_ver),
        latest_version: Some(latest_ver),
        ignore_updates,
        has_resume_state: has_paused,
        is_updating_resume: has_paused,
        is_downloading,
        is_queued,
    });

    ActiveActionState {
        button_type,
        active_job_id,
        active_job_title,
        progress,
        bytes_downloaded,
        total_bytes,
        speed_bps,
        is_pausing,
    }
}

/// HomeStage HUD overlay view displaying connectivity banner, game details, play stats, and action bar.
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
                                    this.update_navigation(cx, |nav| {
                                        nav.set_manifests_drawer(true);
                                    });
                                })),
                        ),
                    ),
            )
    }

    fn render_play_stats_overlay(
        &self,
        details: Option<&InstallDetails>,
        running_state: RunningState,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = *cx.tokens();
        let playtime_seconds = details.map(|d| d.playtime_seconds).unwrap_or(0);
        let last_played_ts = details.and_then(|d| d.last_played_timestamp);
        let now_unix_ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let playtime_text = format_playtime(playtime_seconds);
        let last_played_text = format_last_played(last_played_ts, now_unix_ts);

        let mut card = div()
            .id("play_stats_overlay")
            .min_w(t.scale.hud_stats_min_width())
            .px(t.scale.space_lg())
            .py(t.scale.space_md())
            .bg(t.colors.bg_hud_pill)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.lg)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_lg())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Playtime"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child(playtime_text),
                    ),
            )
            .child(
                div()
                    .h(t.scale.border_thin())
                    .w_full()
                    .bg(t.colors.border_divider),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_lg())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child("Last Played"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_secondary)
                            .child(last_played_text),
                    ),
            );

        if running_state != RunningState::Idle {
            let status_label = match running_state {
                RunningState::Idle => "",
                RunningState::Preparing => "Preparing session",
                RunningState::Launching => "Launching game",
                RunningState::Running => "Session running",
            };
            card = card
                .child(
                    div()
                        .h(t.scale.border_thin())
                        .w_full()
                        .bg(t.colors.border_divider),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child("Status"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(
                                    div()
                                        .size(t.scale.pulsing_dot_size())
                                        .rounded(t.radius.full)
                                        .bg(t.colors.accent_primary),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.colors.accent_primary)
                                        .child(status_label),
                                ),
                        ),
                );
        }

        card
    }

    fn render_game_info_overlay(
        &self,
        card: &InstallCard,
        details: Option<&InstallDetails>,
        settings: Option<&InstallSettings>,
        catalog_entry: Option<&GameEntry>,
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
        let ignore_updates = details
            .map(|d| d.ignore_updates)
            .or_else(|| settings.map(|s| s.ignore_updates))
            .unwrap_or(false);
        let has_update = installed_ver != latest_ver && installed_ver != "0.0.0";

        let description = catalog_entry
            .map(|g| g.description.clone())
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| {
                "Linux compatibility installation managed by HyperX Gaming Launcher.".to_string()
            });

        let svg_icon_path = card
            .icon_path
            .as_deref()
            .filter(|p| p.ends_with(".svg"))
            .unwrap_or("icons/hyperx-logo.svg")
            .to_string();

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
            .child(format!("v{installed_ver}"));

        let mut header_meta = div()
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .child(version_pill);

        if has_update && !ignore_updates {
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
        } else if ignore_updates {
            header_meta = header_meta.child(
                div()
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xxs())
                    .bg(t.colors.bg_hud_pill)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.full)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child("Updates paused"),
            );
        }

        if let Some(runner) = settings.map(|s| s.runner_version.trim()).filter(|r| !r.is_empty()) {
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

        let mut overlay = div()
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
                    .child(
                        div()
                            .size(t.scale.hud_game_icon_size())
                            .rounded(t.radius.lg)
                            .bg(t.colors.bg_hud_pill)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(svg_icon_path)
                                    .size(t.scale.icon_lg())
                                    .text_color(t.colors.accent_primary),
                            ),
                    )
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
            );

        if let Some(install_path) = details.map(|d| d.install_path.as_str()).filter(|p| !p.is_empty()) {
            overlay = overlay.child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xxs())
                    .bg(t.colors.bg_hud_pill)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .rounded(t.radius.sm)
                    .child(
                        svg()
                            .path("icons/folder.svg")
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_muted),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_family(t.typography.font_mono)
                            .text_color(t.colors.text_muted)
                            .child(install_path.to_string()),
                    ),
            );
        }

        overlay
    }

    fn render_action_bar(
        &self,
        card: &InstallCard,
        details: Option<&InstallDetails>,
        action_state: &ActiveActionState,
        running_state: RunningState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = *cx.tokens();
        let install_id = card.id.clone();
        let preload_available = details.is_some_and(|d| d.preload_available);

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

        // Action buttons row: [Preload?] [Settings Gear] [Primary Action Button]
        let mut buttons_row = div()
            .id("action_bar_buttons_row")
            .flex()
            .items_center()
            .gap(t.scale.space_sm());

        if preload_available {
            let preload_disabled = matches!(
                action_state.button_type,
                ButtonType::Pause | ButtonType::Queued
            );
            let id_preload = install_id.clone();
            let preload_btn = Button::secondary("Preload")
                .id("action_bar_preload_btn")
                .size(ButtonSize::Lg)
                .disabled(preload_disabled)
                .icon(
                    svg()
                        .path("icons/download.svg")
                        .size(t.scale.icon_sm())
                        .text_color(if preload_disabled {
                            t.colors.text_muted
                        } else {
                            t.colors.text_primary
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let fut = this
                        .backend
                        .trigger_game_action(&id_preload, GameAction::Preload);
                    this.dispatch_backend_future(cx, fut);
                }));
            buttons_row = buttons_row.child(preload_btn);
        }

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
        let banner_opt = connectivity_banner_info(connectivity);

        let library_read = self.library.read(cx);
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

        let card_opt = library_read
            .active_install()
            .or_else(|| library_read.installs.first())
            .cloned();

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

        // Top HUD row: LimitedBanner (left) & PlayStatsOverlay (right, cleared below BackgroundControls)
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

        let play_stats = self.render_play_stats_overlay(details_opt.as_ref(), running_state, cx);
        top_row = top_row.child(div().pt(t.scale.hud_top_clearance()).child(play_stats));

        // Bottom HUD row: GameInfoOverlay (left) & ActionBar (right)
        let game_info = self.render_game_info_overlay(
            &card,
            details_opt.as_ref(),
            settings_opt.as_ref(),
            catalog_entry_opt.as_ref(),
            cx,
        );
        let action_bar = self.render_action_bar(
            &card,
            details_opt.as_ref(),
            &action_state,
            running_state,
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
