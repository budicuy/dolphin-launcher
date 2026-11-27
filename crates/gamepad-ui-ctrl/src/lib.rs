//! Headless state machine for Gamepad Mode UI navigation, morphing, drawers, and SFX mapping.

use hyperx_domain::ButtonType;
use hyperx_gamepad::{Direction, GamepadCommand};
use hyperx_ui_sfx::UiSfxKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GamepadSurface {
    #[default]
    Home,
    Detail,
    DownloadsDrawer,
    SettingsDrawer,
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
    Shader,
    Manage,
    Uninstall,
}

impl GamepadDetailTab {
    pub const ALL: [Self; 6] = [
        Self::Overview,
        Self::Launch,
        Self::Compatibility,
        Self::Shader,
        Self::Manage,
        Self::Uninstall,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "OVERVIEW",
            Self::Launch => "LAUNCH",
            Self::Compatibility => "COMPATIBILITY",
            Self::Shader => "SHADER",
            Self::Manage => "MANAGE",
            Self::Uninstall => "UNINSTALL",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Overview => Self::Launch,
            Self::Launch => Self::Compatibility,
            Self::Compatibility => Self::Shader,
            Self::Shader => Self::Manage,
            Self::Manage => Self::Uninstall,
            Self::Uninstall => Self::Overview,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Overview => Self::Uninstall,
            Self::Launch => Self::Overview,
            Self::Compatibility => Self::Launch,
            Self::Shader => Self::Compatibility,
            Self::Manage => Self::Shader,
            Self::Uninstall => Self::Manage,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GamepadUiEffect {
    None,
    SelectCard(usize),
    OpenAddGameModal,
    EnterDetail { card_idx: usize },
    CollapseDetail,
    SwitchDetailTab(GamepadDetailTab),
    TriggerPrimaryAction,
    OpenGameFolder,
    OpenDownloadsDrawer,
    CloseDownloadsDrawer,
    OpenSettingsDrawer,
    CloseSettingsDrawer,
    DelegateToEmbeddedSettings(GamepadCommand),
    DelegateToDownloads(GamepadCommand),
    DelegateToSettings(GamepadCommand),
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

#[derive(Debug, Clone, Default)]
pub struct GamepadUiController {
    surface: GamepadSurface,
    morph_phase: CardMorphPhase,
    focused_index: usize,
    active_detail_tab: GamepadDetailTab,
}

impl GamepadUiController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn surface(&self) -> GamepadSurface {
        self.surface
    }

    pub fn morph_phase(&self) -> CardMorphPhase {
        self.morph_phase
    }

    pub fn focused_index(&self) -> usize {
        self.focused_index
    }

    pub fn is_add_card_focused(&self, game_count: usize) -> bool {
        self.focused_index >= game_count
    }

    pub fn active_detail_tab(&self) -> GamepadDetailTab {
        self.active_detail_tab
    }

    pub fn sync_game_count(&mut self, game_count: usize, opened_install_still_exists: bool) {
        if self.surface == GamepadSurface::Detail && !opened_install_still_exists {
            self.surface = GamepadSurface::Home;
            self.morph_phase = CardMorphPhase::Closed;
            self.active_detail_tab = GamepadDetailTab::Overview;
        }
        // Valid indices are 0..=game_count (where `game_count` is the `+ Add / Import Game` card).
        if self.focused_index > game_count {
            self.focused_index = game_count;
        }
    }

    pub fn set_focused_index(&mut self, idx: usize, game_count: usize) -> Option<UiSfxKind> {
        let clamped = idx.min(game_count);
        if clamped != self.focused_index {
            self.focused_index = clamped;
            Some(UiSfxKind::Move)
        } else {
            None
        }
    }

    pub fn enter_detail(&mut self, game_count: usize) -> GamepadActionResult {
        if self.is_add_card_focused(game_count) {
            return GamepadActionResult::with_sfx(
                GamepadUiEffect::OpenAddGameModal,
                UiSfxKind::Confirm,
            );
        }
        let card_idx = self.focused_index;
        self.surface = GamepadSurface::Detail;
        self.morph_phase = CardMorphPhase::Expanding;
        self.active_detail_tab = GamepadDetailTab::Overview;
        GamepadActionResult::with_sfx(
            GamepadUiEffect::EnterDetail { card_idx },
            UiSfxKind::Confirm,
        )
    }

    pub fn begin_collapse_detail(&mut self) -> GamepadActionResult {
        if self.surface != GamepadSurface::Detail {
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
        if self.active_detail_tab != tab {
            self.active_detail_tab = tab;
            Some(UiSfxKind::Move)
        } else {
            None
        }
    }

    pub fn toggle_downloads_drawer(&mut self, open: bool) -> GamepadActionResult {
        if open {
            if self.surface == GamepadSurface::DownloadsDrawer {
                return GamepadActionResult::none();
            }
            self.surface = GamepadSurface::DownloadsDrawer;
            self.morph_phase = CardMorphPhase::Closed;
            GamepadActionResult::with_sfx(GamepadUiEffect::OpenDownloadsDrawer, UiSfxKind::Confirm)
        } else if self.surface == GamepadSurface::DownloadsDrawer {
            self.surface = GamepadSurface::Home;
            GamepadActionResult::with_sfx(GamepadUiEffect::CloseDownloadsDrawer, UiSfxKind::Back)
        } else {
            GamepadActionResult::none()
        }
    }

    pub fn toggle_settings_drawer(&mut self, open: bool) -> GamepadActionResult {
        if open {
            if self.surface == GamepadSurface::SettingsDrawer {
                return GamepadActionResult::none();
            }
            self.surface = GamepadSurface::SettingsDrawer;
            self.morph_phase = CardMorphPhase::Closed;
            GamepadActionResult::with_sfx(GamepadUiEffect::OpenSettingsDrawer, UiSfxKind::Confirm)
        } else if self.surface == GamepadSurface::SettingsDrawer {
            self.surface = GamepadSurface::Home;
            GamepadActionResult::with_sfx(GamepadUiEffect::CloseSettingsDrawer, UiSfxKind::Back)
        } else {
            GamepadActionResult::none()
        }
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
                    let next_idx = self.focused_index.saturating_add(1).min(game_count);
                    if let Some(sfx) = self.set_focused_index(next_idx, game_count) {
                        GamepadActionResult::with_sfx(GamepadUiEffect::SelectCard(next_idx), sfx)
                    } else {
                        GamepadActionResult::none()
                    }
                }
                GamepadCommand::Confirm => self.enter_detail(game_count),
                GamepadCommand::OpenSettings => self.toggle_settings_drawer(true),
                GamepadCommand::PrevTab => self.toggle_downloads_drawer(true),
                GamepadCommand::NextTab => self.toggle_settings_drawer(true),
                GamepadCommand::OpenContextMenu | GamepadCommand::CheckUpdate => {
                    self.toggle_downloads_drawer(true)
                }
                _ => GamepadActionResult::none(),
            },
            GamepadSurface::Detail => {
                if cmd == GamepadCommand::Back {
                    if embedded_capturing_back
                        && self.active_detail_tab != GamepadDetailTab::Overview
                    {
                        return GamepadActionResult {
                            effect: GamepadUiEffect::DelegateToEmbeddedSettings(
                                GamepadCommand::Back,
                            ),
                            sfx: None,
                        };
                    }
                    return self.begin_collapse_detail();
                }

                match cmd {
                    GamepadCommand::NextTab => {
                        let next_tab = self.active_detail_tab.next();
                        let sfx = self.set_detail_tab(next_tab);
                        GamepadActionResult {
                            effect: GamepadUiEffect::SwitchDetailTab(next_tab),
                            sfx,
                        }
                    }
                    GamepadCommand::PrevTab => {
                        let prev_tab = self.active_detail_tab.prev();
                        let sfx = self.set_detail_tab(prev_tab);
                        GamepadActionResult {
                            effect: GamepadUiEffect::SwitchDetailTab(prev_tab),
                            sfx,
                        }
                    }
                    GamepadCommand::Confirm if self.active_detail_tab == GamepadDetailTab::Overview => {
                        GamepadActionResult {
                            effect: GamepadUiEffect::TriggerPrimaryAction,
                            sfx: None,
                        }
                    }
                    GamepadCommand::OpenContextMenu
                        if self.active_detail_tab == GamepadDetailTab::Overview =>
                    {
                        GamepadActionResult::with_sfx(
                            GamepadUiEffect::OpenGameFolder,
                            UiSfxKind::Confirm,
                        )
                    }
                    other if self.active_detail_tab != GamepadDetailTab::Overview => {
                        GamepadActionResult {
                            effect: GamepadUiEffect::DelegateToEmbeddedSettings(other),
                            sfx: None,
                        }
                    }
                    _ => GamepadActionResult::none(),
                }
            }
            GamepadSurface::DownloadsDrawer => {
                if cmd == GamepadCommand::Back && !embedded_capturing_back {
                    return self.toggle_downloads_drawer(false);
                }
                if cmd == GamepadCommand::OpenSettings {
                    return self.toggle_settings_drawer(true);
                }
                GamepadActionResult {
                    effect: GamepadUiEffect::DelegateToDownloads(cmd),
                    sfx: None,
                }
            }
            GamepadSurface::SettingsDrawer => {
                if (cmd == GamepadCommand::Back && !embedded_capturing_back)
                    || (cmd == GamepadCommand::OpenSettings && !embedded_capturing_back)
                {
                    return self.toggle_settings_drawer(false);
                }
                GamepadActionResult {
                    effect: GamepadUiEffect::DelegateToSettings(cmd),
                    sfx: None,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_library_focuses_add_card_and_confirm_opens_add_modal() {
        let mut ctrl = GamepadUiController::new();
        ctrl.sync_game_count(0, true);
        assert_eq!(ctrl.focused_index(), 0);
        assert!(ctrl.is_add_card_focused(0));

        let res = ctrl.handle_command(GamepadCommand::Confirm, 0, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenAddGameModal);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::Home);
    }

    #[test]
    fn carousel_navigation_clamps_bounds_and_emits_move_sfx_only_on_change() {
        let mut ctrl = GamepadUiController::new();
        let game_count = 2; // indices 0, 1 = games; index 2 = + Add / Import Game

        // Left at 0 clamps and emits no SFX
        let res = ctrl.handle_command(GamepadCommand::Navigate(Direction::Left), game_count, false);
        assert_eq!(res.effect, GamepadUiEffect::None);
        assert_eq!(res.sfx, None);
        assert_eq!(ctrl.focused_index(), 0);

        // Right -> 1, 2
        let res = ctrl.handle_command(GamepadCommand::Navigate(Direction::Right), game_count, false);
        assert_eq!(res.effect, GamepadUiEffect::SelectCard(1));
        assert_eq!(res.sfx, Some(UiSfxKind::Move));

        let res = ctrl.handle_command(GamepadCommand::Navigate(Direction::Right), game_count, false);
        assert_eq!(res.effect, GamepadUiEffect::SelectCard(2));
        assert_eq!(res.sfx, Some(UiSfxKind::Move));
        assert!(ctrl.is_add_card_focused(game_count));

        // Right at 2 clamps and emits no SFX
        let res = ctrl.handle_command(GamepadCommand::Navigate(Direction::Right), game_count, false);
        assert_eq!(res.effect, GamepadUiEffect::None);
        assert_eq!(res.sfx, None);
        assert_eq!(ctrl.focused_index(), 2);
    }

    #[test]
    fn detail_morph_lifecycle_and_six_tab_switching() {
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
            GamepadDetailTab::Uninstall,
            GamepadDetailTab::Overview,
        ] {
            let res = ctrl.handle_command(GamepadCommand::NextTab, 3, false);
            assert_eq!(res.effect, GamepadUiEffect::SwitchDetailTab(expected));
            assert_eq!(res.sfx, Some(UiSfxKind::Move));
            assert_eq!(ctrl.active_detail_tab(), expected);
        }

        let res = ctrl.handle_command(GamepadCommand::PrevTab, 3, false);
        assert_eq!(
            res.effect,
            GamepadUiEffect::SwitchDetailTab(GamepadDetailTab::Uninstall)
        );
        assert_eq!(res.sfx, Some(UiSfxKind::Move));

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
        assert_eq!(ctrl.focused_index(), 1);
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
    fn open_context_menu_on_home_opens_downloads_drawer_with_confirm_sfx() {
        let mut ctrl = GamepadUiController::new();
        assert_eq!(ctrl.surface(), GamepadSurface::Home);

        let res = ctrl.handle_command(GamepadCommand::OpenContextMenu, 2, false);
        assert_eq!(res.effect, GamepadUiEffect::OpenDownloadsDrawer);
        assert_eq!(res.sfx, Some(UiSfxKind::Confirm));
        assert_eq!(ctrl.surface(), GamepadSurface::DownloadsDrawer);
    }
}
