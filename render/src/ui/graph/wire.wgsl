// Compact rotated OBB capsule wire shader with zero-loop single `sdSegment`,
// symmetric `fwidth(dist)` analytical AA, single-pass `erf()` Gaussian outer glow,
// true screen-space circular teardrop pulse orbs, and zero-seam `BlendOperation::Max`
// wire-layer compositing (plus dual-stage Early-Z / PMA fallback entry points).

struct GraphCameraUniform {
    viewport: vec4<f32>,      // (viewport_w, viewport_h, dpr, zoom)
    pan_origin: vec4<f32>,    // (view_origin_x, view_origin_y, stretch_pivot_x, stretch_pivot_y)
    stretch_flags: vec4<f32>, // (stretch_scale_x, stretch_scale_y, output_srgb_flag, _reserved)
};

struct WireThemeUniform {
    default_color: vec4<f32>,
    selected_color: vec4<f32>,
    error_color: vec4<f32>,
    metrics: vec4<f32>,       // (width_scale, feather_sigma_px, orb_radius_px, orb_tail_length)
    style_flags: vec4<f32>,   // (curve_tension, exec_width_mul, is_light_theme, time_sec)
};

struct WireSegInstance {
    a_pos: vec2<f32>,
    b_pos: vec2<f32>,
    u_range: vec2<f32>,
    width_z: vec2<f32>,
    color_rgba8: u32,
    glow_color_rgba8: u32,
    pulse_params: vec2<f32>,
    flags: u32,
    wire_id_lo: u32,
    taper_and_alpha: vec2<f32>, // x: total_wire_arc_len_world, y: opacity
};

const WIRE_FLAG_SELECTED: u32 = 1u << 0u;
const WIRE_FLAG_HOVERED: u32 = 1u << 1u;
const WIRE_FLAG_ERROR: u32 = 1u << 2u;
const WIRE_FLAG_EXEC_FLOW: u32 = 1u << 3u;
const WIRE_FLAG_ORB_LAYER: u32 = 1u << 4u;
const WIRE_FLAG_DIMMED: u32 = 1u << 5u;
const WIRE_FLAG_PREVIEW: u32 = 1u << 6u;

@group(0) @binding(0)
var<uniform> camera: GraphCameraUniform;

@group(0) @binding(1)
var<uniform> theme: WireThemeUniform;

@group(0) @binding(2)
var<storage, read> segments: array<WireSegInstance>;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) screen_p: vec2<f32>,
    @location(1) @interpolate(flat) screen_a: vec2<f32>,
    @location(2) @interpolate(flat) screen_b: vec2<f32>,
    @location(3) @interpolate(flat) u_range: vec2<f32>,
    @location(4) @interpolate(flat) half_w_alpha_len: vec3<f32>, // (half_w, alpha, wire_len_world)
    @location(5) @interpolate(flat) pulse_params: vec2<f32>,
    @location(6) @interpolate(flat) base_color: vec4<f32>,
    @location(7) @interpolate(flat) glow_color: vec4<f32>,
    @location(8) @interpolate(flat) flags: u32,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow(max((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0001)), vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(max(c, vec3<f32>(1e-4)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

// Abramowitz & Stegun 7.1.26 analytical error-function approximation for Gaussian outer glow.
fn approx_erf(x: f32) -> f32 {
    let s = sign(x);
    let a = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-a * a);
    return s * y;
}

fn encode_pma(linear_rgb: vec3<f32>, alpha: f32) -> vec4<f32> {
    let a = clamp(alpha, 0.0, 1.0);
    let clamped = clamp(linear_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let encoded = linear_to_srgb(clamped);
    let rgb = mix(clamped, encoded, camera.stretch_flags.z);
    return vec4<f32>(rgb * a, a);
}

// Encodes an already-premultiplied linear RGB + alpha pair into either linear PMA or sRGB PMA.
fn encode_premul_linear(premul_linear: vec3<f32>, alpha: f32) -> vec4<f32> {
    let a = clamp(alpha, 0.0, 1.0);
    let lin = clamp(premul_linear, vec3<f32>(0.0), vec3<f32>(1.0));
    if (camera.stretch_flags.z <= 0.5) {
        return vec4<f32>(lin, a);
    }
    let straight = clamp(lin / max(a, 1e-4), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(linear_to_srgb(straight) * a, a);
}

fn world_to_screen(world_pos: vec2<f32>) -> vec2<f32> {
    let zoom = max(camera.viewport.w, 1e-4);
    let base = (world_pos - camera.pan_origin.xy) * zoom;
    let pivot = camera.pan_origin.zw;
    let stretch = camera.stretch_flags.xy;
    return (base - pivot) * stretch + pivot;
}

fn build_vs_out(vid: u32, iid: u32, is_core_pass: bool) -> VsOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let corner = quad[vid];
    let seg = segments[iid];
    if (seg.taper_and_alpha.y <= 0.0001) {
        var culled: VsOut;
        culled.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return culled;
    }
    let dims = max(camera.viewport.xy, vec2<f32>(1.0, 1.0));
    let zoom = max(camera.viewport.w, 1e-4);
    let is_light = theme.style_flags.z > 0.5;

    let a_scr = world_to_screen(seg.a_pos);
    let b_scr = world_to_screen(seg.b_pos);

    let is_exec = (seg.flags & WIRE_FLAG_EXEC_FLOW) != 0u;
    let is_selected = (seg.flags & WIRE_FLAG_SELECTED) != 0u;
    let is_hovered = (seg.flags & WIRE_FLAG_HOVERED) != 0u;
    let is_error = (seg.flags & WIRE_FLAG_ERROR) != 0u;
    let is_orb_layer = (seg.flags & WIRE_FLAG_ORB_LAYER) != 0u;
    let is_dimmed = (seg.flags & WIRE_FLAG_DIMMED) != 0u;

    let exec_mul = select(1.0, theme.style_flags.y, is_exec);
    let sel_mul = select(1.0, 1.24, is_selected || is_error);
    let hov_mul = select(1.0, 1.12, is_hovered && !is_selected);
    // Keep wires readable at extreme zoom-out without blowing up on zoom-in.
    let zoom_width_scale = clamp(pow(zoom, 0.55), 0.55, 2.25);
    let half_w = max(seg.width_z.x * theme.metrics.x * exec_mul * sel_mul * hov_mul * zoom_width_scale, 0.65);

    let sigma = max(theme.metrics.y, 0.35);
    let glow_sigma = select(6.2, 3.6, is_light) * clamp(sqrt(zoom), 0.65, 1.35);
    let orb_r = max(theme.metrics.z * clamp(sqrt(zoom), 0.6, 1.55), 2.0);
    let base_pad = max(sigma * 2.2 + 2.0, glow_sigma * 2.5 + 2.0);
    let pad = select(
        select(base_pad, max(orb_r * 3.4 + sigma * 2.0 + 3.0, base_pad), is_orb_layer),
        0.75,
        is_core_pass,
    );
    let expand = half_w + pad;

    let ba = b_scr - a_scr;
    let baba = dot(ba, ba);
    let dir = select(vec2<f32>(1.0, 0.0), ba * inverseSqrt(max(baba, 1e-6)), baba > 1e-6);
    let normal = vec2<f32>(-dir.y, dir.x);
    let seg_len = select(0.0, sqrt(baba), baba > 1e-6);
    let center = (a_scr + b_scr) * 0.5;
    let half_len = seg_len * 0.5 + expand;

    let screen_p = center + dir * (corner.x * half_len) + normal * (corner.y * expand);
    let ndc = vec2<f32>(
        (screen_p.x / dims.x) * 2.0 - 1.0,
        1.0 - (screen_p.y / dims.y) * 2.0,
    );

    let raw_rgba = unpack4x8unorm(seg.color_rgba8);
    var linear_rgb = srgb_to_linear(raw_rgba.rgb);
    var base_a = raw_rgba.a * seg.taper_and_alpha.y;

    if (is_error) {
        linear_rgb = mix(linear_rgb, theme.error_color.rgb, 0.85);
    } else if (is_selected) {
        linear_rgb = mix(linear_rgb, theme.selected_color.rgb, 0.55);
    } else if (is_hovered) {
        let boost = select(vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(0.05, 0.08, 0.14), is_light);
        linear_rgb = mix(linear_rgb, boost, 0.20);
    }

    if (is_dimmed) {
        base_a *= 0.28;
    }

    let raw_glow = unpack4x8unorm(seg.glow_color_rgba8);
    var glow_rgb = srgb_to_linear(raw_glow.rgb);
    if (is_error) {
        glow_rgb = theme.error_color.rgb;
    } else if (is_selected) {
        glow_rgb = mix(glow_rgb, theme.selected_color.rgb, 0.60);
    }

    let wire_len_world = max(seg.taper_and_alpha.x, 1.0);

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, clamp(seg.width_z.y, 0.001, 0.999), 1.0);
    out.screen_p = screen_p;
    out.screen_a = a_scr;
    out.screen_b = b_scr;
    out.u_range = seg.u_range;
    out.half_w_alpha_len = vec3<f32>(half_w, clamp(base_a, 0.0, 1.0), wire_len_world);
    out.pulse_params = seg.pulse_params;
    out.base_color = vec4<f32>(linear_rgb, raw_rgba.a);
    out.glow_color = vec4<f32>(glow_rgb, raw_glow.a);
    out.flags = seg.flags;
    return out;
}

@vertex
fn vs_core(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    return build_vs_out(vid, iid, true);
}

@vertex
fn vs_feather_orb(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VsOut {
    return build_vs_out(vid, iid, false);
}

// Single zero-loop analytical capsule distance + clamped `h in [0, 1]` + unclamped `h_raw`
// with strict `baba > 1e-6` zero-division guard.
fn sd_segment_with_h(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec3<f32> {
    let pa = p - a;
    let ba = b - a;
    let baba = dot(ba, ba);
    let safe_baba = max(baba, 1e-6);
    let h_raw = select(0.0, dot(pa, ba) / safe_baba, baba > 1e-6);
    let h = clamp(h_raw, 0.0, 1.0);
    let d = length(pa - ba * h);
    return vec3<f32>(d, h, h_raw);
}

// Sub-pass A：实心不透明芯线写入 Depth24Plus（按 depth_z 正确层级覆盖，杜绝异色交叉变色与同线芯线重绘）。
@fragment
fn fs_core(inp: VsOut) -> @location(0) vec4<f32> {
    let is_orb_layer = (inp.flags & WIRE_FLAG_ORB_LAYER) != 0u;
    let is_preview = (inp.flags & WIRE_FLAG_PREVIEW) != 0u;
    let alpha = inp.half_w_alpha_len.y;
    if (is_orb_layer || is_preview || alpha < 0.92) {
        discard;
    }

    let dh = sd_segment_with_h(inp.screen_p, inp.screen_a, inp.screen_b);
    let dist = dh.x;
    let half_w = inp.half_w_alpha_len.x;
    let sigma = max(theme.metrics.y, 0.35);
    let dpr = max(camera.viewport.z, 1.0);
    let fw = max(fwidth(dist), 0.75 / dpr);
    let aa = max(sigma, fw);
    // 严格停在 AA 内边界 `half_w - aa * 0.5`，与 Sub-pass B 外圈羽化无缝衔接。
    if (dist > max(half_w - aa * 0.5, 0.15)) {
        discard;
    }

    let is_selected = (inp.flags & WIRE_FLAG_SELECTED) != 0u;
    let is_hovered = (inp.flags & WIRE_FLAG_HOVERED) != 0u;
    let is_error = (inp.flags & WIRE_FLAG_ERROR) != 0u;
    let is_light = theme.style_flags.z > 0.5;

    var core_bright = 0.94;
    if (is_error) {
        core_bright = 1.18;
    } else if (is_selected) {
        core_bright = 1.20;
    } else if (is_hovered) {
        core_bright = 1.08;
    }

    let center_hl = exp(-(dist * dist) / max(half_w * half_w * 0.38, 0.30)) * select(0.18, 0.05, is_light);
    let white_mix = clamp(
        select(
            select(0.06, 0.24, is_selected),
            select(0.0, 0.06, is_selected),
            is_light,
        ) + center_hl,
        0.0,
        0.45,
    );
    let core_rgb = mix(inp.base_color.rgb, vec3<f32>(1.0), white_mix) * select(core_bright, 1.0, is_light);
    let out_rgb = clamp(core_rgb * alpha, vec3<f32>(0.0), vec3<f32>(1.0));
    return encode_premul_linear(out_rgb, alpha);
}

// Primary single-pass analytical AA + erf() Gaussian outer glow + screen-space circular teardrop orb.
// Designed for `BlendOperation::Max` into the transparent offscreen wire layer so adjacent segment
// joints perform exact capsule union (`min(d_i, d_{i+1})`) with zero double-blending or seams.
@fragment
fn fs_feather_orb(inp: VsOut) -> @location(0) vec4<f32> {
    let dh = sd_segment_with_h(inp.screen_p, inp.screen_a, inp.screen_b);
    let dist = dh.x;
    let h = dh.y;
    let h_raw = dh.z;
    let seg_du = max(inp.u_range.y - inp.u_range.x, 1e-6);
    let u = mix(inp.u_range.x, inp.u_range.y, h);

    let half_w = inp.half_w_alpha_len.x;
    let base_alpha = inp.half_w_alpha_len.y;
    let sigma = max(theme.metrics.y, 0.35);
    let dpr = max(camera.viewport.z, 1.0);
    let zoom = max(camera.viewport.w, 1e-4);

    let is_orb_layer = (inp.flags & WIRE_FLAG_ORB_LAYER) != 0u;
    let is_preview = (inp.flags & WIRE_FLAG_PREVIEW) != 0u;
    let is_selected = (inp.flags & WIRE_FLAG_SELECTED) != 0u;
    let is_hovered = (inp.flags & WIRE_FLAG_HOVERED) != 0u;
    let is_error = (inp.flags & WIRE_FLAG_ERROR) != 0u;
    let is_light = theme.style_flags.z > 0.5;

    let end_fade = smoothstep(0.0, 0.025, u) * (1.0 - smoothstep(0.975, 1.0, u));

    if (!is_orb_layer) {
        // Symmetric fwidth()-floored analytical AA centered exactly on `half_w`.
        let fw = max(fwidth(dist), 0.75 / dpr);
        let aa = max(sigma, fw);
        var core_a = (1.0 - smoothstep(half_w - aa * 0.5, half_w + aa * 0.5, dist)) * base_alpha;

        if (is_preview) {
            let dash = fract(u * 24.0 - theme.style_flags.w * 1.4);
            let dash_mask = smoothstep(0.05, 0.14, dash) * (1.0 - smoothstep(0.58, 0.68, dash));
            core_a *= (0.35 + 0.65 * dash_mask);
        }

        // State-driven brightness & restrained erf() Gaussian outer glow.
        var state_glow = 0.56;
        var core_bright = 0.94;
        if (is_error) {
            state_glow = 1.32 + 0.24 * sin(theme.style_flags.w * 4.2);
            core_bright = 1.18;
        } else if (is_selected) {
            state_glow = 1.35;
            core_bright = 1.20;
        } else if (is_hovered) {
            state_glow = 1.06;
            core_bright = 1.08;
        }

        let glow_sigma = select(6.2, 3.6, is_light) * clamp(sqrt(zoom), 0.65, 1.35);
        let inv_s = 1.0 / max(glow_sigma * 0.70710678, 0.5);
        let erf_band = 0.5 * (approx_erf((dist + half_w) * inv_s) - approx_erf((dist - half_w) * inv_s));
        let glow_cut = glow_sigma * 2.35 + half_w;
        let glow_win = 1.0 - smoothstep(glow_cut * 0.45, glow_cut, dist);
        let theme_glow_scale = select(
            0.46,
            select(0.07, 0.30, is_selected || is_hovered || is_error),
            is_light,
        );
        let glow_val = clamp(erf_band * glow_win * theme_glow_scale * state_glow * 0.50 * base_alpha, 0.0, 1.0);

        // Subtle centerline filament highlight gives wires crisp fiber-optic depth.
        let center_hl = exp(-(dist * dist) / max(half_w * half_w * 0.38, 0.30)) * select(0.18, 0.05, is_light);
        let white_mix = clamp(
            select(
                select(0.06, 0.24, is_selected),
                select(0.0, 0.06, is_selected),
                is_light,
            ) + center_hl,
            0.0,
            0.45,
        );
        let core_rgb = mix(inp.base_color.rgb, vec3<f32>(1.0), white_mix) * select(core_bright, 1.0, is_light);
        let glow_rgb = inp.glow_color.rgb * glow_val * (0.45 + 0.55 * end_fade);

        let out_rgb = clamp(core_rgb * core_a + glow_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        let out_a = clamp(max(core_a, glow_val * 0.62), 0.0, 1.0);
        if (out_a <= 0.002 && dot(out_rgb, out_rgb) < 1e-6) {
            discard;
        }
        return encode_premul_linear(out_rgb, out_a);
    }

    // Decoupled Orb Layer: exact screen-space SDF teardrop with compact-support Gaussian
    // bloom (zero visible OBB quad boundary) and backward-extrapolated tail `u` (zero
    // vertex-joint beads or jitter under BlendOperation::Max).
    let pulse_u = inp.pulse_params.x;
    let pulse_strength = inp.pulse_params.y;
    if (pulse_u < 0.0 || pulse_strength <= 0.001) {
        discard;
    }

    let tail_len = clamp(theme.metrics.w, 0.02, 0.85);
    let head_r = max(theme.metrics.z * clamp(sqrt(zoom), 0.6, 1.55), 1.8);
    let aa = max(max(sigma, 1.0 / dpr) * 1.10, head_r * 0.14);

    // 1. Exact circular head evaluated ONLY on the segment(s) containing `pulse_u`.
    let contains_head = (pulse_u >= inp.u_range.x) && (pulse_u <= inp.u_range.y);
    let t_head = clamp((pulse_u - inp.u_range.x) / seg_du, 0.0, 1.0);
    let head_pt = mix(inp.screen_a, inp.screen_b, t_head);
    let head_d = select(1e6, length(inp.screen_p - head_pt), contains_head);
    let d_head = head_d - head_r;
    let head_d_pos = max(d_head, 0.0);
    let head_end_fade = smoothstep(0.0, 0.045, pulse_u) * (1.0 - smoothstep(0.955, 1.0, pulse_u));
    let head_body = select(0.0, 1.0 - smoothstep(-aa * 0.5, aa * 0.5, d_head), contains_head) * head_end_fade;
    let head_halo_sigma = max(head_r * 0.82, 1.8);
    let head_halo_cut = max(head_r * 2.15, 4.0);
    let head_halo_win = 1.0 - smoothstep(head_halo_cut * 0.25, head_halo_cut, head_d_pos);
    let head_halo = select(
        0.0,
        exp(-(head_d_pos * head_d_pos) / (head_halo_sigma * head_halo_sigma * 2.0)) * head_halo_win,
        contains_head,
    ) * head_end_fade;
    let head_core = select(0.0, exp(-(head_d * head_d) / max(head_r * head_r * 0.42, 0.8)), contains_head) * head_end_fade;

    // 2. Tangent-continuous tapered teardrop tail (`0 <= delta_wrap <= tail_len`).
    //    Extrapolating `h_raw < 0` backward keeps `u_tail_eval` continuous across each
    //    polyline vertex so a segment's backward endcap never overrides the preceding
    //    segment with a brighter circular bead.
    let u_tail_eval = clamp(inp.u_range.x + min(h_raw, 1.0) * seg_du, 0.0, 1.0);
    let tail_end_fade = smoothstep(0.0, 0.045, u_tail_eval) * (1.0 - smoothstep(0.955, 1.0, u_tail_eval));
    let delta_wrap = fract(pulse_u - u_tail_eval);
    let in_tail = step(delta_wrap, tail_len);
    let u_tail = clamp(delta_wrap / tail_len, 0.0, 1.0);
    let tail_t = max(1.0 - u_tail, 1e-4);
    let r_t = head_r * pow(tail_t, 1.65);
    let d_tail = dist - r_t;
    let d_tail_pos = max(d_tail, 0.0);
    let tail_alpha = pow(tail_t, 0.90) * in_tail * tail_end_fade;
    let tail_body = (1.0 - smoothstep(-aa * 0.5, aa * 0.5, d_tail)) * tail_alpha;
    let tail_halo_sigma = max(r_t * 0.84 + 0.85, 1.6);
    let tail_halo_cut = max(r_t * 2.05 + 2.2, 4.0);
    let tail_halo_win = 1.0 - smoothstep(tail_halo_cut * 0.25, tail_halo_cut, d_tail_pos);
    let tail_halo = exp(-(d_tail_pos * d_tail_pos) / (tail_halo_sigma * tail_halo_sigma * 2.0))
        * tail_halo_win
        * tail_alpha
        * 0.78;
    let tail_core = exp(-(dist * dist) / max(r_t * r_t * 0.30, 0.35)) * pow(tail_t, 1.45) * in_tail * tail_end_fade;

    // 3. Exact SDF union across head & tail (and across polyline joints via BlendOperation::Max).
    let body = max(head_body, tail_body);
    let halo = max(head_halo, tail_halo);
    let hot_core = max(head_core, tail_core * 0.74);

    let state_boost = select(0.88, 1.0, is_selected || is_error);
    let raw_energy = (body * 0.94 + halo * 0.46) * pulse_strength * state_boost * base_alpha;
    if (raw_energy <= 0.003) {
        discard;
    }
    // Smooth exponential shoulder avoids flat white blow-out when orb radius or glow is high.
    let energy = 1.0 - exp(-raw_energy * 1.32);

    let warm_core = select(
        vec3<f32>(1.0, 0.99, 0.96),
        mix(inp.glow_color.rgb, vec3<f32>(1.0, 0.99, 0.96), 0.74),
        is_light,
    );
    let core_mix = clamp(hot_core * 0.86, 0.0, 0.90);
    let orb_rgb = mix(inp.glow_color.rgb, warm_core, core_mix);
    let out_rgb = clamp(orb_rgb * energy, vec3<f32>(0.0), vec3<f32>(1.0));
    let out_a = clamp(energy * 0.92, 0.0, 1.0);
    return encode_premul_linear(out_rgb, out_a);
}
