// 三通道后处理：半分辨率 SSAO → 半分辨率深度引导双边滤波去噪 → 单次 ACES Filmic + FXAA + AO 合成 + 微弱暗角。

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

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(p[vid], 0.0, 1.0);
    out.uv = vec2<f32>(p[vid].x * 0.5 + 0.5, 0.5 - p[vid].y * 0.5);
    return out;
}

// --- Pass 1: 半分辨率 SSAO 计算（严格整数深度像素坐标 + 中心对齐 UV，彻底消除横纹/竖纹） ---
@group(0) @binding(0) var<uniform> cam_ao: Camera;
@group(0) @binding(1) var depth_ao: texture_depth_2d;

fn view_pos(cam: Camera, uv: vec2<f32>, z: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, z, 1.0);
    let world = cam.inv_view_proj * ndc;
    let wp = world.xyz / max(abs(world.w), 1e-6);
    return (cam.view * vec4<f32>(wp, 1.0)).xyz;
}

fn view_pos_px(cam: Camera, depth_tex: texture_depth_2d, p: vec2<i32>, dims: vec2<i32>, dims_f: vec2<f32>) -> vec4<f32> {
    let cp = clamp(p, vec2<i32>(0), dims - vec2<i32>(1));
    let z = textureLoad(depth_tex, cp, 0);
    let uv = (vec2<f32>(cp) + vec2<f32>(0.5)) / dims_f;
    return vec4<f32>(view_pos(cam, uv, z), z);
}

@fragment
fn fs_ssao(in: VsOut) -> @location(0) f32 {
    let dims = vec2<i32>(textureDimensions(depth_ao));
    let dims_f = max(vec2<f32>(dims), vec2<f32>(1.0));
    let p0_i = clamp(vec2<i32>(floor(in.uv * dims_f)), vec2<i32>(0), dims - vec2<i32>(1));
    let s0 = view_pos_px(cam_ao, depth_ao, p0_i, dims, dims_f);
    if (s0.w >= 0.9999) {
        return 1.0;
    }
    let p0 = s0.xyz;

    // 严格 ±1 整数像素步长并取深度更连续的一侧，既彻底消除横/竖条纹又防止物体边缘黑晕
    let px_r = view_pos_px(cam_ao, depth_ao, p0_i + vec2<i32>(1, 0), dims, dims_f);
    let px_l = view_pos_px(cam_ao, depth_ao, p0_i - vec2<i32>(1, 0), dims, dims_f);
    let py_d = view_pos_px(cam_ao, depth_ao, p0_i + vec2<i32>(0, 1), dims, dims_f);
    let py_u = view_pos_px(cam_ao, depth_ao, p0_i - vec2<i32>(0, 1), dims, dims_f);
    let dx = select(p0 - px_l.xyz, px_r.xyz - p0, abs(px_r.z - p0.z) <= abs(px_l.z - p0.z));
    let dy = select(p0 - py_u.xyz, py_d.xyz - p0, abs(py_d.z - p0.z) <= abs(py_u.z - p0.z));
    let n_raw = cross(dx, dy);
    let n_len = length(n_raw);
    if (n_len < 1e-7) {
        return 1.0;
    }
    let n = select(-n_raw / n_len, n_raw / n_len, n_raw.z > 0.0);

    var dirs = array<vec2<f32>, 12>(
        vec2<f32>(1.0, 0.0), vec2<f32>(0.866, 0.5), vec2<f32>(0.5, 0.866),
        vec2<f32>(0.0, 1.0), vec2<f32>(-0.5, 0.866), vec2<f32>(-0.866, 0.5),
        vec2<f32>(-1.0, 0.0), vec2<f32>(-0.866, -0.5), vec2<f32>(-0.5, -0.866),
        vec2<f32>(0.0, -1.0), vec2<f32>(0.5, -0.866), vec2<f32>(0.866, -0.5),
    );
    let px_pos = vec2<f32>(p0_i);
    let jitter = fract(sin(dot(px_pos, vec2<f32>(12.9898, 78.233))) * 43758.5453) * 6.28318;
    let c = cos(jitter);
    let s = sin(jitter);

    let radius_world = 0.15;
    let radius_px = clamp(20.0 / max(-p0.z, 0.4), 6.0, 30.0);
    var occ = 0.0;
    for (var i = 0; i < 12; i++) {
        let d = dirs[i];
        let rd = vec2<f32>(d.x * c - d.y * s, d.x * s + d.y * c);
        let frac = select(0.55, 1.0, (i & 1) == 0);
        let off_i = vec2<i32>(round(rd * (radius_px * frac)));
        if (off_i.x == 0 && off_i.y == 0) {
            continue;
        }
        let ss = view_pos_px(cam_ao, depth_ao, p0_i + off_i, dims, dims_f);
        if (ss.w >= 0.9999) {
            continue;
        }
        let diff = ss.xyz - p0;
        let dist = length(diff);
        if (dist < 1e-4 || dist > radius_world * 1.45) {
            continue;
        }
        let range_w = smoothstep(radius_world * 1.45, 0.0, dist);
        occ += max(dot(n, diff / dist) - 0.12, 0.0) * range_w;
    }
    return clamp(1.0 - (occ / 12.0) * 1.85, 0.42, 1.0);
}

// --- Pass 2: 半分辨率深度引导双边滤波去噪 ---
@group(0) @binding(0) var<uniform> cam_dn: Camera;
@group(0) @binding(1) var ao_raw_tex: texture_2d<f32>;
@group(0) @binding(2) var depth_dn: texture_depth_2d;

@fragment
fn fs_ao_denoise(in: VsOut) -> @location(0) f32 {
    let ao_dims = vec2<i32>(textureDimensions(ao_raw_tex));
    let depth_dims = vec2<i32>(textureDimensions(depth_dn));
    let depth_dims_f = max(vec2<f32>(depth_dims), vec2<f32>(1.0));
    let center_px = clamp(vec2<i32>(floor(in.uv * vec2<f32>(ao_dims))), vec2<i32>(0), ao_dims - vec2<i32>(1));
    let center_dpx = clamp(vec2<i32>(floor(in.uv * depth_dims_f)), vec2<i32>(0), depth_dims - vec2<i32>(1));
    let sc = view_pos_px(cam_dn, depth_dn, center_dpx, depth_dims, depth_dims_f);
    if (sc.w >= 0.9999) {
        return 1.0;
    }
    let p_c = sc.z;
    let inv_ao_dims = 1.0 / max(vec2<f32>(ao_dims), vec2<f32>(1.0));
    var sum = 0.0;
    var w_sum = 0.0;
    for (var dy = -2; dy <= 2; dy++) {
        for (var dx = -2; dx <= 2; dx++) {
            let sp = clamp(center_px + vec2<i32>(dx, dy), vec2<i32>(0), ao_dims - vec2<i32>(1));
            let suv = (vec2<f32>(sp) + vec2<f32>(0.5)) * inv_ao_dims;
            let sdpx = clamp(vec2<i32>(floor(suv * depth_dims_f)), vec2<i32>(0), depth_dims - vec2<i32>(1));
            let pz = view_pos_px(cam_dn, depth_dn, sdpx, depth_dims, depth_dims_f).z;
            let d_diff = abs(pz - p_c);
            let w_depth = exp(-(d_diff * d_diff) / (0.045 * 0.045));
            let w_spat = exp(-f32(dx * dx + dy * dy) / 5.5);
            let w = w_depth * w_spat;
            sum += textureLoad(ao_raw_tex, sp, 0).r * w;
            w_sum += w;
        }
    }
    return select(1.0, sum / w_sum, w_sum > 1e-5);
}

// --- Pass 3: 全分辨率单次 ACES Filmic + FXAA + 双线性上采样 AO 合成 + 微弱影棚暗角 ---
@group(0) @binding(0) var color_tex: texture_2d<f32>;
@group(0) @binding(1) var ao_smooth_tex: texture_2d<f32>;
@group(0) @binding(2) var lin_sampler: sampler;

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    let v = max(x, vec3<f32>(0.0));
    return clamp((v * (a * v + b)) / (v * (c * v + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn sample_hdr_tonemapped(uv: vec2<f32>) -> vec3<f32> {
    return aces_filmic(textureSampleLevel(color_tex, lin_sampler, uv, 0.0).rgb);
}

fn luma(rgb: vec3<f32>) -> f32 {
    return dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
}

fn sample_fxaa(uv: vec2<f32>, texel: vec2<f32>) -> vec3<f32> {
    let rgb_m = sample_hdr_tonemapped(uv);
    let rgb_nw = sample_hdr_tonemapped(uv + vec2<f32>(-1.0, -1.0) * texel);
    let rgb_ne = sample_hdr_tonemapped(uv + vec2<f32>(1.0, -1.0) * texel);
    let rgb_sw = sample_hdr_tonemapped(uv + vec2<f32>(-1.0, 1.0) * texel);
    let rgb_se = sample_hdr_tonemapped(uv + vec2<f32>(1.0, 1.0) * texel);

    let luma_m = luma(rgb_m);
    let luma_nw = luma(rgb_nw);
    let luma_ne = luma(rgb_ne);
    let luma_sw = luma(rgb_sw);
    let luma_se = luma(rgb_se);

    let luma_min = min(luma_m, min(min(luma_nw, luma_ne), min(luma_sw, luma_se)));
    let luma_max = max(luma_m, max(max(luma_nw, luma_ne), max(luma_sw, luma_se)));
    if (luma_max - luma_min < max(0.0312, luma_max * 0.125)) {
        return rgb_m;
    }

    var dir = vec2<f32>(
        -((luma_nw + luma_ne) - (luma_sw + luma_se)),
        ((luma_nw + luma_sw) - (luma_ne + luma_se)),
    );
    let dir_reduce = max((luma_nw + luma_ne + luma_sw + luma_se) * 0.03125, 0.0078125);
    let rcp_dir_min = 1.0 / (min(abs(dir.x), abs(dir.y)) + dir_reduce);
    dir = clamp(dir * rcp_dir_min, vec2<f32>(-6.0), vec2<f32>(6.0)) * texel;

    let rgb_a = 0.5 * (
        sample_hdr_tonemapped(uv + dir * (1.0 / 3.0 - 0.5)) +
        sample_hdr_tonemapped(uv + dir * (2.0 / 3.0 - 0.5))
    );
    let rgb_b = rgb_a * 0.5 + 0.25 * (
        sample_hdr_tonemapped(uv + dir * -0.5) +
        sample_hdr_tonemapped(uv + dir * 0.5)
    );
    let luma_b = luma(rgb_b);
    return select(rgb_b, rgb_a, luma_b < luma_min || luma_b > luma_max);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(color_tex));
    let texel = 1.0 / max(dims, vec2<f32>(1.0));
    let col_aa = sample_fxaa(in.uv, texel);
    let ao = textureSampleLevel(ao_smooth_tex, lin_sampler, in.uv, 0.0).r;
    let lum = luma(col_aa);
    let ao_strength = mix(1.0, 0.42, smoothstep(0.35, 0.85, lum));
    let ao_applied = mix(1.0, ao, ao_strength);
    let centered = (in.uv - vec2<f32>(0.5)) * vec2<f32>(1.05, 1.0);
    let vignette = 1.0 - smoothstep(0.45, 0.95, length(centered)) * 0.14;
    return vec4<f32>(col_aa * ao_applied * vignette, 1.0);
}
