// Positive-face MAC samples share velocityAt with the fluid solver. Query points
// are in solver metres. Displacements remain world vectors as anchors move.
struct ParticleProbe {
  point: vec3f,
  seconds: f32,
  previous: u32,
};

struct ParticleSpace {
  toLocal: mat3x3f,
  toWorld: mat3x3f,
};

@group(0) @binding(76) var<storage, read> particleProbes: array<ParticleProbe>;
@group(0) @binding(77) var<storage, read> previousDrift: array<vec4f>;
@group(0) @binding(78) var<storage, read_write> nextDrift: array<vec4f>;
@group(0) @binding(79) var<uniform> particleSpace: ParticleSpace;

@compute @workgroup_size(64)
fn advectParticles(@builtin(global_invocation_id) id: vec3u) {
  let i = id.x;
  if i >= arrayLength(&particleProbes) {
    return;
  }
  let probe = particleProbes[i];
  var drift = vec3f(0);
  if probe.previous < arrayLength(&previousDrift) {
    drift = previousDrift[probe.previous].xyz;
  }
  let p = probe.point + particleSpace.toLocal * drift;
  // Guard conversions to signed tile coordinates. Outside the allocated
  // directory, missing bricks act as still air, including at apron boundaries.
  if probe.seconds > 0.0 && all(abs(p / u.velocityGrid.xyz) < vec3f(1e9))
      && (u.counts.w == 0.0 || p.y >= 0.0) {
    let delta = (particleSpace.toWorld * velocityAt(p)) * probe.seconds;
    let candidate = drift + delta;
    if all(abs(candidate) <= vec3f(1e8)) {
      drift = candidate;
    }
  }
  nextDrift[i] = vec4f(drift, 0);
}
