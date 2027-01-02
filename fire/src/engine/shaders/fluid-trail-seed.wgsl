// Initial moving-trail field seeding: writes a pre-aged procedural trail directly
// into sparse bricks and marks content support so subsequent steps keep it alive.
// 由 shader_sources.rs 与其他流体模块组合。

struct TrailSegment {
  start: vec4f,      // start position (xyz), start radius (w)
  end: vec4f,        // end position (xyz), end radius (w)
  age: vec4f,        // start age (x), end age (y), spread rate (z), turbulence (w)
  emission: vec4f,   // flame (x), heat (y), smoke (z), fuel (w)
  velocity: vec4f,   // tangent/jet velocity (xyz), flame combustion heat rate (w)
  limits: vec4f,     // flame lifespan (x), cooling (y), dissipation (z), buoyancy (w)
};

struct TrailParams {
  info: vec4f, // segment count (x), seed (y), flame smoke rate (z), reserved (w)
};

@group(0) @binding(80) var<storage, read> trailSegments: array<TrailSegment>;
@group(0) @binding(81) var<uniform> trailParams: TrailParams;

struct TrailSample {
  weight: f32,
  age: f32,
  flame: f32,
  heat: f32,
  smoke: f32,
  fuel: f32,
  velocity: vec3f,
};

fn evaluateTrailAt(worldPos: vec3f) -> TrailSample {
  let count = u32(trailParams.info.x);
  var best = TrailSample(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, vec3f(0.0));
  if count == 0u {
    return best;
  }
  for (var i = 0u; i < count; i++) {
    let seg = trailSegments[i];
    let ab = seg.end.xyz - seg.start.xyz;
    let abLen2 = dot(ab, ab);
    let t = select(0.0, clamp(dot(worldPos - seg.start.xyz, ab) / abLen2, 0.0, 1.0), abLen2 > 1e-12);
    let baseCenter = mix(seg.start.xyz, seg.end.xyz, t);
    let age = max(0.0, mix(seg.age.x, seg.age.y, t));
    let baseRadius = max(mix(seg.start.w, seg.end.w, t), 0.03);
    let lifespan = max(seg.limits.x, 0.05);
    let lifeFrac = clamp(age / lifespan, 0.0, 1.5);
    // Widen gently in the mid-plume, then taper the dying tail so it breaks into wisps instead of a bulb.
    let spread = seg.age.z * age * (1.0 - 0.52 * smoothstep(0.55, 1.05, lifeFrac));
    let radius = max(baseRadius + spread, baseRadius * 0.55);
    // Slight upward drift from buoyancy proportional to age and cooling decay.
    let driftY = 0.08 * seg.limits.w * age * age / (1.0 + 0.5 * seg.limits.y * age);
    let center = baseCenter + vec3f(0.0, driftY, 0.0);
    // Curl-noise displacement grows smoothly with age for organic trail breakup.
    let turbAmp = seg.age.w * min(age, 1.5) * radius * 0.48;
    var displaced = worldPos - center;
    // Fast rejection before any 3D curl-noise texture fetch.
    let bound = radius + turbAmp * 1.9;
    if dot(displaced, displaced) >= bound * bound {
      continue;
    }
    var curlVel = vec3f(0.0);
    var wispMask = 1.0;
    if seg.age.w > 0.0 {
      let noiseScale = 1.0 / max(radius * 2.0, 0.25);
      let coarseCoord = (worldPos * noiseScale + vec3f(trailParams.info.y * 0.13, -age * 0.45, 0.0)) * (1.0 / 10.0);
      let fineCoord = (worldPos * (noiseScale * 2.6) + vec3f(-trailParams.info.y * 0.07, -age * 0.95, 0.37)) * (1.0 / 10.0);
      let coarseCurl = textureSampleLevel(turbulenceNoise, repeatSampler, coarseCoord, 0.0).xyz;
      let fineCurl = textureSampleLevel(turbulenceNoise, repeatSampler, fineCoord, 0.0).xyz;
      let combined = coarseCurl * 0.72 + fineCurl * 0.45;
      displaced -= combined * turbAmp;
      curlVel = combined * seg.age.w * min(age * 2.2, 1.2);
      // Break up older tail edges into turbulent flame licks & wispy smoke tendrils.
      let ageErode = smoothstep(0.15, 0.95, lifeFrac) * min(seg.age.w, 1.0);
      wispMask = mix(1.0, clamp(0.68 + 0.62 * fineCurl.y + 0.28 * coarseCurl.x, 0.0, 1.35), ageErode);
    }
    let dist = length(displaced);
    if dist >= radius {
      continue;
    }
    let r = dist / radius;
    let mask = clamp((1.0 - smoothstep(0.20, 1.0, r)) * wispMask, 0.0, 1.0);
    // Dilution from radial expansion plus exponential cooling/dissipation with age.
    let dilution = clamp(baseRadius / radius, 0.25, 1.0);
    let ageScale = dilution * mask;
    let heatScale = sqrt(dilution) * mask;
    let coolingRate = max(seg.limits.y, 1e-4);
    let coolingDecay = exp(-coolingRate * age);
    let smokeDecay = exp(-max(seg.limits.z, 0.0) * age);
    let flameLife = clamp(seg.emission.x * (1.0 - age / lifespan), 0.0, 1.0) * mask;
    // Steady-state heat/smoke scale: initial swept emitter impulse plus cumulative
    // combustion heat/smoke released by the burning flame over `min(age, lifespan)`.
    let speed = max(length(seg.velocity.xyz), 0.5);
    let residence = clamp(2.0 * baseRadius / speed, 0.06, 0.50);
    let initialHeat = seg.emission.y * residence;
    let burnTime = min(age, lifespan);
    let flameHeatRate = seg.velocity.w * clamp(seg.emission.x, 0.0, 2.0);
    let burnCool = exp(-coolingRate * burnTime);
    let postCool = exp(-coolingRate * max(0.0, age - burnTime));
    let burnedHeat = initialHeat * burnCool + flameHeatRate * (1.0 - burnCool) / coolingRate;
    // Ambient turbulent entrainment gradually cools the aging tail from white-gold to amber-red.
    let tailEntrainCool = exp(-0.85 * max(0.0, age - 0.22 * lifespan));
    let heat = max(0.0, burnedHeat * postCool * tailEntrainCool * heatScale);
    let flameSmokeRate = trailParams.info.z * clamp(seg.emission.x, 0.0, 2.0);
    let flameSmoke = flameSmokeRate * smoothstep(0.45 * lifespan, 0.85 * lifespan, age) * (0.28 * lifespan);
    let smoke = max(0.0, (seg.emission.z * residence + flameSmoke) * smokeDecay * ageScale);
    let fuel = max(0.0, seg.emission.w * residence * exp(-age * 2.0) * ageScale);
    let velDecay = exp(-age * 1.4);
    let vel = seg.velocity.xyz * (velDecay * mask)
      + vec3f(0.0, seg.limits.w * 0.12 * coolingDecay * mask, 0.0)
      + curlVel * mask;
    if ageScale > best.weight {
      best.weight = ageScale;
      best.age = age;
      best.velocity = vel;
    }
    best.flame = max(best.flame, flameLife);
    best.heat = max(best.heat, heat);
    best.smoke = max(best.smoke, smoke);
    best.fuel = max(best.fuel, fuel);
  }
  return best;
}

@compute @workgroup_size(8, 4, 4)
fn seedTrailFields(
  @builtin(workgroup_id) group: vec3u,
  @builtin(local_invocation_id) local: vec3u,
  @builtin(local_invocation_index) lane: u32
) {
  let cell = listedCell(group, local, vec3u(8, 4, 4));
  var support = 0u;
  if cell.listed {
    let p = center(cell.id);
    var value = vec4f(0.0);
    var vel = vec3f(0.0);
    if !solidAt(p) {
      let sample = evaluateTrailAt(p);
      let smokeChannel = select(sample.smoke, 0.0, coarseSmoke());
      value = clearDormant(vec4f(smokeChannel, sample.heat, sample.flame, sample.fuel), sample.weight > 0.0);
      vel = sample.velocity;
    }
    storeVector(cell.id, value);
    if holdsContent(value) {
      support = contentSupport(cell.id, vel);
    }
  }
  recordContent(cell.brick, cell.listed, support, lane);
}

@compute @workgroup_size(8, 4, 4)
fn seedTrailVelocity(
  @builtin(workgroup_id) group: vec3u,
  @builtin(local_invocation_id) local: vec3u
) {
  let cell = listedCell(group, local, vec3u(8, 4, 4));
  if !cell.listed {
    return;
  }
  let p = center(cell.id);
  var vel = vec3f(0.0);
  if !solidAt(p) {
    let sample = evaluateTrailAt(p);
    vel = sample.velocity;
  }
  storeVector(cell.id, vec4f(vel, 0.0));
}

@compute @workgroup_size(64)
fn seedTrailSmoke(
  @builtin(workgroup_id) group: vec3u,
  @builtin(local_invocation_index) lane: u32
) {
  let work = smokeWork(group, lane);
  let side = brickSize();
  var support = 0u;
  if work.listed {
    for (var index = lane; index < side * side * side; index += 64u) {
      let id = smokeCell(work.id, index);
      let p = center(id);
      var density = 0.0;
      if !solidAt(p) {
        let sample = evaluateTrailAt(p);
        density = select(0.0, sample.smoke, sample.smoke >= DORMANT_CUTOFF);
        if density > u.dynamics.z {
          support |= contentSupport(id, sample.velocity);
        }
      }
      storeExpansion(id, density);
    }
  }
  recordContent(work.brick, work.listed, support, lane);
}
