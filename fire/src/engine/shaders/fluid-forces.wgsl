// Curl, source/external forces, divergence, and pressure projection.
// 由 shader_sources.rs 与其他流体模块组合。
fn curlNoise(p: vec3f) -> vec3f {
  let rotation = mat3x3f(vec3f(.36, -.8, .48), vec3f(.48, .6, .64), vec3f(-.8, 0, .6));
  return transpose(rotation) * textureSampleLevel(turbulenceNoise,
    repeatSampler,
    rotation * p / 16.0,
    0).xyz;
}

fn curlMagnitude(p: vec3i) -> f32 {
  return load(auxiliary, p).w;
}

fn enforceFaces(input: vec3f, w: vec3f) -> vec3f {
  let cell = u.grid.xyz;
  if solidAt(w) {
    return vec3f(0);
  }
  var v = input;
  if solidAt(w + vec3f(cell.x, 0, 0)) {
    v.x = 0;
  }
  if solidAt(w + vec3f(0, cell.y, 0)) {
    v.y = 0;
  }
  if solidAt(w + vec3f(0, 0, cell.z)) {
    v.z = 0;
  }
  return v;
}

// Curl, external forces, divergence, and pressure projection
// Curl uses only off-axis derivatives of centered MAC components. Their source
// cells fit in a one-cell halo: share 360 velocity loads across 128 cells instead
// of reconstructing six centered vectors independently in every invocation.
// Keep f32 values and the original arithmetic order, including the .5 average.
// Half-precision workgroup cache halves LDS footprint (5.76 KB -> 2.88 KB) since
// velocity textures are rgba16float; arithmetic remains f32.
var<workgroup> curlTile: array<vec4h, 360>;
fn curlCentered(p: vec3u, component: u32) -> f32 {
  var before = p;
  before[component] -= 1u;
  let a = f32(curlTile[(p.z * 6u + p.y) * 10u + p.x][component]);
  let b = f32(curlTile[(before.z * 6u + before.y) * 10u + before.x][component]);
  return .5 * (a + b);
}

@compute @workgroup_size(8, 4, 4)
fn computeCurl(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u,
  @builtin(local_invocation_index) lane: u32) {
  let cell = listedCell(group, local, vec3u(8, 4, 4));
  if cell.listed {
    let first = cell.id - vec3i(local) - 1;
    let side = brickSize();
    let limit = vec3u(min(side, 8u) + 2u, min(side, 4u) + 2u, min(side, 4u) + 2u);
    for (var i = lane; i < 360u; i += 128u) {
      let q = vec3u(i % 10u, (i / 10u) % 6u, i / 60u);
      if all(q < limit) {
        curlTile[i] = vec4h(load(velocity, first + vec3i(q)));
      }
    }
  }
  workgroupBarrier();
  if !cell.listed || !cell.interior {
    return;
  }
  let p = local + 1u;
  let h = .5 / u.grid.xyz;
  let x = vec3u(1, 0, 0);
  let y = vec3u(0, 1, 0);
  let z = vec3u(0, 0, 1);
  let dx = vec2f(curlCentered(p + x, 1u) - curlCentered(p - x, 1u),
    curlCentered(p + x, 2u) - curlCentered(p - x, 2u)) * h.x;
  let dy = vec2f(curlCentered(p + y, 0u) - curlCentered(p - y, 0u),
    curlCentered(p + y, 2u) - curlCentered(p - y, 2u)) * h.y;
  let dz = vec2f(curlCentered(p + z, 0u) - curlCentered(p - z, 0u),
    curlCentered(p + z, 1u) - curlCentered(p - z, 1u)) * h.z;
  let c = vec3f(dy.y - dz.y, dz.x - dx.y, dx.x - dy.x);
  storeLoaded(cell.id, vec4f(c, length(c)));
}

// Forces live at cell centers. Transfer to staggered faces by averaging,
// as in Fedkiw/Stam/Jensen 2001 Appendix A; never shift all components alike.
fn centerForce(p: vec3i) -> vec3f {
  let w = center(p);
  if solidAt(w) {
    return vec3f(0);
  }
  let f = velocityCellAverage(fields, p);
  var density = f.x;
  if coarseSmoke() {
    density = smokeVelocityAverage(p);
  }
  var confinement = vec3f(0);
  if u.dynamics.y != 0.0 {
    let c = load(auxiliary, p).xyz;
    let eta = vec3f(curlMagnitude(p + vec3i(1, 0, 0)) - curlMagnitude(p - vec3i(1, 0, 0)),
      curlMagnitude(p + vec3i(0, 1, 0)) - curlMagnitude(p - vec3i(0, 1, 0)),
      curlMagnitude(p + vec3i(0, 0, 1)) - curlMagnitude(p - vec3i(0, 0, 1)));
    let spacing = u.grid.xyz;
    confinement = cross(eta / (length(eta) + .0001),
      c) * u.dynamics.y * min(spacing.x,
      min(spacing.y, spacing.z));
  }
  return confinement + externalForces(p,
    w) + vec3f(0,
    u.forces.x * f.y - u.forces.z * density,
    0);
}

// Whether the brick of velocity cell `p` computes.
fn computesAt(p: vec3i) -> bool {
  return entryComputes(brickEntry(p >> vec3u(u32(u.velocityGrid.w))));
}

// The force at cell `p`. Bricks that compute have forces, the rest none; rounded toward
// zero to half precision, as the half-float force pool held them.
fn cellForce(p: vec3i) -> vec3f {
  if !computesAt(p) {
    return vec3f(0);
  }
  return truncateHalf(vec4f(centerForce(p), 0)).xyz;
}

// The tile's forces and those of the cells after it on each axis, which its faces average.
// cellForce already truncates to half precision; storing vec3h halves LDS (3.6 KB -> 1.8 KB).
var<workgroup> forceTile: array<vec3h, 225>;
fn sourceVelocity(value: f32, face: vec3f, component: u32) -> f32 {
  var result = value;
  let list = tileList(EMITTERS);
  for (var i = 0u; i < list.y; i++) {
    let e = emitters[tileLists[list.x + i]];
    if e.rates.w == 0.0 {
      continue;
    }
    let weight = emitterWeight(e, face);
    if weight == 0.0 {
      continue;
    }
    var radial = vec3f(0);
    if e.velocity.w != 0.0 {
      let d = face - e.position.xyz;
      radial = d / max(length(d), 1e-6) * e.velocity.w;
    }
    result = mix(result,
      e.velocity[component] + radial[component],
      1.0 - exp(-e.rates.w * weight * u.grid.w));
  }
  let mesh = meshSourceAt(face);
  if mesh.motion.w > 0.0 {
    result = mix(result, mesh.motion[component] / mesh.motion.w,
      1.0 - exp(-mesh.motion.w * u.grid.w));
  }
  return result;
}

@compute @workgroup_size(8, 4, 4)
fn applyForces(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u,
  @builtin(local_invocation_index) lane: u32) {
  let cell = listedCell(group, local, vec3u(8, 4, 4));
  if cell.listed {
    let origin = cell.id - vec3i(local);
    let side = brickSize();
    let span = vec3u(min(side, 8u), min(side, 4u), min(side, 4u));
    let limit = span + 1u;
    for (var i = lane; i < 225u; i += 128u) {
      let q = vec3u(i % 9u, (i / 9u) % 5u, i / 45u);
      // Only cells past the active brick span on at most one axis are read.
      if all(q < limit) && dot(vec3u(q >= span), vec3u(1u)) < 2u {
        forceTile[i] = vec3h(cellForce(origin + vec3i(q)));
      }
    }
  }
  workgroupBarrier();
  if !cell.listed || !cell.interior {
    return;
  }
  let p = cell.id;
  let pos = center(p);
  let halfCell = .5 * u.grid.xyz;
  let t = local.x + 9u * (local.y + 5u * local.z);
  let centered = vec3f(forceTile[t]);
  let force = .5 * (centered + vec3f(f32(forceTile[t + 1u].x),
      f32(forceTile[t + 9u].y),
      f32(forceTile[t + 45u].z)));
  let v = cellVelocity(p) * exp(-u.forces.w * u.grid.w) + u.grid.w * force;
  let sourced = vec3f(sourceVelocity(v.x, pos + vec3f(halfCell.x, 0, 0), 0u),
    sourceVelocity(v.y, pos + vec3f(0, halfCell.y, 0), 1u),
    sourceVelocity(v.z, pos + vec3f(0, 0, halfCell.z), 2u));
  storeLoaded(p, vec4f(enforceFaces(sourced, pos), 0));
}

// Impose the same face flux on the RHS and the projected MAC velocity.
// A boundary velocity is needed only at a fluid/solid interface. The pressure
// stencil remains Neumann there. Authored bodies win overlaps (buildSolids order).
fn boundaryFlux(solid: vec3f, face: vec3f, axis: u32) -> f32 {
  if u.bricks.z == 0.0 {
    return 0.0;
  }
  let cell = fieldCell(solid);
  if u.counts.w > .5 && cell.y < 0 {
    return 0.0;
  }
  // An adjacent solid may belong to a different tile. Use the bounded body list.
  for (var i = 0u; i < u32(u.counts.y); i++) {
    let body = colliders[i];
    if insideCollider(body, cell) {
      let v = body.linear.xyz + cross(body.angular.xyz, face - body.center.xyz);
      let limit = 2.0 * u.grid[axis] / u.grid.w;
      return clamp(v[axis], -limit, limit);
    }
  }
  return 0.0;
}

// Only evaluated for fluid cells. A solid cell's divergence is ignored.
fn faceFlux(w: vec3f, offset: vec3f, axis: u32, value: f32) -> f32 {
  let neighbor = w + offset;
  if solidAt(neighbor) {
    return boundaryFlux(neighbor, w + .5 * offset, axis);
  }
  return value;
}

@compute @workgroup_size(8, 4, 4)
fn computeDivergence(@builtin(workgroup_id) group: vec3u,
  @builtin(local_invocation_id) local: vec3u) {
  let cell = listedCell(group, local, vec3u(8, 4, 4));
  if !cell.listed || !cell.interior {
    return;
  }
  let p = cell.id;
  let h = u.grid.xyz;
  let reference = min(h.x, min(h.y, h.z));
  var hi = cellVelocity(p);
  var lo = vec3f(cellVelocity(p - vec3i(1, 0, 0)).x,
                 cellVelocity(p - vec3i(0, 1, 0)).y,
                 cellVelocity(p - vec3i(0, 0, 1)).z);
  if u.bricks.z > .5 && !solidAt(center(p)) {
    for (var axis = 0u; axis < 3u; axis++) {
      var offset = vec3f(0);
      offset[axis] = h[axis];
      hi[axis] = faceFlux(center(p), offset, axis, hi[axis]);
      lo[axis] = faceFlux(center(p), -offset, axis, lo[axis]);
    }
  }
  let divergence = (hi.x - lo.x) / h.x + (hi.y - lo.y) / h.y + (hi.z - lo.z) / h.z;
  writeScalar(p, reference * reference * (divergence - velocityCellAverage(expansionRate, p).x));
}

// Pressure unknowns, as the pressure solver's finest level defines them: cells whose
// own brick and the bricks of their negative neighbors compute. Around them lies a
// one-cell ring of still, ambient air at zero pressure. Below the ground is solid, so no
// brick there needs to compute.
@group(0) @binding(39) var<storage, read_write> brickState: array<u32>;
fn pressureUnknown(p: vec3i) -> bool {
  var lo = (p - 1) >> vec3u(u32(u.velocityGrid.w));
  if u.counts.w > .5 {
    lo.y = max(lo.y, 0);
  }
  let hi = p >> vec3u(u32(u.velocityGrid.w));
  for (var z = lo.z; z <= hi.z; z++) {
    for (var y = lo.y; y <= hi.y; y++) {
      for (var x = lo.x; x <= hi.x; x++) {
        if !entryComputes(brickEntry(vec3i(x, y, z))) {
          return false;
        }
      }
    }
  }
  return true;
}

fn projectComponent(p: vec3i,
  offset: vec3i,
  axis: u32,
  centerUnknown: bool,
  centerPressure: f32,
  value: f32) -> f32 {
  let neighbor = p + offset;
  if solidAt(center(neighbor)) {
    return boundaryFlux(center(neighbor), .5 * (center(p) + center(neighbor)), axis);
  }
  // Faces with no pressure unknown on either side belong to the ambient ring.
  if !centerUnknown && !pressureUnknown(neighbor) {
    return 0;
  }
  return value - (cellPressure(neighbor) - centerPressure) / u.grid[axis];
}

@compute @workgroup_size(8, 4, 4)
fn project(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u) {
  let cell = listedCell(group, local, vec3u(8, 4, 4));
  if !cell.listed || !cell.interior {
    return;
  }
  let p = cell.id;
  if solidAt(center(p)) {
    var flux = vec3f(0);
    if u.bricks.z > .5 {
      for (var axis = 0u; axis < 3u; axis++) {
        var offset = vec3f(0);
        offset[axis] = u.grid[axis];
        if !solidAt(center(p) + offset) {
          flux[axis] = boundaryFlux(center(p), center(p) + .5 * offset, axis);
        }
      }
    }
    storeVector(p, vec4f(flux, 0));
    return;
  }
  let centerPressure = cellPressure(p);
  let v = cellVelocity(p);
  // 三个速度分量共享同一中心格的压力拓扑查询。
  let centerUnknown = pressureUnknown(p);
  // Static boundaries still impose zero flux without a second traversal.
  let projected = vec3f(projectComponent(p, vec3i(1, 0, 0), 0u, centerUnknown, centerPressure, v.x),
    projectComponent(p, vec3i(0, 1, 0), 1u, centerUnknown, centerPressure, v.y),
    projectComponent(p, vec3i(0, 0, 1), 2u, centerUnknown, centerPressure, v.z));
  storeVector(p, vec4f(projected, 0));
}
