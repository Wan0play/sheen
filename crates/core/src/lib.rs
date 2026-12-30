//! Everything the shell decides without asking Windows. All of it is unit-tested.
pub mod actions;
pub mod agents;
pub mod calc;
pub mod codes;
pub mod config;
pub mod date;
pub mod edit;
pub mod extensions;
pub mod feeds;
pub mod glide;
pub mod habits;
pub mod i18n;
pub mod ics;
pub mod layout;
pub mod looks;
pub mod marks;
pub mod notify_rules;
pub mod pictures;
pub mod quickadd;
pub mod release;
pub mod removal;
pub mod rename;
pub mod room;
pub mod rules;
pub mod search;
pub mod slow;
pub mod snippets;
pub mod stash;
pub mod store;
pub mod tasks;
pub mod tiling;
pub mod toast;
pub mod tray_menu;
pub mod tz;
pub mod usage;

pub use sheen_shapes::{color, geom, rect, Rect};

/// The one place the product name lives.
pub const APP: &str = "Sheen";

static STORE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether this copy came from the Microsoft Store. That one is updated by Windows, cannot run as administrator, and what it
/// writes to the registry stays its own.
pub fn in_store() -> bool {
    STORE.load(std::sync::atomic::Ordering::Relaxed)
}
/// Said once, at the start.
pub fn set_in_store(on: bool) {
    STORE.store(on, std::sync::atomic::Ordering::Relaxed);
}
