//! Menu tab model and metadata for the expanded Dynamic Island hub.

/// Active tab inside the Dynamic Island's `MenuExpanded` state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IslandMenuTab {
    #[default]
    Downloads,
    Settings,
}

impl IslandMenuTab {
    /// Ordered list of all Dynamic Island menu tabs.
    pub const ALL: [Self; 2] = [Self::Downloads, Self::Settings];

    /// Display label shown in the Dynamic Island tab bar.
    pub fn label(self) -> &'static str {
        match self {
            Self::Downloads => "Downloads",
            Self::Settings => "Settings",
        }
    }

    /// Fallback message shown when a hub panel is not wired.
    pub fn unavailable_message(self) -> &'static str {
        match self {
            Self::Downloads => "Downloads unavailable",
            Self::Settings => "Settings unavailable",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_tab_default_labels_and_order() {
        assert_eq!(IslandMenuTab::default(), IslandMenuTab::Downloads);
        assert_eq!(IslandMenuTab::ALL.len(), 2);
        assert_eq!(IslandMenuTab::Downloads.label(), "Downloads");
        assert_eq!(IslandMenuTab::Settings.label(), "Settings");
        assert!(!IslandMenuTab::Downloads.unavailable_message().is_empty());
        assert!(!IslandMenuTab::Settings.unavailable_message().is_empty());
    }
}
