// 3D SurfaceField 光线步进液体渲染器（对齐 threejs-particle-fluids @ 26ebfd2）：
// - opaqueDistance 深度早退
// - 真实 refract() + s.g 体积分数光程 + 2 次深度重投影 + occluded() 防前景渗色
// - 24 步指数步进 SSR + 4 次二分精化 + 边缘/粗糙度置信度衰减
// - Beer-Lambert tint^(optical/atten) + 半深度内散射 + Smith GGX-Correlated 可见性项
// - 线性 HDR 输出（由 post_fx.wgsl 统一单次 ACES Filmic，消除双重色调映射）

const MAX_STEPS: i32 = 128;
const THICKNESS_STEPS: i32 = 36;
const SSR_STEPS: i32 = 24;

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
    inv_dims: vec4<f32>,   // 1/nx, 1/ny, 1/nz, reflections_enabled (>0.5 启用 SSR)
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
@group(0) @binding(6) var scene_depth_tex: texture_depth_2d;
@group(1) @binding(0) var<uniform> shadow_u: ShadowUniform;
@group(1) @binding(1) var shadow_map: texture_depth_2d;
@group(1) @binding(2) var shadow_sampler: sampler_comparison;

fn load_depth(uv: vec2<f32>) -> f32 {
    let dims = vec2<i32>(textureDimensions(scene_depth_tex));
    let p = clamp(vec2<i32>(floor(uv * vec2<f32>(dims))), vec2<i32>(0), dims - vec2<i32>(1));
    return textureLoad(scene_depth_tex, p, 0);
}

fn world_from_depth(uv: vec2<f32>, z: f32) -> vec3<f32> {
    let dims = vec2<i32>(textureDimensions(scene_depth_tex));
    let dims_f = max(vec2<f32>(dims), vec2<f32>(1.0));
    let p = clamp(vec2<i32>(floor(uv * dims_f)), vec2<i32>(0), dims - vec2<i32>(1));
    let c_uv = (vec2<f32>(p) + vec2<f32>(0.5)) / dims_f;
    let ndc = vec4<f32>(c_uv.x * 2.0 - 1.0, 1.0 - c_uv.y * 2.0, z, 1.0);
    let world = cam.inv_view_proj * ndc;
    return world.xyz / max(abs(world.w), 1e-6);
}

fn world_to_uv(world: vec3<f32>) -> vec2<f32> {
    let clip = cam.view_proj * vec4<f32>(world, 1.0);
    let inv_w = 1.0 / max(abs(clip.w), 1e-6);
    let ndc = clip.xyz * inv_w;
    return clamp(vec2<f32>(ndc.x * 0.5 + 0.5, -ndc.y * 0.5 + 0.5), vec2<f32>(0.001), vec2<f32>(0.999));
}

fn is_occluded(uv: vec2<f32>, ro: vec3<f32>, surface_t: f32) -> bool {
    let z = load_depth(uv);
    if (z >= 0.9999) {
        return false;
    }
    return length(world_from_depth(uv, z) - ro) < surface_t;
}

fn box_exit_t(origin: vec3<f32>, dir: vec3<f32>) -> f32 {
    let safe = select(dir, vec3<f32>(1e-6), abs(dir) < vec3<f32>(1e-6));
    let inv_d = 1.0 / safe;
    let a = (sf.box_min.xyz - origin) * inv_d;
    let b = (sf.box_max.xyz - origin) * inv_d;
    let hi = max(a, b);
    return min(hi.x, min(hi.y, hi.z));
}

fn v_smith_ggx_correlated(ndv: f32, ndl: f32, a2: f32) -> f32 {
    let gv = ndl * sqrt(ndv * ndv * (1.0 - a2) + a2);
    let gl = ndv * sqrt(ndl * ndl * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-5);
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

fn compute_normal(p: vec3<f32>) -> vec3<f32> {
    let e = sf.box_min.w;
    let px = sample_phi(p + vec3<f32>(e, 0.0, 0.0));
    let nx = sample_phi(p - vec3<f32>(e, 0.0, 0.0));
    let py = sample_phi(p + vec3<f32>(0.0, e, 0.0));
    let ny = sample_phi(p - vec3<f32>(0.0, e, 0.0));
    let pz = sample_phi(p + vec3<f32>(0.0, 0.0, e));
    let nz = sample_phi(p - vec3<f32>(0.0, 0.0, e));
    return normalize(vec3<f32>(px - nx, py - ny, pz - nz) + vec3<f32>(1e-7));
}

fn sample_studio_env(dir: vec3<f32>) -> vec3<f32> {
    // 对齐 Three.js RoomEnvironment * 0.45：明亮摄影棚四壁 + 宽幅柔光箱面板（让悬浮液滴与浪花晶莹剔透而非发黑）
    let top = vec3<f32>(0.30, 0.35, 0.42);
    let hor = vec3<f32>(0.36, 0.41, 0.48);
    let bot = vec3<f32>(0.10, 0.13, 0.18);
    var col = select(
        mix(hor, bot, pow(clamp(-dir.y, 0.0, 1.0), 0.70)),
        mix(hor, top, pow(clamp(dir.y, 0.0, 1.0), 0.55)),
        dir.y >= 0.0,
    );
    // 顶部宽幅主柔光箱 + 左右侧大面积补光窗 + 背光轮廓柔光板
    let ceil_box = smoothstep(0.55, 0.84, dir.y) * smoothstep(0.15, 0.70, 1.0 - abs(dir.x - 0.08));
    let left_panel = smoothstep(0.52, 0.82, -dir.x) * smoothstep(-0.08, 0.25, dir.y) * smoothstep(0.92, 0.55, dir.y);
    let right_panel = smoothstep(0.54, 0.84, dir.x) * smoothstep(-0.05, 0.28, dir.y) * smoothstep(0.90, 0.50, dir.y);
    let back_panel = smoothstep(0.58, 0.86, -dir.z) * smoothstep(0.0, 0.35, dir.y) * smoothstep(0.88, 0.45, dir.y);

    let light1 = normalize(vec3<f32>(-0.42, 0.82, 0.45));
    let light2 = normalize(vec3<f32>(0.68, 0.44, -0.52));
    let light3 = normalize(vec3<f32>(0.0, 0.25, -0.96));
    col += vec3<f32>(2.4, 2.35, 2.25) * smoothstep(0.88, 0.985, dot(dir, light1));
    col += vec3<f32>(1.25, 1.45, 1.75) * smoothstep(0.80, 0.965, dot(dir, light2));
    col += vec3<f32>(0.75, 0.92, 1.15) * smoothstep(0.78, 0.955, dot(dir, light3));
    col += vec3<f32>(1.15, 1.25, 1.40) * ceil_box;
    col += vec3<f32>(0.82, 0.92, 1.08) * left_panel;
    col += vec3<f32>(0.68, 0.78, 0.94) * right_panel;
    col += vec3<f32>(0.55, 0.68, 0.85) * back_panel;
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
    let screen_uv = in.clip_pos.xy / max(cam.viewport.xy, vec2<f32>(1.0));

    let inv_rd = 1.0 / select(rd, vec3<f32>(1e-6), abs(rd) < vec3<f32>(1e-6));
    let t0 = (sf.box_min.xyz - ro) * inv_rd;
    let t1 = (sf.box_max.xyz - ro) * inv_rd;
    let tmin_v = min(t0, t1);
    let tmax_v = max(t0, t1);
    let t_enter = max(max(tmin_v.x, max(tmin_v.y, tmin_v.z)), 0.02);
    let t_exit = min(tmax_v.x, min(tmax_v.y, tmax_v.z));

    // 1) 深度早退：限制步进终点不超过不透明几何
    let z0 = load_depth(screen_uv);
    let opaque_dist = select(1e5, length(world_from_depth(screen_uv, z0) - ro), z0 < 0.9999);
    let t_end = min(t_exit, opaque_dist);
    if (t_end <= t_enter) {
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
            if (t > prev_t) {
                var a = prev_t;
                var da = prev_d;
                var b = t;
                var db = d;
                for (var k = 0; k < 2; k++) {
                    let denom = da - db;
                    let frac = select(0.5, clamp(da / max(denom, 1e-6), 0.05, 0.95), abs(denom) > 1e-6);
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
                let final_denom = da - db;
                let final_frac = select(0.5, clamp(da / max(final_denom, 1e-6), 0.0, 1.0), abs(final_denom) > 1e-6);
                t = mix(a, b, final_frac);
            }
            hit = true;
            break;
        }
        prev_t = t;
        prev_d = d;
        t += max(0.8 * d, 0.3 * voxel);
        if (t > t_end) {
            break;
        }
    }

    if (!hit || t > t_end) {
        discard;
    }

    let hit_pos = ro + rd * t;
    let v = -rd;
    var n = compute_normal(hit_pos);
    // 掠射角法线翻正：防止粗糙体素场的背向法线导致折射失效
    n = normalize(n + v * (max(-dot(n, v), 0.0) * 1.02));
    let ndv = clamp(dot(n, v), 1e-4, 1.0);
    let rough = clamp(sf.optics.x, 0.02, 1.0);

    // 2) 真实折射光程：直接累加 s.g 体积分数
    let ior = max(sf.box_max.w, 1.01);
    let eta = 1.0 / ior;
    let refr_raw = refract(rd, n, eta);
    let transmitted = select(rd, normalize(refr_raw), length(refr_raw) > 1e-4);
    let exit_t = max(box_exit_t(hit_pos, transmitted), voxel);
    var optical = 0.0;
    var travel = voxel * 0.5;
    let step_len = voxel * 1.5;
    for (var s = 0; s < THICKNESS_STEPS; s++) {
        let sp = hit_pos + transmitted * travel;
        let samp = textureSampleLevel(field_tex, field_sampler, world_to_uvw(sp), 0.0);
        optical += clamp(samp.g, 0.0, 1.0) * step_len;
        travel += step_len;
        if (samp.r > 1.5 || travel > exit_t) {
            break;
        }
    }

    // 3) 2 次深度重投影 + occluded() 防止前景物体渗入折射
    var reach = min(clamp(opaque_dist - t, 0.0, 1.5), travel + voxel * 2.0);
    for (var k = 0; k < 2; k++) {
        let probe_uv = world_to_uv(hit_pos + transmitted * reach);
        let probe_z = load_depth(probe_uv);
        if (probe_z < 0.9999) {
            let guess = world_from_depth(probe_uv, probe_z);
            let along = dot(guess - hit_pos, transmitted);
            if (length(guess - ro) > t && along > 0.0) {
                reach = min(along, travel + voxel * 4.0);
            }
        }
    }
    let bent_uv = world_to_uv(hit_pos + transmitted * reach);
    let exit_uv = world_to_uv(hit_pos + transmitted * travel);
    let refract_uv = select(
        select(screen_uv, exit_uv, !is_occluded(exit_uv, ro, t)),
        bent_uv,
        !is_occluded(bent_uv, ro, t),
    );
    let behind = textureSampleLevel(bg_color_tex, bg_sampler, refract_uv, 0.0).rgb;

    // 4) Beer-Lambert 透射 + 半深度内散射（对齐 FluidSurfaceRenderer.ts）
    let light_dir = normalize(shadow_u.light_dir.xyz);
    let shadow = sample_shadow_pcf(hit_pos, n);
    let tint = max(sf.tint.rgb, vec3<f32>(1e-3));
    let atten = max(sf.tint.w, 1e-4);
    let depth_opt = optical / atten;
    let transmittance = pow(tint, vec3<f32>(depth_opt));
    let opacity = 1.0 - dot(transmittance, vec3<f32>(1.0 / 3.0));
    let ambient = sample_studio_env(n) * 0.25 + vec3<f32>(1.0) * (dot(n, light_dir) * 0.5 + 0.5) * 0.3;
    let scattered = ambient * pow(tint, vec3<f32>(depth_opt * 0.5)) * sf.scatter.w * opacity;
    let body = behind * transmittance + scattered;

    // 5) 反射 + 24 步指数增长 SSR + 4 次二分精化 + 边缘/粗糙度置信度衰减
    let refl_dir = reflect(rd, n);
    let env_intensity = max(sf.optics.w, 0.5);
    var reflected = sample_studio_env(refl_dir) * env_intensity;
    if (sf.inv_dims.w > 0.5) {
        var ssr_t = voxel;
        var prev_ssr = 0.0;
        var found = 0.0;
        var hit_uv = vec2<f32>(0.0);
        for (var i = 0; i < SSR_STEPS; i++) {
            let p = hit_pos + refl_dir * ssr_t;
            let clip = cam.view_proj * vec4<f32>(p, 1.0);
            if (clip.w <= 0.0) {
                break;
            }
            let uv = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, clip.y / clip.w * -0.5 + 0.5);
            if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
                break;
            }
            let sz = load_depth(uv);
            if (sz < 0.9999) {
                let scene_d = length(world_from_depth(uv, sz) - ro);
                let diff = length(p - ro) - scene_d;
                if (diff > 0.0 && diff < ssr_t * 0.35 + 0.05) {
                    var lo = prev_ssr;
                    var hi = ssr_t;
                    for (var k = 0; k < 4; k++) {
                        let mid = (lo + hi) * 0.5;
                        let q = hit_pos + refl_dir * mid;
                        let quv = world_to_uv(q);
                        let qz = load_depth(quv);
                        let behind_s = qz < 0.9999 && (length(q - ro) > length(world_from_depth(quv, qz) - ro));
                        hi = select(hi, mid, behind_s);
                        lo = select(lo, mid, !behind_s);
                    }
                    hit_uv = world_to_uv(hit_pos + refl_dir * hi);
                    found = 1.0;
                    break;
                }
            }
            prev_ssr = ssr_t;
            ssr_t *= 1.3;
        }
        let edge = clamp(min(hit_uv, vec2<f32>(1.0) - hit_uv) * 12.0, vec2<f32>(0.0), vec2<f32>(1.0));
        let conf = found * edge.x * edge.y * clamp(1.0 - rough * 2.5, 0.0, 1.0);
        reflected = mix(reflected, textureSampleLevel(bg_color_tex, bg_sampler, hit_uv, 0.0).rgb, conf);
    }

    // 6) Schlick Fresnel + Smith GGX-Correlated 镜面高光
    let f0_dielectric = pow((ior - 1.0) / (ior + 1.0), 2.0);
    let fresnel = clamp(f0_dielectric + (1.0 - f0_dielectric) * pow(1.0 - ndv, 5.0), 0.0, 1.0);
    let h = normalize(light_dir + v);
    let ndl = max(dot(n, light_dir), 0.0);
    let ndh = max(dot(n, h), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let denom = ndh * ndh * (a2 - 1.0) + 1.0;
    let d_ggx = a2 / max(3.14159265 * denom * denom, 1e-6);
    let v_term = v_smith_ggx_correlated(ndv, ndl, a2);
    let spec = min(d_ggx * v_term * ndl, 64.0) * (0.35 + 0.65 * shadow);

    let dielectric = mix(body, reflected, fresnel) + vec3<f32>(1.0) * (spec * fresnel);
    let metal_f = tint + (vec3<f32>(1.0) - tint) * pow(1.0 - ndv, 5.0);
    let metal = (reflected + vec3<f32>(spec)) * metal_f;
    let col = mix(dielectric, metal, sf.optics.y);

    let clip = cam.view_proj * vec4<f32>(hit_pos, 1.0);
    let ndc_z = clamp(clip.z / max(clip.w, 1e-6), 0.0, 1.0);

    var out: FsOut;
    out.color = vec4<f32>(col, 1.0);
    out.depth = ndc_z;
    return out;
}
