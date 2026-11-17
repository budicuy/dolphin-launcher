//! Game library, installation cards, and details state.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

use hyperx_domain::{
    BootstrapSnapshot, GameEntry, InstallCard, InstallDetails, InstallId, InstallSettings,
    RepoEntry,
};

/// Reactive game library state holding cards, active selection, and repositories.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LibraryState {
    pub catalog: Vec<GameEntry>,
    pub installs: Vec<InstallCard>,
    pub active_install_id: Option<InstallId>,
    pub selected_catalog_game_id: Option<String>,
    pub details: HashMap<InstallId, InstallDetails>,
    pub settings: HashMap<InstallId, InstallSettings>,
    pub repositories: Vec<RepoEntry>,
}

impl LibraryState {
    /// Applies an initial bootstrap snapshot from the backend.
    pub fn apply_bootstrap(&mut self, snapshot: &BootstrapSnapshot) {
        self.installs = snapshot.installs.clone();
        self.sort_installs();
        self.active_install_id = snapshot.active_install_id.clone();
        self.selected_catalog_game_id = if self.active_install_id.is_none() {
            snapshot.catalog.first().map(|g| g.id.clone())
        } else {
            None
        };
        self.repositories = snapshot.repositories.clone();
        self.catalog = snapshot.catalog.clone();
        self.settings = snapshot.install_settings.clone();
    }

    /// Sorts install cards in ascending order of their `sort_order` index.
    pub fn sort_installs(&mut self) {
        self.installs.sort_by_key(|card| card.sort_order);
    }

    /// Returns a reference to the active installation card, if one is selected.
    pub fn active_install(&self) -> Option<&InstallCard> {
        let active_id = self.active_install_id.as_ref()?;
        self.installs.iter().find(|card| &card.id == active_id)
    }

    /// Returns cached details for the currently active installation.
    pub fn active_details(&self) -> Option<&InstallDetails> {
        let active_id = self.active_install_id.as_ref()?;
        self.details.get(active_id)
    }

    /// Resolves the best available icon asset path for an installation (card -> details -> catalog).
    pub fn icon_for_install(&self, install_id: &str) -> Option<&str> {
        let card = self.installs.iter().find(|card| card.id == install_id);
        let details = self.details.get(install_id);
        let catalog_icon = card.and_then(|c| {
            self.catalog
                .iter()
                .find(|entry| entry.id == c.game_id)
                .and_then(|entry| entry.icon_url.as_deref())
        });
        crate::views::pick_game_icon_path([
            card.and_then(|c| c.icon_path.as_deref()),
            details.and_then(|d| d.icon_url.as_deref()),
            catalog_icon,
        ])
    }

    /// Selects an installation by ID.
    pub fn select_install(&mut self, id: InstallId) {
        self.active_install_id = Some(id);
        self.selected_catalog_game_id = None;
    }

    /// Selects a catalog game by `game_id` (activating its install if present, or viewing its uninstalled page).
    pub fn select_catalog_game(&mut self, game_id: String) {
        if let Some(card) = self.installs.iter().find(|c| c.game_id == game_id) {
            self.active_install_id = Some(card.id.clone());
            self.selected_catalog_game_id = None;
        } else {
            self.active_install_id = None;
            self.selected_catalog_game_id = Some(game_id);
        }
    }

    /// Returns the active catalog entry for either the active install or selected uninstalled game.
    pub fn active_catalog_entry(&self) -> Option<&GameEntry> {
        if let Some(card) = self.active_install()
            && let Some(entry) = self.catalog.iter().find(|g| g.id == card.game_id)
        {
            return Some(entry);
        }
        if let Some(gid) = &self.selected_catalog_game_id
            && let Some(entry) = self.catalog.iter().find(|g| &g.id == gid)
        {
            return Some(entry);
        }
        self.catalog.first()
    }

    /// Stores or updates detailed view data for an installation.
    pub fn set_details(&mut self, details: InstallDetails) {
        self.details.insert(details.id.clone(), details);
    }

    /// Updates the complete list of install cards, restores sort ordering,
    /// prunes details/settings for removed installs, and updates active selection if removed.
    pub fn update_installs(&mut self, installs: Vec<InstallCard>) {
        self.installs = installs;
        self.sort_installs();

        let valid_ids: std::collections::HashSet<&str> =
            self.installs.iter().map(|card| card.id.as_str()).collect();
        self.details.retain(|id, _| valid_ids.contains(id.as_str()));
        self.settings
            .retain(|id, _| valid_ids.contains(id.as_str()));

        if let Some(active) = &self.active_install_id
            && !valid_ids.contains(active.as_str())
        {
            self.active_install_id = self.installs.first().map(|card| card.id.clone());
        }
    }

    /// Sets the available repository manifests list.
    pub fn set_repositories(&mut self, repos: Vec<RepoEntry>) {
        self.repositories = repos;
    }

    /// Sets the catalog of installable games for the drawer.
    pub fn set_catalog(&mut self, catalog: Vec<GameEntry>) {
        self.catalog = catalog;
    }

    /// Inserts or updates installation-specific settings.
    pub fn set_install_settings(&mut self, install_id: InstallId, settings: InstallSettings) {
        self.settings.insert(install_id, settings);
    }
}

/// GPUI entity wrapper for [`LibraryState`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct LibraryEntity(pub LibraryState);

impl Deref for LibraryEntity {
    type Target = LibraryState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for LibraryEntity {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl LibraryEntity {
    /// Creates a new library entity.
    pub fn new() -> Self {
        Self(LibraryState::default())
    }
}
