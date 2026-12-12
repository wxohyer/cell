// Progressive Megakernel integrator with MIS, NEE, LightTree, Volumetric / Random-Walk SSS,
// Shadow Catcher, Grounded Dome background, and OIDN guide accumulation.

fn generate_camera_ray(pixel: vec2<u32>, jitter: vec2<f32>, out_orig: ptr<function, vec3<f32>>, out_dir: ptr<function, vec3<f32>>) {
    let w = f32(max(params.dims_tile.x, 1u));
    let h = f32(max(params.dims_tile.y, 1u));
    // NDC in [-1, 1], with +Y pointing up in world camera basis (`pixel.y == 0` is top row).
    let ndc_x = ((f32(pixel.x) + jitter.x) / w) * 2.0 - 1.0;
    let ndc_y = 1.0 - ((f32(pixel.y) + jitter.y) / h) * 2.0;

    let cam_pos = params.cam_pos_ortho.xyz;
    let cam_right = params.cam_right_near.xyz;
    let cam_up = params.cam_up_far.xyz;
    let cam_fwd = params.cam_forward_clamp_dir.xyz;
    let is_ortho = params.cam_pos_ortho.w > 0.0;

    if is_ortho {
        *out_orig = cam_pos + cam_right * ndc_x + cam_up * ndc_y;
        *out_dir = normalize(cam_fwd);
    } else {
        *out_orig = cam_pos;
        *out_dir = normalize(cam_fwd + cam_right * ndc_x + cam_up * ndc_y);
    }
}

fn eval_primary_miss_radiance(ray_orig: vec3<f32>, ray_dir: vec3<f32>, bg_mode: u32) -> vec3<f32> {
    if bg_mode != 0u {
        return vec3<f32>(0.0);
    }
    let dir = grounded_background_direction(ray_orig, ray_dir, params.dome_params, params.dome_center);
    return evaluate_environment(dir);
}

fn is_finite_vec3(v: vec3<f32>) -> bool {
    let bits = bitcast<vec3<u32>>(v);
    let exp_mask = vec3<u32>(0x7f800000u);
    return all((bits & exp_mask) != exp_mask);
}

// Workgroup memory starts at zero. Keep silhouettes, thin detail and any
// uncertain neighbour at full rate without reading another lane's texture.
var<workgroup> needs_full_rate: atomic<u32>;

@compute @workgroup_size(64, 1, 1)
fn main_trace(@builtin(global_invocation_id) gid: vec3<u32>) {
    let width = params.dims_tile.x;
    let height = params.dims_tile.y;
    let pixel_linear = params.dims_tile.z + gid.x;
    let in_tile = gid.x < params.dims_tile.w && pixel_linear < width * height;
    // 8-row band bijection: every 64 consecutive threads form an exact 8x8 2D tile for BVH/texture coherence.
    let band_pixels = width * 8u;
    let band_idx = pixel_linear / band_pixels;
    let y0 = band_idx * 8u;
    let band_h = max(1u, min(8u, height - y0));
    let in_band = pixel_linear - y0 * width;
    let pixel = vec2<u32>(in_band / band_h, y0 + (in_band % band_h));
    let ipixel = vec2<i32>(i32(pixel.x), i32(pixel.y));

    var state = 0u;
    if in_tile {
        state = textureLoad(sample_count_target, ipixel).r;
    }
    let prev_samples = state & SAMPLE_COUNT_MASK;
    var blend_span = state >> BLEND_SHIFT;
    let seed = params.sampling_flags.x;
    let sampling_Flags = params.sampling_flags.y;
    let sampling_mode = sampling_Flags & 3u;
    let mask_box = ((sampling_Flags >> 2u) & 1u) != 0u;
    let bg_mode = params.sampling_flags.z & 7u;
    let debug_mode = (params.sampling_flags.z >> 3u) & 7u;
    let hide_rect_lights = (params.sampling_flags.z & 64u) != 0u;
    let conservative_rr = (params.sampling_flags.z & 128u) != 0u;
    let write_guides = params.sampling_flags.w != 0u;
    let has_catcher = params.shadow_catcher.w > 0.0 && debug_mode == 0u && bg_mode != 0u;

    // With no Blend variation, the peak field is unused. Its low bit marks
    // pixels that have seen only stable, unobstructed camera misses since reset.
    let adaptive = (params.sampling_flags.z & 256u) != 0u;
    var was_stable = blend_span == 0u && (state & PEAK_MASK) == (1u << PEAK_SHIFT);
    // Vote once, immediately before committing the 32nd sample. All lanes
    // participate, including padding lanes of the last partial workgroup.
    if (params.sampling_flags.z & 1024u) != 0u {
        if in_tile && !was_stable {
            atomicStore(&needs_full_rate, 1u);
        }
        workgroupBarrier();
        was_stable = atomicLoad(&needs_full_rate) == 0u;
    }
    if !in_tile || ((params.sampling_flags.z & 512u) != 0u && was_stable && prev_samples >= 32u) {
        return;
    }
    var stable_background = false;
    rng_init(seed, pixel, prev_samples, sampling_mode);

    let cam_u = rand2(RNG_DIM_CAMERA);
    var jitter = cam_u;
    if !mask_box {
        // Tent filter reconstruction around pixel center (0.5, 0.5) inside [-0.5, 0.5] support.
        let tx = select(1.0 - sqrt(2.0 - 2.0 * cam_u.x), sqrt(2.0 * cam_u.x) - 1.0, cam_u.x < 0.5);
        let ty = select(1.0 - sqrt(2.0 - 2.0 * cam_u.y), sqrt(2.0 * cam_u.y) - 1.0, cam_u.y < 0.5);
        jitter = clamp(vec2<f32>(0.5 + 0.5 * tx, 0.5 + 0.5 * ty), vec2<f32>(0.0), vec2<f32>(1.0));
    }

    var ray_orig = vec3<f32>(0.0);
    var ray_dir = vec3<f32>(0.0, 0.0, -1.0);
    generate_camera_ray(pixel, jitter, &ray_orig, &ray_dir);

    let cam_near = max(params.cam_right_near.w, 0.0);
    let cam_far = params.cam_up_far.w;
    let cos_fwd = max(dot(ray_dir, normalize(params.cam_forward_clamp_dir.xyz)), 1e-6);
    let ray_near = cam_near / cos_fwd;
    if ray_near > 0.0 {
        ray_orig += ray_dir * ray_near;
    }
    let primary_max_t = select(LIGHT_FAR_DIST, max((cam_far - cam_near) / cos_fwd, 1e-6), cam_far > cam_near);

    var radiance = vec3<f32>(0.0);
    var sample_coverage = select(0.0, 1.0, bg_mode == 0u || debug_mode != 0u);
    var guide_albedo = vec3<f32>(0.0);
    var guide_normal = vec3<f32>(0.0);
    var guide_captured = false;
    var catcher_sample = vec3<f32>(0.0);

    // Diagnostic fast-paths (world shading normal & scene-relative depth).
    if debug_mode != 0u {
        let hit = raycast_closest(ray_orig, ray_dir, 0.0, primary_max_t, false);
        if hit.hit {
            if debug_mode == 1u {
                let surf = evaluate_surface_record(hit, ray_dir, 0.0);
                radiance = clamp(surf.normal * 0.5 + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));
            } else {
                let d = (hit.t + ray_near) * cos_fwd;
                let norm_d = d / (1.0 + max(d, 0.0));
                radiance = vec3<f32>(clamp(norm_d, 0.0, 1.0));
            }
        }
        sample_coverage = 1.0;
    } else {
        // Full physically-based megakernel path integration.
        let max_bounces = params.bounces.x;
        let max_diff = params.bounces.y;
        let max_glossy = params.bounces.z;
        let rr_start = params.bounces.w;

        var throughput = vec3<f32>(1.0);
        var prev_bsdf_pdf = 0.0;
        var is_camera_ray = true;
        var diff_bounces = 0u;
        var glossy_bounces = 0u;
        var roughness_floor = 0.0;

        var medium_stack = init_medium_stack();
        if FEAT_VOLUME || FEAT_SUBSURFACE {
            medium_stack = probe_initial_medium(ray_orig);
        }

        for (var bounce = 0u; bounce < max_bounces; bounce = bounce + 1u) {
            if bounce > 0u {
                rng_next_bounce();
            }
            let max_t = select(LIGHT_FAR_DIST, primary_max_t, is_camera_ray);
            let check_catcher = is_camera_ray && has_catcher;

            // Check analytic rectangle lights along current ray before / against BVH hit.
            var rect_rad = vec3<f32>(0.0);
            var rect_pdf = 0.0;
            var rect_t = max_t;
            var hit_rect = false;
            if !is_camera_ray || !hide_rect_lights {
                hit_rect = intersect_analytic_rect_lights(ray_orig, ray_dir, max_t, &rect_rad, &rect_pdf, &rect_t);
            }

            let hit = raycast_closest(ray_orig, ray_dir, 0.0, rect_t, check_catcher);
            let travel_dist = select(rect_t, hit.t, hit.hit);

            // Volumetric free-flight sampling when inside an absorbing or scattering medium.
            var scattered_in_volume = false;
            var med = MediumProperties(false, vec3<f32>(0.0), vec3<f32>(0.0), 0.0);
            if FEAT_VOLUME || FEAT_SUBSURFACE {
                med = get_active_medium(medium_stack);
            }
            if (FEAT_VOLUME || FEAT_SUBSURFACE) && med.is_active && travel_dist < LIGHT_FAR_DIST * 0.5 {
                let r_med = rand3(RNG_DIM_MEDIUM);
                let w_ch = max(throughput * max(med.extinction, vec3<f32>(1e-6)), vec3<f32>(1e-6));
                let w_sum = w_ch.x + w_ch.y + w_ch.z;
                let p_ch = w_ch / w_sum;
                var sigma_sel = med.extinction.z;
                if r_med.x < p_ch.x {
                    sigma_sel = med.extinction.x;
                } else if r_med.x < p_ch.x + p_ch.y {
                    sigma_sel = med.extinction.y;
                }

                let has_scatter = any(med.scatter_albedo > vec3<f32>(0.0));
                if has_scatter && sigma_sel > 1e-6 {
                    let t_scatter = -log(max(1.0 - r_med.y, 1e-7)) / sigma_sel;
                    if t_scatter < travel_dist {
                        let tr = exp(-med.extinction * t_scatter);
                        let pdf_scatter = dot(p_ch, med.extinction * tr);
                        let sigma_s = med.extinction * med.scatter_albedo;
                        throughput *= (sigma_s * tr) / max(pdf_scatter, 1e-7);

                        let scatter_pos = ray_orig + ray_dir * t_scatter;
                        if is_camera_ray {
                            sample_coverage = 1.0;
                            if write_guides && !guide_captured {
                                guide_albedo = clamp(med.scatter_albedo, vec3<f32>(0.0), vec3<f32>(1.0));
                                guide_normal = -ray_dir;
                                guide_captured = true;
                            }
                        }
                        is_camera_ray = false;

                        // Volumetric NEE using Henyey-Greenstein phase MIS.
                        let ls = sample_direct_light(scatter_pos);
                        if ls.valid && ls.pdf > 0.0 {
                            let cos_p = dot(ray_dir, ls.direction);
                            let phase_val = henyey_greenstein_pdf(cos_p, med.anisotropy);
                            let shadow_tr = raycast_shadow(scatter_pos, ls.direction, ls.dist, med.extinction);
                            if any(shadow_tr > vec3<f32>(0.0)) {
                                let mis_w = select(mis_power_heuristic(ls.pdf, phase_val), 1.0, ls.is_delta);
                                let contrib = throughput * phase_val * ls.radiance * shadow_tr * (mis_w / ls.pdf);
                                radiance += clamp_path_contribution(contrib, bounce + 1u);
                            }
                        }

                        // Sample next direction from Henyey-Greenstein phase function.
                        let uv_phase = rand2(RNG_DIM_BSDF);
                        let next_dir = sample_henyey_greenstein(ray_dir, med.anisotropy, uv_phase);
                        prev_bsdf_pdf = henyey_greenstein_pdf(dot(ray_dir, next_dir), med.anisotropy);
                        ray_orig = scatter_pos;
                        ray_dir = next_dir;
                        diff_bounces += 1u;
                        if diff_bounces > max_diff {
                            break;
                        }
                        scattered_in_volume = true;
                    } else {
                        let tr = exp(-med.extinction * travel_dist);
                        let pdf_surf = dot(p_ch, tr);
                        throughput *= tr / max(pdf_surf, 1e-7);
                    }
                } else {
                    throughput *= exp(-med.extinction * travel_dist);
                }
            }

            if scattered_in_volume {
                if !conservative_rr && bounce >= rr_start {
                    let p_survive = clamp(max(max(throughput.x, throughput.y), throughput.z), 0.05, 0.95);
                    if rand1(RNG_DIM_ROULETTE) > p_survive {
                        break;
                    }
                    throughput /= p_survive;
                }
                continue;
            }

            // Did we hit an analytic rectangle light before any geometry?
            if !hit.hit && hit_rect {
                let mis_w = select(mis_power_heuristic(prev_bsdf_pdf, pdf_direct_rect_light(rect_pdf)), 1.0, is_camera_ray);
                let contrib = throughput * rect_rad * mis_w;
                radiance += clamp_path_contribution(contrib, bounce);
                if is_camera_ray {
                    sample_coverage = 1.0;
                }
                break;
            }

            // Environment miss.
            if !hit.hit {
                if is_camera_ray {
                    stable_background = adaptive && bounce == 0u && !hit.stochastic_blend &&
                        (prev_samples == 0u || was_stable);
                    radiance += clamp_path_contribution(eval_primary_miss_radiance(ray_orig, ray_dir, bg_mode), 0u);
                } else {
                    let env_rad = evaluate_environment(ray_dir);
                    if any(env_rad > vec3<f32>(0.0)) {
                        let light_pdf = pdf_direct_environment(ray_dir);
                        let mis_w = mis_power_heuristic(prev_bsdf_pdf, light_pdf);
                        let contrib = throughput * env_rad * mis_w;
                        radiance += clamp_path_contribution(contrib, bounce);
                    }
                }
                break;
            }

            // Direct-light-only horizontal shadow catcher hit on primary ray.
            if hit.is_catcher {
                let ls = sample_direct_light(offset_ray_origin(hit.pos, vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 1.0, 0.0)));
                var unoccluded_luma = 0.0;
                var blocked_luma = 0.0;
                if ls.valid && ls.pdf > 0.0 && ls.direction.y > 0.0 {
                    let irradiance_over_pi = ls.radiance * (ls.direction.y * INV_PI / ls.pdf);
                    unoccluded_luma = max(luminance_rgb(irradiance_over_pi), 0.0);
                    if unoccluded_luma > 0.0 {
                        let sh_orig = offset_ray_origin(hit.pos, ls.direction, vec3<f32>(0.0, 1.0, 0.0));
                        let sh_tr = raycast_shadow(sh_orig, ls.direction, ls.dist, vec3<f32>(0.0));
                        let vis_luma = luminance_rgb(irradiance_over_pi * clamp(sh_tr, vec3<f32>(0.0), vec3<f32>(1.0)));
                        blocked_luma = clamp(unoccluded_luma - vis_luma, 0.0, unoccluded_luma);
                    }
                }
                catcher_sample = vec3<f32>(unoccluded_luma, blocked_luma, 1.0);
                sample_coverage = 0.0;
                break;
            }

            // Primary foreground hit: record coverage and first-hit OIDN guides.
            if is_camera_ray {
                sample_coverage = 1.0;
                if write_guides && hit.stochastic_blend {
                    blend_span = max(blend_span, 1u);
                }
            }

            let surf = evaluate_surface_record(hit, ray_dir, roughness_floor);

            // Unlit material terminates immediately with its base color.
            if surf.unlit {
                if write_guides && !guide_captured {
                    guide_albedo = clamp(throughput * surf.color, vec3<f32>(0.0), vec3<f32>(1.0));
                    guide_normal = clamp(surf.normal, vec3<f32>(-1.0), vec3<f32>(1.0));
                    guide_captured = true;
                }
                radiance += clamp_path_contribution(throughput * surf.color, bounce);
                break;
            }

            // Emissive surface contribution (with MIS against LightTree NEE when bounce > 0).
            if any(surf.emissive > vec3<f32>(0.0)) && (surf.front_face || surf.double_sided) {
                var emi_w = 1.0;
                if !is_camera_ray {
                    let light_pdf = pdf_direct_emissive(hit, ray_dir);
                    emi_w = mis_power_heuristic(prev_bsdf_pdf, light_pdf);
                }
                radiance += clamp_path_contribution(throughput * surf.emissive * emi_w, bounce);
            }

            let world_wo = -ray_dir;

            // Next-Event Estimation (Direct Light Sampling + MIS).
            // Evaluate continuous lobes even at IOR=1. The BSDF evaluator
            // already rejects delta transmission and returns zero for a pure
            // straight-through interface; opaque/partial diffuse remains lit.
            {
                let ls = sample_direct_light(hit.pos);
                if ls.valid && ls.pdf > 0.0 {
                    let bsdf_nee = bsdf_eval_pdf(surf, world_wo, ls.direction);
                    if bsdf_nee.pdf > 0.0 && any(bsdf_nee.color > vec3<f32>(0.0)) {
                        let sh_orig = offset_ray_origin(hit.pos, ls.direction, hit.geom_normal);
                        var sh_med_ext = vec3<f32>(0.0);
                        if FEAT_VOLUME || FEAT_SUBSURFACE {
                            var sh_stack = medium_stack;
                            if bsdf_nee.is_transmissive && !surf.thin_walled && (surf.has_volume || surf.has_subsurface) {
                                if surf.front_face {
                                    medium_push(&sh_stack, hit.mat_idx);
                                } else {
                                    medium_pop(&sh_stack, hit.mat_idx);
                                }
                            }
                            let sh_med = get_active_medium(sh_stack);
                            if sh_med.is_active {
                                sh_med_ext = sh_med.extinction;
                            }
                        }
                        let shadow_tr = raycast_shadow(sh_orig, ls.direction, ls.dist, sh_med_ext);
                        if any(shadow_tr > vec3<f32>(0.0)) {
                            let mis_w = select(mis_power_heuristic(ls.pdf, bsdf_nee.pdf), 1.0, ls.is_delta);
                            let contrib = throughput * bsdf_nee.color * ls.radiance * shadow_tr * (mis_w / ls.pdf);
                            radiance += clamp_path_contribution(contrib, bounce + 1u);
                        }
                    }
                }
            }

            // Sample BSDF continuation ray.
            let scatter = bsdf_sample(surf, world_wo);

            // Capture denoiser auxiliary guides (albedo + world normal) following three-gpu-pathtracer:
            // look past pure mirrors and transmissive surfaces, while retaining a fallback if the
            // reflected/refracted ray escapes to the environment.
            let is_mirror = surf.roughness <= 0.02 && surf.metallic >= 0.98;
            let is_aux = !scatter.is_transmissive && !is_mirror;
            if write_guides && !guide_captured {
                guide_albedo = clamp(throughput * surf.color, vec3<f32>(0.0), vec3<f32>(1.0));
                guide_normal = clamp(surf.normal, vec3<f32>(-1.0), vec3<f32>(1.0));
                if is_aux || bounce >= 2u {
                    guide_captured = true;
                }
            }

            if scatter.pdf <= 0.0 || all(scatter.color <= vec3<f32>(0.0)) {
                break;
            }

            if scatter.is_diffuse {
                diff_bounces += 1u;
                if diff_bounces > max_diff {
                    break;
                }
            } else {
                glossy_bounces += 1u;
                if glossy_bounces > max_glossy {
                    break;
                }
            }

            // The strongest floor tracks the lowest glossy PDF along the path.
            // MIS still uses the actual density of the most recent vertex.
            roughness_floor = max(roughness_floor, glossy_roughness_floor(scatter));
            throughput *= scatter.color / scatter.pdf;
            prev_bsdf_pdf = scatter.pdf;
            is_camera_ray = false;

            if (FEAT_VOLUME || FEAT_SUBSURFACE) && scatter.is_transmissive && !surf.thin_walled && (surf.has_volume || surf.has_subsurface) {
                if surf.front_face {
                    medium_push(&medium_stack, hit.mat_idx);
                } else {
                    medium_pop(&medium_stack, hit.mat_idx);
                }
            }

            ray_orig = offset_ray_origin(hit.pos, scatter.direction, hit.geom_normal);
            ray_dir = scatter.direction;

            // Only the continuation is sampled. Keep this vertex's emission, NEE and guides.
            if bounce >= rr_start && bounce + 1u < max_bounces && (!conservative_rr || (is_aux && !med.is_active)) {
                let peak = max(max(throughput.x, throughput.y), throughput.z);
                var p_survive = clamp(peak, 0.05, 0.95);
                if conservative_rr {
                    // Limit the weight of rare survivors in dark indirect lighting.
                    p_survive = sqrt(clamp(peak, 0.16, 1.0));
                }
                if p_survive < 1.0 {
                    if rand1(RNG_DIM_ROULETTE) > p_survive {
                        break;
                    }
                    throughput /= p_survive;
                }
            }
        }
    }

    // Sanitize sample radiance against NaN / Inf / negative values before progressive accumulation.
    if !is_finite_vec3(radiance) {
        radiance = vec3<f32>(0.0);
    } else {
        radiance = max(radiance, vec3<f32>(0.0));
    }
    sample_coverage = clamp(sample_coverage, 0.0, 1.0);
    if sample_coverage == 0.0 {
        guide_albedo = vec3<f32>(0.0);
        guide_normal = vec3<f32>(0.0);
    }

    let next_samples = prev_samples + 1u;
    let weight = 1.0 / f32(next_samples);

    if prev_samples == 0u {
        textureStore(output_target, ipixel, 0, vec4<f32>(radiance.x, 0.0, 0.0, 0.0));
        textureStore(output_target, ipixel, 1, vec4<f32>(radiance.y, 0.0, 0.0, 0.0));
        textureStore(output_target, ipixel, 2, vec4<f32>(radiance.z, 0.0, 0.0, 0.0));
        textureStore(output_target, ipixel, 3, vec4<f32>(sample_coverage, 0.0, 0.0, 0.0));
        if write_guides {
            textureStore(output_target, ipixel, 4, vec4<f32>(guide_albedo.x, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 5, vec4<f32>(guide_albedo.y, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 6, vec4<f32>(guide_albedo.z, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 7, vec4<f32>(guide_normal.x, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 8, vec4<f32>(guide_normal.y, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 9, vec4<f32>(guide_normal.z, 0.0, 0.0, 0.0));
        }
        if has_catcher {
            textureStore(output_target, ipixel, 10, vec4<f32>(catcher_sample.x, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 11, vec4<f32>(catcher_sample.y, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 12, vec4<f32>(catcher_sample.z, 0.0, 0.0, 0.0));
        }
    } else {
        let pr = textureLoad(output_target, ipixel, 0).x;
        let pg = textureLoad(output_target, ipixel, 1).x;
        let pb = textureLoad(output_target, ipixel, 2).x;
        let pa = textureLoad(output_target, ipixel, 3).x;
        if stable_background {
            // Never decimate a high-contrast HDR feature or a coverage change.
            let mean = vec3<f32>(pr, pg, pb);
            stable_background = pa == sample_coverage &&
                all(abs(radiance - mean) <= 0.005 * max(mean, vec3<f32>(0.01)));
        }
        textureStore(output_target, ipixel, 0, vec4<f32>(pr + (radiance.x - pr) * weight, 0.0, 0.0, 0.0));
        textureStore(output_target, ipixel, 1, vec4<f32>(pg + (radiance.y - pg) * weight, 0.0, 0.0, 0.0));
        textureStore(output_target, ipixel, 2, vec4<f32>(pb + (radiance.z - pb) * weight, 0.0, 0.0, 0.0));
        textureStore(output_target, ipixel, 3, vec4<f32>(pa + (sample_coverage - pa) * weight, 0.0, 0.0, 0.0));
        if write_guides {
            let a0 = textureLoad(output_target, ipixel, 4).x;
            let a1 = textureLoad(output_target, ipixel, 5).x;
            let a2 = textureLoad(output_target, ipixel, 6).x;
            if blend_span != 0u {
                // For two constant layers the first change of hit gives the
                // full albedo difference. Bound the filter by this observed
                // variation rather than assuming black over white.
                let d = abs(guide_albedo - vec3<f32>(a0, a1, a2));
                let span = min(1.0, max(d.x, max(d.y, d.z)));
                blend_span = max(blend_span, 1u + u32(ceil(span * 254.0)));
            }
            let n0 = textureLoad(output_target, ipixel, 7).x;
            let n1 = textureLoad(output_target, ipixel, 8).x;
            let n2 = textureLoad(output_target, ipixel, 9).x;
            textureStore(output_target, ipixel, 4, vec4<f32>(a0 + (guide_albedo.x - a0) * weight, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 5, vec4<f32>(a1 + (guide_albedo.y - a1) * weight, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 6, vec4<f32>(a2 + (guide_albedo.z - a2) * weight, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 7, vec4<f32>(n0 + (guide_normal.x - n0) * weight, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 8, vec4<f32>(n1 + (guide_normal.y - n1) * weight, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 9, vec4<f32>(n2 + (guide_normal.z - n2) * weight, 0.0, 0.0, 0.0));
        }
        if has_catcher {
            let c0 = textureLoad(output_target, ipixel, 10).x;
            let c1 = textureLoad(output_target, ipixel, 11).x;
            let c2 = textureLoad(output_target, ipixel, 12).x;
            textureStore(output_target, ipixel, 10, vec4<f32>(c0 + (catcher_sample.x - c0) * weight, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 11, vec4<f32>(c1 + (catcher_sample.y - c1) * weight, 0.0, 0.0, 0.0));
            textureStore(output_target, ipixel, 12, vec4<f32>(c2 + (catcher_sample.z - c2) * weight, 0.0, 0.0, 0.0));
        }
    }

    var next_state = next_samples | (blend_span << BLEND_SHIFT);
    if blend_span != 0u {
        let old_peak = select(0u, state & PEAK_MASK, (state >> BLEND_SHIFT) != 0u);
        next_state |= max(old_peak, blend_peak_bits(luminance_rgb(radiance)));
    } else if stable_background {
        next_state |= 1u << PEAK_SHIFT;
    }
    textureStore(sample_count_target, ipixel, vec4<u32>(next_state, 0u, 0u, 0u));
}
