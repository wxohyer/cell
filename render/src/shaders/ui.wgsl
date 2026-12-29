struct ScreenUniform {
    size: vec2<f32>,
    output_encoding: vec2<f32>,
    translation: vec2<f32>,
    _padding: vec2<f32>,
};

struct UiTransformSlot {
    offset: vec2<f32>,
    scale: vec2<f32>,
    origin: vec2<f32>,
    flags: u32,
    _pad: u32,
};

struct UiVertexClip {
    min_pos: vec2<f32>,
    max_pos: vec2<f32>,
    radius: f32,
    _pad: u32,
};

@group(0) @binding(0)
var<uniform> screen: ScreenUniform;

@group(0) @binding(1)
var effect_params_texture: texture_2d<f32>;

@group(0) @binding(2)
var<storage, read> transforms: array<UiTransformSlot>;

@group(3) @binding(0)
var<storage, read> vertex_clips: array<UiVertexClip>;

@group(3) @binding(1)
var<storage, read> vertex_data: array<vec4<f32>>;

@group(1) @binding(0)
var glyph_texture: texture_2d<f32>;

@group(1) @binding(1)
var glyph_sampler: sampler;

@group(2) @binding(0)
var image_texture: texture_2d<f32>;

@group(2) @binding(1)
var image_sampler: sampler;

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

@vertex
fn vs_main(input: VSIn) -> VSOut {
    let xform = transforms[input.transform_id];
    let clip = vertex_clips[input.clip_idx];
    let raw_color = unpack4x8unorm(input.color_rgba8);
    let local_pos = (input.position - xform.origin) * xform.scale + xform.origin + xform.offset;
    let position = local_pos + screen.translation;
    let ndc = vec2<f32>(
        (position.x / screen.size.x) * 2.0 - 1.0,
        1.0 - (position.y / screen.size.y) * 2.0,
    );
    let transform_clip = (xform.flags & 1u) != 0u;
    let cmin = select(
        clip.min_pos,
        (clip.min_pos - xform.origin) * xform.scale + xform.origin + xform.offset,
        transform_clip,
    );
    let cmax = select(
        clip.max_pos,
        (clip.max_pos - xform.origin) * xform.scale + xform.origin + xform.offset,
        transform_clip,
    );
    var out: VSOut;
    out.position = vec4<f32>(ndc, input.depth, 1.0);
    out.color = vec4<f32>(srgb_to_linear(raw_color.rgb), raw_color.a);
    out.uv = input.uv;
    out.mode = input.mode;
    out.clip_min = cmin + screen.translation;
    out.clip_max = cmax + screen.translation;
    out.data = vertex_data[input.data_idx];
    out.screen_pos = position;
    out.clip_radius = clip.radius;
    return out;
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> vec3<f32> {
    let hue = fract(h);
    let c = v * s;
    let h6 = hue * 6.0;
    let h6_mod_2 = h6 - 2.0 * floor(h6 / 2.0);
    let x = c * (1.0 - abs(h6_mod_2 - 1.0));
    var rgb = vec3<f32>(0.0, 0.0, 0.0);
    if (h6 < 1.0) {
        rgb = vec3<f32>(c, x, 0.0);
    } else if (h6 < 2.0) {
        rgb = vec3<f32>(x, c, 0.0);
    } else if (h6 < 3.0) {
        rgb = vec3<f32>(0.0, c, x);
    } else if (h6 < 4.0) {
        rgb = vec3<f32>(0.0, x, c);
    } else if (h6 < 5.0) {
        rgb = vec3<f32>(x, 0.0, c);
    } else {
        rgb = vec3<f32>(c, 0.0, x);
    }
    let m = v - c;
    return rgb + vec3<f32>(m, m, m);
}

fn linear_to_srgb(linear: vec3<f32>) -> vec3<f32> {
    let low = linear * 12.92;
    let high = 1.055 * pow(max(linear, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, linear <= vec3<f32>(0.0031308));
}

fn encode_output(color: vec4<f32>) -> vec4<f32> {
    let encoded = linear_to_srgb(color.rgb);
    let rgb = mix(color.rgb, encoded, screen.output_encoding.x);
    return vec4<f32>(rgb * color.a, color.a);
}

fn encode_clipped(color: vec4<f32>, clip_coverage: f32) -> vec4<f32> {
    return encode_output(vec4<f32>(color.rgb, color.a * clip_coverage));
}

// Filter explicit straight-alpha raster sources in premultiplied linear space.
fn raster_sample(uv: vec2<f32>) -> vec4<f32> {
    let extent = vec2<i32>(textureDimensions(image_texture));
    let p = uv * vec2<f32>(extent) - vec2<f32>(0.5);
    let base = vec2<i32>(floor(p));
    let f = fract(p);
    let a = textureLoad(image_texture, clamp(base, vec2<i32>(0), extent - vec2<i32>(1)), 0);
    let b = textureLoad(image_texture, clamp(base + vec2<i32>(1,0), vec2<i32>(0), extent - vec2<i32>(1)), 0);
    let c = textureLoad(image_texture, clamp(base + vec2<i32>(0,1), vec2<i32>(0), extent - vec2<i32>(1)), 0);
    let d = textureLoad(image_texture, clamp(base + vec2<i32>(1,1), vec2<i32>(0), extent - vec2<i32>(1)), 0);
    return mix(mix(vec4<f32>(a.rgb*a.a,a.a),vec4<f32>(b.rgb*b.a,b.a),f.x),mix(vec4<f32>(c.rgb*c.a,c.a),vec4<f32>(d.rgb*d.a,d.a),f.x),f.y);
}

fn srgb_to_linear(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = pow(max((encoded + 0.055) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    return select(high, low, encoded <= vec3<f32>(0.04045));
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

// IQ 4-corner rounded rectangle SDF. radii = (top_left, top_right, bottom_right, bottom_left).
fn sd_rounded_box(p: vec2<f32>, half_size: vec2<f32>, radii: vec4<f32>) -> f32 {
    let r = select(
        select(radii.x, radii.w, p.y > 0.0),
        select(radii.y, radii.z, p.y > 0.0),
        p.x > 0.0,
    );
    let q = abs(p) - half_size + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn clamp_box_radii(radii: vec4<f32>, half_size: vec2<f32>) -> vec4<f32> {
    let w = max(half_size.x * 2.0, 0.0);
    let h = max(half_size.y * 2.0, 0.0);
    let r = max(radii, vec4<f32>(0.0));
    var scale = 1.0;
    let top = r.x + r.y;
    let bottom = r.w + r.z;
    let left = r.x + r.w;
    let right = r.y + r.z;
    if (top > w && top > 0.0001) { scale = min(scale, w / top); }
    if (bottom > w && bottom > 0.0001) { scale = min(scale, w / bottom); }
    if (left > h && left > 0.0001) { scale = min(scale, h / left); }
    if (right > h && right > 0.0001) { scale = min(scale, h / right); }
    return r * scale;
}

fn pcg2d(v_in: vec2<u32>) -> vec2<u32> {
    var v = v_in * 1664525u + vec2<u32>(1013904223u, 1013904223u);
    v.x = v.x + v.y * 1664525u;
    v.y = v.y + v.x * 1664525u;
    v = v ^ (v >> vec2<u32>(16u, 16u));
    v.x = v.x + v.y * 1664525u;
    v.y = v.y + v.x * 1664525u;
    v = v ^ (v >> vec2<u32>(16u, 16u));
    return v;
}

fn hash21(cell: vec2<i32>, seed: u32) -> f32 {
    let u = vec2<u32>(bitcast<u32>(cell.x) ^ seed, bitcast<u32>(cell.y) ^ (seed * 2654435761u));
    return f32(pcg2d(u).x & 0x00ffffffu) / 16777215.0;
}

fn value_noise(p: vec2<f32>, seed: u32) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i, seed);
    let b = hash21(i + vec2<i32>(1, 0), seed);
    let c = hash21(i + vec2<i32>(0, 1), seed);
    let d = hash21(i + vec2<i32>(1, 1), seed);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn gaussian_cdf(x: f32, sigma: f32) -> f32 {
    let s = max(sigma, 0.001);
    let z = x / (s * 1.41421356);
    let a = abs(z);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let poly = t * (0.254829592
        + t * (-0.284496736
        + t * (1.421413741
        + t * (-1.453152027
        + t * 1.061405429))));
    let erf_val = sign(z) * (1.0 - poly * exp(-a * a));
    return 0.5 * (1.0 + erf_val);
}

fn shade_effect_primitive(
    mode: f32,
    uv: vec2<f32>,
    color: vec4<f32>,
    data: vec4<f32>,
    aa: f32,
    clip_coverage: f32,
) -> vec4<f32> {
    let param_index = u32(max(data.x, 0.0) + 0.5);
    let p0 = load_effect_param(param_index, 0u);
    let p1 = load_effect_param(param_index, 1u);
    let p2 = load_effect_param(param_index, 2u);
    let p3 = load_effect_param(param_index, 3u);
    let half_size = max(p0.xy, vec2<f32>(0.0));
    let radii = p1;

    // -10000: 4-corner analytic rounded fill
    if (mode > -10000.5) {
        let d = sd_rounded_box(uv, half_size, radii);
        let coverage = 1.0 - smoothstep(-aa, aa, d);
        return encode_clipped(vec4<f32>(color.rgb, color.a * coverage), clip_coverage);
    }
    // -10001: 4-corner analytic rounded stroke
    if (mode > -10001.5) {
        let d = sd_rounded_box(uv, half_size, radii);
        let half_stroke = max(data.y * 0.5, 0.0);
        let coverage = 1.0 - smoothstep(
            max(half_stroke - aa, 0.0),
            half_stroke + aa,
            abs(d),
        );
        return encode_clipped(vec4<f32>(color.rgb, color.a * coverage), clip_coverage);
    }
    // -10002: 4-corner analytic Gaussian drop shadow (Figma spec: sigma = blur * 0.5, show_behind = 0 cuts out interior)
    if (mode > -10002.5) {
        let offset = p2.xy;
        let blur = max(data.y, 0.0);
        let spread = data.z;
        let show_behind = data.w;
        let shadow_half = max(half_size + vec2<f32>(spread), vec2<f32>(0.0));
        let expanded_radii = select(
            vec4<f32>(0.0),
            max(radii + vec4<f32>(spread), vec4<f32>(0.0)),
            radii > vec4<f32>(0.001),
        );
        let shadow_radii = clamp_box_radii(expanded_radii, shadow_half);
        let shadow_d = sd_rounded_box(uv - offset, shadow_half, shadow_radii);
        let sigma = max(blur * 0.5, aa * 0.75);
        var coverage = 1.0 - gaussian_cdf(shadow_d, sigma);
        if (show_behind < 0.5) {
            let host_d = sd_rounded_box(uv, half_size, radii);
            coverage = coverage * smoothstep(-aa, aa, host_d);
        }
        return encode_clipped(vec4<f32>(color.rgb, color.a * coverage), clip_coverage);
    }
    // -10003: 4-corner analytic Gaussian inner shadow (Figma spec: positive Y casts shadow from top edge)
    if (mode > -10003.5) {
        let offset = p2.xy;
        let blur = max(data.y, 0.0);
        let spread = data.z;
        let host_d = sd_rounded_box(uv, half_size, radii);
        let inside = 1.0 - smoothstep(-aa, aa, host_d);
        let hole_half = max(half_size - vec2<f32>(spread), vec2<f32>(0.0));
        let shrunk_radii = select(
            vec4<f32>(0.0),
            max(radii - vec4<f32>(spread), vec4<f32>(0.0)),
            radii > vec4<f32>(0.001),
        );
        let hole_radii = clamp_box_radii(shrunk_radii, hole_half);
        let hole_d = sd_rounded_box(uv - offset, hole_half, hole_radii);
        let sigma = max(blur * 0.5, aa * 0.75);
        let shadow_cov = gaussian_cdf(hole_d, sigma);
        return encode_clipped(vec4<f32>(color.rgb, color.a * inside * shadow_cov), clip_coverage);
    }
    // -10004: procedural noise aligned with Figma Noise (0 = Mono, 1 = Duo, 2 = MultiColor)
    if (mode > -10004.5) {
        let host_d = sd_rounded_box(uv, half_size, radii);
        let inside = 1.0 - smoothstep(-aa, aa, host_d);
        let grain_size = max(data.y, 1.0);
        let noise_mode = data.z;
        let opacity = clamp(data.w, 0.0, 1.0);
        let cell = vec2<i32>(floor((uv + half_size) / grain_size));
        let h_a = hash21(cell, 1337u);
        var srgb = vec3<f32>(select(0.06, 0.96, h_a > 0.5));
        var alpha_grain = abs(h_a - 0.5) * 2.0;
        if (noise_mode > 1.5) {
            // MultiColor: vibrant RGB film grain
            srgb = vec3<f32>(h_a, hash21(cell, 7919u), hash21(cell, 104729u));
            alpha_grain = 0.55 + 0.45 * hash21(cell, 4201u);
        } else if (noise_mode > 0.5) {
            // Duo: crisp two-tone highlight + deep shadow grain
            let light = vec3<f32>(1.0, 0.985, 0.94);
            let dark = vec3<f32>(0.075, 0.10, 0.18);
            srgb = select(dark, light, h_a > 0.5);
            alpha_grain = 0.35 + 0.65 * abs(h_a - 0.5) * 2.0;
        }
        return encode_clipped(
            vec4<f32>(srgb_to_linear(srgb), inside * opacity * alpha_grain),
            clip_coverage,
        );
    }
    // -10005: procedural texture (0 = Paper, 1 = Linen, 2 = Dots)
    let host_d = sd_rounded_box(uv, half_size, radii);
    let inside = 1.0 - smoothstep(-aa, aa, host_d);
    let scale = max(data.y, 0.4);
    let kind = data.z;
    let opacity = clamp(data.w, 0.0, 1.0);
    let roughness = clamp(p3.x, 0.0, 1.0);
    let local_p = (uv + half_size) / scale;
    if (kind > 1.5) {
        // Halftone micro-dot matrix
        let step_px = 12.0;
        let cell_p = fract(local_p / step_px) * step_px - vec2<f32>(step_px * 0.5);
        let dot_r = 1.6 + roughness * 2.6;
        let main_d = length(cell_p) - dot_r;
        let shadow_d = length(cell_p - vec2<f32>(0.8, 0.8)) - dot_r * 0.65;
        let main_cov = (1.0 - smoothstep(-0.7, 0.7, main_d)) * 0.72;
        let shadow_cov = (1.0 - smoothstep(-0.7, 0.7, shadow_d)) * 0.45;
        let srgb = mix(vec3<f32>(0.0), vec3<f32>(1.0), main_cov / max(main_cov + shadow_cov, 0.001));
        return encode_clipped(
            vec4<f32>(srgb_to_linear(srgb), inside * opacity * clamp(main_cov + shadow_cov * 0.6, 0.0, 1.0)),
            clip_coverage,
        );
    }
    if (kind > 0.5) {
        // Woven linen warp/weft with smooth rounded thread shading (no harsh checkerboard).
        let step_px = 4.0;
        let cell = floor(local_p / step_px);
        let sub = fract(local_p / step_px);
        let parity = cell.x + cell.y - 2.0 * floor((cell.x + cell.y) * 0.5);
        let is_odd = parity > 0.5;
        let warp_profile = sin(sub.x * 3.14159265);
        let weft_profile = sin(sub.y * 3.14159265);
        let cross_len = select(sin(sub.y * 3.14159265), sin(sub.x * 3.14159265), is_odd);
        let thread = select(warp_profile, weft_profile, is_odd) * (0.45 + 0.55 * cross_len);
        let fiber = hash21(vec2<i32>(i32(cell.x), i32(cell.y)), 5171u);
        let tone = select(0.28, 0.82, is_odd) + (fiber - 0.5) * 0.14;
        let base_alpha = (0.14 + roughness * 0.28) * thread;
        let srgb = vec3<f32>(clamp(tone, 0.0, 1.0));
        return encode_clipped(vec4<f32>(srgb_to_linear(srgb), inside * opacity * base_alpha), clip_coverage);
    }
    // Paper grain + organic fiber noise
    let fine = hash21(vec2<i32>(floor(local_p)), 4201u);
    let coarse = value_noise(local_p * 0.14, 9137u);
    let fiber_a = value_noise(vec2<f32>(local_p.x * 0.45 + local_p.y * 0.12, local_p.y * 0.06), 3119u);
    let fiber_b = value_noise(vec2<f32>(local_p.x * 0.06, local_p.y * 0.45 - local_p.x * 0.12), 6197u);
    let fiber = smoothstep(0.72, 0.92, max(fiber_a, fiber_b)) * (0.15 + roughness * 0.35);
    let tone = clamp(0.5 + (fine - 0.5) * (0.35 + roughness * 0.55) + (coarse - 0.5) * 0.25 + fiber, 0.0, 1.0);
    let alpha = clamp((0.35 + roughness * 0.5) + fiber * 0.4, 0.0, 1.0);
    return encode_clipped(vec4<f32>(srgb_to_linear(vec3<f32>(tone, tone, min(tone + 0.02, 1.0))), inside * opacity * alpha), clip_coverage);
}

// Photoshop「向前推」液化位移场：支持笔刷位置、笔刷半径、笔刷方向、笔刷压力四个可控参数，
// 在笔刷半径内按平滑径向衰减 (1 - u^2)^2 沿 push_dir 方向推移像素。
fn liquify_push(
    p: vec2<f32>,
    brush_pos: vec2<f32>,
    brush_radius: f32,
    push_dir: vec2<f32>,
    brush_pressure: f32,
) -> vec2<f32> {
    if (brush_pressure <= 0.0001 || brush_radius <= 0.0001) {
        return vec2<f32>(0.0, 0.0);
    }
    let dir_len = length(push_dir);
    if (dir_len <= 0.0001) {
        return vec2<f32>(0.0, 0.0);
    }
    let dir = push_dir / dir_len;
    let u = length(p - brush_pos) / brush_radius;
    if (u >= 1.0) {
        return vec2<f32>(0.0, 0.0);
    }
    let t = 1.0 - u * u;
    return dir * (brush_pressure * t * t);
}

// Pass 1 Early-Z Opaque fast-path: ZERO discard, ZERO textureSample, ZERO fwidth.
// Guarantees hardware Early-Z / TBDR HSR on Apple, Adreno, and Mali GPUs.
// Vertices entering this pipeline are pre-clipped on CPU to their axis-aligned clip rect.
@fragment
fn fs_opaque_solid(input: VSOut) -> @location(0) vec4<f32> {
    return encode_output(vec4<f32>(input.color.rgb, 1.0));
}

@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {
    return shade_ui(input, false);
}

@fragment
fn fs_external_srgb(input: VSOut) -> @location(0) vec4<f32> {
    return shade_ui(input, true);
}

fn shade_ui(input: VSOut, decode_external_srgb: bool) -> vec4<f32> {
    // Derivatives must execute in uniform control flow on WebGPU. Analytic
    // quads are axis-aligned, so their local-coordinate footprint is a stable
    // one-pixel antialiasing width. Non-analytic modes ignore the result and
    // avoid paying for rounded-rectangle distance evaluation.
    let uv_footprint = fwidth(input.uv);
    let analytic_aa = max(max(uv_footprint.x, uv_footprint.y), 0.0001);
    let glyph_tex_dims = vec2<f32>(textureDimensions(glyph_texture));
    let glyph_uv_texel = input.uv * glyph_tex_dims;
    let glyph_d_texel = fwidth(glyph_uv_texel);
    // WebGPU requires every derivative to execute in uniform control flow.
    // Evaluate the SDF footprint for all fragments, then consume it only in
    // the SDF modes below.
    let sdf_sample = textureSampleLevel(image_texture, image_sampler, input.uv, 0.0);
    let sdf_distance_range = max(input.data.x, 0.0001);
    let sdf_distance_px = (sdf_sample.a - 0.5) * 2.0 * sdf_distance_range;
    let sdf_distance_aa = max(fwidth(sdf_distance_px), 0.5);

    // Fusion edges also need neighboring fragments. Compute their distance and
    // footprint before clipping or selecting a per-primitive paint mode; Dawn
    // rejects derivatives in either of those potentially divergent branches.
    let fusion_softness = max(-input.mode - 4.0, 0.0001);
    let fusion_source = length(input.uv) - max(input.data.z, 0.0);
    let fusion_target = length(input.uv - input.data.xy) - max(input.data.w, 0.0);
    let fusion_blend = clamp(0.5 + 0.5 * (fusion_target - fusion_source) / fusion_softness, 0.0, 1.0);
    let fusion_distance = mix(fusion_target, fusion_source, fusion_blend)
        - fusion_softness * fusion_blend * (1.0 - fusion_blend);
    let fusion_aa = max(fwidth(fusion_distance), 0.5);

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
    var clip_coverage = 1.0;
    if (clip_r > 0.0) {
        clip_coverage = 1.0 - smoothstep(-clip_aa, clip_aa, clip_dist);
    }

    if (input.mode <= -9999.5 && input.mode >= -10007.5) {
        return shade_effect_primitive(
            input.mode,
            input.uv,
            input.color,
            input.data,
            analytic_aa,
            clip_coverage,
        );
    }

    if (input.mode < -3.5) {
        let coverage = 1.0 - smoothstep(-fusion_aa, fusion_aa, fusion_distance);
        let radius = min(max(input.data.z, 0.0), max(input.data.w, 0.0));
        let rim_width = clamp(radius * 0.12, 0.5, 0.9);
        let glow_extent = clamp(radius * 0.42, 1.5, 4.5);
        let rim = 1.0 - smoothstep(rim_width, rim_width + fusion_aa * 0.65, abs(fusion_distance));
        let glow = (1.0 - smoothstep(0.0, glow_extent, fusion_distance)) * (1.0 - coverage);
        let color = mix(input.color.rgb, vec3<f32>(1.0), rim * 0.8);
        let alpha = input.color.a * max(coverage, max(rim * 0.85, glow * 0.22));
        return encode_clipped(vec4<f32>(color, alpha), clip_coverage);
    }

    if (input.mode < -0.5) {
        let half_size = input.data.xy;
        let radius = max(input.data.z, 0.0);
        let inner = max(half_size - vec2<f32>(radius), vec2<f32>(0.0));
        let q = abs(input.uv) - inner;
        let analytic_distance = length(max(q, vec2<f32>(0.0)))
            + min(max(q.x, q.y), 0.0) - radius;
        var coverage = 1.0 - smoothstep(-analytic_aa, analytic_aa, analytic_distance);
        if (input.mode < -2.5) {
            let blur = max(input.data.w, analytic_aa);
            coverage = 1.0 - smoothstep(-blur, blur, analytic_distance);
        } else if (input.mode < -1.5) {
            let half_stroke = max(input.data.w * 0.5, 0.0);
            coverage = 1.0 - smoothstep(
                max(half_stroke - analytic_aa, 0.0),
                half_stroke + analytic_aa,
                abs(analytic_distance),
            );
        }
        return encode_clipped(vec4<f32>(input.color.rgb, input.color.a * coverage), clip_coverage);
    }

    // Procedural color paints do not sample an atlas. Keep these ahead of the
    // prepared-image modes (9..11), which retain their original semantics.
    if (input.mode > 13.5) {
        // mode 编码：14.0 + offset_q * 100 + radius_q + style_frac
        // offset_q = round(brush_offset * 20)，radius_q = round(brush_radius * 10)，
        // style_frac > 0.5 表示填充，<= 0.5 表示以半径归一化的半描边宽度。
        let encoded = input.mode - 14.0;
        let packed = floor(encoded);
        let style_frac = fract(encoded);
        let offset_q = floor(packed / 100.0);
        let radius_q = packed - offset_q * 100.0;
        let brush_offset = offset_q * 0.05;
        let brush_radius = max(radius_q * 0.1, 0.5);

        // 从 data.xy / data.zw 解码两个排斥源的方向与压力，并计算各自笔刷位置。
        let pressure_a = length(input.data.xy);
        let dir_a = select(vec2<f32>(0.0, 0.0), input.data.xy / max(pressure_a, 0.0001), pressure_a > 0.0001);
        let pos_a = -dir_a * brush_offset;

        let pressure_b = length(input.data.zw);
        let dir_b = select(vec2<f32>(0.0, 0.0), input.data.zw / max(pressure_b, 0.0001), pressure_b > 0.0001);
        let pos_b = -dir_b * brush_offset;

        // 叠加最多两个排斥源的液化位移场，通过逆向采样使像素平滑形变。
        let warp = liquify_push(input.uv, pos_a, brush_radius, dir_a, pressure_a)
            + liquify_push(input.uv, pos_b, brush_radius, dir_b, pressure_b);
        let p_warped = input.uv - warp;
        let d = length(p_warped) - 1.0;

        let aa = max(analytic_aa, 0.001);
        var coverage = 1.0 - smoothstep(-aa, aa, d);
        if (style_frac <= 0.5) {
            let half_stroke = max(style_frac, 0.0);
            coverage = 1.0 - smoothstep(
                max(half_stroke - aa, 0.0),
                half_stroke + aa,
                abs(d),
            );
        }
        return encode_clipped(vec4<f32>(input.color.rgb, input.color.a * coverage), clip_coverage);
    }
    if (input.mode > 12.5) {
        let alpha = clamp(input.data.a, 0.0, 1.0);
        // CSS gradient stops interpolate premultiplied encoded sRGB, while
        // encode_output consumes linear RGB like every other UI paint.
        let rgb = srgb_to_linear(input.data.rgb / max(alpha, 0.000001));
        return encode_clipped(vec4<f32>(rgb, alpha), clip_coverage);
    }
    if (input.mode > 11.5) {
        let cell = floor(input.uv);
        let parity = cell.x + cell.y - 2.0 * floor((cell.x + cell.y) * 0.5);
        return encode_clipped(select(input.color, input.data, parity > 0.5), clip_coverage);
    }

    if (input.mode > 8.5) {
        var sampled = textureSampleLevel(image_texture, image_sampler, input.uv, 0.0);
        if (input.mode > 9.5 && input.mode < 10.5) { sampled = raster_sample(input.uv); }
        if (!decode_external_srgb && screen.output_encoding.x < 0.5) {
            // Non-sRGB source on an sRGB output (no transfer curve decode/encode):
            // `sampled` is already premultiplied in target space, so skip the
            // unpremultiply -> re-premultiply round-trip to avoid low-alpha banding.
            let alpha_mul = input.color.a * clip_coverage;
            return vec4<f32>(sampled.rgb * input.color.rgb * alpha_mul, sampled.a * alpha_mul);
        }
        // Display-space sRGB decode or non-sRGB output encoding requires straight RGB
        // before applying the nonlinear transfer curve and tinting.
        var rgb = sampled.rgb / max(sampled.a, 0.000001);
        if (decode_external_srgb) {
            rgb = srgb_to_linear(rgb);
        }
        return encode_clipped(vec4<f32>(rgb * input.color.rgb, sampled.a * input.color.a), clip_coverage);
    }

    if (input.mode > 5.5) {
        var coverage = 1.0 - smoothstep(-sdf_distance_aa, sdf_distance_aa, sdf_distance_px);
        if (input.mode > 7.5) {
            let glow_width = max(input.data.y, sdf_distance_aa);
            let outside = smoothstep(-sdf_distance_aa, sdf_distance_aa, sdf_distance_px);
            coverage = outside
                * (1.0 - smoothstep(0.0, glow_width, max(sdf_distance_px, 0.0)));
        } else if (input.mode > 6.5) {
            let half_stroke = max(input.data.y * 0.5, 0.0);
            coverage = 1.0 - smoothstep(
                max(half_stroke - sdf_distance_aa, 0.0),
                half_stroke + sdf_distance_aa,
                abs(sdf_distance_px),
            );
        }
        return encode_clipped(vec4<f32>(input.color.rgb, input.color.a * coverage), clip_coverage);
    }

    if (input.mode > 4.5) {
        let sampled = textureSampleLevel(image_texture, image_sampler, input.uv, 0.0);
        let tint = input.color;
        let rgb = sampled.rgb * tint.rgb;
        let alpha = sampled.a * tint.a;
        return encode_clipped(vec4<f32>(rgb, alpha), clip_coverage);
    }

    if (input.mode > 3.5) {
        let t = clamp(input.uv.x, 0.0, 1.0);
        let hsv = hsv_to_rgb(input.data.x, input.data.y, input.data.z);
        return encode_clipped(vec4<f32>(hsv, t), clip_coverage);
    }

    if (input.mode > 2.5) {
        let hue = clamp(input.uv.x, 0.0, 1.0);
        let rgb = hsv_to_rgb(hue, 1.0, 1.0);
        let alpha = clamp(input.data.x, 0.0, 1.0);
        return encode_clipped(vec4<f32>(rgb, alpha), clip_coverage);
    }

    if (input.mode > 1.5) {
        let saturation = clamp(input.uv.x, 0.0, 1.0);
        let value = clamp(1.0 - input.uv.y, 0.0, 1.0);
        let rgb = hsv_to_rgb(input.data.x, saturation, value);
        let alpha = clamp(input.data.y, 0.0, 1.0);
        return encode_clipped(vec4<f32>(rgb, alpha), clip_coverage);
    }

    if (input.mode > 0.5) {
        let is_native_1to1 = abs(glyph_d_texel.x - 1.0) < 0.08 && abs(glyph_d_texel.y - 1.0) < 0.08;
        let snapped_uv = (floor(glyph_uv_texel) + vec2<f32>(0.5)) / glyph_tex_dims;
        let sample_uv = select(input.uv, snapped_uv, is_native_1to1);
        let coverage = textureSampleLevel(glyph_texture, glyph_sampler, sample_uv, 0.0).r;
        let srgb_rgb = linear_to_srgb(input.color.rgb);
        let luma = dot(srgb_rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let t = clamp((luma - 0.20) / 0.60, 0.0, 1.0);
        let gamma_exp = mix(0.74, 1.18, t * t * (3.0 - 2.0 * t));
        let clamped_coverage = clamp(coverage, 0.0, 1.0);
        let alpha = select(
            0.0,
            pow(max(clamped_coverage, 0.0001), gamma_exp),
            clamped_coverage > 0.0,
        );
        return encode_clipped(vec4<f32>(input.color.rgb, input.color.a * alpha), clip_coverage);
    }
    return encode_clipped(input.color, clip_coverage);
}
