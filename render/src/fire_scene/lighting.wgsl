// 'Light' has the same four vec4s as three_d/view_types.wgsl. The result is
// copied into the unused tail of the camera uniform before drawing geometry.
struct Light {
    position_kind: vec4f,
    direction_range: vec4f,
    color_intensity: vec4f,
    cone: vec4f,
}
struct Parameters {
    local_to_camera_relative: mat4x4f,
    tint: vec4f,
    gain: f32,
    area_scale: f32,
    count: u32,
    slots: u32,
}
struct Emission {
    luminance_moment: vec4f,
    rgb: vec4f,
}
@group(0) @binding(0) var<uniform> params: Parameters;
@group(0) @binding(1) var<storage, read> anchors: array<vec4f>;
@group(0) @binding(2) var<storage, read> sums: array<Emission>;
struct PackedLights {
    lights: array<Light, 4>,
    faces: array<mat4x4f, 24>,
}
@group(0) @binding(3) var<storage, read_write> packed: PackedLights;

fn face_matrix(light: Light, face: u32) -> mat4x4f {
    let basis = point_basis(face);
    let p = light.position_kind.xyz;
    let right = basis[0] * POINT_FACE_SCALE;
    let up = basis[1] * POINT_FACE_SCALE;
    let forward = basis[2];
    let offset = -dot(forward, p);
    return transpose(mat4x4f(
        vec4f(right, -dot(right,p)), vec4f(up, -dot(up,p)),
        vec4f(forward, offset - point_near(light.direction_range.w)),
        vec4f(forward, offset)));
}

// At most 32 emitters per system. Rank by emitted energy, not camera distance,
// so orbiting a paused scene cannot switch the lights on nearby geometry.
@compute @workgroup_size(1)
fn pack_lights() {
    var used = 0u;
    for (var slot = 0u; slot < params.slots; slot++) {
        var index = 0u;
        var peak = 0.0;
        var color = vec3f(0.0);
        for (var i = 0u; i < params.count; i++) {
            if (used & (1u << i)) != 0u || sums[i].luminance_moment.x <= 1e-8 {
                continue;
            }
            let energy = max(sums[i].rgb.xyz, vec3f(0.0)) * params.tint.rgb;
            let score = max(energy.x, max(energy.y, energy.z));
            if score > peak {
                peak = score;
                index = i;
                color = energy / peak;
            }
        }
        // A zero-energy point must overwrite a previously glowing one.
        var light = Light(vec4f(0.,0.,0.,1.), vec4f(0.), vec4f(0.), vec4f(0.));
        if peak > 0.0 {
            used |= 1u << index;
            let moment = sums[index].luminance_moment;
            let local = anchors[1u + index].xyz + moment.yzw / moment.x;
            light.position_kind = params.local_to_camera_relative * vec4f(local, 1.);
            let power = min(peak * params.gain, 400.) * params.tint.a * params.area_scale;
            light.color_intensity = vec4f(color, power);
            light.direction_range.w = sqrt(power / 0.01);
        }
        packed.lights[slot] = light;
        for (var face = 0u; face < 6u; face++) {
            packed.faces[slot * 6u + face] = face_matrix(light, face);
        }
    }
}
