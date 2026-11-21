//! GPUI entity wrapper for [`RunnersState`].

use std::ops::{Deref, DerefMut};

pub use hyperx_app_state::{
    RunnersState, collect_runner_names, runner_family_directory, runner_filter_matches,
    runner_version_directory, runners_base_directory,
};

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
