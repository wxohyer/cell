fn hashPeriod(p: vec3f, mask: u32) -> f32 {
  var v = (bitcast<vec3u>(vec3i(p)) & vec3u(mask)) * 1664525u + 1013904223u;
  v.x += v.y * v.z;
  v.y += v.z * v.x;
  v.z += v.x * v.y;
  v ^= v >> vec3u(16u);
  v.x += v.y * v.z;
  v.y += v.z * v.x;
  v.z += v.x * v.y;
  return f32(v.x >> 8u) / 16777216.0;
}

fn noiseGradient(p: vec3f, mask: u32) -> vec3f {
  let i = floor(p);
  let f = fract(p);
  let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  let ds = 30.0 * f * f * (f - 1.0) * (f - 1.0);
  let a = hashPeriod(i, mask);
  let b = hashPeriod(i + vec3f(1, 0, 0), mask);
  let c = hashPeriod(i + vec3f(0, 1, 0), mask);
  let d = hashPeriod(i + vec3f(1, 1, 0), mask);
  let e = hashPeriod(i + vec3f(0, 0, 1), mask);
  let f1 = hashPeriod(i + vec3f(1, 0, 1), mask);
  let g = hashPeriod(i + vec3f(0, 1, 1), mask);
  let h = hashPeriod(i + vec3f(1, 1, 1), mask);
  return vec3f(
    mix(mix(b - a, d - c, s.y), mix(f1 - e, h - g, s.y), s.z),
    mix(mix(c - a, d - b, s.x), mix(g - e, h - f1, s.x), s.z),
    mix(mix(e - a, f1 - b, s.x), mix(g - c, h - d, s.x), s.y)
  ) * ds;
}

fn curlOctave(p: vec3f, mask: u32) -> vec3f {
  let dx = noiseGradient(p, mask);
  let dy = noiseGradient(p + vec3f(7.1, 3.7, 11.3), mask);
  let dz = noiseGradient(p + vec3f(5.2, 7.9, 9.5), mask);
  return vec3f(dz.y - dy.z, dx.z - dz.x, dy.x - dx.y);
}

@group(0) @binding(0) var outputNoise: texture_storage_3d<rgba16float, write>;
@compute @workgroup_size(8, 4, 4)
fn buildNoise(@builtin(global_invocation_id) id: vec3u) {
  let size = textureDimensions(outputNoise);
  if any(id >= size) {
    return;
  }
  let uvw = (vec3f(id) + .5) / vec3f(size);
  // Two-octave divergence-free periodic curl fBm: preserves crisp 16-cycle flame tendrils
  // while adding 8-cycle large-scale billowing eddies.
  let curl = 0.50 * curlOctave(uvw * 8.0, 7u) + 0.72 * curlOctave(uvw * 16.0, 15u);
  textureStore(outputNoise, id, vec4f(curl, 0));
}
