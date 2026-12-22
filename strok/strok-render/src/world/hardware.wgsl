// Ray queries on the graphics card's own ray tracing hardware.

@group(0) @binding(9) var scene: acceleration_structure;

fn closest(origin: vec3f, direction: vec3f, far: f32, sees: u32) -> Hit {
  var query: ray_query;
  rayQueryInitialize(&query, scene, RayDesc(0x1u, sees, 0.0, far, origin, direction));
  while (rayQueryProceed(&query)) {}
  let found = rayQueryGetCommittedIntersection(&query);
  if (found.kind == RAY_QUERY_INTERSECTION_NONE) { return Hit(-1.0, 0u, 0u, vec2f(0.0)); }
  return Hit(found.t, found.instance_custom_data, found.primitive_index, found.barycentrics);
}

fn blocked(origin: vec3f, direction: vec3f, far: f32) -> bool {
  var query: ray_query;
  // Opaque, and stop at the first thing found.
  rayQueryInitialize(&query, scene, RayDesc(0x5u, SEES_SOLID, 0.0, far, origin, direction));
  while (rayQueryProceed(&query)) {}
  return rayQueryGetCommittedIntersection(&query).kind != RAY_QUERY_INTERSECTION_NONE;
}
