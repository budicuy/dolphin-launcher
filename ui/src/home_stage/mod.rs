//! Home stage views: BackgroundStage, HomeOverlaysView, Sidebar, and InstallContextMenu.

pub mod background_stage;
pub mod home_overlays;
pub mod install_context_menu;
pub mod sidebar;

pub use background_stage::BackgroundStage;
pub use home_overlays::HomeOverlaysView;
pub use install_context_menu::InstallContextMenu;
pub use sidebar::Sidebar;
