// volume-common.wgsl supplies the shared uniform, field, sampler, bricks and optical model.
@group(0) @binding(3) var lightOutput: texture_storage_3d<rgba16float, write>;
@group(0) @binding(4) var occupancyOutput: texture_storage_3d<rg16float, write>;
@group(0) @binding(5) var pageOutput: texture_storage_2d<r32float, write>;
@group(0) @binding(7) var renderFieldOutput: texture_storage_3d<rgba16float, write>;
@group(0) @binding(17) var renderSmokeOutput: texture_storage_3d<r16float, write>;
// Write each brick's page into the page table of its box, every brick id a lane in rows of
// 65535 workgroups. Bricks outside every box keep the -1 their entries start with.
@compute @workgroup_size(64)
fn exportPages(
  @builtin(global_invocation_id) gid: vec3u,
  @builtin(num_workgroups) groups: vec3u
) {
  let id = gid.x + gid.y * groups.x * 64u;
  if id >= arrayLength(&brickPages) {
    return;
  }
  let tile = tileBoxes[id >> 6u];
  if tile.w < 0 {
    return;
  }
  let box = fireProBox(boxes, u32(tile.w));
  let local = brickOfId(id, tile.xyz) - box.origin;
  if any(local < vec3i(0)) || any(local >= box.size) {
    return;
  }
  let entry = u32(box.first + (local.z * box.size.y + local.y) * box.size.x + local.x);
  let column = entry & ((1u << FIRE_PRO_PAGE_ROW) - 1u);
  textureStore(
    pageOutput, vec2u(column, entry >> FIRE_PRO_PAGE_ROW), vec4f(f32(brickPages[id]), 0, 0, 0),
  );
}

// A brick with a slot inside its box: its id, page, box and world brick.
struct ListedBrick {
  id: u32,
  page: i32,
  box: FireProBox,
  brick: vec3i
};

// Brick `id`'s slot, box and place; false when it has no slot or lies in no box.
fn slotted(id: u32, result: ptr<function, ListedBrick>) -> bool {
  let page = brickPages[id];
  let tile = tileBoxes[id >> 6u];
  if page < 0 || tile.w < 0 {
    return false;
  }
  let box = fireProBox(boxes, u32(tile.w));
  let brick = brickOfId(id, tile.xyz);
  let local = brick - box.origin;
  if any(local < vec3i(0)) || any(local >= box.size) {
    return false;
  }
  *result = ListedBrick(id, page, box, brick);
  return true;
}

// The active brick of workgroup `group`, if it has a slot in a box.
fn listed(group: vec3u, result: ptr<function, ListedBrick>) -> bool {
  let index = listedBrick(group);
  return index < activeBricks[0] && slotted(activeBricks[1u + index], result);
}

// A local-space ripple transported by the actual staggered velocity field.
// Each phase fades completely before its advection window wraps. No density
// appears outside the reconstructed support; all receivers see the same copy.
@group(0) @binding(31) var flowVelocity: texture_3d<f32>;
@group(0) @binding(32) var<uniform> flowDetail: vec4f;
fn flowPattern(p: vec3f) -> f32 {
  // Smooth 3D value noise replaces dual-sine waves to eliminate periodic stripe artifacts.
  let i = floor(p);
  let f = fract(p);
  let u3 = f * f * (3.0 - 2.0 * f);
  let h = vec3f(127.1, 311.7, 74.7);
  let n000 = fract(sin(dot(i + vec3f(0, 0, 0), h)) * 43758.5453);
  let n100 = fract(sin(dot(i + vec3f(1, 0, 0), h)) * 43758.5453);
  let n010 = fract(sin(dot(i + vec3f(0, 1, 0), h)) * 43758.5453);
  let n110 = fract(sin(dot(i + vec3f(1, 1, 0), h)) * 43758.5453);
  let n001 = fract(sin(dot(i + vec3f(0, 0, 1), h)) * 43758.5453);
  let n101 = fract(sin(dot(i + vec3f(1, 0, 1), h)) * 43758.5453);
  let n011 = fract(sin(dot(i + vec3f(0, 1, 1), h)) * 43758.5453);
  let n111 = fract(sin(dot(i + vec3f(1, 1, 1), h)) * 43758.5453);
  let v = mix(
    mix(mix(n000, n100, u3.x), mix(n010, n110, u3.x), u3.y),
    mix(mix(n001, n101, u3.x), mix(n011, n111, u3.x), u3.y),
    u3.z
  );
  return v * 2.0 - 1.0;
}

fn flowDensity(box: FireProBox, shift: u32, cell: vec3i, value: f32) -> f32 {
  if flowDetail.x <= 0.0 || value <= .002 { return value; }
  let position = vec3f(cell) + .5;
  let vShift = fireProPoolShift(textureDimensions(fields).x, textureDimensions(flowVelocity).x, fieldShift());
  let vCell = position * exp2(f32(vShift) - f32(shift));
  let velocity = vec3f(
    fireProField(flowVelocity, linearSampler, pages, box, vShift, vCell - vec3f(.5, 0, 0)).x,
    fireProField(flowVelocity, linearSampler, pages, box, vShift, vCell - vec3f(0, .5, 0)).y,
    fireProField(flowVelocity, linearSampler, pages, box, vShift, vCell - vec3f(0, 0, .5)).z);
  let metres = u.grid.x * exp2(f32(fieldShift() - shift));
  let flow = velocity * (.5 / metres);
  let displacement = flow * min(1.0, 6.0 / max(.001, length(flow)));
  let a = flowDetail.y;
  let b = fract(a + .5);
  let ripple = mix(flowPattern(position - displacement * b), flowPattern(position - displacement * a),
      1.0 - abs(2.0 * a - 1.0));
  return value * (1.0 + flowDetail.x * ripple * smoothstep(.002, .04, value));
}

// A rendering-only copy: smoke gets an isotropic [1,2,1]/4 binomial filter in each axis
// via 4 tetrahedral half-cell-offset trilinear fetches (half the bandwidth of 8-tap with
// identical 3-axis [1,2,1]/4 weights and zero page lookups inside brick interiors).
// Boundary and apron texels clamp cleanly to box bounds via fireProField/clamped fireProLoad.
@compute @workgroup_size(64)
fn smoothSmoke(
  @builtin(workgroup_id) group: vec3u,
  @builtin(num_workgroups) groups: vec3u,
  @builtin(local_invocation_index) lane: u32
) {
  var work: ListedBrick;
  if !listed(group, &work) {
    return;
  }
  let shift = fieldShift();
  let side = 1u << shift;
  let edge = side + 1u;
  let origin = poolOrigin(work.page, shift);
  let first = work.brick * i32(side);
  let boxLo = work.box.origin * i32(side);
  let boxHi = (work.box.origin + work.box.size) * i32(side) - vec3i(1);
  for (var index = group.x * 64u + lane; index < edge * edge * edge; index += groups.x * 64u) {
    let local = vec3i(vec3u(index % edge, (index / edge) % edge, index / (edge * edge)));
    let cell = first + local;
    let inside = all(local < vec3i(i32(side)));
    let original = select(
      fireProLoad(fields, pages, work.box, shift, clamp(cell, boxLo, boxHi)),
      textureLoad(fields, origin + local, 0),
      inside,
    );
    var density = 0.0;
    if all(local >= vec3i(1)) && inside {
      // 7-tap L1-cached isotropic cross filter (2*c + 6 face neighbors)/8:
      // 4.5x fewer texture-unit reads than 4 trilinear fetches while keeping silky smoke.
      let t = origin + local;
      density = (
        2.0 * original.x
        + textureLoad(smokeDensity, t + vec3i(-1, 0, 0), 0).x
        + textureLoad(smokeDensity, t + vec3i(1, 0, 0), 0).x
        + textureLoad(smokeDensity, t + vec3i(0, -1, 0), 0).x
        + textureLoad(smokeDensity, t + vec3i(0, 1, 0), 0).x
        + textureLoad(smokeDensity, t + vec3i(0, 0, -1), 0).x
        + textureLoad(smokeDensity, t + vec3i(0, 0, 1), 0).x
      ) * .125;
    } else if original.x > 1e-4 {
      let cf = vec3f(cell);
      density = (
        fireProField(smokeDensity, linearSampler, pages, work.box, shift, cf + vec3f(0.0, 0.0, 0.0)).x
        + fireProField(smokeDensity, linearSampler, pages, work.box, shift, cf + vec3f(1.0, 1.0, 0.0)).x
        + fireProField(smokeDensity, linearSampler, pages, work.box, shift, cf + vec3f(1.0, 0.0, 1.0)).x
        + fireProField(smokeDensity, linearSampler, pages, work.box, shift, cf + vec3f(0.0, 1.0, 1.0)).x
      ) * .25;
    }
    textureStore(renderFieldOutput, origin + local, vec4f(flowDensity(work.box, shift, cell, max(0.0, density)), original.yzw));
  }
}

// The same isotropic L1-cached smoothing filter evaluated at coarse smoke cell centers,
// including box-clamped aprons.
@compute @workgroup_size(64)
fn smoothCoarseSmoke(
  @builtin(workgroup_id) group: vec3u,
  @builtin(num_workgroups) groups: vec3u,
  @builtin(local_invocation_index) lane: u32
) {
  var work: ListedBrick;
  if !listed(group, &work) {
    return;
  }
  let shift = renderSmokeShift();
  let side = 1u << shift;
  let edge = side + 1u;
  let origin = poolOrigin(work.page, shift);
  let first = work.brick * i32(side);
  let boxLo = work.box.origin * i32(side);
  let boxHi = (work.box.origin + work.box.size) * i32(side) - vec3i(1);
  for (var index = group.x * 64u + lane; index < edge * edge * edge; index += groups.x * 64u) {
    let local = vec3i(vec3u(index % edge, (index / edge) % edge, index / (edge * edge)));
    let cell = first + local;
    let inside = all(local < vec3i(i32(side)));
    var density = 0.0;
    if all(local >= vec3i(1)) && inside {
      let t = origin + local;
      density = (
        2.0 * textureLoad(smokeDensity, t, 0).x
        + textureLoad(smokeDensity, t + vec3i(-1, 0, 0), 0).x
        + textureLoad(smokeDensity, t + vec3i(1, 0, 0), 0).x
        + textureLoad(smokeDensity, t + vec3i(0, -1, 0), 0).x
        + textureLoad(smokeDensity, t + vec3i(0, 1, 0), 0).x
        + textureLoad(smokeDensity, t + vec3i(0, 0, -1), 0).x
        + textureLoad(smokeDensity, t + vec3i(0, 0, 1), 0).x
      ) * .125;
    } else {
      let c0 = select(
        fireProLoad(smokeDensity, pages, work.box, shift, clamp(cell, boxLo, boxHi)).x,
        textureLoad(smokeDensity, origin + local, 0).x,
        inside,
      );
      if c0 > 1e-4 {
        let cf = vec3f(cell);
        density = (
          fireProField(smokeDensity, linearSampler, pages, work.box, shift, cf + vec3f(0.0, 0.0, 0.0)).x
          + fireProField(smokeDensity, linearSampler, pages, work.box, shift, cf + vec3f(1.0, 1.0, 0.0)).x
          + fireProField(smokeDensity, linearSampler, pages, work.box, shift, cf + vec3f(1.0, 0.0, 1.0)).x
          + fireProField(smokeDensity, linearSampler, pages, work.box, shift, cf + vec3f(0.0, 1.0, 1.0)).x
        ) * .25;
      }
    }
    textureStore(renderSmokeOutput, origin + local, vec4f(flowDensity(work.box, shift, cell, max(0.0, density)), 0, 0, 0));
  }
}

// Smoothing can put density into a populated slot's apron even when the brick it
// represents has no slot. Include those donors in the conservative occupancy bound.
fn cachedSmokeCell(box: FireProBox, shift: u32, cell: vec3i) -> f32 {
  let brick = cell >> vec3u(shift);
  let local = cell & vec3i((1 << shift) - 1);
  let page = fireProPage(pages, box, brick);
  if page >= 0 {
    return textureLoad(smokeDensity, poolOrigin(page, shift) + local, 0).x;
  }
  for (var m = 1u; m < 8u; m++) {
    let axes = (vec3u(m) & vec3u(1u, 2u, 4u)) != vec3u(0);
    if any(axes & (local != vec3i(0))) {
      continue;
    }
    let step = select(vec3i(0), vec3i(1), axes);
    let previous = fireProPage(pages, box, brick - step);
    if previous >= 0 {
      return textureLoad(smokeDensity,
        poolOrigin(previous, shift) + local + step * (1 << shift), 0).x;
    }
  }
  return 0.0;
}

// A workgroup per active brick classifies its 8-cell blocks, each with the cubic
// reconstruction's two-cell halo: x is 1 when any cell has flame glow above the camera's
// .002 cutoff, y conservatively bounds smoke + glow on their respective grids. Positive reconstruction
// weights cannot exceed the largest donor, and glow only rises with lifetime, so the
// camera skips blocks with
// y = 0 and reconstructs flame-free fields (x = 0) with trilinear filtering. The halo
// is whole 2³-cell units, which never straddle bricks. Workgroup memory starts zeroed.
var<workgroup> occupied: atomic<u32>;
var<workgroup> smokeMaximum: atomic<u32>;
var<workgroup> glowMaximum: atomic<u32>;
@compute @workgroup_size(64)
fn buildOccupancy(
  @builtin(workgroup_id) group: vec3u,
  @builtin(local_invocation_index) lane: u32
) {
  var work: ListedBrick;
  // Every lane takes the same branch: the brick is the workgroup's.
  if !listed(group, &work) {
    return;
  }
  let shift = fieldShift();
  let smokeShift = renderSmokeShift();
  let coarse = smokeShift < shift;
  let ratio = f32(1u << (shift - smokeShift));
  let perSide = 1u << (shift - 3u);
  let p = u32(work.page);
  let slot = vec3u(p & 255u, (p >> 8u) & 255u, p >> 16u) * perSide;
  let first = work.brick * (1 << shift);
  for (var block = 0u; block < perSide * perSide * perSide; block++) {
    let b = vec3u(block % perSide, (block / perSide) % perSide, block / (perSide * perSide));
    // Six units of 2³ cells per axis: the block's four and one each side.
    let origin = first + vec3i(b * 8u) - 2;
    var laneGlow = 0.0;
    for (var unit = lane; unit < 216u; unit += 64u) {
      // Both flags set: nothing left to find.
      if atomicLoad(&occupied) == 3u {
        break;
      }
      let cell = origin + vec3i(vec3u(unit % 6u, (unit / 6u) % 6u, unit / 36u) * 2u);
      let page = fireProPage(pages, work.box, cell >> vec3u(shift));
      if page < 0 {
        continue;
      }
      let texel = poolOrigin(page, shift) + (cell & vec3i((1 << shift) - 1));
      var flags = 0u;
      for (var corner = 0u; corner < 8u; corner++) {
        let offset = vec3i(vec3u(corner, corner >> 1u, corner >> 2u) & vec3u(1u));
        let f = textureLoad(fields, texel + offset, 0);
        let glow = fireProGlow(f.z);
        let smoke = select(f.x, 0.0, coarse);
        flags |= select(0u, 1u, glow > .002) | select(0u, 2u, smoke + glow > .002);
        if coarse {
          laneGlow = max(laneGlow, glow);
        }
      }
      if flags != 0u {
        atomicOr(&occupied, flags);
      }
    }
    if coarse {
      if laneGlow > 0.0 && laneGlow < 1e30 {
        atomicMax(&glowMaximum, bitcast<u32>(laneGlow));
      }
      // Every trilinear smoke donor in the block/halo. A sum of independent maxima
      // is conservative even when smoke and flame peak at different positions.
      let lo = vec3i(floor(vec3f(origin) / ratio - .5));
      let hi = vec3i(floor(vec3f(origin + 12) / ratio - .5)) + 1;
      let size = vec3u(hi - lo + 1);
      let smokeSide = 1 << smokeShift;
      let boxLo = work.box.origin * smokeSide;
      let boxHi = (work.box.origin + work.box.size) * smokeSide - 1;
      var laneSmoke = 0.0;
      for (var i = lane; i < size.x * size.y * size.z; i += 64u) {
        let cell = lo + vec3i(vec3u(i % size.x, (i / size.x) % size.y, i / (size.x * size.y)));
        let density = cachedSmokeCell(work.box, smokeShift, clamp(cell, boxLo, boxHi));
        laneSmoke = max(laneSmoke, density);
      }
      if laneSmoke > 0.0 {
        atomicMax(&smokeMaximum, bitcast<u32>(laneSmoke));
      }
    }
    workgroupBarrier();
    if lane == 0u {
      var flags = atomicLoad(&occupied);
      let maxSmoke = bitcast<f32>(atomicLoad(&smokeMaximum));
      let maxGlow = bitcast<f32>(atomicLoad(&glowMaximum));
      if coarse && maxSmoke + maxGlow > .002 {
        flags |= 2u;
      }
      textureStore(occupancyOutput, slot + b, vec4f(f32(flags & 1u), f32(flags >> 1u), 0, 0));
      atomicStore(&occupied, 0u);
      atomicStore(&smokeMaximum, 0u);
      atomicStore(&glowMaximum, 0u);
    }
    workgroupBarrier();
  }
}

// How far `p` lies from the box's faces along `direction`.
fn exitDistance(box: FireProBox, p: vec3f, direction: vec3f) -> f32 {
  let size = brickSize();
  let edge = select(vec3f(box.origin), vec3f(box.origin + box.size), direction > vec3f(0)) * size;
  // A parallel axis cannot limit the exit distance. Substituting a positive
  // epsilon made axis-aligned lights exit immediately through the wrong face.
  let moving = abs(direction) > vec3f(.000001);
  let distances = select(vec3f(1e30), (edge - p) / select(vec3f(1), direction, moving), moving);
  return max(0.0, min(distances.x, min(distances.y, distances.z)));
}

// Incident light at the center of a lighting texel at world point `p`: the sun's
// transmittance through the box to its edge, and a coarse isotropic glow from the fire
// around it.
fn incidentLight(box: FireProBox, p: vec3f) -> vec4f {
  let fShift = fieldShift();
  let sShift = renderSmokeShift();
  let sRatio = f32(1u << (fShift - sShift));
  let localField = sampleWorldFast(box, p, fShift, sShift, sRatio);
  if localField.x + fireProGlow(localField.z) < .00001 {
    return vec4f(0, 0, 0, 1);
  }
  // A lit scene supplies its own key and view-dependent fire scattering.
  // Only use the six-direction local estimate for unrepresented emitters.
  let scene = scattering.attenuation.z > 0.;
  var incident = vec3f(0.);
  if scene {
    if localField.x > .00001 && u.optical.x > 0. {
      incident = scatteredFire(box,p);
    }
    if any(scattering.kinds == vec4u(2u)) {
      return vec4f(incident, 0.);
    }
  }
  let sun = normalize(u.light.xyz);
  let exitDist = exitDistance(box, p, sun);
  let count = min(min(u32(u.grid.z), 12u), max(6u, u32(ceil(exitDist / max(u.grid.x * 3.5, 0.06)))));
  let ds = exitDist / f32(max(count, 1u));
  var opticalDepth = 0.0;
  if !scene && u.light.w > 0.0 && exitDist > 0.0 {
    for (var i = 0u; i < count; i++) {
      let f = sampleWorldFast(box, p + sun * ((f32(i) + .5) * ds), fShift, sShift, sRatio);
      opticalDepth += (max(0.0, f.x) * u.optical.z + fireProFlameAbsorption(f, u.grid.w)) * ds;
      if opticalDepth > 5.5 {
        break;
      }
    }
  }
  // Isotropic 4-direction regular tetrahedron with 5 geometric steps (ratio 1.95):
  // restores >2.3 m inner fire glow reach while cutting lighting fetches by 33%.
  let directions = array<vec3f, 4>(
    vec3f(0.57735027, 0.57735027, 0.57735027),
    vec3f(0.57735027, -0.57735027, -0.57735027),
    vec3f(-0.57735027, 0.57735027, -0.57735027),
    vec3f(-0.57735027, -0.57735027, 0.57735027)
  );
  var glow = vec3f(0);
  if u.optical.y > 0.0 && localField.x > .0001 {
    let baseInterval = max(0.055, u.grid.x * 2.8);
    for (var direction = 0u; direction < 4u; direction++) {
      var t = 0.0;
      var interval = baseInterval;
      var transmission = 1.0;
      for (var step = 0u; step < 5u; step++) {
        let f = sampleWorldFast(box, p + directions[direction] * (t + interval * .5), fShift, sShift, sRatio);
        let extinction = fireProExtinction(f, u.optical, u.grid.w);
        let attenuation = exp(-extinction * interval);
        glow += transmission * emissionAt(f) * integratedTransmission(extinction,
          interval,
          attenuation) * 0.25;
        transmission *= attenuation;
        if transmission < 0.015 {
          break;
        }
        t += interval;
        interval *= 1.95;
      }
    }
  }
  return vec4f(glow + incident, select(exp(-opticalDepth), 0., scene));
}

// Light a brick's slot of the selected lighting lattice, with an apron
// holding the first texels of the bricks after it, so the camera's filtered samples stay
// in the slot (volume-bricks.wgsl fireProLight). The workgroup's lanes share the texels.
// A build of every brick lights each texel once: a brick's first texels also fill the
// aprons of the bricks before it, and its apron takes only texels of bricks without a slot.
fn lightSlot(work: ListedBrick, lane: u32, every: bool) {
  let shift = fireProPoolShift(textureDimensions(fields).x, textureDimensions(lightOutput).x, fieldShift());
  let side = 1u << shift;
  let edge = side + 1u;
  let origin = poolOrigin(work.page, shift);
  let first = work.brick * i32(side);
  let texel = u.grid.x * f32(1u << (fieldShift() - shift));
  for (var index = lane; index < edge * edge * edge; index += 64u) {
    let local = vec3u(index % edge, (index / edge) % edge, index / (edge * edge));
    let past = vec3i(local == vec3u(side));
    if every && any(past != vec3i(0)) && fireProPage(pages, work.box, work.brick + past) >= 0 {
      continue;
    }
    let light = incidentLight(work.box, (vec3f(first + vec3i(local)) + .5) * texel);
    textureStore(lightOutput, origin + vec3i(local), light);
    if !every || any(past != vec3i(0)) {
      continue;
    }
    for (var m = 1u; m < 8u; m++) {
      let axes = (vec3u(m) & vec3u(1u, 2u, 4u)) != vec3u(0);
      if any(axes & (local != vec3u(0))) {
        continue;
      }
      let step = select(vec3i(0), vec3i(1), axes);
      let page = fireProPage(pages, work.box, work.brick - step);
      if page >= 0 {
        textureStore(lightOutput, poolOrigin(page, shift) + vec3i(local) + step * i32(side), light);
      }
    }
  }
}

// A workgroup per active brick.
@compute @workgroup_size(64)
fn buildLighting(
  @builtin(workgroup_id) group: vec3u,
  @builtin(local_invocation_index) lane: u32
) {
  var work: ListedBrick;
  if listed(group, &work) {
    lightSlot(work, lane, true);
  }
}

// The bricks the latest step zeroed, a workgroup each: a count, then each brick's id and
// its page, the top bit marking a slot given that step (fluid-allocation.wgsl zeroBrick).
@group(0) @binding(6) var<storage, read> zeroedBricks: array<u32>;
// Light the slots the latest step gave out at once: until the next full build they would
// hold the light of the bricks that had them before.
@compute @workgroup_size(64)
fn lightFresh(
  @builtin(workgroup_id) group: vec3u,
  @builtin(local_invocation_index) lane: u32
) {
  let index = listedBrick(group);
  if index >= zeroedBricks[0] || (zeroedBricks[2u + 2u * index] & 0x80000000u) == 0u {
    return;
  }
  var work: ListedBrick;
  if slotted(zeroedBricks[1u + 2u * index], &work) {
    lightSlot(work, lane, false);
  }
}
