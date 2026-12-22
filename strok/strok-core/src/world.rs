//! A `world`: a room with depth inside a flat document.
//!
//! The document model lives here, together with [`WorldJob`], the evaluated
//! form that the resolved SVG carries (the same arrangement as a shader paint,
//! see [`crate::shader`]). `strok-render` turns a job into pixels.
//!
//! World coordinates are right-handed with `y` up. `x` runs to the right and
//! `z` toward the viewer. One unit is usually a meter, but nothing depends on
//! it: lights and lens defaults follow the size of the scene.

pub mod job;
pub mod materials;

pub use job::*;
