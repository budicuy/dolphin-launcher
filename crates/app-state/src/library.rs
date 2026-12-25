//! Game library, installation cards, and details state.

use std::collections::{HashMap, HashSet};

use dolphin_domain::{
    BootstrapSnapshot, GameEntry, InstallCard, InstallDetails, InstallId, InstallSettings,
};

use crate::helpers::pick_game_icon_path;

/// Headless game library state holding cards, catalog entries, details, and settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LibraryState {
    pub catalog: Vec<GameEntry>,
    pub installs: Vec<InstallCard>,
    pub active_install_id: Option<InstallId>,
    pub selected_catalog_game_id: Option<String>,
    pub details: HashMap<InstallId, InstallDetails>,
    pub settings: HashMap<InstallId, InstallSettings>,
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
        self.catalog = snapshot.catalog.clone();
        self.details = snapshot.install_details.clone();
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
        pick_game_icon_path([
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

    /// Optimistically selects an existing installation by ID before backend persistence completes.
    pub fn select_install_optimistic(&mut self, id: &str) -> bool {
        if self.installs.iter().any(|card| card.id == id) {
            self.active_install_id = Some(id.to_string());
            self.selected_catalog_game_id = None;
            true
        } else {
            false
        }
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

        let valid_ids: HashSet<&str> =
            self.installs.iter().map(|card| card.id.as_str()).collect();
        self.details.retain(|id, _| valid_ids.contains(id.as_str()));
        for card in &self.installs {
            if let Some(details) = self.details.get_mut(&card.id) {
                details.version = card.installed_version.clone();
                details.latest_version = Some(card.latest_version.clone());
                // Keep `version_synced` derived from the latest card version marker.
                details.version_synced =
                    dolphin_domain::is_version_synced(&card.installed_version);
            }
        }
        self.settings
            .retain(|id, _| valid_ids.contains(id.as_str()));

        if let Some(active) = &self.active_install_id
            && !valid_ids.contains(active.as_str())
        {
            self.active_install_id = self.installs.first().map(|card| card.id.clone());
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_card(
        id: &str,
        game_id: &str,
        sort_order: u16,
        icon_path: Option<&str>,
    ) -> InstallCard {
        InstallCard {
            id: id.into(),
            game_id: game_id.into(),
            display_name: id.into(),
            icon_path: icon_path.map(str::to_string),
            background_image_path: None,
            installed_version: "1.0.0".into(),
            latest_version: "1.0.0".into(),
            sort_order,
            is_local_game: false,
            has_custom_background: false,
            last_played_at: None,
        }
    }

    #[test]
    fn library_state_sorts_prunes_and_resolves_icons() {
        let mut lib = LibraryState::default();
        lib.set_catalog(vec![GameEntry {
            id: "g1".into(),
            title: "Game 1".into(),
            description: String::new(),
            icon_url: Some("catalog/g1.png".into()),
            background_image_path: None,
            overview: dolphin_domain::GameOverviewMetadata::default(),
            latest_version: "1.0.0".into(),
            installed: true,
            download_size_bytes: 0,
            installed_size_bytes: 0,
        }]);
        lib.update_installs(vec![
            make_card("i2", "g2", 2, None),
            make_card("i1", "g1", 0, None),
        ]);
        assert_eq!(lib.installs[0].id, "i1");
        assert_eq!(lib.installs[1].id, "i2");

        // Icon falls back to catalog when card and details lack icon
        assert_eq!(lib.icon_for_install("i1"), Some("catalog/g1.png"));

        lib.select_install("i2".into());
        lib.set_details(InstallDetails {
            id: "i2".into(),
            game_id: "g2".into(),
            display_name: "Game 2".into(),
            version: "1.0.0".into(),
            latest_version: None,
            icon_url: Some("details/i2.png".into()),
            background_image_path: None,
            version_synced: true,
            install_path: "/games/g2".into(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            has_custom_background: false,
        });
        assert_eq!(lib.icon_for_install("i2"), Some("details/i2.png"));

        // Removing i2 prunes details/settings and moves active_install_id to i1
        lib.set_install_settings("i2".into(), InstallSettings::default());
        lib.update_installs(vec![make_card("i1", "g1", 0, Some("card/i1.png"))]);
        assert_eq!(lib.active_install_id.as_deref(), Some("i1"));
        assert!(!lib.details.contains_key("i2"));
        assert!(!lib.settings.contains_key("i2"));
        assert_eq!(lib.icon_for_install("i1"), Some("card/i1.png"));
    }

    #[test]
    fn apply_bootstrap_hydrates_install_details() {
        use dolphin_domain::{
            ConnectivityStatus, GlobalSettings, NativeProtonStatus, QueueSnapshot, RunningState,
        };

        let mut install_details = HashMap::new();
        install_details.insert(
            "i1".into(),
            InstallDetails {
                id: "i1".into(),
                game_id: "g1".into(),
                display_name: "Game 1".into(),
                version: "1.0.0".into(),
                latest_version: Some("1.1.0".into()),
                icon_url: Some("details/i1.png".into()),
                background_image_path: None,
                version_synced: true,
                install_path: "/games/g1".into(),
                installed_size_bytes: 1024,
                selected_optional_packages: vec!["jp".into()],
                is_local_game: false,
                has_custom_background: false,
            },
        );

        let snapshot = BootstrapSnapshot {
            installs: vec![make_card("i1", "g1", 0, None)],
            active_install_id: Some("i1".into()),
            queue: QueueSnapshot::default(),
            native_proton: NativeProtonStatus::default(),
            dolphin_hud: dolphin_domain::DolphinHudStatus::default(),
            app_update: dolphin_domain::AppUpdateStatus::default(),
            catalog: Vec::new(),
            install_details: install_details.clone(),
            install_settings: HashMap::new(),
            global_settings: GlobalSettings::default(),
            prefixes: Vec::new(),
            xxmi: dolphin_domain::XxmiOverview::default(),
            connectivity: ConnectivityStatus::Online,
            running_state: RunningState::Idle,
            running_installs: HashMap::new(),
        };

        let mut lib = LibraryState::default();
        lib.apply_bootstrap(&snapshot);
        assert_eq!(lib.details, install_details);
        assert_eq!(lib.active_details().map(|d| d.id.as_str()), Some("i1"));
    }

    #[test]
    fn update_installs_syncs_cached_details_latest_and_installed_version() {
        let mut lib = LibraryState::default();
        lib.set_details(InstallDetails {
            id: "zzz".into(),
            game_id: "zzz".into(),
            display_name: "Zenless Zone Zero".into(),
            version: "3.3.0".into(),
            latest_version: Some("3.3.0".into()),
            icon_url: None,
            background_image_path: None,
            version_synced: true,
            install_path: "/games/zzz".into(),
            installed_size_bytes: 1000,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            has_custom_background: false,
        });

        let mut updated_card = make_card("zzz", "zzz", 0, None);
        updated_card.installed_version = "3.3.0".into();
        updated_card.latest_version = "3.4.0".into();
        lib.update_installs(vec![updated_card]);

        let details = lib.details.get("zzz").expect("details retained");
        assert_eq!(details.version, "3.3.0");
        assert_eq!(details.latest_version.as_deref(), Some("3.4.0"));
        assert!(dolphin_domain::is_update_available(
            &details.version,
            details.latest_version.as_deref().unwrap_or("")
        ));
    }

    #[test]
    fn select_install_optimistic_updates_active_install_immediately() {
        let mut lib = LibraryState::default();
        lib.set_catalog(vec![GameEntry {
            id: "g2".into(),
            title: "Game 2".into(),
            description: String::new(),
            icon_url: None,
            background_image_path: None,
            overview: dolphin_domain::GameOverviewMetadata::default(),
            latest_version: "1.0.0".into(),
            installed: false,
            download_size_bytes: 0,
            installed_size_bytes: 0,
        }]);
        lib.update_installs(vec![
            make_card("i1", "g1", 0, None),
            make_card("i3", "g3", 1, None),
        ]);
        lib.select_catalog_game("g2".into());
        assert_eq!(lib.active_install_id, None);
        assert_eq!(lib.selected_catalog_game_id.as_deref(), Some("g2"));

        assert!(lib.select_install_optimistic("i3"));
        assert_eq!(lib.active_install_id.as_deref(), Some("i3"));
        assert_eq!(lib.selected_catalog_game_id, None);

        assert!(!lib.select_install_optimistic("unknown-id"));
        assert_eq!(lib.active_install_id.as_deref(), Some("i3"));
        assert_eq!(lib.selected_catalog_game_id, None);
    }

    #[test]
    fn update_installs_recomputes_version_synced() {
        let mut lib = LibraryState::default();
        lib.details.insert(
            "g1".into(),
            InstallDetails {
                id: "g1".into(),
                game_id: "g1".into(),
                display_name: "Game 1".into(),
                version: "Local".into(),
                latest_version: Some("1.2.3".into()),
                icon_url: None,
                background_image_path: None,
                version_synced: false,
                install_path: "/games/g1".into(),
                installed_size_bytes: 100,
                selected_optional_packages: Vec::new(),
                is_local_game: false,
                has_custom_background: false,
            },
        );

        let mut synced = make_card("g1", "g1", 0, None);
        synced.installed_version = "1.2.3".into();
        lib.update_installs(vec![synced]);
        assert!(lib.details.get("g1").unwrap().version_synced);

        let mut local = make_card("g1", "g1", 0, None);
        local.installed_version = "Local".into();
        lib.update_installs(vec![local]);
        assert!(!lib.details.get("g1").unwrap().version_synced);
    }

}
