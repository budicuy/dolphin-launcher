//! GPUI entity wrapper for [`NavigationState`].

use std::ops::{Deref, DerefMut};

pub use dolphin_app_state::NavigationState;

/// GPUI entity wrapper for [`NavigationState`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NavigationEntity {
    pub state: NavigationState,
    pending_open_steamgriddb_settings: bool,
    pending_open_dolphin_hud_settings: bool,
    pending_open_local_game_settings: bool,
    pending_open_hud_preview_lightbox: bool,
    pending_download_import_mode: bool,
}

impl Deref for NavigationEntity {
    type Target = NavigationState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl DerefMut for NavigationEntity {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}

impl NavigationEntity {
    /// Creates a new navigation entity initialized to default.
    pub fn new() -> Self {
        Self::default()
    }

    /// Mutates navigation state and notifies observers immediately.
    pub fn update_and_notify<C: gpui::AppContext>(
        entity: &gpui::Entity<Self>,
        cx: &mut C,
        mutate: impl FnOnce(&mut Self),
    ) {
        entity.update(cx, |nav, cx| {
            mutate(nav);
            cx.notify();
        });
    }

    /// Dismisses top layer delegating to inner state.
    pub fn dismiss_top_layer(&mut self) -> bool {
        self.state.dismiss_top_layer()
    }

    /// Requests a one-shot deep-link to Settings → General & UI → SteamGridDB API Key.
    pub fn request_open_steamgriddb_settings(&mut self) {
        self.pending_open_steamgriddb_settings = true;
    }

    /// Consumes the pending SteamGridDB Settings deep-link request (one-shot).
    pub fn take_open_steamgriddb_settings(&mut self) -> bool {
        std::mem::take(&mut self.pending_open_steamgriddb_settings)
    }

    /// Requests a one-shot deep-link to Settings → Dolphin HUD.
    pub fn request_open_dolphin_hud_settings(&mut self) {
        self.pending_open_dolphin_hud_settings = true;
    }

    /// Consumes the pending Dolphin HUD Settings deep-link request (one-shot).
    pub fn take_open_dolphin_hud_settings(&mut self) -> bool {
        std::mem::take(&mut self.pending_open_dolphin_hud_settings)
    }

    /// Requests a one-shot deep-link to Settings → Setup Local Game.
    pub fn request_open_local_game_settings(&mut self) {
        self.pending_open_local_game_settings = true;
    }

    /// Consumes the pending Setup Local Game Settings deep-link request (one-shot).
    pub fn take_open_local_game_settings(&mut self) -> bool {
        std::mem::take(&mut self.pending_open_local_game_settings)
    }

    /// Requests opening the frameless full-window Dolphin HUD overview preview lightbox.
    pub fn request_open_hud_preview_lightbox(&mut self) {
        self.pending_open_hud_preview_lightbox = true;
    }

    /// Consumes the pending Dolphin HUD preview lightbox request (one-shot).
    pub fn take_open_hud_preview_lightbox(&mut self) -> bool {
        std::mem::take(&mut self.pending_open_hud_preview_lightbox)
    }

    /// Marks the next `DownloadGame` popup open to start in Import Existing Installation mode.
    pub fn request_download_import_mode(&mut self) {
        self.pending_download_import_mode = true;
    }

    /// Consumes the pending Import Existing Installation mode flag (one-shot).
    pub fn take_download_import_mode(&mut self) -> bool {
        std::mem::take(&mut self.pending_download_import_mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_steamgriddb_deeplink_is_one_shot() {
        let mut nav = NavigationEntity::new();
        assert!(!nav.take_open_steamgriddb_settings());

        nav.request_open_steamgriddb_settings();
        assert!(nav.take_open_steamgriddb_settings());
        assert!(!nav.take_open_steamgriddb_settings());
    }

    #[test]
    fn navigation_dolphin_hud_deeplink_is_one_shot() {
        let mut nav = NavigationEntity::new();
        assert!(!nav.take_open_dolphin_hud_settings());

        nav.request_open_dolphin_hud_settings();
        assert!(nav.take_open_dolphin_hud_settings());
        assert!(!nav.take_open_dolphin_hud_settings());
    }

    #[test]
    fn navigation_local_game_settings_deeplink_is_one_shot() {
        let mut nav = NavigationEntity::new();
        assert!(!nav.take_open_local_game_settings());

        nav.request_open_local_game_settings();
        assert!(nav.take_open_local_game_settings());
        assert!(!nav.take_open_local_game_settings());
    }
}
