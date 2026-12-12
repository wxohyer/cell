// Shared WGSL structs, specialization overrides, and bind group declarations.

const PI: f32 = 3.141592653589793;
const TWO_PI: f32 = 6.283185307179586;
const INV_PI: f32 = 0.3183098861837907;
const INV_TWO_PI: f32 = 0.15915494309189535;
const EPSILON: f32 = 1e-6;
const MIN_INCIDENT_COS: f32 = 1e-4;
const LIGHT_FAR_DIST: f32 = 1e30;
const SINGULAR_EVENT_SCALE: f32 = 1e6;

override FEAT_CLEARCOAT: bool = true;
override FEAT_SHEEN: bool = true;
override FEAT_TRANSMISSION: bool = true;
override FEAT_VOLUME: bool = true;
override FEAT_SUBSURFACE: bool = true;
override FEAT_ANISOTROPY: bool = true;
override FEAT_ALPHA: bool = true;

struct TraceParams {
    cam_pos_ortho: vec4<f32>,
    cam_right_near: vec4<f32>,
    cam_up_far: vec4<f32>,
    cam_forward_clamp_dir: vec4<f32>,
    dims_tile: vec4<u32>,
    bounces: vec4<u32>,
    sampling_flags: vec4<u32>,
    env_and_clamp: vec4<f32>,
    env_cdf_info: vec4<u32>,
    light_offsets: vec4<u32>,
    light_tree_info: vec4<u32>,
    light_weights: vec4<f32>,
    shadow_catcher: vec4<f32>,
    dome_params: vec4<f32>,
    dome_center: vec4<f32>,
    pad: vec4<u32>,
}

struct GpuBvhNode {
    aabb_min: vec3<f32>,
    left_first: u32,
    aabb_max: vec3<f32>,
    count: u32,
}

struct HitRecord {
    hit: bool,
    t: f32,
    bary: vec2<f32>,
    inst_idx: u32,
    tri_idx: u32,
    mat_idx: u32,
    front_face: bool,
    pos: vec3<f32>,
    geom_normal: vec3<f32>,
    is_catcher: bool,
    stochastic_blend: bool,
}

struct SurfaceRecord {
    color: vec3<f32>,
    opacity: f32,
    metallic: f32,
    roughness: f32,
    diffuse_roughness: f32,
    ior: f32,
    eta: f32,
    f0: f32,
    matched_ior: bool,
    transmission: f32,
    thin_walled: bool,
    emissive: vec3<f32>,
    specular_color: vec3<f32>,
    specular_weight: f32,
    clearcoat: f32,
    clearcoat_roughness: f32,
    clearcoat_ior: f32,
    clearcoat_tint: vec3<f32>,
    sheen: f32,
    sheen_roughness: f32,
    sheen_color: vec3<f32>,
    anisotropy: f32,
    sss_weight: f32,
    has_volume: bool,
    has_subsurface: bool,
    unlit: bool,
    double_sided: bool,
    front_face: bool,
    face_normal: vec3<f32>,
    normal: vec3<f32>,
    normal_basis: mat3x3<f32>,
    normal_inv_basis: mat3x3<f32>,
    clearcoat_normal: vec3<f32>,
    clearcoat_basis: mat3x3<f32>,
    clearcoat_inv_basis: mat3x3<f32>,
}

struct ScatterRecord {
    color: vec3<f32>,
    pdf: f32,
    direction: vec3<f32>,
    is_transmissive: bool,
    is_diffuse: bool,
}

struct MediumProperties {
    is_active: bool,
    extinction: vec3<f32>,
    scatter_albedo: vec3<f32>,
    anisotropy: f32,
}

struct LightSample {
    valid: bool,
    direction: vec3<f32>,
    dist: f32,
    radiance: vec3<f32>,
    pdf: f32,
    is_delta: bool,
}

@group(0) @binding(0) var<uniform> params: TraceParams;
@group(0) @binding(1) var<storage, read> scene_bvh: array<GpuBvhNode>;
@group(0) @binding(2) var<storage, read> scene_geo: array<vec4<u32>>;
@group(0) @binding(3) var<storage, read> scene_mat_light: array<vec4<u32>>;
@group(0) @binding(4) var atlas_tex: texture_2d_array<f32>;
@group(0) @binding(5) var env_tex: texture_2d<f32>;
@group(0) @binding(6) var env_cdf_tex: texture_2d<f32>;
@group(0) @binding(7) var turquin_lut: texture_3d<f32>;
@group(0) @binding(8) var blue_noise_tex: texture_2d<f32>;
@group(0) @binding(9) var lut_sampler: sampler;
@group(0) @binding(10) var output_target: texture_storage_2d_array<r32float, read_write>;
@group(0) @binding(11) var sample_count_target: texture_storage_2d<r32uint, read_write>;

fn build_orthonormal_basis(n: vec3<f32>) -> mat3x3<f32> {
    let helper = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.5);
    let b = normalize(cross(n, helper));
    let t = normalize(cross(b, n));
    return mat3x3<f32>(t, b, n);
}

fn luminance_rgb(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn ior_to_f0(ior: f32) -> f32 {
    if ior == 0.0 {
        return 0.0;
    }
    let r = (ior - 1.0) / (ior + 1.0);
    return r * r;
}

fn schlick_fresnel_scalar(cos_theta: f32, f0: f32) -> f32 {
    let m = clamp(1.0 - cos_theta, 0.0, 1.0);
    let m2 = m * m;
    return f0 + (1.0 - f0) * m2 * m2 * m;
}

fn schlick_fresnel_vec(cos_theta: f32, f0: vec3<f32>, f90: vec3<f32>) -> vec3<f32> {
    let m = clamp(1.0 - cos_theta, 0.0, 1.0);
    let m2 = m * m;
    return f0 + (f90 - f0) * m2 * m2 * m;
}

fn dielectric_fresnel_exact(cos_theta_i: f32, eta: f32) -> f32 {
    // `eta` = incident_ior / transmitted_ior.
    let c = clamp(abs(cos_theta_i), 0.0, 1.0);
    let sin_t2 = eta * eta * max(0.0, 1.0 - c * c);
    if sin_t2 >= 1.0 {
        return 1.0;
    }
    let cos_t = sqrt(max(0.0, 1.0 - sin_t2));
    let r_parl = (cos_t - eta * c) / max(cos_t + eta * c, 1e-7);
    let r_perp = (eta * cos_t - c) / max(eta * cos_t + c, 1e-7);
    return 0.5 * (r_parl * r_parl + r_perp * r_perp);
}

fn mis_power_heuristic(a: f32, b: f32) -> f32 {
    if a <= 0.0 {
        return 0.0;
    }
    if a >= b {
        let r = b / a;
        return 1.0 / (1.0 + r * r);
    }
    let r = a / b;
    return (r * r) / (1.0 + r * r);
}

fn clamp_path_contribution(contrib: vec3<f32>, path_depth: u32) -> vec3<f32> {
    // Visible sources (0) and light after a single scatter (1) are direct.
    // NEE counts its shadow segment so it agrees with a BSDF hit on that light.
    let raw_limit = select(params.env_and_clamp.w, params.cam_forward_clamp_dir.w, path_depth <= 1u);
    if raw_limit <= 0.0 {
        return contrib;
    }
    let limit = raw_limit * 3.0;
    let sum = abs(contrib.x) + abs(contrib.y) + abs(contrib.z);
    if sum > limit {
        return contrib * (limit / sum);
    }
    return contrib;
}

// Ray Tracing Gems Ch. 6 self-intersection offset.
fn offset_ray_origin(point: vec3<f32>, direction: vec3<f32>, geom_normal: vec3<f32>) -> vec3<f32> {
    let n = normalize(select(-geom_normal, geom_normal, dot(direction, geom_normal) >= 0.0));
    let int_offset = vec3<i32>(256.0 * n);
    let p_bits = bitcast<vec3<i32>>(point);
    let signed_off = select(int_offset, -int_offset, point < vec3<f32>(0.0));
    let offset_p = bitcast<vec3<f32>>(p_bits + signed_off);
    return select(offset_p, point + (1.0 / 65536.0) * n, abs(point) < vec3<f32>(1.0 / 32.0));
}
