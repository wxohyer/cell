// Two-level (TLAS -> BLAS) stack-based BVH traversal:
// 1. `raycast_closest`: closest hit with inline alpha-mask / stochastic alpha-blend rejection.
// 2. `raycast_shadow`: shadow transmittance accumulating stochastic alpha + Beer-Lambert medium optical depth.
// 3. `probe_initial_medium`: initializes 4-slot `MediumStack` when camera starts inside a volume.

const GPU_INST_STRIDE: u32 = 12u;
const GPU_VERT_STRIDE: u32 = 4u;
const GPU_MAT_STRIDE: u32 = 16u;

fn intersect_aabb(origin: vec3<f32>, inv_dir: vec3<f32>, bmin: vec3<f32>, bmax: vec3<f32>, t_min: f32, t_max: f32) -> f32 {
    let t1 = (bmin - origin) * inv_dir;
    let t2 = (bmax - origin) * inv_dir;
    let tmin3 = min(t1, t2);
    let tmax3 = max(t1, t2);
    let near_t = max(max(tmin3.x, tmin3.y), max(tmin3.z, t_min));
    let far_t = min(min(tmax3.x, tmax3.y), min(tmax3.z, t_max));
    return select(-1.0, near_t, far_t >= near_t);
}

fn safe_inv_dir(d: vec3<f32>) -> vec3<f32> {
    let eps = 1e-20;
    let sx = select(d.x, copySign_eps(d.x, eps), abs(d.x) < eps);
    let sy = select(d.y, copySign_eps(d.y, eps), abs(d.y) < eps);
    let sz = select(d.z, copySign_eps(d.z, eps), abs(d.z) < eps);
    return 1.0 / vec3<f32>(sx, sy, sz);
}

fn copySign_eps(v: f32, eps: f32) -> f32 {
    return select(-eps, eps, v >= 0.0);
}

fn transform_point3x4(r0: vec4<f32>, r1: vec4<f32>, r2: vec4<f32>, p: vec3<f32>) -> vec3<f32> {
    let p4 = vec4<f32>(p, 1.0);
    return vec3<f32>(dot(r0, p4), dot(r1, p4), dot(r2, p4));
}

fn transform_dir3x4(r0: vec4<f32>, r1: vec4<f32>, r2: vec4<f32>, d: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(r0.xyz, d), dot(r1.xyz, d), dot(r2.xyz, d));
}

fn load_vertex_pos(vert_offset: u32, vi: u32) -> vec3<f32> {
    return bitcast<vec3<f32>>(scene_geo[vert_offset + vi * GPU_VERT_STRIDE].xyz);
}

fn interpolate_hit_uvs(vert_offset: u32, tri: vec4<u32>, bary: vec2<f32>, out_uv01: ptr<function, vec4<f32>>, out_uv23: ptr<function, vec4<f32>>, out_col_a: ptr<function, f32>) {
    let w = 1.0 - bary.x - bary.y;
    let b0 = vert_offset + tri.x * GPU_VERT_STRIDE;
    let b1 = vert_offset + tri.y * GPU_VERT_STRIDE;
    let b2 = vert_offset + tri.z * GPU_VERT_STRIDE;

    let uv01_0 = bitcast<vec4<f32>>(scene_geo[b0 + 1u]);
    let uv01_1 = bitcast<vec4<f32>>(scene_geo[b1 + 1u]);
    let uv01_2 = bitcast<vec4<f32>>(scene_geo[b2 + 1u]);
    *out_uv01 = uv01_0 * w + uv01_1 * bary.x + uv01_2 * bary.y;

    let uv23_0 = bitcast<vec4<f32>>(scene_geo[b0 + 2u]);
    let uv23_1 = bitcast<vec4<f32>>(scene_geo[b1 + 2u]);
    let uv23_2 = bitcast<vec4<f32>>(scene_geo[b2 + 2u]);
    *out_uv23 = uv23_0 * w + uv23_1 * bary.x + uv23_2 * bary.y;

    let a0 = unpack2x16float(scene_geo[b0 + 3u].w).y;
    let a1 = unpack2x16float(scene_geo[b1 + 3u].w).y;
    let a2 = unpack2x16float(scene_geo[b2 + 3u].w).y;
    *out_col_a = a0 * w + a1 * bary.x + a2 * bary.y;
}

fn evaluate_hit_opacity(mat_idx: u32, vert_offset: u32, tri: vec4<u32>, bary: vec2<f32>) -> f32 {
    let m_base = mat_idx * GPU_MAT_STRIDE;
    let m7 = scene_mat_light[m_base + 7u];
    let mflags = m7.w;
    if (mflags & 12u) == 0u {
        return 1.0;
    }
    let base_alpha = bitcast<vec4<f32>>(scene_mat_light[m_base]).w;
    var uv01 = vec4<f32>(0.0);
    var uv23 = vec4<f32>(0.0);
    var v_alpha = 1.0;
    interpolate_hit_uvs(vert_offset, tri, bary, &uv01, &uv23, &v_alpha);
    let base_slot = bitcast<vec4<i32>>(scene_mat_light[m_base + 11u]).x;
    var tex_alpha = 1.0;
    if base_slot >= 0 {
        tex_alpha = sample_atlas_info(base_slot, uv01, uv23).a;
    }
    let alpha = clamp(base_alpha * v_alpha * tex_alpha, 0.0, 1.0);
    if (mflags & 4u) != 0u {
        let cutoff = bitcast<f32>(m7.z);
        return select(0.0, 1.0, alpha >= cutoff);
    }
    return alpha;
}

fn intersect_triangle_mt(orig: vec3<f32>, dir: vec3<f32>, p0: vec3<f32>, p1: vec3<f32>, p2: vec3<f32>, double_sided: bool, flip_winding: bool, t_min: f32, t_max: f32, out_bary: ptr<function, vec2<f32>>, out_front: ptr<function, bool>) -> f32 {
    let e1 = p1 - p0;
    let e2 = p2 - p0;
    let pvec = cross(dir, e2);
    var det = dot(e1, pvec);
    let signed_det = select(det, -det, flip_winding);
    if !double_sided && signed_det <= 0.0 {
        return -1.0;
    }
    if abs(det) <= 1e-20 {
        return -1.0;
    }
    let inv_det = 1.0 / det;
    let tvec = orig - p0;
    let u = dot(tvec, pvec) * inv_det;
    if u < 0.0 || u > 1.0 {
        return -1.0;
    }
    let qvec = cross(tvec, e1);
    let v = dot(dir, qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return -1.0;
    }
    let t = dot(e2, qvec) * inv_det;
    if t < t_min || t > t_max {
        return -1.0;
    }
    *out_bary = vec2<f32>(u, v);
    *out_front = signed_det > 0.0;
    return t;
}

fn raycast_closest(origin: vec3<f32>, dir: vec3<f32>, t_min: f32, t_max_in: f32, check_catcher: bool) -> HitRecord {
    var best: HitRecord;
    best.hit = false;
    best.t = t_max_in;
    best.is_catcher = false;
    var nearest_blend = t_max_in;

    // Optional analytic horizontal shadow-catcher ground plane for primary rays.
    if check_catcher && params.shadow_catcher.w > 0.0 && abs(dir.y) > 1e-8 {
        let ct = (params.shadow_catcher.x - origin.y) / dir.y;
        if ct >= t_min && ct < best.t {
            let hp = origin + dir * ct;
            let rad = params.shadow_catcher.z;
            if rad <= 0.0 || dot(hp.xz, hp.xz) <= rad * rad {
                best.hit = true;
                best.t = ct;
                best.pos = hp;
                best.geom_normal = select(vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), dir.y < 0.0);
                best.front_face = dir.y < 0.0;
                best.is_catcher = true;
            }
        }
    }

    if params.light_tree_info.w == 0u {
        return best;
    }

    let world_inv = safe_inv_dir(dir);
    let root = scene_bvh[0u];
    if intersect_aabb(origin, world_inv, root.aabb_min, root.aabb_max, t_min, best.t) < 0.0 {
        return best;
    }

    var tlas_stack: array<u32, 32>;
    var tlas_sp = 0u;
    tlas_stack[0] = 0u;
    tlas_sp = 1u;

    while tlas_sp > 0u {
        tlas_sp -= 1u;
        let tnode = scene_bvh[tlas_stack[tlas_sp]];
        if tnode.count > 0u {
            for (var k = 0u; k < tnode.count; k++) {
                let inst_idx = tnode.left_first + k;
                let ibase = inst_idx * GPU_INST_STRIDE;
                let ir0 = bitcast<vec4<f32>>(scene_geo[ibase + 3u]);
                let ir1 = bitcast<vec4<f32>>(scene_geo[ibase + 4u]);
                let ir2 = bitcast<vec4<f32>>(scene_geo[ibase + 5u]);
                let inst_meta = scene_geo[ibase + 9u];
                let flags_inst = scene_geo[ibase + 10u].x;
                let flip_winding = (flags_inst & 1u) != 0u;

                let blas_root = inst_meta.x;
                let tri_offset = inst_meta.y;
                let vert_offset = inst_meta.z;
                let mat_idx = inst_meta.w;

                let mflags = scene_mat_light[mat_idx * GPU_MAT_STRIDE + 7u].w;
                // Volumes are always double-sided so rays can enter and exit their boundaries.
                let double_sided = ((mflags & 1u) != 0u) || ((mflags & 32u) != 0u);

                let local_orig = transform_point3x4(ir0, ir1, ir2, origin);
                let local_dir = transform_dir3x4(ir0, ir1, ir2, dir);
                let local_inv = safe_inv_dir(local_dir);

                let broot = scene_bvh[blas_root];
                if intersect_aabb(local_orig, local_inv, broot.aabb_min, broot.aabb_max, t_min, best.t) < 0.0 {
                    continue;
                }

                var blas_stack: array<u32, 32>;
                var blas_sp = 1u;
                blas_stack[0] = blas_root;

                while blas_sp > 0u {
                    blas_sp -= 1u;
                    let bnode = scene_bvh[blas_stack[blas_sp]];
                    if bnode.count > 0u {
                        for (var ti = 0u; ti < bnode.count; ti++) {
                            let local_tri_idx = bnode.left_first + ti;
                            let tri = scene_geo[tri_offset + local_tri_idx];
                            let p0 = load_vertex_pos(vert_offset, tri.x);
                            let p1 = load_vertex_pos(vert_offset, tri.y);
                            let p2 = load_vertex_pos(vert_offset, tri.z);
                            var bary = vec2<f32>(0.0);
                            var front = true;
                            let hit_t = intersect_triangle_mt(local_orig, local_dir, p0, p1, p2, double_sided, flip_winding, t_min, best.t, &bary, &front);
                            if hit_t >= 0.0 {
                                if FEAT_ALPHA && (mflags & 12u) != 0u {
                                    let op = evaluate_hit_opacity(mat_idx, vert_offset, tri, bary);
                                    if op <= 0.0 {
                                        continue;
                                    }
                                    if op < 1.0 {
                                        // Ignore interpolation roundoff at fully opaque vertices
                                        // for guide classification only. Keep the RNG stream intact.
                                        if op > 1e-6 && op < 1.0 - 1e-6 {
                                            nearest_blend = min(nearest_blend, hit_t);
                                        }
                                        if rand_alpha() >= op {
                                            continue;
                                        }
                                    }
                                }
                                best.hit = true;
                                best.t = hit_t;
                                best.bary = bary;
                                best.inst_idx = inst_idx;
                                best.tri_idx = local_tri_idx;
                                best.mat_idx = mat_idx;
                                best.front_face = front;
                                best.is_catcher = false;
                            }
                        }
                    } else {
                        let c0 = bnode.left_first;
                        let c1 = c0 + 1u;
                        let n0 = scene_bvh[c0];
                        let n1 = scene_bvh[c1];
                        let d0 = intersect_aabb(local_orig, local_inv, n0.aabb_min, n0.aabb_max, t_min, best.t);
                        let d1 = intersect_aabb(local_orig, local_inv, n1.aabb_min, n1.aabb_max, t_min, best.t);
                        if d0 >= 0.0 && d1 >= 0.0 && blas_sp + 2u <= 32u {
                            if d0 < d1 {
                                blas_stack[blas_sp] = c1;
                                blas_stack[blas_sp + 1u] = c0;
                            } else {
                                blas_stack[blas_sp] = c0;
                                blas_stack[blas_sp + 1u] = c1;
                            }
                            blas_sp += 2u;
                        } else if d0 >= 0.0 && blas_sp < 32u {
                            blas_stack[blas_sp] = c0;
                            blas_sp += 1u;
                        } else if d1 >= 0.0 && blas_sp < 32u {
                            blas_stack[blas_sp] = c1;
                            blas_sp += 1u;
                        }
                    }
                }
            }
        } else {
            let c0 = tnode.left_first;
            let c1 = c0 + 1u;
            let n0 = scene_bvh[c0];
            let n1 = scene_bvh[c1];
            let d0 = intersect_aabb(origin, world_inv, n0.aabb_min, n0.aabb_max, t_min, best.t);
            let d1 = intersect_aabb(origin, world_inv, n1.aabb_min, n1.aabb_max, t_min, best.t);
            if d0 >= 0.0 && d1 >= 0.0 && tlas_sp + 2u <= 32u {
                if d0 < d1 {
                    tlas_stack[tlas_sp] = c1;
                    tlas_stack[tlas_sp + 1u] = c0;
                } else {
                    tlas_stack[tlas_sp] = c0;
                    tlas_stack[tlas_sp + 1u] = c1;
                }
                tlas_sp += 2u;
            } else if d0 >= 0.0 && tlas_sp < 32u {
                tlas_stack[tlas_sp] = c0;
                tlas_sp += 1u;
            } else if d1 >= 0.0 && tlas_sp < 32u {
                tlas_stack[tlas_sp] = c1;
                tlas_sp += 1u;
            }
        }
    }

    if best.hit && !best.is_catcher {
        let ibase = best.inst_idx * GPU_INST_STRIDE;
        let wr0 = bitcast<vec4<f32>>(scene_geo[ibase + 0u]);
        let wr1 = bitcast<vec4<f32>>(scene_geo[ibase + 1u]);
        let wr2 = bitcast<vec4<f32>>(scene_geo[ibase + 2u]);
        let nr0 = bitcast<vec4<f32>>(scene_geo[ibase + 6u]);
        let nr1 = bitcast<vec4<f32>>(scene_geo[ibase + 7u]);
        let nr2 = bitcast<vec4<f32>>(scene_geo[ibase + 8u]);
        let inst_meta = scene_geo[ibase + 9u];
        let flip_winding = (scene_geo[ibase + 10u].x & 1u) != 0u;
        let tri = scene_geo[inst_meta.y + best.tri_idx];
        let p0 = load_vertex_pos(inst_meta.z, tri.x);
        let p1 = load_vertex_pos(inst_meta.z, tri.y);
        let p2 = load_vertex_pos(inst_meta.z, tri.z);
        let w = 1.0 - best.bary.x - best.bary.y;
        let local_pos = p0 * w + p1 * best.bary.x + p2 * best.bary.y;
        best.pos = transform_point3x4(wr0, wr1, wr2, local_pos);

        var local_gn = cross(p1 - p0, p2 - p0);
        if flip_winding {
            local_gn = -local_gn;
        }
        var world_gn = normalize(transform_dir3x4(nr0, nr1, nr2, local_gn));
        if !best.front_face {
            world_gn = -world_gn;
        }
        best.geom_normal = world_gn;
    }
    // Include rejected layers in front of the hit. Traversal can also test
    // Blend triangles behind a closer opaque surface, which must not count.
    best.stochastic_blend = nearest_blend < t_max_in && nearest_blend <= best.t;
    return best;
}

// Unified shadow ray visibility: returns RGB transmittance in [0, 1]^3.
// Handles opaque occluders, alpha mask/blend, thin-walled glass tint, and Beer-Lambert medium optical depth.
fn raycast_shadow(origin_in: vec3<f32>, dir: vec3<f32>, max_dist: f32, start_med_extinction: vec3<f32>) -> vec3<f32> {
    if params.light_tree_info.w == 0u || max_dist <= 1e-6 {
        return exp(-start_med_extinction * max(max_dist, 0.0));
    }

    var transmittance = vec3<f32>(1.0);
    var cur_origin = origin_in;
    var remaining = max_dist;
    var cur_ext = start_med_extinction;

    // Step through up to 8 transparent / straight-through dielectric boundaries along the shadow ray.
    for (var step = 0u; step < 8u; step++) {
        let hit = raycast_closest(cur_origin, dir, 1e-5, remaining, false);
        if !hit.hit {
            transmittance *= exp(-cur_ext * remaining);
            return transmittance;
        }
        transmittance *= exp(-cur_ext * hit.t);

        let m_base = hit.mat_idx * GPU_MAT_STRIDE;
        let m0 = bitcast<vec4<f32>>(scene_mat_light[m_base + 0u]);
        let m1 = bitcast<vec4<f32>>(scene_mat_light[m_base + 1u]);
        let m7 = scene_mat_light[m_base + 7u];
        let m8 = bitcast<vec4<f32>>(scene_mat_light[m_base + 8u]);
        let mflags = m7.w;

        // Straight-through shadow transmission for thin-walled glass or matched-IOR (ior == 0 / 1) volumes.
        let trans_factor = m1.w;
        let metallic = m1.x;
        let rough = m1.y;
        let ior = m1.z;
        let thin_wall = (mflags & 16u) != 0u;
        let matched = ior == 0.0 || abs(ior - 1.0) < 1e-4;
        if FEAT_TRANSMISSION && trans_factor > 0.0 && metallic < 1.0 && (thin_wall || matched || rough < 0.08) {
            let cos_i = abs(dot(dir, hit.geom_normal));
            let f_refl = select(schlick_fresnel_scalar(cos_i, ior_to_f0(ior)), 0.0, matched);
            let tint = select(sqrt(clamp(m0.rgb, vec3<f32>(0.0), vec3<f32>(1.0))), clamp(m0.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), thin_wall);
            transmittance *= (1.0 - metallic) * trans_factor * (1.0 - f_refl) * tint;
            if FEAT_VOLUME && !thin_wall && (mflags & 32u) != 0u {
                // Entering or exiting a homogeneous absorbing volume updates active extinction.
                cur_ext = select(vec3<f32>(0.0), m8.xyz, hit.front_face);
            }
            if max(max(transmittance.x, transmittance.y), transmittance.z) < 1e-5 {
                return vec3<f32>(0.0);
            }
            remaining -= hit.t;
            cur_origin = offset_ray_origin(hit.pos, dir, -hit.geom_normal);
            continue;
        }
        return vec3<f32>(0.0);
    }
    return vec3<f32>(0.0);
}
