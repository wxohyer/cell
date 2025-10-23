struct CameraUniform {
    view_proj : mat4x4<f32>;
    view : mat4x4<f32>;
    view_inverse : mat4x4<f32>;
    view_proj_inverse : mat4x4<f32>;
    camera_position : vec4<f32>;
};

@group(0) @binding(0)
var<uniform> camera : CameraUniform;

struct VertexOutput {
    @builtin(position) position : vec4<f32>;
    @location(0) direction : vec3<f32>;
};

const FULLSCREEN_POSITIONS : array<vec2<f32>, 3> = array<vec2<f32>, 3>(
    vec2<f32>(-1.0, -3.0),
    vec2<f32>(3.0, 1.0),
    vec2<f32>(-1.0, 1.0),
);

@vertex
fn vs_main(@builtin(vertex_index) vertex_index : u32) -> VertexOutput {
    let clip = vec4<f32>(FULLSCREEN_POSITIONS[vertex_index], 1.0, 1.0);
    let world = camera.view_proj_inverse * clip;
    let world_pos = world.xyz / world.w;
    let view_dir = normalize(world_pos - camera.camera_position.xyz);

    var out : VertexOutput;
    out.position = vec4<f32>(FULLSCREEN_POSITIONS[vertex_index], 0.0, 1.0);
    out.direction = view_dir;
    return out;
}

@group(1) @binding(0)
var pano_sampler : sampler;

@group(1) @binding(1)
var pano_texture : texture_2d<f32>;

const PI : f32 = 3.14159265358979323846;

fn direction_to_equirect(dir : vec3<f32>) -> vec2<f32> {
    let d = normalize(dir);
    let phi = atan2(d.z, d.x);
    let theta = acos(clamp(d.y, -1.0, 1.0));
    let u = (phi / (2.0 * PI)) + 0.5;
    let v = theta / PI;
    return vec2<f32>(u, v);
}

@fragment
fn fs_main(input : VertexOutput) -> @location(0) vec4<f32> {
    let uv = direction_to_equirect(input.direction);
    let color = textureSampleLevel(pano_texture, pano_sampler, uv, 0.0);
    return vec4<f32>(color.rgb, 1.0);
}
