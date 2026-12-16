// Prefix of ShadowUniform. The grid never reads the point or volume arrays.
struct StudioReceiver { matrix: mat4x4f, params: vec4f }
@group(1) @binding(0) var studio_depth: texture_depth_2d;
@group(1) @binding(1) var studio_compare: sampler_comparison;
@group(1) @binding(2) var<uniform> receiver: StudioReceiver;

fn studio_shadow(p: vec3f) -> f32 {
    let m = receiver.matrix;
    let q = (m * vec4f(p, 1.)).xyz;
    let uv = q.xy * vec2f(0.5, -0.5) + 0.5;
    if any(uv < vec2f(0.)) || any(uv >= vec2f(1.)) || q.z <= 0. { return 0.; }

    // Project the XZ plane into light space. Compare every tap against its own
    // plane depth so a mesh lying flat on the floor cannot shadow itself.
    let n = cross(m[0].xyz, m[2].xyz);
    let slope = n.xy * vec2f(-2., 2.) / n.z;
    let texel = 1. / f32(textureDimensions(studio_depth, 0).x);
    let bias = receiver.params.y + texel * (abs(slope.x) + abs(slope.y));
    let radius = max(1.25 * texel, 0.0035);
    var visible = 0.;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let delta = vec2f(f32(x), f32(y)) * radius;
            let weight = f32((3 - abs(x)) * (3 - abs(y)));
            // A floating caster can project beyond the fitted far plane.
            // Keep the cleared depth (1) lit even in that case.
            let depth = min(q.z + dot(delta, slope) - bias, 0.999999);
            visible += weight * textureSampleCompareLevel(studio_depth, studio_compare, uv + delta, depth);
        }
    }
    return 0.56 * (1. - visible / 81.);
}
