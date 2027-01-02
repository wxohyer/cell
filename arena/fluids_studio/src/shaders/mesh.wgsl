// 通用 PBR 实体网格着色器（纯净丝滑 Charlie 天鹅绒 Sheen + 2048px PCF 软阴影 + 影棚多柔光箱 IBL + 透明玻璃 + ACES）。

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

struct MeshUniform {
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    material: vec4<f32>, // x=roughness, y=metallic, z=sheen, w=double_sided
    sheen_color: vec4<f32>,
};

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> cam: Camera;
@group(0) @binding(1) var<uniform> obj: MeshUniform;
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

// Kulla & Conty 2017 Charlie Sheen 法线分布（匹配 Three.js MeshPhysicalMaterial 天鹅绒光泽）
fn d_charlie(rough: f32, ndh: f32) -> f32 {
    let r = max(rough, 0.08);
    let inv_a = 1.0 / (r * r);
    let cos2h = ndh * ndh;
    let sin2h = max(1.0 - cos2h, 0.0078125);
    return (2.0 + inv_a) * pow(sin2h, inv_a * 0.5) / (2.0 * 3.14159265);
}

fn sample_shadow_pcf(world_pos: vec3<f32>, n: vec3<f32>, double_sided: bool) -> f32 {
    if (shadow_u.params.w < 0.5) {
        return 1.0;
    }
    let ndl = max(dot(n, shadow_u.light_dir.xyz), 0.0);
    let bias = shadow_u.params.y * (1.0 + 1.8 * (1.0 - ndl)) + select(0.0, 0.0012, double_sided);
    let normal_off = select(0.004, 0.009, double_sided);
    let lp = shadow_u.light_view_proj * vec4<f32>(world_pos + n * normal_off, 1.0);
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
    let base_bot = vec3<f32>(0.015, 0.022, 0.032);
    var col = select(
        mix(base_hor, base_bot, pow(clamp(-r.y, 0.0, 1.0), 0.7)),
        mix(base_hor, base_top, pow(clamp(r.y, 0.0, 1.0), 0.55)),
        r.y >= 0.0,
    );
    let soft = mix(0.015, 0.22, rough);
    let l1 = normalize(vec3<f32>(-0.42, 0.82, 0.45));
    let l2 = normalize(vec3<f32>(0.68, 0.44, -0.52));
    let l3 = normalize(vec3<f32>(0.0, 0.28, -0.95));
    let key_box = smoothstep(0.86 - soft, 0.988, dot(r, l1));
    let fill_box = smoothstep(0.78 - soft, 0.965, dot(r, l2));
    let rim_box = smoothstep(0.80 - soft, 0.97, dot(r, l3));
    let top_strip = smoothstep(0.68 - soft, 0.92, r.y) * smoothstep(0.18, 0.82, 1.0 - abs(r.z * 0.8 + r.x * 0.35));
    col += vec3<f32>(2.9, 2.8, 2.65) * key_box;
    col += vec3<f32>(1.15, 1.38, 1.72) * fill_box;
    col += vec3<f32>(0.65, 0.78, 0.96) * rim_box;
    col += vec3<f32>(0.62, 0.72, 0.86) * top_strip;
    return col;
}

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let wp = (obj.model * vec4<f32>(in.pos, 1.0)).xyz;
    let wn = normalize((obj.model * vec4<f32>(in.normal, 0.0)).xyz);
    var out: VsOut;
    out.clip_pos = cam.view_proj * vec4<f32>(wp, 1.0);
    out.world_pos = wp;
    out.world_normal = wn;
    return out;
}

@vertex
fn vs_shadow(in: VsIn) -> @builtin(position) vec4<f32> {
    let wp = (obj.model * vec4<f32>(in.pos, 1.0)).xyz;
    return shadow_u.light_view_proj * vec4<f32>(wp, 1.0);
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    var n = normalize(in.world_normal);
    if (obj.material.w > 0.5 && !front_facing) {
        n = -n;
    }
    let v = normalize(cam.eye.xyz - in.world_pos);
    let l1 = normalize(shadow_u.light_dir.xyz);
    let l2 = normalize(vec3<f32>(0.68, 0.44, -0.52));
    let l3 = normalize(vec3<f32>(0.0, 0.35, -0.92));

    let rough = clamp(obj.material.x, 0.03, 1.0);
    let metal = clamp(obj.material.y, 0.0, 1.0);
    let sheen = clamp(obj.material.z, 0.0, 1.0);
    let double_sided = obj.material.w > 0.5;
    let shadow = sample_shadow_pcf(in.world_pos, n, double_sided);

    // 移除宏周期正弦织纹（λ ≈ 3.8cm 会在屏幕上形成明显网格/格子纹路），恢复丝滑纯正天鹅绒
    let base_rgb = obj.base_color.rgb;

    let ndv = max(dot(n, v), 0.001);
    let ndl1 = max(dot(n, l1), 0.0);
    let ndl2 = max(dot(n, l2), 0.0);
    let ndl3 = max(dot(n, l3), 0.0);

    // GGX 高光
    let h1 = normalize(l1 + v);
    let ndh1 = max(dot(n, h1), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let denom = ndh1 * ndh1 * (a2 - 1.0) + 1.0;
    let d_ggx = a2 / max(3.14159265 * denom * denom, 1e-4);
    let spec1 = min(d_ggx * ndl1 * 0.48, 4.2) * shadow;

    let f0 = mix(vec3<f32>(0.04), base_rgb, metal);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - ndv, 5.0);

    let refl = reflect(-v, n);
    let env_refl = sample_studio_ibl(refl, rough);

    // 半透明玻璃壁
    if (obj.base_color.a < 0.98) {
        let edge_f = pow(1.0 - ndv, 3.2);
        let glass_alpha = clamp(obj.base_color.a * 0.36 + edge_f * 0.14 + min(spec1 * 0.10, 0.22), 0.0, 0.26);
        let glass_col = base_rgb * 0.42 + env_refl * (0.09 + edge_f * 0.54) + vec3<f32>(spec1 * 0.65);
        return vec4<f32>(aces_filmic(glass_col), glass_alpha);
    }

    // 真实 Charlie Sheen 天鹅绒 BRDF：折峰绯红丝绒泛光 + 折谷深邃酒红暗部
    var sheen_term = vec3<f32>(0.0);
    if (sheen > 0.001) {
        let h2 = normalize(l2 + v);
        let ndh2 = max(dot(n, h2), 0.0);
        let s_r = 0.68;
        let charlie1 = d_charlie(s_r, ndh1) * ndl1 * (0.35 + 0.65 * shadow);
        let charlie2 = d_charlie(s_r, ndh2) * ndl2 * 0.45;
        let graze = pow(1.0 - ndv, 2.2) * (0.32 + 0.68 * (ndl1 * shadow + ndl3 * 0.55));
        sheen_term = sheen * obj.sheen_color.rgb * (charlie1 * 0.26 + charlie2 * 0.14 + graze * 0.55);
    }

    let hemi = mix(vec3<f32>(0.020, 0.026, 0.038), vec3<f32>(0.22, 0.27, 0.35), n.y * 0.5 + 0.5);
    let rim = pow(1.0 - ndv, 3.2) * (0.20 + 0.32 * ndl3) * vec3<f32>(0.55, 0.70, 0.90);
    // 布料褶皱谷底自然自阴影加深（高对比绒感）
    let fold_ao = select(1.0, mix(0.62, 1.0, ndl1 * 0.65 + (n.y * 0.5 + 0.5) * 0.35), sheen > 0.35);
    let key_diff = ndl1 * 1.25 * shadow;
    let diffuse = base_rgb * (1.0 - metal) * (hemi * 0.72 + key_diff + ndl2 * 0.30) * fold_ao;
    let spec = fresnel * (spec1 + env_refl * (1.0 - rough * 0.80) * (0.50 + 0.50 * shadow));

    let col = diffuse + spec + sheen_term + rim * (0.12 + 0.38 * metal);
    return vec4<f32>(aces_filmic(col), obj.base_color.a);
}
