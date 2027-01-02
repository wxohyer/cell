// Native function used by a Three.js NodeMaterial. TSL supplies resource bindings
// and fragment IO; the matrix maps viewport clip coordinates into world space.
// TSL reads the parameters up to the first closing parenthesis: keep them out of the
// parameter comments.
// volume-march.wgsl supplies the ray setup and the camera march.
fn fireProSceneVolume(
  fields: texture_3d<f32>,
  smokeField: texture_3d<f32>,
  smokeDivisor: f32,
  velocityDivisor: f32,
  pages: texture_2d<f32>,
  boxes: texture_2d<f32>,
  grid: vec4f, // voxel size, log2 of the field brick size, box count
  reconstructionFilter: f32,
  velocityField: texture_3d<f32>,
  solverField: texture_3d<f32>,
  linearSampler: sampler,
  lighting: texture_3d<f32>,
  occupancy: texture_3d<f32>,
  lut: texture_2d<f32>,
  slices: texture_3d<f32>,
  halfResolution: f32,
  inverseViewProjection: mat4x4f,
  optical: vec4f,
  light: vec4f,
  smoke: vec4f,
  fire: vec4f,
  sootGlow: f32,
  sampling: vec2f,
  viewport: vec2f,
  sceneDepth: f32,
  uv: vec2f,
  sceneLight: vec4f,
  ambientLight: vec4f,
  materialParams: vec4f,
  displayField: f32,
  debugScale: vec2f
) -> vec4f {
  let ray = fireProRay(inverseViewProjection, uv);
  let span = fireProSpan(ray, boxes, u32(grid.z), grid.x * exp2(grid.y));
  if span.x >= span.y {
    return vec4f(0);
  }
  if halfResolution > .5 && displayField < .5 && sceneDepth >= 1.0 {
    let count = f32(textureDimensions(slices).z);
    return textureSampleLevel(slices, linearSampler, vec3f(uv, 1.0 - .5 / count), 0);
  }
  let end = fireProSceneDistance(inverseViewProjection, uv, ray, span.y, sceneDepth);
  if end <= span.x {
    return vec4f(0);
  }
  if halfResolution > .5 && displayField < .5 && end >= span.y {
    let count = f32(textureDimensions(slices).z);
    return textureSampleLevel(slices, linearSampler, vec3f(uv, 1.0 - .5 / count), 0);
  }
  let stepSize = fireProStep(grid, span.z, sampling.x);
  let jitter = fireProJitter(vec2u(uv * viewport), sampling.y);
  if displayField > .5 {
    let shift = u32(grid.y);
    let brick_size = grid.x * exp2(grid.y);
    let safe_ray = select(vec3f(0.000001), ray.direction, abs(ray.direction) > vec3f(0.000001));
    let exit_side = select(vec3f(0), vec3f(1), ray.direction > vec3f(0));
    // 调试色带读逐体素值，空页直接跨过整个砖块。
    let debug_step = fireProStep(grid, span.z, min(sampling.x, 96.0));
    var t = span.x;
    var transmittance = 1.0;
    var radiance = vec3f(0);
    var cursor = FireProCursor(FireProBox(vec3i(0), 0, vec3i(0)), t);
    loop {
      if t >= end || transmittance < .008 {
        break;
      }
      if t >= cursor.exit {
        if !fireProEnter(&cursor, &t, ray, boxes, grid) {
          break;
        }
        continue;
      }
      let ds = min(debug_step, min(end, cursor.exit) - t);
      if t + ds <= t {
        break;
      }
      let p = ray.origin + ray.direction * (t + jitter * ds);
      let cell = p / grid.x;
      if fireProPage(pages, cursor.box, vec3i(floor(cell)) >> vec3u(shift)) < 0 {
        let edge = (floor(p / brick_size) + exit_side) * brick_size;
        let distance = min3((edge - p) / safe_ray);
        t = min(t + max(1.0, floor(distance / debug_step) + 1.0) * debug_step, cursor.exit);
        continue;
      }
      // Velocity spacing and brick footprint are independent.
      let velocityShift = shift - u32(log2(velocityDivisor));
      let velocityCell = cell / velocityDivisor;
      let spacing = grid.x * velocityDivisor;
      var scalar = 0.0;
      if displayField > 3.5 && displayField < 4.5 {
        scalar = length(
          fireProField(velocityField, linearSampler, pages, cursor.box, velocityShift, velocityCell).xyz,
        );
      } else if displayField > 6.5 && displayField < 7.5 {
        // Vorticity: the magnitude of the velocity's curl, by central differences over a cell.
        var d: array<vec3f, 3>;
        for (var axis = 0; axis < 3; axis++) {
          var offset = vec3f(0);
          offset[axis] = 1.0;
          let ahead = fireProField(
            velocityField, linearSampler, pages, cursor.box, velocityShift, velocityCell + offset,
          ).xyz;
          let behind = fireProField(
            velocityField, linearSampler, pages, cursor.box, velocityShift, velocityCell - offset,
          ).xyz;
          d[axis] = (ahead - behind) / (2.0 * spacing);
        }
        scalar = length(vec3f(d[1].z - d[2].y, d[2].x - d[0].z, d[0].y - d[1].x));
      } else if displayField > 7.5 && displayField < 8.5 {
        // The flames' target divergence, on the field grid.
        scalar = fireProField(solverField, linearSampler, pages, cursor.box, shift, cell).x;
      } else if displayField > 10.5 {
        // Same sparse lighting grid as fireProShade. RGB is local incident glow,
        // W is key-light transmittance. Weight opacity by smoke, not brightness.
        let lightShift = fireProPoolShift(textureDimensions(fields).x, textureDimensions(lighting).x, shift);
        let ratio = f32(1u << (shift - lightShift));
        let incident = fireProLight(lighting, linearSampler, pages, cursor.box, lightShift, cell / ratio);
        let density = fireProField(smokeField, linearSampler, pages, cursor.box,
          shift - u32(log2(smokeDivisor)), cell / smokeDivisor).x;
        let incoming = max(vec3f(0), incident.rgb
          + fireProDirect(ray.direction, optical, light, sceneLight) * incident.w);
        let energy = dot(incoming, vec3f(.2126, .7152, .0722));
        let signal = select(energy / (1.0 + energy), 1.0 - incident.w, displayField > 11.5);
        let opacity = 1.0 - exp(-max(0.0, density) * ds / grid.x * .2);
        radiance += transmittance * fireProHeatMap(clamp(signal, 0.0, 1.0)) * opacity;
        transmittance *= 1.0 - opacity;
        t += ds;
        continue;
      } else if displayField > 8.5 {
        // The solver's pressure, a velocity times a cell, and the divergence it solved for,
        // 1/s times a cell squared, on the velocity grid.
        let raw = fireProSolverField(solverField,
          linearSampler,
          pages,
          cursor.box,
          shift,
          velocityShift,
          velocityCell);
        scalar = select(raw / (spacing * spacing), raw / spacing, displayField < 9.5);
      } else {
        let f = fireProField(fields, linearSampler, pages, cursor.box, shift, cell);
        if displayField < 1.5 {
          scalar = f.z;
        } else if displayField < 2.5 {
          scalar = f.y;
        } else if displayField < 3.5 {
          scalar = fireProField(smokeField,
            linearSampler,
            pages,
            cursor.box,
            shift - u32(log2(smokeDivisor)),
            cell / smokeDivisor).x;
        } else if displayField < 5.5 {
          scalar = fireProGlow(f.z);
        } else {
          scalar = f.w;
        }
      }
      // A heat map of 0 to debugScale.x, or when debugScale.y is 1 the sign of a value from
      // -debugScale.x to debugScale.x. Opacity grows with the magnitude: a full-scale voxel
      // blocks a fifth of the light.
      let level = scalar / debugScale.x;
      var color: vec3f;
      var amount: f32;
      if debugScale.y > .5 {
        amount = min(abs(level), 1.0);
        color = fireProSignMap(level);
      } else {
        amount = clamp(level, 0.0, 1.0);
        color = fireProHeatMap(amount);
      }
      let alpha = 1 - exp(-amount * ds / grid.x * .2);
      radiance += transmittance * color * alpha;
      transmittance *= 1 - alpha;
      t += ds;
    }
    return vec4f(radiance, 1 - transmittance);
  }
  var state = FireProMarch(span.x, 1.0, vec3f(0));
  if halfResolution > .5 {
    // The half-resolution pass stored the march up to evenly spaced depths from the first
    // box entry to the last exit. Fast-exit when already opaque or when the current depth
    // slab holds negligible medium, eliminating 90%+ of full-res geometry-intersection marches.
    let count = f32(textureDimensions(slices).z);
    let sliceF = clamp((end - span.x) / max(span.y - span.x, 1e-5) * count, 0.0, count);
    let slice = floor(sliceF);
    if slice >= 1.0 {
      let stored = textureSampleLevel(
        slices, linearSampler, vec3f(uv, (min(slice, count) - .5) / count), 0,
      );
      if stored.a >= 0.992 {
        return stored;
      }
      let nextSlice = min(slice + 1.0, count);
      let storedNext = textureSampleLevel(
        slices, linearSampler, vec3f(uv, (nextSlice - .5) / count), 0,
      );
      let diff = abs(storedNext - stored);
      if diff.a + max(diff.r, max(diff.g, diff.b)) < 0.015 {
        return mix(stored, storedNext, fract(sliceF));
      }
      let t = span.x + (span.y - span.x) * min(slice, count) / count;
      state = FireProMarch(t, 1.0 - stored.a, stored.rgb);
    } else {
      let s0 = textureSampleLevel(slices, linearSampler, vec3f(uv, .5 / count), 0);
      if s0.a < 0.002 && max(s0.r, max(s0.g, s0.b)) < 0.002 {
        return vec4f(0);
      }
    }
  }
  fireProMarch(
    &state, end, ray, stepSize, jitter, fields, smokeField, pages, boxes, grid, reconstructionFilter,
    linearSampler, lighting, occupancy, lut, optical, light, smoke, fire, sootGlow, sceneLight,
    ambientLight, materialParams,
  );
  return vec4f(state.radiance, 1 - state.transmittance);
}
