//! Navigation state and modal layer dismiss stack.

pub use dolphin_domain::{ActivePopup, DialogRequest};

/// Top-level shell navigation and open overlay state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationState {
    pub popup: ActivePopup,
    pub context_menu_open: bool,
    pub dialog_queue: Vec<DialogRequest>,
}

impl Default for NavigationState {
    fn default() -> Self {
        Self {
            popup: ActivePopup::None,
            context_menu_open: false,
            dialog_queue: Vec::new(),
        }
    }
}

impl NavigationState {
    /// Dismisses the uppermost active UI layer in strict priority order:
    /// 1. Pending dialogs (`dialog_queue`)
    /// 2. Context menus (`context_menu_open`)
    /// 3. Popups (`popup` closes to `None`)
    ///
    /// Returns `true` if any layer was dismissed, or `false` if already idle.
    pub fn dismiss_top_layer(&mut self) -> bool {
        if self.dialog_queue.pop().is_some() {
            return true;
        }

        if self.context_menu_open {
            self.context_menu_open = false;
            return true;
        }

        if self.popup != ActivePopup::None {
            self.popup = ActivePopup::None;
            return true;
        }

        false
    }

    /// Opens a modal popup dialog.
    pub fn open_popup(&mut self, popup: ActivePopup) {
        self.popup = popup;
    }

    /// Closes any active modal popup.
    pub fn close_popup(&mut self) {
        self.popup = ActivePopup::None;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismiss_top_layer_closes_one_layer_in_exact_priority_order() {
        let mut nav = NavigationState {
            popup: ActivePopup::DownloadGame {
                game_id: "genshin".into(),
            },
            context_menu_open: true,
            dialog_queue: vec![DialogRequest::confirm("Delete?", "Confirm")],
        };
        assert!(nav.dismiss_top_layer());
        assert!(nav.dialog_queue.is_empty());

        assert!(nav.dismiss_top_layer());
        assert!(!nav.context_menu_open);

        assert!(nav.dismiss_top_layer());
        assert!(matches!(nav.popup, ActivePopup::None));

        assert!(!nav.dismiss_top_layer());
    }
}
