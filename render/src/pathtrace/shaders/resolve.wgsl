// Non-destructive real-time HDR resolve pass: reads accumulated `output_target` directly,
// applies exposure, display curve (`display_map`), background / shadow-catcher compositing,
// and bilinear resampling when viewport resolution differs from internal trace resolution.

struct ResolveParams {
    // x: src_w, y: src_h, z: dst_w, w: dst_h
    sizes: vec4<u32>,
    // x: display_profile, y: background_mode (5 = custom solid/gradient), z: debug_mode,
    // w: flags (bit 0 = has_catcher, bit 1 = encode_srgb_oetf, bit 2 = use_denoised_src)
    modes: vec4<u32>,
    // x: exposure_scale, y: native denoised detail strength, zw: unused
    exposure: vec4<f32>,
    // rgb: top/solid background in linear sRGB, w: shadow catcher opacity in [0, 1]
    bg_top: vec4<f32>,
    // rgb: bottom background in linear sRGB, w: radial vignette strength in [0, 1]
    bg_bottom: vec4<f32>,
}

@group(0) @binding(0) var<uniform> resolve_params: ResolveParams;
@group(0) @binding(1) var resolve_src: texture_2d_array<f32>;
@group(0) @binding(2) var denoised_src: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vertex_index << 1u) & 2u);
    let y = f32(vertex_index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn load_accum_texel(
    ip: vec2<i32>,
    has_catcher: bool,
    use_denoised: bool,
    out_catcher: ptr<function, vec3<f32>>,
) -> vec4<f32> {
    var rgba = vec4<f32>(0.0);
    if use_denoised {
        rgba = textureLoad(denoised_src, ip, 0);
    } else {
        let r = textureLoad(resolve_src, ip, 0, 0).x;
        let g = textureLoad(resolve_src, ip, 1, 0).x;
        let b = textureLoad(resolve_src, ip, 2, 0).x;
        let a = textureLoad(resolve_src, ip, 3, 0).x;
        rgba = vec4<f32>(r, g, b, a);
    }
    if has_catcher {
        let cu = max(textureLoad(resolve_src, ip, 10, 0).x, 0.0);
        let cb = clamp(textureLoad(resolve_src, ip, 11, 0).x, 0.0, cu);
        let cc = clamp(textureLoad(resolve_src, ip, 12, 0).x, 0.0, max(1.0 - clamp(rgba.a, 0.0, 1.0), 0.0));
        *out_catcher = vec3<f32>(cu, cb, cc);
    } else {
        *out_catcher = vec3<f32>(0.0);
    }
    return rgba;
}

fn sample_accum(
    dst_pos: vec2<f32>,
    has_catcher: bool,
    use_denoised: bool,
    out_catcher: ptr<function, vec3<f32>>,
) -> vec4<f32> {
    let src_w = i32(resolve_params.sizes.x);
    let src_h = i32(resolve_params.sizes.y);
    let dst_w = i32(resolve_params.sizes.z);
    let dst_h = i32(resolve_params.sizes.w);
    let max_c = vec2<i32>(max(src_w - 1, 0), max(src_h - 1, 0));

    if src_w == dst_w && src_h == dst_h {
        let ip = clamp(vec2<i32>(dst_pos), vec2<i32>(0), max_c);
        return load_accum_texel(ip, has_catcher, use_denoised, out_catcher);
    }

    let uv = dst_pos / vec2<f32>(f32(max(dst_w, 1)), f32(max(dst_h, 1)));
    let src_coord = uv * vec2<f32>(f32(src_w), f32(src_h)) - vec2<f32>(0.5);
    let base = vec2<i32>(floor(src_coord));
    let f = fract(src_coord);

    let p00 = clamp(base, vec2<i32>(0), max_c);
    let p10 = clamp(base + vec2<i32>(1, 0), vec2<i32>(0), max_c);
    let p01 = clamp(base + vec2<i32>(0, 1), vec2<i32>(0), max_c);
    let p11 = clamp(base + vec2<i32>(1, 1), vec2<i32>(0), max_c);

    var c00 = vec3<f32>(0.0);
    var c10 = vec3<f32>(0.0);
    var c01 = vec3<f32>(0.0);
    var c11 = vec3<f32>(0.0);
    let v00 = load_accum_texel(p00, has_catcher, use_denoised, &c00);
    let v10 = load_accum_texel(p10, has_catcher, use_denoised, &c10);
    let v01 = load_accum_texel(p01, has_catcher, use_denoised, &c01);
    let v11 = load_accum_texel(p11, has_catcher, use_denoised, &c11);

    if has_catcher {
        *out_catcher = mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y);
    } else {
        *out_catcher = vec3<f32>(0.0);
    }
    return mix(mix(v00, v10, f.x), mix(v01, v11, f.x), f.y);
}

fn linear_to_srgb_channel(v: f32) -> f32 {
    let x = clamp(v, 0.0, 1.0);
    if x <= 0.0031308 {
        return 12.92 * x;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

// Preview only. Stephen Hill's fitted ACES transform, with the 0.6
// exposure calibration used by Three.js ACESFilmicToneMapping.
fn resolve_display(rgb: vec3<f32>, profile: u32) -> vec3<f32> {
    if profile != 2u {
        return display_map(rgb, profile);
    }
    // Bound extreme HDR values before the quadratic fit. WGSL matrices
    // are column-major. Both transforms operate on linear RGB.
    let scene = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1e15));
    let input_matrix = mat3x3<f32>(
        vec3<f32>(0.59719, 0.07600, 0.02840),
        vec3<f32>(0.35458, 0.90834, 0.13383),
        vec3<f32>(0.04823, 0.01566, 0.83777)
    );
    let output_matrix = mat3x3<f32>(
        vec3<f32>(1.60475, -0.10208, -0.00327),
        vec3<f32>(-0.53108, 1.10813, -0.07276),
        vec3<f32>(-0.07367, -0.00605, 1.07602)
    );
    let x = (input_matrix * scene) / 0.6;
    let fit = (x * (x + 0.0245786) - 0.000090537) /
              (x * (0.983729 * x + 0.432951) + 0.238081);
    return clamp(output_matrix * fit, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Work in perceptual brightness after tone mapping. Never borrow color or
// coverage across a transparent boundary, including the shadow catcher.
fn detail_brightness(rgb: vec3<f32>) -> f32 {
    return sqrt(dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
}

fn sharpen_detail(ip: vec2<i32>, rgb: vec3<f32>, composite: bool) -> vec3<f32> {
    let last = vec2<i32>(resolve_params.sizes.xy) - vec2<i32>(1);
    let realtime = (resolve_params.modes.w & 4u) != 0u;
    let center = detail_brightness(rgb);
    var neighbors: vec4<f32>;
    var low = center;
    var high = center;
    var sum = 0.0;
    let offsets = array(vec2<i32>(-1, 0), vec2<i32>(1, 0), vec2<i32>(0, -1), vec2<i32>(0, 1));
    for (var i = 0; i < 4; i++) {
        // The CPU final pass uses the planar HDR source, the interactive
        // denoiser uses the packed texture. Sample the same source as center.
        var ignored: vec3<f32>;
        let sample = load_accum_texel(clamp(ip + offsets[i], vec2<i32>(0), last),
            false, realtime, &ignored);
        if composite && sample.a < 1.0 {
            return rgb;
        }
        let y = detail_brightness(resolve_display(sample.rgb * resolve_params.exposure.x, resolve_params.modes.x));
        neighbors[i] = y;
        low = min(low, y);
        high = max(high, y);
        sum += y;
    }
    // At an opaque material boundary alpha is still one. Preserve the
    // subpixel color mix there instead of sharpening it into a staircase.
    let span = high - low;
    let detail = smoothstep(0.025, 0.10, span) * (1.0 - smoothstep(0.10, 0.22, span));
    let weight = resolve_params.exposure.y * detail;
    let residual = center - 0.25 * sum;
    var delta = clamp(residual * weight, max(low - center, -0.055), min(high - center, 0.055));
    if !realtime {
        // The host only enables detail on a planar source after final denoising.
        // A thin line turns back on both sides along one axis. A step has
        // no turn, and an isolated speck turns equally along both axes.
        let slopes = (center - neighbors) * sign(residual);
        let turns = max(min(slopes.xz, slopes.yw), vec2<f32>(0.0));
        let ridge = max(turns.x, turns.y);
        let direction = smoothstep(0.012, 0.045, abs(turns.x - turns.y));
        let support = direction * (1.0 - smoothstep(0.30, 0.60, ridge));
        // Axial taps alone cannot distinguish a diagonal thread from a speck.
        // Look for a two-sided ridge across the thread and continuity along it.
        var corners: vec4<f32>;
        let diagonals = array(vec2<i32>(-1, -1), vec2<i32>(1, -1), vec2<i32>(1, 1), vec2<i32>(-1, 1));
        for (var i = 0; i < 4; i++) {
            var ignored: vec3<f32>;
            let sample = load_accum_texel(clamp(ip + diagonals[i], vec2<i32>(0), last),
                false, false, &ignored);
            if composite && sample.a < 1.0 {
                return rgb;
            }
            corners[i] = detail_brightness(resolve_display(sample.rgb * resolve_params.exposure.x, resolve_params.modes.x));
        }
        let diag_slopes = (center - corners) * sign(residual);
        let diag_turns = min(diag_slopes.xy, diag_slopes.zw);
        // Use the strongest two-sided contrast and the lowest average
        // deviation on any axis. Equal values cancel on an isolated point.
        let across = max(ridge, max(diag_turns.x, diag_turns.y));
        let axial_cost = 0.5 * (abs(slopes.xz) + abs(slopes.yw));
        let diag_cost = 0.5 * (abs(diag_slopes.xy) + abs(diag_slopes.zw));
        let costs = min(axial_cost, diag_cost);
        let along = min(costs.x, costs.y);
        let line = max(across - along, 0.0);
        let cmin = min(corners.xy, corners.zw);
        let cmax = max(corners.xy, corners.zw);
        let range = max(high, max(cmax.x, cmax.y)) - min(low, min(cmin.x, cmin.y));
        // Fade out weak evidence and high-contrast 3x3 neighborhoods.
        let fade = smoothstep(0.006, 0.025, line) * (1.0 - smoothstep(0.18, 0.34, range));
        let thread = fade * min(7.0 * abs(residual), 6.0 * line);

        // Bound the excursion and keep dark lines off black.
        let limit = min(0.10, 0.45 * center);
        let boost = support * min(5.0 * abs(residual), 3.5 * ridge);
        delta = sign(residual) * max(abs(delta), min(limit, resolve_params.exposure.y * max(boost, thread)));
    }
    let gain = 1.0 + delta / max(center, 0.04);
    let peak = max(rgb.r, max(rgb.g, rgb.b));
    return rgb * min(gain * gain, 1.0 / max(peak, 0.001));
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let profile = resolve_params.modes.x;
    let bg_mode = resolve_params.modes.y;
    let debug_mode = resolve_params.modes.z;
    let has_catcher = (resolve_params.modes.w & 1u) != 0u;
    let encode_srgb = (resolve_params.modes.w & 2u) != 0u;
    let use_denoised = (resolve_params.modes.w & 4u) != 0u;
    let scale = resolve_params.exposure.x;

    var cat = vec3<f32>(0.0);
    let mean = sample_accum(position.xy, has_catcher, use_denoised, &cat);

    let composite = debug_mode == 0u && bg_mode != 0u;
    let coverage = select(1.0, clamp(mean.a, 0.0, 1.0), composite);
    let shadow_opacity = clamp(resolve_params.bg_top.w, 0.0, 1.0);
    var shadow = 0.0;
    if composite && has_catcher && cat.x > 0.0 {
        shadow = cat.z * clamp(cat.y / cat.x, 0.0, 1.0) * shadow_opacity;
    }

    var fg_linear = vec3<f32>(0.0);
    if coverage > 0.0 {
        fg_linear = max(mean.rgb / coverage, vec3<f32>(0.0));
    }

    var mapped = clamp(mean.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if debug_mode == 0u {
        mapped = resolve_display(fg_linear * scale, profile);
        if resolve_params.exposure.y > 0.0 && coverage == 1.0 {
            mapped = sharpen_detail(vec2<i32>(position.xy), mapped, composite);
        }
    }

    var out_rgb = mapped;
    var out_alpha = 1.0;
    if composite {
        if bg_mode == 4u {
            out_alpha = min(coverage + shadow, 1.0);
            out_rgb = coverage * mapped;
        } else if bg_mode == 5u {
            let dst_size = vec2<f32>(f32(max(resolve_params.sizes.z, 1u)), f32(max(resolve_params.sizes.w, 1u)));
            let uv = clamp(position.xy / dst_size, vec2<f32>(0.0), vec2<f32>(1.0));
            var bg_rgb = mix(resolve_params.bg_top.rgb, resolve_params.bg_bottom.rgb, uv.y);
            let vig_strength = clamp(resolve_params.bg_bottom.w, 0.0, 1.0);
            if vig_strength > 0.0 {
                let d = uv - vec2<f32>(0.5, 0.45);
                let vig = 1.0 - vig_strength * clamp(dot(d, d) * 1.6, 0.0, 1.0);
                bg_rgb = bg_rgb * max(vig, 0.0);
            }
            out_rgb = coverage * mapped + max(1.0 - coverage - shadow, 0.0) * bg_rgb;
            out_alpha = 1.0;
        } else {
            var bg_val = 0.0;
            if bg_mode == 1u {
                bg_val = 1.0;
            } else if bg_mode == 2u {
                bg_val = 0.18;
            }
            out_rgb = coverage * mapped + max(1.0 - coverage - shadow, 0.0) * vec3<f32>(bg_val);
            out_alpha = 1.0;
        }
    }

    if encode_srgb {
        if composite && bg_mode == 4u {
            let straight = select(vec3<f32>(0.0), out_rgb / out_alpha, out_alpha > 0.0);
            let enc = vec3<f32>(
                linear_to_srgb_channel(straight.x),
                linear_to_srgb_channel(straight.y),
                linear_to_srgb_channel(straight.z),
            );
            out_rgb = enc * out_alpha;
        } else {
            out_rgb = vec3<f32>(
                linear_to_srgb_channel(out_rgb.x),
                linear_to_srgb_channel(out_rgb.y),
                linear_to_srgb_channel(out_rgb.z),
            );
        }
    }

    return vec4<f32>(out_rgb, out_alpha);
}
