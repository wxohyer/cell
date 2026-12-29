// Backdrop Blur & Liquid Glass shader (Phase 3).
// Reads the exact physical sub-rect cropped from the main UI target into a Dual Kawase pyramid.
// Uses uniform-control-flow derivatives and textureSampleLevel for Desktop / WebGPU / WebGL2 parity.

struct ScreenUniform {
    size: vec2<f32>,
    output_encoding: vec2<f32>,
    translation: vec2<f32>,
    _padding: vec2<f32>,
};

struct BackdropUniform {
    // (crop_origin_x_px, crop_origin_y_px, src_tex_width_px, src_tex_height_px)
    crop_rect_px: vec4<f32>,
    // (quality_tier: 0=Full, 1=Fast, 2=Minimal; max_blur_px; dpr; reserved)
    params: vec4<f32>,
    // (valid_max_u, valid_max_v, 0, 0) matching the copied sub-rect inside backdrop_src
    uv_bounds: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> screen: ScreenUniform;

@group(0) @binding(1)
var effect_params_texture: texture_2d<f32>;

@group(1) @binding(0)
var<uniform> u_bd: BackdropUniform;

@group(1) @binding(1)
var linear_sampler: sampler;

@group(1) @binding(2)
var backdrop_src: texture_2d<f32>;

@group(1) @binding(3)
var backdrop_mip1: texture_2d<f32>;

@group(1) @binding(4)
var backdrop_mip2: texture_2d<f32>;

@group(1) @binding(5)
var backdrop_mip3: texture_2d<f32>;

struct UiVertexClip {
    min_pos: vec2<f32>,
    max_pos: vec2<f32>,
    radius: f32,
    _pad: u32,
};

@group(2) @binding(0)
var<storage, read> vertex_clips: array<UiVertexClip>;

@group(2) @binding(1)
var<storage, read> vertex_data: array<vec4<f32>>;

struct VSIn {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color_rgba8: u32,
    @location(3) mode: f32,
    @location(4) depth: f32,
    @location(5) data_idx: u32,
    @location(6) clip_idx: u32,
    @location(7) transform_id: u32,
};

struct VSOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) mode: f32,
    @location(3) clip_min: vec2<f32>,
    @location(4) clip_max: vec2<f32>,
    @location(5) data: vec4<f32>,
    @location(6) screen_pos: vec2<f32>,
    @location(7) clip_radius: f32,
};

fn bd_srgb_to_linear(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = pow(max((encoded + 0.055) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    return select(high, low, encoded <= vec3<f32>(0.04045));
}

@vertex
fn vs_main(input: VSIn) -> VSOut {
    let clip = vertex_clips[input.clip_idx];
    let raw_color = unpack4x8unorm(input.color_rgba8);
    let position = input.position + screen.translation;
    let ndc = vec2<f32>(
        (position.x / screen.size.x) * 2.0 - 1.0,
        1.0 - (position.y / screen.size.y) * 2.0,
    );
    var out: VSOut;
    out.position = vec4<f32>(ndc, input.depth, 1.0);
    out.color = vec4<f32>(bd_srgb_to_linear(raw_color.rgb), raw_color.a);
    out.uv = input.uv;
    out.mode = input.mode;
    out.clip_min = clip.min_pos + screen.translation;
    out.clip_max = clip.max_pos + screen.translation;
    out.data = vertex_data[input.data_idx];
    out.screen_pos = position;
    out.clip_radius = clip.radius;
    return out;
}

fn load_effect_param(index: u32, slot: u32) -> vec4<f32> {
    let dims = textureDimensions(effect_params_texture);
    let width = max(u32(dims.x), 1u);
    let height = max(u32(dims.y), 1u);
    let max_texels = width * height;
    let texel = min(index * 4u + slot, max_texels - 1u);
    let coord = vec2<i32>(i32(texel % width), i32(texel / width));
    return textureLoad(effect_params_texture, coord, 0);
}

fn sd_rounded_box_squircle(p: vec2<f32>, half_size: vec2<f32>, radii: vec4<f32>, squircle: f32) -> f32 {
    let r = clamp(
        select(
            select(radii.x, radii.w, p.y > 0.0),
            select(radii.y, radii.z, p.y > 0.0),
            p.x > 0.0,
        ),
        0.0,
        min(half_size.x, half_size.y),
    );
    let q = abs(p) - half_size + vec2<f32>(r);
    let q_pos = max(q, vec2<f32>(0.0));
    let inside_dist = min(max(q.x, q.y), 0.0);
    var corner_dist = length(q_pos);
    if (squircle > 0.005) {
        let has_outer = max(q_pos.x, q_pos.y) > 0.0;
        let exp_n = 2.0 + squircle * 2.8;
        let px = pow(max(q_pos.x, 0.0001), exp_n);
        let py = pow(max(q_pos.y, 0.0001), exp_n);
        let ln_dist = pow(max(px + py, 0.0001), 1.0 / exp_n);
        corner_dist = select(0.0, ln_dist, has_outer);
    }
    return corner_dist + inside_dist - r;
}

fn rounded_box_normal(p: vec2<f32>, half_size: vec2<f32>, radii: vec4<f32>, squircle: f32) -> vec2<f32> {
    let eps = 1.0;
    let gx = sd_rounded_box_squircle(p + vec2<f32>(eps, 0.0), half_size, radii, squircle)
           - sd_rounded_box_squircle(p - vec2<f32>(eps, 0.0), half_size, radii, squircle);
    let gy = sd_rounded_box_squircle(p + vec2<f32>(0.0, eps), half_size, radii, squircle)
           - sd_rounded_box_squircle(p - vec2<f32>(0.0, eps), half_size, radii, squircle);
    let g = vec2<f32>(gx, gy);
    let len = length(g);
    if (len > 0.0001) {
        return g / len;
    }
    let p_len = length(p);
    if (p_len > 0.0001) {
        return p / p_len;
    }
    return vec2<f32>(0.0, -1.0);
}

fn sample_pyramid(uv: vec2<f32>, level: f32) -> vec4<f32> {
    let max_uv = max(u_bd.uv_bounds.xy, vec2<f32>(0.001));
    let c_uv = clamp(uv, vec2<f32>(0.0), max_uv);
    let clamped = clamp(level, 0.0, 3.0);
    let c0 = textureSampleLevel(backdrop_src, linear_sampler, c_uv, 0.0);
    let c1 = textureSampleLevel(backdrop_mip1, linear_sampler, c_uv, 0.0);
    let c2 = textureSampleLevel(backdrop_mip2, linear_sampler, c_uv, 0.0);
    let c3 = textureSampleLevel(backdrop_mip3, linear_sampler, c_uv, 0.0);
    if (clamped < 1.0) {
        return mix(c0, c1, clamped);
    }
    if (clamped < 2.0) {
        return mix(c1, c2, clamped - 1.0);
    }
    return mix(c2, c3, clamped - 2.0);
}

@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {
    let uv_footprint = fwidth(input.uv);
    let aa = max(max(uv_footprint.x, uv_footprint.y), 0.0001);

    let has_rounded_clip = input.clip_radius > 0.0
        && input.clip_min.x > -1.0e20 && input.clip_max.x < 1.0e20
        && input.clip_min.y > -1.0e20 && input.clip_max.y < 1.0e20;
    let safe_clip_min = select(vec2<f32>(0.0), input.clip_min, has_rounded_clip);
    let safe_clip_max = select(vec2<f32>(1.0), input.clip_max, has_rounded_clip);
    let clip_half = (safe_clip_max - safe_clip_min) * 0.5;
    let clip_center = (safe_clip_min + safe_clip_max) * 0.5;
    let clip_r = select(0.0, min(input.clip_radius, min(clip_half.x, clip_half.y)), has_rounded_clip);
    let clip_inner = max(clip_half - vec2<f32>(clip_r), vec2<f32>(0.0));
    let clip_q = abs(input.screen_pos - clip_center) - clip_inner;
    let clip_dist = length(max(clip_q, vec2<f32>(0.0)))
        + min(max(clip_q.x, clip_q.y), 0.0) - clip_r;
    let clip_aa = max(fwidth(clip_dist), 0.5);

    if (
        input.screen_pos.x < input.clip_min.x || input.screen_pos.x > input.clip_max.x ||
        input.screen_pos.y < input.clip_min.y || input.screen_pos.y > input.clip_max.y ||
        (clip_r > 0.0 && clip_dist > clip_aa)
    ) {
        discard;
    }
    var clip_cov = 1.0;
    if (clip_r > 0.0) {
        clip_cov = 1.0 - smoothstep(-clip_aa, clip_aa, clip_dist);
    }

    let param_index = u32(max(input.data.x, 0.0) + 0.5);
    let p0 = load_effect_param(param_index, 0u);
    let p1 = load_effect_param(param_index, 1u);
    let p2 = load_effect_param(param_index, 2u);
    let p3 = load_effect_param(param_index, 3u);
    let half_size = max(p0.xy, vec2<f32>(0.0));
    let radii = p1;
    let squircle = clamp(p3.y, 0.0, 1.0);

    let sd = sd_rounded_box_squircle(input.uv, half_size, radii, squircle);
    if (sd > aa) {
        discard;
    }
    let inside = (1.0 - smoothstep(-aa, aa, sd)) * clip_cov;

    let crop_size = max(u_bd.crop_rect_px.zw, vec2<f32>(1.0));
    let crop_uv = (input.position.xy - u_bd.crop_rect_px.xy) / crop_size;
    let dpr = max(u_bd.params.z, 1.0);
    let quality_tier = u_bd.params.x;

    // -10006: Background Blur (Uniform or Progressive + Rec.709 Saturation, Figma monotonic radius curve)
    if (input.mode > -10006.5) {
        let is_prog = p2.x > 0.5;
        var radius = p2.y;
        if (is_prog) {
            let ang = radians(p2.w);
            let dir = vec2<f32>(sin(ang), -cos(ang));
            let local_norm = input.uv / max(half_size * 2.0, vec2<f32>(1.0));
            let t = clamp(dot(local_norm, dir) + 0.5, 0.0, 1.0);
            radius = mix(p2.y, p2.z, t);
        }
        let level = clamp(log2(1.0 + max(radius, 0.0) * 0.36), 0.0, 3.0);
        let sampled = sample_pyramid(crop_uv, level);
        let sat = clamp(p3.x, 0.0, 2.5);
        let lum = dot(sampled.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let rgb = max(mix(vec3<f32>(lum), sampled.rgb, sat), vec3<f32>(0.0));
        return vec4<f32>(rgb * inside, inside);
    }

    // -17: Liquid Glass (SDF bevel normal refraction + RGB dispersion + frost + Fresnel rim)
    let refraction = clamp(p2.x, 0.0, 1.0);
    let depth = clamp(p2.y, 0.0, 1.0);
    let dispersion = clamp(p2.z, 0.0, 1.0);
    let frost = clamp(p2.w, 0.0, 1.0);
    let light_rad = radians(p3.x);
    let light_dir = vec2<f32>(cos(light_rad), sin(light_rad));

    let edge_dist = max(-sd, 0.0);
    let min_dim = min(half_size.x, half_size.y) * 2.0;
    let bevel_width = max(6.0, depth * min_dim * 0.42);
    let refract_px = refraction * (10.0 + depth * 34.0) * dpr;

    let edge_normal = rounded_box_normal(input.uv, half_size, radii, squircle);
    let bevel_u = clamp(1.0 - edge_dist / bevel_width, 0.0, 1.0);
    // Smooth continuous meniscus curve: zero at bevel_width (no hard crease/seam), steep at outer rim.
    let lens_t = bevel_u * bevel_u * (3.0 - 2.0 * bevel_u) * 0.92;
    let bevel_disp = -edge_normal * lens_t * refract_px;
    // Gentle continuous center lens curvature across the interior.
    let center_disp = -(input.uv / max(half_size, vec2<f32>(1.0))) * (refraction * 4.5 * dpr);
    let disp_uv = (bevel_disp + center_disp * (1.0 - bevel_u)) / crop_size;
    let normal = edge_normal;
    let mip_level = frost * 3.0;
    var glass_rgb = sample_pyramid(crop_uv + disp_uv, mip_level).rgb;

    // Tier 0 (Full): 3-channel RGB chromatic dispersion. Tier 1 (Fast): single-channel sample (-66% bandwidth).
    if (quality_tier < 0.5 && dispersion > 0.001) {
        let spread = dispersion * 0.58;
        let r_ch = sample_pyramid(crop_uv + disp_uv * (1.0 + spread), mip_level).r;
        let b_ch = sample_pyramid(crop_uv + disp_uv * (1.0 - spread), mip_level).b;
        glass_rgb = vec3<f32>(r_ch, glass_rgb.g, b_ch);
    }

    // Directional Fresnel bevel specular + razor outer rim glint + opposite caustic bounce (Figma Glass spec)
    let ndotl = dot(normal, light_dir);
    if (edge_dist < bevel_width * 0.92) {
        let rim = pow(1.0 - edge_dist / (bevel_width * 0.92), 2.2);
        let spec = max(ndotl, 0.0) * rim * 0.44;
        let bounce = max(-ndotl, 0.0) * rim * 0.20;
        let razor = (1.0 - smoothstep(0.0, 2.4, edge_dist)) * (0.28 * max(ndotl, 0.0) + 0.12 * max(-ndotl, 0.0));
        glass_rgb = clamp(glass_rgb + vec3<f32>(spec + bounce + razor), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    return vec4<f32>(glass_rgb * inside, inside);
}
