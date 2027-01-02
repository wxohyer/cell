struct VolumeMaterial {
  field: vec4f,
  albedo: vec3f,
};

// Camera raymarch shared by the full-resolution volume draw and the half-resolution depth
// slices. Rays are in world meters and march the renderer's boxes (volume-bricks.wgsl) in
// order along the ray. `grid` holds the voxel size in meters, log2 of the field cells per
// brick and the number of boxes.
// Samples per voxel along a ray, unless the ray's length in the boxes needs more than
// `raySteps` of them.
const FIRE_PRO_STEP_VOXELS: f32 = .5;
fn min3(v: vec3f) -> f32 {
  return min(v.x, min(v.y, v.z));
}

// A pixel's view ray from the near plane.
struct FireProRay {
  origin: vec3f,
  direction: vec3f
};

fn fireProRay(inverseViewProjection: mat4x4f, uv: vec2f) -> FireProRay {
  let clip = uv * vec2f(2, -2) + vec2f(-1, 1);
  let nearH = inverseViewProjection * vec4f(clip, 0, 1);
  let ro = nearH.xyz / nearH.w;
  // Differentiate the homogeneous position with respect to depth. This works
  // for orthographic projections and for perspective with an infinite far plane.
  let dz = inverseViewProjection[2];
  return FireProRay(ro, normalize(dz.xyz - dz.w * ro));
}

// Where the ray enters and leaves a box of bricks `brickSize` meters wide, from t = 0. The
// exit comes before the entry when the ray misses.
fn fireProHit(ray: FireProRay, box: FireProBox, brickSize: f32) -> vec2f {
  let moving = abs(ray.direction) > vec3f(.000001);
  let invDir = select(vec3f(0.0), 1.0 / select(vec3f(1.0), ray.direction, moving), moving);
  let loBound = vec3f(box.origin) * brickSize;
  let hiBound = vec3f(box.origin + box.size) * brickSize;
  if any((!moving) & ((ray.origin < loBound) | (ray.origin > hiBound))) {
    return vec2f(1e30, 0.0);
  }
  let a = (loBound - ray.origin) * invDir;
  let b = (hiBound - ray.origin) * invDir;
  let lo = select(vec3f(-1e30), min(a, b), moving);
  let hi = select(vec3f(1e30), max(a, b), moving);
  return vec2f(max(0.0, max(lo.x, max(lo.y, lo.z))), min3(hi));
}

// The ray's first entry into a box, its last exit, and its length inside every box. The
// entry follows the exit when it misses them all.
fn fireProSpan(ray: FireProRay, boxes: texture_2d<f32>, count: u32, brickSize: f32) -> vec3f {
  var span = vec3f(1e30, 0, 0);
  for (var i = 0u; i < count; i++) {
    let hit = fireProHit(ray, fireProBox(boxes, i), brickSize);
    if hit.y > hit.x {
      span = vec3f(min(span.x, hit.x), max(span.y, hit.y), span.z + hit.y - hit.x);
    }
  }
  return span;
}

// The box the ray is in at `t`, or the next one it enters: its entry, exit and index, or
// index -1. Boxes never overlap, so of the boxes the ray has not left yet, the one it
// enters first is the one.
fn fireProNext(
  ray: FireProRay,
  boxes: texture_2d<f32>,
  count: u32,
  brickSize: f32,
  t: f32
) -> vec3f {
  var next = vec3f(1e30, 0, -1);
  for (var i = 0u; i < count; i++) {
    let hit = fireProHit(ray, fireProBox(boxes, i), brickSize);
    if hit.y > hit.x && hit.y > t && hit.x < next.x {
      next = vec3f(hit, f32(i));
    }
  }
  return next;
}

// The step length of a ray `length` meters long inside the boxes.
fn fireProStep(grid: vec4f, length: f32, raySteps: f32) -> f32 {
  return max(grid.x * FIRE_PRO_STEP_VOXELS, length / raySteps);
}

// Depth 1 still clips the volume at a finite camera's far plane.
fn fireProSceneDistance(
  inverseViewProjection: mat4x4f,
  uv: vec2f,
  ray: FireProRay,
  exit: f32,
  sceneDepth: f32
) -> f32 {
  let clip = uv * vec2f(2, -2) + vec2f(-1, 1);
  let hit = inverseViewProjection * vec4f(clip, sceneDepth, 1);
  if hit.w <= 0.0 {
    return exit;
  }
  return min(exit, dot(hit.xyz / hit.w - ray.origin, ray.direction));
}

// High-frequency uncorrelated per-pixel hash in [0, 1) that breaks up slice banding
// without introducing diagonal Interleaved Gradient Noise patterns (no TAA pass).
fn fireProJitter(pixel: vec2u, time: f32) -> f32 {
  var seed = vec3u(pixel, u32(max(0.0, time) * 60.0)) * 1664525u + 1013904223u;
  seed.x += seed.y * seed.z;
  seed.y += seed.z * seed.x;
  seed.z += seed.x * seed.y;
  seed ^= seed >> vec3u(16u);
  seed.x += seed.y * seed.z;
  return f32(seed.x >> 8u) / 16777216.0;
}

// Source radiance (scattering + emission) and extinction of one visible sample at `cell`,
// in field cells of `1 << shift`-cell bricks.
fn fireProShade(
  f: vec4f,
  cell: vec3f,
  direct: vec3f,
  lighting: texture_3d<f32>,
  linearSampler: sampler,
  pages: texture_2d<f32>,
  box: FireProBox,
  lightShift: u32,
  lightRatio: f32,
  lut: texture_2d<f32>,
  optical: vec4f,
  smoke: vec4f,
  fire: vec4f,
  sootGlow: f32,
  ambientLight: vec4f,
  position: vec3f,
  materialParams: vec4f
) -> vec4f {
  let material = volumeMaterial(f, smoke.xyz, position, materialParams);
  let field = material.field;
  let albedo = material.albedo;
  var glow = vec3f(0);
  if field.z > 0.001 || sootGlow > 0.0 {
    glow = fireProEmission(field,
      vec4f(albedo, sootGlow),
      fire,
      optical,
      smoke.w,
      lut,
      linearSampler);
  }
  let density = max(0.0, field.x) * optical.x;
  var scattering = vec3f(0);
  if density > 0.0 {
    let incident = fireProLight(lighting, linearSampler, pages, box, lightShift, cell / lightRatio);
    // 3-octave Wrenninge multiple-scattering approximation on the single shadow fetch:
    // sharp backlit silver-lining (t0) plus warm deep pillow in-scattering (t1, t2).
    let t0 = incident.w;
    let t1 = select(0.0, pow(t0, 0.38), t0 > 1e-5);
    let t2 = select(0.0, pow(t0, 0.14), t0 > 1e-5);
    let msTrans = t0 + 0.22 * (t1 - t0) + 0.08 * (t2 - t0);
    scattering = albedo * (ambientLight.xyz + direct * msTrans + incident.rgb * 0.68) * density;
  }
  return vec4f(scattering + glow, fireProExtinction(field, optical, smoke.w));
}

// The sun term's sample-independent factors, applied once per ray.
// Forward-dominant dual-lobe Henyey-Greenstein phase for sculpted silver-lining
// and strong lit-vs-shadow contrast in smoke plumes.
fn fireProDirect(direction: vec3f, optical: vec4f, light: vec4f, sceneLight: vec4f) -> vec3f {
  let g = clamp(optical.w, -0.85, 0.85);
  let mu = dot(direction, normalize(light.xyz));
  let forward = (1.0 - g * g) / (4.0 * 3.14159265 * pow(max(0.05, 1.0 + g * g - 2.0 * g * mu), 1.5));
  let gBack = -0.3 * g;
  let back = (1.0 - gBack * gBack) / (4.0 * 3.14159265 * pow(max(0.05, 1.0 + gBack * gBack - 2.0 * gBack * mu), 1.5));
  let phase = mix(back, forward, 0.85) * 5.2;
  return sceneLight.xyz * light.w * (0.16 + phase * 0.84);
}

// Radiance and transmittance accumulated from the ray start up to `t`.
struct FireProMarch {
  t: f32,
  transmittance: f32,
  radiance: vec3f
};

// Where a march stands: the box it is in, and that box's exit.
struct FireProCursor {
  box: FireProBox,
  exit: f32
};

// The cursor at `t`: the box holding it, or else the next box and its entry in `t`.
// False past the last box.
fn fireProEnter(
  cursor: ptr<function, FireProCursor>,
  t: ptr<function, f32>,
  ray: FireProRay,
  boxes: texture_2d<f32>,
  grid: vec4f
) -> bool {
  let next = fireProNext(ray, boxes, u32(grid.z), grid.x * exp2(grid.y), *t);
  if next.z < 0.0 {
    return false;
  }
  *cursor = FireProCursor(fireProBox(boxes, u32(next.z)), next.y);
  *t = max(*t, next.x);
  return true;
}

// Integrate [state.t, end) through the boxes. Samples sit on a lattice of `stepSize` from
// where the march enters each box, jittered inside each interval; steps end at the box's
// exit. Jitter never moves the integration bounds: moving the start drops energy and can
// erase thin depth-clipped slices.
fn fireProMarch(
  state: ptr<function, FireProMarch>,
  end: f32,
  ray: FireProRay,
  stepSize: f32,
  jitter: f32,
  fields: texture_3d<f32>,
  smokeField: texture_3d<f32>,
  pages: texture_2d<f32>,
  boxes: texture_2d<f32>,
  grid: vec4f,
  reconstructionFilter: f32,
  linearSampler: sampler,
  lighting: texture_3d<f32>,
  occupancy: texture_3d<f32>,
  lut: texture_2d<f32>,
  optical: vec4f,
  light: vec4f,
  smoke: vec4f,
  fire: vec4f,
  sootGlow: f32,
  sceneLight: vec4f,
  ambientLight: vec4f,
  materialParams: vec4f
) {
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
  let smokeShift = fireProPoolShift(fieldDimX, textureDimensions(smokeField).x, shift);
  let smokeRatio = f32(1u << (shift - smokeShift));
  let hasCoarseSmoke = smokeShift < shift;
  let brickSize = voxel * exp2(grid.y);
  let direct = fireProDirect(rd, optical, light, sceneLight);
  var t = (*state).t;
  var transmittance = vec3f((*state).transmittance);
  var radiance = (*state).radiance;
  var cursor = FireProCursor(FireProBox(vec3i(0), 0, vec3i(0)), t);
  var cachedBrick = vec3i(0x7fffffff);
  var cachedBlock = vec3i(0x7fffffff);
  var cachedPage = -1;
  var cachedPoolBase = vec3f(0.0);
  var cachedFlags = vec2f(0.0);
  var boxLo = vec3f(0.0);
  var boxHi = vec3f(0.0);
  loop {
    if t >= end || max(transmittance.x, max(transmittance.y, transmittance.z)) < .008 {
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
      continue;
    }
    let ds = min(stepSize, min(end, cursor.exit) - t);
    // A distant, very small instance can put a step below one ULP of t.
    if t + ds <= t {
      break;
    }
    let p = ray.origin + rd * (t + jitter * ds);
    let cell = p / voxel;
    // A brick without a slot holds nothing. In one with a slot, the sample's 8-cell
    // block says whether it can find anything, and flame.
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
      // Skip whole steps past the empty block to preserve the per-pixel jitter lattice.
      let edge = (floor(p / size) + exitSide) * size;
      let dist = max(0.0, min3(select(vec3f(1e30), (edge - p) * invRay, moving)));
      let skipSteps = max(1.0, floor(dist / stepSize) + 1.0);
      t = min(t + skipSteps * stepSize, cursor.exit);
      continue;
    }
    // Match buildSlices exactly: 1-tap Hermite smoothstep-warped trilinear with direct
    // slot addressing inside the cached brick (8x fewer fetches than quadratic B-spline
    // and zero radiometric seam against half-res slices).
    var sampleCell = cell;
    if cachedFlags.x > 0.0 && reconstructionFilter > 0.5 {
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
        f, cell, direct, lighting, linearSampler, pages, cursor.box, lightShift, lightRatio, lut, optical, smoke,
        fire, sootGlow, ambientLight, p, materialParams,
      );
      // Wavelength-dispersive soot extinction: blue absorbs slightly faster than red,
      // naturally tinting bright cores deep amber-gold through thin foreground smoke.
      let smokeFrac = clamp(max(0.0, f.x) * optical.x / max(sample.w, 1e-5), 0.0, 1.0);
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
    // A step cut short by `end` stops exactly there, so a later call resumes
    // without a gap.
    t += ds;
  }
  *state = FireProMarch(t, dot(transmittance, vec3f(0.2126, 0.7152, 0.0722)), radiance);
}

// Debug views' colors, as linear radiance: a heat map of 0 to 1 (Google's Turbo, fitted by
// polynomials), and the sign of a signed value: blue below zero, red above. Opacity shows
// a signed value's size, so values near zero stay clear.
fn fireProHeatMap(x: f32) -> vec3f {
  let a = vec4f(1, x, x * x, x * x * x);
  let b = a.zw * a.z;
  let srgb = vec3f(
    dot(a,
      vec4f(.13572138, 4.6153926, -42.66032258, 132.13108234)) + dot(b,
      vec2f(-152.94239396, 59.28637943)),
    dot(a,
      vec4f(.09140261, 2.19418839, 4.84296658, -14.18503333)) + dot(b,
      vec2f(4.27729857, 2.82956604)),
    dot(a,
      vec4f(.1066733, 12.64194608, -60.58204836, 110.36276771)) + dot(b,
      vec2f(-89.90310912, 27.34824973)),
  );
  return pow(clamp(srgb, vec3f(0), vec3f(1)), vec3f(2.2));
}

fn fireProSignMap(x: f32) -> vec3f {
  return pow(select(vec3f(.85, .1, .16), vec3f(.23, .35, .9), x < 0.0), vec3f(2.2));
}
