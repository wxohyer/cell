struct CameraUniform {
    view_proj: mat4x4<f32>;
    view: mat4x4<f32>;
    view_inverse: mat4x4<f32>;
    view_proj_inverse: mat4x4<f32>;
    camera_position: vec4<f32>;
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>;
    @location(0) ndc: vec2<f32>;
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

@group(1) @binding(0)
var panorama_sampler: sampler;

@group(1) @binding(1)
var panorama_texture: texture_2d<f32>;

fn compute_direction(ndc_xy: vec2<f32>) -> vec3<f32> {
    let clip = vec4<f32>(ndc_xy, 1.0, 1.0);
    let world = camera.view_proj_inverse * clip;
    let world_pos = world.xyz / world.w;
    return normalize(world_pos - camera.camera_position.xyz);
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    var output: VertexOutput;
    let pos = positions[vertex_index];
    output.position = vec4<f32>(pos, 1.0, 1.0);
    output.ndc = pos;
    return output;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let dir = compute_direction(in.ndc);
    let dir_n = normalize(dir);
    let pi = 3.14159265359;
    let two_pi = 6.28318530718;
    let u = fract(0.5 + atan2(dir_n.z, dir_n.x) / two_pi);
    let v = 0.5 - asin(clamp(dir_n.y, -1.0, 1.0)) / pi;
    let sample_uv = vec2<f32>(u, clamp(v, 0.0, 1.0));
    let color = textureSample(panorama_texture, panorama_sampler, sample_uv);
    return vec4<f32>(color.rgb, 1.0);
}
