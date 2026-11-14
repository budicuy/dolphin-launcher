//! Downloads and queue management full page view with throughput telemetry canvas.

use std::sync::Arc;

use gpui::{
    Context, ElementId, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, relative,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{QueueCommand, Route, TelemetrySample};
use hyperx_ui_kit::button::{Button, ButtonTone};
use hyperx_ui_kit::charts::SpeedChartCanvas;
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use super::{format_bytes, format_eta, format_speed, move_job_down, move_job_up};
use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::queue::QueueUiEntity;
use crate::views::render_game_icon_badge;

fn render_job_identity(
    icon_path: Option<&str>,
    title: String,
    subtitle: String,
    subtitle_color: gpui::Hsla,
    is_featured: bool,
    t: &DesignTokens,
) -> gpui::Div {
    let (box_size, outer_radius, fallback_icon, gap, title_size) = if is_featured {
        (
            t.scale.sidebar_item_size(),
            t.radius.md,
            t.scale.icon_lg(),
            t.scale.space_md(),
            t.typography.title(),
        )
    } else {
        (
            t.scale.control_height_md(),
            t.radius.sm,
            t.scale.icon_md(),
            t.scale.space_sm(),
            t.typography.sm(),
        )
    };

    div()
        .flex()
        .items_center()
        .gap(gap)
        .child(render_game_icon_badge(
            icon_path,
            box_size,
            outer_radius,
            fallback_icon,
            t.colors.bg_surface,
            t,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs())
                .child(
                    div()
                        .text_size(title_size)
                        .font_weight(if is_featured {
                            gpui::FontWeight::BOLD
                        } else {
                            gpui::FontWeight::SEMIBOLD
                        })
                        .text_color(t.colors.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(subtitle_color)
                        .child(subtitle),
                ),
        )
}

/// Downloads & Queue page view.
pub struct DownloadsPage {
    backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    navigation: Entity<NavigationEntity>,
    hovered_sample: Option<usize>,
    focus_handle: FocusHandle,
}

impl DownloadsPage {
    /// Creates a new DownloadsPage view and subscribes to library and queue updates.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        navigation: Entity<NavigationEntity>,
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

        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            library,
            queue,
            navigation,
            hovered_sample: None,
            focus_handle: cx.focus_handle(),
        }
    }

    /// Accessor for hovered telemetry sample index.
    pub fn hovered_sample(&self) -> Option<usize> {
        self.hovered_sample
    }

    /// Sets the hovered sample index.
    pub fn set_hovered_sample(&mut self, sample: Option<usize>, cx: &mut Context<Self>) {
        if self.hovered_sample != sample {
            self.hovered_sample = sample;
            cx.notify();
        }
    }

    /// Dispatches a queue command asynchronously via backend.
    fn dispatch_command(&self, cmd: QueueCommand, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let task = cx.background_executor().spawn(async move {
            let _ = backend.queue_command(cmd).await;
        });
        cx.spawn(async move |_this, _cx| {
            task.await;
        })
        .detach();
    }
}

impl Focusable for DownloadsPage {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DownloadsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let library_read = self.library.read(cx);
        let queue_read = self.queue.read(cx);
        let snapshot = &queue_read.snapshot;
        let samples: Vec<TelemetrySample> = queue_read.telemetry_samples().iter().copied().collect();

        // 1. Resolve current or hovered speeds
        let (speed_net_str, speed_disk_str, readout_label) = if let Some(idx) = self
            .hovered_sample
            .filter(|&i| i < samples.len())
        {
            let sample = samples[idx];
            (
                format_speed(sample.net_bps),
                format_speed(sample.disk_bps),
                format!("Hovered Point #{idx}"),
            )
        } else if let Some(last) = samples.last() {
            (
                format_speed(last.net_bps),
                format_speed(last.disk_bps),
                "Live Telemetry".to_string(),
            )
        } else {
            (
                format_speed(0),
                format_speed(0),
                "Live Telemetry".to_string(),
            )
        };

        let mut page = div()
            .id("downloads_page_root")
            .track_focus(&self.focus_handle)
            .key_context("downloads_page")
            .size_full()
            .flex()
            .flex_col()
            .p(t.scale.space_xl())
            .gap(t.scale.space_lg())
            .overflow_y_scroll()
            .bg(t.colors.bg_surface);

        // Header Bar
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.heading())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child("Downloads & Queue"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .text_color(t.colors.text_secondary)
                            .child("Real-time network transfer telemetry and queue management"),
                    ),
            )
            .child(
                Button::secondary("Back to Library")
                    .on_click(cx.listener(|this, _, _, cx| {
                        NavigationEntity::update_and_notify(&this.navigation, cx, |nav| {
                            nav.navigate_to(Route::Home);
                        });
                    })),
            );
        page = page.child(header);

        // Throughput Telemetry Speed Chart Box
        let page_entity = cx.entity();
        let chart_section = div()
            .id("downloads_telemetry_section")
            .p(t.scale.space_md())
            .rounded(t.radius.lg)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_md())
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child("Throughput Telemetry"),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(readout_label),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_lg())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .w(t.scale.space_xs())
                                            .h(t.scale.space_xs())
                                            .rounded(t.radius.full)
                                            .bg(t.colors.chart_network_stroke),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .text_color(t.colors.text_primary)
                                            .child(format!("Net: {}", speed_net_str)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .child(
                                        div()
                                            .w(t.scale.space_xs())
                                            .h(t.scale.space_xs())
                                            .rounded(t.radius.full)
                                            .bg(t.colors.chart_disk_stroke),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .text_color(t.colors.text_primary)
                                            .child(format!("Disk: {}", speed_disk_str)),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .h(t.scale.chart_height())
                    .w_full()
                    .child(
                        SpeedChartCanvas::new(samples)
                            .hover_index(self.hovered_sample)
                            .on_hover(move |sample_idx, _window, cx| {
                                page_entity.update(cx, |this, cx| {
                                    this.set_hovered_sample(sample_idx, cx);
                                });
                            }),
                    ),
            );
        page = page.child(chart_section);

        // Active Running Job Card
        if let Some(job) = &snapshot.running {
            let job_id = job.id.clone();
            let job_id_cancel = job.id.clone();
            let (progress, bytes_downloaded, total_bytes, speed_bps) =
                queue_read.live_stats_for(job);
            let remaining = total_bytes.saturating_sub(bytes_downloaded);
            let eta_str = format_eta(remaining, speed_bps);
            let pct = (progress * 100.0).clamp(0.0, 100.0);
            let icon_path = library_read.icon_for_install(&job.install_id);

            let running_card = div()
                .id("downloads_running_card")
                .p(t.scale.space_md())
                .rounded(t.radius.lg)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_focus)
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_md())
                        .child(render_job_identity(
                            icon_path,
                            job.title.clone(),
                            format!(
                                "Downloading • {} / {} • ETA: {}",
                                format_bytes(bytes_downloaded),
                                format_bytes(total_bytes),
                                eta_str
                            ),
                            t.colors.text_secondary,
                            true,
                            &t,
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .child(
                                    Button::secondary("Pause").on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.dispatch_command(
                                                QueueCommand::Pause(job_id.clone()),
                                                cx,
                                            );
                                        }),
                                    ),
                                )
                                .child(
                                    Button::new("Cancel").tone(ButtonTone::Danger).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.dispatch_command(
                                                QueueCommand::Cancel(job_id_cancel.clone()),
                                                cx,
                                            );
                                        }),
                                    ),
                                ),
                        ),
                )
                // Progress Bar Track
                .child(
                    div()
                        .h(t.scale.hud_progress_bar_height())
                        .w_full()
                        .rounded(t.radius.full)
                        .bg(t.colors.bg_input)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(progress.clamp(0.0, 1.0)))
                                .bg(t.colors.accent_primary),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(format!("{:.1}% completed", pct))
                        .child(format!("Speed: {}", format_speed(speed_bps))),
                );

            page = page.child(running_card);
        }

        // Queued List Section
        let queued = &snapshot.queued;
        if !queued.is_empty() {
            let mut queued_section = div()
                .id("downloads_queued_section")
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(
                    div()
                        .text_size(t.typography.body())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(format!("Queued ({})", queued.len())),
                );

            for (idx, job) in queued.iter().enumerate() {
                let job_id_prioritize = job.id.clone();
                let job_id_pause = job.id.clone();
                let job_id_cancel = job.id.clone();
                let is_first = idx == 0;
                let is_last = idx + 1 == queued.len();
                let icon_path = library_read.icon_for_install(&job.install_id);

                let queued_clone_up = queued.clone();
                let queued_clone_down = queued.clone();

                let mut row = div()
                    .id(ElementId::NamedInteger("queued_row".into(), idx as u64))
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(render_job_identity(
                        icon_path,
                        job.title.clone(),
                        format!("Queued • Size: {}", format_bytes(job.total_bytes)),
                        t.colors.text_secondary,
                        false,
                        &t,
                    ));

                let controls = div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(
                        Button::new("↑")
                            .tone(ButtonTone::Ghost)
                            .disabled(is_first)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let new_order = move_job_up(&queued_clone_up, idx);
                                this.dispatch_command(QueueCommand::Reorder(new_order), cx);
                            })),
                    )
                    .child(
                        Button::new("↓")
                            .tone(ButtonTone::Ghost)
                            .disabled(is_last)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let new_order = move_job_down(&queued_clone_down, idx);
                                this.dispatch_command(QueueCommand::Reorder(new_order), cx);
                            })),
                    )
                    .child(
                        Button::secondary("Prioritize").on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.dispatch_command(
                                    QueueCommand::Prioritize(job_id_prioritize.clone()),
                                    cx,
                                );
                            },
                        )),
                    )
                    .child(
                        Button::secondary("Pause").on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.dispatch_command(
                                    QueueCommand::Pause(job_id_pause.clone()),
                                    cx,
                                );
                            },
                        )),
                    )
                    .child(
                        Button::new("Cancel").tone(ButtonTone::Danger).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.dispatch_command(
                                    QueueCommand::Cancel(job_id_cancel.clone()),
                                    cx,
                                );
                            },
                        )),
                    );

                row = row.child(controls);
                queued_section = queued_section.child(row);
            }

            page = page.child(queued_section);
        }

        // Paused Jobs Section
        let paused = &snapshot.paused_jobs;
        if !paused.is_empty() {
            let mut paused_section = div()
                .id("downloads_paused_section")
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(
                    div()
                        .text_size(t.typography.body())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_primary)
                        .child(format!("Paused ({})", paused.len())),
                );

            for (idx, job) in paused.iter().enumerate() {
                let job_id_resume = job.id.clone();
                let job_id_cancel = job.id.clone();
                let icon_path = library_read.icon_for_install(&job.install_id);

                let row = div()
                    .id(ElementId::NamedInteger("paused_row".into(), idx as u64))
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(render_job_identity(
                        icon_path,
                        job.title.clone(),
                        format!("Paused • Progress: {:.0}%", job.progress * 100.0),
                        t.colors.action_pause,
                        false,
                        &t,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                Button::primary("Resume").on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.dispatch_command(
                                            QueueCommand::Resume(job_id_resume.clone()),
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(
                                Button::new("Cancel").tone(ButtonTone::Danger).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.dispatch_command(
                                            QueueCommand::Cancel(job_id_cancel.clone()),
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    );

                paused_section = paused_section.child(row);
            }

            page = page.child(paused_section);
        }

        // Completed Jobs Section
        let completed = &snapshot.completed;
        if !completed.is_empty() {
            let mut completed_section = div()
                .id("downloads_completed_section")
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(t.typography.body())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(format!("Completed ({})", completed.len())),
                        )
                        .child(
                            Button::new("Clear History")
                                .tone(ButtonTone::Ghost)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dispatch_command(QueueCommand::ClearCompleted, cx);
                                })),
                        ),
                );

            for (idx, job) in completed.iter().enumerate() {
                let job_id_remove = job.id.clone();
                let icon_path = library_read.icon_for_install(&job.install_id);

                let row = div()
                    .id(ElementId::NamedInteger("completed_row".into(), idx as u64))
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(render_job_identity(
                        icon_path,
                        job.title.clone(),
                        format!("Completed • Size: {}", format_bytes(job.total_bytes)),
                        t.colors.text_secondary,
                        false,
                        &t,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.success)
                                    .child("Finished ✓"),
                            )
                            .child(
                                Button::new("Remove")
                                    .tone(ButtonTone::Ghost)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dispatch_command(
                                            QueueCommand::RemoveCompleted(job_id_remove.clone()),
                                            cx,
                                        );
                                    })),
                            ),
                    );

                completed_section = completed_section.child(row);
            }

            page = page.child(completed_section);
        }

        // Clean Empty Queue State
        if snapshot.running.is_none() && queued.is_empty() && paused.is_empty() && completed.is_empty() {
            let empty_state = div()
                .id("downloads_empty_state")
                .p(t.scale.space_xxl())
                .rounded(t.radius.lg)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_subtle)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .text_size(t.typography.title())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.colors.text_primary)
                        .child("No Active Downloads"),
                )
                .child(
                    div()
                        .text_size(t.typography.body())
                        .text_color(t.colors.text_secondary)
                        .child("Your download and installation queue is currently empty."),
                )
                .child(
                    Button::secondary("Browse Library").on_click(cx.listener(
                        |this, _, _, cx| {
                            NavigationEntity::update_and_notify(&this.navigation, cx, |nav| {
                                nav.navigate_to(Route::Home);
                            });
                        },
                    )),
                );

            page = page.child(empty_state);
        }

        page
    }
}
