// Shared MAC velocity sampling, RK2 traces, and packed donor addresses.
// 由 shader_sources.rs 与其他流体模块组合。
// MAC velocity sampling and cached RK2 traces
// Bricks without a slot hold still air, and nothing lies below the ground.
fn cellVelocity(p: vec3i) -> vec3f {
  return loadCell(velocity, p, u.velocityGrid.xyz).xyz;
}

// Velocity components live on each cell's positive faces (a staggered MAC grid).
fn velocityComponentAt(position: vec3f, component: u32) -> f32 {
  let spacing = u.velocityGrid.xyz;
  var faceOffset = vec3f(0);
  faceOffset[component] = .5 * spacing[component];
  return sampleAt(velocity, position - faceOffset, spacing)[component];
}

fn velocityAt(position: vec3f) -> vec3f {
  let spacing = u.velocityGrid.xyz;
  let shift = u32(u.velocityGrid.w);
  let x = (position - vec3f(.5 * spacing.x, 0, 0)) / spacing;
  let y = (position - vec3f(0, .5 * spacing.y, 0)) / spacing;
  let z = (position - vec3f(0, 0, .5 * spacing.z)) / spacing;
  let first = vec3i(floor(vec3f(x.x, y.y, z.z) - .5));
  let last = vec3i(floor(vec3f(y.x, z.y, x.z) - .5));
  let brick = first >> vec3u(shift);
  // 三个交错采样位于同一砖块时，只查一次页表。仍使用原有硬件插值和纹理坐标。
  if all(brick == (last >> vec3u(shift))) {
    let entry = brickEntry(brick);
    let page = entryPage(entry);
    let mask = vec3i(i32((1u << shift) - 1u));
    let edge = any((last & mask) == mask);
    if page >= 0 && !(edge && entryFresh(entry)) {
      let slot = vec3f(poolOrigin(page, shift));
      let corner = vec3f(brick << vec3u(shift));
      let invSize = 1.0 / vec3f(textureDimensions(velocity));
      let base = slot - corner;
      return vec3f(textureSampleLevel(velocity, linearSampler, (base + x) * invSize, 0).x,
        textureSampleLevel(velocity, linearSampler, (base + y) * invSize, 0).y,
        textureSampleLevel(velocity, linearSampler, (base + z) * invSize, 0).z);
    }
    if page < 0 && !edge {
      return vec3f(0);
    }
  }
  return vec3f(velocityComponentAt(position, 0u),
    velocityComponentAt(position, 1u),
    velocityComponentAt(position, 2u));
}

// At a MAC face its normal component is already stored in this cell. Reuse it;
// only the two tangential components need interpolation. Work in cell coordinates
// so constructing these exact half-cell offsets does not round through world space.
fn velocityOnFace(id: vec3i, component: u32, originalVelocity: vec3f) -> vec3f {
  var facePosition = vec3f(id) + .5;
  facePosition[component] += .5;
  if component == 0u {
    return vec3f(originalVelocity.x,
      sampleCells(velocity, facePosition - vec3f(0, .5, 0), u.velocityGrid.xyz).y,
      sampleCells(velocity, facePosition - vec3f(0, 0, .5), u.velocityGrid.xyz).z);
  }
  if component == 1u {
    return vec3f(sampleCells(velocity, facePosition - vec3f(.5, 0, 0), u.velocityGrid.xyz).x,
      originalVelocity.y, sampleCells(velocity,
        facePosition - vec3f(0, 0, .5),
        u.velocityGrid.xyz).z);
  }
  return vec3f(sampleCells(velocity, facePosition - vec3f(.5, 0, 0), u.velocityGrid.xyz).x,
    sampleCells(velocity,
      facePosition - vec3f(0, .5, 0),
      u.velocityGrid.xyz).y, originalVelocity.z);
}

// A cell's RK2 traces over one step from its center: back to its donors, and forward for
// the MacCormack reverse sample. Both start from the velocity at the center, sampled when
// first needed.
struct CellTrace {
  position: vec3f,
  velocity: vec3f,
  velocitySampled: bool,
  vBase: vec3i,
  hasVelCache: bool
};

fn cellTrace(id: vec3i) -> CellTrace {
  return CellTrace(center(id), vec3f(0), false, vec3i(0), false);
}

// 576-byte workgroup cache for half-resolution staggered velocity covering an 8x4x4
// fine scalar workgroup (4x2x2 velocity cells + 1-cell halo = 6x4x4 = 96 cells).
// Accelerates both center velocity AND RK2 midpoint traces with zero global 3D fetches.
var<workgroup> velCache: array<vec3h, 96>;

fn halfResVelocityGrid() -> bool {
  return abs(u.velocityGrid.x - 2.0 * u.grid.x) < 1e-5
    && abs(u.velocityGrid.y - 2.0 * u.grid.y) < 1e-5
    && abs(u.velocityGrid.z - 2.0 * u.grid.z) < 1e-5;
}

fn loadVelCache(cell: ListedCell, local: vec3u, lane: u32) -> bool {
  let halfVel = halfResVelocityGrid();
  if cell.listed && halfVel && lane < 96u {
    let fOrigin = cell.id - vec3i(local);
    let vBase = (fOrigin >> vec3u(1u)) - vec3i(1);
    let vShift = u32(u.velocityGrid.w);
    let b0 = vBase >> vec3u(vShift);
    let b1 = (vBase + vec3i(5, 3, 3)) >> vec3u(vShift);
    let q = vec3i(i32(lane % 6u), i32((lane / 6u) % 4u), i32(lane / 24u));
    let vCell = vBase + q;
    if all(b0 == b1) && (u.counts.w <= .5 || vBase.y >= 0) {
      let page = entryPage(brickEntry(b0));
      if page >= 0 {
        let vMask = vec3i(i32((1u << vShift) - 1u));
        velCache[lane] = vec3h(textureLoad(velocity, poolOrigin(page, vShift) + (vCell & vMask), 0).xyz);
      } else {
        velCache[lane] = vec3h(0.0h);
      }
    } else {
      velCache[lane] = vec3h(cellVelocity(vCell));
    }
  }
  workgroupBarrier();
  return halfVel;
}

fn sampleVelCacheAxis(t: vec3f, comp: u32) -> f32 {
  let b = vec3i(floor(t));
  let f = fract(t);
  let i0 = (b.z * 4 + b.y) * 6 + b.x;
  let c000 = f32(velCache[i0][comp]);
  let c100 = f32(velCache[i0 + 1][comp]);
  let c010 = f32(velCache[i0 + 6][comp]);
  let c110 = f32(velCache[i0 + 7][comp]);
  let c001 = f32(velCache[i0 + 24][comp]);
  let c101 = f32(velCache[i0 + 25][comp]);
  let c011 = f32(velCache[i0 + 30][comp]);
  let c111 = f32(velCache[i0 + 31][comp]);
  let x00 = mix(c000, c100, f.x);
  let x10 = mix(c010, c110, f.x);
  let x01 = mix(c001, c101, f.x);
  let x11 = mix(c011, c111, f.x);
  return mix(mix(x00, x10, f.y), mix(x01, x11, f.y), f.z);
}

fn velCacheAtRel(rel: vec3f) -> vec3f {
  return vec3f(
    sampleVelCacheAxis(rel - vec3f(1.0, .5, .5), 0u),
    sampleVelCacheAxis(rel - vec3f(.5, 1.0, .5), 1u),
    sampleVelCacheAxis(rel - vec3f(.5, .5, 1.0), 2u),
  );
}

fn velCacheAtLocal(local: vec3u) -> vec3f {
  return velCacheAtRel((vec3f(local) + .5) * .5 + vec3f(1.0));
}

fn cachedCellTrace(cell: ListedCell, local: vec3u, hasVelCache: bool) -> CellTrace {
  if hasVelCache {
    let fOrigin = cell.id - vec3i(local);
    let vBase = (fOrigin >> vec3u(1u)) - vec3i(1);
    return CellTrace(center(cell.id), velCacheAtLocal(local), true, vBase, true);
  }
  return cellTrace(cell.id);
}

fn traceVelocity(trace: ptr<function, CellTrace>) -> vec3f {
  if !(*trace).velocitySampled {
    (*trace).velocity = velocityAt((*trace).position);
    (*trace).velocitySampled = true;
  }
  return (*trace).velocity;
}

fn traceVelocityAt(trace: ptr<function, CellTrace>, worldPos: vec3f) -> vec3f {
  if (*trace).hasVelCache {
    let rel = worldPos / u.velocityGrid.xyz - vec3f((*trace).vBase);
    if all(rel >= vec3f(1.0)) && all(rel <= vec3f(4.99, 2.99, 2.99)) {
      return velCacheAtRel(rel);
    }
  }
  return velocityAt(worldPos);
}

fn traceBack(trace: ptr<function, CellTrace>) -> vec3f {
  let centerVelocity = traceVelocity(trace);
  let dt = u.grid.w;
  // Adaptive RK2: calm ambient air (<15% vel cell/step) skips midpoint; active flow uses
  // on-chip velCache for full lossless 2nd-order RK2 whenever midpoint stays in tile.
  let h = u.velocityGrid.x;
  if dot(centerVelocity, centerVelocity) * (dt * dt) < 0.0225 * (h * h) {
    return (*trace).position - dt * centerVelocity;
  }
  let mid = (*trace).position - .5 * dt * centerVelocity;
  return (*trace).position - dt * traceVelocityAt(trace, mid);
}

fn traceForward(trace: ptr<function, CellTrace>) -> vec3f {
  let centerVelocity = traceVelocity(trace);
  let dt = u.grid.w;
  let h = u.velocityGrid.x;
  if dot(centerVelocity, centerVelocity) * (dt * dt) < 0.0225 * (h * h) {
    return (*trace).position + dt * centerVelocity;
  }
  let mid = (*trace).position + .5 * dt * centerVelocity;
  return (*trace).position + dt * traceVelocityAt(trace, mid);
}

// Where a backward trace landed: the base cell of its trilinear sample, whose donors bound
// the correction. The advection kernels store it as an offset from the cell that traced,
// `bits` bits an axis, so the corrections need not trace back again. Past that range they
// store noDonor(bits), and the correction traces again.
// Velocity u16: [15: retrace][14..10: Z][9..5: Y][4..0: X]. X/Y faces share
// one u32; the Z face uses the next u32. Offsets are biased signed integers.
const VELOCITY_DONOR_BITS: u32 = 5u;
fn noDonor(bits: u32) -> u32 {
  return 1u << (3u * bits);
}

fn packDonor(offset: vec3i, bits: u32) -> u32 {
  let biased = offset + (1 << (bits - 1u));
  if any(biased < vec3i(0)) || any(biased >= vec3i(1 << bits)) {
    return noDonor(bits);
  }
  let b = vec3u(biased);
  return b.x | (b.y << bits) | (b.z << (2u * bits));
}

fn unpackDonor(word: u32, bits: u32) -> vec3i {
  let axes = vec3u(word, word >> bits, word >> (2u * bits)) & vec3u((1u << bits) - 1u);
  return vec3i(axes) - (1 << (bits - 1u));
}
