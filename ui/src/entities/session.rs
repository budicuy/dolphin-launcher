//! GPUI entity wrapper for [`SessionState`].

use std::ops::{Deref, DerefMut};

pub use dolphin_app_state::SessionState;

/// GPUI entity wrapper for [`SessionState`].
#[derive(Debug, Default, Clone)]
pub struct SessionEntity(pub SessionState);

impl Deref for SessionEntity {
    type Target = SessionState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for SessionEntity {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl SessionEntity {
    /// Creates a new session entity.
    pub fn new() -> Self {
        Self(SessionState::default())
    }

    /// Mutates session state and notifies observers immediately.
    pub fn update_and_notify<C: gpui::AppContext>(
        entity: &gpui::Entity<Self>,
        cx: &mut C,
        mutate: impl FnOnce(&mut Self),
    ) {
        entity.update(cx, |sess, cx| {
            mutate(sess);
            cx.notify();
        });
    }
}
