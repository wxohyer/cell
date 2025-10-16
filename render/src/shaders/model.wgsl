struct CameraUniform {
    view_proj: mat4x4<f32>;
};

struct LightUniform {
    direction: vec4<f32>;
    color: vec4<f32>;
    ambient: vec4<f32>;
};

struct MaterialUniform {
    base_color_factor: vec4<f32>;
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

@group(1) @binding(0)
var<uniform> light: LightUniform;

@group(2) @binding(0)
var<uniform> material: MaterialUniform;

@group(2) @binding(1)
var base_color_texture: texture_2d<f32>;

@group(2) @binding(2)
var base_color_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>;
    @location(1) normal: vec3<f32>;
    @location(2) uv: vec2<f32>;
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>;
    @location(0) normal: vec3<f32>;
    @location(1) uv: vec2<f32>;
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let world = vec4<f32>(input.position, 1.0);
    out.clip_position = camera.view_proj * world;
    out.normal = input.normal;
    out.uv = input.uv;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let base_sample = textureSample(base_color_texture, base_color_sampler, input.uv);
    let base_color = base_sample * material.base_color_factor;

    let n = normalize(input.normal);
    let light_dir = normalize(-light.direction.xyz);
    let diffuse = max(dot(n, light_dir), 0.0);
    let ambient = light.ambient.xyz;
    let light_color = light.color.xyz;
    let intensity = light.color.w;

    let lighting = ambient + light_color * diffuse * intensity;
    let color = base_color.rgb * lighting;

    return vec4<f32>(color, base_color.a);
}
