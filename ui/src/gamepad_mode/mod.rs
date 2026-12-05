pub mod detail_view;
pub mod drawers;
pub mod guide_bar;
pub mod home_carousel;
pub mod notifications_panel;
pub mod overview_tab;
pub mod poster_cache;
pub mod settings_panel;
pub mod top_bar;

pub use overview_tab::validate_official_link_url;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, ScrollHandle, Styled, Task, Window, div,
};
use dolphin_app_state::format_bytes;
use dolphin_backend_api::LauncherBackend;
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::{
    ButtonType, GameAction, GameEntry, GameId, GameSettingTab, InstallCard, InstallId,
    QueueCommand, QueueSnapshot, RunningState,
};
use dolphin_gamepad::{Direction, GamepadCommand, InputMode};
use dolphin_gamepad_ui_ctrl::{
    CardMorphPhase, GamepadDetailTab, GamepadSurface, GamepadUiController, GamepadUiEffect,
};
use dolphin_home_stage::{
    ActiveActionState, primary_button_presentation, resolve_active_action_state,
    should_show_hide_to_tray_button,
};
use dolphin_ui_sfx::{UiSfxEngine, UiSfxKind};

use crate::dynamic_island::panels::downloads_panel::IslandDownloadsPanel;
use crate::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use crate::gamepad::{
    GamepadInputMode, current_input_mode, scroll_handle_by_gamepad, set_directional_focus_visible,
    set_input_mode, should_show_focus_ring,
};
use crate::home_stage::BackgroundStage;
use crate::popups::download_wizard::DownloadGameModal;
use crate::popups::game_settings::{EmbeddedNavOutcome, GameSettingsModal};

use self::detail_view::{
    DetailFocusZone, DetailViewProps, render_detail_view, should_show_import_button,
};
use self::drawers::{
    render_downloads_drawer, render_notifications_drawer, render_settings_drawer,
};
use self::guide_bar::render_controller_guide_bar;
use self::home_carousel::{
    CarouselCardItem, carousel_card_rect_in_viewport, render_home_carousel,
};
use self::notifications_panel::GamepadNotificationsPanel;
use self::overview_tab::OverviewViewModel;
use self::poster_cache::{PosterCache, load_poster_blocking};
use self::settings_panel::GamepadSettingsPanel;
use self::top_bar::{render_top_bar, total_settings_update_badge_count};

/// Returns total pending downloads including queued, paused, and running jobs.
pub fn pending_download_count(snapshot: &QueueSnapshot) -> usize {
    snapshot.queued.len() + snapshot.paused_jobs.len() + usize::from(snapshot.running.is_some())
}

fn compute_download_ring_progress(queue: &dolphin_app_state::QueueState) -> Option<f32> {
    if queue.snapshot.running.is_none() && queue.snapshot.queued.is_empty() {
        return None;
    }
    let progress = queue
        .snapshot
        .running
        .as_ref()
        .map(|j| queue.live_progress_for(&j.id, j.progress))
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    Some(progress)
}

fn catalog_synthetic_card(game: &GameEntry) -> InstallCard {
    InstallCard {
        id: game.id.clone(),
        game_id: game.id.clone(),
        display_name: game.title.clone(),
        installed_version: "0.0.0".to_string(),
        latest_version: game.latest_version.clone(),
        icon_path: game.icon_url.clone(),
        background_image_path: game.background_image_path.clone(),
        sort_order: 0,
        is_local_game: false,
        has_custom_background: false,
        last_played_at: None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum GamepadCardRef {
    Installed(InstallId),
    Catalog(GameId),
}

fn build_card_refs(lib: &dolphin_app_state::LibraryState) -> Vec<GamepadCardRef> {
    let mut cards: Vec<GamepadCardRef> =
        Vec::with_capacity(lib.installs.len() + lib.catalog.len());
    let mut seen_game_ids = std::collections::HashSet::new();
    let mut installed: Vec<&InstallCard> = Vec::with_capacity(lib.installs.len());

    for install in &lib.installs {
        let is_orphan = !install.is_local_game && install.installed_version == "0.0.0";
        if is_orphan
            && (lib.installs.iter().any(|other| {
                other.game_id == install.game_id
                    && (other.is_local_game || other.installed_version != "0.0.0")
            }) || seen_game_ids.contains(install.game_id.as_str()))
        {
            continue;
        }
        seen_game_ids.insert(install.game_id.as_str());
        installed.push(install);
    }

    installed.sort_by(|a, b| {
        std::cmp::Reverse(a.last_played_at)
            .cmp(&std::cmp::Reverse(b.last_played_at))
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.display_name.cmp(&b.display_name))
    });

    for install in installed {
        cards.push(GamepadCardRef::Installed(install.id.clone()));
    }
    for game in &lib.catalog {
        if !seen_game_ids.contains(game.id.as_str()) {
            cards.push(GamepadCardRef::Catalog(game.id.clone()));
        }
    }
    cards
}

fn resolve_focused_index_for_library(
    cards: &[GamepadCardRef],
    lib: &dolphin_app_state::LibraryState,
) -> Option<usize> {
    if let Some(active_id) = lib.active_install_id.as_deref()
        && let Some(idx) = cards
            .iter()
            .position(|c| matches!(c, GamepadCardRef::Installed(id) if id == active_id))
    {
        return Some(idx);
    }
    if let Some(catalog_id) = lib.selected_catalog_game_id.as_deref()
        && let Some(idx) = cards
            .iter()
            .position(|c| matches!(c, GamepadCardRef::Catalog(id) if id == catalog_id))
    {
        return Some(idx);
    }
    None
}

fn should_snap_focus_from_library(current_idx: usize, resolved_idx: usize) -> bool {
    current_idx != resolved_idx
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClosingDrawer {
    Downloads,
    Settings,
    Notifications,
}

pub struct GamepadShell {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    session: Entity<SessionEntity>,
    sfx: Arc<UiSfxEngine>,
    controller: GamepadUiController,
    poster_cache: PosterCache,
    opened_target: Option<GamepadCardRef>,
    detail_focus: DetailFocusZone,
    is_launch_pending: bool,
    is_checking_update: bool,
    checking_update_install_id: Option<InstallId>,
    prev_focused_index: usize,
    focus_anim_gen: usize,
    morph_gen: usize,
    morph_timer_task: Option<Task<()>>,
    drawer_anim_gen: usize,
    closing_drawer: Option<ClosingDrawer>,
    drawer_timer_task: Option<Task<()>>,
    _clock_task: Task<()>,
    downloads_panel: Entity<IslandDownloadsPanel>,
    settings_panel: Entity<GamepadSettingsPanel>,
    notifications_panel: Entity<GamepadNotificationsPanel>,
    overview_scroll: ScrollHandle,
    game_settings_modal: Entity<GameSettingsModal>,
    download_game_modal: Option<Entity<DownloadGameModal>>,
    background_stage: Option<Entity<BackgroundStage>>,
    focus_handle: FocusHandle,
}

impl GamepadShell {
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        sfx: Arc<UiSfxEngine>,
        cx: &mut Context<Self>,
    ) -> Self {
        let downloads_panel = cx.new(|cx| {
            IslandDownloadsPanel::new(
                Arc::clone(&backend),
                queue.clone(),
                library.clone(),
                session.clone(),
                cx,
            )
        });
        let settings_panel = cx.new(|cx| {
            GamepadSettingsPanel::new(Arc::clone(&backend), library.clone(), session.clone(), cx)
        });
        let notifications_panel =
            cx.new(|cx| GamepadNotificationsPanel::new(session.clone(), cx));
        let game_settings_modal = cx.new(|cx| {
            let mut modal = GameSettingsModal::new(
                Arc::clone(&backend),
                navigation.clone(),
                session.clone(),
                library.clone(),
                cx,
            );
            modal.set_embedded_mode(true, cx);
            modal
        });

        cx.observe(&library, |this, library, cx| {
            let (game_count, mut opened_exists, upgrade_install_id) = {
                let lib = library.read(cx);
                let cards = build_card_refs(lib);
                let game_count = cards.len();
                let mut opened_exists = false;
                let mut upgrade_install_id = None;
                match this.opened_target.clone() {
                    Some(GamepadCardRef::Installed(id)) => {
                        if let Some(install) = lib.installs.iter().find(|i| i.id == id) {
                            opened_exists = true;
                            this.controller.set_opened_is_installed(
                                install.is_local_game || install.installed_version != "0.0.0",
                            );
                        }
                    }
                    Some(GamepadCardRef::Catalog(gid)) => {
                        if let Some(install) = lib.installs.iter().find(|i| i.game_id == gid) {
                            upgrade_install_id = Some((
                                install.id.clone(),
                                install.is_local_game || install.installed_version != "0.0.0",
                            ));
                            opened_exists = true;
                        } else {
                            opened_exists = lib.catalog.iter().any(|g| g.id == gid);
                        }
                    }
                    None => {}
                }
                (game_count, opened_exists, upgrade_install_id)
            };
            if let Some((install_id, is_installed)) = upgrade_install_id {
                this.opened_target = Some(GamepadCardRef::Installed(install_id.clone()));
                this.controller.set_opened_is_installed(is_installed);
                this.sync_selected_install(&install_id, cx);
                this.game_settings_modal.update(cx, |m, cx| {
                    m.sync_for_install(&install_id, GameSettingTab::Launch, cx);
                });
                opened_exists = true;
            }
            this.controller.sync_game_count(game_count, opened_exists);
            let lib_snapshot = library.read(cx).0.clone();
            this.sync_focused_index_from_library(&lib_snapshot);
            if !opened_exists {
                this.opened_target = None;
                this.morph_timer_task = None;
                if let Some(stage) = &this.background_stage {
                    stage.update(cx, |s, cx| s.set_detail_focus(false, cx));
                }
            }
            cx.notify();
        })
        .detach();

        cx.observe(&queue, |_, _, cx| cx.notify()).detach();
        cx.observe(&session, |this, session, cx| {
            if session.read(cx).running_state != RunningState::Idle {
                this.is_launch_pending = false;
            }
            cx.notify();
        })
        .detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<GamepadInputMode>(|_, cx| cx.notify())
            .detach();

        let clock_session = session.clone();
        let clock_task = cx.spawn(async move |weak_self, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let is_idle =
                    clock_session.read_with(cx, |s, _| s.running_state == RunningState::Idle);
                if is_idle {
                    let _ = weak_self.update(cx, |_, cx| cx.notify());
                }
            }
        });

        let mut controller = GamepadUiController::new();
        {
            let initial_lib = library.read(cx);
            let initial_cards = build_card_refs(initial_lib);
            if !initial_cards.is_empty() {
                controller.sync_game_count(initial_cards.len(), false);
                if let Some(idx) = resolve_focused_index_for_library(&initial_cards, initial_lib) {
                    controller.set_focused_index(idx, initial_cards.len());
                }
            }
        }
        let initial_focused_index = controller.focused_index();

        Self {
            backend,
            navigation,
            library,
            queue,
            session,
            sfx,
            controller,
            poster_cache: PosterCache::new(64),
            opened_target: None,
            detail_focus: DetailFocusZone::Tab(GamepadDetailTab::Overview),
            is_launch_pending: false,
            is_checking_update: false,
            checking_update_install_id: None,
            prev_focused_index: initial_focused_index,
            focus_anim_gen: 0,
            morph_gen: 0,
            morph_timer_task: None,
            drawer_anim_gen: 0,
            closing_drawer: None,
            drawer_timer_task: None,
            _clock_task: clock_task,
            downloads_panel,
            settings_panel,
            notifications_panel,
            overview_scroll: ScrollHandle::new(),
            game_settings_modal,
            download_game_modal: None,
            background_stage: None,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn attach_download_modal(
        &mut self,
        modal: Entity<DownloadGameModal>,
        _cx: &mut Context<Self>,
    ) {
        self.download_game_modal = Some(modal);
    }

    /// Attaches Layer 0 `BackgroundStage` so the morphing Detail Hero Banner shares its decoded artwork.
    pub fn attach_background_stage(
        &mut self,
        stage: Entity<BackgroundStage>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(&stage, |this, _, cx| {
            let active = this.controller.is_detail_underlying()
                || this.controller.morph_phase() != CardMorphPhase::Closed;
            if active {
                cx.notify();
            }
        })
        .detach();
        self.background_stage = Some(stage);
    }

    fn is_morphing(&self) -> bool {
        matches!(
            self.controller.morph_phase(),
            CardMorphPhase::Expanding | CardMorphPhase::Collapsing
        )
    }

    pub fn active_surface(&self) -> GamepadSurface {
        self.controller.surface()
    }

    pub fn active_detail_tab(&self) -> GamepadDetailTab {
        self.controller.active_detail_tab()
    }

    pub fn detail_focus(&self) -> DetailFocusZone {
        self.detail_focus
    }

    pub fn game_settings_modal(&self) -> &Entity<GameSettingsModal> {
        &self.game_settings_modal
    }

    pub fn settings_panel(&self) -> &Entity<GamepadSettingsPanel> {
        &self.settings_panel
    }

    pub fn reset_overlays(&mut self, cx: &mut Context<Self>) {
        self.controller = GamepadUiController::new();
        self.opened_target = None;
        self.detail_focus = DetailFocusZone::Tab(GamepadDetailTab::Overview);
        self.scroll_overview_to_top();
        self.settings_panel.update(cx, |p, _| p.reset_state());
        self.notifications_panel
            .update(cx, |p, _| p.reset_gamepad_focus());
        self.game_settings_modal
            .update(cx, |m, cx| m.clear_gamepad_focus(cx));
        self.is_launch_pending = false;
        self.is_checking_update = false;
        self.checking_update_install_id = None;
        let lib_snapshot = self.library.read(cx).0.clone();
        self.sync_focused_index_from_library(&lib_snapshot);
        self.prev_focused_index = self.controller.focused_index();
        self.morph_timer_task = None;
        self.closing_drawer = None;
        self.drawer_timer_task = None;
        if let Some(stage) = &self.background_stage {
            stage.update(cx, |s, cx| s.set_detail_focus(false, cx));
        }
        cx.notify();
    }

    fn sync_focused_index_from_library(&mut self, lib: &dolphin_app_state::LibraryState) {
        let cards = build_card_refs(lib);
        if cards.is_empty() {
            self.prev_focused_index = 0;
            return;
        }
        if let Some(idx) = resolve_focused_index_for_library(&cards, lib)
            && should_snap_focus_from_library(self.controller.focused_index(), idx)
        {
            self.controller.set_focused_index(idx, cards.len());
            self.prev_focused_index = self.controller.focused_index();
        }
    }

    fn note_focus_changed(&mut self, prev: usize, next: usize) {
        if prev != next {
            self.prev_focused_index = prev;
            self.focus_anim_gen = self.focus_anim_gen.wrapping_add(1);
        }
    }

    fn open_drawer_anim(&mut self) {
        self.closing_drawer = None;
        self.drawer_timer_task = None;
        self.drawer_anim_gen = self.drawer_anim_gen.wrapping_add(1);
    }

    fn close_drawer_anim(&mut self, which: ClosingDrawer, cx: &mut Context<Self>) {
        self.closing_drawer = Some(which);
        self.drawer_anim_gen = self.drawer_anim_gen.wrapping_add(1);
        let dur = cx.global::<DesignTokens>().motion.drawer_slide();
        self.drawer_timer_task = Some(cx.spawn(async move |weak_self, cx| {
            cx.background_executor().timer(dur).await;
            let _ = weak_self.update(cx, |this, cx| {
                this.closing_drawer = None;
                this.drawer_timer_task = None;
                cx.notify();
            });
        }));
    }

    pub fn handle_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if matches!(
            self.controller.morph_phase(),
            CardMorphPhase::Expanding | CardMorphPhase::Collapsing
        ) {
            return true;
        }
        match self.controller.surface() {
            GamepadSurface::Home => false,
            GamepadSurface::Detail => {
                if self.controller.active_detail_tab() != GamepadDetailTab::Overview
                    && self
                        .game_settings_modal
                        .update(cx, |m, cx| m.dismiss_back_capture(cx))
                {
                    self.play_sfx(Some(UiSfxKind::Back));
                    cx.notify();
                    return true;
                }
                let res = self.controller.begin_collapse_detail();
                self.play_sfx(res.sfx);
                self.start_morph_timer(true, cx);
                cx.notify();
                true
            }
            GamepadSurface::DownloadsDrawer => {
                let res = self.controller.toggle_downloads_drawer(false);
                self.play_sfx(res.sfx);
                self.close_drawer_anim(ClosingDrawer::Downloads, cx);
                cx.notify();
                true
            }
            GamepadSurface::SettingsDrawer => {
                if self
                    .settings_panel
                    .update(cx, |p, cx| p.dismiss_back_capture(cx))
                {
                    self.play_sfx(Some(UiSfxKind::Back));
                    cx.notify();
                    return true;
                }
                let res = self.controller.toggle_settings_drawer(false);
                self.play_sfx(res.sfx);
                self.close_drawer_anim(ClosingDrawer::Settings, cx);
                cx.notify();
                true
            }
            GamepadSurface::NotificationsDrawer => {
                let res = self.controller.toggle_notifications_drawer(false);
                self.notifications_panel
                    .update(cx, |p, _| p.reset_gamepad_focus());
                self.play_sfx(res.sfx);
                self.close_drawer_anim(ClosingDrawer::Notifications, cx);
                cx.notify();
                true
            }
        }
    }

    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cards = build_card_refs(self.library.read(cx));
        let game_count = cards.len();
        let prev_idx = self.controller.focused_index();
        let embedded_capturing_back = match self.controller.surface() {
            GamepadSurface::SettingsDrawer => {
                let panel = self.settings_panel.read(cx);
                if cmd == GamepadCommand::Back {
                    panel.is_capturing_back()
                } else {
                    panel.has_inline_confirmation()
                }
            }
            GamepadSurface::Detail
                if self.controller.active_detail_tab() != GamepadDetailTab::Overview =>
            {
                self.game_settings_modal.read(cx).is_capturing_back(cx)
            }
            _ => false,
        };

        let result = self
            .controller
            .handle_command(cmd, game_count, embedded_capturing_back);
        self.play_sfx(result.sfx);

        match result.effect {
            GamepadUiEffect::None => return false,
            GamepadUiEffect::SelectCard(idx) => {
                self.note_focus_changed(prev_idx, idx);
                if let Some(card) = cards.get(idx) {
                    self.sync_selected_card(card, cx);
                }
            }
            GamepadUiEffect::EnterDetail { card_idx } => {
                if let Some(card) = cards.get(card_idx).cloned() {
                    self.prev_focused_index = self.controller.focused_index();
                    self.detail_focus = DetailFocusZone::Tab(GamepadDetailTab::Overview);
                    self.scroll_overview_to_top();
                    self.game_settings_modal
                        .update(cx, |m, cx| m.clear_gamepad_focus(cx));
                    match &card {
                        GamepadCardRef::Installed(install_id) => {
                            let is_installed = self
                                .library
                                .read(cx)
                                .installs
                                .iter()
                                .find(|i| i.id == *install_id)
                                .is_some_and(|i| {
                                    i.is_local_game || i.installed_version != "0.0.0"
                                });
                            self.controller.set_opened_is_installed(is_installed);
                            self.opened_target = Some(card.clone());
                            self.sync_selected_card(&card, cx);
                            self.game_settings_modal.update(cx, |modal, cx| {
                                modal.sync_for_install(install_id, GameSettingTab::Launch, cx);
                            });
                            self.start_morph_timer(false, cx);
                        }
                        GamepadCardRef::Catalog(_) => {
                            self.controller.set_opened_is_installed(false);
                            self.opened_target = Some(card.clone());
                            self.sync_selected_card(&card, cx);
                            self.start_morph_timer(false, cx);
                        }
                    }
                }
            }
            GamepadUiEffect::CollapseDetail => {
                self.start_morph_timer(true, cx);
            }
            GamepadUiEffect::DetailInput(sub_cmd) => {
                self.handle_detail_input(sub_cmd, window, cx);
            }
            GamepadUiEffect::OpenSettingsDrawer => {
                self.settings_panel.update(cx, |p, cx| p.on_drawer_opened(cx));
                self.open_drawer_anim();
            }
            GamepadUiEffect::OpenDownloadsDrawer | GamepadUiEffect::OpenNotificationsDrawer => {
                self.open_drawer_anim();
            }
            GamepadUiEffect::CloseDownloadsDrawer => {
                self.close_drawer_anim(ClosingDrawer::Downloads, cx);
            }
            GamepadUiEffect::CloseSettingsDrawer => {
                self.close_drawer_anim(ClosingDrawer::Settings, cx);
            }
            GamepadUiEffect::CloseNotificationsDrawer => {
                self.notifications_panel
                    .update(cx, |p, _| p.reset_gamepad_focus());
                self.close_drawer_anim(ClosingDrawer::Notifications, cx);
            }
            GamepadUiEffect::DelegateToEmbeddedSettings(sub_cmd) => {
                self.game_settings_modal.update(cx, |modal, cx| {
                    modal.handle_gamepad_command(sub_cmd, window, cx);
                });
            }
            GamepadUiEffect::DelegateToDownloads(sub_cmd) => {
                self.downloads_panel.update(cx, |panel, cx| {
                    panel.handle_gamepad_command(sub_cmd, window, cx);
                });
            }
            GamepadUiEffect::DelegateToSettings(sub_cmd) => {
                self.settings_panel.update(cx, |panel, cx| {
                    panel.handle_gamepad_command(sub_cmd, window, cx);
                });
            }
            GamepadUiEffect::DelegateToNotifications(sub_cmd) => {
                self.notifications_panel.update(cx, |panel, cx| {
                    panel.handle_gamepad_command(sub_cmd, window, cx);
                });
            }
        }

        cx.notify();
        true
    }

    fn detail_action_zones(&self, cx: &App) -> Vec<DetailFocusZone> {
        match &self.opened_target {
            Some(GamepadCardRef::Catalog(game_id)) => {
                let mut zones = vec![DetailFocusZone::ActionPrimary];
                let lib = self.library.read(cx);
                let btn_type = lib
                    .catalog
                    .iter()
                    .find(|g| &g.id == game_id)
                    .map(|game| {
                        let synthetic = catalog_synthetic_card(game);
                        let state =
                            resolve_active_action_state(&synthetic, None, None, self.queue.read(cx));
                        if state.active_job_id.is_some() {
                            state.button_type
                        } else {
                            ButtonType::Download
                        }
                    })
                    .unwrap_or(ButtonType::Download);
                if should_show_import_button(false, btn_type) {
                    zones.push(DetailFocusZone::ActionSecondary);
                }
                zones
            }
            Some(GamepadCardRef::Installed(install_id)) => {
                let mut zones = vec![DetailFocusZone::ActionPrimary];
                let lib = self.library.read(cx);
                if let Some(install) = lib.installs.iter().find(|i| &i.id == install_id) {
                    let is_installed =
                        install.is_local_game || install.installed_version != "0.0.0";
                    if is_installed && !install.is_local_game {
                        zones.push(DetailFocusZone::ActionCheckUpdate);
                    }
                    let queue = self.queue.read(cx);
                    let action_state = resolve_active_action_state(install, None, None, queue);
                    let sess = self.session.read(cx);
                    if (is_installed
                        && should_show_hide_to_tray_button(
                            action_state.button_type,
                            sess.running_state,
                            sess.global_settings.after_launch,
                        ))
                        || should_show_import_button(is_installed, action_state.button_type)
                    {
                        zones.push(DetailFocusZone::ActionSecondary);
                    }
                }
                zones
            }
            None => Vec::new(),
        }
    }

    fn current_overview_links(&self, cx: &App) -> Vec<String> {
        let lib = self.library.read(cx);
        let game = match &self.opened_target {
            Some(GamepadCardRef::Installed(install_id)) => lib
                .installs
                .iter()
                .find(|i| &i.id == install_id)
                .and_then(|install| lib.catalog.iter().find(|g| g.id == install.game_id)),
            Some(GamepadCardRef::Catalog(game_id)) => {
                lib.catalog.iter().find(|g| &g.id == game_id)
            }
            None => None,
        };
        let vm = OverviewViewModel::from_sources(game.map(|g| &g.overview), None, None);
        vm.official_links.into_iter().map(|l| l.url).collect()
    }

    fn scroll_overview_to_top(&self) {
        self.overview_scroll
            .set_offset(gpui::Point::new(gpui::Pixels::ZERO, gpui::Pixels::ZERO));
    }

    fn scroll_overview_to_bottom(&self) {
        let max_y = f32::from(self.overview_scroll.max_offset().y);
        if max_y > 0.0 {
            self.overview_scroll.set_offset(gpui::Point::new(
                gpui::Pixels::ZERO,
                gpui::Pixels::from(-max_y),
            ));
        }
    }

    fn handle_detail_input(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_installed = self.controller.opened_is_installed();
        let active_tab = self.controller.active_detail_tab();

        if let GamepadCommand::ScrollY(delta) = cmd
            && active_tab == GamepadDetailTab::Overview
            && !matches!(self.detail_focus, DetailFocusZone::EmbeddedTabContent)
        {
            let step = cx.global::<DesignTokens>().scale.gamepad_scroll_step();
            scroll_handle_by_gamepad(&self.overview_scroll, delta, step);
            return;
        }

        match self.detail_focus {
            zone @ (DetailFocusZone::ActionPrimary
            | DetailFocusZone::ActionCheckUpdate
            | DetailFocusZone::ActionSecondary) => match cmd {
                GamepadCommand::Navigate(Direction::Left | Direction::Right) => {
                    let zones = self.detail_action_zones(cx);
                    if let Some(cur_idx) = zones.iter().position(|&z| z == zone) {
                        let next_idx = if matches!(cmd, GamepadCommand::Navigate(Direction::Left)) {
                            cur_idx.saturating_sub(1)
                        } else {
                            (cur_idx + 1).min(zones.len().saturating_sub(1))
                        };
                        if next_idx != cur_idx {
                            self.detail_focus = zones[next_idx];
                            self.play_sfx(Some(UiSfxKind::Move));
                        }
                    }
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    self.detail_focus = DetailFocusZone::Tab(active_tab);
                    self.scroll_overview_to_top();
                    self.play_sfx(Some(UiSfxKind::Move));
                }
                GamepadCommand::Confirm => match zone {
                    DetailFocusZone::ActionPrimary => self.trigger_primary_cta(cx),
                    DetailFocusZone::ActionCheckUpdate => self.start_check_update(cx),
                    DetailFocusZone::ActionSecondary => match self.opened_target.clone() {
                        Some(GamepadCardRef::Installed(install_id)) => {
                            if self
                                .detail_action_zones(cx)
                                .contains(&DetailFocusZone::ActionSecondary)
                            {
                                let install_info = {
                                    let lib = self.library.read(cx);
                                    lib.installs
                                        .iter()
                                        .find(|i| i.id == install_id)
                                        .map(|i| {
                                            (
                                                i.game_id.clone(),
                                                i.is_local_game || i.installed_version != "0.0.0",
                                            )
                                        })
                                };
                                if let Some((game_id, installed)) = install_info {
                                    self.play_sfx(Some(UiSfxKind::Confirm));
                                    if installed {
                                        self.session.update(cx, |s, cx| {
                                            s.request_hide_to_tray();
                                            cx.notify();
                                        });
                                    } else {
                                        self.open_download_modal(game_id, true, cx);
                                    }
                                }
                            }
                        }
                        Some(GamepadCardRef::Catalog(game_id))
                            if self
                                .detail_action_zones(cx)
                                .contains(&DetailFocusZone::ActionSecondary) =>
                        {
                            self.play_sfx(Some(UiSfxKind::Confirm));
                            self.open_download_modal(game_id, true, cx);
                        }
                        Some(GamepadCardRef::Catalog(_)) | None => {}
                    },
                    _ => {}
                },
                _ => {}
            },
            DetailFocusZone::Tab(tab) => match cmd {
                GamepadCommand::Navigate(Direction::Left | Direction::Right) if is_installed => {
                    let cur_idx = GamepadDetailTab::ALL
                        .iter()
                        .position(|&t| t == tab)
                        .unwrap_or(0);
                    let next_idx = if matches!(cmd, GamepadCommand::Navigate(Direction::Left)) {
                        cur_idx.saturating_sub(1)
                    } else {
                        (cur_idx + 1).min(GamepadDetailTab::ALL.len() - 1)
                    };
                    if next_idx != cur_idx {
                        let next_tab = GamepadDetailTab::ALL[next_idx];
                        let sfx = self.controller.set_detail_tab(next_tab);
                        self.play_sfx(sfx);
                        if let Some(mapped) = map_detail_tab_to_game_setting_tab(next_tab) {
                            self.game_settings_modal.update(cx, |modal, cx| {
                                modal.set_active_tab(mapped, cx);
                            });
                        } else {
                            self.game_settings_modal
                                .update(cx, |modal, cx| modal.clear_gamepad_focus(cx));
                        }
                        self.detail_focus = DetailFocusZone::Tab(next_tab);
                    }
                }
                GamepadCommand::Navigate(Direction::Up) => {
                    self.detail_focus = DetailFocusZone::ActionPrimary;
                    self.scroll_overview_to_top();
                    self.play_sfx(Some(UiSfxKind::Move));
                }
                GamepadCommand::Navigate(Direction::Down) => {
                    if active_tab == GamepadDetailTab::Overview {
                        if !self.current_overview_links(cx).is_empty() {
                            self.detail_focus = DetailFocusZone::OverviewLink(0);
                            self.scroll_overview_to_bottom();
                            self.play_sfx(Some(UiSfxKind::Move));
                        }
                    } else if self
                        .game_settings_modal
                        .update(cx, |m, cx| m.focus_first_control(cx))
                    {
                        self.detail_focus = DetailFocusZone::EmbeddedTabContent;
                        self.play_sfx(Some(UiSfxKind::Move));
                    }
                }
                GamepadCommand::Confirm
                    if active_tab != GamepadDetailTab::Overview
                        && self
                            .game_settings_modal
                            .update(cx, |m, cx| m.focus_first_control(cx)) =>
                {
                    self.detail_focus = DetailFocusZone::EmbeddedTabContent;
                    self.play_sfx(Some(UiSfxKind::Confirm));
                }
                _ => {}
            },
            DetailFocusZone::OverviewLink(idx) => {
                let links = self.current_overview_links(cx);
                match cmd {
                    GamepadCommand::Navigate(Direction::Left) if !links.is_empty() => {
                        let next = idx.saturating_sub(1);
                        if next != idx {
                            self.detail_focus = DetailFocusZone::OverviewLink(next);
                            self.play_sfx(Some(UiSfxKind::Move));
                        }
                    }
                    GamepadCommand::Navigate(Direction::Right) if !links.is_empty() => {
                        let next = (idx + 1).min(links.len() - 1);
                        if next != idx {
                            self.detail_focus = DetailFocusZone::OverviewLink(next);
                            self.play_sfx(Some(UiSfxKind::Move));
                        }
                    }
                    GamepadCommand::Navigate(Direction::Up) => {
                        self.detail_focus = DetailFocusZone::Tab(GamepadDetailTab::Overview);
                        self.scroll_overview_to_top();
                        self.play_sfx(Some(UiSfxKind::Move));
                    }
                    GamepadCommand::Confirm => {
                        if let Some(raw_url) = links.get(idx)
                            && let Some(safe_url) = validate_official_link_url(raw_url)
                        {
                            self.play_sfx(Some(UiSfxKind::Confirm));
                            let _ = std::process::Command::new("xdg-open")
                                .arg(safe_url)
                                .spawn();
                        }
                    }
                    _ => {}
                }
            }
            DetailFocusZone::EmbeddedTabContent => match cmd {
                GamepadCommand::Navigate(dir) => {
                    let outcome = self.game_settings_modal.update(cx, |m, cx| {
                        m.handle_embedded_navigate(dir, window, cx)
                    });
                    if outcome == EmbeddedNavOutcome::ExitTop {
                        self.detail_focus = DetailFocusZone::Tab(active_tab);
                        self.play_sfx(Some(UiSfxKind::Move));
                    }
                }
                GamepadCommand::Confirm | GamepadCommand::ScrollY(_) => {
                    self.game_settings_modal.update(cx, |m, cx| {
                        m.handle_gamepad_command(cmd, window, cx);
                    });
                }
                _ => {}
            },
        }
    }

    fn start_morph_timer(&mut self, clear_opened_on_finish: bool, cx: &mut Context<Self>) {
        if let Some(stage) = &self.background_stage {
            stage.update(cx, |s, cx| s.set_detail_focus(!clear_opened_on_finish, cx));
        }
        self.morph_gen = self.morph_gen.wrapping_add(1);
        let dur = cx.global::<DesignTokens>().motion.card_morph();
        self.morph_timer_task = Some(cx.spawn(async move |weak_self, cx| {
            cx.background_executor().timer(dur).await;
            let _ = weak_self.update(cx, |this, cx| {
                this.controller.finish_morph_animation();
                if clear_opened_on_finish && this.controller.surface() == GamepadSurface::Home {
                    this.opened_target = None;
                }
                this.morph_timer_task = None;
                cx.notify();
            });
        }));
    }

    fn sync_selected_card(&self, card: &GamepadCardRef, cx: &mut Context<Self>) {
        match card {
            GamepadCardRef::Installed(install_id) => self.sync_selected_install(install_id, cx),
            GamepadCardRef::Catalog(game_id) => {
                let gid = game_id.clone();
                self.library.update(cx, |lib, cx| {
                    lib.active_install_id = None;
                    lib.selected_catalog_game_id = Some(gid);
                    cx.notify();
                });
            }
        }
    }

    fn sync_selected_install(&self, install_id: &str, cx: &mut Context<Self>) {
        let id = install_id.to_string();
        self.library.update(cx, |lib, cx| {
            lib.selected_catalog_game_id = None;
            lib.active_install_id = Some(id.clone());
            cx.notify();
        });
        let fut = self.backend.select_install(&id);
        let library = self.library.clone();
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |weak_self, cx| {
            if let Ok(details) = task.await {
                let id_for_sync = id.clone();
                library.update(cx, |lib, cx| {
                    lib.details.insert(id, details);
                    cx.notify();
                });
                let _ = weak_self.update(cx, |this, cx| {
                    if this.opened_target.as_ref()
                        == Some(&GamepadCardRef::Installed(id_for_sync.clone()))
                    {
                        let tab = map_detail_tab_to_game_setting_tab(
                            this.controller.active_detail_tab(),
                        )
                        .unwrap_or(GameSettingTab::Launch);
                        this.game_settings_modal.update(cx, |m, cx| {
                            m.sync_for_install(&id_for_sync, tab, cx);
                        });
                    }
                });
            }
        })
        .detach();
    }

    fn ensure_poster_loaded(
        &mut self,
        cache_key: &str,
        background_image_path: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if background_image_path.is_none_or(|p| p.trim().is_empty()) {
            return;
        }
        if !self.poster_cache.begin_load(cache_key) {
            return;
        }
        let key = cache_key.to_string();
        let img_path = background_image_path.map(PathBuf::from);

        let decode_task = cx
            .background_executor()
            .spawn(async move { load_poster_blocking(img_path) });
        cx.spawn(async move |weak_self, cx| {
            let handle = decode_task.await;
            let _ = weak_self.update(cx, |this, cx| {
                this.poster_cache.finish_load(&key, handle);
                cx.notify();
            });
        })
        .detach();
    }

    fn play_sfx(&self, sfx: Option<UiSfxKind>) {
        if let Some(kind) = sfx {
            self.sfx.play(kind);
        }
    }

    fn open_download_modal(
        &self,
        game_id: String,
        import_mode: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = &self.download_game_modal {
            modal.update(cx, |m, cx| m.set_existing_install_mode(import_mode, cx));
        }
        NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
            nav.popup = dolphin_domain::ActivePopup::DownloadGame { game_id };
        });
    }

    fn trigger_primary_cta(&mut self, cx: &mut Context<Self>) {
        if self.is_morphing() {
            return;
        }
        let Some(target) = self.opened_target.clone() else {
            return;
        };
        match target {
            GamepadCardRef::Catalog(game_id) => {
                let maybe_game = self
                    .library
                    .read(cx)
                    .catalog
                    .iter()
                    .find(|g| g.id == game_id)
                    .cloned();
                if let Some(game) = maybe_game {
                    let synthetic = catalog_synthetic_card(&game);
                    let action_state =
                        resolve_active_action_state(&synthetic, None, None, self.queue.read(cx));
                    if let Some(job_id) = action_state.active_job_id {
                        let cta_presentation = primary_button_presentation(
                            action_state.button_type,
                            RunningState::Idle,
                            action_state.is_pausing,
                            action_state.progress,
                        );
                        match cta_presentation.action {
                            Some(GameAction::Resume) => {
                                self.sfx.play(UiSfxKind::Confirm);
                                let fut = self.backend.queue_command(QueueCommand::Resume(job_id));
                                self.dispatch_backend_error_toast(fut, cx);
                            }
                            Some(GameAction::Pause) => {
                                self.sfx.play(UiSfxKind::Confirm);
                                let fut = self.backend.queue_command(QueueCommand::Pause(job_id));
                                self.dispatch_backend_error_toast(fut, cx);
                            }
                            _ => {}
                        }
                        return;
                    }
                }
                self.sfx.play(UiSfxKind::Confirm);
                self.open_download_modal(game_id, false, cx);
            }
            GamepadCardRef::Installed(install_id) => {
                let lib = self.library.read(cx);
                let Some(install) = lib.installs.iter().find(|i| i.id == install_id).cloned()
                else {
                    return;
                };
                let queue = self.queue.read(cx);
                let action_state: ActiveActionState =
                    resolve_active_action_state(&install, None, None, queue);
                let running_state = self.session.read(cx).running_state;
                let effective_running = if action_state.button_type == ButtonType::Launch
                    && running_state == RunningState::Idle
                    && self.is_launch_pending
                {
                    RunningState::Launching
                } else {
                    running_state
                };
                let cta_presentation = primary_button_presentation(
                    action_state.button_type,
                    effective_running,
                    action_state.is_pausing,
                    action_state.progress,
                );

                match cta_presentation.action {
                    Some(GameAction::Launch) => {
                        if self.is_launch_pending
                            || self.is_checking_update
                            || running_state != RunningState::Idle
                        {
                            return;
                        }
                        self.is_launch_pending = true;
                        self.sfx.play(UiSfxKind::Play);
                        let fut = self
                            .backend
                            .trigger_game_action(&install.id, GameAction::Launch);
                        let session = self.session.clone();
                        let task = cx.background_executor().spawn(fut);
                        cx.spawn(async move |weak_self, cx| {
                            let res = task.await;
                            let _ = weak_self.update(cx, |this, cx| {
                                this.is_launch_pending = false;
                                cx.notify();
                            });
                            if let Err(err) = res {
                                session.update(cx, |sess, cx| {
                                    sess.push_toast(err.to_string(), true);
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                        cx.notify();
                    }
                    Some(GameAction::Cancel) => {
                        self.sfx.play(UiSfxKind::Back);
                        let fut = self
                            .backend
                            .trigger_game_action(&install.id, GameAction::Cancel);
                        self.dispatch_backend_error_toast(fut, cx);
                    }
                    Some(GameAction::Update) => {
                        self.sfx.play(UiSfxKind::Confirm);
                        let fut = self
                            .backend
                            .trigger_game_action(&install.id, GameAction::Update);
                        self.dispatch_backend_error_toast(fut, cx);
                    }
                    Some(GameAction::Download) => {
                        self.sfx.play(UiSfxKind::Confirm);
                        self.open_download_modal(install.game_id.clone(), false, cx);
                    }
                    Some(GameAction::Resume) => {
                        if let Some(job_id) = action_state.active_job_id {
                            self.sfx.play(UiSfxKind::Confirm);
                            let fut = self.backend.queue_command(QueueCommand::Resume(job_id));
                            self.dispatch_backend_error_toast(fut, cx);
                        }
                    }
                    Some(GameAction::Pause) => {
                        if let Some(job_id) = action_state.active_job_id {
                            self.sfx.play(UiSfxKind::Confirm);
                            let fut = self.backend.queue_command(QueueCommand::Pause(job_id));
                            self.dispatch_backend_error_toast(fut, cx);
                        }
                    }
                    Some(GameAction::CheckUpdate) | None => {}
                }
            }
        }
    }

    fn start_check_update(&mut self, cx: &mut Context<Self>) {
        if self.is_morphing() {
            return;
        }
        let Some(GamepadCardRef::Installed(install_id)) = self.opened_target.clone() else {
            return;
        };
        let lib = self.library.read(cx);
        let Some(install) = lib.installs.iter().find(|i| i.id == install_id) else {
            return;
        };
        if install.is_local_game {
            return;
        }
        let queue = self.queue.read(cx);
        let action_state = resolve_active_action_state(install, None, None, queue);
        let running_state = self.session.read(cx).running_state;
        let check_update_disabled = self.is_checking_update
            || self.is_launch_pending
            || matches!(
                action_state.button_type,
                ButtonType::Pause | ButtonType::Resume | ButtonType::Queued
            )
            || running_state != RunningState::Idle;
        if check_update_disabled {
            return;
        }

        self.is_checking_update = true;
        self.checking_update_install_id = Some(install_id.clone());
        self.play_sfx(Some(UiSfxKind::Confirm));
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx.background_executor().spawn(async move {
            backend
                .trigger_game_action(&install_id, GameAction::CheckUpdate)
                .await
        });
        cx.spawn(async move |weak_self, cx| {
            let res = task.await;
            if let Err(err) = res {
                session.update(cx, |sess, cx| {
                    sess.push_toast(err.to_string(), true);
                    cx.notify();
                });
            }
            let _ = weak_self.update(cx, |this, cx| {
                this.is_checking_update = false;
                this.checking_update_install_id = None;
                cx.notify();
            });
        })
        .detach();
    }

    fn dispatch_backend_error_toast<T: Send + 'static>(
        &self,
        fut: dolphin_backend_api::BackendFuture<Result<T, dolphin_domain::events::BackendError>>,
        cx: &mut Context<Self>,
    ) {
        let session = self.session.clone();
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |_, cx| {
            if let Err(err) = task.await {
                session.update(cx, |sess, cx| {
                    sess.push_toast(err.to_string(), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let was_nav_visible = should_show_focus_ring(cx);
        if set_input_mode(InputMode::Pointer, None, cx) {
            cx.notify();
        }
        let key = event.keystroke.key.as_str();
        let is_arrow = matches!(key, "left" | "right" | "up" | "down");
        let keep_on_action =
            was_nav_visible && matches!(key, "enter" | "space" | "escape" | "backspace");
        if (is_arrow || keep_on_action) && set_directional_focus_visible(true, cx) {
            cx.notify();
        }
        let is_editing = self.game_settings_modal.read(cx).is_editing_text();
        if is_editing && key != "escape" {
            return;
        }
        if key != "escape" && (is_editing || !self.focus_handle.is_focused(window)) {
            return;
        }
        let has_modifiers = event.keystroke.modifiers.control
            || event.keystroke.modifiers.alt
            || event.keystroke.modifiers.platform;
        if !has_modifiers && !self.is_morphing() {
            let detail_capturing = self.controller.surface() == GamepadSurface::Detail
                && self.controller.active_detail_tab() != GamepadDetailTab::Overview
                && self.game_settings_modal.read(cx).is_capturing_back(cx);
            let settings_confirming = self.controller.surface() == GamepadSurface::SettingsDrawer
                && self.settings_panel.read(cx).has_inline_confirmation();
            match key {
                "tab" => {
                    if detail_capturing || settings_confirming {
                        if detail_capturing && was_nav_visible {
                            set_directional_focus_visible(true, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    let open = self.controller.surface() != GamepadSurface::SettingsDrawer;
                    let res = self.controller.toggle_settings_drawer(open);
                    match res.effect {
                        GamepadUiEffect::OpenSettingsDrawer => {
                            self.settings_panel.update(cx, |p, cx| p.on_drawer_opened(cx));
                            self.open_drawer_anim();
                        }
                        GamepadUiEffect::CloseSettingsDrawer => {
                            self.close_drawer_anim(ClosingDrawer::Settings, cx);
                            self.focus_handle.focus(window, cx);
                        }
                        _ => {}
                    }
                    self.play_sfx(res.sfx);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "d" => {
                    if detail_capturing || settings_confirming {
                        if detail_capturing && was_nav_visible {
                            set_directional_focus_visible(true, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    let open = self.controller.surface() != GamepadSurface::DownloadsDrawer;
                    let res = self.controller.toggle_downloads_drawer(open);
                    match res.effect {
                        GamepadUiEffect::OpenDownloadsDrawer => {
                            self.open_drawer_anim();
                        }
                        GamepadUiEffect::CloseDownloadsDrawer => {
                            self.close_drawer_anim(ClosingDrawer::Downloads, cx);
                            self.focus_handle.focus(window, cx);
                        }
                        _ => {}
                    }
                    self.play_sfx(res.sfx);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "n" => {
                    if detail_capturing || settings_confirming {
                        if detail_capturing && was_nav_visible {
                            set_directional_focus_visible(true, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    let open = self.controller.surface() != GamepadSurface::NotificationsDrawer;
                    let res = self.controller.toggle_notifications_drawer(open);
                    match res.effect {
                        GamepadUiEffect::OpenNotificationsDrawer => {
                            self.open_drawer_anim();
                        }
                        GamepadUiEffect::CloseNotificationsDrawer => {
                            self.notifications_panel
                                .update(cx, |p, _| p.reset_gamepad_focus());
                            self.close_drawer_anim(ClosingDrawer::Notifications, cx);
                            self.focus_handle.focus(window, cx);
                        }
                        _ => {}
                    }
                    self.play_sfx(res.sfx);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }
        let cmd = match key {
            "left" => Some(GamepadCommand::Navigate(Direction::Left)),
            "right" => Some(GamepadCommand::Navigate(Direction::Right)),
            "up" => Some(GamepadCommand::Navigate(Direction::Up)),
            "down" => Some(GamepadCommand::Navigate(Direction::Down)),
            "enter" | "space" => Some(GamepadCommand::Confirm),
            "escape" | "backspace" => Some(GamepadCommand::Back),
            _ => None,
        };
        if let Some(cmd) = cmd
            && self.handle_gamepad_command(cmd, window, cx)
        {
            cx.stop_propagation();
        }
    }
}

impl Focusable for GamepadShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GamepadShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.global::<DesignTokens>();
        let viewport = window.viewport_size();
        let viewport_w = f32::from(viewport.width).max(t.scale.window_min_width_px);
        let viewport_h = f32::from(viewport.height).max(t.scale.window_min_height_px);

        // Kick off lazy background poster decoding for every card (installed + catalog)
        let card_refs = build_card_refs(self.library.read(cx));
        let poster_requests: Vec<(String, Option<String>)> = {
            let lib = self.library.read(cx);
            card_refs
                .iter()
                .map(|card| match card {
                    GamepadCardRef::Installed(install_id) => {
                        if let Some(install) = lib.installs.iter().find(|i| &i.id == install_id) {
                            let game = lib.catalog.iter().find(|g| g.id == install.game_id);
                            let image = install
                                .background_image_path
                                .clone()
                                .or_else(|| game.and_then(|g| g.background_image_path.clone()));
                            let key = format!(
                                "{}|{}",
                                install.game_id,
                                image.as_deref().unwrap_or("")
                            );
                            (key, image)
                        } else {
                            (String::new(), None)
                        }
                    }
                    GamepadCardRef::Catalog(game_id) => {
                        if let Some(game) = lib.catalog.iter().find(|g| &g.id == game_id) {
                            let image = game.background_image_path.clone();
                            let key = format!("{}|{}", game.id, image.as_deref().unwrap_or(""));
                            (key, image)
                        } else {
                            (String::new(), None)
                        }
                    }
                })
                .collect()
        };

        for (key, image) in &poster_requests {
            self.ensure_poster_loaded(key, image.as_deref(), cx);
        }

        let lib = self.library.read(cx);
        let queue = self.queue.read(cx);
        let sess = self.session.read(cx);
        let running_state = sess.running_state;
        let after_launch = sess.global_settings.after_launch;
        let active_download_count = pending_download_count(&queue.snapshot);
        let download_progress = compute_download_ring_progress(queue);
        let settings_update_count =
            total_settings_update_badge_count(&sess.native_proton, &sess.app_update);
        let notification_count = sess.notification_history().len();

        let cards: Vec<CarouselCardItem> = card_refs
            .iter()
            .zip(poster_requests.iter())
            .filter_map(|(card, (key, _))| match card {
                GamepadCardRef::Installed(install_id) => {
                    let install = lib.installs.iter().find(|i| &i.id == install_id)?;
                    let game = lib.catalog.iter().find(|g| g.id == install.game_id);
                    Some(CarouselCardItem {
                        title: install.display_name.clone(),
                        description: game.map(|g| g.description.clone()).unwrap_or_default(),
                        icon_path: install.icon_path.clone(),
                        poster_image: self.poster_cache.get(key),
                        is_installed: install.is_local_game || install.installed_version != "0.0.0",
                    })
                }
                GamepadCardRef::Catalog(game_id) => {
                    let game = lib.catalog.iter().find(|g| &g.id == game_id)?;
                    Some(CarouselCardItem {
                        title: game.title.clone(),
                        description: game.description.clone(),
                        icon_path: game.icon_url.clone(),
                        poster_image: self.poster_cache.get(key),
                        is_installed: false,
                    })
                }
            })
            .collect();

        let card_count = cards.len();
        let focused_index = self.controller.focused_index();
        let prev_focused_index = self.prev_focused_index;
        let focus_anim_gen = self.focus_anim_gen;
        let surface = self.controller.surface();
        let morph_phase = self.controller.morph_phase();
        let active_detail_tab = self.controller.active_detail_tab();
        let detail_active =
            self.controller.is_detail_underlying() || morph_phase != CardMorphPhase::Closed;
        let show_focus_ring = should_show_focus_ring(cx);

        let downloads_btn_entity = cx.entity().clone();
        let settings_btn_entity = cx.entity().clone();
        let notifications_btn_entity = cx.entity().clone();
        let carousel_entity = cx.entity().clone();

        let morph_hidden_card_idx = if detail_active {
            Some(focused_index)
        } else {
            None
        };

        let mut root = div()
            .id("gamepad-shell-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(render_home_carousel(
                &cards,
                focused_index,
                prev_focused_index,
                focus_anim_gen,
                morph_hidden_card_idx,
                morph_phase,
                self.morph_gen,
                move |idx, window, cx| {
                    carousel_entity.update(cx, |this, cx| {
                        if this.controller.morph_phase() != CardMorphPhase::Closed {
                            return;
                        }
                        let prev = this.controller.focused_index();
                        if prev == idx {
                            this.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        } else if let Some(sfx) =
                            this.controller.set_focused_index(idx, card_count)
                        {
                            this.note_focus_changed(prev, idx);
                            let cards = build_card_refs(this.library.read(cx));
                            if let Some(card) = cards.get(idx) {
                                this.sync_selected_card(card, cx);
                            }
                            this.play_sfx(Some(sfx));
                            cx.notify();
                        }
                    });
                },
                &t,
            ));

        if detail_active && let Some(target) = &self.opened_target {
            let idx = card_refs.iter().position(|c| c == target).unwrap_or(focused_index);
            let origin_rect =
                carousel_card_rect_in_viewport(focused_index, focused_index, viewport_h, &t);
            let poster_image = poster_requests
                .get(idx)
                .and_then(|(key, _)| self.poster_cache.get(key));
            let expected_path = poster_requests
                .get(idx)
                .and_then(|(_, path)| path.as_deref());
            let hero_image = expected_path.and_then(|path| {
                self.background_stage
                    .as_ref()
                    .and_then(|stage| stage.read(cx).image_for_path(path))
            });

            let cta_entity = cx.entity().clone();
            let check_update_entity = cx.entity().clone();
            let import_entity = cx.entity().clone();
            let tray_entity = cx.entity().clone();
            let tab_entity = cx.entity().clone();

            match target {
                GamepadCardRef::Installed(install_id) => {
                    if let Some(install) = lib.installs.iter().find(|i| &i.id == install_id) {
                        let game = lib.catalog.iter().find(|g| g.id == install.game_id);
                        let action_state = resolve_active_action_state(install, None, None, queue);
                        let btn_type = action_state.button_type;
                        let effective_running = if btn_type == ButtonType::Launch
                            && running_state == RunningState::Idle
                            && self.is_launch_pending
                        {
                            RunningState::Launching
                        } else {
                            running_state
                        };
                        let cta_presentation = primary_button_presentation(
                            btn_type,
                            effective_running,
                            action_state.is_pausing,
                            action_state.progress,
                        );
                        let show_hide_to_tray = should_show_hide_to_tray_button(
                            btn_type,
                            running_state,
                            after_launch,
                        );
                        let is_installed =
                            install.is_local_game || install.installed_version.trim() != "0.0.0";
                        let disk_size_bytes = lib
                            .details
                            .get(&install.id)
                            .map(|d| d.installed_size_bytes)
                            .unwrap_or(0);
                        let resolved = resolve_detail_version_and_size(
                            is_installed,
                            install.is_local_game,
                            &install.installed_version,
                            Some(install.latest_version.as_str()),
                            disk_size_bytes,
                            game.map(|g| g.installed_size_bytes).unwrap_or(0),
                            game.map(|g| g.download_size_bytes).unwrap_or(0),
                        );
                        let status_str = match (btn_type, effective_running) {
                            (ButtonType::Launch, RunningState::Running) => "Running",
                            (ButtonType::Launch, RunningState::Launching) => "Launching...",
                            (ButtonType::Launch, _) => "Ready to Play",
                            (ButtonType::Update, _) => "Update Available",
                            (ButtonType::Download, _) => "Not Installed",
                            (ButtonType::Resume, _) => "Paused",
                            (ButtonType::Pause, _) => "Downloading",
                            (ButtonType::Queued, _) => "Queued",
                        };

                        let overview_vm = if install.is_local_game {
                            OverviewViewModel::for_local_game(
                                &install.installed_version,
                                &resolved.size_label,
                            )
                        } else {
                            OverviewViewModel::from_metadata(
                                game.map(|g| &g.overview),
                                &resolved.overview_installed_version,
                                &resolved.size_label,
                            )
                        };
                        let desc = if install.is_local_game && game.is_none() {
                            "Added as a Local Game in Dolphin Launcher."
                        } else {
                            game.map(|g| g.description.as_str()).unwrap_or("")
                        };
                        let is_checking_this = self.is_checking_update
                            && self.checking_update_install_id.as_deref()
                                == Some(install.id.as_str());
                        let check_update_disabled = self.is_checking_update
                            || self.is_launch_pending
                            || matches!(
                                btn_type,
                                ButtonType::Pause | ButtonType::Resume | ButtonType::Queued
                            )
                            || running_state != RunningState::Idle;

                        let import_gid_installed = install.game_id.clone();

                        root = root.child(render_detail_view(
                            DetailViewProps {
                                phase: morph_phase,
                                morph_gen: self.morph_gen,
                                origin_rect,
                                viewport_w,
                                viewport_h,
                                title: &install.display_name,
                                description: desc,
                                icon_path: install.icon_path.as_deref(),
                                hero_image,
                                poster_image,
                                button_type: btn_type,
                                is_installed,
                                is_local_game: install.is_local_game,
                                cta_presentation,
                                is_checking_update: is_checking_this,
                                check_update_disabled,
                                show_hide_to_tray,
                                version_label: &resolved.version_label,
                                size_label: &resolved.size_label,
                                status_label: status_str,
                                active_tab: active_detail_tab,
                                focused_zone: Some(self.detail_focus),
                                show_focus_ring,
                                overview_vm: &overview_vm,
                                overview_scroll: &self.overview_scroll,
                                game_settings_modal: &self.game_settings_modal,
                            },
                            move |_, cx| {
                                cta_entity.update(cx, |this, cx| {
                                    this.trigger_primary_cta(cx);
                                });
                            },
                            move |_, cx| {
                                check_update_entity.update(cx, |this, cx| {
                                    this.start_check_update(cx);
                                });
                            },
                            move |_, cx| {
                                import_entity.update(cx, |this, cx| {
                                    if this.is_morphing() {
                                        return;
                                    }
                                    this.play_sfx(Some(UiSfxKind::Confirm));
                                    this.open_download_modal(
                                        import_gid_installed.clone(),
                                        true,
                                        cx,
                                    );
                                });
                            },
                            move |_, cx| {
                                tray_entity.update(cx, |this, cx| {
                                    if this.is_morphing() {
                                        return;
                                    }
                                    this.play_sfx(Some(UiSfxKind::Confirm));
                                    this.session.update(cx, |s, cx| {
                                        s.request_hide_to_tray();
                                        cx.notify();
                                    });
                                });
                            },
                            move |tab, _, cx| {
                                tab_entity.update(cx, |this, cx| {
                                    if this.is_morphing() {
                                        return;
                                    }
                                    if let Some(sfx) = this.controller.set_detail_tab(tab) {
                                        this.play_sfx(Some(sfx));
                                    }
                                    this.detail_focus = DetailFocusZone::Tab(tab);
                                    if let Some(mapped) = map_detail_tab_to_game_setting_tab(tab) {
                                        this.game_settings_modal.update(cx, |modal, cx| {
                                            modal.set_active_tab(mapped, cx);
                                        });
                                    } else {
                                        this.game_settings_modal
                                            .update(cx, |modal, cx| modal.clear_gamepad_focus(cx));
                                    }
                                    cx.notify();
                                });
                            },
                            &t,
                        ));
                    }
                }
                GamepadCardRef::Catalog(game_id) => {
                    if let Some(game) = lib.catalog.iter().find(|g| &g.id == game_id) {
                        let synthetic = catalog_synthetic_card(game);
                        let action_state =
                            resolve_active_action_state(&synthetic, None, None, queue);
                        let btn_type = if action_state.active_job_id.is_some() {
                            action_state.button_type
                        } else {
                            ButtonType::Download
                        };
                        let cta_presentation = primary_button_presentation(
                            btn_type,
                            RunningState::Idle,
                            action_state.is_pausing,
                            action_state.progress,
                        );
                        let status_str = match btn_type {
                            ButtonType::Resume => "Paused",
                            ButtonType::Pause => "Downloading",
                            ButtonType::Queued => "Queued",
                            _ => "Not Installed",
                        };
                        let resolved = resolve_detail_version_and_size(
                            false,
                            false,
                            "",
                            Some(&game.latest_version),
                            0,
                            game.installed_size_bytes,
                            game.download_size_bytes,
                        );
                        let overview_vm = OverviewViewModel::from_metadata(
                            Some(&game.overview),
                            &resolved.overview_installed_version,
                            &resolved.size_label,
                        );
                        let import_gid = game.id.clone();

                        root = root.child(render_detail_view(
                            DetailViewProps {
                                phase: morph_phase,
                                morph_gen: self.morph_gen,
                                origin_rect,
                                viewport_w,
                                viewport_h,
                                title: &game.title,
                                description: &game.description,
                                icon_path: game.icon_url.as_deref(),
                                hero_image,
                                poster_image,
                                button_type: btn_type,
                                is_installed: false,
                                is_local_game: false,
                                cta_presentation,
                                is_checking_update: false,
                                check_update_disabled: true,
                                show_hide_to_tray: false,
                                version_label: &resolved.version_label,
                                size_label: &resolved.size_label,
                                status_label: status_str,
                                active_tab: active_detail_tab,
                                focused_zone: Some(self.detail_focus),
                                show_focus_ring,
                                overview_vm: &overview_vm,
                                overview_scroll: &self.overview_scroll,
                                game_settings_modal: &self.game_settings_modal,
                            },
                            move |_, cx| {
                                cta_entity.update(cx, |this, cx| {
                                    this.trigger_primary_cta(cx);
                                });
                            },
                            move |_, _| {},
                            move |_, cx| {
                                import_entity.update(cx, |this, cx| {
                                    if this.is_morphing() {
                                        return;
                                    }
                                    this.play_sfx(Some(UiSfxKind::Confirm));
                                    this.open_download_modal(import_gid.clone(), true, cx);
                                });
                            },
                            move |_, _| {},
                            move |_, _, _| {},
                            &t,
                        ));
                    }
                }
            }
        }

        // Top Status Bar overlaid above both Home & Detail Hero Banner (brand logo shown on Home)
        let show_home_brand_logo = !self.controller.is_detail_underlying()
            && self.controller.morph_phase() == CardMorphPhase::Closed;
        root = root.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .child(render_top_bar(
                    show_home_brand_logo,
                    active_download_count,
                    download_progress,
                    settings_update_count,
                    notification_count,
                    morph_phase,
                    self.morph_gen,
                    move |_, cx| {
                        downloads_btn_entity.update(cx, |this, cx| {
                            if this.is_morphing() {
                                return;
                            }
                            let open = this.controller.surface() != GamepadSurface::DownloadsDrawer;
                            let res = this.controller.toggle_downloads_drawer(open);
                            match res.effect {
                                GamepadUiEffect::OpenDownloadsDrawer => {
                                    this.open_drawer_anim();
                                }
                                GamepadUiEffect::CloseDownloadsDrawer => {
                                    this.close_drawer_anim(ClosingDrawer::Downloads, cx);
                                }
                                _ => {}
                            }
                            this.play_sfx(res.sfx);
                            cx.notify();
                        });
                    },
                    move |window, cx| {
                        settings_btn_entity.update(cx, |this, cx| {
                            if this.is_morphing() {
                                return;
                            }
                            let open = this.controller.surface() != GamepadSurface::SettingsDrawer;
                            let res = this.controller.toggle_settings_drawer(open);
                            match res.effect {
                                GamepadUiEffect::OpenSettingsDrawer => {
                                    this.settings_panel
                                        .update(cx, |p, cx| p.on_drawer_opened(cx));
                                    this.open_drawer_anim();
                                }
                                GamepadUiEffect::CloseSettingsDrawer => {
                                    this.close_drawer_anim(ClosingDrawer::Settings, cx);
                                    this.focus_handle.focus(window, cx);
                                }
                                _ => {}
                            }
                            this.play_sfx(res.sfx);
                            cx.notify();
                        });
                    },
                    move |_, cx| {
                        notifications_btn_entity.update(cx, |this, cx| {
                            if this.is_morphing() {
                                return;
                            }
                            let open =
                                this.controller.surface() != GamepadSurface::NotificationsDrawer;
                            let res = this.controller.toggle_notifications_drawer(open);
                            match res.effect {
                                GamepadUiEffect::OpenNotificationsDrawer => {
                                    this.open_drawer_anim();
                                }
                                GamepadUiEffect::CloseNotificationsDrawer => {
                                    this.notifications_panel
                                        .update(cx, |p, _| p.reset_gamepad_focus());
                                    this.close_drawer_anim(ClosingDrawer::Notifications, cx);
                                }
                                _ => {}
                            }
                            this.play_sfx(res.sfx);
                            cx.notify();
                        });
                    },
                    &t,
                )),
        );

        if surface == GamepadSurface::DownloadsDrawer
            || self.closing_drawer == Some(ClosingDrawer::Downloads)
        {
            let closing = surface != GamepadSurface::DownloadsDrawer;
            let close_entity = cx.entity().clone();
            root = root.child(render_downloads_drawer(
                &self.downloads_panel,
                self.drawer_anim_gen,
                closing,
                move |_, cx| {
                    close_entity.update(cx, |this, cx| {
                        if this.controller.surface() == GamepadSurface::DownloadsDrawer {
                            let res = this.controller.toggle_downloads_drawer(false);
                            this.play_sfx(res.sfx);
                            this.close_drawer_anim(ClosingDrawer::Downloads, cx);
                            cx.notify();
                        }
                    });
                },
                &t,
                cx,
            ));
        }

        if surface == GamepadSurface::SettingsDrawer
            || self.closing_drawer == Some(ClosingDrawer::Settings)
        {
            let closing = surface != GamepadSurface::SettingsDrawer;
            let close_entity = cx.entity().clone();
            root = root.child(render_settings_drawer(
                &self.settings_panel,
                self.drawer_anim_gen,
                closing,
                move |_, cx| {
                    close_entity.update(cx, |this, cx| {
                        if this.controller.surface() == GamepadSurface::SettingsDrawer {
                            let res = this.controller.toggle_settings_drawer(false);
                            this.play_sfx(res.sfx);
                            this.close_drawer_anim(ClosingDrawer::Settings, cx);
                            cx.notify();
                        }
                    });
                },
                &t,
            ));
        }

        if surface == GamepadSurface::NotificationsDrawer
            || self.closing_drawer == Some(ClosingDrawer::Notifications)
        {
            let closing = surface != GamepadSurface::NotificationsDrawer;
            let close_entity = cx.entity().clone();
            root = root.child(render_notifications_drawer(
                &self.notifications_panel,
                self.drawer_anim_gen,
                closing,
                move |_, cx| {
                    close_entity.update(cx, |this, cx| {
                        if this.controller.surface() == GamepadSurface::NotificationsDrawer {
                            let res = this.controller.toggle_notifications_drawer(false);
                            this.notifications_panel
                                .update(cx, |p, _| p.reset_gamepad_focus());
                            this.play_sfx(res.sfx);
                            this.close_drawer_anim(ClosingDrawer::Notifications, cx);
                            cx.notify();
                        }
                    });
                },
                &t,
                cx,
            ));
        }

        let guide_settings_entity = cx.entity().clone();
        // Persistent bottom console controller guide bar painted AFTER drawers so backdrop_blur never blurs it.
        root = root.child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .child(render_controller_guide_bar(
                    surface,
                    current_input_mode(cx),
                    move |_, cx| {
                        guide_settings_entity.update(cx, |this, cx| {
                            if this.is_morphing() {
                                return;
                            }
                            let open = this.controller.surface() != GamepadSurface::SettingsDrawer;
                            let res = this.controller.toggle_settings_drawer(open);
                            match res.effect {
                                GamepadUiEffect::OpenSettingsDrawer => {
                                    this.settings_panel.update(cx, |p, cx| p.on_drawer_opened(cx));
                                    this.open_drawer_anim();
                                }
                                GamepadUiEffect::CloseSettingsDrawer => {
                                    this.close_drawer_anim(ClosingDrawer::Settings, cx);
                                }
                                _ => {}
                            }
                            this.play_sfx(res.sfx);
                            cx.notify();
                        });
                    },
                    &t,
                )),
        );

        root
    }
}

struct ResolvedDetailVersionAndSize {
    version_label: String,
    overview_installed_version: String,
    size_label: String,
}

/// Resolves the detail header `VERSION`, Overview `INSTALLED VERSION`, and `INSTALL SIZE`
/// consistently across both Catalog and Installed card branches.
fn resolve_detail_version_and_size(
    is_installed: bool,
    is_local_game: bool,
    installed_version: &str,
    latest_version: Option<&str>,
    installed_disk_size_bytes: u64,
    catalog_installed_size_bytes: u64,
    catalog_download_size_bytes: u64,
) -> ResolvedDetailVersionAndSize {
    let trimmed_installed = installed_version.trim();
    let installed_display = if trimmed_installed.is_empty() {
        if is_local_game {
            "Local"
        } else {
            "\u{2014}"
        }
    } else {
        trimmed_installed
    };

    let version_label = if is_installed {
        installed_display.to_string()
    } else {
        latest_version
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "0.0.0")
            .unwrap_or("Not Installed")
            .to_string()
    };

    let overview_installed_version = if is_installed {
        installed_display.to_string()
    } else {
        "Not Installed".to_string()
    };

    let effective_disk_size_bytes = if is_installed {
        installed_disk_size_bytes
    } else {
        0
    };
    let size_label = [
        effective_disk_size_bytes,
        catalog_installed_size_bytes,
        catalog_download_size_bytes,
    ]
    .into_iter()
    .find(|&b| b > 0)
    .map(format_bytes)
    .unwrap_or_else(|| "\u{2014}".to_string());

    ResolvedDetailVersionAndSize {
        version_label,
        overview_installed_version,
        size_label,
    }
}

fn map_detail_tab_to_game_setting_tab(tab: GamepadDetailTab) -> Option<GameSettingTab> {
    match tab {
        GamepadDetailTab::Overview => None,
        GamepadDetailTab::Launch => Some(GameSettingTab::Launch),
        GamepadDetailTab::Compatibility => Some(GameSettingTab::Compat),
        GamepadDetailTab::Shader => Some(GameSettingTab::Shader),
        GamepadDetailTab::Manage => Some(GameSettingTab::Manage),
        GamepadDetailTab::Uninstall => Some(GameSettingTab::Uninstall),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn resolve_detail_version_and_size_catalog_not_installed() {
        let resolved = resolve_detail_version_and_size(
            false,
            false,
            "",
            Some("1.7.2"),
            0,
            68 * GB,
            62 * GB,
        );
        assert_eq!(resolved.version_label, "1.7.2");
        assert_eq!(resolved.overview_installed_version, "Not Installed");
        assert_eq!(resolved.size_label, format_bytes(68 * GB));
    }

    #[test]
    fn resolve_detail_version_and_size_fresh_install_queued_or_downloading_sentinel() {
        let resolved = resolve_detail_version_and_size(
            false,
            false,
            "0.0.0",
            Some("1.7.2"),
            0,
            68 * GB,
            62 * GB,
        );
        assert_eq!(resolved.version_label, "1.7.2");
        assert_ne!(resolved.version_label, "0.0.0");
        assert_eq!(resolved.overview_installed_version, "Not Installed");
        assert_eq!(resolved.size_label, format_bytes(68 * GB));
    }

    #[test]
    fn resolve_detail_version_and_size_fresh_install_ignores_partial_disk_size() {
        let resolved = resolve_detail_version_and_size(
            false,
            false,
            "0.0.0",
            Some("1.7.2"),
            15 * GB,
            68 * GB,
            62 * GB,
        );
        assert_eq!(resolved.version_label, "1.7.2");
        assert_eq!(resolved.overview_installed_version, "Not Installed");
        assert_eq!(resolved.size_label, format_bytes(68 * GB));
    }

    #[test]
    fn resolve_detail_version_and_size_installed_with_real_disk_size() {
        let resolved = resolve_detail_version_and_size(
            true,
            false,
            "1.7.2",
            Some("1.7.3"),
            71 * GB,
            68 * GB,
            62 * GB,
        );
        assert_eq!(resolved.version_label, "1.7.2");
        assert_eq!(resolved.overview_installed_version, "1.7.2");
        assert_eq!(resolved.size_label, format_bytes(71 * GB));
    }

    #[test]
    fn resolve_detail_version_and_size_local_game() {
        let empty_ver = resolve_detail_version_and_size(true, true, "  ", None, 25 * GB, 0, 0);
        assert_eq!(empty_ver.version_label, "Local");
        assert_eq!(empty_ver.overview_installed_version, "Local");
        assert_eq!(empty_ver.size_label, format_bytes(25 * GB));

        let with_ver = resolve_detail_version_and_size(true, true, "1.0.5", None, 0, 0, 0);
        assert_eq!(with_ver.version_label, "1.0.5");
        assert_eq!(with_ver.overview_installed_version, "1.0.5");
        assert_eq!(with_ver.size_label, "\u{2014}");
    }

    fn make_install(
        id: &str,
        display_name: &str,
        sort_order: u16,
        last_played_at: Option<u64>,
    ) -> InstallCard {
        InstallCard {
            id: id.to_string(),
            game_id: format!("game-{id}"),
            display_name: display_name.to_string(),
            icon_path: None,
            background_image_path: None,
            installed_version: "1.0.0".to_string(),
            latest_version: "1.0.0".to_string(),
            sort_order,
            is_local_game: false,
            has_custom_background: false,
            last_played_at,
        }
    }

    fn make_catalog_entry(id: &str, title: &str) -> GameEntry {
        GameEntry {
            id: id.to_string(),
            title: title.to_string(),
            description: String::new(),
            icon_url: None,
            background_image_path: None,
            overview: dolphin_domain::GameOverviewMetadata::default(),
            latest_version: "1.0.0".to_string(),
            installed: false,
            download_size_bytes: 0,
            installed_size_bytes: 0,
        }
    }

    #[test]
    fn build_card_refs_sorts_installed_by_last_played_descending_then_sort_order() {
        let mut lib = LibraryEntity::new();
        lib.installs = vec![
            make_install("A", "Alpha", 0, None),
            make_install("B", "Beta", 2, Some(1000)),
            make_install("C", "Gamma", 1, Some(2000)),
        ];
        lib.catalog = vec![make_catalog_entry("D", "Delta")];

        let refs = build_card_refs(&lib);
        assert_eq!(
            refs,
            vec![
                GamepadCardRef::Installed("C".to_string()),
                GamepadCardRef::Installed("B".to_string()),
                GamepadCardRef::Installed("A".to_string()),
                GamepadCardRef::Catalog("D".to_string()),
            ]
        );
    }

    #[test]
    fn resolve_focused_index_for_library_matches_active_install_and_catalog() {
        let mut lib = LibraryEntity::new();
        lib.installs = vec![
            make_install("A", "Alpha", 0, None),
            make_install("B", "Beta", 2, Some(1000)),
            make_install("C", "Gamma", 1, Some(2000)),
        ];
        lib.catalog = vec![make_catalog_entry("D", "Delta")];
        let cards = build_card_refs(&lib);

        lib.active_install_id = Some("B".to_string());
        assert_eq!(resolve_focused_index_for_library(&cards, &lib), Some(1));

        lib.active_install_id = None;
        lib.selected_catalog_game_id = Some("D".to_string());
        assert_eq!(resolve_focused_index_for_library(&cards, &lib), Some(3));
    }

    #[test]
    fn compute_download_ring_progress_returns_live_progress_when_running_or_queued() {
        let mut queue = dolphin_app_state::QueueState::default();
        assert_eq!(compute_download_ring_progress(&queue), None);

        queue.snapshot.queued.push(dolphin_domain::QueueJob {
            id: "job-q".to_string(),
            install_id: "inst-1".to_string(),
            title: "Queued".to_string(),
            progress: 0.0,
            bytes_downloaded: 0,
            total_bytes: 100,
            speed_bps: 0,
        });
        assert_eq!(compute_download_ring_progress(&queue), Some(0.0));

        queue.snapshot.running = Some(dolphin_domain::QueueJob {
            id: "job-r".to_string(),
            install_id: "inst-2".to_string(),
            title: "Running".to_string(),
            progress: 0.42,
            bytes_downloaded: 42,
            total_bytes: 100,
            speed_bps: 10,
        });
        assert_eq!(compute_download_ring_progress(&queue), Some(0.42));
    }

    #[test]
    fn library_sync_does_not_clobber_active_carousel_slide_when_index_matches() {
        assert!(!should_snap_focus_from_library(1, 1));
        assert!(should_snap_focus_from_library(0, 2));
    }
}
