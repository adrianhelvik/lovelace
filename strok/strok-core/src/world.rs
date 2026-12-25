//! A `world`: a room with depth inside a flat document.
//!
//! [`model`] holds what the document says, and [`stage`] works out what that
//! means at one moment: a [`WorldJob`], which the resolved SVG carries the same
//! way it carries a shader paint (see [`crate::shader`]). `strok-render` turns
//! the job into pixels.
//!
//! World coordinates are right-handed with `y` up. `x` runs to the right and
//! `z` toward the viewer. One unit is the height of the document, so a flat
//! drawing keeps its size when it moves into a world. Nothing depends on what
//! a unit means: lights and blur follow the size of the scene.

mod emit;
pub mod job;
pub mod materials;
pub mod model;
pub mod object;
pub mod stage;
pub mod survey;

pub use emit::{emit_material, emit_solid, emit_world};
pub use job::*;
