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
        self.repositories = snapshot.repositories.clone();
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

    /// Selects an installation by ID.
    pub fn select_install(&mut self, id: InstallId) {
        self.active_install_id = Some(id);
    }

    /// Stores or updates detailed view data for an installation.
    pub fn set_details(&mut self, details: InstallDetails) {
        self.details.insert(details.id.clone(), details);
    }

    /// Updates the complete list of install cards and restores sort ordering.
    pub fn update_installs(&mut self, installs: Vec<InstallCard>) {
        self.installs = installs;
        self.sort_installs();
    }

    /// Sets the available repository manifests list.
    pub fn set_repositories(&mut self, repos: Vec<RepoEntry>) {
        self.repositories = repos;
    }

    /// Sets the catalog of installable games for the drawer.
    pub fn set_catalog(&mut self, catalog: Vec<GameEntry>) {
        self.catalog = catalog;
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
