// Octahedral decoding and Skyline 2D array texture atlas sampling with per-tile wrap modes.

fn oct_decode_snorm16x2(packed: u32) -> vec3<f32> {
    let oct = unpack2x16snorm(packed);
    var v = vec3<f32>(oct.x, oct.y, 1.0 - abs(oct.x) - abs(oct.y));
    if v.z < 0.0 {
        let sign_xy = select(vec2<f32>(-1.0), vec2<f32>(1.0), v.xy >= vec2<f32>(0.0));
        v = vec3<f32>((1.0 - abs(v.yx)) * sign_xy, v.z);
    }
    let len2 = dot(v, v);
    if len2 > 1e-20 {
        return v * inverseSqrt(len2);
    }
    return vec3<f32>(0.0, 1.0, 0.0);
}

fn srgb_eotf(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = x / 12.92;
    let hi = pow((x + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, x <= vec3<f32>(0.04045));
}

fn apply_uv_wrap(v: f32, mode: u32) -> f32 {
    if mode == 1u {
        return clamp(v, 0.0, 1.0);
    }
    if mode == 2u {
        return 1.0 - abs(2.0 * fract(v * 0.5) - 1.0);
    }
    return fract(v);
}

fn wrap_tile_texel(i: i32, size: i32, mode: u32) -> i32 {
    if mode == 0u {
        return ((i % size) + size) % size;
    }
    return clamp(i, 0, size - 1);
}

fn sample_atlas_info(info_idx: i32, uv01: vec4<f32>, uv23: vec4<f32>) -> vec4<f32> {
    if info_idx < 0 {
        return vec4<f32>(1.0);
    }
    let base_off = params.light_offsets.x + u32(info_idx) * 3u;
    let rect = scene_mat_light[base_off];
    let tex_meta = scene_mat_light[base_off + 1u];
    let sr = bitcast<vec4<f32>>(scene_mat_light[base_off + 2u]);

    let layer = i32(tex_meta.x);
    let flags = tex_meta.y;
    let wrap_u = flags & 3u;
    let wrap_v = (flags >> 2u) & 3u;
    let nearest = ((flags >> 4u) & 1u) != 0u;
    let is_srgb = ((flags >> 5u) & 1u) != 0u;
    let uv_set = (flags >> 6u) & 3u;

    var raw_uv = uv01.xy;
    if uv_set == 1u {
        raw_uv = uv01.zw;
    } else if uv_set == 2u {
        raw_uv = uv23.xy;
    } else if uv_set == 3u {
        raw_uv = uv23.zw;
    }

    let offset_uv = bitcast<vec2<f32>>(tex_meta.zw);
    let scaled = raw_uv * sr.xy;
    let transformed = offset_uv + vec2<f32>(
        sr.z * scaled.x - sr.w * scaled.y,
        sr.w * scaled.x + sr.z * scaled.y
    );

    let wrapped = vec2<f32>(
        apply_uv_wrap(transformed.x, wrap_u),
        apply_uv_wrap(transformed.y, wrap_v)
    );

    let tile_offset = vec2<i32>(rect.xy);
    let tile_size_i = vec2<i32>(rect.zw);
    let tile_size_f = vec2<f32>(rect.zw);

    if nearest {
        let tc = clamp(vec2<i32>(wrapped * tile_size_f), vec2<i32>(0), tile_size_i - vec2<i32>(1));
        var texel = textureLoad(atlas_tex, tile_offset + tc, layer, 0);
        if is_srgb {
            texel = vec4<f32>(srgb_eotf(texel.rgb), texel.a);
        }
        return texel;
    }

    let tex_pos = wrapped * tile_size_f - vec2<f32>(0.5);
    let base_f = floor(tex_pos);
    let base_i = vec2<i32>(base_f);
    let frac_uv = tex_pos - base_f;

    let x0 = wrap_tile_texel(base_i.x, tile_size_i.x, wrap_u);
    let x1 = wrap_tile_texel(base_i.x + 1, tile_size_i.x, wrap_u);
    let y0 = wrap_tile_texel(base_i.y, tile_size_i.y, wrap_v);
    let y1 = wrap_tile_texel(base_i.y + 1, tile_size_i.y, wrap_v);

    var c00 = textureLoad(atlas_tex, tile_offset + vec2<i32>(x0, y0), layer, 0);
    var c10 = textureLoad(atlas_tex, tile_offset + vec2<i32>(x1, y0), layer, 0);
    var c01 = textureLoad(atlas_tex, tile_offset + vec2<i32>(x0, y1), layer, 0);
    var c11 = textureLoad(atlas_tex, tile_offset + vec2<i32>(x1, y1), layer, 0);

    if is_srgb {
        c00 = vec4<f32>(srgb_eotf(c00.rgb), c00.a);
        c10 = vec4<f32>(srgb_eotf(c10.rgb), c10.a);
        c01 = vec4<f32>(srgb_eotf(c01.rgb), c01.a);
        c11 = vec4<f32>(srgb_eotf(c11.rgb), c11.a);
    }

    return mix(mix(c00, c10, frac_uv.x), mix(c01, c11, frac_uv.x), frac_uv.y);
}

// Used by surface hits and sampled emitter points. Barycentric xy weights
// belong to the second and third vertex in both paths.
fn triangle_vertex_uv(a: u32, b: u32, c: u32, stream: u32, bary: vec2<f32>) -> vec4<f32> {
    return bitcast<vec4<f32>>(scene_geo[a + stream]) * (1.0 - bary.x - bary.y)
        + bitcast<vec4<f32>>(scene_geo[b + stream]) * bary.x
        + bitcast<vec4<f32>>(scene_geo[c + stream]) * bary.y;
}

fn material_emission(factor: vec3<f32>, slot: i32, uv01: vec4<f32>, uv23: vec4<f32>) -> vec3<f32> {
    var emitted = factor;
    if slot >= 0 {
        emitted *= sample_atlas_info(slot, uv01, uv23).rgb;
    }
    return max(emitted, vec3<f32>(0.0));
}
