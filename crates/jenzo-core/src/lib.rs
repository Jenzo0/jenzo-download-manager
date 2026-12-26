//! Jenzo application core.
//!
//! Everything the app does that is not UI: persistence, the download manager,
//! queues and scheduling, categories, browser IPC, the site grabber, clipboard
//! monitoring, antivirus scanning and OS integration. The Tauri shell is a thin
//! layer over this crate, which keeps all business logic testable headlessly.

pub mod antivirus;
pub mod api;
pub mod archive;
pub mod automation;
pub mod categories;
pub mod clipboard;
pub mod db;
pub mod events;
pub mod grabber;
pub mod hardware;
pub mod huggingface;
pub mod ipc;
pub mod manager;
pub mod media;
pub mod model;
pub mod models;
pub mod paths;
pub mod platform;
mod rt;
pub mod scheduler;
pub mod secrets;
pub mod settings;
mod zipdir;

pub use jenzo_engine::metalink::MAX_METALINK_BYTES;
pub use jenzo_engine::{ChecksumAlgo, NetworkInterfaceInfo};
pub use manager::DiagnosticsSnapshot;

/// User agent used when neither the browser nor the user supplied one.
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

mod privacy;
