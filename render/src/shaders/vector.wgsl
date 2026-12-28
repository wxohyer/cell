// Compact geometry uses authored straight sRGB8. Blend in linear light into a
// transparent sRGB attachment; the resolved texture contains premultiplied RGB.
struct GeometryUniform { size: vec4<f32> }
@group(0) @binding(0) var<uniform> geometry: GeometryUniform;
struct Paint { row0: vec4<f32>, row1: vec4<f32>, coordinates: vec4<f32>, parameters: vec4<f32>, info: vec4<u32> }
struct Stop { value: vec4<f32>, alpha: vec4<f32> }
@group(1) @binding(0) var<storage, read> paints: array<Paint>;
@group(1) @binding(1) var<storage, read> stops: array<Stop>;
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) source: vec2<f32>,
    @location(2) @interpolate(flat) paint: u32,
}
fn srgb_to_linear(value: vec3<f32>) -> vec3<f32> {
    return select(pow((value + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)),
                  value / 12.92, value <= vec3<f32>(0.04045));
}
@vertex fn vs_main(@location(0) position: vec2<f32>, @location(1) color: vec4<f32>, @builtin(instance_index) paint: u32) -> VertexOutput {
    var output: VertexOutput;
    output.position = vec4<f32>(position.x / geometry.size.x * 2.0 - 1.0,
                               1.0 - position.y / geometry.size.y * 2.0, 0.0, 1.0);
    output.source = position;
    output.paint = paint;
    output.color = vec4<f32>(srgb_to_linear(color.rgb), color.a);
    return output;
}
@fragment fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    if input.paint == 0u { return vec4<f32>(input.color.rgb * input.color.a, input.color.a); }
    let g = paints[input.paint - 1u];
    let source = vec3<f32>(input.source, 1.0);
    let p = vec2<f32>(dot(g.row0.xyz, source), dot(g.row1.xyz, source));
    var t: f32;
    if g.info.x == 1u {
        let d = g.coordinates.zw - g.coordinates.xy;
        let squared = dot(d, d);
        t = select(1.0, dot(p - g.coordinates.xy, d) / max(squared, 1e-30), squared > 1e-30);
    } else {
        // Two-point conical gradient: zero-radius focus to the end circle.
        let q = p - g.coordinates.zw;
        let d = g.coordinates.xy - g.coordinates.zw;
        let k = g.parameters.x * g.parameters.x - dot(d, d);
        let b = dot(q, d);
        let c = dot(q, q);
        let discriminant = b * b + k * c;
        let centers = length(d);
        if centers <= 1.0 / 32768.0 {
            t = length(q) / g.parameters.x;
        } else if abs(g.parameters.x / centers - 1.0) <= 1.0 / 4096.0 {
            if b <= 0.0 { discard; }
            t = c / (2.0 * b);
        } else if k > 0.0 {
            if c == 0.0 { t = 0.0; }
            else if b >= 0.0 { t = c / (sqrt(discriminant) + b); }
            else { t = (-b + sqrt(discriminant)) / k; }
        } else {
            if discriminant < 0.0 { discard; }
            t = (-b - sqrt(discriminant)) / k;
            if t <= 0.0 { discard; }
        }
    }
    if g.info.y == 1u { t = 1.0 - abs((t - 2.0 * floor(t / 2.0)) - 1.0); }
    else if g.info.y == 2u { t = fract(t); }
    else { t = clamp(t, 0.0, 1.0); }
    let first = g.info.z;
    let count = g.info.w;
    // Upper bound preserves hard transitions at duplicate stop offsets.
    var lo = 0u;
    var hi = count;
    loop {
        if lo >= hi { break; }
        let mid = (lo + hi) / 2u;
        if stops[first + mid].value.x <= t { lo = mid + 1u; } else { hi = mid; }
    }
    let left = first + select(0u, lo - 1u, lo > 0u);
    let right = first + min(lo, count - 1u);
    let a = stops[left];
    let b = stops[right];
    let factor = clamp((t - a.value.x) / max(b.value.x - a.value.x, 1e-30), 0.0, 1.0);
    let color = mix(vec4<f32>(a.value.yzw, a.alpha.x), vec4<f32>(b.value.yzw, b.alpha.x), factor);
    let alpha = color.a * g.parameters.y;
    return vec4<f32>(srgb_to_linear(color.rgb) * alpha, alpha);
}
