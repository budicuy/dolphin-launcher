//! GPUI entity wrapper for [`NavigationState`].

use std::ops::{Deref, DerefMut};

pub use dolphin_app_state::NavigationState;

/// GPUI entity wrapper for [`NavigationState`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NavigationEntity(pub NavigationState);

impl Deref for NavigationEntity {
    type Target = NavigationState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for NavigationEntity {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl NavigationEntity {
    /// Creates a new navigation entity initialized to default.
    pub fn new() -> Self {
        Self(NavigationState::default())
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
        self.0.dismiss_top_layer()
    }
}
