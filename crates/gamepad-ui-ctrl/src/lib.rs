//! Headless state machine for Gamepad Mode UI navigation, morphing, drawers, and SFX mapping.

use dolphin_domain::ButtonType;
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_ui_sfx::UiSfxKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GamepadSurface {
    #[default]
    Home,
    Detail,
    DownloadsDrawer,
    SettingsDrawer,
    NotificationsDrawer,
    LibraryOverlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardMorphPhase {
    #[default]
    Closed,
    Expanding,
    Open,
    Collapsing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GamepadDetailTab {
    #[default]
    Overview,
    Launch,
    Compatibility,
    LocalRuntime,
    Shader,
    Manage,
    Appearance,
    Uninstall,
}

impl GamepadDetailTab {
    pub const ALL: [Self; 7] = [
        Self::Overview,
        Self::Launch,
        Self::Compatibility,
        Self::Shader,
        Self::Manage,
        Self::Appearance,
        Self::Uninstall,
    ];

    pub const ALL_LOCAL: [Self; 7] = [
        Self::Launch,
        Self::Compatibility,
        Self::LocalRuntime,
        Self::Shader,
        Self::Manage,
        Self::Appearance,
        Self::Uninstall,
    ];

    pub const fn tabs_for(is_local_game: bool) -> &'static [Self] {
        if is_local_game {
            &Self::ALL_LOCAL
        } else {
            &Self::ALL
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "OVERVIEW",
            Self::Launch => "LAUNCH",
            Self::Compatibility => "COMPATIBILITY",
            Self::LocalRuntime => "LOCAL RUNTIME",
            Self::Shader => "SHADER",
            Self::Manage => "MANAGE",
            Self::Appearance => "APPEARANCE",
            Self::Uninstall => "UNINSTALL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GamepadUiEffect {
    None,
    SelectCard(usize),
    EnterDetail { card_idx: usize },
    CollapseDetail,
    DetailInput(GamepadCommand),
    OpenDownloadsDrawer,
    CloseDownloadsDrawer,
    OpenSettingsDrawer,
    CloseSettingsDrawer,
    OpenNotificationsDrawer,
    CloseNotificationsDrawer,
    OpenLibraryOverlay,
    CloseLibraryOverlay,
    DelegateToEmbeddedSettings(GamepadCommand),
    DelegateToDownloads(GamepadCommand),
    DelegateToSettings(GamepadCommand),
    DelegateToNotifications(GamepadCommand),
    DelegateToLibrary(GamepadCommand),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamepadActionResult {
    pub effect: GamepadUiEffect,
    pub sfx: Option<UiSfxKind>,
}

impl GamepadActionResult {
    const fn none() -> Self {
        Self {
            effect: GamepadUiEffect::None,
            sfx: None,
        }
    }

    const fn with_sfx(effect: GamepadUiEffect, sfx: UiSfxKind) -> Self {
        Self {
            effect,
            sfx: Some(sfx),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GamepadUiController {
    surface: GamepadSurface,
    return_surface: GamepadSurface,
    morph_phase: CardMorphPhase,
    focused_index: usize,
    active_detail_tab: GamepadDetailTab,
    opened_is_installed: bool,
}

impl Default for GamepadUiController {
    fn default() -> Self {
        Self {
            surface: GamepadSurface::default(),
            return_surface: GamepadSurface::Home,
            morph_phase: CardMorphPhase::default(),
            focused_index: 0,
            active_detail_tab: GamepadDetailTab::default(),
            opened_is_installed: true,
        }
    }
}

impl GamepadUiController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn surface(&self) -> GamepadSurface {
        self.surface
    }

    pub fn return_surface(&self) -> GamepadSurface {
        self.return_surface
    }

    pub fn is_detail_underlying(&self) -> bool {
        self.surface == GamepadSurface::Detail || self.return_surface == GamepadSurface::Detail
    }

    pub fn morph_phase(&self) -> CardMorphPhase {
        self.morph_phase
    }

    pub fn focused_index(&self) -> usize {
        self.focused_index
    }

    pub fn active_detail_tab(&self) -> GamepadDetailTab {
        self.active_detail_tab
    }

    pub fn opened_is_installed(&self) -> bool {
        self.opened_is_installed
    }

    pub fn set_opened_is_installed(&mut self, installed: bool) {
        self.opened_is_installed = installed;
        if !installed {
            self.active_detail_tab = GamepadDetailTab::Overview;
        }
    }

    fn is_morphing(&self) -> bool {
        matches!(
            self.morph_phase,
            CardMorphPhase::Expanding | CardMorphPhase::Collapsing
        )
    }

    pub fn sync_game_count(&mut self, game_count: usize, opened_install_still_exists: bool) {
        if self.is_detail_underlying() && !opened_install_still_exists {
            if self.surface == GamepadSurface::Detail {
                self.surface = GamepadSurface::Home;
            }
            self.return_surface = GamepadSurface::Home;
            self.morph_phase = CardMorphPhase::Closed;
            self.active_detail_tab = GamepadDetailTab::Overview;
            self.opened_is_installed = true;
        }
        // Valid indices are 0..game_count (clamped to game_count.saturating_sub(1)).
        let max_idx = game_count.saturating_sub(1);
        if self.focused_index > max_idx {
            self.focused_index = max_idx;
        }
    }

    pub fn set_focused_index(&mut self, idx: usize, game_count: usize) -> Option<UiSfxKind> {
        let clamped = idx.min(game_count.saturating_sub(1));
        if clamped != self.focused_index {
            self.focused_index = clamped;
            Some(UiSfxKind::Move)
        } else {
            None
        }
    }

    pub fn enter_detail(&mut self, game_count: usize) -> GamepadActionResult {
        self.enter_detail_for(game_count, true)
    }

    pub fn enter_detail_for(
        &mut self,
        card_count: usize,
        is_installed: bool,
    ) -> GamepadActionResult {
        if self.is_morphing() || card_count == 0 || self.focused_index >= card_count {
            return GamepadActionResult::none();
        }
        let card_idx = self.focused_index;
        self.surface = GamepadSurface::Detail;
        self.return_surface = GamepadSurface::Home;
        self.morph_phase = CardMorphPhase::Expanding;
        self.active_detail_tab = GamepadDetailTab::Overview;
        self.opened_is_installed = is_installed;
        GamepadActionResult::with_sfx(
            GamepadUiEffect::EnterDetail { card_idx },
            UiSfxKind::Confirm,
        )
    }

    pub fn begin_collapse_detail(&mut self) -> GamepadActionResult {
        if self.surface != GamepadSurface::Detail || self.is_morphing() {
            return GamepadActionResult::none();
        }
        self.morph_phase = CardMorphPhase::Collapsing;
        GamepadActionResult::with_sfx(GamepadUiEffect::CollapseDetail, UiSfxKind::Back)
    }

    pub fn finish_morph_animation(&mut self) {
        match self.morph_phase {
            CardMorphPhase::Expanding => {
                self.morph_phase = CardMorphPhase::Open;
            }
            CardMorphPhase::Collapsing => {
                self.morph_phase = CardMorphPhase::Closed;
                self.surface = GamepadSurface::Home;
                self.active_detail_tab = GamepadDetailTab::Overview;
            }
            CardMorphPhase::Closed | CardMorphPhase::Open => {}
        }
    }

    pub fn set_detail_tab(&mut self, tab: GamepadDetailTab) -> Option<UiSfxKind> {
        if !self.opened_is_installed && tab != GamepadDetailTab::Overview {
            return None;
        }
        if self.active_detail_tab != tab {
            self.active_detail_tab = tab;
            Some(UiSfxKind::Move)
        } else {
            None
        }
    }

    fn toggle_drawer(
        &mut self,
        open: bool,
        drawer: GamepadSurface,
        open_effect: GamepadUiEffect,
        close_effect: GamepadUiEffect,
    ) -> GamepadActionResult {
        if open {
            if self.is_morphing() || self.surface == drawer {
                return GamepadActionResult::none();
            }
            if matches!(self.surface, GamepadSurface::Home | GamepadSurface::Detail) {
                self.return_surface = self.surface;
            }
            if self.return_surface == GamepadSurface::Home {
                self.morph_phase = CardMorphPhase::Closed;
            }
            self.surface = drawer;
            GamepadActionResult::with_sfx(open_effect, UiSfxKind::Confirm)
        } else if self.surface == drawer {
            self.surface = self.return_surface;
            self.return_surface = GamepadSurface::Home;
            GamepadActionResult::with_sfx(close_effect, UiSfxKind::Back)
        } else {
            GamepadActionResult::none()
        }
    }

    pub fn toggle_downloads_drawer(&mut self, open: bool) -> GamepadActionResult {
        self.toggle_drawer(
            open,
            GamepadSurface::DownloadsDrawer,
            GamepadUiEffect::OpenDownloadsDrawer,
            GamepadUiEffect::CloseDownloadsDrawer,
        )
    }

    pub fn toggle_settings_drawer(&mut self, open: bool) -> GamepadActionResult {
        self.toggle_drawer(
            open,
            GamepadSurface::SettingsDrawer,
            GamepadUiEffect::OpenSettingsDrawer,
            GamepadUiEffect::CloseSettingsDrawer,
        )
    }

    pub fn toggle_notifications_drawer(&mut self, open: bool) -> GamepadActionResult {
        self.toggle_drawer(
            open,
            GamepadSurface::NotificationsDrawer,
            GamepadUiEffect::OpenNotificationsDrawer,
            GamepadUiEffect::CloseNotificationsDrawer,
        )
    }

    pub fn toggle_library_overlay(&mut self, open: bool) -> GamepadActionResult {
        self.toggle_drawer(
            open,
            GamepadSurface::LibraryOverlay,
            GamepadUiEffect::OpenLibraryOverlay,
            GamepadUiEffect::CloseLibraryOverlay,
        )
    }

    pub fn primary_cta_sfx(button_type: ButtonType) -> UiSfxKind {
        match button_type {
            ButtonType::Launch => UiSfxKind::Play,
            ButtonType::Download
            | ButtonType::Update
            | ButtonType::Resume
            | ButtonType::Pause
            | ButtonType::Queued => UiSfxKind::Confirm,
        }
    }

    pub fn handle_command(
        &mut self,
        cmd: GamepadCommand,
        game_count: usize,
        embedded_capturing_back: bool,
    ) -> GamepadActionResult {
        if self.is_morphing() {
            return GamepadActionResult::none();
        }
        match self.surface {
            GamepadSurface::Home => match cmd {
                GamepadCommand::Navigate(Direction::Left) => {
                    let next_idx = self.focused_index.saturating_sub(1);
                    if let Some(sfx) = self.set_focused_index(next_idx, game_count) {
                        GamepadActionResult::with_sfx(GamepadUiEffect::SelectCard(next_idx), sfx)
                    } else {
                        GamepadActionResult::none()
                    }
                }
                GamepadCommand::Navigate(Direction::Right) => {
                    let next_idx = self
                        .focused_index
                        .saturating_add(1)
                        .min(game_count.saturating_sub(1));
                    if let Some(sfx) = self.set_focused_index(next_idx, game_count) {
                        GamepadActionResult::with_sfx(GamepadUiEffect::SelectCard(next_idx), sfx)
                    } else {
                        GamepadActionResult::none()
                    }
                }
                GamepadCommand::Confirm => self.enter_detail(game_count),
                GamepadCommand::Submit => self.toggle_settings_drawer(true),
                GamepadCommand::CheckUpdate => self.toggle_downloads_drawer(true),
                GamepadCommand::OpenSettings => self.toggle_notifications_drawer(true),
                GamepadCommand::OpenContextMenu => self.toggle_library_overlay(true),
                _ => GamepadActionResult::none(),
            },
            GamepadSurface::Detail => match cmd {
                GamepadCommand::Back => {
                    if embedded_capturing_back
                        && self.active_detail_tab != GamepadDetailTab::Overview
                    {
                        GamepadActionResult {
                            effect: GamepadUiEffect::DelegateToEmbeddedSettings(
                                GamepadCommand::Back,
                            ),
                            sfx: None,
                        }
                    } else {
                        self.begin_collapse_detail()
                    }
                }
                GamepadCommand::Submit => {
                    if !embedded_capturing_back {
                        self.toggle_settings_drawer(true)
                    } else if self.active_detail_tab != GamepadDetailTab::Overview {
                        GamepadActionResult {
                            effect: GamepadUiEffect::DelegateToEmbeddedSettings(
                                GamepadCommand::Submit,
                            ),
                            sfx: None,
                        }
                    } else {
                        GamepadActionResult::none()
                    }
                }
                GamepadCommand::CheckUpdate => {
                    if !embedded_capturing_back {
                        self.toggle_downloads_drawer(true)
                    } else if self.active_detail_tab != GamepadDetailTab::Overview {
                        GamepadActionResult {
                            effect: GamepadUiEffect::DelegateToEmbeddedSettings(
                                GamepadCommand::CheckUpdate,
                            ),
                            sfx: None,
                        }
                    } else {
                        GamepadActionResult::none()
                    }
                }
                GamepadCommand::OpenSettings => {
                    if !embedded_capturing_back {
                        self.toggle_notifications_drawer(true)
                    } else if self.active_detail_tab != GamepadDetailTab::Overview {
                        GamepadActionResult {
                            effect: GamepadUiEffect::DelegateToEmbeddedSettings(
                                GamepadCommand::OpenSettings,
                            ),
                            sfx: None,
                        }
                    } else {
                        GamepadActionResult::none()
                    }
                }
                GamepadCommand::OpenContextMenu => {
                    if !embedded_capturing_back {
                        self.toggle_library_overlay(true)
                    } else if self.active_detail_tab != GamepadDetailTab::Overview {
                        GamepadActionResult {
                            effect: GamepadUiEffect::DelegateToEmbeddedSettings(
                                GamepadCommand::OpenContextMenu,
                            ),
                            sfx: None,
                        }
                    } else {
                        GamepadActionResult::none()
                    }
                }
                GamepadCommand::Navigate(_) | GamepadCommand::Confirm | GamepadCommand::ScrollY(_) => {
                    GamepadActionResult {
                        effect: GamepadUiEffect::DetailInput(cmd),
                        sfx: None,
                    }
                }
                _ => GamepadActionResult::none(),
            },
            GamepadSurface::DownloadsDrawer => {
                if !embedded_capturing_back {
                    match cmd {
                        GamepadCommand::Back | GamepadCommand::CheckUpdate => {
                            return self.toggle_downloads_drawer(false);
                        }
                        GamepadCommand::Submit => {
                            return self.toggle_settings_drawer(true);
                        }
                        GamepadCommand::OpenSettings => {
                            return self.toggle_notifications_drawer(true);
                        }
                        GamepadCommand::OpenContextMenu => {
                            return self.toggle_library_overlay(true);
                        }
                        _ => {}
                    }
                }
                GamepadActionResult {
                    effect: GamepadUiEffect::DelegateToDownloads(cmd),
                    sfx: None,
                }
            }
            GamepadSurface::SettingsDrawer => {
                if !embedded_capturing_back {
                    match cmd {
                        GamepadCommand::Back | GamepadCommand::Submit => {
                            return self.toggle_settings_drawer(false);
                        }
                        GamepadCommand::CheckUpdate => {
                            return self.toggle_downloads_drawer(true);
                        }
                        GamepadCommand::OpenSettings => {
                            return self.toggle_notifications_drawer(true);
                        }
                        GamepadCommand::OpenContextMenu => {
                            return self.toggle_library_overlay(true);
                        }
                        _ => {}
                    }
                }
                GamepadActionResult {
                    effect: GamepadUiEffect::DelegateToSettings(cmd),
                    sfx: None,
                }
            }
            GamepadSurface::NotificationsDrawer => {
                if !embedded_capturing_back {
                    match cmd {
                        GamepadCommand::Back | GamepadCommand::OpenSettings => {
                            return self.toggle_notifications_drawer(false);
                        }
                        GamepadCommand::CheckUpdate => {
                            return self.toggle_downloads_drawer(true);
                        }
                        GamepadCommand::Submit => {
                            return self.toggle_settings_drawer(true);
                        }
                        GamepadCommand::OpenContextMenu => {
                            return self.toggle_library_overlay(true);
                        }
                        _ => {}
                    }
                }
                GamepadActionResult {
                    effect: GamepadUiEffect::DelegateToNotifications(cmd),
                    sfx: None,
                }
            }
            GamepadSurface::LibraryOverlay => {
                if !embedded_capturing_back {
                    match cmd {
                        GamepadCommand::Back | GamepadCommand::OpenContextMenu => {
                            return self.toggle_library_overlay(false);
                        }
                        GamepadCommand::Submit => {
                            return self.toggle_settings_drawer(true);
                        }
                        GamepadCommand::CheckUpdate => {
                            return self.toggle_downloads_drawer(true);
                        }
                        GamepadCommand::OpenSettings => {
                            return self.toggle_notifications_drawer(true);
                        }
                        _ => {}
                    }
                } else if cmd == GamepadCommand::Back {
                    return GamepadActionResult {
                        effect: GamepadUiEffect::DelegateToLibrary(GamepadCommand::Back),
                        sfx: None,
                    };
                }
                match cmd {
                    GamepadCommand::Navigate(_)
                    | GamepadCommand::Confirm
                    | GamepadCommand::ScrollY(_) => GamepadActionResult {
                        effect: GamepadUiEffect::DelegateToLibrary(cmd),
                        sfx: None,
                    },
                    _ if embedded_capturing_back => GamepadActionResult {
                        effect: GamepadUiEffect::DelegateToLibrary(cmd),
                        sfx: None,
                    },
                    _ => GamepadActionResult::none(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_library_clamps_focus_and_confirm_returns_none() {
        let mut ctrl = GamepadUiController::new();
        ctrl.sync_game_count(0, true);
        assert_eq!(ctrl.focused_index(), 0);

        let res = ctrl.handle_command(GamepadCommand::Confirm, 0, false);
        assert_eq!(res, GamepadActionResult::none());
        assert_eq!(ctrl.surface(), GamepadSurface::Home);
    }

    #[test]
    fn carousel_navigation_clamps_bounds_and_emits_move_sfx_only_on_change() {
        let mut ctrl = GamepadUiController::new();
        let game_count = 2; // indices 0, 1 = games (no Add card)

        // Left at 0 clamps and emits no SFX
        let res = ctrl.handle_command(GamepadCommand::Navigate(Direction::Left), game_count, false);
        assert_eq!(res.effect, GamepadUiEffect::None);
        assert_eq!(res.sfx, None);
        assert_eq!(ctrl.focused_index(), 0);

        // Right -> 1
        let res = ctrl.handle_command(GamepadCommand::Navigate(Direction::Right), game_count, false);
        assert_eq!(res.effect, GamepadUiEffect::SelectCard(1));
        assert_eq!(res.sfx, Some(UiSfxKind::Move));

        // Right at 1 (card_count - 1) clamps and emits no SFX
        let res = ctrl.handle_command(GamepadCommand::Navigate(Direction::Right), game_count, false);
        assert_eq!(res.effect, GamepadUiEffect::None);
        assert_eq!(res.sfx, None);
        assert_eq!(ctrl.focused_index(), 1);
    }

    #[test]
    fn morph_anti_spam_blocks_confirm_while_expanding_and_back_while_collapsing() {
        let mut ctrl = GamepadUiController::new();
        let res = ctrl.handle_command(GamepadCommand::Confirm, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::EnterDetail { card_idx: 0 });
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Expanding);

        // Pressing Confirm (or Back) while Expanding must be ignored (blocks accidental Play spam)
        assert_eq!(
            ctrl.handle_command(GamepadCommand::Confirm, 2, false),
            GamepadActionResult::none()
        );
        assert_eq!(
            ctrl.handle_command(GamepadCommand::Back, 2, false),
            GamepadActionResult::none()
        );
        assert_eq!(ctrl.enter_detail(2), GamepadActionResult::none());
        assert_eq!(ctrl.begin_collapse_detail(), GamepadActionResult::none());

        ctrl.finish_morph_animation();
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Open);

        // Begin collapse -> Collapsing
        let res = ctrl.handle_command(GamepadCommand::Back, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CollapseDetail);
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Collapsing);

        // Pressing Back (or Confirm) while Collapsing must be ignored (blocks B spam)
        assert_eq!(
            ctrl.handle_command(GamepadCommand::Back, 2, false),
            GamepadActionResult::none()
        );
        assert_eq!(
            ctrl.handle_command(GamepadCommand::Confirm, 2, false),
            GamepadActionResult::none()
        );
        assert_eq!(ctrl.begin_collapse_detail(), GamepadActionResult::none());
    }

    #[test]
    fn uninstalled_game_detail_locks_tabs_to_overview_with_no_sfx() {
        let mut ctrl = GamepadUiController::new();
        let res = ctrl.enter_detail_for(2, false);
        assert_eq!(res.effect, GamepadUiEffect::EnterDetail { card_idx: 0 });
        assert!(!ctrl.opened_is_installed());
        ctrl.finish_morph_animation();

        assert_eq!(
            ctrl.handle_command(GamepadCommand::NextTab, 2, false),
            GamepadActionResult::none()
        );
        assert_eq!(
            ctrl.handle_command(GamepadCommand::PrevTab, 2, false),
            GamepadActionResult::none()
        );
        assert_eq!(ctrl.set_detail_tab(GamepadDetailTab::Launch), None);
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Overview);
    }

    #[test]
    fn detail_tab_all_includes_appearance_between_manage_and_uninstall() {
        assert_eq!(GamepadDetailTab::ALL.len(), 7);
        assert_eq!(
            GamepadDetailTab::ALL,
            [
                GamepadDetailTab::Overview,
                GamepadDetailTab::Launch,
                GamepadDetailTab::Compatibility,
                GamepadDetailTab::Shader,
                GamepadDetailTab::Manage,
                GamepadDetailTab::Appearance,
                GamepadDetailTab::Uninstall,
            ]
        );
        assert!(GamepadDetailTab::ALL.contains(&GamepadDetailTab::Compatibility));
        assert_eq!(GamepadDetailTab::Compatibility.label(), "COMPATIBILITY");
        assert_eq!(GamepadDetailTab::Appearance.label(), "APPEARANCE");

        // Verify stepping through GamepadDetailTab::ALL via D-Pad Right/Left + set_detail_tab
        // traverses Manage -> Appearance -> Uninstall and back Uninstall -> Appearance -> Manage.
        let mut ctrl = GamepadUiController::new();
        ctrl.enter_detail(3);
        ctrl.finish_morph_animation();
        assert_eq!(ctrl.set_detail_tab(GamepadDetailTab::Manage), Some(UiSfxKind::Move));

        let step = |ctrl: &mut GamepadUiController, dir: Direction| {
            let res = ctrl.handle_command(GamepadCommand::Navigate(dir), 3, false);
            assert_eq!(res.effect, GamepadUiEffect::DetailInput(GamepadCommand::Navigate(dir)));
            let idx = GamepadDetailTab::ALL
                .iter()
                .position(|&t| t == ctrl.active_detail_tab())
                .unwrap();
            let next_idx = match dir {
                Direction::Right => (idx + 1).min(GamepadDetailTab::ALL.len() - 1),
                Direction::Left => idx.saturating_sub(1),
                _ => idx,
            };
            ctrl.set_detail_tab(GamepadDetailTab::ALL[next_idx])
        };

        assert_eq!(step(&mut ctrl, Direction::Right), Some(UiSfxKind::Move));
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Appearance);

        assert_eq!(step(&mut ctrl, Direction::Right), Some(UiSfxKind::Move));
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Uninstall);

        assert_eq!(step(&mut ctrl, Direction::Left), Some(UiSfxKind::Move));
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Appearance);

        assert_eq!(step(&mut ctrl, Direction::Left), Some(UiSfxKind::Move));
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Manage);
    }

    #[test]
    fn detail_tabs_for_includes_local_runtime_only_for_local_games() {
        assert!(!GamepadDetailTab::tabs_for(false).contains(&GamepadDetailTab::LocalRuntime));
        assert!(GamepadDetailTab::tabs_for(false).contains(&GamepadDetailTab::Overview));
        assert_eq!(GamepadDetailTab::tabs_for(false).len(), 7);
        let local_tabs = GamepadDetailTab::tabs_for(true);
        assert_eq!(local_tabs.len(), 7);
        assert!(!local_tabs.contains(&GamepadDetailTab::Overview));
        assert_eq!(local_tabs[0], GamepadDetailTab::Launch);
        assert_eq!(local_tabs[1], GamepadDetailTab::Compatibility);
        assert_eq!(local_tabs[2], GamepadDetailTab::LocalRuntime);
        assert_eq!(GamepadDetailTab::LocalRuntime.label(), "LOCAL RUNTIME");
    }

    #[test]
    fn detail_morph_lifecycle_and_seven_tab_switching() {
        let mut ctrl = GamepadUiController::new();
        let res = ctrl.handle_command(GamepadCommand::Confirm, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::EnterDetail { card_idx: 0 });
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Expanding);

        ctrl.finish_morph_animation();
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Open);

        for expected in [
            GamepadDetailTab::Launch,
            GamepadDetailTab::Compatibility,
            GamepadDetailTab::Shader,
            GamepadDetailTab::Manage,
            GamepadDetailTab::Appearance,
            GamepadDetailTab::Uninstall,
            GamepadDetailTab::Overview,
        ] {
            let sfx = ctrl.set_detail_tab(expected);
            assert_eq!(sfx, Some(UiSfxKind::Move));
            assert_eq!(ctrl.active_detail_tab(), expected);
        }

        // PrevTab / NextTab are removed in Detail (pure D-Pad navigation)
        assert_eq!(
            ctrl.handle_command(GamepadCommand::NextTab, 3, false),
            GamepadActionResult::none()
        );
        assert_eq!(
            ctrl.handle_command(GamepadCommand::PrevTab, 3, false),
            GamepadActionResult::none()
        );

        let res = ctrl.handle_command(GamepadCommand::Back, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::CollapseDetail);
        assert_eq!(res.sfx, Some(UiSfxKind::Back));
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Collapsing);

        ctrl.finish_morph_animation();
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Closed);
        assert_eq!(ctrl.surface(), GamepadSurface::Home);
    }

    #[test]
    fn embedded_capturing_back_delegates_before_collapsing_detail() {
        let mut ctrl = GamepadUiController::new();
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();
        ctrl.set_detail_tab(GamepadDetailTab::Launch);

        let res = ctrl.handle_command(GamepadCommand::Back, 2, true);
        assert_eq!(
            res.effect,
            GamepadUiEffect::DelegateToEmbeddedSettings(GamepadCommand::Back)
        );
        assert_eq!(res.sfx, None);
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Open);
    }

    #[test]
    fn sync_game_count_auto_collapses_when_opened_install_removed() {
        let mut ctrl = GamepadUiController::new();
        ctrl.set_focused_index(2, 3);
        ctrl.enter_detail(3);
        ctrl.finish_morph_animation();
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);

        ctrl.sync_game_count(1, false);
        assert_eq!(ctrl.surface(), GamepadSurface::Home);
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Closed);
        assert_eq!(ctrl.focused_index(), 0);
    }

    #[test]
    fn primary_cta_sfx_uses_play_only_for_launch() {
        assert_eq!(
            GamepadUiController::primary_cta_sfx(ButtonType::Launch),
            UiSfxKind::Play
        );
        for other in [
            ButtonType::Download,
            ButtonType::Update,
            ButtonType::Resume,
            ButtonType::Pause,
            ButtonType::Queued,
        ] {
            assert_eq!(GamepadUiController::primary_cta_sfx(other), UiSfxKind::Confirm);
        }
    }

    #[test]
    fn drawers_open_close_mutually_exclusive_and_emit_confirm_back_sfx() {
        let mut ctrl = GamepadUiController::new();

        let res = ctrl.toggle_downloads_drawer(true);
        assert_eq!(res.effect, GamepadUiEffect::OpenDownloadsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);

        let res = ctrl.toggle_settings_drawer(true);
        assert_eq!(res.effect, GamepadUiEffect::OpenSettingsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);

        let res = ctrl.handle_command(GamepadCommand::Back, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseSettingsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Back));
        assert_eq!(ctrl.surface(), GamepadSurface::Home);
    }

    #[test]
    fn home_ignores_legacy_context_menu_and_bumpers() {
        let mut ctrl = GamepadUiController::new();
        assert_eq!(ctrl.surface(), GamepadSurface::Home);

        for cmd in [
            GamepadCommand::Back,
            GamepadCommand::PrevTab,
            GamepadCommand::NextTab,
        ] {
            assert_eq!(
                ctrl.handle_command(cmd, 2, false),
                GamepadActionResult::none(),
                "Home should ignore {cmd:?}"
            );
            assert_eq!(ctrl.surface(), GamepadSurface::Home);
        }
    }

    #[test]
    fn check_update_y_toggles_downloads_drawer_from_home_and_detail() {
        // From Home -> DownloadsDrawer -> Home
        let mut ctrl = GamepadUiController::new();
        let res = ctrl.handle_command(GamepadCommand::CheckUpdate, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenDownloadsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Home);

        let res = ctrl.handle_command(GamepadCommand::CheckUpdate, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseDownloadsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Back));
        assert_eq!(ctrl.surface(), GamepadSurface::Home);

        // From Detail (Launch tab) -> DownloadsDrawer -> Detail (Launch tab preserved)
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();
        ctrl.set_detail_tab(GamepadDetailTab::Launch);

        let res = ctrl.handle_command(GamepadCommand::CheckUpdate, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenDownloadsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::CheckUpdate, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseDownloadsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Back));
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Launch);
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Open);

        // Switch between SettingsDrawer and DownloadsDrawer via Y / Start preserving Detail
        ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        let res = ctrl.handle_command(GamepadCommand::CheckUpdate, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenDownloadsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);
    }

    #[test]
    fn detail_forwards_navigate_confirm_scroll_to_detail_input_and_ignores_legacy_actions() {
        let mut ctrl = GamepadUiController::new();
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();

        for tab in [GamepadDetailTab::Overview, GamepadDetailTab::Launch] {
            ctrl.set_detail_tab(tab);
            for cmd in [
                GamepadCommand::Navigate(Direction::Down),
                GamepadCommand::Navigate(Direction::Right),
                GamepadCommand::Confirm,
                GamepadCommand::ScrollY(-1),
            ] {
                let res = ctrl.handle_command(cmd, 2, false);
                assert_eq!(res.effect, GamepadUiEffect::DetailInput(cmd));
                assert_eq!(res.sfx, None);
            }

            for ignored in [GamepadCommand::PrevTab, GamepadCommand::NextTab] {
                assert_eq!(
                    ctrl.handle_command(ignored, 2, false),
                    GamepadActionResult::none()
                );
            }
        }
    }

    #[test]
    fn start_submit_opens_and_closes_settings_drawer_across_all_surfaces() {
        // From Home -> SettingsDrawer -> Home
        let mut ctrl = GamepadUiController::new();
        let res = ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenSettingsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Home);

        let res = ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseSettingsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Back));
        assert_eq!(ctrl.surface(), GamepadSurface::Home);

        // From Detail (Overview) -> SettingsDrawer -> Detail
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();
        let res = ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Home);

        // From Detail (Launch tab) -> SettingsDrawer -> Detail (Launch tab)
        ctrl.set_detail_tab(GamepadDetailTab::Launch);
        let res = ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Launch);

        // From DownloadsDrawer (opened from Detail) -> SettingsDrawer -> Detail
        ctrl.toggle_downloads_drawer(true);
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
    }

    #[test]
    fn opening_settings_from_detail_preserves_detail_underlying_tab_and_morph_phase() {
        let mut ctrl = GamepadUiController::new();
        ctrl.enter_detail_for(3, true);
        ctrl.finish_morph_animation();
        ctrl.set_detail_tab(GamepadDetailTab::Shader);
        assert!(ctrl.is_detail_underlying());

        let res = ctrl.handle_command(GamepadCommand::Submit, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        assert!(ctrl.is_detail_underlying());
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Open);
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Shader);

        let res = ctrl.handle_command(GamepadCommand::Submit, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Open);
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Shader);
    }

    #[test]
    fn submit_respects_embedded_capturing_back_and_morphing() {
        let mut ctrl = GamepadUiController::new();
        ctrl.enter_detail(2);
        // While Expanding, Submit must be ignored
        assert_eq!(
            ctrl.handle_command(GamepadCommand::Submit, 2, false),
            GamepadActionResult::none()
        );
        assert_eq!(ctrl.toggle_settings_drawer(true), GamepadActionResult::none());

        ctrl.finish_morph_animation();
        ctrl.set_detail_tab(GamepadDetailTab::Launch);

        // While embedded_capturing_back is true in Detail, Submit delegates instead of opening SettingsDrawer
        let res = ctrl.handle_command(GamepadCommand::Submit, 2, true);
        assert_eq!(
            res.effect,
            GamepadUiEffect::DelegateToEmbeddedSettings(GamepadCommand::Submit)
        );
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);

        // Open SettingsDrawer, then with embedded_capturing_back == true, Submit delegates to settings
        ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        let res = ctrl.handle_command(GamepadCommand::Submit, 2, true);
        assert_eq!(
            res.effect,
            GamepadUiEffect::DelegateToSettings(GamepadCommand::Submit)
        );
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);

        // In DownloadsDrawer with embedded_capturing_back == true, Submit delegates to downloads
        ctrl.toggle_downloads_drawer(true);
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);
        let res = ctrl.handle_command(GamepadCommand::Submit, 2, true);
        assert_eq!(
            res.effect,
            GamepadUiEffect::DelegateToDownloads(GamepadCommand::Submit)
        );
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);

        // While Collapsing, toggle_settings_drawer / Submit must be ignored
        ctrl.toggle_downloads_drawer(false);
        ctrl.begin_collapse_detail();
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Collapsing);
        assert_eq!(
            ctrl.handle_command(GamepadCommand::Submit, 2, false),
            GamepadActionResult::none()
        );
        assert_eq!(ctrl.toggle_settings_drawer(true), GamepadActionResult::none());
    }

    #[test]
    fn sync_game_count_clears_return_surface_when_detail_underlying_removed() {
        let mut ctrl = GamepadUiController::new();
        ctrl.set_focused_index(1, 2);
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();
        ctrl.set_detail_tab(GamepadDetailTab::Manage);
        ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);
        assert!(ctrl.is_detail_underlying());

        ctrl.sync_game_count(1, false);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Home);
        assert!(!ctrl.is_detail_underlying());
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Closed);
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Overview);
        assert!(ctrl.opened_is_installed());

        // Closing SettingsDrawer now returns to Home, not Detail
        let res = ctrl.handle_command(GamepadCommand::Submit, 1, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::Home);
    }

    #[test]
    fn open_settings_x_toggles_notifications_drawer_from_home_and_detail() {
        // From Home -> NotificationsDrawer -> Home
        let mut ctrl = GamepadUiController::new();
        let res = ctrl.handle_command(GamepadCommand::OpenSettings, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenNotificationsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::NotificationsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Home);
        assert!(!ctrl.is_detail_underlying());

        let res = ctrl.handle_command(GamepadCommand::OpenSettings, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseNotificationsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Back));
        assert_eq!(ctrl.surface(), GamepadSurface::Home);

        // From Detail (Compatibility tab) -> NotificationsDrawer -> Detail (tab & morph preserved)
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();
        ctrl.set_detail_tab(GamepadDetailTab::Compatibility);

        let res = ctrl.handle_command(GamepadCommand::OpenSettings, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenNotificationsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::NotificationsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);
        assert!(ctrl.is_detail_underlying());
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Open);

        let res = ctrl.handle_command(GamepadCommand::Back, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseNotificationsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Back));
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Compatibility);
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Open);
    }

    #[test]
    fn switching_between_downloads_notifications_and_settings_preserves_return_surface() {
        let mut ctrl = GamepadUiController::new();
        ctrl.enter_detail(3);
        ctrl.finish_morph_animation();
        ctrl.set_detail_tab(GamepadDetailTab::Shader);

        // Detail -> DownloadsDrawer -> NotificationsDrawer -> SettingsDrawer -> NotificationsDrawer -> Detail
        let res = ctrl.handle_command(GamepadCommand::CheckUpdate, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenDownloadsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::OpenSettings, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenNotificationsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::NotificationsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::Submit, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::OpenSettings, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenNotificationsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::NotificationsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::CheckUpdate, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenDownloadsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        let res = ctrl.handle_command(GamepadCommand::Back, 3, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseDownloadsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Shader);
    }

    #[test]
    fn embedded_capturing_back_blocks_x_open_settings_and_delegates_in_notifications_drawer() {
        let mut ctrl = GamepadUiController::new();
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();

        // In Detail Overview tab with embedded_capturing_back = true -> None
        assert_eq!(
            ctrl.handle_command(GamepadCommand::OpenSettings, 2, true),
            GamepadActionResult::none()
        );
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);

        // In Detail non-Overview tab with embedded_capturing_back = true -> DelegateToEmbeddedSettings
        ctrl.set_detail_tab(GamepadDetailTab::Launch);
        let res = ctrl.handle_command(GamepadCommand::OpenSettings, 2, true);
        assert_eq!(
            res.effect,
            GamepadUiEffect::DelegateToEmbeddedSettings(GamepadCommand::OpenSettings)
        );
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);

        // In DownloadsDrawer with embedded_capturing_back = true -> DelegateToDownloads
        ctrl.toggle_downloads_drawer(true);
        let res = ctrl.handle_command(GamepadCommand::OpenSettings, 2, true);
        assert_eq!(
            res.effect,
            GamepadUiEffect::DelegateToDownloads(GamepadCommand::OpenSettings)
        );
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);

        // In SettingsDrawer with embedded_capturing_back = true -> DelegateToSettings
        ctrl.toggle_settings_drawer(true);
        let res = ctrl.handle_command(GamepadCommand::OpenSettings, 2, true);
        assert_eq!(
            res.effect,
            GamepadUiEffect::DelegateToSettings(GamepadCommand::OpenSettings)
        );
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);

        // In NotificationsDrawer with embedded_capturing_back = true -> DelegateToNotifications
        ctrl.toggle_notifications_drawer(true);
        for cmd in [
            GamepadCommand::OpenSettings,
            GamepadCommand::Back,
            GamepadCommand::Navigate(Direction::Down),
        ] {
            let res = ctrl.handle_command(cmd, 2, true);
            assert_eq!(res.effect, GamepadUiEffect::DelegateToNotifications(cmd));
            assert_eq!(res.sfx, None);
            assert_eq!(ctrl.surface(), GamepadSurface::NotificationsDrawer);
        }
    }

    #[test]
    fn open_context_menu_opens_library_overlay_from_home_detail_and_drawers() {
        // From Home -> LibraryOverlay
        let mut ctrl = GamepadUiController::new();
        let res = ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenLibraryOverlay);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::LibraryOverlay);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Home);

        // Close back to Home, then open from Detail (preserves Detail & tab)
        ctrl.toggle_library_overlay(false);
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();
        ctrl.set_detail_tab(GamepadDetailTab::Launch);

        let res = ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenLibraryOverlay);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::LibraryOverlay);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);
        assert!(ctrl.is_detail_underlying());

        // From each of the 3 drawers -> LibraryOverlay (preserves return_surface = Detail)
        for drawer_open in [
            GamepadCommand::CheckUpdate,
            GamepadCommand::Submit,
            GamepadCommand::OpenSettings,
        ] {
            ctrl.handle_command(drawer_open, 2, false);
            let res = ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
            assert_eq!(res.effect, GamepadUiEffect::OpenLibraryOverlay);
            assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
            assert_eq!(ctrl.surface(), GamepadSurface::LibraryOverlay);
            assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);
        }
    }

    #[test]
    fn library_overlay_back_and_select_close_to_return_surface() {
        // From Home: Back closes to Home
        let mut ctrl = GamepadUiController::new();
        ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        let res = ctrl.handle_command(GamepadCommand::Back, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseLibraryOverlay);
        assert_eq!(res.sfx, Some(UiSfxKind::Back));
        assert_eq!(ctrl.surface(), GamepadSurface::Home);

        // From Detail: OpenContextMenu (Select) closes to Detail preserving tab & morph
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();
        ctrl.set_detail_tab(GamepadDetailTab::Manage);
        ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        assert_eq!(ctrl.surface(), GamepadSurface::LibraryOverlay);

        let res = ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::CloseLibraryOverlay);
        assert_eq!(res.sfx, Some(UiSfxKind::Back));
        assert_eq!(ctrl.surface(), GamepadSurface::Detail);
        assert_eq!(ctrl.active_detail_tab(), GamepadDetailTab::Manage);
        assert_eq!(ctrl.morph_phase(), CardMorphPhase::Open);
    }

    #[test]
    fn library_overlay_back_delegates_when_capturing_back() {
        let mut ctrl = GamepadUiController::new();
        ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        assert_eq!(ctrl.surface(), GamepadSurface::LibraryOverlay);

        let res = ctrl.handle_command(GamepadCommand::Back, 2, true);
        assert_eq!(
            res.effect,
            GamepadUiEffect::DelegateToLibrary(GamepadCommand::Back)
        );
        assert_eq!(res.sfx, None);
        assert_eq!(ctrl.surface(), GamepadSurface::LibraryOverlay);
    }

    #[test]
    fn library_overlay_sibling_drawer_shortcuts_switch_directly() {
        let mut ctrl = GamepadUiController::new();
        ctrl.enter_detail(2);
        ctrl.finish_morph_animation();

        // LibraryOverlay -> SettingsDrawer
        ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        let res = ctrl.handle_command(GamepadCommand::Submit, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenSettingsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::SettingsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        // LibraryOverlay -> DownloadsDrawer
        ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        let res = ctrl.handle_command(GamepadCommand::CheckUpdate, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenDownloadsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);

        // LibraryOverlay -> NotificationsDrawer
        ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        let res = ctrl.handle_command(GamepadCommand::OpenSettings, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenNotificationsDrawer);
        assert_eq!(ctrl.surface(), GamepadSurface::NotificationsDrawer);
        assert_eq!(ctrl.return_surface(), GamepadSurface::Detail);
    }

    #[test]
    fn library_overlay_delegates_navigation_confirm_and_scroll() {
        let mut ctrl = GamepadUiController::new();
        ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        assert_eq!(ctrl.surface(), GamepadSurface::LibraryOverlay);

        for cmd in [
            GamepadCommand::Navigate(Direction::Down),
            GamepadCommand::Navigate(Direction::Right),
            GamepadCommand::Confirm,
            GamepadCommand::ScrollY(-1),
        ] {
            let res = ctrl.handle_command(cmd, 2, false);
            assert_eq!(res.effect, GamepadUiEffect::DelegateToLibrary(cmd));
            assert_eq!(res.sfx, None);
            assert_eq!(ctrl.surface(), GamepadSurface::LibraryOverlay);
        }
    }
}
