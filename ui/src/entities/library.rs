//! GPUI entity wrapper for [`LibraryState`].

use std::ops::{Deref, DerefMut};

pub use dolphin_app_state::LibraryState;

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
