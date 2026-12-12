// Environment evaluation/CDF sampling, LightTreeBVH emissive triangle sampling,
// analytic punctual/area lights, and unified Next-Event Estimation (NEE).

fn rotate_env_dir(dir: vec3<f32>) -> vec3<f32> {
    let c = params.env_and_clamp.y;
    let s = params.env_and_clamp.z;
    return vec3<f32>(c * dir.x + s * dir.z, dir.y, -s * dir.x + c * dir.z);
}

fn unrotate_env_dir(dir: vec3<f32>) -> vec3<f32> {
    let c = params.env_and_clamp.y;
    let s = params.env_and_clamp.z;
    return vec3<f32>(c * dir.x - s * dir.z, dir.y, s * dir.x + c * dir.z);
}

fn dir_to_equirect_uv(dir_world: vec3<f32>) -> vec2<f32> {
    let d = rotate_env_dir(dir_world);
    let radius = length(d.xz);
    let u = fract(atan2(d.z, select(d.x, 1.0, radius == 0.0)) * INV_TWO_PI + 0.5);
    let v = clamp(atan2(radius, d.y) * INV_PI, 0.0, 1.0);
    return vec2<f32>(u, v);
}

fn equirect_uv_to_dir(uv: vec2<f32>) -> vec3<f32> {
    let phi = (uv.x - 0.5) * TWO_PI;
    let theta = uv.y * PI;
    let sin_t = sin(theta);
    let local = vec3<f32>(sin_t * cos(phi), cos(theta), sin_t * sin(phi));
    return unrotate_env_dir(local);
}

fn sample_env_bilinear(uv: vec2<f32>) -> vec3<f32> {
    let w = i32(params.env_cdf_info.x);
    let h = i32(params.env_cdf_info.y);
    if w <= 1 && h <= 1 {
        return textureLoad(env_tex, vec2<i32>(0, 0), 0).rgb * params.env_and_clamp.x;
    }
    let px = uv.x * f32(w) - 0.5;
    let py = uv.y * f32(h) - 0.5;
    let x0f = floor(px);
    let y0f = floor(py);
    let fx = px - x0f;
    let fy = py - y0f;
    let x0 = ((i32(x0f) % w) + w) % w;
    let x1 = (x0 + 1) % w;
    let y0 = clamp(i32(y0f), 0, h - 1);
    let y1 = clamp(i32(y0f) + 1, 0, h - 1);

    let c00 = textureLoad(env_tex, vec2<i32>(x0, y0), 0).rgb;
    let c10 = textureLoad(env_tex, vec2<i32>(x1, y0), 0).rgb;
    let c01 = textureLoad(env_tex, vec2<i32>(x0, y1), 0).rgb;
    let c11 = textureLoad(env_tex, vec2<i32>(x1, y1), 0).rgb;
    return mix(mix(c00, c10, fx), mix(c01, c11, fx), fy) * params.env_and_clamp.x;
}

fn evaluate_environment(dir: vec3<f32>) -> vec3<f32> {
    if params.env_and_clamp.x <= 0.0 {
        return vec3<f32>(0.0);
    }
    return sample_env_bilinear(dir_to_equirect_uv(dir));
}

fn read_env_cdf_entry(i: u32) -> f32 {
    let cw = params.env_cdf_info.z;
    return textureLoad(env_cdf_tex, vec2<u32>(i % cw, i / cw), 0).r;
}

fn search_env_cdf(r: f32, offset: u32, count: u32, out_frac: ptr<function, f32>) -> u32 {
    var lo = 0u;
    var hi = count - 1u;
    while lo < hi {
        let mid = (lo + hi) >> 1u;
        if read_env_cdf_entry(offset + mid + 1u) <= r {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    let a = read_env_cdf_entry(offset + lo);
    let b = read_env_cdf_entry(offset + lo + 1u);
    *out_frac = clamp((r - a) / select(1.0, b - a, b > a), 0.0, 1.0);
    return lo;
}

fn pdf_environment(dir: vec3<f32>) -> f32 {
    let total_integral = params.light_weights.z;
    if total_integral <= 0.0 || params.env_and_clamp.x <= 0.0 {
        return 0.0;
    }
    let uv = dir_to_equirect_uv(dir);
    let w = params.env_cdf_info.x;
    let h = params.env_cdf_info.y;
    let x = min(u32(uv.x * f32(w)), w - 1u);
    let y = min(u32(uv.y * f32(h)), h - 1u);
    return textureLoad(env_tex, vec2<u32>(x, y), 0).a;
}

// Uniform solid angle within one CDF cell means uniform cos(theta).
// Interpolate sin²(theta/2) from the nearer pole to avoid subtracting
// nearly identical f32 cosines in the first/last rows of a large map.
fn environment_row_v(row: u32, height: u32, fraction: f32) -> f32 {
    let south = row * 2u >= height;
    let i = select(row, height - 1u - row, south);
    let bounds = sin(vec2<f32>(f32(i), f32(i + 1u)) * (0.5 * PI / f32(height)));
    let t = select(fraction, 1.0 - fraction, south);
    let cap = mix(bounds.x * bounds.x, bounds.y * bounds.y, t);
    let v = 2.0 * INV_PI * asin(sqrt(clamp(cap, 0.0, 1.0)));
    return select(v, 1.0 - v, south);
}

fn sample_environment_light(ruv: vec2<f32>) -> LightSample {
    var ls: LightSample;
    ls.valid = false;
    ls.is_delta = false;
    let total_integral = params.light_weights.z;
    if total_integral <= 0.0 || params.env_and_clamp.x <= 0.0 {
        return ls;
    }
    let w = params.env_cdf_info.x;
    let h = params.env_cdf_info.y;
    var fy = 0.5;
    let row = search_env_cdf(ruv.y, 0u, h, &fy);
    let cond_off = (h + 1u) + row * (w + 1u);
    var fx = 0.5;
    let col = search_env_cdf(ruv.x, cond_off, w, &fx);

    let uv = vec2<f32>((f32(col) + fx) / f32(w), environment_row_v(row, h, fy));
    let dir = equirect_uv_to_dir(uv);
    let rad = sample_env_bilinear(uv);
    let pdf = textureLoad(env_tex, vec2<u32>(col, row), 0).a;
    if pdf <= 0.0 {
        return ls;
    }
    ls.valid = true;
    ls.direction = dir;
    ls.dist = LIGHT_FAR_DIST;
    ls.radiance = rad;
    ls.pdf = pdf;
    return ls;
}

// --- Analytic Lights (`Point`, `Directional`, `Spot`, `Rectangle`) ---

fn sample_analytic_light(origin: vec3<f32>, u_sel: f32, ruv: vec2<f32>) -> LightSample {
    var ls: LightSample;
    ls.valid = false;
    ls.is_delta = false;

    let count = params.light_offsets.z;
    let total_w = params.light_weights.x;
    if count == 0u || total_w <= 0.0 {
        return ls;
    }

    let target_w = u_sel * total_w;
    var accum = 0.0;
    var chosen = count - 1u;
    let base_off = params.light_offsets.y;
    for (var i = 0u; i < count; i++) {
        let lw = bitcast<vec4<f32>>(scene_mat_light[base_off + i * 4u + 1u]).w;
        accum += lw;
        if target_w < accum {
            chosen = i;
            break;
        }
    }

    let l_off = base_off + chosen * 4u;
    let w0 = bitcast<vec4<f32>>(scene_mat_light[l_off + 0u]);
    let w1 = bitcast<vec4<f32>>(scene_mat_light[l_off + 1u]);
    let w2 = bitcast<vec4<f32>>(scene_mat_light[l_off + 2u]);
    let w3 = bitcast<vec4<f32>>(scene_mat_light[l_off + 3u]);
    let ltype = bitcast<u32>(w0.w);
    let pick_prob = w1.w / total_w;

    if ltype == 0u {
        // Point light.
        let to_l = w0.xyz - origin;
        let d2 = max(dot(to_l, to_l), 1e-8);
        let d = sqrt(d2);
        var atten = 1.0 / d2;
        if w2.w > 0.0 {
            if d >= w2.w {
                return ls;
            }
            let win = clamp(1.0 - pow(d / w2.w, 4.0), 0.0, 1.0);
            atten *= win * win;
        }
        ls.valid = true;
        ls.is_delta = true;
        ls.direction = to_l / d;
        ls.dist = d * (1.0 - 1.0 / 65536.0);
        ls.radiance = w1.xyz * atten;
        ls.pdf = pick_prob;
        return ls;
    }

    if ltype == 1u {
        // Directional light (`w0.xyz` points toward light).
        ls.valid = true;
        ls.is_delta = true;
        ls.direction = normalize(w0.xyz);
        ls.dist = LIGHT_FAR_DIST;
        ls.radiance = w1.xyz;
        ls.pdf = pick_prob;
        return ls;
    }

    if ltype == 2u {
        // Spot light (`w2.xyz` points from light along cone axis).
        let to_l = w0.xyz - origin;
        let d2 = max(dot(to_l, to_l), 1e-8);
        let d = sqrt(d2);
        let dir = to_l / d;
        let cos_angle = dot(-dir, normalize(w2.xyz));
        let cos_inner = w3.x;
        let cos_outer = w3.y;
        if cos_angle <= cos_outer {
            return ls;
        }
        let spot_t = clamp((cos_angle - cos_outer) / max(cos_inner - cos_outer, 1e-6), 0.0, 1.0);
        var atten = (spot_t * spot_t) / d2;
        if w2.w > 0.0 {
            if d >= w2.w {
                return ls;
            }
            let win = clamp(1.0 - pow(d / w2.w, 4.0), 0.0, 1.0);
            atten *= win * win;
        }
        ls.valid = true;
        ls.is_delta = true;
        ls.direction = dir;
        ls.dist = d * (1.0 - 1.0 / 65536.0);
        ls.radiance = w1.xyz * atten;
        ls.pdf = pick_prob;
        return ls;
    }

    // Rectangle area light (`corner + u*s + v*t`, emitting on `cross(u, v)` side).
    let pos_on_light = w0.xyz + w2.xyz * ruv.x + w3.xyz * ruv.y;
    let ln = normalize(cross(w2.xyz, w3.xyz));
    let to_l = pos_on_light - origin;
    let d2 = dot(to_l, to_l);
    if d2 <= 1e-10 {
        return ls;
    }
    let d = sqrt(d2);
    let dir = to_l / d;
    let cos_light = dot(-dir, ln);
    if cos_light <= 1e-6 {
        return ls;
    }
    let area = w2.w;
    ls.valid = true;
    ls.is_delta = false;
    ls.direction = dir;
    ls.dist = d * (1.0 - 1.0 / 65536.0);
    ls.radiance = w1.xyz;
    ls.pdf = pick_prob * (d2 / max(area * cos_light, 1e-8));
    return ls;
}

// Evaluates direct ray hits against analytic Rectangle area lights for BSDF forward path + MIS!
fn intersect_analytic_rect_lights(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, out_rad: ptr<function, vec3<f32>>, out_pdf: ptr<function, f32>, out_t: ptr<function, f32>) -> bool {
    let count = params.light_offsets.z;
    let total_w = params.light_weights.x;
    if count == 0u || total_w <= 0.0 {
        return false;
    }
    var hit_any = false;
    var best_t = max_t;
    let base_off = params.light_offsets.y;

    for (var i = 0u; i < count; i++) {
        let l_off = base_off + i * 4u;
        let w0 = bitcast<vec4<f32>>(scene_mat_light[l_off + 0u]);
        if bitcast<u32>(w0.w) != 3u {
            continue;
        }
        let w1 = bitcast<vec4<f32>>(scene_mat_light[l_off + 1u]);
        let w2 = bitcast<vec4<f32>>(scene_mat_light[l_off + 2u]);
        let w3 = bitcast<vec4<f32>>(scene_mat_light[l_off + 3u]);

        let u_vec = w2.xyz;
        let v_vec = w3.xyz;
        let n_raw = cross(u_vec, v_vec);
        let area = w2.w;
        let ln = n_raw / max(area, 1e-8);
        let denom = dot(dir, ln);
        if denom >= -1e-6 {
            continue; // One-sided emitting on `+ln`.
        }
        let t = dot(w0.xyz - origin, ln) / denom;
        if t <= 1e-5 || t >= best_t {
            continue;
        }
        let rel = (origin + dir * t) - w0.xyz;
        // Solve 2x2 Gram system for non-orthogonal parallelogram `(u_vec, v_vec)`!
        let uu = dot(u_vec, u_vec);
        let uv = dot(u_vec, v_vec);
        let vv = dot(v_vec, v_vec);
        let det = uu * vv - uv * uv;
        if det <= 1e-12 {
            continue;
        }
        let ru = dot(rel, u_vec);
        let rv = dot(rel, v_vec);
        let s = (ru * vv - rv * uv) / det;
        let q = (uu * rv - uv * ru) / det;
        if s >= 0.0 && s <= 1.0 && q >= 0.0 && q <= 1.0 {
            best_t = t;
            hit_any = true;
            let cos_l = -denom;
            let pick_prob = w1.w / total_w;
            *out_rad = w1.xyz;
            *out_pdf = pick_prob * ((t * t) / max(area * cos_l, 1e-8));
            *out_t = t;
        }
    }
    return hit_any;
}

// --- Spatial Power `LightTreeBVH` Emissive Triangle Sampling & MIS PDF ---

fn sample_emissive_triangle_tree(origin: vec3<f32>, u_sel_in: f32, ruv: vec2<f32>) -> LightSample {
    var ls: LightSample;
    ls.valid = false;
    ls.is_delta = false;

    let tri_count = params.light_tree_info.x;
    let tree_off = params.light_tree_info.y;
    let tree_count = params.light_tree_info.z;
    let total_power = params.light_weights.y;
    if tri_count == 0u || tree_count == 0u || total_power <= 0.0 {
        return ls;
    }

    var node_idx = 0u;
    var u_sel = u_sel_in;

    for (var depth = 0u; depth < 32u; depth++) {
        let nw0 = bitcast<vec4<f32>>(scene_mat_light[tree_off + node_idx * 2u]);
        let nw1 = scene_mat_light[tree_off + node_idx * 2u + 1u];
        let child = nw1.w;
        if (child & 0x80000000u) != 0u {
            let tri_idx = child & 0x7fffffffu;
            let e_off = params.light_offsets.w + tri_idx * 4u;
            let ew0 = bitcast<vec4<f32>>(scene_mat_light[e_off + 0u]);
            let ew1 = bitcast<vec4<f32>>(scene_mat_light[e_off + 1u]);
            let ew2 = bitcast<vec4<f32>>(scene_mat_light[e_off + 2u]);
            let ew3 = bitcast<vec4<f32>>(scene_mat_light[e_off + 3u]);

            // Uniform triangle sampling (`sqrt(u)` warp).
            let su = sqrt(ruv.x);
            let b1 = 1.0 - su;
            let b2 = ruv.y * su;
            let pos = ew0.xyz + ew1.xyz * b1 + ew2.xyz * b2;
            let to_l = pos - origin;
            let d2 = dot(to_l, to_l);
            if d2 <= 1e-10 {
                return ls;
            }
            let d = sqrt(d2);
            let dir = to_l / d;

            let inst_idx = scene_mat_light[e_off + 1u].w;
            let inst_info = scene_geo[inst_idx * GPU_INST_STRIDE + 9u];
            let mat_idx = inst_info.w;
            let double_sided = (scene_mat_light[mat_idx * GPU_MAT_STRIDE + 7u].w & 1u) != 0u;

            var gn = normalize(cross(ew1.xyz, ew2.xyz));
            let flip = (scene_geo[inst_idx * GPU_INST_STRIDE + 10u].x & 1u) != 0u;
            if flip {
                gn = -gn;
            }
            let raw_cos = dot(-dir, gn);
            if !double_sided && raw_cos <= 1e-6 {
                return ls;
            }
            let cos_l = abs(raw_cos);
            if cos_l <= 1e-6 {
                return ls;
            }

            let area = ew0.w;
            // Offset target point slightly off the emitter surface to avoid self-occlusion.
            let emit_n = select(-gn, gn, raw_cos >= 0.0);
            let safe_target = offset_ray_origin(pos, -dir, emit_n);
            let safe_vec = safe_target - origin;
            let safe_d = length(safe_vec);

            ls.valid = true;
            ls.direction = safe_vec / max(safe_d, 1e-6);
            ls.dist = safe_d * (1.0 - 1.0 / 65536.0);
            let mbase = mat_idx * GPU_MAT_STRIDE;
            let factor = bitcast<vec4<f32>>(scene_mat_light[mbase + 2u]).xyz;
            let slot = bitcast<i32>(scene_mat_light[mbase + 11u].w);
            var uv01 = vec4<f32>(0.0);
            var uv23 = vec4<f32>(0.0);
            if slot >= 0 {
                let tri = scene_geo[inst_info.y + scene_mat_light[e_off + 2u].w];
                let a = inst_info.z + tri.x * GPU_VERT_STRIDE;
                let b = inst_info.z + tri.y * GPU_VERT_STRIDE;
                let c = inst_info.z + tri.z * GPU_VERT_STRIDE;
                uv01 = triangle_vertex_uv(a, b, c, 1u, vec2<f32>(b1, b2));
                uv23 = triangle_vertex_uv(a, b, c, 2u, vec2<f32>(b1, b2));
            }
            ls.radiance = material_emission(factor, slot, uv01, uv23);
            ls.pdf = ew3.x * (d2 / max(area * cos_l, 1e-8));
            return ls;
        }

        let left = child;
        let right = child + 1u;
        let p_left = bitcast<vec4<f32>>(scene_mat_light[tree_off + left * 2u]).w;
        let p_right = bitcast<vec4<f32>>(scene_mat_light[tree_off + right * 2u]).w;
        let prob_l = p_left / (p_left + p_right);

        if u_sel < prob_l && prob_l > 0.0 {
            node_idx = left;
            u_sel = min(u_sel / prob_l, 0.99999994);
        } else {
            let prob_r = 1.0 - prob_l;
            if prob_r <= 0.0 { return ls; }
            node_idx = right;
            u_sel = clamp((u_sel - prob_l) / prob_r, 0.0, 0.99999994);
        }
    }
    return ls;
}

fn pdf_emissive_hit(hit: HitRecord, ray_dir: vec3<f32>) -> f32 {
    // The bounded direct sampler has zero density for excluded emitters. Look
    // up real membership, not local luminance: textured radiance is not a PDF.
    var lo = 0u;
    var hi = params.light_tree_info.x;
    loop {
        if lo >= hi { break; }
        let mid = lo + (hi - lo) / 2u;
        let off = params.light_offsets.w + mid * 4u;
        let inst = scene_mat_light[off + 1u].w;
        let tri = scene_mat_light[off + 2u].w;
        if inst == hit.inst_idx && tri == hit.tri_idx {
            let pick = bitcast<f32>(scene_mat_light[off + 3u].x);
            let area = bitcast<f32>(scene_mat_light[off].w);
            let cos_l = abs(dot(-ray_dir, hit.geom_normal));
            if cos_l <= 1e-6 { return 0.0; }
            return pick * (hit.t * hit.t / max(area * cos_l, 1e-8));
        }
        if inst < hit.inst_idx || (inst == hit.inst_idx && tri < hit.tri_idx) {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    return 0.0;
}

// --- Unified Mixture Light Sampler (Analytic + Emissive Tree + HDR Environment) ---

fn family_probabilities() -> vec3<f32> {
    let wa = select(0.0, max(params.light_weights.x, 1e-5), params.light_offsets.z > 0u && params.light_weights.x > 0.0);
    let we = select(0.0, max(params.light_weights.y, 1e-5), params.light_tree_info.x > 0u && params.light_weights.y > 0.0);
    let wv = select(0.0, max(params.light_weights.z * params.env_and_clamp.x, 1e-5), params.light_weights.z > 0.0 && params.env_and_clamp.x > 0.0);
    let sum = wa + we + wv;
    if sum <= 0.0 {
        return vec3<f32>(0.0);
    }
    return vec3<f32>(wa, we, wv) / sum;
}

fn pdf_direct_environment(dir: vec3<f32>) -> f32 {
    let probs = family_probabilities();
    if probs.z <= 0.0 {
        return 0.0;
    }
    return probs.z * pdf_environment(dir);
}

fn pdf_direct_emissive(hit: HitRecord, ray_dir: vec3<f32>) -> f32 {
    let probs = family_probabilities();
    if probs.y <= 0.0 {
        return 0.0;
    }
    return probs.y * pdf_emissive_hit(hit, ray_dir);
}

fn pdf_direct_rect_light(rect_pdf: f32) -> f32 {
    let probs = family_probabilities();
    return probs.x * rect_pdf;
}

fn sample_direct_light(origin: vec3<f32>) -> LightSample {
    var ls: LightSample;
    ls.valid = false;
    ls.is_delta = false;

    let probs = family_probabilities();
    if dot(probs, vec3<f32>(1.0)) <= 0.0 {
        return ls;
    }

    let draw = rand_light();
    let u = draw.z;
    let ruv = draw.xy;

    if u < probs.x && probs.x > 0.0 {
        let sub_u = u / probs.x;
        ls = sample_analytic_light(origin, sub_u, ruv);
        ls.pdf *= probs.x;
        return ls;
    }
    if u < probs.x + probs.y && probs.y > 0.0 {
        let sub_u = (u - probs.x) / probs.y;
        ls = sample_emissive_triangle_tree(origin, sub_u, ruv);
        ls.pdf *= probs.y;
        return ls;
    }
    if probs.z > 0.0 {
        ls = sample_environment_light(ruv);
        ls.pdf *= probs.z;
        return ls;
    }
    return ls;
}
