// 舞台背景天空盒 + 抗锯齿工作室网格地面（含 3x3 PCF 实时软阴影 + ACES 色调映射）+ 容器线框。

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

struct StageUniform {
    floor_y: f32,
    grid_scale: f32,
    _pad0: f32,
    _pad1: f32,
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    sky_bottom: vec4<f32>,
};

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
    light_dir: vec4<f32>, // xyz = normalized dir to light
    params: vec4<f32>,    // x = texel_size, y = bias, z = strength, w = enabled
};

@group(0) @binding(0) var<uniform> cam: Camera;
@group(0) @binding(1) var<uniform> stage: StageUniform;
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

fn sample_shadow_pcf(world_pos: vec3<f32>, bias: f32) -> f32 {
    if (shadow_u.params.w < 0.5) {
        return 1.0;
    }
    let lp = shadow_u.light_view_proj * vec4<f32>(world_pos, 1.0);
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
                uv + vec2<f32>(f32(dx), f32(dy)) * texel * 2.4,
                z,
            );
        }
    }
    return mix(1.0, sum / 9.0, shadow_u.params.z);
}

struct SkyOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) vid: u32) -> SkyOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: SkyOut;
    out.pos = vec4<f32>(p[vid], 0.999999, 1.0);
    out.ndc = p[vid];
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let p_far = cam.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let world_far = p_far.xyz / max(abs(p_far.w), 1e-6);
    let dir = normalize(world_far - cam.eye.xyz);
    // 无缝暗黑影棚幕布渐变（消除硬地平线断层）
    let horiz = vec3<f32>(0.0055, 0.0085, 0.0135);
    let zenith = vec3<f32>(0.0018, 0.0030, 0.0052);
    let below = vec3<f32>(0.0022, 0.0034, 0.0056);
    var col = select(
        mix(horiz, below, smoothstep(0.0, 0.45, -dir.y)),
        mix(horiz, zenith, pow(clamp(dir.y, 0.0, 1.0), 0.62)),
        dir.y >= 0.0,
    );
    let key_glow = pow(max(dot(dir, normalize(vec3<f32>(-0.32, 0.48, 0.58))), 0.0), 5.0) * 0.010;
    let rim_glow = pow(max(dot(dir, normalize(vec3<f32>(0.55, 0.22, -0.80))), 0.0), 8.0) * 0.006;
    col += vec3<f32>(0.48, 0.64, 0.88) * key_glow + vec3<f32>(0.36, 0.50, 0.78) * rim_glow;
    return vec4<f32>(aces_filmic(col), 1.0);
}

struct FloorOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

@vertex
fn vs_floor(@builtin(vertex_index) vid: u32) -> FloorOut {
    let half_size = 18.0;
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-half_size, -half_size),
        vec2<f32>( half_size, -half_size),
        vec2<f32>( half_size,  half_size),
        vec2<f32>(-half_size, -half_size),
        vec2<f32>( half_size,  half_size),
        vec2<f32>(-half_size,  half_size),
    );
    let xz = corners[vid];
    let wp = vec3<f32>(xz.x, stage.floor_y, xz.y);
    var out: FloorOut;
    out.pos = cam.view_proj * vec4<f32>(wp, 1.0);
    out.world_pos = wp;
    return out;
}

fn grid_line(coord: vec2<f32>, scale: f32) -> f32 {
    let p = coord * scale;
    let g = abs(fract(p - 0.5) - 0.5) / max(fwidth(p), vec2<f32>(1e-4));
    let line = min(g.x, g.y);
    return 1.0 - min(line, 1.0);
}

@fragment
fn fs_floor(in: FloorOut) -> @location(0) vec4<f32> {
    let r_origin = length(in.world_pos.xz);
    let dist_cam = length(in.world_pos - cam.eye.xyz);
    // 指数雾无缝融入暗影棚幕布（完全消除地平线硬切线）
    let fog = 1.0 - smoothstep(3.2, 9.5, dist_cam);
    let radial_fade = exp(-r_origin * r_origin * 0.045);
    let fade = clamp(fog * radial_fade, 0.0, 1.0);
    let shadow = sample_shadow_pcf(in.world_pos, shadow_u.params.y * 0.75);
    let spot = exp(-r_origin * r_origin * 0.22);
    let base_col = (vec3<f32>(0.0068, 0.0098, 0.0148) + vec3<f32>(0.011, 0.015, 0.022) * spot) * shadow;
    let minor = grid_line(in.world_pos.xz, stage.grid_scale * 2.0) * 0.010;
    let major = grid_line(in.world_pos.xz, stage.grid_scale) * 0.026;
    let line_col = vec3<f32>(0.026, 0.036, 0.052) * (0.45 + 0.55 * shadow);
    let col = mix(base_col, line_col, clamp(minor + major, 0.0, 1.0) * 0.52);
    let bg = vec3<f32>(0.0042, 0.0066, 0.0106);
    return vec4<f32>(aces_filmic(mix(bg, col, fade)), 1.0);
}

struct LineIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(in: LineIn) -> LineOut {
    var out: LineOut;
    out.pos = cam.view_proj * vec4<f32>(in.pos, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    return in.color;
}
