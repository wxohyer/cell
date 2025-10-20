struct CameraUniform {
    view_proj: mat4x4<f32>;
    view: mat4x4<f32>;
    camera_position: vec4<f32>;
};

struct SkyboxParams {
    top_color: vec4<f32>,
    bottom_color: vec4<f32>,
};

@group(0)
@binding(0)
var<uniform> camera: CameraUniform;

@group(1)
@binding(0)
var<uniform> params: SkyboxParams;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) direction: vec3<f32>,
};

fn compute_direction(clip: vec4<f32>) -> vec3<f32> {
    let inv_view_proj = inverse(camera.view_proj);
    let world = inv_view_proj * clip;
    let world_pos = world.xyz / world.w;
    return normalize(world_pos - camera.camera_position.xyz);
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(3.0, 1.0),
    );

    let xy = positions[vertex_index];
    let far_clip = vec4<f32>(xy, 1.0, 1.0);

    var out: VertexOutput;
    out.clip_position = vec4<f32>(xy, 0.0, 1.0);
    out.direction = compute_direction(far_clip);
    return out;
}

fn smoothstep01(t: f32) -> f32 {
    let clamped = clamp(t, 0.0, 1.0);
    return clamped * clamped * (3.0 - 2.0 * clamped);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let dir = normalize(input.direction);
    let horizon = smoothstep01(dir.y * 0.5 + 0.5);
    let color = mix(params.bottom_color.xyz, params.top_color.xyz, horizon);
    return vec4<f32>(color, 1.0);
}
