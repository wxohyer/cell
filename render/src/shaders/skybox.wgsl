struct CameraUniform {
    view_proj: mat4x4<f32>;
    view: mat4x4<f32>;
    camera_position: vec4<f32>;
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>;
    @location(0) ndc: vec2<f32>;
};

fn saturate(value: f32) -> f32 {
    return clamp(value, 0.0, 1.0);
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(3.0, 1.0),
    );

    let xy = positions[vertex_index];
    var out: VertexOutput;
    out.clip_position = vec4<f32>(xy, 1.0, 1.0);
    out.ndc = xy;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let inv_view = inverse(camera.view);
    let projection = camera.view_proj * inv_view;
    let inv_projection = inverse(projection);

    let clip = vec4<f32>(input.ndc, 1.0, 1.0);
    let view_dir4 = inv_projection * clip;
    let view_dir = normalize(view_dir4.xyz / view_dir4.w);
    let world_dir4 = inv_view * vec4<f32>(view_dir, 0.0);
    let dir = normalize(world_dir4.xyz);

    let horizon_color = vec3<f32>(0.38, 0.48, 0.65);
    let zenith_color = vec3<f32>(0.10, 0.15, 0.28);
    let ground_color = vec3<f32>(0.18, 0.16, 0.14);

    var color = horizon_color;
    if (dir.y >= 0.0) {
        let t = pow(saturate(dir.y), 0.35);
        color = mix(horizon_color, zenith_color, t);
    } else {
        let t = pow(saturate(-dir.y), 0.6);
        color = mix(horizon_color, ground_color, t);
    }

    return vec4<f32>(color, 1.0);
}
