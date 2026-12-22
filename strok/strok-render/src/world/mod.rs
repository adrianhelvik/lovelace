//! Draws a `world`: solid things in real light.
//!
//! The picture is path traced. Light is followed backwards from the camera, as
//! it bounces between surfaces with measured properties, so soft shadows,
//! reflections, glass and the glow between colored walls come by themselves.

mod engine;
pub mod mesh;
mod object;
mod scene;
pub mod sky;

pub use engine::{available, run, Painter};

#[cfg(test)]
mod tests {
    /// Errors here point at the line in the shader, unlike those from the card.
    fn check(source: &str) {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    }

    #[test]
    fn shaders_are_valid() {
        check(include_str!("develop.wgsl"));
        check(&super::engine::tracer());
    }
}
