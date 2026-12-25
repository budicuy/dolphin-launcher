//! Shared Downloads & Throughput Metrics panel for the Global HUD Downloads drawer.

use std::rc::Rc;
use std::sync::Arc;

use dolphin_app_state::{
    LibraryState, format_bytes, format_eta, format_speed, format_speed_bps, move_job_down,
    move_job_up,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::focus::{FocusGroup, FocusScope, ScopeLayer};
use dolphin_components::{
    ActiveLocale, Button, ButtonSize, ButtonTone, DesignTokens, LocaleExt, SpeedChartCanvas,
    ThemeExt,
};
use dolphin_domain::{JobId, QueueCommand, QueueJob, TelemetrySample};
use gpui::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, Styled, Window, div, svg,
};

use crate::entities::{LibraryEntity, QueueUiEntity, SessionEntity};

type RequestCloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Shared Downloads panel rendering live Net/Disk throughput charts and queue controls.
pub struct DownloadsPanel {
    backend: Arc<dyn LauncherBackend>,
    queue: Entity<QueueUiEntity>,
    library: Entity<LibraryEntity>,
    session: Entity<SessionEntity>,
    scroll_handle: ScrollHandle,
    pending_queue_cmd: bool,
    on_request_close: Option<RequestCloseCallback>,
    scope_active: bool,
}

impl DownloadsPanel {
    /// Creates a new `DownloadsPanel` subscribed to queue, library, session, and tokens.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        queue: Entity<QueueUiEntity>,
        library: Entity<LibraryEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&queue, |_, _, cx| cx.notify()).detach();
        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
            .detach();
        Self {
            backend,
            queue,
            library,
            session,
            scroll_handle: ScrollHandle::new(),
            pending_queue_cmd: false,
            on_request_close: None,
            scope_active: true,
        }
    }

    /// Enables or disables mounting the `downloads_panel` `FocusScope` (false during close animation).
    pub fn set_scope_active(&mut self, active: bool) {
        self.scope_active = active;
    }

    /// Sets the callback invoked when `FocusScope("downloads_panel")` handles `Back`/`Esc`.
    pub fn set_on_request_close(&mut self, callback: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_request_close = Some(Rc::new(callback));
    }

    /// Returns the `ScrollHandle` attached to the downloads drawer scroll container.
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    fn bind_action(
        cx: &Context<Self>,
        handler: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let weak = cx.entity().downgrade();
        move |window, cx| {
            let _ = weak.update(cx, |this, cx| handler(this, window, cx));
        }
    }

    /// Dispatches a `QueueCommand` asynchronously to the launcher backend.
    pub fn send_queue_command(&mut self, cmd: QueueCommand, cx: &mut Context<Self>) {
        if self.pending_queue_cmd {
            return;
        }
        self.pending_queue_cmd = true;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let failed_title = cx.tr("drawers.downloads_queue_action_failed");
        cx.spawn(async move |weak_self, cx| {
            if let Err(err) = backend.queue_command(cmd).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification(
                        failed_title,
                        true,
                        Some(err.to_string()),
                        "ui::queue",
                    );
                    cx.notify();
                });
            }
            let _ = weak_self.update(cx, |this, cx| {
                this.pending_queue_cmd = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Removes a completed job entry using `QueueCommand::RemoveCompleted`.
    pub fn remove_completed_job(&mut self, job_id: JobId, cx: &mut Context<Self>) {
        self.send_queue_command(QueueCommand::RemoveCompleted(job_id), cx);
    }

    fn resolve_icon_path(&self, job: &QueueJob, cx: &App) -> Option<String> {
        resolve_queue_job_icon_path(self.library.read(cx), job)
    }

    fn render_job_icon(&self, icon_path: Option<String>, t: &DesignTokens) -> gpui::Div {
        if let Some(path) = icon_path {
            crate::render_game_icon_badge(
                Some(path.as_str()),
                t.scale.control_height_sm(),
                t.radius.md,
                t.scale.icon_sm(),
                t.colors.bg_surface_elevated,
                t,
            )
        } else {
            div()
                .size(t.scale.control_height_sm())
                .flex_shrink_0()
                .rounded(t.radius.md)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_subtle)
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path("icons/download.svg")
                        .size(t.scale.icon_sm())
                        .text_color(t.colors.accent_primary),
                )
        }
    }

    fn render_stat_chip(label: &str, count: usize, t: &DesignTokens) -> impl IntoElement {
        div()
            .px(t.scale.space_xs())
            .py(t.scale.space_xxs())
            .rounded(t.radius.sm)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(SharedString::from(label.to_string())),
            )
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child(SharedString::from(count.to_string())),
            )
    }
}

impl Render for DownloadsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let (snap, samples, live_running) = {
            let q = self.queue.read(cx);
            let samples: Vec<TelemetrySample> = q.telemetry_samples().iter().copied().collect();
            let live_running: Vec<_> = q
                .snapshot
                .running
                .iter()
                .map(|job| {
                    let (progress, bytes, total, speed) = q.live_stats_for(job);
                    let phase = q.live_phase_for(&job.id).map(str::to_string);
                    (job.clone(), phase, progress, bytes, total, speed)
                })
                .collect();
            (q.snapshot.clone(), samples, live_running)
        };

        let active_count = if snap.running.is_some() { 1 } else { 0 };
        let queued_count = snap.queued.len();
        let paused_count = snap.paused_jobs.len();
        let completed_count = snap.completed.len();

        let displayed_sample = if snap.running.is_some() {
            samples.last().copied().unwrap_or_default()
        } else {
            TelemetrySample::default()
        };

        let chart = SpeedChartCanvas::new(samples)
            .id("global_downloads_speed_chart")
            .show_grid(true)
            .show_fill(true);

        let mut root = div()
            .id("global_downloads_panel")
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            // Summary pills row
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(Self::render_stat_chip(cx.tr("common.active"), active_count, &t))
                            .child(Self::render_stat_chip(cx.tr("common.queued"), queued_count, &t))
                            .child(Self::render_stat_chip(cx.tr("common.paused"), paused_count, &t))
                            .child(Self::render_stat_chip(cx.tr("common.done"), completed_count, &t)),
                    ),
            )
            // Telemetry chart card
            .child(
                div()
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_secondary)
                                    .child(cx.tr("drawers.downloads_throughput")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_md())
                                    .child(
                                        div()
                                            .font_family(t.typography.font_mono)
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.chart_network_stroke)
                                            .child(cx.tf(
                                                "drawers.downloads_net_speed",
                                                &[(
                                                    "speed",
                                                    &format_speed_bps(displayed_sample.net_bps),
                                                )],
                                            )),
                                    )
                                    .child(
                                        div()
                                            .font_family(t.typography.font_mono)
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.chart_disk_stroke)
                                            .child(cx.tf(
                                                "drawers.downloads_disk_speed",
                                                &[(
                                                    "speed",
                                                    &format_speed_bps(displayed_sample.disk_bps),
                                                )],
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(t.scale.downloads_chart_height())
                            .child(chart),
                    ),
            );

        for (idx, (job, phase, progress, bytes, total, speed)) in
            live_running.into_iter().enumerate()
        {
            let remaining = total.saturating_sub(bytes);
            let eta_text = format_eta(remaining, speed);
            let pct = (progress.clamp(0.0, 1.0) * 100.0).round() as u8;
            let pause_id = job.id.clone();
            let cancel_id = job.id.clone();
            let icon = self.resolve_icon_path(&job, cx);
            let done_text = format_bytes(bytes);
            let total_text = format_bytes(total);
            let speed_text = format_speed(speed);
            let stats_line = match phase.as_deref() {
                Some(p) if !p.is_empty() => cx.tf(
                    "drawers.downloads_progress_phase",
                    &[
                        ("phase", p),
                        ("done", &done_text),
                        ("total", &total_text),
                        ("speed", &speed_text),
                        ("eta", &eta_text),
                    ],
                ),
                _ => cx.tf(
                    "drawers.downloads_progress",
                    &[
                        ("done", &done_text),
                        ("total", &total_text),
                        ("speed", &speed_text),
                        ("eta", &eta_text),
                    ],
                ),
            };

            root = root.child(
                div()
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_strong)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_sm())
                                    .child(self.render_job_icon(icon, &t))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_size(t.typography.sm())
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.colors.text_primary)
                                                    .truncate()
                                                    .child(job.title),
                                            )
                                            .child(
                                                div()
                                                    .font_family(t.typography.font_mono)
                                                    .text_size(t.typography.xs())
                                                    .text_color(t.colors.text_secondary)
                                                    .child(stats_line),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xxs())
                                    .child(
                                        Button::new(cx.tr("common.pause"))
                                            .id(("global_dl_pause_running", idx))
                                            .focus_id(format!("dl_pause_running_{idx}"))
                                            .tone(ButtonTone::Secondary)
                                            .size(ButtonSize::Sm)
                                            .disabled(self.pending_queue_cmd)
                                            .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                                this.send_queue_command(
                                                    QueueCommand::Pause(pause_id.clone()),
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new(cx.tr("common.cancel"))
                                            .id(("global_dl_cancel_running", idx))
                                            .focus_id(format!("dl_cancel_running_{idx}"))
                                            .tone(ButtonTone::Danger)
                                            .size(ButtonSize::Sm)
                                            .disabled(self.pending_queue_cmd)
                                            .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                                this.send_queue_command(
                                                    QueueCommand::Cancel(cancel_id.clone()),
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(t.scale.hud_progress_bar_height())
                            .rounded(t.radius.full)
                            .bg(t.colors.ring_track)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(progress.clamp(0.0, 1.0)))
                                    .bg(t.colors.accent_primary),
                            ),
                    )
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tf(
                                "drawers.downloads_pct_completed",
                                &[("pct", &pct.to_string())],
                            )),
                    ),
            );
        }

        if !snap.queued.is_empty() {
            let queued_jobs = snap.queued.clone();
            let mut list = div().flex().flex_col().gap(t.scale.space_xs()).child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(cx.tr("drawers.downloads_up_next")),
            );

            for (idx, job) in queued_jobs.iter().enumerate() {
                list = list.child(self.render_queued_row(&queued_jobs, idx, job, &t, cx));
            }
            root = root.child(list);
        }

        if !snap.paused_jobs.is_empty() {
            let mut paused_list = div().flex().flex_col().gap(t.scale.space_xs()).child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(cx.tr("drawers.downloads_paused")),
            );
            for (idx, job) in snap.paused_jobs.iter().enumerate() {
                let resume_id = job.id.clone();
                let cancel_id = job.id.clone();
                let pct = (job.progress.clamp(0.0, 1.0) * 100.0).round() as u8;
                let icon = self.resolve_icon_path(job, cx);
                paused_list = paused_list.child(
                    div()
                        .p(t.scale.space_xs())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .child(self.render_job_icon(icon, &t))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_primary)
                                                .truncate()
                                                .child(job.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .text_color(t.colors.text_muted)
                                                .child(cx.tf(
                                                    "drawers.downloads_pct_paused",
                                                    &[("pct", &pct.to_string())],
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xxs())
                                .child(
                                    Button::new(cx.tr("common.resume"))
                                        .id(("global_dl_resume", idx))
                                        .focus_id(format!("dl_resume_{idx}"))
                                        .tone(ButtonTone::Primary)
                                        .size(ButtonSize::Sm)
                                        .disabled(self.pending_queue_cmd)
                                        .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                            this.send_queue_command(
                                                QueueCommand::Resume(resume_id.clone()),
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new(cx.tr("common.cancel"))
                                        .id(("global_dl_cancel_paused", idx))
                                        .focus_id(format!("dl_cancel_paused_{idx}"))
                                        .tone(ButtonTone::Danger)
                                        .size(ButtonSize::Sm)
                                        .disabled(self.pending_queue_cmd)
                                        .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                            this.send_queue_command(
                                                QueueCommand::Cancel(cancel_id.clone()),
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                );
            }
            root = root.child(paused_list);
        }

        if !snap.completed.is_empty() {
            let mut completed_list = div()
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_secondary)
                                .child(cx.tr("drawers.downloads_completed")),
                        )
                        .child(
                            Button::new(cx.tr("drawers.downloads_clear_history"))
                                .id("global_dl_clear_history")
                                .focus_id("dl_clear_history")
                                .tone(ButtonTone::Ghost)
                                .size(ButtonSize::Sm)
                                .on_activate(Self::bind_action(cx, |this, _, cx| {
                                    this.send_queue_command(QueueCommand::ClearCompleted, cx);
                                })),
                        ),
                );
            for (idx, job) in snap.completed.iter().enumerate() {
                let remove_id = job.id.clone();
                let icon = self.resolve_icon_path(job, cx);
                completed_list = completed_list.child(
                    div()
                        .p(t.scale.space_xs())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface)
                        .border_1()
                        .border_color(t.colors.border_subtle)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .child(self.render_job_icon(icon, &t))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_primary)
                                        .truncate()
                                        .child(job.title.clone()),
                                ),
                        )
                        .child(
                            Button::new(cx.tr("common.remove"))
                                .id(("global_dl_remove_done", idx))
                                .focus_id(format!("dl_remove_done_{idx}"))
                                .tone(ButtonTone::Ghost)
                                .size(ButtonSize::Sm)
                                .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                    this.remove_completed_job(remove_id.clone(), cx);
                                })),
                        ),
                );
            }
            root = root.child(completed_list);
        }

        if active_count == 0
            && queued_count == 0
            && paused_count == 0
            && completed_count == 0
        {
            root = root.child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("drawers.downloads_empty")),
            );
        }

        let body = FocusGroup::new("downloads.body", root).scroll_handle(self.scroll_handle.clone());
        if !self.scope_active {
            return body.into_any_element();
        }
        let on_dismiss = self.on_request_close.clone();
        let mut scope = FocusScope::new("downloads_panel", ScopeLayer::Drawer, body);
        if let Some(cb) = on_dismiss {
            scope = scope.on_dismiss(move |window, cx| cb(window, cx));
        }
        scope.into_any_element()
    }
}

impl DownloadsPanel {
    fn render_queued_row(
        &self,
        all_queued: &[QueueJob],
        idx: usize,
        job: &QueueJob,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let up_ids = move_job_up(all_queued, idx);
        let down_ids = move_job_down(all_queued, idx);
        let prio_id = job.id.clone();
        let pause_id = job.id.clone();
        let cancel_id = job.id.clone();
        let can_up = idx > 0;
        let can_down = idx + 1 < all_queued.len();
        let icon = self.resolve_icon_path(job, cx);

        div()
            .p(t.scale.space_xs())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .items_center()
            .justify_between()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .child(self.render_job_icon(icon, t))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(job.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(format_bytes(job.total_bytes)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xxs())
                    .child(
                        Button::new("↑")
                            .id(("global_dl_up", idx))
                            .focus_id(format!("dl_up_{idx}"))
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .disabled(!can_up || self.pending_queue_cmd)
                            .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                this.send_queue_command(QueueCommand::Reorder(up_ids.clone()), cx);
                            })),
                    )
                    .child(
                        Button::new("↓")
                            .id(("global_dl_down", idx))
                            .focus_id(format!("dl_down_{idx}"))
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .disabled(!can_down || self.pending_queue_cmd)
                            .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                this.send_queue_command(
                                    QueueCommand::Reorder(down_ids.clone()),
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new(cx.tr("drawers.downloads_start_now"))
                            .id(("global_dl_prio", idx))
                            .focus_id(format!("dl_prio_{idx}"))
                            .tone(ButtonTone::Primary)
                            .size(ButtonSize::Sm)
                            .disabled(self.pending_queue_cmd)
                            .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                this.send_queue_command(
                                    QueueCommand::Prioritize(prio_id.clone()),
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new(cx.tr("common.pause"))
                            .id(("global_dl_pause_q", idx))
                            .focus_id(format!("dl_pause_q_{idx}"))
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .disabled(self.pending_queue_cmd)
                            .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                this.send_queue_command(QueueCommand::Pause(pause_id.clone()), cx);
                            })),
                    )
                    .child(
                        Button::new(cx.tr("common.cancel"))
                            .id(("global_dl_cancel_q", idx))
                            .focus_id(format!("dl_cancel_q_{idx}"))
                            .tone(ButtonTone::Danger)
                            .size(ButtonSize::Sm)
                            .disabled(self.pending_queue_cmd)
                            .on_activate(Self::bind_action(cx, move |this, _, cx| {
                                this.send_queue_command(
                                    QueueCommand::Cancel(cancel_id.clone()),
                                    cx,
                                );
                            })),
                    ),
            )
    }
}

fn resolve_queue_job_icon_path(library: &LibraryState, job: &QueueJob) -> Option<String> {
    if !job.install_id.trim().is_empty()
        && let Some(icon) = library.icon_for_install(&job.install_id)
    {
        return Some(icon.to_string());
    }
    job.id
        .strip_prefix("game:")
        .and_then(|id| library.icon_for_install(id))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext;

    #[test]
    fn resolve_queue_job_icon_path_handles_install_id_and_game_prefix_fallback() {
        use dolphin_domain::{InstallCard, InstallDetails};

        let mut library = LibraryState::default();
        library.installs.push(InstallCard {
            id: "wuwa-1".into(),
            game_id: "wuwa".into(),
            display_name: "Wuthering Waves".into(),
            icon_path: Some("/icons/wuwa.png".into()),
            background_image_path: None,
            installed_version: "2.0.0".into(),
            latest_version: "2.0.0".into(),
            sort_order: 0,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        });
        library.set_details(InstallDetails {
            id: "genshin-1".into(),
            game_id: "genshin".into(),
            display_name: "Genshin Impact".into(),
            version: "5.0.0".into(),
            latest_version: Some("5.0.0".into()),
            icon_url: Some("/icons/genshin.png".into()),
            background_image_path: None,
            version_synced: true,
            install_path: "/games/genshin".into(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            has_custom_background: false,
        });

        let verify_job = QueueJob {
            id: "verify:wuwa-1".into(),
            install_id: "wuwa-1".into(),
            title: "Verify & Repair Wuthering Waves".into(),
            progress: 0.5,
            bytes_downloaded: 50,
            total_bytes: 100,
            speed_bps: 10,
        };
        assert_eq!(
            resolve_queue_job_icon_path(&library, &verify_job).as_deref(),
            Some("/icons/wuwa.png")
        );

        let pack_job_fallback = QueueJob {
            id: "game:genshin-1".into(),
            install_id: String::new(),
            title: "Install Audio Pack".into(),
            progress: 0.0,
            bytes_downloaded: 0,
            total_bytes: 100,
            speed_bps: 0,
        };
        assert_eq!(
            resolve_queue_job_icon_path(&library, &pack_job_fallback).as_deref(),
            Some("/icons/genshin.png")
        );
    }

    #[test]
    fn downloads_panel_2d_nav_and_back_dismiss_emit_single_sfx() {
        use dolphin_components::focus::{
            FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusScopeId, ScopeLayer,
            init_focus_engine,
        };
        use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
        use std::sync::Mutex;

        let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
        let dismissed = Arc::new(Mutex::new(0usize));
        let sfx_log = Arc::clone(&sfx_events);
        let dismissed_log = Arc::clone(&dismissed);

        gpui_platform::headless().run(move |cx| {
            let sfx_log = Arc::clone(&sfx_log);
            let sfx_events = Arc::clone(&sfx_events);
            let dismissed_log = Arc::clone(&dismissed_log);
            let dismissed = Arc::clone(&dismissed);
            cx.spawn(async move |cx| {
                let win = cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    init_focus_engine(cx);
                    let sink_log = Arc::clone(&sfx_log);
                    cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                        sink_log.lock().unwrap().push(ev);
                    })));
                    let backend = super::super::settings_panel::test_mock_backend();
                    let queue = cx.new(|_| {
                        let mut q = QueueUiEntity(dolphin_app_state::QueueState::default());
                        q.0.snapshot.running = Some(QueueJob {
                            id: "run-1".into(),
                            install_id: "wuwa-1".into(),
                            title: "Wuthering Waves".into(),
                            progress: 0.5,
                            bytes_downloaded: 50,
                            total_bytes: 100,
                            speed_bps: 10,
                        });
                        q.0.snapshot.paused_jobs.push(QueueJob {
                            id: "p-1".into(),
                            install_id: "genshin-1".into(),
                            title: "Genshin Impact".into(),
                            progress: 0.2,
                            bytes_downloaded: 20,
                            total_bytes: 100,
                            speed_bps: 0,
                        });
                        q
                    });
                    let library = cx.new(|_| LibraryEntity(LibraryState::default()));
                    let session = cx.new(|_| SessionEntity::new());
                    let d_log = Arc::clone(&dismissed_log);
                    cx.open_window(gpui::WindowOptions::default(), move |_, cx| {
                        cx.new(|cx| {
                            let mut panel =
                                DownloadsPanel::new(backend, queue, library, session, cx);
                            panel.set_on_request_close(move |_, _| {
                                *d_log.lock().unwrap() += 1;
                            });
                            panel
                        })
                    })
                    .expect("open DownloadsPanel window")
                });
                let any_win: gpui::AnyWindowHandle = win.into();

                cx.update(|cx| {
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = win.draw(cx);
                    });
                    let engine = cx.global::<FocusEngine>();
                    let scope = FocusScopeId::from("downloads_panel");
                    assert_eq!(engine.top_scope_id(), Some(&scope));
                    assert_eq!(engine.top_scope_layer(), Some(ScopeLayer::Drawer));
                });

                cx.update(|cx| {
                    sfx_events.lock().unwrap().clear();
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Right),
                            FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                    assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Focus]);
                    assert_eq!(
                        cx.global::<FocusEngine>()
                            .active_node(&FocusScopeId::from("downloads_panel"))
                            .map(|n| n.as_str()),
                        Some("dl_cancel_running_0")
                    );
                });

                cx.update(|cx| {
                    sfx_events.lock().unwrap().clear();
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Down),
                            FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                    assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Focus]);
                });

                cx.update(|cx| {
                    sfx_events.lock().unwrap().clear();
                    let _ = cx.update_window(any_win, |_, win, cx| {
                        let _ = FocusEngine::dispatch_command(
                            FocusCommand::Back,
                            FocusInputMode::Gamepad,
                            win,
                            cx,
                        );
                    });
                });
                cx.update(|cx| {
                    assert_eq!(*dismissed.lock().unwrap(), 1);
                    assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Back]);
                    cx.quit();
                });
            })
            .detach();
        });
    }
}
