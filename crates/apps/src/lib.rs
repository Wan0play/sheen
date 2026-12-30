//! Files and tasks: windows of their own, drawn like the rest of the shell. This crate decides and draws; whoever hosts it
//! provides a canvas and answers its questions, so everything here can run, and be looked at, without Windows.
pub mod canvas;
pub mod files;
pub mod films;
pub mod flow;
pub mod pack;
pub mod preview;
pub mod raw;
pub mod signs;
pub mod space;
pub mod tags;
pub mod tasks;
pub mod text;
pub mod ui;

pub use canvas::{Align, Canvas, Picture, Text};
pub use sheen_shapes::color::{Color, Palette};
pub use sheen_shapes::{rect, Rect};

/// Information about a process holding a lock on a file or folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockInfo {
    pub pid: u32,
    pub name: String,
    pub exe: String,
    pub kind: String,
    pub vital: bool,
}
