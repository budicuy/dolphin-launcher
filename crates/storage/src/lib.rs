//! `hyperx-storage`: Filesystem persistence, XDG path resolution, archive safety,
//! startup sync caching, managed manifests, and shared HTTP client for HyperX Gaming Launcher.

pub mod fast_startup;
pub mod fs_ops;
pub mod http_client;
pub mod managed_manifest;
pub mod paths;
pub mod store;

pub use fast_startup::*;
pub use fs_ops::*;
pub use http_client::*;
pub use managed_manifest::*;
pub use paths::*;
pub use store::*;
