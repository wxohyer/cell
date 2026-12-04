// Turquin multiscatter directional albedo 3D LUT compute generator (32 × 32 × 31, rgba16float).
// Ported from three-gpu-pathtracer/src/webgpu/TurquinTexture.js (Turquin 2019 / Blender Cycles).
//
// Coordinates:
//   x in [0..31]: cosTheta = (x + 0.5) / 32.0
//   y in [0..31]: roughness = (y + 0.5) / 32.0
//   z == 0:       conductor single-scatter directional albedo E(mu, r) in .r,
//                 hemispherical average E_avg(r) in .g (copied across x in pass 2)
//   z in [1..15]: front-face dielectric reflective E(mu, r, ior) in .r,
//                 front-face solid transmissive E_btdf+brdf(mu, r, ior) in .g
//   z in [16..30]: back-face solid transmissive E_btdf+brdf(mu, r, 1/ior) (with TIR) in .g

const LUT_PI: f32 = 3.141592653589793;
const LUT_DIM: u32 = 32u;
const LUT_IOR_STEPS: u32 = 15u;
const LUT_SAMPLES: u32 = 1024u;

@group(0) @binding(0)
var lut_out: texture_storage_3d<rgba16float, write>;

fn lut_radical_inverse_vdc(bits_in: u32) -> f32 {
    var bits = (bits_in << 16u) | (bits_in >> 16u);
    bits = ((bits & 0x55555555u) << 1u) | ((bits & 0xAAAAAAAAu) >> 1u);
    bits = ((bits & 0x33333333u) << 2u) | ((bits & 0xCCCCCCCCu) >> 2u);
    bits = ((bits & 0x0F0F0F0Fu) << 4u) | ((bits & 0xF0F0F0F0u) >> 4u);
    bits = ((bits & 0x00FF00FFu) << 8u) | ((bits & 0xFF00FF00u) >> 8u);
    return f32(bits) * 2.3283064365386963e-10;
}

fn lut_hammersley(i: u32, n: u32) -> vec2<f32> {
    return vec2<f32>((f32(i) + 0.5) / f32(n), lut_radical_inverse_vdc(i));
}

fn lut_sample_ggx_vndf(v: vec3<f32>, alpha: f32, u: vec2<f32>) -> vec3<f32> {
    let vh = normalize(vec3<f32>(alpha * v.x, alpha * v.y, v.z));
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let t1 = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(-vh.y, vh.x, 0.0) * inverseSqrt(lensq), lensq > 1e-7);
    let t2 = cross(vh, t1);
    let r = sqrt(u.x);
    let phi = 2.0 * LUT_PI * u.y;
    let p1 = r * cos(phi);
    let s = 0.5 * (1.0 + vh.z);
    let p2 = mix(sqrt(max(0.0, 1.0 - p1 * p1)), r * sin(phi), s);
    let nh = p1 * t1 + p2 * t2 + sqrt(max(0.0, 1.0 - p1 * p1 - p2 * p2)) * vh;
    return normalize(vec3<f32>(alpha * nh.x, alpha * nh.y, max(0.0, nh.z)));
}

fn lut_smith_g1(vz: f32, alpha2: f32) -> f32 {
    let cos2 = max(vz * vz, 1e-8);
    let tan2 = max(0.0, 1.0 - cos2) / cos2;
    return 2.0 / (1.0 + sqrt(1.0 + alpha2 * tan2));
}

fn lut_smith_g2_over_g1(vz: f32, lz: f32, alpha2: f32) -> f32 {
    let av = abs(vz);
    let al = abs(lz);
    let lv = (-1.0 + sqrt(1.0 + alpha2 * max(0.0, 1.0 - av * av) / max(av * av, 1e-8))) * 0.5;
    let ll = (-1.0 + sqrt(1.0 + alpha2 * max(0.0, 1.0 - al * al) / max(al * al, 1e-8))) * 0.5;
    return (1.0 + lv) / max(1.0 + lv + ll, 1e-7);
}

fn lut_dielectric_fresnel(cos_i: f32, eta: f32) -> f32 {
    // `eta` = incident_ior / transmitted_ior (matches WGSL `refract(I, N, eta)`).
    let sin_t2 = eta * eta * max(0.0, 1.0 - cos_i * cos_i);
    if sin_t2 >= 1.0 {
        return 1.0;
    }
    let cos_t = sqrt(max(0.0, 1.0 - sin_t2));
    let rs = (eta * cos_i - cos_t) / max(eta * cos_i + cos_t, 1e-7);
    let rp = (cos_i - eta * cos_t) / max(cos_i + eta * cos_t, 1e-7);
    return 0.5 * (rs * rs + rp * rp);
}

fn lut_schlick(cos_theta: f32, f0: f32) -> f32 {
    let m = clamp(1.0 - cos_theta, 0.0, 1.0);
    let m2 = m * m;
    return f0 + (1.0 - f0) * m2 * m2 * m;
}

@compute @workgroup_size(8, 8, 1)
fn generate_turquin_lut(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= LUT_DIM || gid.y >= LUT_DIM || gid.z >= (1u + 2u * LUT_IOR_STEPS) {
        return;
    }
    let mu = clamp((f32(gid.x) + 0.5) / f32(LUT_DIM), 1e-4, 1.0);
    let roughness = clamp((f32(gid.y) + 0.5) / f32(LUT_DIM), 0.02, 1.0);
    let alpha = roughness * roughness;
    let alpha2 = alpha * alpha;
    let v = vec3<f32>(sqrt(max(0.0, 1.0 - mu * mu)), 0.0, mu);

    if gid.z == 0u {
        // Slice 0: Conductor directional albedo E(mu, r).
        var sum = 0.0;
        for (var i = 0u; i < LUT_SAMPLES; i++) {
            let u = lut_hammersley(i, LUT_SAMPLES);
            let h = lut_sample_ggx_vndf(v, alpha, u);
            let l = reflect(-v, h);
            if l.z > 0.0 {
                sum += lut_smith_g2_over_g1(v.z, l.z, alpha2);
            }
        }
        let e = clamp(sum / f32(LUT_SAMPLES), 1e-4, 1.0);
        textureStore(lut_out, gid, vec4<f32>(e, e, 0.0, 1.0));
        return;
    }

    let front = gid.z <= LUT_IOR_STEPS;
    let step_idx = select(gid.z - LUT_IOR_STEPS - 1u, gid.z - 1u, front);
    // Map step_idx in [0..14] nonlinearly to IOR in [1.0, 3.0]: ior = 1.0 + 2.0 * t^2.
    let t = (f32(step_idx) + 0.5) / f32(LUT_IOR_STEPS);
    let ior = max(1.0001, 1.0 + 2.0 * t * t);
    let f0 = ((ior - 1.0) / (ior + 1.0)) * ((ior - 1.0) / (ior + 1.0));
    let eta = select(ior, 1.0 / ior, front);

    var refl_schlick = 0.0;
    var trans_total = 0.0;
    for (var i = 0u; i < LUT_SAMPLES; i++) {
        let u = lut_hammersley(i, LUT_SAMPLES);
        let h = lut_sample_ggx_vndf(v, alpha, u);
        let v_dot_h = clamp(dot(v, h), 0.0, 1.0);
        let l_refl = reflect(-v, h);
        if front && l_refl.z > 0.0 {
            let w_refl = lut_smith_g2_over_g1(v.z, l_refl.z, alpha2);
            refl_schlick += lut_schlick(v_dot_h, f0) * w_refl;
        }
        let f_diel = lut_dielectric_fresnel(v_dot_h, eta);
        if l_refl.z > 0.0 {
            trans_total += f_diel * lut_smith_g2_over_g1(v.z, l_refl.z, alpha2);
        }
        if f_diel < 1.0 {
            let l_refr = refract(-v, h, eta);
            if l_refr.z < 0.0 {
                trans_total += (1.0 - f_diel) * lut_smith_g2_over_g1(v.z, -l_refr.z, alpha2);
            }
        }
    }
    let e_refl = clamp(refl_schlick / f32(LUT_SAMPLES), 0.0, 1.0);
    let e_trans = clamp(trans_total / f32(LUT_SAMPLES), 1e-4, 1.0);
    textureStore(lut_out, gid, vec4<f32>(e_refl, e_trans, 0.0, 1.0));
}
