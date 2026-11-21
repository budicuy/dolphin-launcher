//! Home stage views: BackgroundStage, VideoSurface, HomeOverlaysView, Sidebar, and InstallContextMenu.

pub mod background_stage;
pub mod home_overlays;
pub mod install_context_menu;
pub mod sidebar;
pub mod video_surface;

pub use background_stage::BackgroundStage;
pub use home_overlays::HomeOverlaysView;
pub use install_context_menu::InstallContextMenu;
pub use sidebar::Sidebar;
pub use video_surface::{
    BgraRenderSource, RawBgraFrame, VideoFrameSource, render_image_from_bgra,
    spawn_ffmpeg_render_source,
};
