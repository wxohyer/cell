// Compact rotated OBB capsule wire shader with zero-loop single `sdSegment`,
// dual-stage Early-Z depth deduplication (Sub-pass A solid core depthWrite:true,
// Sub-pass B AA feather + teardrop pulse orb depthWrite:false), and Premultiplied Alpha.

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
    taper_and_alpha: vec2<f32>,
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
    @location(4) @interpolate(flat) half_w_and_alpha: vec2<f32>,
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

fn encode_pma(linear_rgb: vec3<f32>, alpha: f32) -> vec4<f32> {
    let a = clamp(alpha, 0.0, 1.0);
    let encoded = linear_to_srgb(clamp(linear_rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    let rgb = mix(linear_rgb, encoded, camera.stretch_flags.z);
    return vec4<f32>(rgb * a, a);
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

    let a_scr = world_to_screen(seg.a_pos);
    let b_scr = world_to_screen(seg.b_pos);

    let is_exec = (seg.flags & WIRE_FLAG_EXEC_FLOW) != 0u;
    let is_selected = (seg.flags & WIRE_FLAG_SELECTED) != 0u;
    let is_hovered = (seg.flags & WIRE_FLAG_HOVERED) != 0u;
    let is_error = (seg.flags & WIRE_FLAG_ERROR) != 0u;
    let is_orb_layer = (seg.flags & WIRE_FLAG_ORB_LAYER) != 0u;
    let is_dimmed = (seg.flags & WIRE_FLAG_DIMMED) != 0u;

    let exec_mul = select(1.0, theme.style_flags.y, is_exec);
    let sel_mul = select(1.0, 1.25, is_selected || is_error);
    let hov_mul = select(1.0, 1.12, is_hovered && !is_selected);
    // Keep wires readable at extreme zoom-out without blowing up on zoom-in.
    let zoom_width_scale = clamp(pow(zoom, 0.55), 0.55, 2.25);
    let half_w = max(seg.width_z.x * theme.metrics.x * exec_mul * sel_mul * hov_mul * zoom_width_scale, 0.65);

    let sigma = max(theme.metrics.y, 0.35);
    let orb_r = max(theme.metrics.z * clamp(sqrt(zoom), 0.6, 1.6), 2.0);
    let pad = select(
        select(sigma * 3.0 + 1.5, orb_r * 2.5 + sigma * 2.0, is_orb_layer),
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
        let boost = select(vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(0.05, 0.08, 0.14), theme.style_flags.z > 0.5);
        linear_rgb = mix(linear_rgb, boost, 0.22);
    }

    if (is_dimmed) {
        base_a *= 0.28;
    }

    let raw_glow = unpack4x8unorm(seg.glow_color_rgba8);
    var glow_rgb = srgb_to_linear(raw_glow.rgb);
    if (is_error) {
        glow_rgb = theme.error_color.rgb;
    }

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc, clamp(seg.width_z.y, 0.001, 0.999), 1.0);
    out.screen_p = screen_p;
    out.screen_a = a_scr;
    out.screen_b = b_scr;
    out.u_range = seg.u_range;
    out.half_w_and_alpha = vec2<f32>(half_w, clamp(base_a, 0.0, 1.0));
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

// Single zero-loop analytical capsule distance + projection parameter `h in [0, 1]`
// with strict `baba > 1e-6` zero-division guard.
fn sd_segment_with_h(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let pa = p - a;
    let ba = b - a;
    let baba = dot(ba, ba);
    let safe_baba = max(baba, 1e-6);
    let h = select(0.0, clamp(dot(pa, ba) / safe_baba, 0.0, 1.0), baba > 1e-6);
    let d = length(pa - ba * h);
    return vec2<f32>(d, h);
}

// Sub-pass A: Solid opaque core writes `Depth24Plus` so overlapping segments of the
// same wire never double-blend at joints, and higher-priority selected wires win cleanly.
@fragment
fn fs_core(inp: VsOut) -> @location(0) vec4<f32> {
    let dh = sd_segment_with_h(inp.screen_p, inp.screen_a, inp.screen_b);
    let dist = dh.x;
    let half_w = inp.half_w_and_alpha.x;
    let alpha = inp.half_w_and_alpha.y;

    // Preview/dimmed translucent wires skip solid depth write so underlying wires remain visible.
    if (alpha < 0.92 || dist > max(half_w - 0.35, 0.15)) {
        discard;
    }

    let is_light = theme.style_flags.z > 0.5;
    let core_tint = select(
        mix(inp.base_color.rgb, vec3<f32>(1.0), 0.06),
        inp.base_color.rgb * 0.96,
        is_light,
    );
    return encode_pma(core_tint, alpha);
}

// Sub-pass B: AA feather edge + teardrop pulse orb glow (`depthWrite: false`, `LessEqual`).
@fragment
fn fs_feather_orb(inp: VsOut) -> @location(0) vec4<f32> {
    let dh = sd_segment_with_h(inp.screen_p, inp.screen_a, inp.screen_b);
    let dist = dh.x;
    let h = dh.y;
    let u = mix(inp.u_range.x, inp.u_range.y, h);

    let half_w = inp.half_w_and_alpha.x;
    let base_alpha = inp.half_w_and_alpha.y;
    let sigma = max(theme.metrics.y, 0.35);
    let is_orb_layer = (inp.flags & WIRE_FLAG_ORB_LAYER) != 0u;
    let is_preview = (inp.flags & WIRE_FLAG_PREVIEW) != 0u;
    let is_error = (inp.flags & WIRE_FLAG_ERROR) != 0u;
    let is_light = theme.style_flags.z > 0.5;

    var out_rgb = vec3<f32>(0.0);
    var out_a = 0.0;

    if (!is_orb_layer) {
        // Smooth AA wire edge + subtle outer halo for error/selected wires.
        let aa_cov = 1.0 - smoothstep(half_w - 0.55, half_w + sigma, dist);
        var wire_a = aa_cov * base_alpha;
        if (is_preview) {
            let dash = fract(u * 24.0 - theme.style_flags.w * 1.4);
            let dash_mask = smoothstep(0.05, 0.14, dash) * (1.0 - smoothstep(0.58, 0.68, dash));
            wire_a *= (0.35 + 0.65 * dash_mask);
        }
        if (is_error) {
            let pulse = 0.65 + 0.35 * sin(theme.style_flags.w * 6.0);
            let halo = exp(-max(dist - half_w, 0.0) * 0.55) * 0.38 * pulse;
            out_rgb = mix(inp.base_color.rgb, theme.error_color.rgb, 0.7);
            out_a = clamp(max(wire_a, halo), 0.0, 1.0);
        } else {
            out_rgb = inp.base_color.rgb;
            out_a = wire_a;
        }
        if (out_a <= 0.002) {
            discard;
        }
        return encode_pma(out_rgb, out_a);
    }

    // Decoupled Orb Layer: teardrop-tapered pulse tail + bright glowing orb head.
    let pulse_u = inp.pulse_params.x;
    let pulse_strength = inp.pulse_params.y;
    if (pulse_u < 0.0 || pulse_strength <= 0.001) {
        discard;
    }

    let tail_len = max(theme.metrics.w, 0.02);
    let head_len = min(tail_len * 0.18, 0.03);
    let delta_u = pulse_u - u;

    var longitudinal = 0.0;
    var radial_scale = 1.0;
    if (delta_u >= 0.0 && delta_u <= tail_len) {
        // Teardrop taper behind orb head: widest near head, smoothly narrowing to 0 at tail end.
        let t = max(1.0 - delta_u / tail_len, 1e-4);
        longitudinal = pow(t, 1.65);
        radial_scale = 0.25 + 0.85 * pow(t, 0.75);
    } else if (delta_u < 0.0 && -delta_u <= head_len) {
        let t = max(1.0 - (-delta_u) / head_len, 1e-4);
        longitudinal = pow(t, 1.2);
        radial_scale = 0.65 + 0.35 * t;
    } else {
        discard;
    }

    let zoom = max(camera.viewport.w, 1e-4);
    let orb_r = max(theme.metrics.z * clamp(sqrt(zoom), 0.6, 1.6), 2.0) * radial_scale;
    let radial = exp(-(dist * dist) / max(orb_r * orb_r * 0.42, 0.25));
    let e0 = half_w * 0.6;
    let e1 = max(orb_r * 0.58, e0 + 0.25);
    let hot_core = 1.0 - smoothstep(e0, e1, dist);
    let glow_a = clamp((radial * 0.68 + hot_core * 0.55) * longitudinal * pulse_strength * base_alpha, 0.0, 1.0);
    if (glow_a <= 0.003) {
        discard;
    }

    // On light themes keep orb saturated instead of washing to pure white.
    let core_white = select(vec3<f32>(1.0, 1.0, 1.0), mix(inp.glow_color.rgb, vec3<f32>(1.0), 0.45), is_light);
    let orb_rgb = mix(inp.glow_color.rgb, core_white, hot_core * 0.65);
    return encode_pma(orb_rgb, glow_a);
}
