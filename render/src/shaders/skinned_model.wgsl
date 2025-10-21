const MAX_DIRECTIONAL_LIGHTS: u32 = 4u;
const MAX_POINT_LIGHTS: u32 = 16u;
const MAX_SPOT_LIGHTS: u32 = 8u;

const MATERIAL_TEXTURE_BASE_COLOR: u32 = 1u << 0u;
const MATERIAL_TEXTURE_NORMAL: u32 = 1u << 1u;
const MATERIAL_TEXTURE_METALLIC_ROUGHNESS: u32 = 1u << 2u;
const MATERIAL_TEXTURE_OCCLUSION: u32 = 1u << 3u;
const MATERIAL_TEXTURE_EMISSIVE: u32 = 1u << 4u;
const MATERIAL_TEXTURE_CLEARCOAT: u32 = 1u << 5u;
const MATERIAL_TEXTURE_CLEARCOAT_ROUGHNESS: u32 = 1u << 6u;
const MATERIAL_TEXTURE_CLEARCOAT_NORMAL: u32 = 1u << 7u;
const MATERIAL_TEXTURE_SHEEN_COLOR: u32 = 1u << 8u;
const MATERIAL_TEXTURE_SHEEN_ROUGHNESS: u32 = 1u << 9u;
const MATERIAL_TEXTURE_TRANSMISSION: u32 = 1u << 10u;

struct CameraUniform {
    view_proj: mat4x4<f32>;
    view: mat4x4<f32>;
    view_inverse: mat4x4<f32>;
    view_proj_inverse: mat4x4<f32>;
    camera_position: vec4<f32>;
};

struct AmbientLight {
    color_intensity: vec4<f32>;
    ibl: vec4<f32>;
};

struct DirectionalLight {
    direction: vec4<f32>;
    color_intensity: vec4<f32>;
};

struct PointLight {
    position: vec4<f32>;
    color_intensity: vec4<f32>;
    falloff: vec4<f32>;
};

struct SpotLight {
    position: vec4<f32>;
    direction: vec4<f32>;
    color_intensity: vec4<f32>;
    angles: vec4<f32>;
};

struct LightUniform {
    ambient: AmbientLight;
    directional: array<DirectionalLight, MAX_DIRECTIONAL_LIGHTS>;
    point: array<PointLight, MAX_POINT_LIGHTS>;
    spot: array<SpotLight, MAX_SPOT_LIGHTS>;
    counts: vec4<u32>;
};

struct MaterialUniform {
    base_color_factor: vec4<f32>;
    emissive_factor: vec4<f32>;
    surface_params: vec4<f32>;
    transmission_params: vec4<f32>;
    clearcoat_params: vec4<f32>;
    sheen_color: vec4<f32>;
    sheen_params: vec4<f32>;
    texture_flags: vec4<u32>;
};

struct RenderOptions {
    render_mode: u32;
    _padding: vec3<u32>;
};

struct ObjectUniform {
    model: mat4x4<f32>;
    normal: mat4x4<f32>;
    joint_count: u32;
    _padding: vec3<u32>;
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

@group(2) @binding(5)
var clearcoat_texture: texture_2d<f32>;

@group(2) @binding(6)
var clearcoat_roughness_texture: texture_2d<f32>;

@group(2) @binding(7)
var clearcoat_normal_texture: texture_2d<f32>;

@group(2) @binding(8)
var sheen_color_texture: texture_2d<f32>;

@group(2) @binding(9)
var sheen_roughness_texture: texture_2d<f32>;

@group(2) @binding(10)
var transmission_texture: texture_2d<f32>;

@group(3) @binding(0)
var<uniform> options: RenderOptions;

@group(4) @binding(0)
var<uniform> object: ObjectUniform;

@group(4) @binding(1)
var<storage, read> joint_matrices: array<mat4x4<f32>>;

struct VertexInput {
    @location(0) position: vec3<f32>;
    @location(1) normal: vec3<f32>;
    @location(2) uv: vec2<f32>;
    @location(3) tangent: vec4<f32>;
    @location(4) joints: vec4<u32>;
    @location(5) weights: vec4<f32>;
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>;
    @location(0) normal: vec3<f32>;
    @location(1) uv: vec2<f32>;
    @location(2) tangent: vec4<f32>;
    @location(3) world_pos: vec3<f32>;
};

fn saturate(value: f32) -> f32 {
    return clamp(value, 0.0, 1.0);
}

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    var blended_position = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    var blended_normal = vec3<f32>(0.0, 0.0, 0.0);
    var blended_tangent = vec3<f32>(0.0, 0.0, 0.0);

    for (var i: u32 = 0u; i < 4u; i = i + 1u) {
        let weight = input.weights[i];
        if (weight <= 0.0) {
            continue;
        }
        let joint_index = input.joints[i];
        if (joint_index >= object.joint_count) {
            continue;
        }
        let joint = joint_matrices[joint_index];
        blended_position = blended_position + (joint * vec4<f32>(input.position, 1.0)) * weight;
        let joint3 = mat3x3<f32>(joint[0].xyz, joint[1].xyz, joint[2].xyz);
        blended_normal = blended_normal + joint3 * input.normal * weight;
        blended_tangent = blended_tangent + joint3 * input.tangent.xyz * weight;
    }

    if (blended_position.w == 0.0) {
        blended_position = vec4<f32>(input.position, 1.0);
    }
    if (length(blended_normal) <= 1.0e-6) {
        blended_normal = input.normal;
    }
    if (length(blended_tangent) <= 1.0e-6) {
        blended_tangent = input.tangent.xyz;
    }

    let world = object.model * blended_position;
    out.clip_position = camera.view_proj * world;
    out.uv = input.uv;
    let normal_world = normalize((object.normal * vec4<f32>(normalize(blended_normal), 0.0)).xyz);
    out.normal = normal_world;
    let tangent_world = normalize((object.normal * vec4<f32>(normalize(blended_tangent), 0.0)).xyz);
    out.tangent = vec4<f32>(tangent_world, input.tangent.w);
    out.world_pos = world.xyz;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let flags = material.texture_flags.x;

    var base_sample = textureSample(base_color_texture, base_color_sampler, input.uv);
    if ((flags & MATERIAL_TEXTURE_BASE_COLOR) == 0u) {
        base_sample = vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }
    var base_color = base_sample * material.base_color_factor;

    if (material.transmission_params.z >= 0.0 && base_color.a < material.transmission_params.z) {
        discard;
    }

    let geometric_normal = normalize(input.normal);
    let tangent = normalize(input.tangent.xyz);
    let bitangent = normalize(cross(geometric_normal, tangent)) * input.tangent.w;
    let tbn = mat3x3<f32>(tangent, bitangent, geometric_normal);

    var normal = geometric_normal;
    if ((flags & MATERIAL_TEXTURE_NORMAL) != 0u) {
        let normal_sample = textureSample(normal_texture, base_color_sampler, input.uv).xyz * 2.0 - 1.0;
        let scaled = vec3<f32>(
            normal_sample.xy * material.surface_params.z,
            normal_sample.z,
        );
        normal = normalize(tbn * scaled);
    }

    var clearcoat_normal = normal;
    if ((flags & MATERIAL_TEXTURE_CLEARCOAT_NORMAL) != 0u) {
        let cc_sample = textureSample(clearcoat_normal_texture, base_color_sampler, input.uv).xyz * 2.0 - 1.0;
        let scaled = vec3<f32>(
            cc_sample.xy * material.clearcoat_params.z,
            cc_sample.z,
        );
        clearcoat_normal = normalize(tbn * scaled);
    }

    let view_dir = normalize(camera.camera_position.xyz - input.world_pos);
    if (material.transmission_params.w > 0.5 && dot(normal, view_dir) < 0.0) {
        normal = -normal;
        clearcoat_normal = -clearcoat_normal;
    }

    var metallic = material.surface_params.x;
    var roughness = clamp(material.surface_params.y, 0.04, 1.0);
    var occlusion = material.surface_params.w;
    var clearcoat_factor = clamp(material.clearcoat_params.x, 0.0, 1.0);
    var clearcoat_roughness = clamp(material.clearcoat_params.y, 0.04, 1.0);
    var sheen_color = material.sheen_color.xyz;
    var sheen_roughness = clamp(material.sheen_params.x, 0.0, 1.0);
    var transmission = clamp(material.transmission_params.x, 0.0, 1.0);

    if ((flags & MATERIAL_TEXTURE_METALLIC_ROUGHNESS) != 0u) {
        let mr_sample = textureSample(metallic_roughness_texture, base_color_sampler, input.uv);
        metallic = metallic * mr_sample.b;
        roughness = clamp(roughness * mr_sample.g, 0.04, 1.0);
    }

    if ((flags & MATERIAL_TEXTURE_OCCLUSION) != 0u) {
        occlusion = occlusion * textureSample(metallic_roughness_texture, base_color_sampler, input.uv).r;
    }

    if ((flags & MATERIAL_TEXTURE_EMISSIVE) != 0u) {
        base_color = base_color + textureSample(base_color_texture, base_color_sampler, input.uv) * material.emissive_factor;
    }

    if ((flags & MATERIAL_TEXTURE_CLEARCOAT) != 0u) {
        clearcoat_factor = clamp(clearcoat_factor * textureSample(clearcoat_texture, base_color_sampler, input.uv).r, 0.0, 1.0);
    }

    if ((flags & MATERIAL_TEXTURE_CLEARCOAT_ROUGHNESS) != 0u) {
        clearcoat_roughness = clamp(clearcoat_roughness * textureSample(clearcoat_roughness_texture, base_color_sampler, input.uv).g, 0.04, 1.0);
    }

    if ((flags & MATERIAL_TEXTURE_SHEEN_COLOR) != 0u) {
        sheen_color = sheen_color * textureSample(sheen_color_texture, base_color_sampler, input.uv).rgb;
    }

    if ((flags & MATERIAL_TEXTURE_SHEEN_ROUGHNESS) != 0u) {
        sheen_roughness = clamp(sheen_roughness * textureSample(sheen_roughness_texture, base_color_sampler, input.uv).a, 0.0, 1.0);
    }

    if ((flags & MATERIAL_TEXTURE_TRANSMISSION) != 0u) {
        transmission = clamp(transmission * textureSample(transmission_texture, base_color_sampler, input.uv).r, 0.0, 1.0);
    }

    var color = base_color;
    if (options.render_mode == 1u) {
        color = vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }

    return color;
}
