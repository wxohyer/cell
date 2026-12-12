// Unified glTF PBR BSDF cascade (Clearcoat -> Sheen -> Transmission -> Specular -> Diffuse)
// Ported and adapted from three-gpu-pathtracer/src/webgpu/shadingModels/GLTFShadingModel.js,
// nodes/ggx.wgsl.js, nodes/eon.wgsl.js, nodes/sheen.wgsl.js, and nodes/material.wgsl.js.

// --- 3D Turquin Multiscatter Energy LUT Sampling ---

const TURQUIN_IOR_STEPS: f32 = 15.0;
const TURQUIN_DEPTH: f32 = 31.0;

fn sample_turquin_conductor(cos_theta: f32, roughness: f32) -> f32 {
    let u = clamp(cos_theta, 0.0, 1.0) * (31.0 / 32.0) + (0.5 / 32.0);
    let v = clamp(roughness, 0.0, 1.0) * (31.0 / 32.0) + (0.5 / 32.0);
    let w = 0.5 / TURQUIN_DEPTH;
    return clamp(textureSampleLevel(turquin_lut, lut_sampler, vec3<f32>(u, v, w), 0.0).r, 1e-4, 1.0);
}

fn turquin_ior_coord(ior: f32) -> f32 {
    let clamped = clamp(ior, 1.0, 3.0);
    // Inverse of `ior = 1.0 + 2.0 * t^2` -> `t = sqrt((ior - 1.0) * 0.5)`.
    let t = sqrt((clamped - 1.0) * 0.5);
    return clamp(t * (TURQUIN_IOR_STEPS - 1.0) + 0.5, 0.5, TURQUIN_IOR_STEPS - 0.5);
}

fn sample_turquin_dielectric(cos_theta: f32, roughness: f32, ior: f32) -> f32 {
    if ior == 0.0 || abs(ior - 1.0) < 1e-4 {
        return 0.0;
    }
    let u = clamp(cos_theta, 0.0, 1.0) * (31.0 / 32.0) + (0.5 / 32.0);
    let v = clamp(roughness, 0.0, 1.0) * (31.0 / 32.0) + (0.5 / 32.0);
    let z = (1.0 + turquin_ior_coord(ior)) / TURQUIN_DEPTH;
    return clamp(textureSampleLevel(turquin_lut, lut_sampler, vec3<f32>(u, v, z), 0.0).r, 0.0, 1.0);
}

fn sample_turquin_transmissive(cos_theta: f32, roughness: f32, ior: f32, front_face: bool) -> f32 {
    if ior == 0.0 || abs(ior - 1.0) < 1e-4 {
        return 1.0;
    }
    let u = clamp(cos_theta, 0.0, 1.0) * (31.0 / 32.0) + (0.5 / 32.0);
    let v = clamp(roughness, 0.0, 1.0) * (31.0 / 32.0) + (0.5 / 32.0);
    let base_slice = select(1.0 + TURQUIN_IOR_STEPS, 1.0, front_face);
    let z = (base_slice + turquin_ior_coord(ior)) / TURQUIN_DEPTH;
    return clamp(textureSampleLevel(turquin_lut, lut_sampler, vec3<f32>(u, v, z), 0.0).g, 1e-4, 1.0);
}

// --- Shading Normal Regularization (prevents black fringes on normal-mapped grazing edges) ---

fn mapped_normal(texel: vec3<f32>, scale: f32, t: vec3<f32>, b: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let local = texel * 2.0 - vec3<f32>(1.0);
    // glTF scales both tangent axes only. Factor out max(1, scale) before
    // normalization so even large finite scales cannot overflow the squared length.
    let xy = local.xy * min(1.0, scale);
    let z = max(local.z, 0.0) / max(1.0, scale);
    let v = t * xy.x + b * xy.y + n * z;
    if dot(v, v) <= 1e-20 {
        return n;
    }
    return normalize(v);
}

fn valid_shading_normal(ns: vec3<f32>, ng: vec3<f32>, wo: vec3<f32>) -> vec3<f32> {
    let z = dot(wo, ng);
    let cos_n = dot(ns, ng);
    let limit = min(0.9 * z, 0.01);
    if cos_n > 0.0 && 2.0 * dot(wo, ns) * cos_n - z >= limit {
        return ns;
    }

    // Rotate towards ng in the original tilt plane. Projecting the reflected
    // ray onto the surface instead can rotate the azimuth of a normal-map detail.
    let tilt = ns - ng * cos_n;
    if z <= 1e-6 || dot(tilt, tilt) <= 1e-12 {
        return ng;
    }
    let axis = normalize(tilt);
    let x = dot(wo, axis);
    // The reflected ray's height is z*cos(2θ) + x*sin(2θ). Solve for
    // tan(θ) at the limit, rationalizing the positive root when x < 0.
    let root = sqrt(x * x + (z - limit) * (z + limit));
    let sin_cos = select(vec2<f32>(z - limit, root - x), vec2<f32>(root + x, z + limit), x >= 0.0);
    return normalize(axis * sin_cos.x + ng * sin_cos.y);
}

// --- Surface Record Unpacking & Evaluation ---

fn glossy_roughness_floor(scatter: ScatterRecord) -> f32 {
    let threshold = params.light_weights.w;
    // Cosine-sampled paths (including SSS entry) already span a hemisphere.
    // Retain their broad filter to suppress sparse caustics at low SPP.
    if scatter.is_diffuse {
        return min(threshold, 0.5);
    }
    // For glossy paths only broaden after unlikely directions, not merely
    // because the previous surface was rough. Zero disables the filter.
    if scatter.pdf >= threshold {
        return 0.0;
    }
    return 0.5 * sqrt(1.0 - scatter.pdf / threshold);
}

fn evaluate_surface_record(hit: HitRecord, ray_dir: vec3<f32>, roughness_floor: f32) -> SurfaceRecord {
    var surf: SurfaceRecord;
    let world_wo = -ray_dir;

    let ibase = hit.inst_idx * GPU_INST_STRIDE;
    let inst_meta = scene_geo[ibase + 9u];
    let tri = scene_geo[inst_meta.y + hit.tri_idx];
    let vert_offset = inst_meta.z;

    let w = 1.0 - hit.bary.x - hit.bary.y;
    let b0 = vert_offset + tri.x * GPU_VERT_STRIDE;
    let b1 = vert_offset + tri.y * GPU_VERT_STRIDE;
    let b2 = vert_offset + tri.z * GPU_VERT_STRIDE;

    let uv01 = triangle_vertex_uv(b0, b1, b2, 1u, hit.bary);
    let uv23 = triangle_vertex_uv(b0, b1, b2, 2u, hit.bary);

    let c0 = vec4<f32>(unpack2x16float(scene_geo[b0 + 3u].z), unpack2x16float(scene_geo[b0 + 3u].w));
    let c1 = vec4<f32>(unpack2x16float(scene_geo[b1 + 3u].z), unpack2x16float(scene_geo[b1 + 3u].w));
    let c2 = vec4<f32>(unpack2x16float(scene_geo[b2 + 3u].z), unpack2x16float(scene_geo[b2 + 3u].w));
    let vert_col = c0 * w + c1 * hit.bary.x + c2 * hit.bary.y;

    let flat_shading = (tri.w & 1u) != 0u;
    var shading_n = hit.geom_normal;
    if !flat_shading {
        let nr0 = bitcast<vec4<f32>>(scene_geo[ibase + 6u]);
        let nr1 = bitcast<vec4<f32>>(scene_geo[ibase + 7u]);
        let nr2 = bitcast<vec4<f32>>(scene_geo[ibase + 8u]);
        let ln0 = oct_decode_snorm16x2(scene_geo[b0].w);
        let ln1 = oct_decode_snorm16x2(scene_geo[b1].w);
        let ln2 = oct_decode_snorm16x2(scene_geo[b2].w);
        let ln = ln0 * w + ln1 * hit.bary.x + ln2 * hit.bary.y;
        var wn = normalize(transform_dir3x4(nr0, nr1, nr2, ln));
        // Match the geometric normal: front_face already uses world winding.
        let mirrored = (scene_geo[ibase + 10u].x & 1u) != 0u;
        if hit.front_face == mirrored {
            wn = -wn;
        }
        shading_n = wn;
    }

    let lt0 = oct_decode_snorm16x2(scene_geo[b0 + 3u].x);
    let lt1 = oct_decode_snorm16x2(scene_geo[b1 + 3u].x);
    let lt2 = oct_decode_snorm16x2(scene_geo[b2 + 3u].x);
    let lt = lt0 * w + lt1 * hit.bary.x + lt2 * hit.bary.y;
    // The oriented normal already accounts for reflection. Keep both UV axes
    // fixed on the back face by undoing only the face flip in the cross product.
    let t_sign = select(-1.0, 1.0, bitcast<f32>(scene_geo[b0 + 3u].y) >= 0.0)
        * select(-1.0, 1.0, hit.front_face);
    // Tangents follow surface displacements (A), not normals (inverse transpose).
    let wr0 = bitcast<vec4<f32>>(scene_geo[ibase]);
    let wr1 = bitcast<vec4<f32>>(scene_geo[ibase + 1u]);
    let wr2 = bitcast<vec4<f32>>(scene_geo[ibase + 2u]);
    let transformed_t = transform_dir3x4(wr0, wr1, wr2, lt);
    var world_t = transformed_t - shading_n * dot(shading_n, transformed_t);
    if dot(world_t, world_t) > 1e-12 * dot(transformed_t, transformed_t) {
        world_t = normalize(world_t);
    } else {
        world_t = build_orthonormal_basis(shading_n)[0];
    }
    let world_b = normalize(cross(shading_n, world_t)) * t_sign;

    // Unpack GpuMaterial (16 vec4s).
    let m_base = hit.mat_idx * GPU_MAT_STRIDE;
    let m0 = bitcast<vec4<f32>>(scene_mat_light[m_base + 0u]);
    let m1 = bitcast<vec4<f32>>(scene_mat_light[m_base + 1u]);
    let m2 = bitcast<vec4<f32>>(scene_mat_light[m_base + 2u]);
    let m3 = bitcast<vec4<f32>>(scene_mat_light[m_base + 3u]);
    let m4 = bitcast<vec4<f32>>(scene_mat_light[m_base + 4u]);
    let m5 = bitcast<vec4<f32>>(scene_mat_light[m_base + 5u]);
    let m6 = bitcast<vec4<f32>>(scene_mat_light[m_base + 6u]);
    let m7 = scene_mat_light[m_base + 7u];
    let m9 = bitcast<vec4<f32>>(scene_mat_light[m_base + 9u]);
    let slots_0_3 = bitcast<vec4<i32>>(scene_mat_light[m_base + 11u]);
    let slots_4_7 = bitcast<vec4<i32>>(scene_mat_light[m_base + 12u]);
    let slots_8_11 = bitcast<vec4<i32>>(scene_mat_light[m_base + 13u]);
    let slot_12 = bitcast<vec4<i32>>(scene_mat_light[m_base + 14u]).x;

    let mflags = m7.w;
    surf.double_sided = (mflags & 1u) != 0u;
    surf.unlit = (mflags & 2u) != 0u;
    surf.thin_walled = (mflags & 16u) != 0u;
    surf.has_volume = (mflags & 32u) != 0u;
    surf.has_subsurface = (mflags & 64u) != 0u;
    surf.front_face = hit.front_face;
    surf.face_normal = hit.geom_normal;

    var base_rgba = vec4<f32>(m0.rgb * max(vert_col.rgb, vec3<f32>(0.0)), m0.a * clamp(vert_col.a, 0.0, 1.0));
    if slots_0_3.x >= 0 {
        let tex = sample_atlas_info(slots_0_3.x, uv01, uv23);
        base_rgba = vec4<f32>(base_rgba.rgb * tex.rgb, base_rgba.a * tex.a);
    }
    surf.color = max(base_rgba.rgb, vec3<f32>(0.0));
    surf.opacity = clamp(base_rgba.a, 0.0, 1.0);

    var metallic = m1.x;
    var roughness = m1.y;
    if slots_0_3.y >= 0 {
        let mr = sample_atlas_info(slots_0_3.y, uv01, uv23);
        roughness *= mr.g;
        metallic *= mr.b;
    }
    surf.metallic = clamp(metallic, 0.0, 1.0);

    // Apply the same floor after texture lookup for evaluation, sampling and MIS.
    let min_ggx = max(0.02, roughness_floor);
    surf.roughness = clamp(roughness, min_ggx, 1.0);
    // No independent diffuse roughness is authored. Use the Lambert limit of
    // EON so neither the metallic-roughness map nor FilterGlossy alters it.
    surf.diffuse_roughness = 0.0;

    let raw_ior = m1.z;
    surf.matched_ior = raw_ior == 0.0 || abs(raw_ior - 1.0) < 1e-4;
    surf.ior = select(max(raw_ior, 1.0), 1.0, surf.matched_ior);
    surf.eta = select(select(surf.ior, 1.0 / surf.ior, hit.front_face), 1.0, surf.matched_ior);
    surf.f0 = select(ior_to_f0(surf.ior), 0.0, surf.matched_ior);

    var trans = m1.w;
    if FEAT_TRANSMISSION && slots_4_7.z >= 0 {
        trans *= sample_atlas_info(slots_4_7.z, uv01, uv23).r;
    }
    surf.transmission = select(0.0, clamp(trans, 0.0, 1.0), FEAT_TRANSMISSION);

    surf.emissive = material_emission(m2.xyz, slots_0_3.w, uv01, uv23);

    var spec_w = m3.w;
    var spec_c = m3.xyz;
    if slots_4_7.x >= 0 {
        spec_w *= sample_atlas_info(slots_4_7.x, uv01, uv23).a;
    }
    if slots_4_7.y >= 0 {
        spec_c *= sample_atlas_info(slots_4_7.y, uv01, uv23).rgb;
    }
    surf.specular_weight = clamp(spec_w, 0.0, 1.0);
    surf.specular_color = max(spec_c, vec3<f32>(0.0));

    // Normal map perturbation + reflection/view validity clamping.
    var final_n = shading_n;
    if slots_0_3.z >= 0 && m2.w > 0.0 {
        let nmap = sample_atlas_info(slots_0_3.z, uv01, uv23).rgb;
        final_n = mapped_normal(nmap, m2.w, world_t, world_b, shading_n);
    }
    final_n = valid_shading_normal(final_n, hit.geom_normal, world_wo);
    surf.normal = final_n;

    // Re-orthonormalize tangent frame around `final_n` and apply `KHR_materials_anisotropy` rotation/map.
    var basis_t = world_t - final_n * dot(final_n, world_t);
    if dot(basis_t, basis_t) > 1e-12 {
        basis_t = normalize(basis_t);
    } else {
        basis_t = build_orthonormal_basis(final_n)[0];
    }
    var basis_b = normalize(cross(final_n, basis_t)) * t_sign;

    surf.anisotropy = 0.0;
    if FEAT_ANISOTROPY {
        var aniso_strength = m6.w;
        var dir_xy = vec2<f32>(1.0, 0.0);
        if slot_12 >= 0 {
            let atex = sample_atlas_info(slot_12, uv01, uv23).rgb;
            let mapped = atex.rg * 2.0 - vec2<f32>(1.0);
            let mlen = length(mapped);
            if mlen > 1e-5 {
                dir_xy = mapped / mlen;
            }
            aniso_strength *= atex.b * min(mlen, 1.0);
        }
        surf.anisotropy = clamp(aniso_strength, 0.0, 1.0);
        if surf.anisotropy > 0.0 {
            let rcos = bitcast<f32>(m7.x);
            let rsin = bitcast<f32>(m7.y);
            let rot_dir = vec2<f32>(
                rcos * dir_xy.x - rsin * dir_xy.y,
                rsin * dir_xy.x + rcos * dir_xy.y
            );
            let new_t = normalize(basis_t * rot_dir.x + basis_b * rot_dir.y);
            basis_b = normalize(cross(final_n, new_t));
            basis_t = new_t;
        }
    }
    surf.normal_basis = mat3x3<f32>(basis_t, basis_b, final_n);
    surf.normal_inv_basis = transpose(surf.normal_basis);

    // Clearcoat.
    surf.clearcoat = 0.0;
    surf.clearcoat_roughness = 0.02;
    surf.clearcoat_ior = 1.5;
    surf.clearcoat_tint = vec3<f32>(1.0);
    surf.clearcoat_normal = final_n;
    surf.clearcoat_basis = surf.normal_basis;
    surf.clearcoat_inv_basis = surf.normal_inv_basis;

    if FEAT_CLEARCOAT {
        var cw = m4.x;
        var cr = m4.y;
        if slots_4_7.w >= 0 {
            cw *= sample_atlas_info(slots_4_7.w, uv01, uv23).r;
        }
        if slots_8_11.x >= 0 {
            cr *= sample_atlas_info(slots_8_11.x, uv01, uv23).g;
        }
        surf.clearcoat = clamp(cw, 0.0, 1.0);
        surf.clearcoat_roughness = clamp(cr, min_ggx, 1.0);
        surf.clearcoat_ior = m4.z;
        surf.clearcoat_tint = clamp(vec3<f32>(m4.w, m5.x, m5.y), vec3<f32>(0.0), vec3<f32>(1.0));

        var coat_n = shading_n;
        if slots_8_11.y >= 0 {
            let cn_tex = sample_atlas_info(slots_8_11.y, uv01, uv23).rgb;
            coat_n = mapped_normal(cn_tex, 1.0, world_t, world_b, shading_n);
        }
        coat_n = valid_shading_normal(coat_n, hit.geom_normal, world_wo);
        surf.clearcoat_normal = coat_n;
        surf.clearcoat_basis = build_orthonormal_basis(coat_n);
        surf.clearcoat_inv_basis = transpose(surf.clearcoat_basis);
    }

    // Sheen.
    surf.sheen = 0.0;
    surf.sheen_roughness = 0.07;
    surf.sheen_color = vec3<f32>(0.0);
    if FEAT_SHEEN {
        var sw = m5.z;
        var sr_val = m5.w;
        var sc = m6.xyz;
        if slots_8_11.z >= 0 {
            sc *= sample_atlas_info(slots_8_11.z, uv01, uv23).rgb;
        }
        if slots_8_11.w >= 0 {
            sr_val *= sample_atlas_info(slots_8_11.w, uv01, uv23).a;
        }
        surf.sheen = clamp(sw, 0.0, 1.0);
        surf.sheen_roughness = clamp(sr_val, max(0.07, roughness_floor), 1.0);
        surf.sheen_color = max(sc, vec3<f32>(0.0));
    }

    surf.sss_weight = select(0.0, clamp(m9.w, 0.0, 1.0), FEAT_SUBSURFACE && surf.has_subsurface);
    return surf;
}

// --- GGX Anisotropic Microfacet Distribution, VNDF Sampling & Smith Visibility ---

fn ggx_sample_vndf(wo: vec3<f32>, alpha: vec2<f32>, uv: vec2<f32>) -> vec3<f32> {
    let v = normalize(vec3<f32>(alpha * wo.xy, max(wo.z, MIN_INCIDENT_COS)));
    let t1 = select(vec3<f32>(1.0, 0.0, 0.0), normalize(cross(v, vec3<f32>(0.0, 0.0, 1.0))), v.z < 0.9999);
    let t2 = cross(t1, v);
    let a = 1.0 / (1.0 + v.z);
    let r = sqrt(uv.x);
    let phi = select(PI + (uv.y - a) / max(1.0 - a, 1e-7) * PI, (uv.y / max(a, 1e-7)) * PI, uv.y < a);
    let p1 = r * cos(phi);
    let p2 = r * sin(phi) * select(1.0, v.z, uv.y >= a);
    let n = p1 * t1 + p2 * t2 + v * sqrt(max(0.0, 1.0 - p1 * p1 - p2 * p2));
    return normalize(vec3<f32>(alpha * n.xy, max(0.0, n.z)));
}

fn ggx_lambda(v: vec3<f32>, alpha: vec2<f32>) -> f32 {
    let nz = max(abs(v.z), MIN_INCIDENT_COS);
    let t = (alpha.x * alpha.x * v.x * v.x + alpha.y * alpha.y * v.y * v.y) / (nz * nz);
    return (-1.0 + sqrt(1.0 + t)) * 0.5;
}

fn ggx_g1(v: vec3<f32>, alpha: vec2<f32>) -> f32 {
    return 1.0 / (1.0 + ggx_lambda(v, alpha));
}

fn ggx_smith_visibility(v: vec3<f32>, l: vec3<f32>, alpha: vec2<f32>) -> f32 {
    let nv = max(abs(v.z), MIN_INCIDENT_COS);
    let nl = max(abs(l.z), MIN_INCIDENT_COS);
    let gv = nl * length(vec3<f32>(alpha.x * v.x, alpha.y * v.y, nv));
    let gl = nv * length(vec3<f32>(alpha.x * l.x, alpha.y * l.y, nl));
    return 0.5 / max(gv + gl, 1e-7);
}

fn ggx_d(h: vec3<f32>, alpha: vec2<f32>) -> f32 {
    if h.z <= 0.0 {
        return 0.0;
    }
    let a2 = alpha.x * alpha.y;
    let v = vec3<f32>(alpha.y * h.x, alpha.x * h.y, a2 * h.z);
    let v2 = dot(v, v);
    if v2 <= 1e-20 {
        return 0.0;
    }
    let w2 = a2 / v2;
    return a2 * w2 * w2 * INV_PI;
}

fn ggx_specular_brdf(v: vec3<f32>, l: vec3<f32>, h: vec3<f32>, alpha: vec2<f32>) -> f32 {
    return ggx_d(h, alpha) * ggx_smith_visibility(v, l, alpha);
}

fn ggx_reflection_pdf(v: vec3<f32>, h: vec3<f32>, alpha: vec2<f32>) -> f32 {
    let nv = max(v.z, MIN_INCIDENT_COS);
    return ggx_d(h, alpha) * ggx_g1(v, alpha) / (4.0 * nv);
}

fn ggx_refraction_btdf(v: vec3<f32>, l: vec3<f32>, h: vec3<f32>, alpha: vec2<f32>, eta: f32) -> f32 {
    // `eta = n_i / n_t` -> generalized half-vector denominator `eta * (V.H) + (L.H)`.
    let nv = max(abs(v.z), MIN_INCIDENT_COS);
    let nl = max(abs(l.z), MIN_INCIDENT_COS);
    let hv = dot(v, h);
    let hl = dot(l, h);
    let denom = eta * hv + hl;
    if abs(denom) <= 1e-6 {
        return 0.0;
    }
    let d = ggx_d(h, alpha);
    let g2 = 1.0 / (1.0 + ggx_lambda(v, alpha) + ggx_lambda(l, alpha));
    return d * g2 * abs(hv) * abs(hl) / max(nv * nl * denom * denom, 1e-7);
}

fn ggx_refraction_pdf(v: vec3<f32>, l: vec3<f32>, h: vec3<f32>, alpha: vec2<f32>, eta: f32) -> f32 {
    let nv = max(abs(v.z), MIN_INCIDENT_COS);
    let hv = dot(v, h);
    let hl = dot(l, h);
    let denom = eta * hv + hl;
    if abs(denom) <= 1e-6 {
        return 0.0;
    }
    return ggx_d(h, alpha) * ggx_g1(v, alpha) * abs(hv) * abs(hl) / max(nv * denom * denom, 1e-7);
}

fn thin_wall_transmission_alpha(alpha_b: f32, ior: f32) -> f32 {
    let scale = clamp(0.65 * ior - 0.35, 0.0, 1.0);
    let r = sqrt(alpha_b) * scale;
    return max(r * r, 0.0004);
}

// --- Energy-Preserving Oren-Nayar (EON) diffuse with cosine-hemisphere sampling ---

fn eon_directional_albedo(mu: f32, r: f32, a_coeff: f32) -> f32 {
    let mc = 1.0 - clamp(mu, 0.0, 1.0);
    let g_over_pi = mc * (0.0571085289 + mc * (0.491881867 + mc * (-0.332181442 + mc * 0.0714429953)));
    return a_coeff * (1.0 + r * g_over_pi);
}

fn eval_eon_diffuse(nv: f32, nl: f32, vh: f32, color: vec3<f32>, diff_rough: f32) -> vec3<f32> {
    if diff_rough < 1e-4 {
        return color * INV_PI;
    }
    let rho = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    let a = 1.0 / (1.0 + (0.5 - 2.0 / (3.0 * PI)) * diff_rough);
    let vl = 2.0 * vh * vh - 1.0;
    let s = vl - nv * nl;
    let s_over_t = select(s, s / max(max(nv, nl), 1e-6), s > 0.0);
    let single = (color * INV_PI) * a * (1.0 + diff_rough * s_over_t);

    let avg_albedo = a * (1.0 + (2.0 / 3.0 - 28.0 / (15.0 * PI)) * diff_rough);
    let ev = eon_directional_albedo(nv, diff_rough, a);
    let el = eon_directional_albedo(nl, diff_rough, a);
    let rho_ms = (rho * rho * avg_albedo) / max(vec3<f32>(1e-6), vec3<f32>(1.0) - rho * (1.0 - avg_albedo));
    let multi = (rho_ms * INV_PI) * max(0.0, 1.0 - ev) * max(0.0, 1.0 - el) / max(1e-6, 1.0 - avg_albedo);
    return single + multi;
}

fn cosine_hemisphere_sample(uv: vec2<f32>) -> vec3<f32> {
    let r = sqrt(uv.x);
    let phi = TWO_PI * uv.y;
    return vec3<f32>(r * cos(phi), r * sin(phi), sqrt(max(0.0, 1.0 - uv.x)));
}

// --- Estevez & Kulla "Charlie" Velvet Sheen ---

fn velvet_l(x: f32, one_minus_a2: f32) -> f32 {
    let a = mix(21.5473, 25.3245, one_minus_a2);
    let b = mix(3.82987, 3.32435, one_minus_a2);
    let c = mix(0.19823, 0.16801, one_minus_a2);
    let d = mix(-1.97760, -1.27393, one_minus_a2);
    let e = mix(-4.32054, -4.85967, one_minus_a2);
    return a / (1.0 + b * pow(abs(x), c)) + d * x + e;
}

fn velvet_lambda(cos_t: f32, one_minus_a2: f32) -> f32 {
    if abs(cos_t) < 0.5 {
        return exp(velvet_l(cos_t, one_minus_a2));
    }
    return exp(2.0 * velvet_l(0.5, one_minus_a2) - velvet_l(1.0 - cos_t, one_minus_a2));
}

fn eval_sheen_brdf(wo: vec3<f32>, wi: vec3<f32>, wh: vec3<f32>, surf: SurfaceRecord) -> vec3<f32> {
    let co = clamp(wo.z, 1e-3, 1.0);
    let ci = clamp(wi.z, 1e-3, 1.0);
    let alpha = max(surf.sheen_roughness, 0.07) * max(surf.sheen_roughness, 0.07);
    let inv_a = 1.0 / alpha;
    let sin_h2 = max(1.0 - wh.z * wh.z, 1e-4);
    let d = (2.0 + inv_a) * pow(sin_h2, 0.5 * inv_a) * INV_TWO_PI;
    let oma = 1.0 - alpha;
    let oma2 = oma * oma;
    let g = 1.0 / (1.0 + velvet_lambda(co, oma2) + velvet_lambda(ci, oma2));
    return surf.sheen_color * (d * g / (4.0 * co * ci));
}

fn sheen_albedo_scaling(wo: vec3<f32>, wi: vec3<f32>, surf: SurfaceRecord) -> f32 {
    let alpha = max(surf.sheen_roughness, 0.07) * max(surf.sheen_roughness, 0.07);
    let max_sc = max(max(surf.sheen_color.x, surf.sheen_color.y), surf.sheen_color.z);
    if max_sc <= 0.0 {
        return 1.0;
    }
    let base_term = 1.0 / (4.16526551 + exp(-7.97291361 * sqrt(alpha) + 6.33516894));
    let co = 1.0 - clamp(wo.z, 0.0, 1.0);
    let ci = 1.0 - clamp(wi.z, 0.0, 1.0);
    let eo = 0.65584461 * co * co * co + base_term;
    let ei = 0.65584461 * ci * ci * ci + base_term;
    return clamp(min(1.0 - max_sc * eo, 1.0 - max_sc * ei), 0.0, 1.0);
}

// --- Lobe Selection Weights, BSDF Evaluation & Importance Sampling ---

fn compute_aniso_alpha(surf: SurfaceRecord) -> vec2<f32> {
    let ab = surf.roughness * surf.roughness;
    if !FEAT_ANISOTROPY || surf.anisotropy <= 0.0 {
        return vec2<f32>(ab);
    }
    let at = mix(ab, 1.0, surf.anisotropy * surf.anisotropy);
    return vec2<f32>(at, ab);
}

fn compute_lobe_weights(wo: vec3<f32>, wo_coat: vec3<f32>, surf: SurfaceRecord) -> vec4<f32> {
    // Returns `(w_coat, w_spec, w_trans, w_diff_or_sheen)`.
    var rem = 1.0;
    var w_coat = 0.0;
    if FEAT_CLEARCOAT && surf.clearcoat > 0.0 && surf.clearcoat_ior != 0.0 && abs(surf.clearcoat_ior - 1.0) > 1e-4 {
        let cf0 = ior_to_f0(surf.clearcoat_ior);
        w_coat = surf.clearcoat * schlick_fresnel_scalar(clamp(wo_coat.z, 0.0, 1.0), cf0);
        rem -= w_coat;
    }

    let diel_f = select(dielectric_fresnel_exact(clamp(wo.z, 0.0, 1.0), surf.eta), 0.0, surf.matched_ior);
    let f_est = mix(diel_f * surf.specular_weight, 1.0, surf.metallic);
    let w_spec = rem * (surf.metallic + (1.0 - surf.metallic) * (1.0 - surf.transmission) * f_est);
    rem = max(0.0, rem - w_spec);

    var w_trans = 0.0;
    if FEAT_TRANSMISSION && surf.transmission > 0.0 && surf.metallic < 1.0 {
        w_trans = rem * surf.transmission;
        rem = max(0.0, rem - w_trans);
    }

    var w_diff = rem * (1.0 - surf.sss_weight);
    // Ensure non-zero diffuse/sheen weight when sheen is active even on dark/metallic bases.
    if FEAT_SHEEN && surf.sheen > 0.0 && max(max(surf.sheen_color.x, surf.sheen_color.y), surf.sheen_color.z) > 0.0 {
        w_diff = max(w_diff, 0.1 * surf.sheen);
    }
    let sum = w_coat + w_spec + w_trans + w_diff;
    if sum <= 1e-7 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    return vec4<f32>(w_coat, w_spec, w_trans, w_diff) / sum;
}

fn bsdf_eval(wo: vec3<f32>, wi: vec3<f32>, wh: vec3<f32>, surf: SurfaceRecord) -> vec3<f32> {
    let nv = max(wo.z, MIN_INCIDENT_COS);
    let nl = wi.z;
    let vh = clamp(abs(dot(wo, wh)), 0.0, 1.0);

    var result = vec3<f32>(0.0);
    var attenuation = vec3<f32>(1.0);

    // 1. Clearcoat layer (supports arbitrary coat IOR + coat absorption tint).
    if FEAT_CLEARCOAT && surf.clearcoat > 0.0 {
        let to_coat = surf.clearcoat_inv_basis * surf.normal_basis;
        let vc = normalize(to_coat * wo);
        let lc = normalize(to_coat * wi);
        if vc.z > 0.0 {
            let coat_matched = surf.clearcoat_ior == 0.0 || abs(surf.clearcoat_ior - 1.0) < 1e-4;
            if nl > 0.0 && lc.z > 0.0 && !coat_matched {
                let hc = normalize(vc + lc);
                let ca = surf.clearcoat_roughness * surf.clearcoat_roughness;
                let cf0 = ior_to_f0(surf.clearcoat_ior);
                let ess = sample_turquin_conductor(vc.z, surf.clearcoat_roughness);
                let boost = 1.0 + cf0 * (1.0 - ess) / ess;
                let c_spec = ggx_specular_brdf(vc, lc, hc, vec2<f32>(ca)) * boost;
                let c_fr = schlick_fresnel_scalar(abs(dot(vc, hc)), cf0);
                result += surf.clearcoat * c_fr * c_spec;
            }
            let c_ess_fr = select(
                sample_turquin_dielectric(vc.z, surf.clearcoat_roughness, surf.clearcoat_ior)
                    * (1.0 + ior_to_f0(surf.clearcoat_ior) * (1.0 - sample_turquin_conductor(vc.z, surf.clearcoat_roughness)) / sample_turquin_conductor(vc.z, surf.clearcoat_roughness)),
                0.0,
                coat_matched
            );
            let tint_factor = mix(vec3<f32>(1.0), surf.clearcoat_tint, surf.clearcoat);
            attenuation *= (1.0 - surf.clearcoat * clamp(c_ess_fr, 0.0, 1.0)) * tint_factor;
        }
    }

    // 2. Sheen layer.
    if FEAT_SHEEN && nl > 0.0 && surf.sheen > 0.0 {
        result += attenuation * surf.sheen * eval_sheen_brdf(wo, wi, wh, surf);
        attenuation *= mix(1.0, sheen_albedo_scaling(wo, wi, surf), surf.sheen);
    }

    let alpha = compute_aniso_alpha(surf);
    let comp_rough = sqrt(sqrt(0.5 * dot(alpha, alpha)));

    // 3. Transmission lobe (reflection + refraction for ThinSheet and Solid dielectrics).
    if FEAT_TRANSMISSION && surf.transmission > 0.0 && surf.metallic < 1.0 {
        let f_cos = select(vh, nv, surf.thin_walled);
        let f_diel = select(dielectric_fresnel_exact(f_cos, surf.eta), 0.0, surf.matched_ior);
        let glass_boost = select(
            select(
                1.0 / sample_turquin_transmissive(nv, comp_rough, surf.ior, surf.front_face),
                1.0 / sample_turquin_conductor(nv, comp_rough),
                surf.thin_walled
            ),
            1.0,
            surf.matched_ior
        );
        if nl < 0.0 {
            if !surf.matched_ior {
                var refr = vec3<f32>(0.0);
                if surf.thin_walled {
                    let wi_mirror = vec3<f32>(wi.xy, -wi.z);
                    let tw_a = vec2<f32>(thin_wall_transmission_alpha(alpha.y, surf.ior));
                    let tw_ess = sample_turquin_conductor(nv, sqrt(tw_a.x));
                    refr = vec3<f32>((1.0 - f_diel) * ggx_specular_brdf(wo, wi_mirror, wh, tw_a) / tw_ess);
                } else {
                    refr = vec3<f32>((1.0 - f_diel) * ggx_refraction_btdf(wo, wi, wh, alpha, surf.eta) * glass_boost);
                }
                let t_tint = select(sqrt(clamp(surf.color, vec3<f32>(0.0), vec3<f32>(1.0))), surf.color, surf.thin_walled);
                result += (1.0 - surf.metallic) * surf.transmission * refr * t_tint;
            }
        } else if nl > 0.0 && !surf.matched_ior {
            let refl = ggx_specular_brdf(wo, wi, wh, alpha) * glass_boost * f_diel;
            result += attenuation * (1.0 - surf.metallic) * surf.transmission * refl;
        }
    }

    // 4. Specular lobe (conductor + KHR_materials_specular / KHR_materials_ior dielectric).
    if nl > 0.0 {
        let ess = sample_turquin_conductor(nv, comp_rough);
        let spec_val = ggx_specular_brdf(wo, wi, wh, alpha);

        let metal_boost = vec3<f32>(1.0) + surf.color * ((1.0 - ess) / ess);
        let metal_fr = schlick_fresnel_vec(vh, surf.color, vec3<f32>(1.0));
        let metal_term = spec_val * metal_boost * metal_fr;

        let diel_f0 = min(vec3<f32>(surf.f0) * surf.specular_color, vec3<f32>(1.0));
        let diel_boost = 1.0 + surf.f0 * ((1.0 - ess) / ess);
        let diel_fr = surf.specular_weight * schlick_fresnel_vec(vh, diel_f0, vec3<f32>(1.0));
        let diel_term = spec_val * diel_boost * diel_fr;

        let ior_ess = sample_turquin_dielectric(nv, comp_rough, surf.ior);
        let denom_f0 = max(1.0 - surf.f0, 1e-5);
        let tinted_ess = vec3<f32>(ior_ess) + (diel_f0 - vec3<f32>(surf.f0)) * ((ess - ior_ess) / denom_f0);
        let fresnel_ess = clamp(surf.specular_weight * tinted_ess * diel_boost, vec3<f32>(0.0), vec3<f32>(1.0));

        result += attenuation * mix((1.0 - surf.transmission) * diel_term, metal_term, surf.metallic);
        attenuation *= (1.0 - surf.metallic) * (vec3<f32>(1.0) - fresnel_ess);
    }

    // 5. Diffuse lobe (EON energy-preserving diffuse, scaled down by transmission & subsurface weight).
    if nl > 0.0 {
        let diff_scale = (1.0 - surf.transmission) * (1.0 - surf.sss_weight);
        if diff_scale > 0.0 {
            let d_vh = sqrt(clamp(0.5 * (1.0 + dot(wo, wi)), 0.0, 1.0));
            result += attenuation * diff_scale * eval_eon_diffuse(nv, nl, d_vh, surf.color, surf.diffuse_roughness);
        }
    }

    return max(result, vec3<f32>(0.0));
}

fn bsdf_eval_pdf(surf: SurfaceRecord, world_wo: vec3<f32>, world_wi: vec3<f32>) -> ScatterRecord {
    var rec: ScatterRecord;
    rec.color = vec3<f32>(0.0);
    rec.pdf = 0.0;
    rec.direction = world_wi;
    rec.is_transmissive = false;
    rec.is_diffuse = false;

    let wo = normalize(surf.normal_inv_basis * world_wo);
    let wi = normalize(surf.normal_inv_basis * world_wi);
    if wo.z <= 0.0 {
        return rec;
    }

    let is_trans = wi.z < 0.0;
    if is_trans && (!FEAT_TRANSMISSION || surf.transmission <= 0.0 || surf.matched_ior) {
        return rec;
    }

    var wh = vec3<f32>(0.0, 0.0, 1.0);
    if !is_trans {
        let s = wo + wi;
        if dot(s, s) <= 1e-12 {
            return rec;
        }
        wh = normalize(s);
    } else if surf.thin_walled {
        let s = wo + vec3<f32>(wi.xy, -wi.z);
        if dot(s, s) <= 1e-12 {
            return rec;
        }
        wh = normalize(s);
    } else {
        let s = wi + wo * surf.eta;
        if dot(s, s) <= 1e-12 {
            return rec;
        }
        wh = normalize(s);
        if wh.z < 0.0 {
            wh = -wh;
        }
    }

    var wo_coat = wo;
    if FEAT_CLEARCOAT && surf.clearcoat > 0.0 {
        wo_coat = normalize(surf.clearcoat_inv_basis * world_wo);
    }

    let weights = compute_lobe_weights(wo, wo_coat, surf);
    let alpha = compute_aniso_alpha(surf);

    if FEAT_CLEARCOAT && weights.x > 0.0 && !is_trans {
        let to_coat = surf.clearcoat_inv_basis * surf.normal_basis;
        let wi_coat = normalize(to_coat * wi);
        if wi_coat.z > 0.0 && wo_coat.z > 0.0 {
            let wh_coat = normalize(wo_coat + wi_coat);
            let ca = vec2<f32>(surf.clearcoat_roughness * surf.clearcoat_roughness);
            rec.pdf += weights.x * ggx_reflection_pdf(wo_coat, wh_coat, ca);
        }
    }

    if weights.y > 0.0 && wi.z > 0.0 {
        rec.pdf += weights.y * ggx_reflection_pdf(wo, wh, alpha);
    }

    if FEAT_TRANSMISSION && weights.z > 0.0 && !surf.matched_ior {
        let f_cos = select(abs(dot(wo, wh)), wo.z, surf.thin_walled);
        let f_prob = dielectric_fresnel_exact(f_cos, surf.eta);
        if wi.z > 0.0 {
            rec.pdf += weights.z * f_prob * ggx_reflection_pdf(wo, wh, alpha);
        } else if surf.thin_walled {
            let tw_a = vec2<f32>(thin_wall_transmission_alpha(alpha.y, surf.ior));
            rec.pdf += weights.z * (1.0 - f_prob) * ggx_reflection_pdf(wo, wh, tw_a);
        } else {
            rec.pdf += weights.z * (1.0 - f_prob) * ggx_refraction_pdf(wo, wi, wh, alpha, surf.eta);
        }
    }

    if weights.w > 0.0 && wi.z > 0.0 {
        rec.pdf += weights.w * (wi.z * INV_PI);
    }

    rec.color = bsdf_eval(wo, wi, wh, surf) * abs(wi.z);
    rec.is_transmissive = is_trans && dot(world_wi, surf.face_normal) < 0.0;
    return rec;
}

fn bsdf_sample(surf: SurfaceRecord, world_wo: vec3<f32>) -> ScatterRecord {
    var rec: ScatterRecord;
    rec.color = vec3<f32>(0.0);
    rec.pdf = 0.0;
    rec.direction = vec3<f32>(0.0);
    rec.is_transmissive = false;
    rec.is_diffuse = false;

    let wo = normalize(surf.normal_inv_basis * world_wo);
    if wo.z <= 0.0 {
        return rec;
    }

    var wo_coat = wo;
    if FEAT_CLEARCOAT && surf.clearcoat > 0.0 {
        wo_coat = normalize(surf.clearcoat_inv_basis * world_wo);
    }

    // Random-Walk Subsurface entry choice before surface lobes using an independent 2D draw.
    let lobe_r = rand2(RNG_DIM_LOBE);
    let uv = rand2(RNG_DIM_BSDF);

    if FEAT_SUBSURFACE && surf.sss_weight > 0.0 {
        // Coat + specular still reflect above the subsurface boundary; remaining energy enters SSS with probability `sss_weight`.
        let diel_f = select(dielectric_fresnel_exact(clamp(wo.z, 0.0, 1.0), surf.eta), 0.0, surf.matched_ior);
        let top_refl = clamp(
            surf.clearcoat * schlick_fresnel_scalar(clamp(wo_coat.z, 0.0, 1.0), ior_to_f0(surf.clearcoat_ior))
                + (1.0 - surf.metallic) * diel_f * surf.specular_weight
                + surf.metallic,
            0.0,
            0.95
        );
        let p_sss = (1.0 - top_refl) * surf.sss_weight * (1.0 - surf.transmission);
        if lobe_r.x < p_sss {
            // Enter subsurface volume through the surface with cosine hemisphere into -face_normal.
            let local_in = cosine_hemisphere_sample(uv);
            let into_basis = build_orthonormal_basis(-surf.face_normal);
            let world_in = normalize(into_basis * local_in);
            rec.direction = world_in;
            rec.color = vec3<f32>((1.0 - top_refl) * surf.sss_weight * (1.0 - surf.transmission));
            rec.pdf = max(p_sss, 1e-5);
            rec.is_transmissive = true;
            rec.is_diffuse = true;
            return rec;
        }
    }

    let weights = compute_lobe_weights(wo, wo_coat, surf);
    if dot(weights, vec4<f32>(1.0)) <= 0.0 {
        return rec;
    }

    let sel = lobe_r.y;
    let c0 = weights.x;
    let c1 = c0 + weights.y;
    let c2 = c1 + weights.z;

    let alpha = compute_aniso_alpha(surf);
    var wi = vec3<f32>(0.0, 0.0, 1.0);
    var is_trans_lobe = false;
    var is_dead = false;
    var is_delta_trans = false;
    var delta_prob = 1.0;

    if FEAT_CLEARCOAT && sel < c0 {
        let ca = vec2<f32>(surf.clearcoat_roughness * surf.clearcoat_roughness);
        let wh_coat = ggx_sample_vndf(wo_coat, ca, uv);
        let wi_coat = reflect(-wo_coat, wh_coat);
        wi = normalize(surf.normal_inv_basis * (surf.clearcoat_basis * wi_coat));
    } else if sel < c1 {
        let wh = ggx_sample_vndf(wo, alpha, uv);
        wi = reflect(-wo, wh);
    } else if FEAT_TRANSMISSION && sel < c2 {
        is_trans_lobe = true;
        let wh = ggx_sample_vndf(wo, alpha, uv);
        let f_cos = select(abs(dot(wo, wh)), wo.z, surf.thin_walled);
        let f_prob = select(dielectric_fresnel_exact(f_cos, surf.eta), 0.0, surf.matched_ior);
        let sub_u = (sel - c1) / max(c2 - c1, 1e-6);
        let do_reflect = sub_u < f_prob;
        if do_reflect {
            wi = reflect(-wo, wh);
        } else if surf.matched_ior {
            wi = -wo;
            is_delta_trans = true;
            delta_prob = 1.0 - f_prob;
        } else if surf.thin_walled {
            let tw_a = vec2<f32>(thin_wall_transmission_alpha(alpha.y, surf.ior));
            let wh_tw = ggx_sample_vndf(wo, tw_a, uv);
            let r_tw = reflect(-wo, wh_tw);
            wi = vec3<f32>(r_tw.xy, -r_tw.z);
        } else {
            let refr = refract(-wo, wh, surf.eta);
            if dot(refr, refr) <= 1e-12 {
                wi = reflect(-wo, wh);
            } else {
                wi = normalize(refr);
            }
        }
        is_dead = do_reflect != (wi.z > 0.0);
    } else {
        wi = cosine_hemisphere_sample(uv);
        rec.is_diffuse = true;
    }

    // Flip reflected directions that land below the geometric surface due to normal mapping.
    if !is_trans_lobe && wi.z > 0.0 {
        let fn_local = normalize(surf.normal_inv_basis * surf.face_normal);
        let g_dot = dot(wi, fn_local);
        if g_dot < 0.0 {
            wi = normalize(wi - 2.0 * g_dot * fn_local);
        }
    }

    let world_wi = normalize(surf.normal_basis * wi);
    if is_delta_trans {
        let t_tint = select(sqrt(clamp(surf.color, vec3<f32>(0.0), vec3<f32>(1.0))), surf.color, surf.thin_walled);
        var coat_tint = vec3<f32>(1.0);
        if FEAT_CLEARCOAT && surf.clearcoat > 0.0 {
            coat_tint = mix(vec3<f32>(1.0), surf.clearcoat_tint, surf.clearcoat);
        }
        rec.color = (1.0 - surf.metallic) * surf.transmission * t_tint * coat_tint * SINGULAR_EVENT_SCALE;
        rec.pdf = max(weights.z * delta_prob, 1e-6) * SINGULAR_EVENT_SCALE;
        rec.direction = world_wi;
        rec.is_transmissive = dot(world_wi, surf.face_normal) < 0.0;
        return rec;
    }

    let was_diff = rec.is_diffuse;
    rec = bsdf_eval_pdf(surf, world_wo, world_wi);
    rec.is_diffuse = was_diff;
    if is_dead || (!is_trans_lobe && wi.z <= 0.0) {
        rec.color = vec3<f32>(0.0);
        rec.pdf = 0.0;
    }
    return rec;
}
