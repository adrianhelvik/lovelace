@vertex
fn strok_vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  // One triangle that covers the target.
  return vec4f(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn strok_fragment(@builtin(position) at: vec4f) -> @location(0) vec4f {
  size = strok_input.shape.zw;
  time = strok_input.time;
  let count = i32(strok_input.samples);
  var color = vec4f(0.0);
  for (var i = 0; i < count; i++) {
    // The first sample is the pixel's center. The others follow a
    // low-discrepancy sequence, so any count covers the pixel evenly.
    let spread = fract(vec2f(0.5) + f32(i) * vec2f(0.7548776662, 0.5698402910));
    pos = strok_input.area.xy + (floor(at.xy) + spread) / strok_input.pixels * strok_input.area.zw;
    uv = (pos - strok_input.shape.xy) / size;
    let c = clamp(strok_paint(), vec4f(0.0), vec4f(1.0));
    color += vec4f(c.rgb * c.a, c.a);
  }
  color = vec4f(color.rgb / max(color.a, 1e-6), color.a / f32(count));
  // Eight bits per channel show as bands in a dark sky. Noise of one step
  // turns the bands into grain too fine to see.
  let dither = (hash(at.xy + 0.37) + hash(at.yx + 71.13) - 1.0) / 255.0;
  return vec4f(color.rgb + dither, color.a);
}
