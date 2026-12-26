pub mod detail_view;
pub mod guide_bar;
pub mod home_carousel;
pub mod overview_tab;
pub mod poster_cache;
pub mod top_bar;

pub use crate::global_hud::top_bar::pending_download_count;
pub use overview_tab::validate_official_link_url;

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Render, ScrollDelta, ScrollHandle, ScrollWheelEvent, Styled, Task, TouchPhase, Window, div,
};
use dolphin_app_state::format_bytes;
use dolphin_backend_api::LauncherBackend;
use dolphin_components::focus::{
    FocusCommand, FocusDirection, FocusEngine, FocusGroupHandler, FocusGroupId,
    FocusHandlerOutcome, FocusInputMode, FocusNodeId, FocusScope, FocusScopeId, ScopeLayer,
    is_node_visually_focused, sync_pointer_focus,
};
use dolphin_components::select_dropdown::SelectDropdown;
use dolphin_components::tokens::DesignTokens;
use dolphin_components::{ComponentSfxEvent, LocaleExt, ThemeExt};
use dolphin_domain::{
    ButtonType, GameAction, GameEntry, GameId, GameSettingTab, InstallCard, InstallId,
    QueueCommand, RunningState,
};
use dolphin_gamepad::InputMode;
use dolphin_ui_controllers::gamepad_ui::{
    CardMorphPhase, GamepadDetailTab, GamepadSurface, GamepadUiController, GamepadUiEffect,
};
use dolphin_home_stage::{
    ActiveActionState, primary_button_presentation, resolve_active_action_state,
    should_show_hide_to_tray_button,
};
use dolphin_ui_sfx::{UiSfxEngine, UiSfxKind};

use crate::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use crate::gamepad::{
    current_input_mode, scroll_handle_by_gamepad, set_directional_focus_visible, set_input_mode,
    should_show_focus_ring,
};
use crate::global_hud::{GlobalDrawer, GlobalHud, SettingsPanel};
use crate::home_stage::BackgroundStage;
use crate::library_view::{
    LIBRARY_OVERLAY_ANIM_MS, LIBRARY_OVERLAY_SLIDE_PX, LibraryView, compute_library_overlay_anim,
};
use crate::popups::download_wizard::DownloadGameModal;
use crate::popups::game_settings::GameSettingsModal;
use crate::shared_actions::{
    CheckUpdateTracker, is_check_update_disabled, spawn_check_update, trigger_hide_to_tray,
};

use self::detail_view::{
    DetailViewProps, GAMEPAD_DETAIL_SCOPE, detail_tab_focus_id, render_detail_view,
};
use self::guide_bar::render_controller_guide_bar;
use self::home_carousel::{
    CarouselCardItem, carousel_card_rect_in_viewport, carousel_step_px, carousel_track_offset,
    render_home_carousel,
};
use self::overview_tab::OverviewViewModel;
use self::poster_cache::{PosterCache, PosterKeyCache, load_poster_blocking};
use self::top_bar::render_brand_logo;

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

// Shared Library overlay animation constants/math live in `crate::library_view`.

fn find_card_index_for_library_selection(
    cards: &[GamepadCardRef],
    lib: &dolphin_app_state::LibraryState,
    install_id: Option<&str>,
    game_id: &str,
) -> Option<usize> {
    if let Some(target_install_id) = install_id
        && let Some(idx) = cards
            .iter()
            .position(|c| matches!(c, GamepadCardRef::Installed(id) if id == target_install_id))
    {
        return Some(idx);
    }
    cards.iter().position(|c| match c {
        GamepadCardRef::Installed(id) => lib
            .installs
            .iter()
            .any(|i| i.id == *id && i.game_id == game_id),
        GamepadCardRef::Catalog(gid) => gid == game_id,
    })
}

fn surface_drawer(surface: GamepadSurface) -> Option<GlobalDrawer> {
    match surface {
        GamepadSurface::DownloadsDrawer => Some(GlobalDrawer::Downloads),
        GamepadSurface::SettingsDrawer => Some(GlobalDrawer::Settings),
        GamepadSurface::NotificationsDrawer => Some(GlobalDrawer::Notifications),
        GamepadSurface::Home | GamepadSurface::Detail | GamepadSurface::LibraryOverlay => None,
    }
}

const CAROUSEL_DRAG_CLICK_THRESHOLD_PX: f32 = 12.0;
const CAROUSEL_DROP_MIN_RATIO: f32 = 0.22;
const CAROUSEL_EDGE_RUBBER_BAND_MAX_PX: f32 = 42.0;

/// Clamps raw horizontal drag offset along the entire carousel track with soft elastic
/// rubber-banding past the first or last card — without mutating `focused_index` mid-drag.
pub(crate) fn clamp_carousel_drag_offset(
    raw_offset_px: f32,
    focused_index: usize,
    card_count: usize,
    step_px: f32,
) -> f32 {
    if card_count <= 1 || step_px <= 1.0 {
        return (raw_offset_px * 0.28).clamp(
            -CAROUSEL_EDGE_RUBBER_BAND_MAX_PX,
            CAROUSEL_EDGE_RUBBER_BAND_MAX_PX,
        );
    }

    let max_right_drag = focused_index as f32 * step_px;
    let max_left_drag = -((card_count.saturating_sub(1).saturating_sub(focused_index)) as f32 * step_px);

    if raw_offset_px > max_right_drag {
        let excess = (raw_offset_px - max_right_drag) * 0.28;
        max_right_drag + excess.min(CAROUSEL_EDGE_RUBBER_BAND_MAX_PX)
    } else if raw_offset_px < max_left_drag {
        let excess = (raw_offset_px - max_left_drag) * 0.28;
        max_left_drag + excess.max(-CAROUSEL_EDGE_RUBBER_BAND_MAX_PX)
    } else {
        raw_offset_px
    }
}

/// Resolves the final target card index when a grab-drag or touch swipe is released.
/// Keeps `focused_index` untouched during the drag so hero artwork and card focus never glitch.
pub(crate) fn resolve_carousel_drop_index(
    offset_px: f32,
    focused_index: usize,
    card_count: usize,
    step_px: f32,
) -> usize {
    if card_count <= 1 || step_px <= 1.0 {
        return focused_index.min(card_count.saturating_sub(1));
    }
    if offset_px.abs() < step_px * CAROUSEL_DROP_MIN_RATIO {
        return focused_index.min(card_count.saturating_sub(1));
    }

    let mut steps = (-offset_px / step_px).round() as isize;
    if steps == 0 {
        steps = if offset_px < 0.0 { 1 } else { -1 };
    }
    (focused_index as isize + steps).clamp(0, card_count.saturating_sub(1) as isize) as usize
}

/// Rebuilds the ordered carousel card list and precomputes poster cache keys outside `render()`
/// so frame rendering avoids `std::fs::metadata()` calls and quadratic linear scans.
fn rebuild_poster_projection(
    lib: &dolphin_app_state::LibraryState,
    poster_key_cache: &mut PosterKeyCache,
) -> Vec<GamepadCardRef> {
    let card_refs = build_card_refs(lib);
    let install_by_id: std::collections::HashMap<&str, &InstallCard> = lib
        .installs
        .iter()
        .map(|inst| (inst.id.as_str(), inst))
        .collect();
    let catalog_by_id: std::collections::HashMap<&str, &GameEntry> = lib
        .catalog
        .iter()
        .map(|game| (game.id.as_str(), game))
        .collect();

    let items: Vec<(bool, &str, &str, Option<&str>)> = card_refs
        .iter()
        .filter_map(|card| match card {
            GamepadCardRef::Installed(install_id) => {
                let install = install_by_id.get(install_id.as_str())?;
                let game = catalog_by_id.get(install.game_id.as_str()).copied();
                let image = install
                    .background_image_path
                    .as_deref()
                    .or_else(|| game.and_then(|g| g.background_image_path.as_deref()));
                Some((true, install.id.as_str(), install.game_id.as_str(), image))
            }
            GamepadCardRef::Catalog(game_id) => {
                let game = catalog_by_id.get(game_id.as_str())?;
                Some((
                    false,
                    game.id.as_str(),
                    game.id.as_str(),
                    game.background_image_path.as_deref(),
                ))
            }
        })
        .collect();

    poster_key_cache.rebuild_from_items(items);
    card_refs
}

pub struct GamepadShell {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    session: Entity<SessionEntity>,
    global_hud: Entity<GlobalHud>,
    owns_local_hud: bool,
    settings_panel: Entity<SettingsPanel>,
    controller: GamepadUiController,
    poster_cache: PosterCache,
    cached_card_refs: Vec<GamepadCardRef>,
    poster_key_cache: PosterKeyCache,
    opened_target: Option<GamepadCardRef>,
    preflighted_catalog_games: std::collections::HashSet<String>,
    pending_launches: HashSet<InstallId>,
    check_update: CheckUpdateTracker,
    prev_focused_index: usize,
    focus_anim_gen: usize,
    carousel_drag_start_x: Option<f32>,
    carousel_drag_offset_px: f32,
    carousel_drag_moved: bool,
    carousel_snap_from_offset: Option<f32>,
    carousel_snap_from_virtual_idx: Option<f32>,
    morph_gen: usize,
    morph_timer_task: Option<Task<()>>,
    overview_scroll: ScrollHandle,
    game_settings_modal: Entity<GameSettingsModal>,
    library_view: Entity<LibraryView>,
    library_anim_started_at: Option<Instant>,
    library_anim_opening: bool,
    library_anim_visible: bool,
    library_anim_gen: u64,
    download_game_modal: Option<Entity<DownloadGameModal>>,
    background_stage: Option<Entity<BackgroundStage>>,
    classic_restore_focus: Option<FocusHandle>,
    focus_handle: FocusHandle,
}

impl GamepadShell {
    /// Creates a standalone `GamepadShell` with a local `GlobalHud` (primarily for isolated tests).
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        sfx: Arc<UiSfxEngine>,
        cx: &mut Context<Self>,
    ) -> Self {
        if cx
            .try_global::<dolphin_components::focus::FocusEngine>()
            .is_none()
        {
            dolphin_components::focus::init_focus_engine(cx);
        }
        let global_hud = cx.new({
            let backend = Arc::clone(&backend);
            let library = library.clone();
            let queue = queue.clone();
            let session = session.clone();
            move |cx| {
                let mut hud = GlobalHud::new(backend, library, queue, session, cx);
                hud.set_mode_layout(true, cx);
                hud
            }
        });
        Self::new_inner(
            backend,
            navigation,
            library,
            queue,
            session,
            sfx,
            global_hud,
            true,
            cx,
        )
    }

    /// Creates a `GamepadShell` wired to `RootShell`'s single shared `GlobalHud` instance.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_global_hud(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        sfx: Arc<UiSfxEngine>,
        global_hud: Entity<GlobalHud>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_inner(
            backend,
            navigation,
            library,
            queue,
            session,
            sfx,
            global_hud,
            false,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_inner(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        sfx: Arc<UiSfxEngine>,
        global_hud: Entity<GlobalHud>,
        owns_local_hud: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        if cx.try_global::<dolphin_components::ComponentSfxSink>().is_none() {
            crate::register_ui_sfx_sink(cx, sfx);
        }
        let focus_handle = cx.focus_handle();
        let settings_panel = global_hud.read(cx).settings_panel().clone();
        let overview_scroll = ScrollHandle::new();
        let game_settings_modal = cx.new(|cx| {
            let mut modal = GameSettingsModal::new(
                Arc::clone(&backend),
                navigation.clone(),
                session.clone(),
                library.clone(),
                cx,
            );
            modal.set_embedded_mode(true, cx);
            modal.set_external_scroll(overview_scroll.clone());
            modal
        });

        let (local_proton_dd, local_steamrt_dd, graphics_api_dd, shader_cache_dd) = {
            let gs = game_settings_modal.read(cx);
            (
                gs.local_proton_dropdown().clone(),
                gs.local_steamrt_dropdown().clone(),
                gs.graphics_api_dropdown().clone(),
                gs.shader_cache_size_dropdown().clone(),
            )
        };
        let (language_dd, default_proton_dd, default_steamrt_dd) = {
            let panel = settings_panel.read(cx);
            (
                panel.language_dropdown().clone(),
                panel.local_game_default_proton_dropdown().clone(),
                panel.local_game_default_steamrt_dropdown().clone(),
            )
        };
        Self::wire_dropdown_focus_restore(&local_proton_dd, focus_handle.clone(), false, cx);
        Self::wire_dropdown_focus_restore(&local_steamrt_dd, focus_handle.clone(), false, cx);
        Self::wire_dropdown_focus_restore(&graphics_api_dd, focus_handle.clone(), false, cx);
        Self::wire_dropdown_focus_restore(&shader_cache_dd, focus_handle.clone(), false, cx);
        Self::wire_dropdown_focus_restore(&language_dd, focus_handle.clone(), true, cx);
        Self::wire_dropdown_focus_restore(&default_proton_dd, focus_handle.clone(), true, cx);
        Self::wire_dropdown_focus_restore(&default_steamrt_dd, focus_handle.clone(), true, cx);

        let shell_weak = cx.entity().downgrade();
        let on_game_selected = Rc::new(
            move |install_id: Option<InstallId>,
                  game_id: String,
                  window: &mut Window,
                  cx: &mut App| {
                let _ = shell_weak.update(cx, |this, cx| {
                    this.handle_library_game_selected(install_id, game_id, window, cx);
                });
            },
        );
        let library_view = cx.new({
            let backend = Arc::clone(&backend);
            let library = library.clone();
            let navigation = navigation.clone();
            let session = session.clone();
            let weak_self = cx.entity().downgrade();
            move |cx| {
                let mut view = LibraryView::new_for_gamepad_overlay(
                    backend,
                    library,
                    navigation,
                    session,
                    on_game_selected,
                    cx,
                );
                view.set_on_request_close(move |window, cx| {
                    let _ = weak_self.update(cx, |this, cx| {
                        let _ = this.controller.toggle_library_overlay(false);
                        this.close_library_overlay_visual(cx);
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    });
                });
                view
            }
        });

        cx.observe(&global_hud, |this, _, cx| {
            this.sync_controller_from_global_hud(cx);
            cx.notify();
        })
        .detach();

        if owns_local_hud {
            cx.observe(&navigation, |this, nav_entity, cx| {
                let open_sgdb_settings =
                    nav_entity.update(cx, |nav, _| nav.take_open_steamgriddb_settings());
                if open_sgdb_settings {
                    this.global_hud
                        .update(cx, |hud, cx| hud.open_settings_at_steamgriddb(cx));
                    this.sync_controller_from_global_hud(cx);
                    cx.notify();
                }
                let open_hud_settings =
                    nav_entity.update(cx, |nav, _| nav.take_open_dolphin_hud_settings());
                if open_hud_settings {
                    this.global_hud
                        .update(cx, |hud, cx| hud.open_settings_at_dolphin_hud(cx));
                    this.sync_controller_from_global_hud(cx);
                    cx.notify();
                }
                let open_local_game_settings =
                    nav_entity.update(cx, |nav, _| nav.take_open_local_game_settings());
                if open_local_game_settings {
                    this.global_hud
                        .update(cx, |hud, cx| hud.open_settings_at_local_game(cx));
                    this.sync_controller_from_global_hud(cx);
                    cx.notify();
                }
                let open_hud_lightbox =
                    nav_entity.update(cx, |nav, _| nav.take_open_hud_preview_lightbox());
                if open_hud_lightbox {
                    this.global_hud
                        .update(cx, |hud, cx| hud.open_hud_preview_lightbox(cx));
                    cx.notify();
                }
            })
            .detach();
        }

        cx.observe(&library, |this, library, cx| {
            this.check_update.clear_up_to_date_if_updated(library.read(cx));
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
            this.cached_card_refs =
                rebuild_poster_projection(&lib_snapshot, &mut this.poster_key_cache);
            this.sync_focused_index_from_library(&lib_snapshot);
            if !opened_exists {
                this.opened_target = None;
                this.morph_timer_task = None;
                this.global_hud
                    .update(cx, |hud, cx| hud.set_interactions_blocked(false, cx));
                if let Some(stage) = &this.background_stage {
                    stage.update(cx, |s, cx| s.set_detail_focus(false, cx));
                }
            }
            cx.notify();
        })
        .detach();

        cx.observe(&queue, |_, _, cx| cx.notify()).detach();
        cx.observe(&session, |this, session, cx| {
            let sess = session.read(cx);
            this.pending_launches
                .retain(|id| sess.running_state_for(id) == RunningState::Idle);
            cx.notify();
        })
        .detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        let mut controller = GamepadUiController::new();
        let mut poster_key_cache = PosterKeyCache::default();
        let cached_card_refs = {
            let initial_lib = library.read(cx);
            let initial_cards = rebuild_poster_projection(initial_lib, &mut poster_key_cache);
            if !initial_cards.is_empty() {
                controller.sync_game_count(initial_cards.len(), false);
                if let Some(idx) = resolve_focused_index_for_library(&initial_cards, initial_lib) {
                    controller.set_focused_index(idx, initial_cards.len());
                }
            }
            initial_cards
        };
        let initial_focused_index = controller.focused_index();

        Self {
            backend,
            navigation,
            library,
            queue,
            session,
            global_hud,
            owns_local_hud,
            settings_panel,
            controller,
            poster_cache: PosterCache::new(64),
            cached_card_refs,
            poster_key_cache,
            opened_target: None,
            preflighted_catalog_games: std::collections::HashSet::new(),
            pending_launches: HashSet::new(),
            check_update: CheckUpdateTracker::new(),
            prev_focused_index: initial_focused_index,
            focus_anim_gen: 0,
            carousel_drag_start_x: None,
            carousel_drag_offset_px: 0.0,
            carousel_drag_moved: false,
            carousel_snap_from_offset: None,
            carousel_snap_from_virtual_idx: None,
            morph_gen: 0,
            morph_timer_task: None,
            overview_scroll,
            game_settings_modal,
            library_view,
            library_anim_started_at: None,
            library_anim_opening: false,
            library_anim_visible: false,
            library_anim_gen: 0,
            download_game_modal: None,
            background_stage: None,
            classic_restore_focus: None,
            focus_handle,
        }
    }

    /// Registers `RootShell`'s focus handle so shared `GlobalHud` dropdowns restore focus back
    /// to Classic Desktop Mode rather than an unmounted `GamepadShell` when Gamepad Mode is off.
    pub fn set_classic_restore_focus(&mut self, focus_handle: FocusHandle) {
        self.classic_restore_focus = Some(focus_handle);
    }

    fn resolve_dropdown_restore_focus(
        &self,
        is_shared_hud: bool,
        shell_focus: &FocusHandle,
        cx: &App,
    ) -> Option<FocusHandle> {
        if self.has_open_embedded_dropdown(cx) {
            return None;
        }
        let use_classic = is_shared_hud
            && !self.owns_local_hud
            && !self.session.read(cx).global_settings.gamepad_mode_ui;
        if use_classic {
            if self.global_hud.read(cx).is_editing_text(cx) {
                return None;
            }
            self.classic_restore_focus.clone()
        } else {
            if self.is_editing_any_text(cx) {
                return None;
            }
            Some(shell_focus.clone())
        }
    }

    fn wire_dropdown_focus_restore<T: Clone + 'static>(
        dropdown: &Entity<SelectDropdown<T>>,
        shell_focus: FocusHandle,
        is_shared_hud: bool,
        cx: &mut Context<Self>,
    ) {
        let shell_weak = cx.weak_entity();
        let dd_focus = dropdown.read(cx).focus_handle.clone();
        dropdown.update(cx, |dd, _| {
            let prev_on_close = dd.on_close.clone();
            dd.on_close = Some(Rc::new(move |window, cx| {
                if let Some(ref prev) = prev_on_close {
                    prev(window, cx);
                }
                let shell_focus = shell_focus.clone();
                let dd_focus = dd_focus.clone();
                let shell_weak = shell_weak.clone();
                window.defer(cx, move |window, cx| {
                    let still_on_dropdown_or_none =
                        dd_focus.is_focused(window) || window.focused(cx).is_none();
                    if still_on_dropdown_or_none {
                        let restore_target = shell_weak
                            .read_with(cx, |shell, cx| {
                                shell.resolve_dropdown_restore_focus(
                                    is_shared_hud,
                                    &shell_focus,
                                    cx,
                                )
                            })
                            .ok()
                            .flatten();
                        if let Some(target) = restore_target {
                            target.focus(window, cx);
                        }
                    }
                });
            }));
        });
    }

    pub(crate) fn is_editing_any_text(&self, cx: &App) -> bool {
        self.game_settings_modal.read(cx).is_editing_text(cx)
            || self.global_hud.read(cx).is_editing_text(cx)
    }

    pub(crate) fn has_open_embedded_dropdown(&self, cx: &App) -> bool {
        if self.controller.surface() == GamepadSurface::Detail
            && self.controller.active_detail_tab() != GamepadDetailTab::Overview
        {
            let gs = self.game_settings_modal.read(cx);
            if gs.shader_cache_size_dropdown().read(cx).is_open()
                || gs.graphics_api_dropdown().read(cx).is_open()
                || gs.local_proton_dropdown().read(cx).is_open()
                || gs.local_steamrt_dropdown().read(cx).is_open()
            {
                return true;
            }
        }
        let hud = self.global_hud.read(cx);
        if matches!(hud.active_drawer(), Some(GlobalDrawer::Settings)) {
            let panel = hud.settings_panel().read(cx);
            if panel.language_dropdown().read(cx).is_open()
                || panel.local_game_default_proton_dropdown().read(cx).is_open()
                || panel.local_game_default_steamrt_dropdown().read(cx).is_open()
            {
                return true;
            }
        }
        false
    }

    pub(crate) fn has_focused_open_embedded_dropdown(&self, window: &Window, cx: &App) -> bool {
        if self.controller.surface() == GamepadSurface::Detail
            && self.controller.active_detail_tab() != GamepadDetailTab::Overview
        {
            let gs = self.game_settings_modal.read(cx);
            for focused_open in [
                {
                    let dd = gs.shader_cache_size_dropdown().read(cx);
                    dd.is_open() && dd.focus_handle(cx).is_focused(window)
                },
                {
                    let dd = gs.graphics_api_dropdown().read(cx);
                    dd.is_open() && dd.focus_handle(cx).is_focused(window)
                },
                {
                    let dd = gs.local_proton_dropdown().read(cx);
                    dd.is_open() && dd.focus_handle(cx).is_focused(window)
                },
                {
                    let dd = gs.local_steamrt_dropdown().read(cx);
                    dd.is_open() && dd.focus_handle(cx).is_focused(window)
                },
            ] {
                if focused_open {
                    return true;
                }
            }
        }
        let hud = self.global_hud.read(cx);
        if matches!(hud.active_drawer(), Some(GlobalDrawer::Settings)) {
            let panel = hud.settings_panel().read(cx);
            for focused_open in [
                {
                    let dd = panel.language_dropdown().read(cx);
                    dd.is_open() && dd.focus_handle(cx).is_focused(window)
                },
                {
                    let dd = panel.local_game_default_proton_dropdown().read(cx);
                    dd.is_open() && dd.focus_handle(cx).is_focused(window)
                },
                {
                    let dd = panel.local_game_default_steamrt_dropdown().read(cx);
                    dd.is_open() && dd.focus_handle(cx).is_focused(window)
                },
            ] {
                if focused_open {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn handle_key_down_from_root(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_editing_any_text(cx) || self.has_focused_open_embedded_dropdown(window, cx) {
            return;
        }
        if !self.focus_handle.contains_focused(window, cx) {
            self.focus_handle.focus(window, cx);
        }
        self.on_key_down(event, window, cx);
    }

    /// Idempotently aligns `GamepadUiController`'s drawer surface with `GlobalHud::active_drawer()`
    /// without mutating `GlobalHud` or triggering duplicate SFX.
    pub(crate) fn sync_controller_from_global_hud(&mut self, cx: &mut Context<Self>) {
        let hud_drawer = self.global_hud.read(cx).active_drawer();
        let ctrl_drawer = surface_drawer(self.controller.surface());
        if hud_drawer == ctrl_drawer {
            return;
        }
        if hud_drawer.is_some()
            && (self.controller.surface() == GamepadSurface::LibraryOverlay
                || self.library_anim_visible)
        {
            self.close_library_overlay_visual(cx);
        }
        match hud_drawer {
            Some(GlobalDrawer::Downloads) => {
                let _ = self.controller.toggle_downloads_drawer(true);
            }
            Some(GlobalDrawer::Settings) => {
                let _ = self.controller.toggle_settings_drawer(true);
            }
            Some(GlobalDrawer::Notifications) => {
                let _ = self.controller.toggle_notifications_drawer(true);
            }
            None => match ctrl_drawer {
                Some(GlobalDrawer::Downloads) => {
                    let _ = self.controller.toggle_downloads_drawer(false);
                }
                Some(GlobalDrawer::Settings) => {
                    let _ = self.controller.toggle_settings_drawer(false);
                }
                Some(GlobalDrawer::Notifications) => {
                    let _ = self.controller.toggle_notifications_drawer(false);
                }
                None => {}
            },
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

    pub(crate) fn is_morphing(&self) -> bool {
        matches!(
            self.controller.morph_phase(),
            CardMorphPhase::Expanding | CardMorphPhase::Collapsing
        )
    }

    /// Toggles the Library overlay inside Gamepad Mode, emitting `Confirm` or `Back` once.
    pub(crate) fn toggle_library_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_morphing() {
            return false;
        }
        let open = self.controller.surface() != GamepadSurface::LibraryOverlay;
        let res = self.controller.toggle_library_overlay(open);
        match res.effect {
            GamepadUiEffect::OpenLibraryOverlay => {
                Self::emit_sfx(res.sfx, cx);
                self.open_library_overlay_visual(cx);
                true
            }
            GamepadUiEffect::CloseLibraryOverlay => {
                Self::emit_sfx(res.sfx, cx);
                self.close_library_overlay_visual(cx);
                self.focus_handle.focus(window, cx);
                true
            }
            _ => false,
        }
    }

    /// Scrolls the active `DetailView` unified page container via analog stick `ScrollY`.
    pub(crate) fn scroll_detail_by_gamepad(
        &mut self,
        delta: i8,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.controller.surface() != GamepadSurface::Detail {
            return false;
        }
        let step = cx.tokens().scale.gamepad_scroll_step();
        scroll_handle_by_gamepad(&self.overview_scroll, delta, step);
        cx.notify();
        true
    }

    /// Cycles the active `DetailView` tab by `delta` (`-1` or `1`) silently; `FocusEngine` emits `Move`.
    fn cycle_detail_tab(&mut self, delta: i8, cx: &mut Context<Self>) {
        if self.is_morphing() || !self.controller.opened_is_installed() {
            return;
        }
        let is_local_game = self.opened_is_local_game(cx);
        let tabs = GamepadDetailTab::tabs_for(is_local_game);
        if tabs.len() <= 1 {
            return;
        }
        let active_tab = self.controller.active_detail_tab();
        let cur_idx = tabs.iter().position(|&t| t == active_tab).unwrap_or(0);
        let next_idx = if delta < 0 {
            if cur_idx == 0 {
                tabs.len() - 1
            } else {
                cur_idx - 1
            }
        } else {
            (cur_idx + 1) % tabs.len()
        };
        let next_tab = tabs[next_idx];
        self.select_detail_tab_silent(next_tab, cx);
        let detail_scope = FocusScopeId::from(GAMEPAD_DETAIL_SCOPE);
        let next_node = FocusNodeId::from(detail_tab_focus_id(next_tab));
        cx.global_mut::<FocusEngine>()
            .set_active_node(&detail_scope, &next_node);
    }

    fn opened_is_local_game(&self, cx: &App) -> bool {
        match self.opened_target.as_ref() {
            Some(GamepadCardRef::Installed(install_id)) => self
                .library
                .read(cx)
                .installs
                .iter()
                .find(|i| &i.id == install_id)
                .is_some_and(|i| i.is_local_game),
            _ => false,
        }
    }

    fn select_detail_tab_silent(&mut self, tab: GamepadDetailTab, cx: &mut Context<Self>) {
        if self.is_morphing() {
            return;
        }
        let _ = self.controller.set_detail_tab(tab);
        self.scroll_overview_to_top();
        if let Some(mapped) = map_detail_tab_to_game_setting_tab(tab) {
            self.game_settings_modal.update(cx, |modal, cx| {
                modal.set_active_tab(mapped, cx);
            });
        }
        cx.notify();
    }

    fn collapse_detail_silent(&mut self, cx: &mut Context<Self>) {
        if self.is_morphing() || self.controller.surface() != GamepadSurface::Detail {
            return;
        }
        let _ = self.controller.begin_collapse_detail();
        if cx.try_global::<FocusEngine>().is_some() {
            cx.global_mut::<FocusEngine>()
                .unmount_scope(&FocusScopeId::from(GAMEPAD_DETAIL_SCOPE));
        }
        self.start_morph_timer(true, cx);
        cx.notify();
    }

    pub fn active_surface(&self) -> GamepadSurface {
        self.controller.surface()
    }

    pub fn morph_phase(&self) -> CardMorphPhase {
        self.controller.morph_phase()
    }

    pub fn focused_index(&self) -> usize {
        self.controller.focused_index()
    }

    pub fn active_detail_tab(&self) -> GamepadDetailTab {
        self.controller.active_detail_tab()
    }

    pub fn game_settings_modal(&self) -> &Entity<GameSettingsModal> {
        &self.game_settings_modal
    }

    pub fn settings_panel(&self) -> &Entity<SettingsPanel> {
        &self.settings_panel
    }

    pub fn global_hud(&self) -> &Entity<GlobalHud> {
        &self.global_hud
    }

    pub fn library_view(&self) -> &Entity<LibraryView> {
        &self.library_view
    }

    pub fn reset_overlays(&mut self, cx: &mut Context<Self>) {
        self.controller = GamepadUiController::new();
        self.opened_target = None;
        self.scroll_overview_to_top();
        self.library_view
            .update(cx, |v, cx| v.clear_gamepad_focus(cx));
        self.library_anim_gen = self.library_anim_gen.wrapping_add(1);
        self.library_anim_started_at = None;
        self.library_anim_opening = false;
        self.library_anim_visible = false;
        self.pending_launches.clear();
        self.check_update = CheckUpdateTracker::new();
        let lib_snapshot = self.library.read(cx).0.clone();
        self.sync_focused_index_from_library(&lib_snapshot);
        self.prev_focused_index = self.controller.focused_index();
        self.morph_timer_task = None;
        self.global_hud.update(cx, |hud, cx| {
            hud.set_interactions_blocked(false, cx);
            hud.reset_drawer_immediate(cx);
        });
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
            self.carousel_snap_from_offset = None;
            self.carousel_snap_from_virtual_idx = None;
            self.focus_anim_gen = self.focus_anim_gen.wrapping_add(1);
        }
    }

    fn apply_carousel_focus_index(
        &mut self,
        next_idx: usize,
        emit_sfx: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let cards = build_card_refs(self.library.read(cx));
        let card_count = cards.len();
        if card_count == 0 || next_idx >= card_count {
            return false;
        }
        let prev = self.controller.focused_index();
        if prev == next_idx {
            return false;
        }
        if let Some(sfx) = self.controller.set_focused_index(next_idx, card_count) {
            self.note_focus_changed(prev, next_idx);
            if let Some(card) = cards.get(next_idx) {
                self.sync_selected_card(card, cx);
            }
            if emit_sfx {
                Self::emit_sfx(Some(sfx), cx);
            }
            return true;
        }
        false
    }

    /// Handles directional commands for the virtualized `gamepad.carousel` group.
    /// Returns `Ignored` for `Up` so `FocusGroup` spillover transitions to `gamepad.topbar`.
    fn handle_carousel_virtual_command(
        &mut self,
        cmd: dolphin_components::focus::FocusCommand,
        cx: &mut Context<Self>,
    ) -> FocusHandlerOutcome {
        if self.is_morphing() || self.controller.surface() != GamepadSurface::Home {
            return FocusHandlerOutcome::ConsumedSilent;
        }
        let card_count = build_card_refs(self.library.read(cx)).len();
        let focused = self.controller.focused_index();
        match cmd {
            dolphin_components::focus::FocusCommand::Navigate(FocusDirection::Left) => {
                if focused > 0 && self.apply_carousel_focus_index(focused - 1, false, cx) {
                    cx.notify();
                    FocusHandlerOutcome::Consumed(ComponentSfxEvent::Move)
                } else {
                    FocusHandlerOutcome::ConsumedSilent
                }
            }
            dolphin_components::focus::FocusCommand::Navigate(FocusDirection::Right) => {
                if focused + 1 < card_count
                    && self.apply_carousel_focus_index(focused + 1, false, cx)
                {
                    cx.notify();
                    FocusHandlerOutcome::Consumed(ComponentSfxEvent::Move)
                } else {
                    FocusHandlerOutcome::ConsumedSilent
                }
            }
            dolphin_components::focus::FocusCommand::Navigate(FocusDirection::Up) => {
                FocusHandlerOutcome::Ignored
            }
            dolphin_components::focus::FocusCommand::Navigate(FocusDirection::Down) => {
                FocusHandlerOutcome::ConsumedSilent
            }
            _ => FocusHandlerOutcome::Ignored,
        }
    }

    fn handle_carousel_drag_start(&mut self, ev: &MouseDownEvent, _cx: &mut Context<Self>) {
        if self.controller.surface() != GamepadSurface::Home
            || self.controller.morph_phase() != CardMorphPhase::Closed
        {
            return;
        }
        self.carousel_drag_start_x = Some(f32::from(ev.position.x));
        self.carousel_drag_offset_px = 0.0;
        self.carousel_drag_moved = false;
    }

    fn handle_carousel_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(start_x) = self.carousel_drag_start_x else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left)
            || self.controller.surface() != GamepadSurface::Home
            || self.controller.morph_phase() != CardMorphPhase::Closed
        {
            self.finish_carousel_drag(cx);
            return;
        }

        let cur_x = f32::from(ev.position.x);
        let raw_dx = cur_x - start_x;
        if !self.carousel_drag_moved {
            if raw_dx.abs() < CAROUSEL_DRAG_CLICK_THRESHOLD_PX {
                return;
            }
            self.carousel_drag_moved = true;
            self.carousel_snap_from_offset = None;
            self.carousel_snap_from_virtual_idx = None;
        }

        let effective_dx = raw_dx - raw_dx.signum() * CAROUSEL_DRAG_CLICK_THRESHOLD_PX;
        let step_px = carousel_step_px(cx.tokens());
        let card_count = build_card_refs(self.library.read(cx)).len();
        let focused = self.controller.focused_index();
        self.carousel_drag_offset_px =
            clamp_carousel_drag_offset(effective_dx, focused, card_count, step_px);
        cx.notify();
    }

    fn finish_carousel_drag(&mut self, cx: &mut Context<Self>) {
        let was_pointer_down = self.carousel_drag_start_x.take().is_some();
        let offset = self.carousel_drag_offset_px;
        if offset.abs() <= 0.5 {
            self.carousel_drag_offset_px = 0.0;
            if was_pointer_down && self.carousel_drag_moved {
                cx.notify();
            }
            return;
        }
        self.carousel_drag_offset_px = 0.0;
        let t = *cx.tokens();
        let step_px = carousel_step_px(&t).max(1.0);
        let card_count = build_card_refs(self.library.read(cx)).len();
        let focused = self.controller.focused_index();
        let release_track_offset = carousel_track_offset(focused, &t) - offset;
        let release_virtual_idx = (focused as f32 - offset / step_px)
            .clamp(0.0, card_count.saturating_sub(1) as f32);
        let target_idx = resolve_carousel_drop_index(offset, focused, card_count, step_px);

        let changed = self.apply_carousel_focus_index(target_idx, true, cx);
        // Always animate track & card scale smoothly from the exact release point (never jump back!)
        self.carousel_snap_from_offset = Some(release_track_offset);
        self.carousel_snap_from_virtual_idx = Some(release_virtual_idx);
        if !changed {
            self.prev_focused_index = focused;
            self.focus_anim_gen = self.focus_anim_gen.wrapping_add(1);
        }
        cx.notify();
    }

    fn handle_carousel_mouse_up(&mut self, cx: &mut Context<Self>) {
        self.finish_carousel_drag(cx);
    }

    fn handle_carousel_scroll_wheel(&mut self, ev: &ScrollWheelEvent, cx: &mut Context<Self>) {
        if self.controller.surface() != GamepadSurface::Home
            || self.controller.morph_phase() != CardMorphPhase::Closed
        {
            return;
        }
        let step_px = carousel_step_px(cx.tokens());
        let card_count = build_card_refs(self.library.read(cx)).len();
        if card_count <= 1 {
            return;
        }
        let focused = self.controller.focused_index();

        match ev.delta {
            ScrollDelta::Pixels(delta) => {
                let dx = f32::from(delta.x);
                let dy = f32::from(delta.y);
                let primary = if dx.abs() >= dy.abs() { dx } else { dy };
                if matches!(ev.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    self.finish_carousel_drag(cx);
                    return;
                }
                let next_raw = self.carousel_drag_offset_px + primary;
                self.carousel_drag_offset_px =
                    clamp_carousel_drag_offset(next_raw, focused, card_count, step_px);
                cx.notify();
            }
            ScrollDelta::Lines(lines) => {
                let primary = if lines.x.abs() > 0.01 { lines.x } else { lines.y };
                let step = if primary < 0.0 {
                    1isize
                } else if primary > 0.0 {
                    -1isize
                } else {
                    0
                };
                if step != 0 {
                    let next_idx = (focused as isize + step)
                        .clamp(0, card_count.saturating_sub(1) as isize) as usize;
                    if self.apply_carousel_focus_index(next_idx, true, cx) {
                        cx.notify();
                    }
                }
            }
        }
    }

    pub fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_morphing() {
            return true;
        }
        match self.controller.surface() {
            GamepadSurface::Home => false,
            GamepadSurface::Detail => {
                let engine = cx.try_global::<FocusEngine>();
                let focus_trapped = engine.is_some_and(|e| {
                    e.is_capturing_text_or_grab()
                        || matches!(
                            e.top_scope_layer(),
                            Some(ScopeLayer::Dialog | ScopeLayer::Popup)
                        )
                });
                if !focus_trapped
                    && self.controller.active_detail_tab() != GamepadDetailTab::Overview
                    && self
                        .game_settings_modal
                        .update(cx, |m, cx| m.dismiss_back_capture(cx))
                {
                    Self::emit_sfx(Some(UiSfxKind::Back), cx);
                    cx.notify();
                    return true;
                }
                let handled = FocusEngine::dispatch_command(
                    dolphin_components::focus::FocusCommand::Back,
                    FocusInputMode::Keyboard,
                    window,
                    cx,
                )
                .handled;
                cx.notify();
                handled
            }
            GamepadSurface::DownloadsDrawer
            | GamepadSurface::SettingsDrawer
            | GamepadSurface::NotificationsDrawer => {
                let handled = FocusEngine::dispatch_command(
                    dolphin_components::focus::FocusCommand::Back,
                    FocusInputMode::Keyboard,
                    window,
                    cx,
                )
                .handled;
                self.sync_controller_from_global_hud(cx);
                cx.notify();
                handled
            }
            GamepadSurface::LibraryOverlay => {
                let was_capturing = self.library_view.read(cx).is_capturing_back(window, cx);
                let handled = FocusEngine::dispatch_command(
                    dolphin_components::focus::FocusCommand::Back,
                    FocusInputMode::Keyboard,
                    window,
                    cx,
                )
                .handled;
                if was_capturing || !handled {
                    if !handled {
                        let res = self.controller.toggle_library_overlay(false);
                        Self::emit_sfx(res.sfx.or(Some(UiSfxKind::Back)), cx);
                        self.close_library_overlay_visual(cx);
                    }
                    self.focus_handle.focus(window, cx);
                    cx.notify();
                    return true;
                }
                cx.notify();
                true
            }
        }
    }

    fn start_library_overlay_anim(&mut self, opening: bool, cx: &mut Context<Self>) {
        self.library_anim_gen = self.library_anim_gen.wrapping_add(1);
        let anim_gen = self.library_anim_gen;
        self.library_anim_opening = opening;
        self.library_anim_started_at = Some(Instant::now());
        if opening {
            self.library_anim_visible = true;
        }
        cx.spawn(async move |weak_self, cx| {
            let frame_step = Duration::from_millis(16);
            loop {
                cx.background_executor().timer(frame_step).await;
                let keep_running = weak_self
                    .update(cx, |this, cx| {
                        if this.library_anim_gen != anim_gen {
                            return false;
                        }
                        let elapsed_ms = this
                            .library_anim_started_at
                            .map(|t| t.elapsed().as_secs_f32() * 1000.0)
                            .unwrap_or(LIBRARY_OVERLAY_ANIM_MS);
                        if elapsed_ms >= LIBRARY_OVERLAY_ANIM_MS {
                            this.library_anim_started_at = None;
                            if !this.library_anim_opening {
                                this.library_anim_visible = false;
                            }
                            cx.notify();
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
            }
        })
        .detach();
    }

    fn open_library_overlay_visual(&mut self, cx: &mut Context<Self>) {
        self.global_hud.update(cx, |hud, cx| hud.close_drawer(cx));
        self.library_view.update(cx, |v, cx| {
            v.set_scope_active(true);
            v.reset_for_overlay_open(cx);
        });
        self.start_library_overlay_anim(true, cx);
    }

    fn close_library_overlay_visual(&mut self, cx: &mut Context<Self>) {
        self.library_view.update(cx, |v, cx| {
            v.set_scope_active(false);
            v.clear_gamepad_focus(cx);
        });
        if let Some(_engine) = cx.try_global::<FocusEngine>() {
            cx.global_mut::<FocusEngine>()
                .unmount_scope(&FocusScopeId::from("library_view"));
        }
        if self.library_anim_visible {
            self.start_library_overlay_anim(false, cx);
        }
    }

    /// Opens an installed game's Detail View directly on its settings tab (`Launch` for catalog
    /// games, `LocalRuntime` for local games) and closes any active drawers/overlays.
    pub fn open_settings_for_install(&mut self, install_id: &str, cx: &mut Context<Self>) {
        self.reset_overlays(cx);
        let cards = build_card_refs(self.library.read(cx));
        let Some(idx) = cards
            .iter()
            .position(|c| matches!(c, GamepadCardRef::Installed(id) if id == install_id))
        else {
            return;
        };
        let (is_installed, is_local_game) = self
            .library
            .read(cx)
            .installs
            .iter()
            .find(|i| i.id == install_id)
            .map(|i| (i.is_local_game || i.installed_version != "0.0.0", i.is_local_game))
            .unwrap_or((false, false));

        let prev = self.controller.focused_index();
        self.controller.set_focused_index(idx, cards.len());
        self.note_focus_changed(prev, idx);

        let card = GamepadCardRef::Installed(install_id.to_string());
        if self.controller.surface() != GamepadSurface::Detail {
            let res = self.controller.enter_detail_for(cards.len(), is_installed);
            Self::emit_sfx(res.sfx, cx);
            self.open_detail_for_card(&card, cx);
        } else {
            self.opened_target = Some(card.clone());
            self.sync_selected_card(&card, cx);
            self.controller.set_opened_is_installed(is_installed);
        }

        let target_tab = if is_local_game {
            GamepadDetailTab::LocalRuntime
        } else {
            GamepadDetailTab::Launch
        };
        let modal_tab = if is_local_game {
            GameSettingTab::LocalRuntime
        } else {
            GameSettingTab::Launch
        };
        self.controller.set_detail_tab(target_tab);
        self.game_settings_modal.update(cx, |modal, cx| {
            modal.sync_for_install(install_id, modal_tab, cx);
        });
        cx.global_mut::<FocusEngine>().set_active_node(
            &FocusScopeId::from(GAMEPAD_DETAIL_SCOPE),
            &FocusNodeId::from(detail_tab_focus_id(target_tab)),
        );
        cx.notify();
    }

    fn open_detail_for_card(&mut self, card: &GamepadCardRef, cx: &mut Context<Self>) {
        self.prev_focused_index = self.controller.focused_index();
        self.scroll_overview_to_top();
        let mut target_tab = GamepadDetailTab::Overview;
        match card {
            GamepadCardRef::Installed(install_id) => {
                let (is_installed, is_local_game) = self
                    .library
                    .read(cx)
                    .installs
                    .iter()
                    .find(|i| i.id == *install_id)
                    .map(|i| (i.is_local_game || i.installed_version != "0.0.0", i.is_local_game))
                    .unwrap_or((false, false));
                self.controller.set_opened_is_installed(is_installed);
                self.opened_target = Some(card.clone());
                self.sync_selected_card(card, cx);
                self.game_settings_modal.update(cx, |modal, cx| {
                    modal.sync_for_install(
                        install_id,
                        if is_local_game {
                            GameSettingTab::LocalRuntime
                        } else {
                            GameSettingTab::Launch
                        },
                        cx,
                    );
                });
                self.start_morph_timer(false, cx);
                if is_local_game {
                    self.controller.set_detail_tab(GamepadDetailTab::LocalRuntime);
                    target_tab = GamepadDetailTab::LocalRuntime;
                }
            }
            GamepadCardRef::Catalog(game_id) => {
                self.controller.set_opened_is_installed(false);
                self.opened_target = Some(card.clone());
                self.sync_selected_card(card, cx);
                self.start_morph_timer(false, cx);
                if self.preflighted_catalog_games.insert(game_id.clone()) {
                    let backend = Arc::clone(&self.backend);
                    let gid = game_id.clone();
                    cx.background_executor()
                        .spawn(async move {
                            let _ = backend.resolve_game_preflight(&gid, "").await;
                        })
                        .detach();
                }
            }
        }
        cx.global_mut::<FocusEngine>().set_active_node(
            &FocusScopeId::from(GAMEPAD_DETAIL_SCOPE),
            &FocusNodeId::from(detail_tab_focus_id(target_tab)),
        );
    }

    fn handle_library_game_selected(
        &mut self,
        install_id: Option<InstallId>,
        game_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cards = build_card_refs(self.library.read(cx));
        let target_idx = find_card_index_for_library_selection(
            &cards,
            self.library.read(cx),
            install_id.as_deref(),
            &game_id,
        );

        let close_res = self.controller.toggle_library_overlay(false);
        self.close_library_overlay_visual(cx);
        self.focus_handle.focus(window, cx);

        let Some(idx) = target_idx else {
            Self::emit_sfx(close_res.sfx, cx);
            cx.notify();
            return;
        };
        let Some(card) = cards.get(idx).cloned() else {
            Self::emit_sfx(close_res.sfx, cx);
            cx.notify();
            return;
        };

        if self.controller.surface() == GamepadSurface::Detail
            && idx == self.controller.focused_index()
        {
            Self::emit_sfx(close_res.sfx, cx);
            cx.notify();
            return;
        }

        let prev = self.controller.focused_index();
        self.controller.set_focused_index(idx, cards.len());
        self.note_focus_changed(prev, idx);

        let is_installed = match &card {
            GamepadCardRef::Installed(id) => self
                .library
                .read(cx)
                .installs
                .iter()
                .find(|i| i.id == *id)
                .is_some_and(|i| i.is_local_game || i.installed_version != "0.0.0"),
            GamepadCardRef::Catalog(_) => false,
        };
        let _ = self.controller.enter_detail_for(cards.len(), is_installed);
        self.open_detail_for_card(&card, cx);
        cx.notify();
    }

    fn open_focused_card_detail_silent(&mut self, cx: &mut Context<Self>) {
        if self.is_morphing() || self.controller.surface() != GamepadSurface::Home {
            return;
        }
        let cards = build_card_refs(self.library.read(cx));
        let idx = self.controller.focused_index();
        let Some(card) = cards.get(idx).cloned() else {
            return;
        };
        let is_installed = match &card {
            GamepadCardRef::Installed(id) => self
                .library
                .read(cx)
                .installs
                .iter()
                .find(|i| i.id == *id)
                .is_some_and(|i| i.is_local_game || i.installed_version != "0.0.0"),
            GamepadCardRef::Catalog(_) => false,
        };
        let _ = self.controller.enter_detail_for(cards.len(), is_installed);
        self.open_detail_for_card(&card, cx);
        cx.notify();
    }

    fn scroll_overview_to_top(&self) {
        self.overview_scroll
            .set_offset(gpui::Point::new(gpui::Pixels::ZERO, gpui::Pixels::ZERO));
    }

    fn start_morph_timer(&mut self, clear_opened_on_finish: bool, cx: &mut Context<Self>) {
        if let Some(stage) = &self.background_stage {
            stage.update(cx, |s, cx| s.set_detail_focus(!clear_opened_on_finish, cx));
        }
        self.global_hud
            .update(cx, |hud, cx| hud.set_interactions_blocked(true, cx));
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
                this.global_hud
                    .update(cx, |hud, cx| hud.set_interactions_blocked(false, cx));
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

    fn emit_sfx(sfx: Option<UiSfxKind>, cx: &App) {
        if let Some(kind) = sfx {
            let ev = match kind {
                UiSfxKind::Move => ComponentSfxEvent::Move,
                UiSfxKind::Focus => ComponentSfxEvent::Focus,
                UiSfxKind::Confirm => ComponentSfxEvent::Confirm,
                UiSfxKind::Back => ComponentSfxEvent::Back,
                UiSfxKind::Play => ComponentSfxEvent::Play,
                UiSfxKind::ToggleOn => ComponentSfxEvent::ToggleOn,
                UiSfxKind::ToggleOff => ComponentSfxEvent::ToggleOff,
                UiSfxKind::MenuOpen => ComponentSfxEvent::MenuOpen,
            };
            dolphin_components::emit_component_sfx(cx, ev);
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

    fn trigger_primary_cta(&mut self, emit_sfx: bool, cx: &mut Context<Self>) {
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
                                if emit_sfx {
                                    dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                                }
                                let fut = self.backend.queue_command(QueueCommand::Resume(job_id));
                                self.dispatch_backend_error_toast(fut, cx);
                            }
                            Some(GameAction::Pause) => {
                                if emit_sfx {
                                    dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                                }
                                let fut = self.backend.queue_command(QueueCommand::Pause(job_id));
                                self.dispatch_backend_error_toast(fut, cx);
                            }
                            _ => {}
                        }
                        return;
                    }
                }
                if emit_sfx {
                    dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                }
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
                let running_state = self.session.read(cx).running_state_for(&install.id);
                let is_launch_pending = self.pending_launches.contains(&install.id);
                let effective_running = if action_state.button_type == ButtonType::Launch
                    && running_state == RunningState::Idle
                    && is_launch_pending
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
                        if is_launch_pending
                            || self.check_update.is_checking()
                            || running_state != RunningState::Idle
                        {
                            return;
                        }
                        self.pending_launches.insert(install.id.clone());
                        self.check_update.clear_up_to_date();
                        if emit_sfx {
                            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Play);
                        }
                        let launched_id = install.id.clone();
                        let fut = self
                            .backend
                            .trigger_game_action(&install.id, GameAction::Launch);
                        let session = self.session.clone();
                        let task = cx.background_executor().spawn(fut);
                        cx.spawn(async move |weak_self, cx| {
                            let res = task.await;
                            let _ = weak_self.update(cx, |this, cx| {
                                this.pending_launches.remove(&launched_id);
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
                        if emit_sfx {
                            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Back);
                        }
                        let fut = self
                            .backend
                            .trigger_game_action(&install.id, GameAction::Cancel);
                        self.dispatch_backend_error_toast(fut, cx);
                    }
                    Some(GameAction::Update) => {
                        if emit_sfx {
                            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                        }
                        let fut = self
                            .backend
                            .trigger_game_action(&install.id, GameAction::Update);
                        self.dispatch_backend_error_toast(fut, cx);
                    }
                    Some(GameAction::Download) => {
                        if emit_sfx {
                            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                        }
                        self.open_download_modal(install.game_id.clone(), false, cx);
                    }
                    Some(GameAction::Resume) => {
                        if let Some(job_id) = action_state.active_job_id {
                            if emit_sfx {
                                dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                            }
                            let fut = self.backend.queue_command(QueueCommand::Resume(job_id));
                            self.dispatch_backend_error_toast(fut, cx);
                        }
                    }
                    Some(GameAction::Pause) => {
                        if let Some(job_id) = action_state.active_job_id {
                            if emit_sfx {
                                dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
                            }
                            let fut = self.backend.queue_command(QueueCommand::Pause(job_id));
                            self.dispatch_backend_error_toast(fut, cx);
                        }
                    }
                    Some(GameAction::CheckUpdate) | None => {}
                }
            }
        }
    }

    fn start_check_update(&mut self, emit_sfx: bool, cx: &mut Context<Self>) {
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
        let running_state = self.session.read(cx).running_state_for(&install.id);
        let is_launch_pending = self.pending_launches.contains(&install.id);
        let check_update_disabled = is_check_update_disabled(
            self.check_update.is_checking(),
            is_launch_pending,
            action_state.button_type,
            running_state,
        );
        if check_update_disabled {
            return;
        }

        self.check_update.begin(install_id.clone());
        if emit_sfx {
            Self::emit_sfx(Some(UiSfxKind::Confirm), cx);
        }
        cx.notify();

        let checked_id = install_id.clone();
        spawn_check_update(
            Arc::clone(&self.backend),
            self.session.clone(),
            install_id,
            cx,
            move |this, succeeded, cx| {
                let library = this.library.clone();
                this.check_update
                    .finish(&checked_id, succeeded, &library, cx, |v| &mut v.check_update);
                cx.notify();
            },
        );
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
        if self.controller.surface() != GamepadSurface::LibraryOverlay
            && self.library_view.read(cx).is_capturing_back(window, cx)
        {
            self.focus_handle.focus(window, cx);
        }
        let library_capturing = self.controller.surface() == GamepadSurface::LibraryOverlay
            && self.library_view.read(cx).is_capturing_back(window, cx);
        let (engine_editing_text, slider_grabbed) = cx
            .try_global::<FocusEngine>()
            .map(|e| (e.is_capturing_text(), e.is_capturing_text_or_grab() && !e.is_capturing_text()))
            .unwrap_or((false, false));
        let is_editing = self.is_editing_any_text(cx) || library_capturing || engine_editing_text;
        let dropdown_focused = self.has_focused_open_embedded_dropdown(window, cx);
        if (is_editing || dropdown_focused) && key != "escape" {
            return;
        }
        if key != "escape" && !self.focus_handle.contains_focused(window, cx) {
            return;
        }
        let has_modifiers = event.keystroke.modifiers.control
            || event.keystroke.modifiers.alt
            || event.keystroke.modifiers.platform;
        if !has_modifiers && !self.is_morphing() && !slider_grabbed {
            let detail_capturing = self.controller.surface() == GamepadSurface::Detail
                && self.controller.active_detail_tab() != GamepadDetailTab::Overview
                && self.game_settings_modal.read(cx).is_capturing_back(cx);
            let settings_confirming = self.controller.surface() == GamepadSurface::SettingsDrawer
                && (self.global_hud.read(cx).has_inline_confirmation(cx)
                    || self.global_hud.read(cx).is_capturing_back(cx));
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
                            if self.library_anim_visible {
                                self.close_library_overlay_visual(cx);
                            }
                            self.global_hud
                                .update(cx, |hud, cx| hud.open_drawer(GlobalDrawer::Settings, cx));
                        }
                        GamepadUiEffect::CloseSettingsDrawer => {
                            self.global_hud.update(cx, |hud, cx| hud.close_drawer(cx));
                            self.focus_handle.focus(window, cx);
                        }
                        _ => {}
                    }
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
                            if self.library_anim_visible {
                                self.close_library_overlay_visual(cx);
                            }
                            self.global_hud
                                .update(cx, |hud, cx| hud.open_drawer(GlobalDrawer::Downloads, cx));
                        }
                        GamepadUiEffect::CloseDownloadsDrawer => {
                            self.global_hud.update(cx, |hud, cx| hud.close_drawer(cx));
                            self.focus_handle.focus(window, cx);
                        }
                        _ => {}
                    }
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
                            if self.library_anim_visible {
                                self.close_library_overlay_visual(cx);
                            }
                            self.global_hud.update(cx, |hud, cx| {
                                hud.open_drawer(GlobalDrawer::Notifications, cx)
                            });
                        }
                        GamepadUiEffect::CloseNotificationsDrawer => {
                            self.global_hud.update(cx, |hud, cx| hud.close_drawer(cx));
                            self.focus_handle.focus(window, cx);
                        }
                        _ => {}
                    }
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "l" => {
                    if detail_capturing || settings_confirming {
                        if detail_capturing && was_nav_visible {
                            set_directional_focus_visible(true, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    if self.toggle_library_overlay(window, cx) {
                        cx.stop_propagation();
                    }
                    return;
                }
                _ => {}
            }
        }
        if self.is_morphing() {
            return;
        }
        let focus_cmd = match key {
            "left" => Some(dolphin_components::focus::FocusCommand::Navigate(
                FocusDirection::Left,
            )),
            "right" => Some(dolphin_components::focus::FocusCommand::Navigate(
                FocusDirection::Right,
            )),
            "up" => Some(dolphin_components::focus::FocusCommand::Navigate(
                FocusDirection::Up,
            )),
            "down" => Some(dolphin_components::focus::FocusCommand::Navigate(
                FocusDirection::Down,
            )),
            "enter" | "space" => Some(dolphin_components::focus::FocusCommand::Activate),
            "escape" | "backspace" => Some(dolphin_components::focus::FocusCommand::Back),
            _ => None,
        };
        if let Some(cmd) = focus_cmd {
            // Handle `gamepad.carousel` navigation directly on `self` because `FocusEngine`'s
            // synchronous `virtual_handler` calls `GamepadShell::update`, which panics while
            // `on_key_down` already holds an exclusive borrow on `self`.
            let home_scope = FocusScopeId::from("gamepad_home");
            let carousel_node = FocusNodeId::from("gamepad.carousel.active");
            let on_carousel = matches!(cmd, FocusCommand::Navigate(_))
                && cx.try_global::<FocusEngine>().is_some_and(|e| {
                    e.top_scope_id() == Some(&home_scope)
                        && e.active_node(&home_scope) == Some(&carousel_node)
                });
            if on_carousel {
                cx.global_mut::<FocusEngine>()
                    .set_input_mode(FocusInputMode::Keyboard);
                match self.handle_carousel_virtual_command(cmd, cx) {
                    FocusHandlerOutcome::Consumed(sfx) => {
                        dolphin_components::emit_component_sfx(cx, sfx);
                        window.refresh();
                        cx.notify();
                    }
                    FocusHandlerOutcome::ConsumedSilent => {
                        window.refresh();
                    }
                    FocusHandlerOutcome::Ignored => {
                        if cmd == FocusCommand::Navigate(FocusDirection::Up)
                            && cx.global_mut::<FocusEngine>().focus_group(
                                &home_scope,
                                &FocusGroupId::from("gamepad.topbar"),
                            )
                        {
                            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Focus);
                            window.refresh();
                            cx.notify();
                        }
                    }
                }
                cx.stop_propagation();
                return;
            }
            let res = FocusEngine::dispatch_command(cmd, FocusInputMode::Keyboard, window, cx);
            self.sync_controller_from_global_hud(cx);
            if res.handled {
                cx.notify();
                cx.stop_propagation();
            }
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
        if self.controller.surface() != GamepadSurface::LibraryOverlay
            && self.library_view.read(cx).is_capturing_back(window, cx)
        {
            self.focus_handle.focus(window, cx);
        }
        let t = *cx.global::<DesignTokens>();
        let viewport = window.viewport_size();
        let viewport_w = f32::from(viewport.width).max(t.scale.window_min_width_px);
        let viewport_h = f32::from(viewport.height).max(t.scale.window_min_height_px);

        // Kick off lazy background poster decoding using precomputed metadata keys so
        // render() never performs std::fs::metadata() syscalls or O(N^2) scans.
        let missing_posters: Vec<(String, Option<String>)> = self
            .cached_card_refs
            .iter()
            .filter_map(|card| {
                let (is_installed, id) = match card {
                    GamepadCardRef::Installed(install_id) => (true, install_id.as_str()),
                    GamepadCardRef::Catalog(game_id) => (false, game_id.as_str()),
                };
                let entry = self.poster_key_cache.get(is_installed, id)?;
                if self.poster_cache.is_known(&entry.cache_key) {
                    None
                } else {
                    Some((entry.cache_key.clone(), entry.image_path.clone()))
                }
            })
            .collect();

        for (key, image) in &missing_posters {
            self.ensure_poster_loaded(key, image.as_deref(), cx);
        }

        let lib = self.library.read(cx);
        let queue = self.queue.read(cx);
        let sess = self.session.read(cx);
        let global_running_state = sess.running_state;
        let after_launch = sess.global_settings.after_launch;

        let install_by_id: std::collections::HashMap<&str, &InstallCard> = lib
            .installs
            .iter()
            .map(|inst| (inst.id.as_str(), inst))
            .collect();
        let catalog_by_id: std::collections::HashMap<&str, &GameEntry> = lib
            .catalog
            .iter()
            .map(|game| (game.id.as_str(), game))
            .collect();

        let cards: Vec<CarouselCardItem> = self
            .cached_card_refs
            .iter()
            .filter_map(|card| match card {
                GamepadCardRef::Installed(install_id) => {
                    let install = install_by_id.get(install_id.as_str()).copied()?;
                    let game = catalog_by_id.get(install.game_id.as_str()).copied();
                    let poster_image = self
                        .poster_key_cache
                        .get(true, install_id)
                        .and_then(|e| self.poster_cache.get(&e.cache_key));
                    Some(CarouselCardItem {
                        title: install.display_name.clone(),
                        description: game.map(|g| g.description.clone()).unwrap_or_default(),
                        icon_path: install.icon_path.clone(),
                        poster_image,
                        is_installed: install.is_local_game || install.installed_version != "0.0.0",
                        is_local_game: install.is_local_game,
                    })
                }
                GamepadCardRef::Catalog(game_id) => {
                    let game = catalog_by_id.get(game_id.as_str()).copied()?;
                    let poster_image = self
                        .poster_key_cache
                        .get(false, game_id)
                        .and_then(|e| self.poster_cache.get(&e.cache_key));
                    Some(CarouselCardItem {
                        title: game.title.clone(),
                        description: game.description.clone(),
                        icon_path: game.icon_url.clone(),
                        poster_image,
                        is_installed: false,
                        is_local_game: false,
                    })
                }
            })
            .collect();

        let focused_index = self.controller.focused_index();
        let prev_focused_index = self.prev_focused_index;
        let focus_anim_gen = self.focus_anim_gen;
        let surface = self.controller.surface();
        let morph_phase = self.controller.morph_phase();
        let active_detail_tab = self.controller.active_detail_tab();
        let detail_active =
            self.controller.is_detail_underlying() || morph_phase != CardMorphPhase::Closed;

        let carousel_entity = cx.entity().clone();
        let carousel_drag_entity = cx.entity().clone();
        let carousel_scroll_entity = cx.entity().clone();
        let carousel_drag_offset_px = self.carousel_drag_offset_px;
        let carousel_is_dragging = self.carousel_drag_start_x.is_some() && self.carousel_drag_moved;
        let carousel_snap_from_offset = self.carousel_snap_from_offset;
        let carousel_snap_from_virtual_idx = self.carousel_snap_from_virtual_idx;

        let morph_hidden_card_idx = if detail_active {
            Some(focused_index)
        } else {
            None
        };

        let carousel_ring_focused =
            is_node_visually_focused(cx, &FocusNodeId::from("gamepad.carousel.active"));
        let virtual_entity = cx.entity().clone();
        let virtual_handler: FocusGroupHandler =
            Rc::new(move |cmd, _window, cx| {
                virtual_entity.update(cx, |this, cx| this.handle_carousel_virtual_command(cmd, cx))
            });
        let activate_carousel_entity = cx.entity().clone();
        let on_activate_focused: dolphin_components::focus::FocusCallback =
            Rc::new(move |_window, cx| {
                activate_carousel_entity.update(cx, |this, cx| {
                    this.open_focused_card_detail_silent(cx);
                });
            });

        let mut root = div()
            .id("gamepad-shell-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                this.handle_carousel_mouse_move(ev, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    this.handle_carousel_mouse_up(cx);
                }),
            )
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
                carousel_drag_offset_px,
                carousel_is_dragging,
                carousel_snap_from_offset,
                carousel_snap_from_virtual_idx,
                carousel_ring_focused,
                Some(virtual_handler),
                Some(on_activate_focused),
                move |idx, window, cx| {
                    carousel_entity.update(cx, |this, cx| {
                        if this.carousel_drag_moved {
                            this.carousel_drag_moved = false;
                            return;
                        }
                        if this.controller.morph_phase() != CardMorphPhase::Closed {
                            return;
                        }
                        let prev = this.controller.focused_index();
                        if prev == idx {
                            let active_id = FocusNodeId::from("gamepad.carousel.active");
                            if !FocusEngine::activate_from_pointer(active_id, window, cx) {
                                Self::emit_sfx(Some(UiSfxKind::Confirm), cx);
                                this.open_focused_card_detail_silent(cx);
                            }
                        } else {
                            let _ = sync_pointer_focus(
                                cx,
                                &FocusNodeId::from("gamepad.carousel.active"),
                            );
                            if this.apply_carousel_focus_index(idx, true, cx) {
                                cx.notify();
                            }
                        }
                    });
                },
                move |ev, _window, cx| {
                    carousel_drag_entity.update(cx, |this, cx| {
                        this.handle_carousel_drag_start(ev, cx);
                    });
                },
                move |ev, _window, cx| {
                    carousel_scroll_entity.update(cx, |this, cx| {
                        this.handle_carousel_scroll_wheel(ev, cx);
                    });
                },
                &t,
            ));

        if detail_active && let Some(target) = &self.opened_target {
            let origin_rect =
                carousel_card_rect_in_viewport(focused_index, focused_index, viewport_h, &t);
            let cached_entry = match target {
                GamepadCardRef::Installed(id) => self.poster_key_cache.get(true, id),
                GamepadCardRef::Catalog(id) => self.poster_key_cache.get(false, id),
            };
            let poster_image = cached_entry.and_then(|e| self.poster_cache.get(&e.cache_key));
            let expected_path = cached_entry.and_then(|e| e.image_path.as_deref());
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
                    if let Some(install) = install_by_id.get(install_id.as_str()).copied() {
                        let game = catalog_by_id.get(install.game_id.as_str()).copied();
                        let action_state = resolve_active_action_state(install, None, None, queue);
                        let btn_type = action_state.button_type;
                        let game_running_state = sess.running_state_for(&install.id);
                        let is_launch_pending = self.pending_launches.contains(&install.id);
                        let effective_running = if btn_type == ButtonType::Launch
                            && game_running_state == RunningState::Idle
                            && is_launch_pending
                        {
                            RunningState::Launching
                        } else {
                            game_running_state
                        };
                        let cta_presentation = self.check_update.resolve_primary_presentation(
                            &install.id,
                            btn_type,
                            effective_running,
                            action_state.is_pausing,
                            action_state.progress,
                            is_launch_pending,
                        );
                        let show_hide_to_tray = should_show_hide_to_tray_button(
                            btn_type,
                            global_running_state,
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
                            (ButtonType::Launch, RunningState::Running) => cx.tr("home.running"),
                            (ButtonType::Launch, RunningState::Launching) => {
                                cx.tr("home.launching_ellipsis")
                            }
                            (ButtonType::Launch, _) => cx.tr("home.ready_to_play"),
                            (ButtonType::Update, _) => cx.tr("common.update_available"),
                            (ButtonType::Download, _) => cx.tr("common.not_installed"),
                            (ButtonType::Resume, _) => cx.tr("common.paused"),
                            (ButtonType::Pause, _) => cx.tr("common.downloading"),
                            (ButtonType::Queued, _) => cx.tr("common.queued"),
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
                            cx.tr("home.local_game_desc")
                        } else {
                            game.map(|g| g.description.as_str()).unwrap_or("")
                        };
                        let is_checking_this = self.check_update.is_checking_install(&install.id);
                        let check_update_disabled = is_check_update_disabled(
                            self.check_update.is_checking(),
                            is_launch_pending,
                            btn_type,
                            game_running_state,
                        );

                        let import_gid_installed = install.game_id.clone();
                        let back_entity = cx.entity();
                        let cycle_entity = cx.entity();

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
                                install_label: cx.tr("common.install"),
                                cta_presentation,
                                is_checking_update: is_checking_this,
                                check_update_disabled,
                                show_hide_to_tray,
                                version_label: &resolved.version_label,
                                size_label: &resolved.size_label,
                                status_label: status_str,
                                active_tab: active_detail_tab,
                                overview_vm: &overview_vm,
                                overview_scroll: &self.overview_scroll,
                                game_settings_modal: &self.game_settings_modal,
                                show_guide_bar: sess.global_settings.show_navigation_guide,
                            },
                            move |_, cx| {
                                back_entity.update(cx, |this, cx| {
                                    this.collapse_detail_silent(cx);
                                });
                            },
                            move |delta, _, cx| {
                                cycle_entity.update(cx, |this, cx| {
                                    this.cycle_detail_tab(delta, cx);
                                });
                            },
                            move |_, cx| {
                                cta_entity.update(cx, |this, cx| {
                                    this.trigger_primary_cta(false, cx);
                                });
                            },
                            move |_, cx| {
                                check_update_entity.update(cx, |this, cx| {
                                    this.start_check_update(false, cx);
                                });
                            },
                            move |_, cx| {
                                import_entity.update(cx, |this, cx| {
                                    if this.is_morphing() {
                                        return;
                                    }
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
                                    trigger_hide_to_tray(&this.session, cx);
                                });
                            },
                            move |tab, _, cx| {
                                tab_entity.update(cx, |this, cx| {
                                    this.select_detail_tab_silent(tab, cx);
                                });
                            },
                            &t,
                            cx,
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
                            ButtonType::Resume => cx.tr("common.paused"),
                            ButtonType::Pause => cx.tr("common.downloading"),
                            ButtonType::Queued => cx.tr("common.queued"),
                            _ => cx.tr("common.not_installed"),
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
                        let back_entity = cx.entity();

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
                                install_label: cx.tr("common.install"),
                                cta_presentation,
                                is_checking_update: false,
                                check_update_disabled: true,
                                show_hide_to_tray: false,
                                version_label: &resolved.version_label,
                                size_label: &resolved.size_label,
                                status_label: status_str,
                                active_tab: active_detail_tab,
                                overview_vm: &overview_vm,
                                overview_scroll: &self.overview_scroll,
                                game_settings_modal: &self.game_settings_modal,
                                show_guide_bar: sess.global_settings.show_navigation_guide,
                            },
                            move |_, cx| {
                                back_entity.update(cx, |this, cx| {
                                    this.collapse_detail_silent(cx);
                                });
                            },
                            move |_, _, _| {},
                            move |_, cx| {
                                cta_entity.update(cx, |this, cx| {
                                    this.trigger_primary_cta(false, cx);
                                });
                            },
                            move |_, _| {},
                            move |_, cx| {
                                import_entity.update(cx, |this, cx| {
                                    if this.is_morphing() {
                                        return;
                                    }
                                    this.open_download_modal(import_gid.clone(), true, cx);
                                });
                            },
                            move |_, _| {},
                            move |_, _, _| {},
                            &t,
                            cx,
                        ));
                    }
                }
            }
        }

        // Top-left brand logo overlaid above Home (fades out during Detail morph).
        // Top scrim, top-right floating badges, and the 3 drawers are rendered by `GlobalHud`.
        let show_home_brand_logo = self.session.read(cx).global_settings.show_brand_logo
            && !self.controller.is_detail_underlying()
            && self.controller.morph_phase() == CardMorphPhase::Closed;
        let render_morph_logo = self.session.read(cx).global_settings.show_brand_logo;
        root = root.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(render_brand_logo(
                    if morph_phase == CardMorphPhase::Closed {
                        show_home_brand_logo
                    } else {
                        render_morph_logo
                    },
                    morph_phase,
                    self.morph_gen,
                    &t,
                )),
        );

        if self.library_anim_visible {
            let (anim_opacity, translate_y) = match self.library_anim_started_at {
                Some(started_at) => compute_library_overlay_anim(
                    started_at.elapsed().as_secs_f32() * 1000.0,
                    self.library_anim_opening,
                ),
                None => {
                    if self.library_anim_opening {
                        (1.0, 0.0)
                    } else {
                        (0.0, LIBRARY_OVERLAY_SLIDE_PX)
                    }
                }
            };
            let show_guide = sess.global_settings.show_navigation_guide;
            let mut lib_overlay = div()
                .id("gamepad-library-overlay")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom(if show_guide {
                    t.scale.gamepad_guide_bar_height()
                } else {
                    gpui::Pixels::ZERO
                })
                .bg(t.colors.bg_canvas);
            if anim_opacity < 0.999 {
                lib_overlay = lib_overlay.opacity(anim_opacity);
            }
            if translate_y > 0.01 {
                lib_overlay = lib_overlay.mt(gpui::Pixels::from(translate_y));
            }
            root = root.child(lib_overlay.child(self.library_view.clone()));
        }

        if self.owns_local_hud {
            root = root.child(self.global_hud.clone());
        }

        if sess.global_settings.show_navigation_guide {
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
                        {
                            let geom = crate::root_shell::window_chrome::WindowChromeGeometry::from_window(window);
                            (geom.rounded_corners[3], geom.rounded_corners[2])
                        },
                        move |_, cx| {
                            guide_settings_entity.update(cx, |this, cx| {
                                if this.is_morphing() {
                                    return;
                                }
                                this.global_hud.update(cx, |hud, cx| {
                                    hud.toggle_drawer(GlobalDrawer::Settings, cx);
                                });
                                this.sync_controller_from_global_hud(cx);
                                cx.notify();
                            });
                        },
                        &t,
                    )),
            );
        }

        if self.owns_local_hud {
            FocusScope::new("gamepad_home", ScopeLayer::Base, root)
                .default_node("gamepad.carousel.active")
                .into_any_element()
        } else {
            root.into_any_element()
        }
    }
}

pub(crate) struct ResolvedDetailVersionAndSize {
    pub(crate) version_label: String,
    pub(crate) overview_installed_version: String,
    pub(crate) size_label: String,
}

/// Resolves the detail header `VERSION`, Overview `INSTALLED VERSION`, and `INSTALL SIZE`
/// consistently across both Catalog and Installed card branches.
pub(crate) fn resolve_detail_version_and_size(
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
        GamepadDetailTab::LocalRuntime => Some(GameSettingTab::LocalRuntime),
        GamepadDetailTab::Shader => Some(GameSettingTab::Shader),
        GamepadDetailTab::Manage => Some(GameSettingTab::Manage),
        GamepadDetailTab::Appearance => Some(GameSettingTab::Appearance),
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
    fn library_sync_does_not_clobber_active_carousel_slide_when_index_matches() {
        assert!(!should_snap_focus_from_library(1, 1));
        assert!(should_snap_focus_from_library(0, 2));
    }

    #[test]
    fn detail_tab_appearance_maps_to_game_setting_tab_appearance() {
        assert_eq!(
            map_detail_tab_to_game_setting_tab(GamepadDetailTab::Appearance),
            Some(GameSettingTab::Appearance)
        );
    }

    #[test]
    fn library_overlay_anim_opening_and_closing_bounds_and_easing() {
        // Opening: 0ms -> (0.0, 24.0), 90ms -> ease-out cubic (t=0.5 -> 0.875), 180ms & 250ms -> (1.0, 0.0)
        let (op0, y0) = compute_library_overlay_anim(0.0, true);
        assert!((op0 - 0.0).abs() < 1e-4);
        assert!((y0 - 24.0).abs() < 1e-4);

        let (op90, y90) = compute_library_overlay_anim(90.0, true);
        assert!((op90 - 0.875).abs() < 1e-4);
        assert!((y90 - 3.0).abs() < 1e-4);

        let (op180, y180) = compute_library_overlay_anim(180.0, true);
        assert!((op180 - 1.0).abs() < 1e-4);
        assert!((y180 - 0.0).abs() < 1e-4);

        let (op250, y250) = compute_library_overlay_anim(250.0, true);
        assert!((op250 - 1.0).abs() < 1e-4);
        assert!((y250 - 0.0).abs() < 1e-4);

        // Closing: 0ms -> (1.0, 0.0), 90ms -> (0.125, 21.0), 180ms & 250ms -> (0.0, 24.0)
        let (cop0, cy0) = compute_library_overlay_anim(0.0, false);
        assert!((cop0 - 1.0).abs() < 1e-4);
        assert!((cy0 - 0.0).abs() < 1e-4);

        let (cop90, cy90) = compute_library_overlay_anim(90.0, false);
        assert!((cop90 - 0.125).abs() < 1e-4);
        assert!((cy90 - 21.0).abs() < 1e-4);

        let (cop180, cy180) = compute_library_overlay_anim(180.0, false);
        assert!((cop180 - 0.0).abs() < 1e-4);
        assert!((cy180 - 24.0).abs() < 1e-4);

        let (cop250, cy250) = compute_library_overlay_anim(250.0, false);
        assert!((cop250 - 0.0).abs() < 1e-4);
        assert!((cy250 - 24.0).abs() < 1e-4);
    }

    #[test]
    fn find_card_index_for_library_selection_matches_install_id_then_game_id() {
        let mut lib = LibraryEntity::new();
        lib.installs = vec![
            make_install("A", "Alpha", 0, None),
            make_install("B", "Beta", 2, Some(1000)),
        ];
        lib.catalog = vec![make_catalog_entry("D", "Delta")];
        let cards = build_card_refs(&lib);
        // Order: Installed("B"), Installed("A"), Catalog("D")

        // Matches install_id directly
        assert_eq!(
            find_card_index_for_library_selection(&cards, &lib, Some("A"), "game-A"),
            Some(1)
        );
        // Matches installed card by game_id when install_id is None
        assert_eq!(
            find_card_index_for_library_selection(&cards, &lib, None, "game-B"),
            Some(0)
        );
        // Matches catalog card by game_id
        assert_eq!(
            find_card_index_for_library_selection(&cards, &lib, None, "D"),
            Some(2)
        );
        // Unknown game returns None
        assert_eq!(
            find_card_index_for_library_selection(&cards, &lib, Some("missing"), "unknown"),
            None
        );
    }

    #[test]
    fn clamp_and_resolve_carousel_drop_commits_only_on_release_and_rubber_bands_edges() {
        let step = 300.0;
        // Free drag across multiple cards without clamping inside track bounds
        assert!((clamp_carousel_drag_offset(-450.0, 1, 5, step) + 450.0).abs() < 1e-4);
        // Pulling past left edge (idx 0) rubber-bands cleanly
        let left_edge = clamp_carousel_drag_offset(200.0, 0, 5, step);
        assert!(left_edge > 0.0 && left_edge <= CAROUSEL_EDGE_RUBBER_BAND_MAX_PX);
        // Pulling past right edge (last idx) rubber-bands cleanly
        let right_edge = clamp_carousel_drag_offset(-200.0, 4, 5, step);
        assert!((-CAROUSEL_EDGE_RUBBER_BAND_MAX_PX..0.0).contains(&right_edge));

        // Tiny drag below 22% stays on current card
        assert_eq!(resolve_carousel_drop_index(-40.0, 1, 5, step), 1);
        // Moderate drag advances 1 card on release
        assert_eq!(resolve_carousel_drop_index(-110.0, 1, 5, step), 2);
        // Long drag across 2 cards jumps cleanly to target card on release
        assert_eq!(resolve_carousel_drop_index(-620.0, 1, 5, step), 3);
        // Dragging right moves back cleanly
        assert_eq!(resolve_carousel_drop_index(310.0, 3, 5, step), 2);
    }

    #[test]
    fn gamepad_carousel_preserves_topological_navigation_and_detail_traps_focus() {
        use std::sync::Mutex;

        use dolphin_components::focus::{
            FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusNodeId, FocusScopeId,
            ScopeLayer,
        };
        use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
        use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

        let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
        let sfx_log = Arc::clone(&sfx_events);

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                let sfx_events = Arc::clone(&sfx_events);
                cx.spawn(async move |cx| {
                    let (win, shell) = cx.update(|cx| {
                        let t = DesignTokens::default();
                        cx.set_global(t);
                        dolphin_components::focus::init_focus_engine(cx);
                        let sink_log = Arc::clone(&sfx_log);
                        cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                            sink_log.lock().unwrap().push(ev);
                        })));
                        let backend = crate::global_hud::settings_panel::test_mock_backend();
                        let library = cx.new(|_| {
                            let mut lib = LibraryEntity::new();
                            lib.0.installs = vec![
                                make_install("A", "Alpha", 0, Some(3000)),
                                make_install("B", "Beta", 1, Some(2000)),
                                make_install("C", "Gamma", 2, Some(1000)),
                            ];
                            lib.0.active_install_id = Some("A".to_string());
                            lib
                        });
                        let navigation = cx.new(|_| NavigationEntity::new());
                        let queue = cx.new(|_| QueueUiEntity::new());
                        let session = cx.new(|_| {
                            let mut sess = SessionEntity::new();
                            sess.0.global_settings.setup_completed = true;
                            sess.0.global_settings.gamepad_mode_ui = true;
                            sess
                        });
                        let sfx = Arc::new(UiSfxEngine::noop());
                        let win = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(t.scale.pixels(1280.0), t.scale.pixels(720.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                move |_, cx| {
                                    cx.new(|cx| {
                                        GamepadShell::new(
                                            backend, navigation, library, queue, session, sfx, cx,
                                        )
                                    })
                                },
                            )
                            .expect("open window");
                        let shell_ent = win.entity(cx).expect("gamepad shell");
                        (win, shell_ent)
                    });

                    let any_win: gpui::AnyWindowHandle = win.into();
                    let redraw = |cx: &mut gpui::AsyncApp| {
                        let _ = cx.update_window(any_win, |_, win, app| {
                            let _ = win.draw(app);
                        });
                    };

                    redraw(cx);

                    let home_scope = FocusScopeId::from("gamepad_home");
                    let detail_scope = FocusScopeId::from("gamepad_detail");
                    let carousel_id = FocusNodeId::from("gamepad.carousel.active");

                    cx.update(|cx| {
                        let engine = cx.global::<FocusEngine>();
                        assert_eq!(engine.top_scope_id(), Some(&home_scope));
                        assert_eq!(engine.active_node(&home_scope), Some(&carousel_id));
                        assert_eq!(shell.read(cx).focused_index(), 0);
                    });

                    // 1. Right/Left steps carousel index via virtual_handler with Move SFX.
                    sfx_events.lock().unwrap().clear();
                    let _ = cx.update_window(any_win, |_, win, app| {
                        let res = FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Right),
                            FocusInputMode::Gamepad,
                            win,
                            app,
                        );
                        assert!(res.handled);
                        assert_eq!(res.sfx, Some(ComponentSfxEvent::Move));
                    });
                    redraw(cx);
                    cx.update(|cx| assert_eq!(shell.read(cx).focused_index(), 1));

                    let _ = cx.update_window(any_win, |_, win, app| {
                        let res = FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Left),
                            FocusInputMode::Gamepad,
                            win,
                            app,
                        );
                        assert!(res.handled);
                        assert_eq!(res.sfx, Some(ComponentSfxEvent::Move));
                    });
                    redraw(cx);
                    cx.update(|cx| assert_eq!(shell.read(cx).focused_index(), 0));

                    // 2. Up reaches gamepad.topbar, Down returns to active carousel card.
                    let _ = cx.update_window(any_win, |_, win, app| {
                        FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Up),
                            FocusInputMode::Gamepad,
                            win,
                            app,
                        );
                    });
                    redraw(cx);
                    cx.update(|cx| {
                        let active = cx
                            .global::<FocusEngine>()
                            .active_node(&home_scope)
                            .map(|n| n.as_str().to_string());
                        assert!(
                            active
                                .as_deref()
                                .is_some_and(|id| id.starts_with("global-hud-") && id.ends_with("-chip")),
                            "expected Up to spill to gamepad.topbar, got {active:?}"
                        );
                    });

                    let _ = cx.update_window(any_win, |_, win, app| {
                        FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Down),
                            FocusInputMode::Gamepad,
                            win,
                            app,
                        );
                    });
                    redraw(cx);
                    cx.update(|cx| {
                        assert_eq!(
                            cx.global::<FocusEngine>().active_node(&home_scope),
                            Some(&carousel_id)
                        );
                    });

                    // 3. Activate opens DetailView with Confirm SFX and traps focus on Overlay layer.
                    sfx_events.lock().unwrap().clear();
                    let _ = cx.update_window(any_win, |_, win, app| {
                        let res = FocusEngine::dispatch_command(
                            FocusCommand::Activate,
                            FocusInputMode::Gamepad,
                            win,
                            app,
                        );
                        assert!(res.handled);
                        assert_eq!(res.sfx, Some(ComponentSfxEvent::Confirm));
                    });
                    redraw(cx);
                    // Wait out morph completion so actions & tabs are fully interactive.
                    cx.update(|cx| {
                        shell.update(cx, |s, cx| {
                            s.controller.finish_morph_animation();
                            s.morph_timer_task = None;
                            s.global_hud
                                .update(cx, |hud, cx| hud.set_interactions_blocked(false, cx));
                            cx.notify();
                        });
                    });
                    redraw(cx);
                    cx.update(|cx| {
                        let engine = cx.global::<FocusEngine>();
                        assert_eq!(shell.read(cx).active_surface(), GamepadSurface::Detail);
                        assert_eq!(engine.top_scope_id(), Some(&detail_scope));
                        assert_eq!(engine.top_scope_layer(), Some(ScopeLayer::Overlay));
                    });

                    // 4. Inside DetailView, Up to detail.actions and Up again hits boundary silently (never escapes to TopBar).
                    let _ = cx.update_window(any_win, |_, win, app| {
                        FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Up),
                            FocusInputMode::Gamepad,
                            win,
                            app,
                        );
                    });
                    redraw(cx);
                    let action_node = cx.update(|cx| {
                        cx.global::<FocusEngine>()
                            .active_node(&detail_scope)
                            .cloned()
                    });
                    assert!(
                        action_node
                            .as_ref()
                            .is_some_and(|n| n.as_str().starts_with("detail.action.")),
                        "expected Up from detail.tabs to land in detail.actions, got {action_node:?}"
                    );
                    sfx_events.lock().unwrap().clear();
                    let _ = cx.update_window(any_win, |_, win, app| {
                        let res = FocusEngine::dispatch_command(
                            FocusCommand::Navigate(FocusDirection::Up),
                            FocusInputMode::Gamepad,
                            win,
                            app,
                        );
                        assert!(res.handled);
                        assert_eq!(res.sfx, None);
                    });
                    redraw(cx);
                    cx.update(|cx| {
                        assert_eq!(cx.global::<FocusEngine>().top_scope_id(), Some(&detail_scope));
                        assert_eq!(
                            cx.global::<FocusEngine>().active_node(&detail_scope),
                            action_node.as_ref()
                        );
                    });

                    // 5. CycleTab(1) cycles detail tabs with Move SFX.
                    let initial_tab = cx.update(|cx| shell.read(cx).active_detail_tab());
                    let _ = cx.update_window(any_win, |_, win, app| {
                        let res = FocusEngine::dispatch_command(
                            FocusCommand::CycleTab(1),
                            FocusInputMode::Gamepad,
                            win,
                            app,
                        );
                        assert!(res.handled);
                        assert_eq!(res.sfx, Some(ComponentSfxEvent::Move));
                    });
                    redraw(cx);
                    cx.update(|cx| assert_ne!(shell.read(cx).active_detail_tab(), initial_tab));

                    // 6. Back collapses DetailView with Back SFX.
                    let _ = cx.update_window(any_win, |_, win, app| {
                        let res = FocusEngine::dispatch_command(
                            FocusCommand::Back,
                            FocusInputMode::Gamepad,
                            win,
                            app,
                        );
                        assert!(res.handled);
                        assert_eq!(res.sfx, Some(ComponentSfxEvent::Back));
                    });
                    redraw(cx);
                    cx.update(|cx| {
                        assert_eq!(shell.read(cx).morph_phase(), CardMorphPhase::Collapsing);
                        shell.update(cx, |s, cx| {
                            s.controller.finish_morph_animation();
                            s.morph_timer_task = None;
                            s.global_hud
                                .update(cx, |hud, cx| hud.set_interactions_blocked(false, cx));
                            cx.notify();
                        });
                    });
                    redraw(cx);
                    cx.update(|cx| {
                        assert_eq!(shell.read(cx).active_surface(), GamepadSurface::Home);
                        assert_eq!(shell.read(cx).morph_phase(), CardMorphPhase::Closed);
                    });

                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
    }
}
