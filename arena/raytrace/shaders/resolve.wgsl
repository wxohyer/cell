struct Pixel { sum: vec4<f32>, count: vec4<u32> }
struct Parameters { image: vec4<u32>, display: vec4<f32>, output: vec4<u32> }
@group(0) @binding(0) var<uniform> params: Parameters;
@group(0) @binding(1) var<storage, read> pixels: array<Pixel>;
struct VertexOutput { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn vs_main(@builtin(vertex_index) vertex: u32) -> VertexOutput {
    var uv = vec2<f32>(f32((vertex << 1u) & 2u), f32(vertex & 2u));
    var output: VertexOutput;
    output.position = vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    output.uv = uv;
    return output;
}
@fragment fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let source_size = vec2<f32>(params.image.xy);
    let output_size = vec2<f32>(params.output.xy);
    let fit = min(output_size.x / source_size.x, output_size.y / source_size.y);
    let content_size = source_size * fit;
    let margin = (output_size - content_size) * 0.5;
    let content_uv = (input.uv * output_size - margin) / content_size;
    if any(content_uv < vec2<f32>(0.0)) || any(content_uv >= vec2<f32>(1.0)) {
        return vec4<f32>(0.008, 0.012, 0.018, 1.0);
    }
    let xy = min(vec2<u32>(content_uv * source_size), params.image.xy - vec2<u32>(1u));
    let p = pixels[xy.y * params.image.x + xy.x];
    var color = vec3<f32>(0.0);
    if p.count.x > 0u && p.count.y == params.image.z {
        let x = max(p.sum.xyz / f32(p.count.x) * params.display.x, vec3<f32>(0.0));
        color = clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
        if params.display.y > 0.0 { color = clamp(p.sum.xyz / f32(p.count.x), vec3<f32>(0.0), vec3<f32>(1.0)); }
    }
    // Display-transformed LINEAR RGB. sRGB output attachment encodes exactly once.
    return vec4<f32>(color, 1.0);
}
