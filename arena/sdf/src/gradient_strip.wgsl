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

fn sdf_rect(p: vec2<f32>, half_size: vec2<f32>) -> f32 {
    let d = abs(p) - half_size;
    let outside = max(d, vec2<f32>(0.0, 0.0));
    return length(outside) + min(max(d.x, d.y), 0.0);
}

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let resolution = uniforms.resolution;
    let uv = frag_coord.xy / resolution;
    let centered = uv * 2.0 - vec2<f32>(1.0, 1.0);
    let aspect = resolution.x / resolution.y;
    let p = vec2<f32>(centered.x * aspect, centered.y);

    let half_size = vec2<f32>(0.65, 0.18);
    let dist = sdf_rect(p, half_size);
    let aa = fwidth(dist);
    let fill = smoothstep(0.0, aa, -dist);

    let vertical = clamp((half_size.y - abs(p.y)) / half_size.y, 0.0, 1.0);
    let gradient = smoothstep(0.0, 1.0, vertical);
    let alpha = fill * gradient;

    let color = vec3<f32>(1.0, 1.0, 1.0);
    return vec4<f32>(color * alpha, alpha);
}
