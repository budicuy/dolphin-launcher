//! Navigation state and modal layer dismiss stack.

use std::ops::{Deref, DerefMut};

use hyperx_domain::{ActivePopup, DialogRequest, Route};

/// Top-level shell navigation and open overlay state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationState {
    pub route: Route,
    pub popup: ActivePopup,
    pub manifests_drawer_open: bool,
    pub context_menu_open: bool,
    pub dialog_queue: Vec<DialogRequest>,
}

impl Default for NavigationState {
    fn default() -> Self {
        Self {
            route: Route::Home,
            popup: ActivePopup::None,
            manifests_drawer_open: false,
            context_menu_open: false,
            dialog_queue: Vec::new(),
        }
    }
}

impl NavigationState {
    /// Dismisses the uppermost active UI layer in strict priority order:
    /// 1. Pending dialogs (`dialog_queue`)
    /// 2. Context menus (`context_menu_open`)
    /// 3. Popups: `AddRepo` returns to `RepoManager`, all other popups close to `None`
    /// 4. Manifests drawer (`manifests_drawer_open`)
    /// 5. Non-Home pages return to `Route::Home`
    ///
    /// Returns `true` if any layer was dismissed, or `false` if already at root `Home`.
    pub fn dismiss_top_layer(&mut self) -> bool {
        if self.dialog_queue.pop().is_some() {
            return true;
        }

        if self.context_menu_open {
            self.context_menu_open = false;
            return true;
        }

        match self.popup {
            ActivePopup::AddRepo => {
                self.popup = ActivePopup::RepoManager;
                return true;
            }
            ActivePopup::None => {}
            _ => {
                self.popup = ActivePopup::None;
                return true;
            }
        }

        if self.manifests_drawer_open {
            self.manifests_drawer_open = false;
            return true;
        }

        if self.route != Route::Home {
            self.route = Route::Home;
            return true;
        }

        false
    }

    /// Sets the active page route.
    pub fn navigate_to(&mut self, route: Route) {
        self.route = route;
    }

    /// Opens a modal popup dialog.
    pub fn open_popup(&mut self, popup: ActivePopup) {
        self.popup = popup;
    }

    /// Closes any active modal popup.
    pub fn close_popup(&mut self) {
        self.popup = ActivePopup::None;
    }

    /// Toggles the sidebar manifests drawer visibility.
    pub fn toggle_manifests_drawer(&mut self) {
        self.manifests_drawer_open = !self.manifests_drawer_open;
    }

    /// Explicitly sets manifests drawer open state.
    pub fn set_manifests_drawer(&mut self, open: bool) {
        self.manifests_drawer_open = open;
    }

    /// Explicitly sets context menu open state.
    pub fn set_context_menu(&mut self, open: bool) {
        self.context_menu_open = open;
    }

    /// Queues a modal confirmation or warning dialog.
    pub fn push_dialog(&mut self, dialog: DialogRequest) {
        self.dialog_queue.push(dialog);
    }

    /// Pops the next dialog from the queue.
    pub fn pop_dialog(&mut self) -> Option<DialogRequest> {
        self.dialog_queue.pop()
    }
}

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
