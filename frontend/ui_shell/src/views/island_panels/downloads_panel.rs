//! Compact Downloads & Throughput Metrics panel for the Dynamic Island Menu.

use std::sync::Arc;

use gpui::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, img, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{JobId, QueueCommand, QueueJob, TelemetrySample};
use hyperx_components::{Button, ButtonSize, ButtonTone, DesignTokens, SpeedChartCanvas, ThemeExt};

use crate::formatting::{format_bytes, format_eta, format_speed, format_speed_bps};
use crate::state::library::LibraryEntity;
use crate::state::queue::{QueueUiEntity, move_job_down, move_job_up};
use crate::state::session::SessionEntity;

/// Dynamic Island Downloads panel rendering live Net/Disk throughput charts and queue controls.
pub struct IslandDownloadsPanel {
    backend: Arc<dyn LauncherBackend>,
    queue: Entity<QueueUiEntity>,
    library: Entity<LibraryEntity>,
    session: Entity<SessionEntity>,
    hover_sample_idx: Option<usize>,
}

impl IslandDownloadsPanel {
    /// Creates a new `IslandDownloadsPanel` subscribed to queue, library, session, and tokens.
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
        Self {
            backend,
            queue,
            library,
            session,
            hover_sample_idx: None,
        }
    }

    /// Dispatches a `QueueCommand` asynchronously to the launcher backend.
    pub fn send_queue_command(&self, cmd: QueueCommand, cx: &mut App) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |cx| {
            if let Err(err) = backend.queue_command(cmd).await {
                session.update(cx, |sess, cx| {
                    sess.push_notification("Queue action failed", true, Some(err.to_string()), "ui::queue");
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Removes a completed job entry using `QueueCommand::RemoveCompleted`.
    pub fn remove_completed_job(&self, job_id: JobId, cx: &mut App) {
        self.send_queue_command(QueueCommand::RemoveCompleted(job_id), cx);
    }

    fn resolve_icon_path(&self, install_id: &str, cx: &App) -> Option<String> {
        self.library
            .read(cx)
            .icon_for_install(install_id)
            .map(str::to_string)
    }

    fn render_job_icon(&self, icon_path: Option<String>, t: &DesignTokens) -> impl IntoElement {
        let box_el = div()
            .w(t.scale.control_height_sm())
            .h(t.scale.control_height_sm())
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center();

        if let Some(path) = icon_path {
            box_el.child(img(path).size_full())
        } else {
            box_el.child(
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

impl Render for IslandDownloadsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let (snap, samples, live_running) = {
            let q = self.queue.read(cx);
            let samples: Vec<TelemetrySample> = q.telemetry_samples().iter().copied().collect();
            let live_running: Vec<_> = q
                .snapshot
                .running_jobs()
                .into_iter()
                .map(|job| {
                    let (progress, bytes, total, speed) = q.live_stats_for(job);
                    (job.clone(), progress, bytes, total, speed)
                })
                .collect();
            (q.snapshot.clone(), samples, live_running)
        };

        let active_count = live_running.len();
        let queued_count = snap.queued.len();
        let paused_count = snap.paused_jobs.len();
        let completed_count = snap.completed.len();

        let displayed_sample = self
            .hover_sample_idx
            .and_then(|idx| samples.get(idx))
            .or_else(|| samples.last())
            .copied()
            .unwrap_or_default();

        let this_entity = cx.entity().clone();
        let chart = SpeedChartCanvas::new(samples)
            .id("island_downloads_speed_chart")
            .show_grid(true)
            .show_fill(true)
            .on_hover(move |idx, _, cx| {
                this_entity.update(cx, |panel, cx| {
                    if panel.hover_sample_idx != idx {
                        panel.hover_sample_idx = idx;
                        cx.notify();
                    }
                });
            });

        let mut root = div()
            .id("island_downloads_panel")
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
                            .child(Self::render_stat_chip("Active", active_count, &t))
                            .child(Self::render_stat_chip("Queued", queued_count, &t))
                            .child(Self::render_stat_chip("Paused", paused_count, &t))
                            .child(Self::render_stat_chip("Done", completed_count, &t)),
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
                                    .child("Throughput"),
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
                                            .child(format!(
                                                "Net {}",
                                                format_speed_bps(displayed_sample.net_bps)
                                            )),
                                    )
                                    .child(
                                        div()
                                            .font_family(t.typography.font_mono)
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.chart_disk_stroke)
                                            .child(format!(
                                                "Disk {}",
                                                format_speed_bps(displayed_sample.disk_bps)
                                            )),
                                    ),
                            ),
                    )
                    .child(div().w_full().h(t.scale.island_chart_height()).child(chart)),
            );

        for (idx, (job, progress, bytes, total, speed)) in live_running.into_iter().enumerate() {
            let remaining = total.saturating_sub(bytes);
            let eta_text = format_eta(remaining, speed);
            let pct = (progress.clamp(0.0, 1.0) * 100.0) as u32;
            let pause_id = job.id.clone();
            let cancel_id = job.id.clone();
            let icon = self.resolve_icon_path(&job.install_id, cx);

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
                                                    .child(format!(
                                                        "{} / {} · {} · ETA {}",
                                                        format_bytes(bytes),
                                                        format_bytes(total),
                                                        format_speed(speed),
                                                        eta_text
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
                                        Button::new("Pause")
                                            .id(("island_dl_pause_running", idx))
                                            .tone(ButtonTone::Secondary)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.send_queue_command(
                                                    QueueCommand::Pause(pause_id.clone()),
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("Cancel")
                                            .id(("island_dl_cancel_running", idx))
                                            .tone(ButtonTone::Danger)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(move |this, _, _, cx| {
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
                            .child(format!("{pct}% completed")),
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
                    .child("Up Next"),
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
                    .child("Paused"),
            );
            for (idx, job) in snap.paused_jobs.iter().enumerate() {
                let resume_id = job.id.clone();
                let cancel_id = job.id.clone();
                let pct = (job.progress.clamp(0.0, 1.0) * 100.0) as u32;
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
                                        .child(format!("{pct}% paused")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xxs())
                                .child(
                                    Button::new("Resume")
                                        .id(("island_dl_resume", idx))
                                        .tone(ButtonTone::Primary)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.send_queue_command(
                                                QueueCommand::Resume(resume_id.clone()),
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new("Cancel")
                                        .id(("island_dl_cancel_paused", idx))
                                        .tone(ButtonTone::Danger)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(move |this, _, _, cx| {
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
                                .child("Completed"),
                        )
                        .child(
                            Button::new("Clear History")
                                .id("island_dl_clear_history")
                                .tone(ButtonTone::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.send_queue_command(QueueCommand::ClearCompleted, cx);
                                })),
                        ),
                );
            for (idx, job) in snap.completed.iter().enumerate() {
                let remove_id = job.id.clone();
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
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_primary)
                                .truncate()
                                .child(job.title.clone()),
                        )
                        .child(
                            Button::new("Remove")
                                .id(("island_dl_remove_done", idx))
                                .tone(ButtonTone::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |this, _, _, cx| {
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
                    .child("No active or queued downloads. Select a game from the sidebar to install."),
            );
        }

        root
    }
}

impl IslandDownloadsPanel {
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
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xxs())
                    .child(
                        Button::new("↑")
                            .id(("island_dl_up", idx))
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .disabled(!can_up)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(QueueCommand::Reorder(up_ids.clone()), cx);
                            })),
                    )
                    .child(
                        Button::new("↓")
                            .id(("island_dl_down", idx))
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .disabled(!can_down)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(
                                    QueueCommand::Reorder(down_ids.clone()),
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new("Resume")
                            .id(("island_dl_resume_q", idx))
                            .tone(ButtonTone::Primary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener({
                                let resume_id = prio_id.clone();
                                move |this, _, _, cx| {
                                    this.send_queue_command(
                                        QueueCommand::Resume(resume_id.clone()),
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(
                        Button::new("Prioritize")
                            .id(("island_dl_prio", idx))
                            .tone(ButtonTone::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(
                                    QueueCommand::Prioritize(prio_id.clone()),
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new("Pause")
                            .id(("island_dl_pause_q", idx))
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(QueueCommand::Pause(pause_id.clone()), cx);
                            })),
                    )
                    .child(
                        Button::new("Cancel")
                            .id(("island_dl_cancel_q", idx))
                            .tone(ButtonTone::Danger)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(
                                    QueueCommand::Cancel(cancel_id.clone()),
                                    cx,
                                );
                            })),
                    ),
            )
    }
}
