// 4-slot MediumStack, Beer-Lambert absorption, Kulla-Conty / Chiang single-scatter albedo
// inversion, Henyey-Greenstein phase function, and camera-in-volume initial probe.

const MEDIUM_EMPTY: u32 = 0xffffffffu;

fn init_medium_stack() -> array<u32, 4> {
    return array<u32, 4>(MEDIUM_EMPTY, MEDIUM_EMPTY, MEDIUM_EMPTY, MEDIUM_EMPTY);
}

fn medium_push(stack: ptr<function, array<u32, 4>>, mat_idx: u32) {
    for (var i = 0u; i < 4u; i++) {
        if (*stack)[i] == MEDIUM_EMPTY {
            (*stack)[i] = mat_idx;
            return;
        }
    }
}

fn medium_pop(stack: ptr<function, array<u32, 4>>, mat_idx: u32) {
    for (var i = 0u; i < 4u; i++) {
        if (*stack)[i] == mat_idx {
            for (var j = i; j + 1u < 4u; j++) {
                (*stack)[j] = (*stack)[j + 1u];
            }
            (*stack)[3u] = MEDIUM_EMPTY;
            return;
        }
    }
}

// Chiang et al. 2016 / Cycles Random-Walk SSS multi-scatter -> single-scatter albedo inversion.
fn invert_sss_single_scatter_albedo(albedo: vec3<f32>) -> vec3<f32> {
    let a = clamp(albedo, vec3<f32>(0.0), vec3<f32>(0.999));
    return clamp(
        vec3<f32>(1.0) - exp(a * (-5.09406 + a * (2.61188 - 4.31805 * a))),
        vec3<f32>(0.0),
        vec3<f32>(0.9995)
    );
}

fn evaluate_material_medium(mat_idx: u32) -> MediumProperties {
    var med: MediumProperties;
    med.is_active = false;
    med.extinction = vec3<f32>(0.0);
    med.scatter_albedo = vec3<f32>(0.0);
    med.anisotropy = 0.0;

    let m_base = mat_idx * GPU_MAT_STRIDE;
    let m7 = scene_mat_light[m_base + 7u];
    let mflags = m7.w;
    if (mflags & 32u) == 0u {
        return med;
    }
    let m8 = bitcast<vec4<f32>>(scene_mat_light[m_base + 8u]);
    let m9 = bitcast<vec4<f32>>(scene_mat_light[m_base + 9u]);
    let m10 = bitcast<vec4<f32>>(scene_mat_light[m_base + 10u]);

    // Pure Beer-Lambert absorption from `KHR_materials_volume`.
    var ext = max(m8.xyz, vec3<f32>(0.0));
    var sigma_s = vec3<f32>(0.0);

    // Random-Walk Subsurface Scattering (`subsurface.weight > 0`).
    if FEAT_SUBSURFACE && (mflags & 64u) != 0u && m9.w > 0.0 {
        let mfp = max(m10.xyz, vec3<f32>(1e-5));
        let sss_ext = 1.0 / mfp;
        let ss_albedo = invert_sss_single_scatter_albedo(m9.xyz);
        ext += sss_ext;
        sigma_s += sss_ext * ss_albedo;
        med.anisotropy = clamp(m10.w, -0.9, 0.9);
    }

    if max(max(ext.x, ext.y), ext.z) > 1e-7 {
        med.is_active = true;
        med.extinction = ext;
        med.scatter_albedo = sigma_s / max(ext, vec3<f32>(1e-7));
    }
    return med;
}

fn get_active_medium(stack: array<u32, 4>) -> MediumProperties {
    // Innermost pushed volume (highest occupied slot) governs interior transport, matching Cycles / nested volumes.
    for (var k = 0u; k < 4u; k++) {
        let idx = 3u - k;
        let m = stack[idx];
        if m != MEDIUM_EMPTY {
            return evaluate_material_medium(m);
        }
    }
    var none: MediumProperties;
    none.is_active = false;
    none.extinction = vec3<f32>(0.0);
    none.scatter_albedo = vec3<f32>(0.0);
    none.anisotropy = 0.0;
    return none;
}

// Probes upward from `origin` to detect enclosing volume meshes when the camera starts inside glass/liquid/SSS.
fn probe_initial_medium(origin: vec3<f32>) -> array<u32, 4> {
    var stack = init_medium_stack();
    if !FEAT_VOLUME || params.light_tree_info.w == 0u {
        return stack;
    }
    let dir = normalize(vec3<f32>(0.137, 0.971, 0.195));
    var cur = origin;
    for (var step = 0u; step < 8u; step++) {
        let hit = raycast_closest(cur, dir, 1e-5, LIGHT_FAR_DIST, false);
        if !hit.hit {
            break;
        }
        let mflags = scene_mat_light[hit.mat_idx * GPU_MAT_STRIDE + 7u].w;
        if (mflags & 32u) != 0u {
            if !hit.front_face {
                medium_push(&stack, hit.mat_idx);
            } else {
                medium_pop(&stack, hit.mat_idx);
            }
        }
        cur = offset_ray_origin(hit.pos, dir, -hit.geom_normal);
    }
    return stack;
}

fn sample_henyey_greenstein(d: vec3<f32>, g: f32, uv: vec2<f32>) -> vec3<f32> {
    var cos_t = 1.0 - 2.0 * uv.x;
    if abs(g) > 1e-3 {
        let sqr = (1.0 - g * g) / (1.0 - g + 2.0 * g * uv.x);
        cos_t = clamp((1.0 + g * g - sqr * sqr) / (2.0 * g), -1.0, 1.0);
    }
    let sin_t = sqrt(max(0.0, 1.0 - cos_t * cos_t));
    let phi = TWO_PI * uv.y;
    let basis = build_orthonormal_basis(d);
    return normalize(basis[0] * (sin_t * cos(phi)) + basis[1] * (sin_t * sin(phi)) + d * cos_t);
}

fn henyey_greenstein_pdf(cos_theta: f32, g: f32) -> f32 {
    if abs(g) <= 1e-3 {
        return 0.25 * INV_PI;
    }
    let denom = max(1.0 + g * g - 2.0 * g * cos_theta, 1e-6);
    return (1.0 - g * g) / (4.0 * PI * denom * sqrt(denom));
}
