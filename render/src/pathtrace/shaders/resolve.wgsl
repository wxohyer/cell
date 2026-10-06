struct Pixel { sum: vec4<f32>, count: vec4<u32>, catcher: vec4<f32>, albedo: vec4<f32>, normal: vec4<f32> }
struct Parameters { image: vec4<u32>, display: vec4<f32>, output: vec4<u32> }
@group(0) @binding(0) var<uniform> params: Parameters;
@group(0) @binding(1) var<storage, read> pixels: array<Pixel>;
struct VertexOutput { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
fn presentation_pixel(coordinate: vec2<i32>) -> vec4<f32> {
    let xy = vec2<u32>(clamp(coordinate, vec2<i32>(0), vec2<i32>(params.image.xy) - vec2<i32>(1)));
    let pixel = pixels[xy.y * params.image.x + xy.x];
    if pixel.count.x == 0u || pixel.count.y != params.image.z { return vec4<f32>(0.0); }
    return pixel.sum / f32(pixel.count.x);
}
fn receiver_pixel(coordinate:vec2<i32>)->vec3<f32> {
    let xy=vec2<u32>(clamp(coordinate,vec2<i32>(0),vec2<i32>(params.image.xy)-vec2<i32>(1)));
    let pixel=pixels[xy.y*params.image.x+xy.x];
    if pixel.count.x==0u || pixel.count.y!=params.image.z {return vec3<f32>(0.0);}
    return pixel.catcher.xyz/f32(pixel.count.x);
}
@vertex fn vs_main(@builtin(vertex_index) vertex: u32) -> VertexOutput {
    var uv = vec2<f32>(f32((vertex << 1u) & 2u), f32(vertex & 2u));
    var output: VertexOutput;
    output.position = vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    output.uv = uv;
    return output;
}
@fragment fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // A newly opened view has no complete sweep yet. Reset/resize otherwise keep the old front.
    if params.image.w == 0u { return vec4<f32>(0.008, 0.012, 0.018, 1.0); }
    let source_size = vec2<f32>(params.image.xy);
    let output_size = vec2<f32>(params.output.xy);
    let fit = min(output_size.x / source_size.x, output_size.y / source_size.y);
    let content_size = source_size * fit;
    let margin = (output_size - content_size) * 0.5;
    let content_uv = (input.uv * output_size - margin) / content_size;
    if any(content_uv < vec2<f32>(0.0)) || any(content_uv >= vec2<f32>(1.0)) {
        return vec4<f32>(0.008, 0.012, 0.018, 1.0);
    }
    // Filter completed HDR means before display mapping, rather than enlarging single pixels.
    let coordinate = content_uv * source_size - vec2<f32>(0.5);
    let low = vec2<i32>(floor(coordinate));
    let weight = fract(coordinate);
    let mean = mix(
        mix(presentation_pixel(low), presentation_pixel(low + vec2<i32>(1, 0)), weight.x),
        mix(presentation_pixel(low + vec2<i32>(0, 1)), presentation_pixel(low + vec2<i32>(1, 1)), weight.x),
        weight.y,
    );
    // Interpolate the sufficient statistics before division at resized edges.
    let receiver = mix(
        mix(receiver_pixel(low), receiver_pixel(low + vec2<i32>(1,0)), weight.x),
        mix(receiver_pixel(low + vec2<i32>(0,1)), receiver_pixel(low + vec2<i32>(1,1)), weight.x), weight.y);
    var shadow=0.0;
    if receiver.x>0.0 {shadow=receiver.z*clamp(receiver.y/receiver.x,0.0,1.0);}
    let composite = params.display.y == 0.0 && params.display.z > 0.0;
    var coverage = 1.0;
    if composite { coverage = clamp(mean.w, 0.0, 1.0); }
    var foreground = vec3<f32>(0.0);
    if coverage > 0.0 { foreground = mean.xyz / coverage; }
    let x = max(foreground * params.display.x, vec3<f32>(0.0));
    var color = clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    if composite {
        var background = vec3<f32>(0.0);
        if params.display.z == 1.0 { background = vec3<f32>(1.0); }
        else if params.display.z == 2.0 { background = vec3<f32>(0.18); }
        color = coverage * color + max(0.0,1.0 - coverage - shadow) * background;
    }
    if params.display.y > 0.0 { color = clamp(mean.xyz, vec3<f32>(0.0), vec3<f32>(1.0)); }
    // ExternalImage consumes display-transformed LINEAR PREMULTIPLIED RGB. Transparent
    // mode's black-background composite above is precisely foreground * coverage.
    // sRGB output attachment encodes RGB once; alpha remains linear.
    let alpha = select(1.0, min(1.0,coverage+shadow), composite && params.display.z == 4.0);
    return vec4<f32>(color, alpha);
}
