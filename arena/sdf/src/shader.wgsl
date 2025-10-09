struct Uniforms {
    resolution: vec2<f32>,
    time: f32,
    _padding: f32,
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

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let resolution = uniforms.resolution;
    let uv = (frag_coord.xy / resolution) * 2.0 - vec2<f32>(1.0, 1.0);
    let aspect = resolution.x / resolution.y;
    let p = vec2<f32>(uv.x * aspect, uv.y);

    let c = cos(uniforms.time * 0.8);
    let s = sin(uniforms.time * 0.8);
    let rotation = mat2x2<f32>(vec2<f32>(c, s), vec2<f32>(-s, c));
    let rp = rotation * p;

    let circle = length(p) - 0.35;
    let rect = max(abs(p) - vec2<f32>(0.6, 0.25), vec2<f32>(0.0, 0.0));
    let rect_dist = length(rect) + min(max(rect.x, rect.y), 0.0) - 0.05;
    let line = abs(rp.y + 0.25) - 0.015;

    let d = min(circle, min(rect_dist, line));

    let gradient = length(uv) * 0.35;
    let base = vec3<f32>(0.08 + gradient, 0.18, 0.24 + gradient * 0.5);

    let edge_width = 1.5 / max(resolution.x, resolution.y);
    let alpha = smoothstep(0.0, edge_width, -d);

    let glow = exp(-abs(d) * 40.0);
    let color = base * (1.0 - alpha) + vec3<f32>(0.5, 0.9, 1.2) * (alpha + glow * 0.3);

    return vec4<f32>(color, 1.0);
}
