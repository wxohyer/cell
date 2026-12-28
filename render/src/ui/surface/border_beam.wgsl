// Sparse Class-C animated BorderBeam overlay shader.
// Pure WGSL (Capabilities::empty() safe), zero reversed smoothstep, protected pow bases.

struct SurfaceGlobals {
    viewport_and_dpi: vec4<f32>, // (width_px, height_px, dpi, time_sec)
    flags: vec4<f32>,            // (pma_srgb_mode > 1.5 ? sRGB : linear, reduced_motion, tx, ty)
};

struct BorderBeamInstance {
    rect: vec4<f32>,      // (cx, cy, half_w, half_h)
    radii: vec4<f32>,     // (tl, tr, br, bl)
    params: vec4<f32>,    // (width_px, speed_rps, tail_ratio, phase_offset)
    clip_rect: vec4<f32>, // (min_x, min_y, max_x, max_y); max_x < min_x = unclipped
    colors: vec4<u32>,    // (color_from_rgba8, color_to_rgba8, squircle_f32_bits, 0)
};

@group(0) @binding(0) var<uniform> globals: SurfaceGlobals;
@group(0) @binding(1) var<storage, read> instances: array<BorderBeamInstance>;
@group(0) @binding(2) var<storage, read> instance_depths: array<f32>;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) screen_pos: vec2<f32>,
    @location(2) @interpolate(flat) inst_idx: u32,
};

fn sd_rounded_box_squircle(p: vec2<f32>, b: vec2<f32>, r: vec4<f32>, squircle: f32) -> f32 {
    let rx = select(r.xw, r.yz, p.x > 0.0);
    let rad = clamp(select(rx.x, rx.y, p.y > 0.0), 0.0, min(b.x, b.y));
    let q = abs(p) - b + vec2<f32>(rad, rad);
    let q_pos = max(q, vec2<f32>(0.0, 0.0));
    let inside_dist = min(max(q.x, q.y), 0.0);
    var corner_dist = length(q_pos);
    if squircle > 0.005 {
        let has_outer = max(q_pos.x, q_pos.y) > 0.0;
        let exp_n = 2.0 + squircle * 2.8;
        let px = pow(max(q_pos.x, 0.0001), exp_n);
        let py = pow(max(q_pos.y, 0.0001), exp_n);
        let ln_dist = pow(max(px + py, 0.0001), 1.0 / exp_n);
        corner_dist = select(0.0, ln_dist, has_outer);
    }
    return corner_dist + inside_dist - rad;
}

@vertex
fn vs_main(
    @builtin(vertex_index) v_idx: u32,
    @builtin(instance_index) inst_idx: u32,
) -> VertexOut {
    var quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let inst = instances[inst_idx];
    let pad = max(inst.params.x * 3.0 + 4.0, 8.0);
    let half_ext = inst.rect.zw + vec2<f32>(pad, pad);
    let local_pos = quad[v_idx] * half_ext;
    let screen_pos = inst.rect.xy + local_pos;
    let translated_pos = screen_pos + globals.flags.zw;

    let vp = max(globals.viewport_and_dpi.xy, vec2<f32>(1.0, 1.0));
    let ndc_x = (translated_pos.x / vp.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (translated_pos.y / vp.y) * 2.0;

    var out: VertexOut;
    out.position = vec4<f32>(ndc_x, ndc_y, instance_depths[inst_idx], 1.0);
    out.local_pos = local_pos;
    out.screen_pos = screen_pos;
    out.inst_idx = inst_idx;
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let inst = instances[in.inst_idx];

    // Respect optional scissor clip rectangle.
    if inst.clip_rect.z >= inst.clip_rect.x && inst.clip_rect.w >= inst.clip_rect.y {
        if in.screen_pos.x < inst.clip_rect.x || in.screen_pos.x > inst.clip_rect.z
            || in.screen_pos.y < inst.clip_rect.y || in.screen_pos.y > inst.clip_rect.w {
            discard;
        }
    }

    let half_size = max(inst.rect.zw, vec2<f32>(1.0, 1.0));
    let max_r = min(half_size.x, half_size.y);
    let radii = clamp(inst.radii, vec4<f32>(0.0), vec4<f32>(max_r));
    let squircle = clamp(bitcast<f32>(inst.colors.z), 0.0, 1.0);
    let d = sd_rounded_box_squircle(in.local_pos, half_size, radii, squircle);

    let width_px = max(inst.params.x, 0.5);
    let half_w = width_px * 0.5;
    let aa = 1.0;

    // Core crisp border ring + soft outer glow halo.
    let dist_from_edge = abs(d);
    let ring_alpha = 1.0 - smoothstep(max(half_w - aa, 0.0), half_w + aa, dist_from_edge);
    let halo_alpha = exp(-dist_from_edge / max(width_px * 1.6, 1.0)) * 0.35;

    // Aspect-normalized perimeter parameter in [0, 1) so wide/tall cards sweep smoothly.
    let two_pi = 6.28318530718;
    let angle = atan2(in.local_pos.y / half_size.y, in.local_pos.x / half_size.x);
    let norm_angle = fract(angle / two_pi + 1.0);
    let head_pos = fract(globals.viewport_and_dpi.w * inst.params.y + inst.params.w);
    // Distance behind the moving head along [0, 1).
    let behind = fract(head_pos - norm_angle + 1.0);

    let tail_len = clamp(inst.params.z, 0.05, 0.95);
    let tail_t = clamp(1.0 - behind / tail_len, 0.0, 1.0);
    let tail_falloff = pow(max(tail_t, 0.0001), 1.8) * step(behind, tail_len);

    // Subtle soft head cap so the leading edge never snaps sharply.
    let head_soft = 1.0 - smoothstep(0.0, 0.012, 1.0 - behind);
    let beam_intensity = max(tail_falloff, head_soft * 0.65);

    let c_from = unpack4x8unorm(inst.colors.x);
    let c_to = unpack4x8unorm(inst.colors.y);
    // Keep the soft head cap (behind near 1.0) in the leading color c_from so there is
    // no hard tail-color diagonal seam right ahead of the beam head.
    let color_t = select(tail_t, 1.0, behind > 0.5);
    let beam_rgb = mix(c_to.rgb, c_from.rgb, color_t);
    let beam_a = mix(c_to.a, c_from.a, color_t);

    let alpha = clamp((ring_alpha + halo_alpha) * beam_intensity * beam_a, 0.0, 1.0);
    if alpha <= 0.001 {
        discard;
    }
    let lin_lo = beam_rgb / 12.92;
    let lin_hi = pow(max((beam_rgb + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    let lin_rgb = select(lin_hi, lin_lo, beam_rgb <= vec3<f32>(0.04045));
    let final_rgb = select(beam_rgb, lin_rgb, globals.flags.x > 1.5);
    return vec4<f32>(final_rgb * alpha, alpha);
}
