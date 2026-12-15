// The same positions feed the sun and camera passes, including both sides of
// the thin cloth. IDs: floor 0, proxy 1, brass 1.25, cloth 2–2.25, gel 3,
// nylon 4, sewn facing/lining 5–5.7, capsule 6.
struct Frame {
    camera_vp: mat4x4<f32>,
    light_vp: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    capsule: vec4<f32>,
    capsule_shape: vec4<f32>,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow: texture_depth_2d;
@group(0) @binding(2) var shadow_cmp: sampler_comparison;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv_material: vec3<f32>,
}

struct Surface {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv_material: vec3<f32>,
}

fn deform_stage(v: Vertex) -> vec3<f32> {
    if (v.uv_material.z > 5.9 && v.uv_material.z < 6.1) {
        return frame.capsule.xyz + frame.capsule.w * v.normal
            + vec3(0.0, frame.capsule_shape.x * v.position.y, 0.0);
    }
    return v.position;
}

@vertex fn shadow_vertex(v: Vertex) -> @builtin(position) vec4<f32> {
    return frame.light_vp * vec4(deform_stage(v), 1.0);
}

@vertex fn surface_vertex(v: Vertex) -> Surface {
    let p = deform_stage(v);
    return Surface(frame.camera_vp * vec4(p, 1.0), p, v.normal, v.uv_material);
}

fn visibility(p: vec3<f32>, geometric_normal: vec3<f32>, floor_hit: bool) -> f32 {
    let q = frame.light_vp * vec4(p, 1.0);
    let uv = q.xy * vec2(0.5, -0.5) + 0.5;
    if (any(uv < vec2(0.004)) || any(uv > vec2(0.996)) || q.z <= 0.0 || q.z >= 1.0) {
        return 1.0;
    }
    let texel = 1.0 / vec2<f32>(textureDimensions(shadow));
    if (floor_hit) {
        // The ground only receives shadows, so a wider 5x5 tent has no self bias.
        var sum = 0.0;
        for (var y = -2; y <= 2; y++) {
            for (var x = -2; x <= 2; x++) {
                let weight = f32((3 - abs(x)) * (3 - abs(y)));
                let tap = uv + vec2<f32>(f32(x), f32(y)) * 1.6 * texel;
                sum += weight * textureSampleCompareLevel(shadow, shadow_cmp, tap, q.z - 0.00005);
            }
        }
        return sum / 81.0;
    }
    // Cover the complete 2x2 PCF footprint, accounting for the *triangle*
    // slope, not the smooth shading normal. The uniform stores sun width /
    // depth range, converting UV texel widths to normalized depth.
    let cosine = clamp(abs(dot(geometric_normal, frame.light.xyz)), 0.16, 1.0);
    let slope = sqrt(max(1.0 - cosine * cosine, 0.0)) / cosine;
    let depth = q.z - (0.00006 + 2.65 * texel.x * slope * frame.light.w);
    let t = 0.83 * texel;
    return 0.25 * (
        textureSampleCompareLevel(shadow, shadow_cmp, uv + vec2( t.x,  t.y), depth)
      + textureSampleCompareLevel(shadow, shadow_cmp, uv + vec2( t.x, -t.y), depth)
      + textureSampleCompareLevel(shadow, shadow_cmp, uv + vec2(-t.x,  t.y), depth)
      + textureSampleCompareLevel(shadow, shadow_cmp, uv + vec2(-t.x, -t.y), depth));
}

fn safe_unit(v: vec3<f32>) -> vec3<f32> {
    return v * inverseSqrt(max(dot(v, v), 1e-10));
}

@fragment fn shade(s: Surface) -> @location(0) vec4<f32> {
    let uv = s.uv_material.xy;
    let id = s.uv_material.z;
    let stress_side = frame.capsule_shape.y;
    let v = select(safe_unit(frame.eye.xyz - s.world), vec3(0.0, 0.0, 1.0), stress_side > 0.0);
    let l = frame.light.xyz;
    let h = safe_unit(v + l);
    let n0 = safe_unit(s.normal);
    let n = select(-n0, n0, dot(n0, v) >= 0.0);
    let nl = dot(n, l);
    let nv = max(dot(n, v), 0.0);
    let nh = max(dot(n, h), 0.0);
    let rim = pow(max(1.0 - nv, 0.0), 3.0);
    let reflected = reflect(-v, n);
    let geometric_normal = safe_unit(cross(dpdx(s.world), dpdy(s.world)));
    var sun = 1.0;
    if (stress_side == 0.0) {
        sun = visibility(s.world, geometric_normal, id < 0.5);
    }
    let ambient = 0.26 + 0.20 * n.y;
    let key = sun * max(nl, 0.0);
    // Evaluate derivatives in uniform flow. Both the measurement grid and
    // the fabric edge treatment fade continuously at subpixel scales.
    let grid_point = s.world.xz * 2.0;
    let grid_dist = abs(fract(grid_point + 0.5) - 0.5) / max(fwidth(grid_point), vec2(1e-5));
    let grid = 1.0 - smoothstep(0.0, 1.0, min(grid_dist.x, grid_dist.y));
    let edge = min(min(uv.x, uv.y), min(1.0 - uv.x, 1.0 - uv.y));
    let aa = max(fwidth(edge), 0.0003);
    let stitch_aa = min(0.1, max(fwidth(uv.x), 0.002));
    let stitch_axis = select(uv.x, uv.y, min(uv.x, 1.0 - uv.x) < min(uv.y, 1.0 - uv.y));
    let repeated_stitch = stitch_axis * 64.0;
    let stitch_pixel = max(fwidth(repeated_stitch), 1e-4);
    let weave = uv * 160.0;
    let threads = sin(6.283185 * weave.x) * sin(6.283185 * weave.y);
    let filtering = 1.0 - smoothstep(0.12, 0.38, length(fwidth(weave)));
    var rgb: vec3<f32>;
    if (id < 0.5) {
        let near = exp(-0.052 * dot(s.world.xz, s.world.xz));
        let ground = vec3(0.15, 0.189, 0.235) + 0.022 * grid;
        rgb = mix(vec3(0.027, 0.040, 0.063), ground * (0.36 + 0.64 * sun), near);
    } else if (id < 1.5) {
        let base = select(vec3(0.185, 0.255, 0.31), vec3(0.51, 0.33, 0.12), id > 1.12);
        rgb = base * (ambient + 0.74 * key) + 0.22 * pow(nh, 36.0) * sun + 0.07 * rim;
    } else if (id < 2.5 || (id > 4.5 && id < 5.9)) {
        let sewn = id > 4.5;
        let lining = id > 5.4;
        // Filtered weave and two fine woven borders are carried in rest UV,
        // not screen coordinates. The soft rim is a preview sheen, not IBL.
        let hem = 1.0 - smoothstep(0.022 - aa, 0.022 + aa, edge);
        let seam_dist = min(abs(edge - 0.013), abs(edge - 0.031));
        let seam = (1.0 - smoothstep(0.0, 0.002 + aa, seam_dist)) * min(1.0, 0.003 / aa);
        let cotton = select(id > 2.12, (id > 5.1 && id < 5.4) || (id > 5.6), sewn);
        var dyed = select(vec3(0.025, 0.286, 0.44), vec3(0.51, 0.431, 0.302), cotton);
        var trim = select(vec3(0.80, 0.625, 0.36), vec3(0.13, 0.097, 0.06), cotton);
        var thread_mask = seam;
        if (sewn) {
            // Both sheets carry matching rest-space stitching, not a
            // world-space stripe that would slide as the cloth moves.
            let facing = select(vec3(0.035, 0.285, 0.425), vec3(0.075, 0.29, 0.43), cotton);
            let backing = select(vec3(0.239, 0.116, 0.334), vec3(0.302, 0.181, 0.346), cotton);
            dyed = select(facing, backing, lining);
            trim = vec3(0.79, 0.67, 0.53);
            let sewn_band = 1.0 - smoothstep(0.0012, aa + 0.0012, abs(edge - 0.015));
            let needle_gap = abs(fract(repeated_stitch) - 0.5);
            let dash = (1.0 - smoothstep(0.29, 0.29 + stitch_pixel, needle_gap)) *
                (1.0 - 0.67 * smoothstep(0.2, 0.9, stitch_pixel));
            thread_mask = sewn_band * dash;
        }
        let base = mix(dyed * (1.0 - 0.56 * hem), trim, thread_mask);
        let fabric = base * (1.0 + 0.095 * threads * filtering);
        let sheen = select(
            0.30 * rim * (0.38 + 0.62 * sun) + 0.155 * pow(nh, 21.0) * sun,
            0.082 * rim + 0.017 * pow(nh, 7.0) * sun,
            cotton
        );
        rgb = fabric * (ambient + 0.93 * key + 0.13 * max(-nl, 0.0))
            + vec3(0.64, 0.845, 0.98) * sheen;
    } else if (id < 3.5) {
        // Opaque gel preview: broad wrapped lighting and a glossy softbox
        // reflection keep silhouette and compression legible during contact.
        let softbox = smoothstep(0.84, 0.98, dot(reflected, normalize(vec3(0.62, 0.76, -0.18))));
        // Only direct light should depend on the shadow map. A wrapped
        // ambient lobe keeps grazing faces free of false shadow terminators.
        let light = 0.21 + 0.14 * n.y + 0.24 * max(0.0, 0.70 * nl + 0.30) + 0.64 * key;
        rgb = vec3(0.95, 0.162, 0.078) * light + vec3(1.0, 0.52, 0.25) * 0.34 * rim
            + 0.68 * pow(nh, 65.0) * smoothstep(0.0, 0.16, nl) * sun + 0.34 * softbox;
    } else if (id < 4.5) {
        // Broad, low-frequency nylon sheen gives the pressurized loft
        // a readable falloff without world-space (sliding) thread detail.
        let seam = smoothstep(0.76 - stitch_aa, 0.94 + stitch_aa, uv.x);
        let base = mix(vec3(0.231, 0.143, 0.466), vec3(0.076, 0.048, 0.187), seam);
        // A diffuse fabric tends to soften tiny self-shadow details; the
        // actual silhouette still casts the full floor shadow.
        let lit = max(nl, 0.0) * mix(0.58, 1.0, sun);
        let nylon = 0.29 + 0.16 * n.y + 0.76 * lit;
        let gloss = 0.12 * pow(nh, 12.0) * mix(0.56, 1.0, sun) * (1.0 - 0.62 * seam);
        rgb = base * nylon + vec3(0.65, 0.64, 1.0) * (gloss + 0.19 * rim);
    } else if (id < 7.8) {
        // Warm satin-painted probe. It stays visible with collision disabled
        // for the same kinematic path and front depth occlusion.
        let metallic = vec3(0.58, 0.17, 0.064);
        let spherical_fill = 0.22 + 0.10 * n.y + 0.96 * key;
        let lobe = 0.28 * pow(nh, 20.0) * sun + 0.065 * rim;
        rgb = metallic * spherical_fill + vec3(0.86, 0.66, 0.42) * lobe;
    } else {
        // Two spatially separated report panels; their tints are not
        // physics diagnostics and do not affect the identical scene lighting.
        let grid_cell = uv * stress_side;
        let boundary = abs(fract(grid_cell + 0.5) - 0.5);
        let wire = 1.0 - smoothstep(0.001, 0.009, min(boundary.x, boundary.y));
        let outer = 1.0 - smoothstep(0.0, 0.006, edge);
        let panel = select(vec3(0.027,0.044,0.065), vec3(0.035,0.032,0.067), id > 8.1);
        let accent = select(vec3(0.14,0.30,0.43), vec3(0.29,0.23,0.47), id > 8.1);
        rgb = panel + 0.015 * wire + accent * outer;
    }
    // Most surfaces are sRGB attachments; non-sRGB swapchains need encoding.
    if (frame.eye.w > 0.5) {
        rgb = select(12.92 * rgb, 1.055 * pow(max(rgb, vec3(0.0)), vec3(1.0 / 2.4)) - 0.055, rgb > vec3(0.0031308));
    }
    return vec4(rgb, 1.0);
}
