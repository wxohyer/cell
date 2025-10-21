const MAX_DIRECTIONAL_LIGHTS: u32 = 4u;
const MAX_POINT_LIGHTS: u32 = 16u;
const MAX_SPOT_LIGHTS: u32 = 8u;

const MAX_JOINTS: u32 = 128u;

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
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    view_inverse: mat4x4<f32>,
    view_proj_inverse: mat4x4<f32>,
    camera_position: vec4<f32>,
};

struct AmbientLight {
    color_intensity: vec4<f32>,
    ibl: vec4<f32>,
};

struct DirectionalLight {
    direction: vec4<f32>,
    color_intensity: vec4<f32>,
};

struct PointLight {
    position: vec4<f32>,
    color_intensity: vec4<f32>,
    falloff: vec4<f32>,
};

struct SpotLight {
    position: vec4<f32>,
    direction: vec4<f32>,
    color_intensity: vec4<f32>,
    angles: vec4<f32>,
};

struct LightUniform {
    ambient: AmbientLight,
    directional: array<DirectionalLight, MAX_DIRECTIONAL_LIGHTS>,
    point: array<PointLight, MAX_POINT_LIGHTS>,
    spot: array<SpotLight, MAX_SPOT_LIGHTS>,
    counts: vec4<u32>,
};

struct MaterialUniform {
    base_color_factor: vec4<f32>,
    emissive_factor: vec4<f32>,
    surface_params: vec4<f32>,
    transmission_params: vec4<f32>,
    clearcoat_params: vec4<f32>,
    sheen_color: vec4<f32>,
    sheen_params: vec4<f32>,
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

struct PrimitiveUniform {
    model: mat4x4<f32>;
    normal: mat4x4<f32>;
    joint_count: u32;
    _padding: vec3<u32>;
};

@group(4) @binding(0)
var<uniform> primitive: PrimitiveUniform;

@group(4) @binding(1)
var<uniform> joint_matrices: array<mat4x4<f32>, MAX_JOINTS>;

@group(3) @binding(0)
var<uniform> options: RenderOptions;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tangent: vec4<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) world_pos: vec3<f32>,
};

fn saturate(value: f32) -> f32 {
    return clamp(value, 0.0, 1.0);
}

fn skin_vertex(position: vec4<f32>, joints: vec4<u32>, weights: vec4<f32>) -> vec4<f32> {
    if (primitive.joint_count == 0u) {
        return position;
    }

    var skinned: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    var weight_sum: f32 = 0.0;

    if (weights.x > 0.0 && joints.x < primitive.joint_count) {
        skinned = skinned + (joint_matrices[joints.x] * position) * weights.x;
        weight_sum = weight_sum + weights.x;
    }
    if (weights.y > 0.0 && joints.y < primitive.joint_count) {
        skinned = skinned + (joint_matrices[joints.y] * position) * weights.y;
        weight_sum = weight_sum + weights.y;
    }
    if (weights.z > 0.0 && joints.z < primitive.joint_count) {
        skinned = skinned + (joint_matrices[joints.z] * position) * weights.z;
        weight_sum = weight_sum + weights.z;
    }
    if (weights.w > 0.0 && joints.w < primitive.joint_count) {
        skinned = skinned + (joint_matrices[joints.w] * position) * weights.w;
        weight_sum = weight_sum + weights.w;
    }

    if (weight_sum <= 0.0) {
        return position;
    }

    return skinned;
}

fn skin_direction(direction: vec3<f32>, joints: vec4<u32>, weights: vec4<f32>) -> vec3<f32> {
    if (primitive.joint_count == 0u) {
        return direction;
    }

    let dir4 = vec4<f32>(direction, 0.0);
    var skinned: vec3<f32> = vec3<f32>(0.0, 0.0, 0.0);
    var weight_sum: f32 = 0.0;

    if (weights.x > 0.0 && joints.x < primitive.joint_count) {
        skinned = skinned + (joint_matrices[joints.x] * dir4).xyz * weights.x;
        weight_sum = weight_sum + weights.x;
    }
    if (weights.y > 0.0 && joints.y < primitive.joint_count) {
        skinned = skinned + (joint_matrices[joints.y] * dir4).xyz * weights.y;
        weight_sum = weight_sum + weights.y;
    }
    if (weights.z > 0.0 && joints.z < primitive.joint_count) {
        skinned = skinned + (joint_matrices[joints.z] * dir4).xyz * weights.z;
        weight_sum = weight_sum + weights.z;
    }
    if (weights.w > 0.0 && joints.w < primitive.joint_count) {
        skinned = skinned + (joint_matrices[joints.w] * dir4).xyz * weights.w;
        weight_sum = weight_sum + weights.w;
    }

    if (weight_sum <= 0.0) {
        return direction;
    }

    return skinned;
}

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let local_position = vec4<f32>(input.position, 1.0);
    let skinned_position = skin_vertex(local_position, input.joints, input.weights);
    let world_position = primitive.model * skinned_position;

    let normal_matrix = mat3x3<f32>(
        primitive.normal[0].xyz,
        primitive.normal[1].xyz,
        primitive.normal[2].xyz,
    );

    let skinned_normal = skin_direction(input.normal, input.joints, input.weights);
    let world_normal = normalize(normal_matrix * skinned_normal);

    let skinned_tangent = skin_direction(input.tangent.xyz, input.joints, input.weights);
    let world_tangent = normalize(normal_matrix * skinned_tangent);

    out.clip_position = camera.view_proj * world_position;
    out.normal = world_normal;
    out.uv = input.uv;
    out.tangent = vec4<f32>(world_tangent, input.tangent.w);
    out.world_pos = world_position.xyz;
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
        roughness = clamp(mr_sample.g * roughness, 0.04, 1.0);
        metallic = clamp(mr_sample.b * metallic, 0.0, 1.0);
        if ((flags & MATERIAL_TEXTURE_OCCLUSION) != 0u) {
            occlusion = mix(1.0, mr_sample.r, occlusion);
        }
    }

    if ((flags & MATERIAL_TEXTURE_CLEARCOAT) != 0u) {
        let cc_sample = textureSample(clearcoat_texture, base_color_sampler, input.uv);
        clearcoat_factor = clamp(clearcoat_factor * cc_sample.r, 0.0, 1.0);
    }

    if ((flags & MATERIAL_TEXTURE_CLEARCOAT_ROUGHNESS) != 0u) {
        let cc_sample = textureSample(clearcoat_roughness_texture, base_color_sampler, input.uv);
        clearcoat_roughness = clamp(clearcoat_roughness * cc_sample.g, 0.04, 1.0);
    }

    if ((flags & MATERIAL_TEXTURE_SHEEN_COLOR) != 0u) {
        let sheen_sample = textureSample(sheen_color_texture, base_color_sampler, input.uv);
        sheen_color = sheen_color * sheen_sample.xyz;
    }

    if ((flags & MATERIAL_TEXTURE_SHEEN_ROUGHNESS) != 0u) {
        let sheen_sample = textureSample(sheen_roughness_texture, base_color_sampler, input.uv);
        let sheen_tex = select(sheen_sample.r, sheen_sample.a, sheen_sample.a > 0.0);
        sheen_roughness = clamp(sheen_roughness * sheen_tex, 0.0, 1.0);
    }

    if ((flags & MATERIAL_TEXTURE_TRANSMISSION) != 0u) {
        let transmission_sample = textureSample(transmission_texture, base_color_sampler, input.uv);
        transmission = clamp(transmission * transmission_sample.r, 0.0, 1.0);
    }

    if options.render_mode == 2u {
        return vec4<f32>(vec3<f32>(0.9, 0.9, 0.9), base_color.a);
    }

    if options.render_mode == 1u {
        return vec4<f32>(vec3<f32>(0.95, 0.95, 0.95), base_color.a);
    }

    let diffuse_color = base_color.rgb * (1.0 - metallic);
    let specular_color = mix(vec3<f32>(0.04, 0.04, 0.04), base_color.rgb, metallic);
    let ambient_light = light.ambient.color_intensity.xyz * light.ambient.color_intensity.w;
    var ambient = ambient_light * base_color.rgb * occlusion;

    var diffuse = vec3<f32>(0.0, 0.0, 0.0);
    var specular = vec3<f32>(0.0, 0.0, 0.0);
    let shininess = mix(4.0, 128.0, saturate(1.0 - roughness));
    let clearcoat_shininess = mix(32.0, 256.0, saturate(1.0 - clearcoat_roughness));
    let sheen_exponent = mix(16.0, 2.0, saturate(sheen_roughness));
    let has_clearcoat = clearcoat_factor > 0.0001;
    let has_sheen = max(max(sheen_color.x, sheen_color.y), sheen_color.z) > 0.0001;
    var clearcoat_specular = vec3<f32>(0.0, 0.0, 0.0);
    var sheen_contrib = vec3<f32>(0.0, 0.0, 0.0);

    for (var i: u32 = 0u; i < light.counts.x; i = i + 1u) {
        let dir_light = light.directional[i];
        let light_dir = normalize(-dir_light.direction.xyz);
        let half_vec = normalize(light_dir + view_dir);
        let diff_strength = max(dot(normal, light_dir), 0.0);
        let spec_strength = pow(max(dot(normal, half_vec), 0.0), shininess);
        let light_color = dir_light.color_intensity.xyz * dir_light.color_intensity.w;
        diffuse = diffuse + light_color * diff_strength;
        specular = specular + light_color * spec_strength;
        if (has_clearcoat) {
            let cc_spec_strength = pow(max(dot(clearcoat_normal, half_vec), 0.0), clearcoat_shininess);
            clearcoat_specular = clearcoat_specular + light_color * cc_spec_strength * clearcoat_factor;
        }
        if (has_sheen) {
            let sheen_amount = pow(1.0 - diff_strength, sheen_exponent);
            sheen_contrib = sheen_contrib + light_color * sheen_color * sheen_amount;
        }
    }

    for (var i: u32 = 0u; i < light.counts.y; i = i + 1u) {
        let point_light = light.point[i];
        let to_light = point_light.position.xyz - input.world_pos;
        let distance = length(to_light);
        let dir = normalize(to_light);
        let half_vec = normalize(dir + view_dir);
        let diff_strength = max(dot(normal, dir), 0.0);
        let spec_strength = pow(max(dot(normal, half_vec), 0.0), shininess);
        let inv_range = point_light.falloff.y;
        let distance_ratio = saturate(distance * inv_range);
        let smooth_factor = (1.0 - distance_ratio * distance_ratio);
        let attenuation = smooth_factor * smooth_factor / max(distance * distance + 1.0, 1.0);
        let light_color = point_light.color_intensity.xyz * point_light.color_intensity.w;
        diffuse = diffuse + light_color * diff_strength * attenuation;
        specular = specular + light_color * spec_strength * attenuation;
        if (has_clearcoat) {
            let cc_spec_strength = pow(max(dot(clearcoat_normal, half_vec), 0.0), clearcoat_shininess);
            clearcoat_specular = clearcoat_specular + light_color * cc_spec_strength * clearcoat_factor * attenuation;
        }
        if (has_sheen) {
            let sheen_amount = pow(1.0 - diff_strength, sheen_exponent);
            sheen_contrib = sheen_contrib + light_color * sheen_color * sheen_amount * attenuation;
        }
    }

    for (var i: u32 = 0u; i < light.counts.z; i = i + 1u) {
        let spot_light = light.spot[i];
        let to_light = spot_light.position.xyz - input.world_pos;
        let distance = length(to_light);
        let dir = normalize(to_light);
        let half_vec = normalize(dir + view_dir);
        let diff_strength = max(dot(normal, dir), 0.0);
        let spec_strength = pow(max(dot(normal, half_vec), 0.0), shininess);

        let light_forward = normalize(spot_light.direction.xyz);
        let light_to_fragment = normalize(input.world_pos - spot_light.position.xyz);
        let cos_angle = dot(light_forward, light_to_fragment);
        let inner = spot_light.angles.x;
        let outer = spot_light.angles.y;
        let cone = saturate((cos_angle - outer) / max(inner - outer, 0.001));
        let inv_range = spot_light.angles.w;
        let distance_ratio = saturate(distance * inv_range);
        let range_term = (1.0 - distance_ratio * distance_ratio);
        let attenuation = cone * cone * range_term * range_term / max(distance * distance + 1.0, 1.0);

        let light_color = spot_light.color_intensity.xyz * spot_light.color_intensity.w;
        diffuse = diffuse + light_color * diff_strength * attenuation;
        specular = specular + light_color * spec_strength * attenuation;
        if (has_clearcoat) {
            let cc_spec_strength = pow(max(dot(clearcoat_normal, half_vec), 0.0), clearcoat_shininess);
            clearcoat_specular = clearcoat_specular + light_color * cc_spec_strength * clearcoat_factor * attenuation;
        }
        if (has_sheen) {
            let sheen_amount = pow(1.0 - diff_strength, sheen_exponent);
            sheen_contrib = sheen_contrib + light_color * sheen_color * sheen_amount * attenuation;
        }
    }

    let diffuse_component = (ambient + diffuse * diffuse_color + sheen_contrib) * (1.0 - transmission);
    let specular_component = specular * specular_color + clearcoat_specular;
    let transmitted_component = base_color.rgb * transmission;
    let emissive = material.emissive_factor.xyz;
    let lighting = diffuse_component + specular_component + transmitted_component + emissive;

    return vec4<f32>(lighting, base_color.a);
}
