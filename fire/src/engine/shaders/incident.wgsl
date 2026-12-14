// Incident point radiation at a lighting voxel, before the camera march.
// The three vec4s are copied from the same point records as the PBR pass.
struct FirePoint {
    position_kind: vec4f,
    direction_range: vec4f,
    color_intensity: vec4f,
}
struct SceneLamp {
    positionKind: vec4f,
    directionRange: vec4f,
    colorIntensity: vec4f,
    cone: vec4f,
}
struct FireScattering {
    lamps: array<SceneLamp, 4>,
    local_to_view: mat4x4f,
    view_to_local: mat4x4f,
    eye: vec4f,
    shadowMatrix: mat4x4f,
    shadowParams: vec4f,
    shadowSlots: vec4u,
    tint: vec4f,
    sun: vec4f,
    irradiance: vec4f,
    attenuation: vec4f,
    kinds: vec4u,
    points: array<FirePoint, 4>,
}
@group(0) @binding(18) var<uniform> scattering: FireScattering;

@group(0) @binding(22) var sunDepth: texture_depth_2d;
@group(0) @binding(23) var pointDepth: texture_depth_2d_array;
@group(0) @binding(24) var shadowSampler: sampler_comparison;

fn sunVisibility(p: vec3f) -> f32 {
    let params = scattering.shadowParams;
    if params.w <= 0. { return 1.; }
    let q = scattering.shadowMatrix * vec4f(p,1.);
    let uv = vec2f(.5) + vec2f(.5,-.5) * q.xy;
    if q.z < 0. || any(uv < vec2f(0.)) || any(uv > vec2f(1.)) { return 1.; }
    // The projection is fitted to solid geometry. Smoke beyond the farthest
    // caster still receives its shadow. Depth 1 is the unobstructed clear.
    let depth = min(.999999, q.z - params.y);
    var sum = 0.;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            sum += textureSampleCompareLevel(sunDepth,shadowSampler,uv + vec2f(f32(x),f32(y))*params.w,depth);
        }
    }
    return sum / 9.;
}

// delta points from the light to the voxel. No surface normal or slope bias.
fn pointVisibility(delta: vec3f, range: f32, slot: u32) -> f32 {
    if slot == 0u { return 1.; }
    let a = abs(delta);
    var face = select(5u,4u,delta.z >= 0.);
    if a.x >= max(a.y,a.z) { face = select(1u,0u,delta.x >= 0.); }
    else if a.y >= a.z { face = select(3u,2u,delta.y >= 0.); }
    let p = transpose(point_basis(face)) * delta;
    let near = point_near(range);
    if p.z <= near { return 1.; }
    let texel = 1. / f32(textureDimensions(pointDepth,0).x);
    let uv = vec2f(.5) + vec2f(.5,-.5) * (p.xy * POINT_FACE_SCALE / p.z);
    let depth = 1. - near * (1. + .65 * texel) / p.z;
    let layer = i32((slot - 1u)*6u + face);
    var sum = 0.;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            sum += textureSampleCompareLevel(pointDepth, shadowSampler,
                uv + vec2f(f32(x),f32(y))*texel,layer,depth);
        }
    }
    return sum / 9.;
}

// Matches the surface shader's photometric units, inverse square falloff,
// finite range and linear interpolation in cosine space. A zero range is
// unbounded for an authored light (unlike an unoccupied dynamic fire slot).
fn sceneRadiance(lamp: SceneLamp, toLight: vec3f) -> vec3f {
    let d2 = max(dot(toLight,toLight),.0001);
    let range = lamp.directionRange.w;
    var a = 1. / d2;
    if range > 0. {
        let ratio = d2 / (range*range);
        a *= clamp(1.-ratio*ratio,0.,1.);
    }
    if lamp.positionKind.w > 1.5 {
        let angle = dot(-toLight * inverseSqrt(d2),lamp.directionRange.xyz);
        let width = lamp.cone.x - lamp.cone.y;
        if width < .00001 {
            a *= select(0.,1.,angle >= lamp.cone.y - .000001);
        } else {
            a *= clamp((angle-lamp.cone.y)/width,0.,1.);
        }
    }
    if a <= 0. { return vec3f(0.); }
    let geometry = pointVisibility(-toLight,range,u32(lamp.cone.w));
    return lamp.colorIntensity.rgb * (lamp.colorIntensity.w * a * geometry);
}
