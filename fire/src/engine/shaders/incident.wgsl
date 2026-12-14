// Incident point radiation at a lighting voxel, before the camera march.
// The three vec4s are copied from the same point records as the PBR pass.
struct FirePoint {
    position_kind: vec4f,
    direction_range: vec4f,
    color_intensity: vec4f,
}
struct FireScattering {
    local_to_view: mat4x4f,
    view_to_local: mat4x4f,
    eye: vec4f,
    tint: vec4f,
    sun: vec4f,
    irradiance: vec4f,
    attenuation: vec4f,
    kinds: vec4u,
    points: array<FirePoint, 4>,
}
@group(0) @binding(18) var<uniform> scattering: FireScattering;
