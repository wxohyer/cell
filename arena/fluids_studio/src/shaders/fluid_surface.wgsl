// 3D SurfaceField 光线步进液体渲染器（晶莹 Beer-Lambert + RGB 色散折射 + 2048px 软阴影 + 多柔光箱 IBL + 浪尖微沫 + ACES）。

const MAX_STEPS: i32 = 128;
const THICKNESS_STEPS: i32 = 36;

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

struct FluidSurfaceUniform {
    box_min: vec4<f32>,    // xyz=origin, w=voxel_size
    box_max: vec4<f32>,    // xyz=max, w=ior (1.333)
    tint: vec4<f32>,       // rgb=absorption tint, w=attenuation_distance
    scatter: vec4<f32>,    // rgb=scatter tint, w=scatter_strength
    optics: vec4<f32>,     // x=roughness, y=metallic, z=refract_strength, w=fresnel_boost
    inv_dims: vec4<f32>,   // 1/nx, 1/ny, 1/nz, 0
};

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> cam: Camera;
@group(0) @binding(1) var<uniform> sf: FluidSurfaceUniform;
@group(0) @binding(2) var field_tex: texture_3d<f32>;
@group(0) @binding(3) var field_sampler: sampler;
@group(0) @binding(4) var bg_color_tex: texture_2d<f32>;
@group(0) @binding(5) var bg_sampler: sampler;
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
    return mix(1.0, sum / 9.0, shadow_u.params.z * 0.8);
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var box_verts = array<vec3<f32>, 36>(
        // +X
        vec3(1.0,0.0,0.0), vec3(1.0,1.0,0.0), vec3(1.0,1.0,1.0),
        vec3(1.0,0.0,0.0), vec3(1.0,1.0,1.0), vec3(1.0,0.0,1.0),
        // -X
        vec3(0.0,0.0,1.0), vec3(0.0,1.0,1.0), vec3(0.0,1.0,0.0),
        vec3(0.0,0.0,1.0), vec3(0.0,1.0,0.0), vec3(0.0,0.0,0.0),
        // +Y
        vec3(0.0,1.0,1.0), vec3(1.0,1.0,1.0), vec3(1.0,1.0,0.0),
        vec3(0.0,1.0,1.0), vec3(1.0,1.0,0.0), vec3(0.0,1.0,0.0),
        // -Y
        vec3(0.0,0.0,0.0), vec3(1.0,0.0,0.0), vec3(1.0,0.0,1.0),
        vec3(0.0,0.0,0.0), vec3(1.0,0.0,1.0), vec3(0.0,0.0,1.0),
        // +Z
        vec3(0.0,0.0,1.0), vec3(1.0,0.0,1.0), vec3(1.0,1.0,1.0),
        vec3(0.0,0.0,1.0), vec3(1.0,1.0,1.0), vec3(0.0,1.0,1.0),
        // -Z
        vec3(1.0,0.0,0.0), vec3(0.0,0.0,0.0), vec3(0.0,1.0,0.0),
        vec3(1.0,0.0,0.0), vec3(0.0,1.0,0.0), vec3(1.0,1.0,0.0),
    );
    let uvw = box_verts[vid];
    let wp = mix(sf.box_min.xyz, sf.box_max.xyz, uvw);
    var out: VsOut;
    out.clip_pos = cam.view_proj * vec4<f32>(wp, 1.0);
    out.world_pos = wp;
    return out;
}

fn world_to_uvw(p: vec3<f32>) -> vec3<f32> {
    return (p - sf.box_min.xyz) / max(sf.box_max.xyz - sf.box_min.xyz, vec3<f32>(1e-5));
}

fn sample_phi(p: vec3<f32>) -> f32 {
    let uvw = world_to_uvw(p);
    return textureSampleLevel(field_tex, field_sampler, uvw, 0.0).r * sf.box_min.w;
}

fn compute_normal_and_curvature(p: vec3<f32>) -> vec4<f32> {
    let e = sf.box_min.w;
    let c = sample_phi(p);
    let px = sample_phi(p + vec3<f32>(e, 0.0, 0.0));
    let nx = sample_phi(p - vec3<f32>(e, 0.0, 0.0));
    let py = sample_phi(p + vec3<f32>(0.0, e, 0.0));
    let ny = sample_phi(p - vec3<f32>(0.0, e, 0.0));
    let pz = sample_phi(p + vec3<f32>(0.0, 0.0, e));
    let nz = sample_phi(p - vec3<f32>(0.0, 0.0, e));
    let lap = (px + nx + py + ny + pz + nz - 6.0 * c) / max(e, 1e-5);
    let n = normalize(vec3<f32>(px - nx, py - ny, pz - nz) + vec3<f32>(1e-7));
    return vec4<f32>(n, clamp(-lap * 0.45, 0.0, 1.0));
}

fn sample_studio_env(dir: vec3<f32>) -> vec3<f32> {
    let top = vec3<f32>(0.055, 0.085, 0.130);
    let hor = vec3<f32>(0.14, 0.18, 0.24);
    let bot = vec3<f32>(0.008, 0.014, 0.024);
    var col = select(
        mix(hor, bot, pow(clamp(-dir.y, 0.0, 1.0), 0.72)),
        mix(hor, top, pow(clamp(dir.y, 0.0, 1.0), 0.50)),
        dir.y >= 0.0,
    );
    // 多柔光箱影棚反射（打造清澈水面的玻璃级高光条纹）
    let light1 = normalize(vec3<f32>(-0.42, 0.82, 0.45));
    let light2 = normalize(vec3<f32>(0.68, 0.44, -0.52));
    let light3 = normalize(vec3<f32>(0.0, 0.25, -0.96));
    let top_strip = smoothstep(0.70, 0.92, dir.y) * smoothstep(0.22, 0.86, 1.0 - abs(dir.x - 0.12));
    let side_strip = smoothstep(0.18, 0.45, dir.y) * smoothstep(0.55, 0.85, 1.0 - dir.y) * smoothstep(0.65, 0.92, abs(dir.x));
    col += vec3<f32>(3.2, 3.1, 2.95) * smoothstep(0.91, 0.988, dot(dir, light1));
    col += vec3<f32>(1.4, 1.65, 2.0) * smoothstep(0.86, 0.975, dot(dir, light2));
    col += vec3<f32>(0.65, 0.82, 1.05) * smoothstep(0.84, 0.97, dot(dir, light3));
    col += vec3<f32>(0.78, 0.88, 1.02) * top_strip;
    col += vec3<f32>(0.34, 0.42, 0.54) * side_strip;
    return col;
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_main(in: VsOut) -> FsOut {
    let ro = cam.eye.xyz;
    let rd = normalize(in.world_pos - ro);
    let inv_rd = 1.0 / select(rd, vec3<f32>(1e-6), abs(rd) < vec3<f32>(1e-6));
    let t0 = (sf.box_min.xyz - ro) * inv_rd;
    let t1 = (sf.box_max.xyz - ro) * inv_rd;
    let tmin_v = min(t0, t1);
    let tmax_v = max(t0, t1);
    let t_enter = max(max(tmin_v.x, max(tmin_v.y, tmin_v.z)), 0.02);
    let t_exit = min(tmax_v.x, min(tmax_v.y, tmax_v.z));
    if (t_enter >= t_exit) {
        discard;
    }

    let voxel = sf.box_min.w;
    var t = t_enter;
    var prev_t = t;
    var prev_d = sample_phi(ro + rd * t);
    var hit = false;

    for (var step = 0; step < MAX_STEPS; step++) {
        let d = sample_phi(ro + rd * t);
        if (d <= 0.0) {
            var a = prev_t;
            var da = prev_d;
            var b = t;
            var db = d;
            for (var k = 0; k < 2; k++) {
                let denom = db - da;
                let frac = select(0.5, clamp(-da / denom, 0.05, 0.95), abs(denom) > 1e-6);
                let m = mix(a, b, frac);
                let dm = sample_phi(ro + rd * m);
                if (dm <= 0.0) {
                    b = m;
                    db = dm;
                } else {
                    a = m;
                    da = dm;
                }
            }
            t = b;
            hit = true;
            break;
        }
        prev_t = t;
        prev_d = d;
        t += max(0.8 * d, 0.28 * voxel);
        if (t > t_exit) {
            break;
        }
    }

    if (!hit) {
        discard;
    }

    let hit_pos = ro + rd * t;
    let nc = compute_normal_and_curvature(hit_pos);
    let n = nc.xyz;
    let curv = nc.w;
    let v = -rd;
    let ndv = max(dot(n, v), 0.001);

    let ior = sf.box_max.w;
    let refr_dir = refract(rd, n, 1.0 / ior);
    let march_dir = select(rd, normalize(refr_dir), length(refr_dir) > 1e-4);
    let step_len = 1.45 * voxel;
    var optical = 0.0;
    for (var s = 1; s <= THICKNESS_STEPS; s++) {
        let sp = hit_pos + march_dir * (f32(s) * step_len);
        let uvw = world_to_uvw(sp);
        if (any(uvw < vec3<f32>(0.0)) || any(uvw > vec3<f32>(1.0))) {
            break;
        }
        let phi_s = textureSampleLevel(field_tex, field_sampler, uvw, 0.0).r;
        let inside = clamp(0.5 - phi_s * 1.2, 0.0, 1.0);
        optical += inside * step_len;
    }

    // 晶莹深邃 Beer-Lambert 光学吸收（消除发白牛奶感，厚水深邃透亮、薄水清澈透明）
    let atten = max(sf.tint.w, 0.05);
    let deep_tint = pow(clamp(sf.tint.rgb, vec3<f32>(0.005), vec3<f32>(0.995)), vec3<f32>(1.35));
    let sigma = -log(deep_tint) / atten;
    let transmittance = exp(-sigma * (optical * 1.15));

    // RGB 色散折射背景采样（让飞溅液滴呈现玻璃般折射闪烁）
    let screen_uv = in.clip_pos.xy / max(cam.viewport.xy, vec2<f32>(1.0));
    let n_view = (cam.view * vec4<f32>(n, 0.0)).xyz;
    let disp_amt = sf.optics.z * clamp(optical * 0.90 + 0.025, 0.02, 0.28);
    let uv_r = clamp(screen_uv + n_view.xy * (disp_amt * 0.94), vec2<f32>(0.002), vec2<f32>(0.998));
    let uv_g = clamp(screen_uv + n_view.xy * disp_amt, vec2<f32>(0.002), vec2<f32>(0.998));
    let uv_b = clamp(screen_uv + n_view.xy * (disp_amt * 1.06), vec2<f32>(0.002), vec2<f32>(0.998));
    let bg_col = vec3<f32>(
        textureSampleLevel(bg_color_tex, bg_sampler, uv_r, 0.0).r,
        textureSampleLevel(bg_color_tex, bg_sampler, uv_g, 0.0).g,
        textureSampleLevel(bg_color_tex, bg_sampler, uv_b, 0.0).b,
    );

    let light_dir = normalize(shadow_u.light_dir.xyz);
    let shadow = sample_shadow_pcf(hit_pos, n);
    let ndl = max(dot(n, light_dir), 0.0);
    // 适度内散射 + 强背光透射（确保水体深沉透亮而非泛白）
    let back_scatter = pow(max(dot(rd, -light_dir), 0.0), 2.8) * 0.72 + 0.28;
    let optical_depth = 1.0 - exp(-optical * (2.2 / atten));
    let body_hue = mix(deep_tint, sf.scatter.rgb, 0.22);
    let lighting = (0.16 + 0.78 * ndl * (0.30 + 0.70 * shadow)) + 0.14 * (n.y * 0.5 + 0.5);
    let scatter_col = body_hue * optical_depth * (0.18 + sf.scatter.w * 0.85 * back_scatter) * lighting;

    // 浪尖微沫与曲率闪光（低透明度、只在高曲率飞溅边缘点缀）
    let foam_mask = smoothstep(0.45, 0.92, curv) * (0.45 + 0.55 * smoothstep(0.1, 0.7, n.y)) * (0.35 + 0.65 * shadow);
    let refracted = bg_col * transmittance + scatter_col + vec3<f32>(0.82, 0.90, 0.96) * (foam_mask * 0.14);

    // 物理 Schlick Fresnel + 多柔光箱反射 + 锐利 GGX 高光
    let refl_dir = reflect(rd, n);
    let env_refl = sample_studio_env(refl_dir);
    let f0_dielectric = pow((ior - 1.0) / (ior + 1.0), 2.0);
    let metallic = sf.optics.y;
    let f0 = mix(vec3<f32>(f0_dielectric), sf.tint.rgb, metallic);
    let fresnel = clamp(
        f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - ndv, 4.8) * sf.optics.w,
        vec3<f32>(0.0),
        vec3<f32>(0.92),
    );

    let h = normalize(light_dir + v);
    let ndh = max(dot(n, h), 0.0);
    let rough = clamp(sf.optics.x, 0.025, 0.85);
    let a = rough * rough;
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let d_ggx = a2 / max(3.14159265 * denom * denom, 1e-4);
    let spec = min(d_ggx * ndl * 0.42, 4.2) * (0.35 + 0.65 * shadow);

    let col = mix(refracted, env_refl, fresnel) + vec3<f32>(1.0, 0.99, 0.96) * spec;

    let clip = cam.view_proj * vec4<f32>(hit_pos, 1.0);
    let ndc_z = clamp(clip.z / max(clip.w, 1e-6), 0.0, 1.0);

    var out: FsOut;
    out.color = vec4<f32>(aces_filmic(col), 1.0);
    out.depth = ndc_z;
    return out;
}
