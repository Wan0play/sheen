//! Files and tasks: windows of their own, drawn like the rest of the shell. This crate decides and draws; whoever hosts it
//! provides a canvas and answers its questions, so everything here can run, and be looked at, without Windows.
pub mod canvas;
pub mod files;
pub mod pack;
pub mod raw;
pub mod tasks;
pub mod text;
pub mod ui;

pub use canvas::{Align, Canvas, Picture, Text};
pub use smooth_shapes::color::{Color, Palette};
pub use smooth_shapes::{rect, Rect};
