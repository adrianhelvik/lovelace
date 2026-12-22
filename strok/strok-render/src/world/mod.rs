//! Draws a `world`: solid things in real light.
//!
//! The picture is path traced. Light is followed backwards from the camera, as
//! it bounces between surfaces with measured properties, so soft shadows,
//! reflections, glass and the glow between colored walls come by themselves.

mod denoise;
mod engine;
pub mod mesh;
mod object;
mod record;
mod scene;
pub mod sky;

pub use engine::{available, run, Painter};

#[cfg(test)]
mod tests {
    /// Errors here point at the line in the shader, unlike those from the card.
    pub fn check(source: &str) {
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

    /// Run `code` on the graphics card after the tracer, and read `answer`.
    fn answer(code: &str) -> Option<[f32; 4]> {
        let gpu = crate::shader::gpu().ok().filter(|gpu| gpu.traces)?;
        let device = &gpu.device;
        let source = format!(
            "{}\n@group(0) @binding(11) var<storage, read_write> answer: vec4f;\n\
             @compute @workgroup_size(1) fn ask() {{ {code} }}",
            super::engine::tracer()
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("ask"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage,
                mapped_at_creation: false,
            })
        };
        let made = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let read = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[super::engine::whole(11, &made)],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        drop(pass);
        encoder.copy_buffer_to_buffer(&made, 0, &read, 0, 16);
        gpu.queue.submit([encoder.finish()]);
        read.map_async(wgpu::MapMode::Read, .., |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let bytes = read.get_mapped_range(..).ok()?;
        Some(bytemuck::pod_read_unaligned(&bytes))
    }

    /// Straight up has no compass direction. A light sample goes there about
    /// once per picture, and its pixel must not break.
    #[test]
    fn the_sky_has_a_place_for_straight_up_and_straight_down() {
        // The direction is computed from `answer`, so that it is not a constant.
        let code = "let none = answer.x;
            answer = vec4f(sky_uv(vec3f(none, 1.0, none)), sky_uv(vec3f(none, -1.0, none)));";
        let Some(places) = answer(code) else {
            return;
        };
        assert!(places.iter().all(|p| (0.0..=1.0).contains(p)), "{places:?}");
    }
}
