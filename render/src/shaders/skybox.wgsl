const PI: f32 = 3.141592653589793;

struct CameraUniform {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    view_inverse: mat4x4<f32>,
    view_proj_inverse: mat4x4<f32>,
    camera_position: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) view_direction: vec3<f32>,
    @location(1) uv: vec2<f32>,
}

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

struct SkyboxParams {
    rotation: mat4x4<f32>,
    projection_center: vec4<f32>,
    projection_size: vec4<f32>,
};

@group(1) @binding(0)
var<uniform> skybox_params: SkyboxParams;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) texcoord: vec2<f32>,
}

@vertex
fn vs_skybox_mesh(input: VertexInput) -> VertexOutput {
    let rotation = mat3x3<f32>(
        camera.view_inverse[0].xyz,
        camera.view_inverse[1].xyz,
        camera.view_inverse[2].xyz,
    );
    let dome_radius = max(skybox_params.projection_size.w, 1.0);
    let local = input.position * dome_radius;
    let world_offset = rotation * local;
    let world_position = world_offset + camera.camera_position.xyz;
    let clip = camera.view_proj * vec4<f32>(world_position, 1.0);
    var out: VertexOutput;
    out.clip_position = clip;
    out.view_direction = normalize(world_offset);
    out.uv = input.texcoord;
    return out;
}

@group(2) @binding(0)
var skybox_cubemap: texture_cube<f32>;

@group(2) @binding(1)
var skybox_cubemap_sampler: sampler;

fn apply_projection(direction: vec3<f32>) -> vec3<f32> {
    let rotated = (skybox_params.rotation * vec4<f32>(direction, 0.0)).xyz;
    let shifted = rotated + skybox_params.projection_center.xyz;
    let scaled = shifted * skybox_params.projection_size.xyz;
    let length_sq = dot(scaled, scaled);
    if length_sq <= 1.0e-8 {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return scaled / sqrt(length_sq);
}

@fragment
fn fs_cubemap(input: VertexOutput) -> @location(0) vec4<f32> {
    let direction = apply_projection(normalize(input.view_direction));
    let color = textureSample(skybox_cubemap, skybox_cubemap_sampler, direction);
    return vec4<f32>(color.rgb, 1.0);
}

@group(2) @binding(2)
var skybox_equirect: texture_2d<f32>;

@group(2) @binding(3)
var skybox_equirect_sampler: sampler;

fn direction_to_equirect_uv(direction: vec3<f32>) -> vec2<f32> {
    let dir = normalize(direction);
    let u = atan2(dir.z, dir.x) / (2.0 * PI) + 0.5;
    let v = asin(clamp(dir.y, -1.0, 1.0)) / PI + 0.5;
    let wrapped_u = fract(u);
    let flipped_v = clamp(1.0 - v, 0.0, 1.0);
    return vec2<f32>(wrapped_u, flipped_v);
}

fn tonemap_reinhard(color: vec3<f32>) -> vec3<f32> {
    let peak = max(max(color.r, color.g), color.b);
    return color / (1.0 + peak);
}

@fragment
fn fs_equirectangular(input: VertexOutput) -> @location(0) vec4<f32> {
    let direction = apply_projection(normalize(input.view_direction));
    let uv = direction_to_equirect_uv(direction);
    let color = textureSample(skybox_equirect, skybox_equirect_sampler, uv);
    return vec4<f32>(tonemap_reinhard(color.rgb), 1.0);
}
