//! Everything the shell asks of Windows, one module per feature.
//!
//! Slow or blocking calls run on worker threads and report back through a `Post` closure.
//! Nothing here knows about the interface.
pub mod agents;
pub mod apps;
pub mod asking;
pub mod audio;
pub mod band;
pub mod clipboard;
pub mod files;
pub mod film;
pub mod foldered;
pub mod gpu;
pub mod image;
pub mod keys;
pub mod live_ops;
pub mod locker;
pub mod logon;
pub mod media;
pub mod mft;
pub mod net;
pub mod netproc;
pub mod notify;
pub mod ocr;
pub mod pdf;
pub mod peek;
pub mod pip;
pub mod power;
pub mod privacy;
pub mod recent;
pub mod sound_fx;
pub mod sqlite;
pub mod stats;
pub mod taskbar;
pub mod tray;
pub mod util;
pub mod volume;
pub mod wallpaper;
pub mod web;
pub mod wins;

use std::sync::Arc;

/// How a worker thread reports back.
pub type Post<T> = Arc<dyn Fn(T) + Send + Sync>;

pub use windows::core::{Error, Result};
