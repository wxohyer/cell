struct CameraUniform {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    camera_position: vec4<f32>,
};

struct LightUniform {
    direction: vec4<f32>,
    color: vec4<f32>,
    ambient: vec4<f32>,
};

struct MaterialUniform {
    base_color_factor: vec4<f32>,
    metallic_roughness_normal: vec4<f32>,
    texture_flags: vec4<u32>,
};

struct RenderOptions {
    render_mode: u32,
    _padding: vec3<u32>,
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

@group(2) @binding(3)
var normal_texture: texture_2d<f32>;

@group(2) @binding(4)
var metallic_roughness_texture: texture_2d<f32>;

@group(3) @binding(0)
var<uniform> options: RenderOptions;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) world_pos: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let world = vec4<f32>(input.position, 1.0);
    out.clip_position = camera.view_proj * world;
    out.normal = input.normal;
    out.uv = input.uv;
    out.tangent = input.tangent;
    out.world_pos = input.position;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    var base_sample = textureSample(base_color_texture, base_color_sampler, input.uv);
    if (material.texture_flags.x & 1u) == 0u {
        base_sample = vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }
    let base_color = base_sample * material.base_color_factor;

    var normal = normalize(input.normal);
    if (material.texture_flags.x & 2u) != 0u {
        let tangent = normalize(input.tangent.xyz);
        let bitangent = normalize(cross(normal, tangent)) * input.tangent.w;
        let tbn = mat3x3<f32>(tangent, bitangent, normal);
        let normal_sample = textureSample(normal_texture, base_color_sampler, input.uv).xyz * 2.0 - 1.0;
        let scaled = vec3<f32>(
            normal_sample.xy * material.metallic_roughness_normal.z,
            normal_sample.z,
        );
        normal = normalize(tbn * scaled);
    }

    var metallic = material.metallic_roughness_normal.x;
    var roughness = max(material.metallic_roughness_normal.y, 0.04);
    if (material.texture_flags.x & 4u) != 0u {
        let mr_sample = textureSample(metallic_roughness_texture, base_color_sampler, input.uv);
        roughness = clamp(mr_sample.g * roughness, 0.04, 1.0);
        metallic = clamp(mr_sample.b * metallic, 0.0, 1.0);
    }

    if options.render_mode == 2u {
        return vec4<f32>(vec3<f32>(0.9, 0.9, 0.9), base_color.a);
    }

    if options.render_mode == 1u {
        return vec4<f32>(vec3<f32>(0.95, 0.95, 0.95), base_color.a);
    }

    let light_dir = normalize(-light.direction.xyz);
    let view_dir = normalize(camera.camera_position.xyz - input.world_pos);
    let half_vec = normalize(light_dir + view_dir);

    let diffuse_strength = max(dot(normal, light_dir), 0.0);
    let spec_power = mix(4.0, 128.0, clamp(1.0 - roughness, 0.0, 1.0));
    let specular_factor = pow(max(dot(normal, half_vec), 0.0), spec_power);

    let ambient = light.ambient.xyz * base_color.rgb;
    let light_color = light.color.xyz;
    let intensity = light.color.w;
    let diffuse_color = base_color.rgb * (1.0 - metallic);
    let spec_color = mix(vec3<f32>(0.04, 0.04, 0.04), base_color.rgb, metallic);

    let lighting = ambient
        + light_color * diffuse_color * diffuse_strength * intensity
        + light_color * spec_color * specular_factor * intensity;

    return vec4<f32>(lighting, base_color.a);
}
