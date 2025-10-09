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

fn sdf_rounded_rect(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - (half_size - vec2<f32>(radius, radius));
    let outside = max(q, vec2<f32>(0.0, 0.0));
    return length(outside) + min(max(q.x, q.y), 0.0) - radius;
}

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let resolution = uniforms.resolution;
    let uv = frag_coord.xy / resolution;
    let centered = uv * 2.0 - vec2<f32>(1.0, 1.0);
    let aspect = resolution.x / resolution.y;
    let p = vec2<f32>(centered.x * aspect, centered.y);

    let dist = sdf_rounded_rect(p, vec2<f32>(0.45, 0.28), 0.12);

    let half_width = 1.5 * 0.5 * 2.0 / resolution.y;
    let aa = fwidth(dist);
    let stroke_alpha = smoothstep(half_width + aa, half_width, abs(dist));

    let inner = smoothstep(0.0, -aa, dist);
    let base_color = mix(vec3<f32>(0.08, 0.08, 0.12), vec3<f32>(0.25, 0.4, 0.65), inner);

    let stroke_color = vec3<f32>(0.95, 0.9, 0.85);
    let color = mix(base_color, stroke_color, stroke_alpha);
    let final_alpha = max(inner, stroke_alpha);

    return vec4<f32>(color, final_alpha);
}
