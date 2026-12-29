// Compact 32-byte instanced glyph shader matching `cell_graphics::GlyphInstanceCompact`.
// Outputs exact premultiplied alpha (`PREMULTIPLIED_ALPHA_BLENDING`) visually equivalent to `ui.wgsl`.

struct ScreenUniform {
    size: vec2<f32>,
    output_encoding: vec2<f32>,
    translation: vec2<f32>,
    _padding: vec2<f32>,
};

struct GlyphInstanceCompact {
    pos_x: f32,
    pos_y: f32,
    size_wh: u32,
    uv_min: u32,
    uv_max: u32,
    color_rgba8: u32,
    sdf_params: u32,
    clip_and_gamma: u32,
};

struct UiTransformSlot {
    offset: vec2<f32>,
    scale: vec2<f32>,
    origin: vec2<f32>,
    flags: u32,
    _pad: u32,
};

struct GlyphClipRect {
    min_pos: vec2<f32>,
    max_pos: vec2<f32>,
    radius: f32,
    transform_id: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0)
var<uniform> screen: ScreenUniform;

@group(0) @binding(2)
var<storage, read> transforms: array<UiTransformSlot>;

@group(1) @binding(0)
var glyph_texture: texture_2d<f32>;

@group(1) @binding(1)
var glyph_sampler: sampler;

@group(2) @binding(0)
var<storage, read> instances: array<GlyphInstanceCompact>;

@group(2) @binding(1)
var<storage, read> clips: array<GlyphClipRect>;

@group(2) @binding(2)
var<storage, read> depths: array<f32>;

struct VSOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) screen_pos: vec2<f32>,
    @location(3) @interpolate(flat) clip_min: vec2<f32>,
    @location(4) @interpolate(flat) clip_max: vec2<f32>,
    @location(5) @interpolate(flat) clip_radius: f32,
    @location(6) @interpolate(flat) glyph_params: vec4<f32>, // (mode, stem_darkening, px_range, gamma_exp)
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow(max((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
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

fn unpack_f16_bits(h: u32) -> f32 {
    let sign = (h & 0x8000u) << 16u;
    let exp = (h >> 10u) & 0x1fu;
    let mant = h & 0x03ffu;
    if exp == 0u {
        if mant == 0u {
            return bitcast<f32>(sign);
        }
        return select(1.0, -1.0, sign != 0u) * f32(mant) * 5.960464477539063e-8;
    }
    if exp == 31u {
        return bitcast<f32>(sign | 0x7f800000u | (mant << 13u));
    }
    let f_exp = (exp + 112u) << 23u;
    let f_mant = mant << 13u;
    return bitcast<f32>(sign | f_exp | f_mant);
}

fn unpack_f16x2_u32(packed: u32) -> vec2<f32> {
    return vec2<f32>(
        unpack_f16_bits(packed & 0xffffu),
        unpack_f16_bits((packed >> 16u) & 0xffffu),
    );
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> VSOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let corner = corners[vid];
    let inst = instances[iid];

    let size = unpack_f16x2_u32(inst.size_wh);
    let uv0 = unpack2x16unorm(inst.uv_min);
    let uv1 = unpack2x16unorm(inst.uv_max);

    let clip_idx = inst.clip_and_gamma & 0xFFFFu;
    let gamma_exp = f32((inst.clip_and_gamma >> 16u) & 0xFFFFu) / 16384.0;
    let clip = clips[clip_idx];
    let xform = transforms[clip.transform_id];

    let raw_pos = vec2<f32>(inst.pos_x, inst.pos_y) + corner * size;
    let local_pos = (raw_pos - xform.origin) * xform.scale + xform.origin + xform.offset;
    let pos = local_pos + screen.translation;
    let ndc = vec2<f32>(
        (pos.x / screen.size.x) * 2.0 - 1.0,
        1.0 - (pos.y / screen.size.y) * 2.0,
    );

    let srgb_rgba = unpack4x8unorm(inst.color_rgba8);
    let linear_rgb = srgb_to_linear(srgb_rgba.rgb);

    let mode = f32(inst.sdf_params & 0xFFu);
    let stem_darkening = f32((inst.sdf_params >> 8u) & 0xFFu) / 255.0;
    let px_range = f32((inst.sdf_params >> 16u) & 0xFFFFu) / 256.0;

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
    out.position = vec4<f32>(ndc, depths[iid], 1.0);
    out.color = vec4<f32>(linear_rgb, srgb_rgba.a);
    out.uv = mix(uv0, uv1, corner);
    out.screen_pos = pos;
    out.clip_min = cmin + screen.translation;
    out.clip_max = cmax + screen.translation;
    out.clip_radius = clip.radius;
    out.glyph_params = vec4<f32>(mode, stem_darkening, px_range, gamma_exp);
    return out;
}

@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {
    // Evaluate UV derivatives in uniform control flow before any discard.
    // For native 1:1 UI glyphs, snapping to exact texel centers eliminates both
    // bilinear blur and unorm16 UV quantization drift while keeping zoomed text smooth.
    let tex_dims = vec2<f32>(textureDimensions(glyph_texture));
    let uv_texel = input.uv * tex_dims;
    let d_texel = fwidth(uv_texel);
    let is_native_1to1 = abs(d_texel.x - 1.0) < 0.08 && abs(d_texel.y - 1.0) < 0.08;
    let snapped_uv = (floor(uv_texel) + vec2<f32>(0.5)) / tex_dims;
    let sample_uv = select(input.uv, snapped_uv, is_native_1to1);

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

    var coverage = clamp(textureSampleLevel(glyph_texture, glyph_sampler, sample_uv, 0.0).r, 0.0, 1.0);
    let stem = input.glyph_params.y;
    if (stem > 0.0) {
        coverage = clamp(coverage + stem * coverage * (1.0 - coverage), 0.0, 1.0);
    }
    let gamma_exp = max(input.glyph_params.w, 0.05);
    let alpha = select(0.0, pow(max(coverage, 0.0001), gamma_exp), coverage > 0.0);
    return encode_output(vec4<f32>(input.color.rgb, input.color.a * alpha * clip_coverage));
}
