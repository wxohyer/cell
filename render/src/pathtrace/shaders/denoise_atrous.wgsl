// Real-time GPU Guide-Guided À-Trous Wavelet Denoiser for progressive path tracing.
//
// Operates non-destructively on `output_target` (RGB layers 0..2, coverage layer 3,
// first-hit auxiliary albedo layers 4..6, world normal layers 7..9) and `sample_count_target`.
// Uses core WebGPU `rgba16float` write-only storage + `texture_2d<f32>` ping-pong targets
// for 100% Native Metal/Vulkan/DX12 and Browser WebGPU (wasm32) compatibility.

struct DenoiseParams {
    // x: width, y: height, z: step_size (1, 2, 4, 8, 16), w: flags (bit 0 = premult_bg, bit 1 = firefly_suppress, bit 2 = protect_detail)
    dims_step: vec4<u32>,
    // x: sigma_luma, y: phi_normal, z: sigma_albedo, w: blend_strength
    weights: vec4<f32>,
}

@group(0) @binding(0) var<uniform> denoise_params: DenoiseParams;
@group(0) @binding(1) var accum_src: texture_2d_array<f32>;
@group(0) @binding(2) var sample_count_src: texture_2d<u32>;
@group(0) @binding(3) var ping_in: texture_2d<f32>;
@group(0) @binding(4) var ping_out: texture_storage_2d<rgba16float, write>;

const MAX_HALF_FLOAT: f32 = 65000.0;
const DEMOD_FLOOR: f32 = 0.04;

fn dn_luma(c: vec3<f32>) -> f32 {
    return dot(max(c, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn dn_log_luma(c: vec3<f32>) -> f32 {
    return log2(1.0 + dn_luma(c));
}

fn dn_load_raw(ip: vec2<i32>) -> vec4<f32> {
    let r = textureLoad(accum_src, ip, 0, 0).x;
    let g = textureLoad(accum_src, ip, 1, 0).x;
    let b = textureLoad(accum_src, ip, 2, 0).x;
    let a = textureLoad(accum_src, ip, 3, 0).x;
    return vec4<f32>(max(r, 0.0), max(g, 0.0), max(b, 0.0), clamp(a, 0.0, 1.0));
}

struct GuideSample {
    albedo: vec3<f32>,
    normal: vec3<f32>,
    coverage: f32,
    normal_length: f32,
    is_geom: bool,
}

fn dn_load_guide(ip: vec2<i32>, premult: bool) -> GuideSample {
    let cov = clamp(textureLoad(accum_src, ip, 3, 0).x, 0.0, 1.0);
    var alb = vec3<f32>(
        textureLoad(accum_src, ip, 4, 0).x,
        textureLoad(accum_src, ip, 5, 0).x,
        textureLoad(accum_src, ip, 6, 0).x,
    );
    var nrm = vec3<f32>(
        textureLoad(accum_src, ip, 7, 0).x,
        textureLoad(accum_src, ip, 8, 0).x,
        textureLoad(accum_src, ip, 9, 0).x,
    );
    if premult && cov > 1e-4 {
        let inv_c = 1.0 / cov;
        alb *= inv_c;
        nrm *= inv_c;
    }
    alb = clamp(alb, vec3<f32>(0.0), vec3<f32>(1.0));
    let n_len = length(nrm);
    let is_geom = n_len > 0.1 && (!premult || cov > 1e-4);
    let unit_n = select(vec3<f32>(0.0), nrm / max(n_len, 1e-6), is_geom);
    return GuideSample(alb, unit_n, cov, n_len, is_geom);
}

fn dn_fg_radiance(raw: vec4<f32>, premult: bool) -> vec3<f32> {
    if premult {
        if raw.a <= 1e-4 {
            return vec3<f32>(0.0);
        }
        return max(raw.rgb / raw.a, vec3<f32>(0.0));
    }
    return max(raw.rgb, vec3<f32>(0.0));
}

fn dn_demod_factor(albedo: vec3<f32>) -> vec3<f32> {
    return max(albedo, vec3<f32>(DEMOD_FLOOR));
}

fn dn_kernel_weight(d: i32) -> f32 {
    let ad = abs(d);
    if ad == 0 {
        return 0.375; // 6/16
    }
    if ad == 1 {
        return 0.25; // 4/16
    }
    return 0.0625; // 1/16
}

// Pass 0: Unpremultiply, structure-aware 3x3 firefly clamping, and albedo demodulation.
@compute @workgroup_size(8, 8, 1)
fn denoise_prepare(@builtin(global_invocation_id) gid: vec3<u32>) {
    let width = denoise_params.dims_step.x;
    let height = denoise_params.dims_step.y;
    if gid.x >= width || gid.y >= height {
        return;
    }
    let ip = vec2<i32>(i32(gid.x), i32(gid.y));
    let spp = textureLoad(sample_count_src, ip, 0).r & SAMPLE_COUNT_MASK;
    if spp == 0u {
        textureStore(ping_out, ip, vec4<f32>(0.0));
        return;
    }

    let premult = (denoise_params.dims_step.w & 1u) != 0u;
    let firefly_suppress = (denoise_params.dims_step.w & 2u) != 0u;

    let raw = dn_load_raw(ip);
    let guide = dn_load_guide(ip, premult);
    var fg = dn_fg_radiance(raw, premult);

    if !guide.is_geom {
        let clamped_bg = clamp(fg, vec3<f32>(0.0), vec3<f32>(MAX_HALF_FLOAT));
        textureStore(ping_out, ip, vec4<f32>(clamped_bg, -f32(spp)));
        return;
    }

    // Structure-aware 3x3 outlier firefly clamp (preserves genuine broad highlights and crisp edges).
    if firefly_suppress && spp < 128u {
        let max_c = vec2<i32>(i32(width) - 1, i32(height) - 1);
        var neighbor_max = 0.0;
        var neighbor_sum = 0.0;
        var neighbor_cnt = 0.0;
        for (var dy = -1; dy <= 1; dy = dy + 1) {
            for (var dx = -1; dx <= 1; dx = dx + 1) {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let q = clamp(ip + vec2<i32>(dx, dy), vec2<i32>(0), max_c);
                let gq = dn_load_guide(q, premult);
                if !gq.is_geom {
                    continue;
                }
                if dot(guide.normal, gq.normal) < 0.85 {
                    continue;
                }
                let da = guide.albedo - gq.albedo;
                if dot(da, da) > 0.09 {
                    continue;
                }
                if premult && abs(guide.coverage - gq.coverage) > 0.15 {
                    continue;
                }
                let rq = dn_fg_radiance(dn_load_raw(q), premult);
                let lq = dn_luma(rq);
                neighbor_max = max(neighbor_max, lq);
                neighbor_sum += lq;
                neighbor_cnt += 1.0;
            }
        }
        if neighbor_cnt >= 3.0 {
            let center_l = dn_luma(fg);
            let mean_l = neighbor_sum / neighbor_cnt;
            let cap = max(neighbor_max * 2.25, mean_l * 3.5 + 0.25);
            if center_l > cap && center_l > 0.5 {
                fg *= cap / center_l;
            }
        }
    }

    let demod = dn_demod_factor(guide.albedo);
    let irr = clamp(fg / demod, vec3<f32>(0.0), vec3<f32>(MAX_HALF_FLOAT));
    textureStore(ping_out, ip, vec4<f32>(irr, f32(spp)));
}

// A narrow reflection can run across a flat normal and albedo field. Look
// for comparable irradiance on both sides along one axis before letting the
// first pass preserve its contrast. A lone bright sample has no such support.
fn dn_line_support(ip: vec2<i32>, center: vec3<f32>) -> f32 {
    let size = vec2<i32>(denoise_params.dims_step.xy);
    let axes = array(vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(1, 1), vec2<i32>(1, -1));
    let l = dn_luma(center);
    var closest = l + 0.04;
    for (var i = 0; i < 4; i++) {
        let axis = axes[i];
        let edge = abs(axis);
        if any(ip < edge) || any(ip + edge >= size) {
            continue;
        }
        let a = textureLoad(ping_in, ip - axis, 0);
        let b = textureLoad(ping_in, ip + axis, 0);
        if min(a.w, b.w) > 0.0 {
            closest = min(closest, max(abs(dn_luma(a.rgb) - l), abs(dn_luma(b.rgb) - l)));
        }
    }
    return 1.0 - smoothstep(0.08, 0.20, closest / (l + 0.04));
}

// A persistent highlight has a high mean. A sparse reflection is dominated
// by a few paths, even if both look equally bright in the accumulated image.
fn dn_peak_weight(state: u32, irr: vec3<f32>, guide: GuideSample) -> f32 {
    let mean = max(dn_luma(irr * dn_demod_factor(guide.albedo)), 1e-5);
    let ratio = blend_peak_luma(state) / mean;
    let fraction = ratio / max(f32(state & SAMPLE_COUNT_MASK), 1.0);
    return smoothstep(2.5, 5.0, ratio) * smoothstep(0.07, 0.18, fraction);
}

// Passes 1..N: Edge-avoiding 5x5 B3-spline À-Trous wavelet step on demodulated irradiance.
@compute @workgroup_size(8, 8, 1)
fn denoise_atrous_step(@builtin(global_invocation_id) gid: vec3<u32>) {
    let width = denoise_params.dims_step.x;
    let height = denoise_params.dims_step.y;
    if gid.x >= width || gid.y >= height {
        return;
    }
    let ip = vec2<i32>(i32(gid.x), i32(gid.y));
    let center = textureLoad(ping_in, ip, 0);

    // Background sky / unsampled pixels pass through untouched so environment maps stay razor sharp.
    if center.w <= 0.0 {
        textureStore(ping_out, ip, center);
        return;
    }

    let step_size = i32(max(denoise_params.dims_step.z, 1u));
    let premult = (denoise_params.dims_step.w & 1u) != 0u;
    let guide_p = dn_load_guide(ip, premult);
    if !guide_p.is_geom {
        textureStore(ping_out, ip, center);
        return;
    }

    let spp_p = max(center.w, 1.0);
    let luma_p = dn_log_luma(center.rgb);
    let step_decay = 1.0 / (1.0 + 0.12 * f32(step_size - 1));
    let sigma_l = max((denoise_params.weights.x / sqrt(spp_p)) * step_decay, 0.04);
    // After the first pass the irradiance estimate is less noisy. Wider taps
    // can still cross a narrow contact shadow on a single, uniform surface.
    // Tighten the relative contrast threshold as samples and tap spacing grow.
    let contrast_limit = max(0.08, 1.15 * inverseSqrt(spp_p * f32(step_size)));
    var contrast_scale = select(0.0, 1.0 / contrast_limit, step_size > 1);
    var layered = false;
    var peak_p = 0.0;
    if step_size == 1 && (denoise_params.dims_step.w & 4u) != 0u && spp_p > 4.0 {
        let confidence = smoothstep(4.0, 16.0, spp_p) * dn_line_support(ip, center.rgb);
        contrast_scale = confidence / contrast_limit;
        let state = textureLoad(sample_count_src, ip, 0).r;
        layered = (state >> BLEND_SHIFT) != 0u && guide_p.coverage == 1.0 && guide_p.normal_length >= 0.9999;
        if layered {
            peak_p = dn_peak_weight(state, center.rgb, guide_p);
        }
    }
    let phi_n = max(denoise_params.weights.y, 1.0);
    let sigma_a = max(denoise_params.weights.z, 0.02);
    let inv_sigma_a2 = 1.0 / (sigma_a * sigma_a);

    let max_x = i32(width) - 1;
    let max_y = i32(height) - 1;

    var sum_rgb = center.rgb * (0.375 * 0.375);
    var sum_w = 0.375 * 0.375;

    for (var dy = -2; dy <= 2; dy = dy + 1) {
        let wy = dn_kernel_weight(dy);
        let qy = ip.y + dy * step_size;
        if qy < 0 || qy > max_y {
            continue;
        }
        for (var dx = -2; dx <= 2; dx = dx + 1) {
            if dx == 0 && dy == 0 {
                continue;
            }
            let qx = ip.x + dx * step_size;
            if qx < 0 || qx > max_x {
                continue;
            }
            let q = vec2<i32>(qx, qy);
            let sample_q = textureLoad(ping_in, q, 0);
            if sample_q.w <= 0.0 {
                continue;
            }
            let guide_q = dn_load_guide(q, premult);
            if !guide_q.is_geom {
                continue;
            }
            if premult && abs(guide_p.coverage - guide_q.coverage) > 0.15 {
                continue;
            }

            let ndot = max(dot(guide_p.normal, guide_q.normal), 0.0);
            if ndot < 0.05 {
                continue;
            }
            let w_n = pow(ndot, phi_n);

            let da = guide_p.albedo - guide_q.albedo;
            let w_a = exp(-dot(da, da) * inv_sigma_a2);

            let luma_q = dn_log_luma(sample_q.rgb);
            let dl = abs(luma_p - luma_q);
            // The floor keeps near-black noise from acting as an edge. The
            // fourth power leaves small differences on flat surfaces alone.
            let contrast = contrast_scale * dl / (luma_p + luma_q + 0.04);
            let contrast2 = contrast * contrast;
            var w_l = exp(-dl / sigma_l - contrast2 * contrast2);
            // Use the brighter tap's confidence in both directions. A noisy
            // dark neighbor must not pull down a persistent narrow reflection.
            if layered && guide_q.coverage == 1.0 && guide_q.normal_length >= 0.9999 &&
                ndot >= 0.9999 && dot(da, da) < 0.01 {
                let state_q = textureLoad(sample_count_src, q, 0).r;
                if (state_q >> BLEND_SHIFT) != 0u {
                    let peak_q = dn_peak_weight(state_q, sample_q.rgb, guide_q);
                    w_l = mix(w_l, 1.0, select(peak_p, peak_q, luma_q > luma_p));
                }
            }

            let w = dn_kernel_weight(dx) * wy * w_n * w_a * w_l;
            sum_rgb += sample_q.rgb * w;
            sum_w += w;
        }
    }

    let out_rgb = clamp(sum_rgb / max(sum_w, 1e-6), vec3<f32>(0.0), vec3<f32>(MAX_HALF_FLOAT));
    textureStore(ping_out, ip, vec4<f32>(out_rgb, center.w));
}

// Parallel Blend layers can have full coverage yet a noisy first-hit albedo.
// A 3x3 binomial footprint suppresses that noise without touching irradiance.
// Only mix fully covered, aligned guides within about one sample of albedo.
fn dn_layer_albedo(ip: vec2<i32>, guide: GuideSample, spp: f32) -> vec3<f32> {
    let span = textureLoad(sample_count_src, ip, 0).r >> BLEND_SHIFT;
    if span == 0u || guide.coverage < 1.0 || guide.normal_length < 0.9999 {
        return guide.albedo;
    }
    var sum = 4.0 * guide.albedo;
    var weight = 4.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            if dx == 0 && dy == 0 {
                continue;
            }
            let q = ip + vec2<i32>(dx, dy);
            if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(denoise_params.dims_step.xy)) {
                continue;
            }
            let other_span = textureLoad(sample_count_src, q, 0).r >> BLEND_SHIFT;
            if other_span == 0u {
                continue;
            }
            // One pixel may not yet have sampled the rarer layer.
            let contrast = f32(max(span, other_span) - 1u) / 254.0;
            let limit = min(0.08, 1.25 * contrast / spp);
            let neighbor = dn_load_guide(q, false);
            if neighbor.coverage < 1.0 || neighbor.normal_length < 0.9999 ||
                dot(guide.normal, neighbor.normal) < 0.9999 ||
                any(abs(neighbor.albedo - guide.albedo) > vec3<f32>(limit)) {
                continue;
            }
            let w = select(1.0, 2.0, dx == 0 || dy == 0);
            sum += w * neighbor.albedo;
            weight += w;
        }
    }
    return sum / weight;
}

// Final Pass: Remodulate filtered irradiance by albedo and restore coverage/premultiplication.
@compute @workgroup_size(8, 8, 1)
fn denoise_remodulate(@builtin(global_invocation_id) gid: vec3<u32>) {
    let width = denoise_params.dims_step.x;
    let height = denoise_params.dims_step.y;
    if gid.x >= width || gid.y >= height {
        return;
    }
    let ip = vec2<i32>(i32(gid.x), i32(gid.y));
    let raw = dn_load_raw(ip);
    let filtered = textureLoad(ping_in, ip, 0);

    if filtered.w <= 0.0 {
        let out_raw = clamp(raw.rgb, vec3<f32>(0.0), vec3<f32>(MAX_HALF_FLOAT));
        textureStore(ping_out, ip, vec4<f32>(out_raw, raw.a));
        return;
    }

    let premult = (denoise_params.dims_step.w & 1u) != 0u;
    let guide = dn_load_guide(ip, premult);
    if !guide.is_geom {
        let out_raw = clamp(raw.rgb, vec3<f32>(0.0), vec3<f32>(MAX_HALF_FLOAT));
        textureStore(ping_out, ip, vec4<f32>(out_raw, raw.a));
        return;
    }

    let protect_detail = (denoise_params.dims_step.w & 4u) != 0u;
    var albedo = guide.albedo;
    if protect_detail {
        albedo = dn_layer_albedo(ip, guide, filtered.w);
    }
    let demod = dn_demod_factor(albedo);
    let remod = max(filtered.rgb * demod, vec3<f32>(0.0));
    let raw_fg = dn_fg_radiance(raw, premult);
    let blend = clamp(denoise_params.weights.w, 0.0, 1.0);
    // Keep the detail residual within the local filtered irradiance range.
    // Flat areas have no range to reintroduce raw grain or clipped fireflies.
    var detail = raw_fg;
    if protect_detail {
        var lo = filtered.rgb;
        var hi = filtered.rgb;
        let offsets = array(vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(-1, 0), vec2<i32>(0, -1));
        let last = vec2<i32>(denoise_params.dims_step.xy) - vec2<i32>(1);
        for (var i = 0; i < 4; i++) {
            let q = textureLoad(ping_in, clamp(ip + offsets[i], vec2<i32>(0), last), 0);
            if q.w > 0.0 {
                lo = min(lo, q.rgb);
                hi = max(hi, q.rgb);
            }
        }
        detail = clamp(raw_fg, lo * demod, hi * demod);
    }
    let final_fg = mix(detail, remod, blend);
    let out_rgb = select(final_fg, final_fg * raw.a, premult);
    textureStore(
        ping_out,
        ip,
        vec4<f32>(clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(MAX_HALF_FLOAT)), raw.a),
    );
}
