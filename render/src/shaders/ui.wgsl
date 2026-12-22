struct ScreenUniform {
    size: vec2<f32>,
    output_encoding: vec2<f32>,
    translation: vec2<f32>,
    _padding: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> screen: ScreenUniform;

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
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) mode: f32,
    @location(4) clip_min: vec2<f32>,
    @location(5) clip_max: vec2<f32>,
    @location(6) data: vec4<f32>,
    @location(7) clip_radius: f32,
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
    let position = input.position + screen.translation;
    let ndc = vec2<f32>(
        (position.x / screen.size.x) * 2.0 - 1.0,
        1.0 - (position.y / screen.size.y) * 2.0,
    );
    var out: VSOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.color = input.color;
    out.uv = input.uv;
    out.mode = input.mode;
    out.clip_min = input.clip_min + screen.translation;
    out.clip_max = input.clip_max + screen.translation;
    out.data = input.data;
    out.screen_pos = position;
    out.clip_radius = input.clip_radius;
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
    return vec4<f32>(mix(color.rgb, encoded, screen.output_encoding.x), color.a);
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
        var rgb = sampled.rgb / max(sampled.a, 0.000001);
        if (decode_external_srgb) {
            // Explicit display-space sources are premultiplied in that space.
            // Recover the straight value before converting and tinting.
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
        // Fontdue stores linear grayscale coverage. A light gamma lift keeps
        // thin strokes legible on both dark and light panels without changing
        // layout metrics or artificially expanding glyph geometry.
        let coverage = textureSampleLevel(glyph_texture, glyph_sampler, input.uv, 0.0).r;
        let alpha = pow(clamp(coverage, 0.0, 1.0), 0.72);
        return encode_clipped(vec4<f32>(input.color.rgb, input.color.a * alpha), clip_coverage);
    }
    return encode_clipped(input.color, clip_coverage);
}
