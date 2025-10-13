struct Uniforms {
    resolution: vec2<f32>,
    _padding: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(3.0, 1.0),
    );

    var output: VertexOutput;
    output.position = vec4<f32>(positions[vertex_index], 0.0, 1.0);
    return output;
}

fn sd_box(p: vec2<f32>, half_size: vec2<f32>) -> f32 {
    let d = abs(p) - half_size;
    return length(max(d, vec2<f32>(0.0, 0.0))) + min(max(d.x, d.y), 0.0);
}

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let resolution = uniforms.resolution;
    let center = resolution * 0.5;

    let p = frag_coord.xy - center;

    let rect_half = vec2<f32>(128.0, 128.0);
    let rect_dist = sd_box(p, rect_half);
    let rect_mask = 1.0 - smoothstep(0.5, 1.5, rect_dist);

    let circle_radius = 110.0;
    let circle_dist = length(p) - circle_radius;
    let aa = 1.0;

    let circle_fill = smoothstep(-aa, aa, -circle_dist);
    let stroke_width = 2.0;
    let stroke_half = stroke_width * 0.5;
    let circle_stroke = 1.0 - smoothstep(0.0, aa, abs(circle_dist) - stroke_half);

    let background = vec3<f32>(0.12, 0.14, 0.18);
    let rect_color = vec3<f32>(0.92, 0.94, 0.96);
    let fill_color = vec3<f32>(0.88, 0.08, 0.08);
    let stroke_color = vec3<f32>(0.05, 0.05, 0.05);

    var color = background;
    color = mix(color, rect_color, rect_mask);
    color = mix(color, fill_color, circle_fill * rect_mask);
    color = mix(color, stroke_color, circle_stroke * rect_mask);

    return vec4<f32>(color, 1.0);
}
