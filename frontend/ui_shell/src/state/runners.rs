//! Compatibility runners (Proton, Wine) state and installation tracking.

use std::ops::{Deref, DerefMut};

use hyperx_domain::RunnerGroup;

/// Reactive runners management state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunnersState {
    pub runner_groups: Vec<RunnerGroup>,
    pub active_category: Option<String>,
}

impl RunnersState {
    /// Initializes runners from a backend bootstrap snapshot.
    pub fn apply_bootstrap(&mut self, runners: Vec<RunnerGroup>) {
        if self.active_category.is_none() && !runners.is_empty() {
            self.active_category = Some(runners[0].name.clone());
        }
        self.runner_groups = runners;
    }

    /// Updates download or installation status for a specific runner release.
    pub fn update_progress(&mut self, version: &str, progress: f32, installed: bool) {
        for group in &mut self.runner_groups {
            for rv in &mut group.versions {
                if rv.version == version {
                    rv.progress = progress;
                    rv.installed = installed;
                    rv.downloading = !installed && progress > 0.0 && progress < 1.0;
                }
            }
        }
    }
}

/// GPUI entity wrapper for [`RunnersState`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct RunnersEntity(pub RunnersState);

impl Deref for RunnersEntity {
    type Target = RunnersState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for RunnersEntity {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl RunnersEntity {
    /// Creates a new runners entity.
    pub fn new() -> Self {
        Self(RunnersState::default())
    }
}
