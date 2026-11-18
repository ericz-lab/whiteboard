//! The whiteboard's core: document model, geometry, edits, undo and SVG export.
//!
//! Shared by the browser editor (compiled to wasm) and the server (native), so a board is
//! validated and exported by exactly the code that drew it.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod arrange;
pub mod freehand;
pub mod geom;
pub mod model;
pub mod outline;
pub mod render;
pub mod sketch;
pub mod style;
pub mod svg;
pub mod transform;

pub use geom::{Rect, Vec2};
pub use model::{Document, End, Error, Geo, History, Kind, Shape, StyleChange};
pub use style::{Color, Dash, Fill, Size, Style, Theme};
