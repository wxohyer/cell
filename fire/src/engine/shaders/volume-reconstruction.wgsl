// Separable field reconstruction. Modes match RenderingOptions.filter order.
// B-splines use paired linear samples (Sigg/Hadwiger, GPU Gems 2 ch.20).
// `position` is in field cells; `fields` is a pool of `1 << shift`-cell bricks, sampled
// within `box` (volume-bricks.wgsl).
fn fireProReconstruct(
  fields: texture_3d<f32>,
  linearSampler: sampler,
  pages: texture_2d<f32>,
  box: FireProBox,
  shift: u32,
  position: vec3f,
  mode: f32
) -> vec4f {
  if mode < .5 {
    return fireProField(fields, linearSampler, pages, box, shift, position);
  }
  let grid = position - .5;
  let base = floor(grid);
  let q = fract(grid);
  var positions: array<vec3f, 2>;
  var weights: array<vec3f, 2>;
  if mode < 1.5 {
    let center = floor(grid + .5);
    let delta = grid - center;
    let w0 = .5 * (.5 - delta) * (.5 - delta);
    let w1 = .75 - delta * delta;
    let w2 = .5 * (.5 + delta) * (.5 + delta);
    weights[0] = w0 + w1;
    weights[1] = w2;
    positions[0] = center - .5 + w1 / weights[0];
    positions[1] = center + 1.5;
  } else {
    let inv = 1 - q;
    let w0 = inv * inv * inv / 6;
    let w1 = (3 * q * q * q - 6 * q * q + 4) / 6;
    let w2 = (-3 * q * q * q + 3 * q * q + 3 * q + 1) / 6;
    let w3 = q * q * q / 6;
    weights[0] = w0 + w1;
    weights[1] = w2 + w3;
    positions[0] = base - .5 + w1 / weights[0];
    positions[1] = base + 1.5 + w3 / weights[1];
  }
  let size = f32(1 << shift);
  let lo = vec3f(box.origin) * size + .5;
  let hi = vec3f(box.origin + box.size) * size - .5;
  let p0 = clamp(positions[0], lo, hi);
  let p1 = clamp(positions[1], lo, hi);
  let b0 = vec3i(floor(p0 - .5)) >> vec3u(shift);
  let b1 = vec3i(floor(p1 - .5)) >> vec3u(shift);
  var value = vec4f(0);
  if all(b0 == b1) {
    let page = fireProPage(pages, box, b0);
    if page >= 0 {
      let invDim = 1.0 / vec3f(textureDimensions(fields));
      let baseTex = vec3f(poolOrigin(page, shift)) - vec3f(b0 * (1 << shift));
      let u0 = (baseTex + p0) * invDim;
      let u1 = (baseTex + p1) * invDim;
      value += weights[0].x * weights[0].y * weights[0].z * textureSampleLevel(fields, linearSampler, vec3f(u0.x, u0.y, u0.z), 0);
      value += weights[0].x * weights[0].y * weights[1].z * textureSampleLevel(fields, linearSampler, vec3f(u0.x, u0.y, u1.z), 0);
      value += weights[0].x * weights[1].y * weights[0].z * textureSampleLevel(fields, linearSampler, vec3f(u0.x, u1.y, u0.z), 0);
      value += weights[0].x * weights[1].y * weights[1].z * textureSampleLevel(fields, linearSampler, vec3f(u0.x, u1.y, u1.z), 0);
      value += weights[1].x * weights[0].y * weights[0].z * textureSampleLevel(fields, linearSampler, vec3f(u1.x, u0.y, u0.z), 0);
      value += weights[1].x * weights[0].y * weights[1].z * textureSampleLevel(fields, linearSampler, vec3f(u1.x, u0.y, u1.z), 0);
      value += weights[1].x * weights[1].y * weights[0].z * textureSampleLevel(fields, linearSampler, vec3f(u1.x, u1.y, u0.z), 0);
      value += weights[1].x * weights[1].y * weights[1].z * textureSampleLevel(fields, linearSampler, vec3f(u1.x, u1.y, u1.z), 0);
      return max(value, vec4f(0));
    }
    let last = (1 << shift) - 1;
    if all((vec3i(floor(p1 - .5)) & vec3i(last)) < vec3i(last)) {
      return vec4f(0);
    }
  }
  // Cross-brick fallback: resolve each sample through the page table.
  value += weights[0].x * weights[0].y * weights[0].z * fireProSample(fields,
    linearSampler,
    pages,
    box,
    shift,
    vec3f(p0.x, p0.y, p0.z));
  value += weights[0].x * weights[0].y * weights[1].z * fireProSample(fields,
    linearSampler,
    pages,
    box,
    shift,
    vec3f(p0.x, p0.y, p1.z));
  value += weights[0].x * weights[1].y * weights[0].z * fireProSample(fields,
    linearSampler,
    pages,
    box,
    shift,
    vec3f(p0.x, p1.y, p0.z));
  value += weights[0].x * weights[1].y * weights[1].z * fireProSample(fields,
    linearSampler,
    pages,
    box,
    shift,
    vec3f(p0.x, p1.y, p1.z));
  value += weights[1].x * weights[0].y * weights[0].z * fireProSample(fields,
    linearSampler,
    pages,
    box,
    shift,
    vec3f(p1.x, p0.y, p0.z));
  value += weights[1].x * weights[0].y * weights[1].z * fireProSample(fields,
    linearSampler,
    pages,
    box,
    shift,
    vec3f(p1.x, p0.y, p1.z));
  value += weights[1].x * weights[1].y * weights[0].z * fireProSample(fields,
    linearSampler,
    pages,
    box,
    shift,
    vec3f(p1.x, p1.y, p0.z));
  value += weights[1].x * weights[1].y * weights[1].z * fireProSample(fields,
    linearSampler,
    pages,
    box,
    shift,
    vec3f(p1.x, p1.y, p1.z));
  return max(value, vec4f(0));
}

// Smoke has already been smoothed on its own lattice. Reconstruct fine heat/flame/fuel
// with the authored filter, then sample coarse density once at the camera position.
// Full-resolution smoke is packed into the fine render field and needs no extra fetch.
fn fireProRenderField(
  fields: texture_3d<f32>,
  smoke: texture_3d<f32>,
  linearSampler: sampler,
  pages: texture_2d<f32>,
  box: FireProBox,
  shift: u32,
  position: vec3f,
  mode: f32
) -> vec4f {
  var f = fireProReconstruct(fields, linearSampler, pages, box, shift, position, mode);
  let smokeShift = fireProSmokeShift(fields, smoke, shift);
  if smokeShift < shift {
    let ratio = f32(1u << (shift - smokeShift));
    f.x = fireProField(smoke, linearSampler, pages, box, smokeShift, position / ratio).x;
  }
  return f;
}
