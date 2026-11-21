//! Pure Dynamic Island state machine, morph curves, download peek tracking,
//! and active progress badge calculations.

use std::collections::HashSet;

use hyperx_app_state::{QueueState, RunnersState};

use crate::tabs::IslandMenuTab;

/// Active visual state of the Dynamic Island HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IslandMode {
    #[default]
    IdlePill,
    DownloadPeek,
    ActiveToasts,
    HistoryExpanded,
    ProfileExpanded,
    MenuExpanded(IslandMenuTab),
}

/// Active expanded panel inside the Dynamic Island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpandedPanel {
    History,
    Profile,
    Menu(IslandMenuTab),
}

/// Target of a temporary 2-second download peek expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadPeekTarget {
    GameJob(String),
    Runner(String),
}

/// Display metadata for the active download peek pill.
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadPeekInfo {
    pub title: String,
    pub progress: f32,
    pub icon_path: &'static str,
    pub target_tab: IslandMenuTab,
}

/// Normalized animation curve values `[0.0, 1.0]` for the 2-phase island morph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IslandMorphProgress {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub avatar: f32,
    pub body_fade: f32,
}

/// Result produced when synchronizing mode and morph epoch transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeTransitionResult {
    pub mode_changed: bool,
    pub morph_replayed: bool,
    pub new_mode: IslandMode,
}

/// Formats badge count strings, capping values above 99 to `"99+"`.
pub fn format_badge_count(count: usize) -> String {
    if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    }
}

/// Returns `true` when the inline short date should be visible (any non-idle mode).
pub fn inline_date_visible(mode: IslandMode) -> bool {
    mode != IslandMode::IdlePill
}

/// Computes `(active_count, average_progress)` for active/queued game downloads.
pub fn active_game_download_stats(queue: &QueueState) -> Option<(usize, f32)> {
    let running_count = if !queue.snapshot.active_jobs.is_empty() {
        queue.snapshot.active_jobs.len()
    } else {
        usize::from(queue.snapshot.running.is_some())
    };
    let active_count = running_count + queue.snapshot.queued.len();
    if active_count == 0 {
        return None;
    }
    let progress = if !queue.snapshot.active_jobs.is_empty() {
        let sum: f32 = queue
            .snapshot
            .active_jobs
            .iter()
            .map(|j| queue.live_progress_for(&j.id, j.progress).clamp(0.0, 1.0))
            .sum();
        (sum / queue.snapshot.active_jobs.len() as f32).clamp(0.0, 1.0)
    } else {
        queue
            .snapshot
            .running
            .as_ref()
            .map(|j| queue.live_progress_for(&j.id, j.progress))
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    };
    Some((active_count, progress))
}

/// Computes `(active_count, average_progress)` for actively downloading runners.
pub fn active_runner_download_stats(runners: &RunnersState) -> Option<(usize, f32)> {
    let mut active_count = 0usize;
    let mut progress_sum = 0.0f32;
    for group in &runners.runner_groups {
        for ver in &group.versions {
            if ver.downloading && !ver.installed {
                active_count += 1;
                progress_sum += ver.progress.clamp(0.0, 1.0);
            }
        }
    }
    if active_count == 0 {
        return None;
    }
    Some((active_count, (progress_sum / active_count as f32).clamp(0.0, 1.0)))
}

/// Combines game and runner download badge stats into a single unified download badge.
pub fn combine_download_badges(
    game: Option<(usize, f32)>,
    runner: Option<(usize, f32)>,
) -> Option<(usize, f32)> {
    match (game, runner) {
        (Some((gc, gp)), Some((rc, rp))) => {
            let total = gc + rc;
            if total == 0 {
                None
            } else {
                let avg = ((gp * gc as f32 + rp * rc as f32) / total as f32).clamp(0.0, 1.0);
                Some((total, avg))
            }
        }
        (Some(g), None) => Some(g),
        (None, Some(r)) => Some(r),
        (None, None) => None,
    }
}

/// Resolves display title, clamped progress, icon path, and destination tab for `target`.
pub fn compute_download_peek_info(
    target: &DownloadPeekTarget,
    queue: Option<&QueueState>,
    runners: Option<&RunnersState>,
) -> Option<DownloadPeekInfo> {
    match target {
        DownloadPeekTarget::GameJob(target_id) => {
            let q = queue?;
            let job = q
                .snapshot
                .active_jobs
                .iter()
                .chain(q.snapshot.running.iter())
                .chain(q.snapshot.queued.iter())
                .find(|j| &j.id == target_id)
                .or(q.snapshot.running.as_ref())?;
            let progress = q.live_progress_for(&job.id, job.progress).clamp(0.0, 1.0);
            Some(DownloadPeekInfo {
                title: job.title.clone(),
                progress,
                icon_path: "icons/download.svg",
                target_tab: IslandMenuTab::Downloads,
            })
        }
        DownloadPeekTarget::Runner(version) => {
            let r = runners?;
            let ver = r
                .runner_groups
                .iter()
                .flat_map(|g| g.versions.iter())
                .find(|v| &v.version == version && v.downloading && !v.installed)?;
            Some(DownloadPeekInfo {
                title: ver.version.clone(),
                progress: ver.progress.clamp(0.0, 1.0),
                icon_path: "icons/cpu.svg",
                target_tab: IslandMenuTab::Runners,
            })
        }
    }
}

/// Cubic ease-out mapped over normalized sub-window `[start, end]`.
pub fn phase_progress_ease_out(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return 1.0;
    }
    let u = ((t - start) / (end - start)).clamp(0.0, 1.0);
    let inv = 1.0 - u;
    1.0 - inv * inv * inv
}

/// Cubic ease-in-out mapped over normalized sub-window `[start, end]`.
pub fn phase_progress_ease_in_out(t: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return 1.0;
    }
    let u = ((t - start) / (end - start)).clamp(0.0, 1.0);
    if u < 0.5 {
        4.0 * u * u * u
    } else {
        1.0 - (-2.0 * u + 2.0).powi(3) / 2.0
    }
}

/// Computes staggered morph progress curves between `prev_mode` and `mode` at `delta`.
pub fn morph_progress(prev_mode: IslandMode, mode: IslandMode, delta: f32) -> IslandMorphProgress {
    if prev_mode == IslandMode::IdlePill && mode != IslandMode::IdlePill {
        // Widen horizontally left & right first, then expand downward and reveal content cleanly.
        IslandMorphProgress {
            width: phase_progress_ease_in_out(delta, 0.00, 0.50),
            height: phase_progress_ease_out(delta, 0.44, 1.00),
            radius: phase_progress_ease_in_out(delta, 0.12, 0.72),
            avatar: phase_progress_ease_out(delta, 0.44, 0.96),
            body_fade: phase_progress_ease_out(delta, 0.48, 0.96),
        }
    } else if prev_mode != IslandMode::IdlePill && mode == IslandMode::IdlePill {
        // Pull vertical/avatar upward smoothly first, then draw horizontal edges back to center pill.
        IslandMorphProgress {
            width: phase_progress_ease_in_out(delta, 0.40, 1.00),
            height: phase_progress_ease_in_out(delta, 0.00, 0.56),
            radius: phase_progress_ease_in_out(delta, 0.35, 0.95),
            avatar: phase_progress_ease_in_out(delta, 0.00, 0.48),
            body_fade: 1.0,
        }
    } else {
        // Glide calmly between expanded panels without collapsing through idle pill height.
        IslandMorphProgress {
            width: phase_progress_ease_in_out(delta, 0.00, 0.72),
            height: phase_progress_ease_in_out(delta, 0.04, 0.92),
            radius: 1.0,
            avatar: phase_progress_ease_in_out(delta, 0.05, 0.85),
            body_fade: phase_progress_ease_out(delta, 0.00, 0.75),
        }
    }
}

/// Headless state machine for Dynamic Island mode, morph epoch, menu tab epoch, and download peek.
#[derive(Debug, Clone, PartialEq)]
pub struct IslandMorphController {
    expanded_panel: Option<ExpandedPanel>,
    last_menu_tab: IslandMenuTab,
    prev_mode: IslandMode,
    last_mode: IslandMode,
    prev_shell_width_px: f32,
    prev_shell_height_px: f32,
    mode_epoch: u64,
    menu_tab_epoch: u64,
    known_download_job_ids: HashSet<String>,
    known_runner_downloads: HashSet<String>,
    download_peek_target: Option<DownloadPeekTarget>,
}

impl Default for IslandMorphController {
    fn default() -> Self {
        Self::new(0.0, 0.0)
    }
}

impl IslandMorphController {
    /// Creates a new controller initialized in [`IslandMode::IdlePill`] with the given shell dimensions.
    pub fn new(idle_width_px: f32, pill_height_px: f32) -> Self {
        Self {
            expanded_panel: None,
            last_menu_tab: IslandMenuTab::Downloads,
            prev_mode: IslandMode::IdlePill,
            last_mode: IslandMode::IdlePill,
            prev_shell_width_px: idle_width_px,
            prev_shell_height_px: pill_height_px,
            mode_epoch: 0,
            menu_tab_epoch: 0,
            known_download_job_ids: HashSet::new(),
            known_runner_downloads: HashSet::new(),
            download_peek_target: None,
        }
    }

    pub fn expanded_panel(&self) -> Option<ExpandedPanel> {
        self.expanded_panel
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded_panel.is_some()
    }

    pub fn last_menu_tab(&self) -> IslandMenuTab {
        self.last_menu_tab
    }

    pub fn prev_mode(&self) -> IslandMode {
        self.prev_mode
    }

    pub fn last_mode(&self) -> IslandMode {
        self.last_mode
    }

    pub fn prev_shell_width_px(&self) -> f32 {
        self.prev_shell_width_px
    }

    pub fn prev_shell_height_px(&self) -> f32 {
        self.prev_shell_height_px
    }

    pub fn mode_epoch(&self) -> u64 {
        self.mode_epoch
    }

    pub fn menu_tab_epoch(&self) -> u64 {
        self.menu_tab_epoch
    }

    pub fn download_peek_target(&self) -> Option<&DownloadPeekTarget> {
        self.download_peek_target.as_ref()
    }

    /// Computes active [`IslandMode`] from panel focus, toast presence, and download peek state.
    pub fn mode(&self, has_active_toasts: bool) -> IslandMode {
        match self.expanded_panel {
            Some(ExpandedPanel::History) => IslandMode::HistoryExpanded,
            Some(ExpandedPanel::Profile) => IslandMode::ProfileExpanded,
            Some(ExpandedPanel::Menu(tab)) => IslandMode::MenuExpanded(tab),
            None => {
                if has_active_toasts {
                    IslandMode::ActiveToasts
                } else if self.download_peek_target.is_some() {
                    IslandMode::DownloadPeek
                } else {
                    IslandMode::IdlePill
                }
            }
        }
    }

    /// Seeds known download IDs so pre-existing downloads on startup do not trigger a peek.
    pub fn seed_known_downloads(
        &mut self,
        queue: Option<&QueueState>,
        runners: Option<&RunnersState>,
    ) {
        if let Some(q) = queue {
            self.known_download_job_ids = collect_queue_job_ids(q);
        }
        if let Some(r) = runners {
            self.known_runner_downloads = collect_downloading_runners(r);
        }
    }

    /// Synchronizes active downloads and returns `Some(target)` if a new download peek started.
    pub fn sync_download_peek(
        &mut self,
        queue: Option<&QueueState>,
        runners: Option<&RunnersState>,
        has_active_toasts: bool,
    ) -> Option<DownloadPeekTarget> {
        let mut new_target: Option<DownloadPeekTarget> = None;

        if let Some(q) = queue {
            let current_ids = collect_queue_job_ids(q);
            if let Some(new_job_id) = q
                .snapshot
                .active_jobs
                .iter()
                .chain(q.snapshot.running.iter())
                .chain(q.snapshot.queued.iter())
                .find(|job| !self.known_download_job_ids.contains(&job.id))
                .map(|job| job.id.clone())
            {
                new_target = Some(DownloadPeekTarget::GameJob(new_job_id));
            }
            self.known_download_job_ids = current_ids;

            if let Some(DownloadPeekTarget::GameJob(peek_id)) = self.download_peek_target.as_ref()
                && !self.known_download_job_ids.contains(peek_id)
            {
                self.clear_download_peek();
            }
        }

        if let Some(r) = runners {
            let current_runners = collect_downloading_runners(r);
            if new_target.is_none()
                && let Some(new_ver) = current_runners
                    .iter()
                    .find(|v| !self.known_runner_downloads.contains(*v))
                    .cloned()
            {
                new_target = Some(DownloadPeekTarget::Runner(new_ver));
            }
            self.known_runner_downloads = current_runners;

            if let Some(DownloadPeekTarget::Runner(peek_ver)) = self.download_peek_target.as_ref()
                && !self.known_runner_downloads.contains(peek_ver)
            {
                self.clear_download_peek();
            }
        }

        if let Some(target) = new_target
            && self.expanded_panel.is_none()
            && !has_active_toasts
        {
            self.download_peek_target = Some(target.clone());
            return Some(target);
        }
        None
    }

    pub fn clear_download_peek(&mut self) {
        self.download_peek_target = None;
    }

    pub fn dismiss_download_peek(&mut self) -> bool {
        if self.download_peek_target.is_some() {
            self.clear_download_peek();
            true
        } else {
            false
        }
    }

    pub fn expire_download_peek_if_matching(&mut self, target: &DownloadPeekTarget) -> bool {
        if self.download_peek_target.as_ref() == Some(target) {
            self.clear_download_peek();
            true
        } else {
            false
        }
    }

    /// Opens or toggles the History panel; returns `true` if now open.
    pub fn open_history(&mut self) -> bool {
        self.clear_download_peek();
        if self.expanded_panel == Some(ExpandedPanel::History) {
            self.expanded_panel = None;
            false
        } else {
            self.expanded_panel = Some(ExpandedPanel::History);
            true
        }
    }

    /// Opens or toggles the Profile panel; returns `true` if now open.
    pub fn open_profile(&mut self) -> bool {
        self.clear_download_peek();
        if self.expanded_panel == Some(ExpandedPanel::Profile) {
            self.expanded_panel = None;
            false
        } else {
            self.expanded_panel = Some(ExpandedPanel::Profile);
            true
        }
    }

    /// Opens or toggles the Menu hub (or switches directly to `tab`); returns `true` if now open.
    pub fn open_menu(&mut self, tab: Option<IslandMenuTab>) -> bool {
        self.clear_download_peek();
        match (self.expanded_panel, tab) {
            (Some(ExpandedPanel::Menu(_)), None) => {
                self.expanded_panel = None;
                false
            }
            (Some(ExpandedPanel::Menu(current)), Some(target)) if current == target => {
                self.expanded_panel = None;
                false
            }
            _ => {
                let target = tab.unwrap_or(self.last_menu_tab);
                self.last_menu_tab = target;
                self.expanded_panel = Some(ExpandedPanel::Menu(target));
                true
            }
        }
    }

    /// Selects a tab inside `MenuExpanded` without replaying `mode_epoch`.
    pub fn select_menu_tab(&mut self, tab: IslandMenuTab) {
        self.clear_download_peek();
        if self.last_menu_tab != tab {
            self.menu_tab_epoch = self.menu_tab_epoch.wrapping_add(1);
        }
        self.last_menu_tab = tab;
        self.expanded_panel = Some(ExpandedPanel::Menu(tab));
    }

    /// Collapses any expanded panel; returns `true` when an expanded panel was closed.
    pub fn collapse_if_expanded(&mut self) -> bool {
        self.clear_download_peek();
        self.expanded_panel.take().is_some()
    }

    /// Updates `prev_mode`, `last_mode`, `prev_shell_*`, and `mode_epoch` when transitioning.
    pub fn sync_mode_transition(
        &mut self,
        has_active_toasts: bool,
        measured_shell_size_px: Option<(f32, f32)>,
        fallback_shell_size_px: (f32, f32),
    ) -> ModeTransitionResult {
        let next_mode = self.mode(has_active_toasts);
        if next_mode == self.last_mode {
            return ModeTransitionResult {
                mode_changed: false,
                morph_replayed: false,
                new_mode: next_mode,
            };
        }

        let same_menu_family = matches!(
            (self.last_mode, next_mode),
            (IslandMode::MenuExpanded(_), IslandMode::MenuExpanded(_))
        );
        if same_menu_family {
            self.last_mode = next_mode;
            ModeTransitionResult {
                mode_changed: true,
                morph_replayed: false,
                new_mode: next_mode,
            }
        } else {
            let (prev_w, prev_h) = measured_shell_size_px.unwrap_or(fallback_shell_size_px);
            self.prev_mode = self.last_mode;
            self.prev_shell_width_px = prev_w;
            self.prev_shell_height_px = prev_h;
            self.last_mode = next_mode;
            self.mode_epoch = self.mode_epoch.wrapping_add(1);
            ModeTransitionResult {
                mode_changed: true,
                morph_replayed: true,
                new_mode: next_mode,
            }
        }
    }
}

fn collect_queue_job_ids(queue: &QueueState) -> HashSet<String> {
    queue
        .snapshot
        .active_jobs
        .iter()
        .chain(queue.snapshot.running.iter())
        .chain(queue.snapshot.queued.iter())
        .map(|job| job.id.clone())
        .collect()
}

fn collect_downloading_runners(runners: &RunnersState) -> HashSet<String> {
    runners
        .runner_groups
        .iter()
        .flat_map(|g| g.versions.iter())
        .filter(|v| v.downloading && !v.installed)
        .map(|v| v.version.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use hyperx_domain::{JobProgressSample, QueueJob, QueueSnapshot, RunnerGroup, RunnerVersion};

    use super::*;

    fn make_job(id: &str, title: &str, progress: f32) -> QueueJob {
        QueueJob {
            id: id.into(),
            install_id: id.into(),
            title: title.into(),
            progress,
            bytes_downloaded: 0,
            total_bytes: 100,
            speed_bps: 0,
        }
    }

    #[test]
    fn mode_resolution_and_panel_toggles_follow_priority_rules() {
        let mut ctrl = IslandMorphController::new(260.0, 40.0);
        assert_eq!(ctrl.mode(false), IslandMode::IdlePill);
        assert_eq!(ctrl.mode(true), IslandMode::ActiveToasts);
        assert!(!inline_date_visible(IslandMode::IdlePill));
        assert!(inline_date_visible(IslandMode::ActiveToasts));

        assert!(ctrl.open_profile());
        assert_eq!(ctrl.mode(true), IslandMode::ProfileExpanded);
        assert!(!ctrl.open_profile());
        assert_eq!(ctrl.mode(false), IslandMode::IdlePill);

        assert!(ctrl.open_history());
        assert_eq!(ctrl.mode(false), IslandMode::HistoryExpanded);
        assert!(ctrl.collapse_if_expanded());
        assert!(!ctrl.collapse_if_expanded());
        assert_eq!(ctrl.mode(false), IslandMode::IdlePill);
    }

    #[test]
    fn menu_tab_switching_does_not_replay_mode_epoch() {
        let mut ctrl = IslandMorphController::new(260.0, 40.0);
        let initial_epoch = ctrl.mode_epoch();

        assert!(ctrl.open_menu(Some(IslandMenuTab::Downloads)));
        let res = ctrl.sync_mode_transition(false, None, (260.0, 40.0));
        assert!(res.mode_changed);
        assert!(res.morph_replayed);
        assert_eq!(res.new_mode, IslandMode::MenuExpanded(IslandMenuTab::Downloads));
        let menu_epoch = ctrl.mode_epoch();
        assert_eq!(menu_epoch, initial_epoch + 1);

        // Switching tabs within MenuExpanded keeps mode_epoch unchanged while bumping menu_tab_epoch.
        let tab_epoch_before = ctrl.menu_tab_epoch();
        ctrl.select_menu_tab(IslandMenuTab::Runners);
        let tab_res = ctrl.sync_mode_transition(false, Some((560.0, 420.0)), (560.0, 420.0));
        assert!(tab_res.mode_changed);
        assert!(!tab_res.morph_replayed);
        assert_eq!(ctrl.mode_epoch(), menu_epoch);
        assert_eq!(ctrl.menu_tab_epoch(), tab_epoch_before + 1);

        // Clicking active tab toggles menu closed
        assert!(!ctrl.open_menu(Some(IslandMenuTab::Runners)));
        let close_res = ctrl.sync_mode_transition(false, Some((560.0, 420.0)), (560.0, 420.0));
        assert!(close_res.mode_changed);
        assert!(close_res.morph_replayed);
        assert_eq!(close_res.new_mode, IslandMode::IdlePill);
        assert_eq!(ctrl.prev_shell_width_px(), 560.0);
        assert_eq!(ctrl.prev_shell_height_px(), 420.0);
    }

    #[test]
    fn active_download_badges_and_peek_tracking_work_for_games_and_runners() {
        let mut queue = QueueState::default();
        queue.update_snapshot(QueueSnapshot {
            running: Some(make_job("job-1", "HSR Update", 0.4)),
            active_jobs: Vec::new(),
            queued: vec![make_job("job-2", "ZZZ", 0.0)],
            ..Default::default()
        });
        queue.record_progress(JobProgressSample {
            job_id: "job-1".into(),
            progress: 0.6,
            bytes_downloaded: 60,
            total_bytes: 100,
            speed_bps: 10,
            net_bps: 10,
            disk_bps: 10,
        });

        let mut runners = RunnersState::default();
        runners.apply_bootstrap(vec![RunnerGroup {
            name: "Proton-GE".into(),
            description: "Proton".into(),
            versions: vec![
                RunnerVersion {
                    version: "Proton-GE-9-20".into(),
                    installed: false,
                    downloading: true,
                    progress: 0.2,
                },
                RunnerVersion {
                    version: "Proton-GE-9-19".into(),
                    installed: true,
                    downloading: false,
                    progress: 1.0,
                },
            ],
        }]);

        let game_stats = active_game_download_stats(&queue).expect("game stats");
        assert_eq!(game_stats, (2, 0.6));

        let runner_stats = active_runner_download_stats(&runners).expect("runner stats");
        assert_eq!(runner_stats, (1, 0.2));

        let combined = combine_download_badges(Some(game_stats), Some(runner_stats)).unwrap();
        assert_eq!(combined.0, 3);
        assert!((combined.1 - ((0.6 * 2.0 + 0.2) / 3.0)).abs() < 1e-5);

        assert_eq!(format_badge_count(5), "5");
        assert_eq!(format_badge_count(99), "99");
        assert_eq!(format_badge_count(100), "99+");

        let mut ctrl = IslandMorphController::new(260.0, 40.0);
        let empty_q = QueueState::default();
        let empty_r = RunnersState::default();
        ctrl.seed_known_downloads(Some(&empty_q), Some(&empty_r));

        let triggered = ctrl
            .sync_download_peek(Some(&queue), Some(&empty_r), false)
            .expect("new game job should trigger peek");
        assert_eq!(triggered, DownloadPeekTarget::GameJob("job-1".into()));
        assert_eq!(ctrl.mode(false), IslandMode::DownloadPeek);

        let info = compute_download_peek_info(&triggered, Some(&queue), Some(&runners)).unwrap();
        assert_eq!(info.title, "HSR Update");
        assert!((info.progress - 0.6).abs() < 1e-6);
        assert_eq!(info.icon_path, "icons/download.svg");
        assert_eq!(info.target_tab, IslandMenuTab::Downloads);

        assert!(ctrl.expire_download_peek_if_matching(&triggered));
        assert_eq!(ctrl.mode(false), IslandMode::IdlePill);

        // Runner download triggers runner peek when no new game jobs arrive
        let runner_peek = ctrl
            .sync_download_peek(Some(&queue), Some(&runners), false)
            .expect("new runner download triggers peek");
        assert_eq!(runner_peek, DownloadPeekTarget::Runner("Proton-GE-9-20".into()));
        let runner_info =
            compute_download_peek_info(&runner_peek, Some(&queue), Some(&runners)).unwrap();
        assert_eq!(runner_info.title, "Proton-GE-9-20");
        assert_eq!(runner_info.icon_path, "icons/cpu.svg");
        assert_eq!(runner_info.target_tab, IslandMenuTab::Runners);

        assert!(ctrl.dismiss_download_peek());
        assert!(!ctrl.dismiss_download_peek());
    }

    #[test]
    fn morph_progress_curves_respect_two_phase_expansion_and_collapse() {
        // Opening from IdlePill widens width before dropping height
        let early_open = morph_progress(IslandMode::IdlePill, IslandMode::ProfileExpanded, 0.30);
        assert!(early_open.width > 0.5);
        assert_eq!(early_open.height, 0.0);

        let done_open = morph_progress(IslandMode::IdlePill, IslandMode::ProfileExpanded, 1.0);
        assert_eq!(done_open.width, 1.0);
        assert_eq!(done_open.height, 1.0);
        assert_eq!(done_open.radius, 1.0);
        assert_eq!(done_open.avatar, 1.0);
        assert_eq!(done_open.body_fade, 1.0);

        // Collapsing back to IdlePill pulls height up before narrowing width
        let early_close = morph_progress(IslandMode::ProfileExpanded, IslandMode::IdlePill, 0.30);
        assert!(early_close.height > 0.3);
        assert_eq!(early_close.width, 0.0);
    }
}
