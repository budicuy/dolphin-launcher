//! Shared Downloads & Throughput Metrics panel for the Global HUD Downloads drawer.

use std::rc::Rc;
use std::sync::Arc;

use dolphin_app_state::{
    LibraryState, format_bytes, format_eta, format_speed, format_speed_bps, move_job_down,
    move_job_up,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::{
    ActiveLocale, Button, ButtonSize, ButtonTone, DesignTokens, LocaleExt, SpeedChartCanvas,
    ThemeExt,
};
use dolphin_domain::{JobId, QueueCommand, QueueJob, TelemetrySample};
use dolphin_gamepad::GamepadCommand;
use gpui::{
    App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, svg,
};

use crate::entities::{LibraryEntity, QueueUiEntity, SessionEntity};
use crate::gamepad::{
    FocusBoundsMap, SpatialNavResult, focus_glow_shadow, navigate_spatial_2d,
    new_focus_bounds_map, record_focus_bounds, scroll_handle_by_gamepad, scroll_rect_into_view,
    should_show_focus_ring,
};

/// Focusable control target within [`DownloadsPanel`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DownloadsFocusTarget {
    PauseRunning(JobId),
    CancelRunning(JobId),
    MoveUpQueued(JobId),
    MoveDownQueued(JobId),
    StartNowQueued(JobId),
    PauseQueued(JobId),
    CancelQueued(JobId),
    ResumePaused(JobId),
    CancelPaused(JobId),
    ClearCompleted,
    RemoveCompleted(JobId),
}

/// Shared Downloads panel rendering live Net/Disk throughput charts and queue controls.
pub struct DownloadsPanel {
    backend: Arc<dyn LauncherBackend>,
    queue: Entity<QueueUiEntity>,
    library: Entity<LibraryEntity>,
    session: Entity<SessionEntity>,
    focused_target: Option<DownloadsFocusTarget>,
    focus_bounds: FocusBoundsMap<DownloadsFocusTarget>,
    scroll_handle: ScrollHandle,
    pending_scroll_to_focus: bool,
    pending_queue_cmd: bool,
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
            focused_target: None,
            focus_bounds: new_focus_bounds_map(),
            scroll_handle: ScrollHandle::new(),
            pending_scroll_to_focus: false,
            pending_queue_cmd: false,
        }
    }

    /// Returns the `ScrollHandle` attached to the downloads drawer scroll container.
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    /// Resets the gamepad focus target when switching away from this panel.
    pub fn reset_gamepad_focus(&mut self) {
        self.focused_target = None;
        self.pending_scroll_to_focus = false;
    }

    /// Returns all currently interactive queue control targets grouped into 2D visual rows.
    pub fn focus_rows(&self, cx: &App) -> Vec<Vec<DownloadsFocusTarget>> {
        let q = &self.queue.read(cx).snapshot;
        let mut rows = Vec::new();
        if let Some(running) = q.running.as_ref() {
            rows.push(vec![
                DownloadsFocusTarget::PauseRunning(running.id.clone()),
                DownloadsFocusTarget::CancelRunning(running.id.clone()),
            ]);
        }
        let queued = &q.queued;
        for (idx, job) in queued.iter().enumerate() {
            let mut row = Vec::new();
            if idx > 0 {
                row.push(DownloadsFocusTarget::MoveUpQueued(job.id.clone()));
            }
            if idx + 1 < queued.len() {
                row.push(DownloadsFocusTarget::MoveDownQueued(job.id.clone()));
            }
            row.push(DownloadsFocusTarget::StartNowQueued(job.id.clone()));
            row.push(DownloadsFocusTarget::PauseQueued(job.id.clone()));
            row.push(DownloadsFocusTarget::CancelQueued(job.id.clone()));
            rows.push(row);
        }
        for job in &q.paused_jobs {
            rows.push(vec![
                DownloadsFocusTarget::ResumePaused(job.id.clone()),
                DownloadsFocusTarget::CancelPaused(job.id.clone()),
            ]);
        }
        let completed = &q.completed;
        if !completed.is_empty() {
            rows.push(vec![DownloadsFocusTarget::ClearCompleted]);
            for job in completed.iter() {
                rows.push(vec![DownloadsFocusTarget::RemoveCompleted(job.id.clone())]);
            }
        }
        rows
    }

    /// Returns all currently interactive queue control targets in visual order.
    pub fn focus_targets(&self, cx: &App) -> Vec<DownloadsFocusTarget> {
        self.focus_rows(cx).into_iter().flatten().collect()
    }

    fn ensure_focused_visible(&mut self, target: &DownloadsFocusTarget, cx: &App) -> bool {
        let bounds_map = self.focus_bounds.borrow();
        let Some(rect) = bounds_map.get(target) else {
            return false;
        };
        let rows = self.focus_rows(cx);
        let is_first_row = rows.first().is_some_and(|r| r.contains(target));
        let is_last_row = rows.last().is_some_and(|r| r.contains(target));
        if scroll_rect_into_view(&self.scroll_handle, *rect, is_first_row, is_last_row, 28.0) {
            self.pending_scroll_to_focus = false;
            true
        } else {
            false
        }
    }

    /// Handles gamepad navigation, scroll, and confirmation for queue controls.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.handle_gamepad_command_with_outcome(cmd, window, cx)
            .is_handled()
    }

    /// Handles gamepad navigation, distinguishing boundary no-ops from focus movement.
    pub fn handle_gamepad_command_with_outcome(
        &mut self,
        cmd: GamepadCommand,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::PanelNavOutcome {
        match cmd {
            GamepadCommand::ScrollY(delta) => {
                let step = cx.global::<DesignTokens>().scale.gamepad_scroll_step();
                scroll_handle_by_gamepad(&self.scroll_handle, delta, step);
                cx.notify();
                crate::PanelNavOutcome::ConsumedSilent
            }
            GamepadCommand::Navigate(dir) => {
                let rows = self.focus_rows(cx);
                if rows.is_empty() {
                    self.focused_target = None;
                    return crate::PanelNavOutcome::Ignored;
                }
                let nav_result = navigate_spatial_2d(
                    self.focused_target.as_ref(),
                    &rows,
                    &self.focus_bounds.borrow(),
                    dir,
                );
                match nav_result {
                    SpatialNavResult::Moved(next) => {
                        self.focused_target = Some(next.clone());
                        self.pending_scroll_to_focus = true;
                        let _ = self.ensure_focused_visible(&next, cx);
                        cx.notify();
                        crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                    }
                    SpatialNavResult::Boundary(_) | SpatialNavResult::Stayed => {
                        crate::PanelNavOutcome::ConsumedSilent
                    }
                }
            }
            GamepadCommand::Confirm => {
                let targets = self.focus_targets(cx);
                if targets.is_empty() {
                    self.focused_target = None;
                    return crate::PanelNavOutcome::Ignored;
                }
                let target = self
                    .focused_target
                    .as_ref()
                    .filter(|t| targets.contains(t))
                    .cloned()
                    .unwrap_or_else(|| targets[0].clone());
                self.focused_target = Some(target.clone());
                self.activate_focus_target(target, cx);
                cx.notify();
                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Confirm)
            }
            _ => crate::PanelNavOutcome::Ignored,
        }
    }

    fn activate_focus_target(&mut self, target: DownloadsFocusTarget, cx: &mut Context<Self>) {
        match target {
            DownloadsFocusTarget::PauseRunning(id) | DownloadsFocusTarget::PauseQueued(id) => {
                self.send_queue_command(QueueCommand::Pause(id), cx);
            }
            DownloadsFocusTarget::CancelRunning(id)
            | DownloadsFocusTarget::CancelQueued(id)
            | DownloadsFocusTarget::CancelPaused(id) => {
                self.send_queue_command(QueueCommand::Cancel(id), cx);
            }
            DownloadsFocusTarget::MoveUpQueued(id) => {
                let queued = &self.queue.read(cx).snapshot.queued;
                if let Some(pos) = queued.iter().position(|j| j.id == id) {
                    let next_ids = move_job_up(queued, pos);
                    self.send_queue_command(QueueCommand::Reorder(next_ids), cx);
                }
            }
            DownloadsFocusTarget::MoveDownQueued(id) => {
                let queued = &self.queue.read(cx).snapshot.queued;
                if let Some(pos) = queued.iter().position(|j| j.id == id) {
                    let next_ids = move_job_down(queued, pos);
                    self.send_queue_command(QueueCommand::Reorder(next_ids), cx);
                }
            }
            DownloadsFocusTarget::StartNowQueued(id) => {
                self.send_queue_command(QueueCommand::Prioritize(id), cx);
            }
            DownloadsFocusTarget::ResumePaused(id) => {
                self.send_queue_command(QueueCommand::Resume(id), cx);
            }
            DownloadsFocusTarget::ClearCompleted => {
                self.send_queue_command(QueueCommand::ClearCompleted, cx);
            }
            DownloadsFocusTarget::RemoveCompleted(id) => {
                self.remove_completed_job(id, cx);
            }
        }
    }

    fn active_focus_target(&self, cx: &App) -> Option<DownloadsFocusTarget> {
        if !should_show_focus_ring(cx) {
            return None;
        }
        self.focused_target.clone()
    }

    fn focus_ring(
        &self,
        id: impl Into<ElementId>,
        target: DownloadsFocusTarget,
        el: impl IntoElement,
        focused: bool,
        t: &DesignTokens,
    ) -> gpui::AnyElement {
        let map = Rc::clone(&self.focus_bounds);
        let mut wrap = div()
            .id(id)
            .rounded(t.radius.sm)
            .border_2()
            .border_color(if focused {
                t.colors.border_focus
            } else {
                t.colors.transparent
            });
        if focused {
            wrap = wrap.bg(t.colors.bg_surface).shadow(focus_glow_shadow(t));
        }
        wrap.on_prepaint(move |info, _, _| {
            record_focus_bounds(&map, target.clone(), info.bounds);
        })
        .child(el)
        .into_any_element()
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
        if self.pending_scroll_to_focus {
            if let Some(target) = self.focused_target.clone() {
                let _ = self.ensure_focused_visible(&target, cx);
            } else {
                self.pending_scroll_to_focus = false;
            }
        }
        let t = *cx.tokens();
        self.focus_bounds.borrow_mut().clear();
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

        for (idx, (job, phase, progress, bytes, total, speed)) in live_running.into_iter().enumerate() {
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
                                    .child({
                                        let pause_target =
                                            DownloadsFocusTarget::PauseRunning(pause_id.clone());
                                        let pause_focused = self.active_focus_target(cx).as_ref()
                                            == Some(&pause_target);
                                        self.focus_ring(
                                            ("focus_dl_pause_running", idx),
                                            pause_target,
                                            Button::new(cx.tr("common.pause"))
                                                .id(("global_dl_pause_running", idx))
                                                .tone(ButtonTone::Secondary)
                                                .size(ButtonSize::Sm)
                                                .disabled(self.pending_queue_cmd)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.send_queue_command(
                                                        QueueCommand::Pause(pause_id.clone()),
                                                        cx,
                                                    );
                                                })),
                                            pause_focused,
                                            &t,
                                        )
                                    })
                                    .child(self.focus_ring(
                                        ("focus_dl_cancel_running", idx),
                                        DownloadsFocusTarget::CancelRunning(job.id.clone()),
                                        Button::new(cx.tr("common.cancel"))
                                            .id(("global_dl_cancel_running", idx))
                                            .tone(ButtonTone::Danger)
                                            .size(ButtonSize::Sm)
                                            .disabled(self.pending_queue_cmd)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.send_queue_command(
                                                    QueueCommand::Cancel(cancel_id.clone()),
                                                    cx,
                                                );
                                            })),
                                        self.active_focus_target(cx).as_ref()
                                            == Some(&DownloadsFocusTarget::CancelRunning(
                                                job.id.clone(),
                                            )),
                                        &t,
                                    )),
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
                                .child(self.focus_ring(
                                    ("focus_dl_resume", idx),
                                    DownloadsFocusTarget::ResumePaused(job.id.clone()),
                                    Button::new(cx.tr("common.resume"))
                                        .id(("global_dl_resume", idx))
                                        .tone(ButtonTone::Primary)
                                        .size(ButtonSize::Sm)
                                        .disabled(self.pending_queue_cmd)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.send_queue_command(
                                                QueueCommand::Resume(resume_id.clone()),
                                                cx,
                                            );
                                        })),
                                    self.active_focus_target(cx).as_ref()
                                        == Some(&DownloadsFocusTarget::ResumePaused(
                                            job.id.clone(),
                                        )),
                                    &t,
                                ))
                                .child(self.focus_ring(
                                    ("focus_dl_cancel_paused", idx),
                                    DownloadsFocusTarget::CancelPaused(job.id.clone()),
                                    Button::new(cx.tr("common.cancel"))
                                        .id(("global_dl_cancel_paused", idx))
                                        .tone(ButtonTone::Danger)
                                        .size(ButtonSize::Sm)
                                        .disabled(self.pending_queue_cmd)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.send_queue_command(
                                                QueueCommand::Cancel(cancel_id.clone()),
                                                cx,
                                            );
                                        })),
                                    self.active_focus_target(cx).as_ref()
                                        == Some(&DownloadsFocusTarget::CancelPaused(
                                            job.id.clone(),
                                        )),
                                    &t,
                                )),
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
                        .child(self.focus_ring(
                            "focus_dl_clear_history",
                            DownloadsFocusTarget::ClearCompleted,
                            Button::new(cx.tr("drawers.downloads_clear_history"))
                                .id("global_dl_clear_history")
                                .tone(ButtonTone::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.send_queue_command(QueueCommand::ClearCompleted, cx);
                                })),
                            self.active_focus_target(cx).as_ref()
                                == Some(&DownloadsFocusTarget::ClearCompleted),
                            &t,
                        )),
                );
            for (idx, job) in snap.completed.iter().enumerate() {
                let remove_id = job.id.clone();
                let remove_target = DownloadsFocusTarget::RemoveCompleted(job.id.clone());
                let remove_focused = self.active_focus_target(cx).as_ref() == Some(&remove_target);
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
                        .child(self.focus_ring(
                            ("focus_dl_remove_done", idx),
                            remove_target,
                            Button::new(cx.tr("common.remove"))
                                .id(("global_dl_remove_done", idx))
                                .tone(ButtonTone::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_completed_job(remove_id.clone(), cx);
                                })),
                            remove_focused,
                            &t,
                        )),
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

        root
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

        let active_target = self.active_focus_target(cx);
        let focus_box = |id: (&'static str, usize), target: DownloadsFocusTarget, btn: Button| {
            let focused = active_target.as_ref() == Some(&target);
            self.focus_ring(id, target, btn, focused, t)
        };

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
                    .child(focus_box(
                        ("focus_dl_up", idx),
                        DownloadsFocusTarget::MoveUpQueued(job.id.clone()),
                        Button::new("↑")
                            .id(("global_dl_up", idx))
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .disabled(!can_up || self.pending_queue_cmd)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(QueueCommand::Reorder(up_ids.clone()), cx);
                            })),
                    ))
                    .child(focus_box(
                        ("focus_dl_down", idx),
                        DownloadsFocusTarget::MoveDownQueued(job.id.clone()),
                        Button::new("↓")
                            .id(("global_dl_down", idx))
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .disabled(!can_down || self.pending_queue_cmd)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(
                                    QueueCommand::Reorder(down_ids.clone()),
                                    cx,
                                );
                            })),
                    ))
                    .child(focus_box(
                        ("focus_dl_prio", idx),
                        DownloadsFocusTarget::StartNowQueued(job.id.clone()),
                        Button::new(cx.tr("drawers.downloads_start_now"))
                            .id(("global_dl_prio", idx))
                            .tone(ButtonTone::Primary)
                            .size(ButtonSize::Sm)
                            .disabled(self.pending_queue_cmd)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(
                                    QueueCommand::Prioritize(prio_id.clone()),
                                    cx,
                                );
                            })),
                    ))
                    .child(focus_box(
                        ("focus_dl_pause_q", idx),
                        DownloadsFocusTarget::PauseQueued(job.id.clone()),
                        Button::new(cx.tr("common.pause"))
                            .id(("global_dl_pause_q", idx))
                            .tone(ButtonTone::Ghost)
                            .size(ButtonSize::Sm)
                            .disabled(self.pending_queue_cmd)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(QueueCommand::Pause(pause_id.clone()), cx);
                            })),
                    ))
                    .child(focus_box(
                        ("focus_dl_cancel_q", idx),
                        DownloadsFocusTarget::CancelQueued(job.id.clone()),
                        Button::new(cx.tr("common.cancel"))
                            .id(("global_dl_cancel_q", idx))
                            .tone(ButtonTone::Danger)
                            .size(ButtonSize::Sm)
                            .disabled(self.pending_queue_cmd)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send_queue_command(
                                    QueueCommand::Cancel(cancel_id.clone()),
                                    cx,
                                );
                            })),
                    )),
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
    use dolphin_gamepad::Direction;
    use std::collections::HashMap;

    #[test]
    fn downloads_spatial_2d_navigates_across_running_queued_paused_and_completed_rows() {
        let rows = vec![
            vec![
                DownloadsFocusTarget::PauseRunning("run-1".into()),
                DownloadsFocusTarget::CancelRunning("run-1".into()),
            ],
            vec![
                DownloadsFocusTarget::MoveDownQueued("q-1".into()),
                DownloadsFocusTarget::StartNowQueued("q-1".into()),
                DownloadsFocusTarget::PauseQueued("q-1".into()),
                DownloadsFocusTarget::CancelQueued("q-1".into()),
            ],
            vec![
                DownloadsFocusTarget::ResumePaused("p-1".into()),
                DownloadsFocusTarget::CancelPaused("p-1".into()),
            ],
            vec![DownloadsFocusTarget::ClearCompleted],
            vec![DownloadsFocusTarget::RemoveCompleted("c-1".into())],
        ];
        let empty = HashMap::new();

        // Horizontal navigation within running row
        assert_eq!(
            navigate_spatial_2d(
                Some(&DownloadsFocusTarget::PauseRunning("run-1".into())),
                &rows,
                &empty,
                Direction::Right,
            ),
            SpatialNavResult::Moved(DownloadsFocusTarget::CancelRunning("run-1".into()))
        );

        // Vertical navigation down from CancelRunning -> queued row (not PauseRunning)
        let down_res = navigate_spatial_2d(
            Some(&DownloadsFocusTarget::CancelRunning("run-1".into())),
            &rows,
            &empty,
            Direction::Down,
        );
        assert!(matches!(
            down_res,
            SpatialNavResult::Moved(
                DownloadsFocusTarget::PauseQueued(_) | DownloadsFocusTarget::CancelQueued(_)
            )
        ));

        // Vertical navigation from ResumePaused -> ClearCompleted -> RemoveCompleted
        assert_eq!(
            navigate_spatial_2d(
                Some(&DownloadsFocusTarget::ResumePaused("p-1".into())),
                &rows,
                &empty,
                Direction::Down,
            ),
            SpatialNavResult::Moved(DownloadsFocusTarget::ClearCompleted)
        );
        assert_eq!(
            navigate_spatial_2d(
                Some(&DownloadsFocusTarget::ClearCompleted),
                &rows,
                &empty,
                Direction::Down,
            ),
            SpatialNavResult::Moved(DownloadsFocusTarget::RemoveCompleted("c-1".into()))
        );
    }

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
}
