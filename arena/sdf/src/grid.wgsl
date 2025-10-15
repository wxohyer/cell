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

fn grid_dist(p: vec2<f32>, spacing: f32) -> f32 {
    let wrapped = abs(fract(p / spacing - 0.5) - 0.5) * spacing;
    return min(wrapped.x, wrapped.y);
}

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let resolution = uniforms.resolution;
    let uv = frag_coord.xy / resolution;
    let centered = uv * 2.0 - vec2<f32>(1.0, 1.0);
    let aspect = resolution.x / resolution.y;
    let p = vec2<f32>(centered.x * aspect, centered.y);

    let major_spacing = 0.2;
    let minor_spacing = 0.04;

    let minor_dist = grid_dist(p, minor_spacing);
    let major_dist = grid_dist(p, major_spacing);

    let px_scale = 2.0 / resolution.y;
    let minor_half_width = 0.5 * px_scale;
    let major_half_width = 1.0 * px_scale;

    let aa_minor = fwidth(minor_dist);
    let aa_major = fwidth(major_dist);

    let minor_alpha = smoothstep(minor_half_width + aa_minor, minor_half_width, minor_dist);
    let major_alpha = smoothstep(major_half_width + aa_major, major_half_width, major_dist);

    let background = vec3<f32>(0.07, 0.07, 0.09);
    let minor_color = vec3<f32>(0.16, 0.18, 0.22);
    let major_color = vec3<f32>(0.25, 0.28, 0.33);

    let with_minor = mix(background, minor_color, minor_alpha);
    let final_color = mix(with_minor, major_color, major_alpha);
    let alpha = max(minor_alpha, major_alpha);

    return vec4<f32>(final_color, alpha + 0.001);
}
