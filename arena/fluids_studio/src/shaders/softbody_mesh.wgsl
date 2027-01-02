// GPU 4 粒子蒙皮变形软体网格着色器（反照率 + 法线贴图 + 粗糙度/金属度贴图 + 2048px PCF 软阴影 + 清漆次表面 + ACES）。

struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    eye: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    viewport: vec4<f32>,
};

struct SoftbodyDrawUniform {
    base_color: vec4<f32>,
    material: vec4<f32>,     // x=roughness, y=metallic, z=scale, w=clearcoat
    local_offset: vec4<f32>, // xyz = mesh 相对体素质心 COM 的偏移
    body_index: u32,
    has_maps: u32,           // bit0=normal_map, bit1=mr_map
    _pad1: u32,
    _pad2: u32,
};

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> cam: Camera;
@group(0) @binding(1) var<uniform> obj: SoftbodyDrawUniform;
@group(0) @binding(2) var<storage, read> body_centers: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> body_rotations: array<vec4<f32>>; // 3 rows per body
@group(0) @binding(4) var albedo_tex: texture_2d<f32>;
@group(0) @binding(5) var albedo_sampler: sampler;
@group(0) @binding(6) var<storage, read> particle_positions: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read> rest_offsets: array<vec4<f32>>;
@group(0) @binding(8) var normal_tex: texture_2d<f32>;
@group(0) @binding(9) var mr_tex: texture_2d<f32>;
@group(1) @binding(0) var<uniform> shadow_u: ShadowUniform;
@group(1) @binding(1) var shadow_map: texture_depth_2d;
@group(1) @binding(2) var shadow_sampler: sampler_comparison;

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

// 无切线缓冲的屏幕空间余切框架法线贴图扰动（Schüler 2013）
fn perturb_normal(n: vec3<f32>, world_pos: vec3<f32>, uv: vec2<f32>, map_n: vec3<f32>) -> vec3<f32> {
    let dp1 = dpdx(world_pos);
    let dp2 = dpdy(world_pos);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let t = dp2perp * duv1.x + dp1perp * duv2.x;
    let b = dp2perp * duv1.y + dp1perp * duv2.y;
    let invmax = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-10));
    let mn = map_n * 2.0 - 1.0;
    return normalize(t * (mn.x * invmax) + b * (mn.y * invmax) + n * max(mn.z, 0.15));
}

fn sample_shadow_pcf(world_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    if (shadow_u.params.w < 0.5) {
        return 1.0;
    }
    let ndl = max(dot(n, shadow_u.light_dir.xyz), 0.0);
    let bias = shadow_u.params.y * (1.0 + 1.8 * (1.0 - ndl));
    let lp = shadow_u.light_view_proj * vec4<f32>(world_pos + n * 0.004, 1.0);
    let ndc = lp.xyz / max(lp.w, 1e-6);
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, -ndc.y * 0.5 + 0.5);
    if (uv.x < 0.002 || uv.x > 0.998 || uv.y < 0.002 || uv.y > 0.998 || ndc.z < 0.0 || ndc.z > 1.0) {
        return 1.0;
    }
    let texel = shadow_u.params.x;
    let z = ndc.z - bias;
    var sum = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            sum += textureSampleCompareLevel(
                shadow_map,
                shadow_sampler,
                uv + vec2<f32>(f32(dx), f32(dy)) * texel * 2.3,
                z,
            );
        }
    }
    return mix(1.0, sum / 9.0, shadow_u.params.z);
}

fn sample_studio_ibl(r: vec3<f32>, rough: f32) -> vec3<f32> {
    let base_top = vec3<f32>(0.08, 0.11, 0.16);
    let base_hor = vec3<f32>(0.18, 0.22, 0.28);
    let base_bot = vec3<f32>(0.018, 0.024, 0.036);
    var col = select(
        mix(base_hor, base_bot, pow(clamp(-r.y, 0.0, 1.0), 0.7)),
        mix(base_hor, base_top, pow(clamp(r.y, 0.0, 1.0), 0.55)),
        r.y >= 0.0,
    );
    let soft = mix(0.02, 0.22, rough);
    let l1 = normalize(vec3<f32>(-0.42, 0.82, 0.45));
    let l2 = normalize(vec3<f32>(0.68, 0.44, -0.52));
    let top_strip = smoothstep(0.68 - soft, 0.92, r.y) * smoothstep(0.18, 0.82, 1.0 - abs(r.z * 0.8 + r.x * 0.35));
    col += vec3<f32>(2.6, 2.52, 2.38) * smoothstep(0.84 - soft, 0.985, dot(r, l1));
    col += vec3<f32>(1.05, 1.25, 1.55) * smoothstep(0.76 - soft, 0.96, dot(r, l2));
    col += vec3<f32>(0.55, 0.65, 0.78) * top_strip;
    return col;
}

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) influences: vec4<u32>,
    @location(4) weights: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

fn rot_mul(r0: vec3<f32>, r1: vec3<f32>, r2: vec3<f32>, v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(r0, v), dot(r1, v), dot(r2, v));
}

fn transform_softbody(pos: vec3<f32>, inf: vec4<u32>, wts: vec4<f32>) -> vec3<f32> {
    let b = obj.body_index;
    let r0 = body_rotations[b * 3u + 0u].xyz;
    let r1 = body_rotations[b * 3u + 1u].xyz;
    let r2 = body_rotations[b * 3u + 2u].xyz;
    let lp = pos * obj.material.z + obj.local_offset.xyz;
    let w_sum = wts.x + wts.y + wts.z + wts.w;
    if (w_sum < 1e-4) {
        return body_centers[b].xyz + rot_mul(r0, r1, r2, lp);
    }
    let p0 = particle_positions[inf.x].xyz + rot_mul(r0, r1, r2, lp - rest_offsets[inf.x].xyz);
    let p1 = particle_positions[inf.y].xyz + rot_mul(r0, r1, r2, lp - rest_offsets[inf.y].xyz);
    let p2 = particle_positions[inf.z].xyz + rot_mul(r0, r1, r2, lp - rest_offsets[inf.z].xyz);
    let p3 = particle_positions[inf.w].xyz + rot_mul(r0, r1, r2, lp - rest_offsets[inf.w].xyz);
    return (p0 * wts.x + p1 * wts.y + p2 * wts.z + p3 * wts.w) / w_sum;
}

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let b = obj.body_index;
    let r0 = body_rotations[b * 3u + 0u].xyz;
    let r1 = body_rotations[b * 3u + 1u].xyz;
    let r2 = body_rotations[b * 3u + 2u].xyz;
    let wp = transform_softbody(in.pos, in.influences, in.weights);
    let wn = normalize(rot_mul(r0, r1, r2, in.normal) + vec3<f32>(1e-6));
    var out: VsOut;
    out.clip_pos = cam.view_proj * vec4<f32>(wp, 1.0);
    out.world_pos = wp;
    out.world_normal = wn;
    out.uv = in.uv;
    return out;
}

@vertex
fn vs_shadow(in: VsIn) -> @builtin(position) vec4<f32> {
    let wp = transform_softbody(in.pos, in.influences, in.weights);
    return shadow_u.light_view_proj * vec4<f32>(wp, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dpdx_p = dpdx(in.world_pos);
    let dpdy_p = dpdy(in.world_pos);
    let geo_raw = cross(dpdx_p, dpdy_p);
    let geo_len = length(geo_raw);
    let base_n = normalize(in.world_normal);
    var n = base_n;
    if (geo_len > 1e-8) {
        let gn = geo_raw / geo_len;
        let aligned = select(-gn, gn, dot(gn, base_n) >= 0.0);
        n = normalize(mix(base_n, aligned, 0.28));
    }
    if ((obj.has_maps & 1u) != 0u) {
        let map_n = textureSample(normal_tex, albedo_sampler, in.uv).rgb;
        n = perturb_normal(n, in.world_pos, in.uv, map_n);
    }

    let v = normalize(cam.eye.xyz - in.world_pos);
    let l1 = normalize(shadow_u.light_dir.xyz);
    let l2 = normalize(vec3<f32>(0.68, 0.44, -0.52));
    let l3 = normalize(vec3<f32>(0.0, 0.35, -0.92));

    let tex_rgb = textureSample(albedo_tex, albedo_sampler, in.uv).rgb;
    let albedo = obj.base_color.rgb * tex_rgb;

    var rough = clamp(obj.material.x, 0.05, 1.0);
    var metal = clamp(obj.material.y, 0.0, 1.0);
    if ((obj.has_maps & 2u) != 0u) {
        let mr = textureSample(mr_tex, albedo_sampler, in.uv);
        rough = clamp(mr.g * 0.90, 0.10, 0.95);
        metal = clamp(mr.b, 0.0, 1.0);
    }
    let clearcoat = clamp(obj.material.w, 0.0, 1.0);
    let shadow = sample_shadow_pcf(in.world_pos, n);

    let ndv = max(dot(n, v), 0.001);
    let ndl1 = max(dot(n, l1), 0.0);
    let ndl2 = max(dot(n, l2), 0.0);
    let ndl3 = max(dot(n, l3), 0.0);

    let h1 = normalize(l1 + v);
    let ndh1 = max(dot(n, h1), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let denom = ndh1 * ndh1 * (a2 - 1.0) + 1.0;
    let d_ggx = a2 / max(3.14159265 * denom * denom, 1e-4);
    let spec1 = min(d_ggx * ndl1 * 0.46, 3.6) * shadow;

    let coat_spec = pow(ndh1, 150.0) * clearcoat * 1.65 * shadow * ndl1;
    let coat_fres = pow(1.0 - ndv, 4.2) * clearcoat * 0.48;

    let f0 = mix(vec3<f32>(0.04), albedo, metal);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - ndv, 5.0);

    let refl = reflect(-v, n);
    let env_refl = sample_studio_ibl(refl, rough);
    let hemi = mix(vec3<f32>(0.030, 0.038, 0.054), vec3<f32>(0.24, 0.29, 0.37), n.y * 0.5 + 0.5);
    let rim = pow(1.0 - ndv, 3.0) * (0.18 + 0.36 * ndl3) * vec3<f32>(0.62, 0.74, 0.92);
    let sss = pow(max(dot(v, -l1), 0.0), 2.5) * (0.20 * clearcoat + 0.06) * albedo;
    let diffuse = albedo * (1.0 - metal) * (hemi * 0.85 + ndl1 * 1.28 * shadow + ndl2 * 0.34);
    let spec = fresnel * (spec1 + env_refl * (1.0 - rough * 0.76)) + vec3<f32>(coat_spec) + env_refl * coat_fres * 0.38;

    return vec4<f32>(aces_filmic(diffuse + spec + sss + rim * 0.22), obj.base_color.a);
}
