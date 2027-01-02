// Half-resolution camera march. Each texel stores the radiance and opacity accumulated
// from the first box entry to (k + 1) / count of the way to the last box exit, so the
// full-resolution volume draw can resume from the last depth in front of the scene.
struct SliceParams {
  inverseViewProjection: mat4x4f,
  optical: vec4f,
  light: vec4f,
  smoke: vec4f,
  fire: vec4f,
  grid: vec4f, // voxel size, log2 of the field brick size, box count
  sceneLight: vec4f,
  ambientLight: vec4f,
  sampling: vec4f, // ray steps, simulation time, reconstruction filter, soot glow
  materialParams: vec4f,
  rect: vec4u, // active screen-space slice rect [minX, minY, maxX, maxY]
};

@group(0) @binding(0) var<uniform> params: SliceParams;
@group(0) @binding(1) var fields: texture_3d<f32>;
@group(0) @binding(2) var linearSampler: sampler;
@group(0) @binding(3) var lighting: texture_3d<f32>;
@group(0) @binding(4) var occupancy: texture_3d<f32>;
@group(0) @binding(5) var lut: texture_2d<f32>;
@group(0) @binding(6) var slices: texture_storage_3d<rgba16float, write>;
@group(0) @binding(7) var pages: texture_2d<f32>;
@group(0) @binding(8) var boxes: texture_2d<f32>;
@group(0) @binding(9) var smokeField: texture_3d<f32>;
// One loop per ray records each depth as the march passes it. Separate marches per
// depth would make every lane wait for the slowest lane at each depth.
@compute @workgroup_size(8, 8)
fn buildSlices(@builtin(global_invocation_id) id: vec3u) {
  let size = textureDimensions(slices);
  let coord = params.rect.xy + id.xy;
  if any(coord >= params.rect.zw) || any(coord >= size.xy) {
    return;
  }
  let uv = (vec2f(coord) + .5) / vec2f(size.xy);
  let ray = fireProRay(params.inverseViewProjection, uv);
  let grid = params.grid;
  let span = fireProSpan(ray, boxes, u32(grid.z), grid.x * exp2(grid.y));
  if span.x >= span.y {
    // Clear persistent slice texels inside the active/shrunk union rect so shrinking
    // boxes never leave stale orange ghost lines while skipping empty sky completely.
    for (var s = 0u; s < size.z; s++) {
      textureStore(slices, vec3u(coord, s), vec4f(0));
    }
    return;
  }
  // Preserve the same slice coordinates as the full-resolution pass, but
  // never accumulate radiance from beyond a finite camera's far plane.
  let end = fireProSceneDistance(params.inverseViewProjection, uv, ray, span.y, 1.0);
  if end <= span.x {
    for (var s = 0u; s < size.z; s++) {
      textureStore(slices, vec3u(coord, s), vec4f(0));
    }
    return;
  }
  let count = size.z;
  let spacing = max(span.y - span.x, 0.0) / f32(count);
  let stepSize = max(grid.x * 0.65, span.z / params.sampling.x);
  let jitter = fireProJitter(coord, params.sampling.y);
  let rd = ray.direction;
  let moving = abs(rd) > vec3f(.000001);
  let invRay = select(vec3f(1e30), 1.0 / select(vec3f(1.0), rd, moving), moving);
  let exitSide = select(vec3f(0), vec3f(1), rd > vec3f(0));
  let voxel = grid.x;
  let shift = u32(grid.y);
  let brickCells = f32(1u << shift);
  let fieldDim = textureDimensions(fields);
  let fieldDimX = fieldDim.x;
  let invFieldDim = 1.0 / vec3f(fieldDim);
  let lightShift = fireProPoolShift(fieldDimX, textureDimensions(lighting).x, shift);
  let lightRatio = f32(1u << (shift - lightShift));
  let smokeDim = textureDimensions(smokeField);
  let smokeShift = fireProPoolShift(fieldDimX, smokeDim.x, shift);
  let smokeRatio = f32(1u << (shift - smokeShift));
  let hasCoarseSmoke = smokeShift < shift;
  let brickSize = voxel * exp2(grid.y);
  let direct = fireProDirect(rd, params.optical, params.light, params.sceneLight);
  var t = span.x;
  var transmittance = vec3f(1.0);
  var radiance = vec3f(0);
  var recorded = 0u;
  var depth = span.x + spacing;
  var cursor = FireProCursor(FireProBox(vec3i(0), 0, vec3i(0)), t);
  // Keep VGPR footprint lean for high Apple Silicon SIMD occupancy: cache page,
  // field pool origin, and 8-cell occupancy across steps inside a brick.
  var cachedBrick = vec3i(0x7fffffff);
  var cachedBlock = vec3i(0x7fffffff);
  var cachedPage = -1;
  var cachedPoolBase = vec3f(0.0);
  var cachedFlags = vec2f(0.0);
  var boxLo = vec3f(0.0);
  var boxHi = vec3f(0.0);
  loop {
    if recorded >= count || t >= end || max(transmittance.x, max(transmittance.y, transmittance.z)) < .012 {
      break;
    }
    if t >= cursor.exit {
      if !fireProEnter(&cursor, &t, ray, boxes, grid) {
        break;
      }
      boxLo = vec3f(cursor.box.origin) * brickCells + .5;
      boxHi = vec3f(cursor.box.origin + cursor.box.size) * brickCells - .5;
      cachedBrick = vec3i(0x7fffffff);
      cachedBlock = vec3i(0x7fffffff);
    } else {
      // Steps stop at the next recorded depth so each slice is exact, and at the box's
      // exit.
      let ds = min(stepSize, min(end, min(depth, cursor.exit)) - t);
      if t + ds <= t {
        break;
      }
      let p = ray.origin + rd * (t + jitter * ds);
      let cell = p / voxel;
      let c = vec3i(floor(cell));
      let brick = c >> vec3u(shift);
      if any(brick != cachedBrick) {
        cachedBrick = brick;
        cachedBlock = vec3i(0x7fffffff);
        cachedPage = fireProPage(pages, cursor.box, brick);
        cachedFlags = vec2f(0.0);
        if cachedPage >= 0 {
          cachedPoolBase = vec3f(poolOrigin(cachedPage, shift)) - vec3f(brick << vec3u(shift));
        }
      }
      var size = brickSize;
      if cachedPage >= 0 {
        size = voxel * 8.0;
        let block = c >> vec3u(3u);
        if any(block != cachedBlock) {
          cachedBlock = block;
          cachedFlags = fireProOccupancy(occupancy, cachedPage, shift, c);
        }
      }
      if cachedFlags.y == 0.0 {
        // Keep the jittered step lattice intact when skipping empty blocks so
        // `-jitter*ds` and `+jitter*ds` never cancel onto axis-aligned block faces.
        let edge = (floor(p / size) + exitSide) * size;
        let dist = max(0.0, min3(select(vec3f(1e30), (edge - p) * invRay, moving)));
        let skipSteps = max(1.0, floor(dist / stepSize) + 1.0);
        t = min(t + skipSteps * stepSize, cursor.exit);
      } else {
        // Single 3D fetch (avoiding WGSL select() double evaluation) with direct slot
        // addressing inside the cached brick (zero page-table lookups for >85% of steps).
        var sampleCell = cell;
        if cachedFlags.x > 0.0 && params.sampling.z > 0.5 {
          let q = cell - .5;
          let fr = fract(q);
          sampleCell = floor(q) + fr * fr * (3.0 - 2.0 * fr) + .5;
        }
        let clamped = clamp(sampleCell, boxLo, boxHi);
        let sBase = vec3i(floor(clamped - .5));
        var f: vec4f;
        if all((sBase >> vec3u(shift)) == cachedBrick) {
          f = textureSampleLevel(fields, linearSampler, (cachedPoolBase + clamped) * invFieldDim, 0);
        } else {
          f = fireProSample(fields, linearSampler, pages, cursor.box, shift, clamped);
        }
        if hasCoarseSmoke {
          f.x = fireProField(smokeField, linearSampler, pages, cursor.box, smokeShift, cell / smokeRatio).x;
        }
        if f.x + fireProGlow(f.z) > .002 {
          let sample = fireProShade(
            f, cell, direct, lighting, linearSampler, pages, cursor.box, lightShift, lightRatio, lut,
            params.optical, params.smoke, params.fire, params.sampling.w, params.ambientLight,
            p, params.materialParams,
          );
          let smokeFrac = clamp(max(0.0, f.x) * params.optical.x / max(sample.w, 1e-5), 0.0, 1.0);
          let extVec = sample.w * mix(vec3f(1.0), vec3f(0.86, 1.0, 1.18), smokeFrac);
          let tauVec = extVec * ds;
          let atten = exp(-tauVec);
          let integral = select(
            ds * (1.0 - .5 * tauVec + tauVec * tauVec / 6.0),
            (1.0 - atten) / max(extVec, vec3f(1e-5)),
            tauVec >= vec3f(.001),
          );
          radiance += transmittance * sample.rgb * integral;
          transmittance *= atten;
        }
        t += ds;
      }
    }
    // A skip or a jump between boxes can pass several depths; each keeps the current
    // values.
    let alpha = 1.0 - dot(transmittance, vec3f(0.2126, 0.7152, 0.0722));
    loop {
      if recorded >= count || t < depth {
        break;
      }
      textureStore(slices, vec3u(coord, recorded), vec4f(radiance, alpha));
      recorded++;
      depth = span.x + spacing * f32(recorded + 1u);
    }
  }
  // Depths past the exit or an opaque ray hold the final values.
  let finalAlpha = 1.0 - dot(transmittance, vec3f(0.2126, 0.7152, 0.0722));
  for (var slice = recorded; slice < count; slice++) {
    textureStore(slices, vec3u(coord, slice), vec4f(radiance, finalAlpha));
  }
}
