// Integrate the normalized *heat* channel up to the nearest opaque surface.
// Add independent media before taking any derivatives. A fixed midpoint lattice
// is deliberately independent of wall time and frame submission order.
struct ThermalProjection {
  clipToLocal: mat4x4f,
  grid: vec4f, // voxel metres, brick shift, box count, strength * instance fade
};
@group(0) @binding(0) var<uniform> thermal: ThermalProjection;
@group(0) @binding(1) var thermalField: texture_3d<f32>;
@group(0) @binding(2) var thermalPages: texture_2d<f32>;
@group(0) @binding(3) var thermalBoxes: texture_2d<f32>;
@group(0) @binding(4) var thermalSampler: sampler;
@group(0) @binding(5) var opaqueDepth: texture_depth_2d;

@vertex fn fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  let p = vec2f(f32(i & 1u), f32(i >> 1u)) * 4.0 - 1.0;
  return vec4f(p, 0, 1);
}

@fragment fn projectHeat(@builtin(position) pos: vec4f) -> @location(0) f32 {
  let uv = pos.xy / vec2f(textureDimensions(opaqueDepth));
  let grid = thermal.grid;
  let ray = fireProRay(thermal.clipToLocal, uv);
  let span = fireProSpan(ray, thermalBoxes, u32(grid.z), grid.x * exp2(grid.y));
  if span.x >= span.y { return 0.0; }
  let limit = fireProSceneDistance(thermal.clipToLocal, uv, ray, span.y,
      textureLoad(opaqueDepth, vec2i(pos.xy), 0));
  let spacing = max(grid.x, span.z / 32.0);
  var heat = 0.0;
  var t = span.x;
  var cursor = FireProCursor(FireProBox(vec3i(0), 0, vec3i(0)), t);
  // At most 32 full steps plus one clipped interval per crossed box.
  for (var i = 0u; i < 32u + u32(grid.z) && t < limit; i++) {
    if t >= cursor.exit && !fireProEnter(&cursor, &t, ray, thermalBoxes, grid) { break; }
    let ds = min(spacing, min(limit, cursor.exit) - t);
    if t + ds <= t { break; }
    let cell = (ray.origin + ray.direction * (t + 0.5 * ds)) / grid.x;
    let value = max(0.0, fireProField(thermalField, thermalSampler, thermalPages,
        cursor.box, u32(grid.y), cell).y);
    heat += (value / (2.0 + value)) * (ds / grid.x);
    t += ds;
  }
  return min(64.0, heat * grid.w);
}
