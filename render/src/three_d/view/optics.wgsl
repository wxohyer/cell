// Both passes operate on scene-linear values. Alpha belongs to the host.
struct BloomParameters {
  rect: vec4f,
  curve: vec4f, // threshold, half-width of soft knee, intensity, reserved
};
@group(0) @binding(0) var sourceImage: texture_2d<f32>;
@group(0) @binding(1) var<uniform> bloom: BloomParameters;
@group(0) @binding(2) var heatMap: texture_2d<f32>;
@group(0) @binding(3) var opaque: texture_depth_2d;

@vertex fn fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 4.0 - 1.0, 0, 1);
}

fn inside(p: vec2f) -> bool {
  return all(p >= bloom.rect.xy) && all(p < bloom.rect.xy + bloom.rect.zw);
}

@fragment fn bright(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let corner = vec2i(pos.xy) * 2;
  var sum = vec3f(0);
  var count = 0.0;
  for (var i = 0; i < 4; i++) {
    let p = corner + vec2i(i & 1, i >> 1u);
    if !inside(vec2f(p) + .5) { continue; }
    let rgb = max(textureLoad(sourceImage, p, 0).rgb, vec3f(0));
    let peak = max(max(rgb.r, rgb.g), rgb.b);
    let delta = peak - bloom.curve.x;
    let knee = bloom.curve.y;
    let shoulder = clamp(delta + knee, 0.0, 2.0 * knee);
    let filtered = max(delta, shoulder * shoulder / max(4.0 * knee, .00001));
    sum += rgb * (filtered / max(peak, .00001));
    count += 1.0;
  }
  return vec4f(sum / max(count, 1.0), 0);
}

// A normalized, subpixel-centred tent upsamples the half-resolution highlights.
// Additive RGB blending keeps the original target and its alpha intact.
@fragment fn glow(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  if !inside(pos.xy) { return vec4f(0); }
  let center = pos.xy * .5 - .5;
  let base = vec2i(floor(center));
  let last = vec2i(textureDimensions(sourceImage)) - 1;
  var sum = vec3f(0);
  for (var y = -2; y <= 3; y++) {
    for (var x = -2; x <= 3; x++) {
      let p = base + vec2i(x, y);
      let tent = max(vec2f(0), 3.0 - abs(vec2f(p) - center));
      let rgb = textureLoad(sourceImage, clamp(p, vec2i(0), last), 0).rgb;
      sum += rgb * tent.x * tent.y;
    }
  }
  return vec4f(sum * (bloom.curve.z / 81.0), 0);
}

fn safeHeat(pixel: vec2i, z: f32, fallback: f32) -> f32 {
  // Avoid artificial thermal gradients at silhouettes.
  if abs(textureLoad(opaque, pixel, 0) - z) > .0001 { return fallback; }
  return textureLoad(heatMap, pixel, 0).x;
}

@fragment fn refractHeat(@builtin(position) pos: vec4f) -> @location(0) vec4f {
  let p = vec2i(pos.xy);
  let original = textureLoad(sourceImage, p, 0);
  let heat = textureLoad(heatMap, p, 0).x;
  let last = vec2i(textureDimensions(sourceImage)) - 1;
  if heat < .0001 || any(p < vec2i(1)) || any(p >= last) { return original; }
  let z = textureLoad(opaque, p, 0);
  let x = vec2i(1, 0);
  let y = vec2i(0, 1);
  let gradient = vec2f(
    safeHeat(p+x, z, heat) - safeHeat(p-x, z, heat),
    safeHeat(p+y, z, heat) - safeHeat(p-y, z, heat));
  let offset = -gradient * (3.0 / (1.5 + length(gradient))) * smoothstep(0.0, .5, heat);
  let shifted = vec2f(p) + offset;
  let q = vec2i(floor(shifted));
  if any(q < vec2i(0)) || any(q >= last) { return original; }
  // Test the path and every bilinear donor. Keep the unwarped sample whenever
  // the displacement would cross a nearer opaque surface.
  for (var k = 1; k <= 2; k++) {
    let tap = p + vec2i(round(offset * (f32(k) / 3.0)));
    if textureLoad(opaque, tap, 0) < z { return original; }
  }
  if min(min(textureLoad(opaque, q, 0), textureLoad(opaque, q+x, 0)),
         min(textureLoad(opaque, q+y, 0), textureLoad(opaque, q+x+y, 0))) < z {
    return original;
  }
  let f = fract(shifted);
  let a = mix(textureLoad(sourceImage, q, 0), textureLoad(sourceImage, q+x, 0), f.x);
  let b = mix(textureLoad(sourceImage, q+y, 0), textureLoad(sourceImage, q+x+y, 0), f.x);
  return mix(a, b, f.y);
}
