// 速度存为 MAC 网格的三个负向面分量；压力和散度存为体素中心值。
@group(0) @binding(3) var previous_velocity: texture_3d<f32>;
@group(0) @binding(4) var transported_velocity: texture_3d<f32>;
@group(0) @binding(5) var divergence: texture_3d<f32>;
@group(0) @binding(6) var pressure: texture_3d<f32>;
@group(0) @binding(7) var velocity_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(8) var divergence_out: texture_storage_3d<r32float, write>;
@group(0) @binding(9) var pressure_out: texture_storage_3d<r32float, write>;

fn face_velocity(p: vec3f, half_cell: vec3f) -> vec3f {
    let uvw = (p - FIELD_MIN) / FIELD_SIZE;
    let x = textureSampleLevel(previous_velocity, linear_sampler, uvw + vec3f(half_cell.x, 0, 0), 0).x;
    let y = textureSampleLevel(previous_velocity, linear_sampler, uvw + vec3f(0, half_cell.y, 0), 0).y;
    let z = textureSampleLevel(previous_velocity, linear_sampler, uvw + vec3f(0, 0, half_cell.z), 0).z;
    return vec3f(x, y, z);
}

@compute @workgroup_size(4, 4, 4)
fn move_velocity(@builtin(global_invocation_id) cell: vec3u) {
    let size = textureDimensions(previous_velocity);
    if any(cell >= size) { return; }
    let uvw = (vec3f(cell) + 0.5) / vec3f(size);
    let point = FIELD_MIN + uvw * FIELD_SIZE;
    let half_cell = 0.5 / vec3f(size);
    let dt = frame.simulation.y;
    let velocity = face_velocity(point, half_cell);
    let advected = face_velocity(point - dt * velocity, half_cell) * exp(-0.25 * dt);

    let heat = sample_field(point).y;
    let time = frame.simulation.x;
    let q = point * 4.6 + vec3f(0, -1.7 * time, 0);
    let eddy = vec3f(noise(q), noise(q + 13.0), noise(q - 19.0)) - 0.5;
    let source = (1.0 - smoothstep(0.3, 0.82, length(point.xz)))
        * (1.0 - smoothstep(0.08, 0.45, abs(point.y - 0.27))) * frame.simulation.z;
    let lift = 4.7 * heat / (heat + 1.0) + 6.7 * source;
    let force = vec3f(2.4 * frame.simulation.w, lift, 0.0) + eddy * (1.0 + heat);
    let updated = clamp(advected + dt * force, vec3f(-8.0), vec3f(8.0));
    textureStore(velocity_out, cell, vec4f(select(updated, vec3f(0.0), cell == vec3u(0)), 0.0));
}

@compute @workgroup_size(4, 4, 4)
fn measure_divergence(@builtin(global_invocation_id) cell: vec3u) {
    let size = textureDimensions(transported_velocity);
    if any(cell >= size) { return; }
    let here = textureLoad(transported_velocity, cell, 0).xyz;
    let x = textureLoad(transported_velocity, cell + vec3u(1, 0, 0), 0).x;
    let y = textureLoad(transported_velocity, cell + vec3u(0, 1, 0), 0).y;
    let z = textureLoad(transported_velocity, cell + vec3u(0, 0, 1), 0).z;
    let upper = select(vec3f(x, y, z), vec3f(0.0), cell + 1u == size);
    textureStore(divergence_out, cell, vec4f(dot(upper - here, vec3f(1.0)), 0, 0, 0));
    textureStore(pressure_out, cell, vec4f(0.0));
}

const NEIGHBORS = array<vec3i, 6>(
    vec3i(-1, 0, 0), vec3i(1, 0, 0),
    vec3i(0, -1, 0), vec3i(0, 1, 0),
    vec3i(0, 0, -1), vec3i(0, 0, 1),
);

@compute @workgroup_size(4, 4, 4)
fn relax_pressure(@builtin(global_invocation_id) id: vec3u) {
    let size = vec3i(textureDimensions(pressure));
    let cell = vec3i(id);
    if any(cell >= size) { return; }
    var sum = 0.0;
    var count = 0.0;
    for (var i = 0u; i < 6u; i++) {
        let n = cell + NEIGHBORS[i];
        if all(n >= vec3i(0)) && all(n < size) {
            sum += textureLoad(pressure, n, 0).x;
            count += 1.0;
        }
    }
    // 等间距网格将步长平方并入压力；边界采用零法向通量。
    let center = (sum - textureLoad(divergence, cell, 0).x) / count;
    textureStore(pressure_out, cell, vec4f(center, 0, 0, 0));
}

@compute @workgroup_size(4, 4, 4)
fn project_velocity(@builtin(global_invocation_id) id: vec3u) {
    if any(id >= textureDimensions(transported_velocity)) { return; }
    if frame.reset.x != 0u {
        textureStore(velocity_out, id, vec4f(0.0));
        return;
    }
    let cell = vec3i(id);
    let p = textureLoad(pressure, cell, 0).x;
    let px = textureLoad(pressure, max(cell - vec3i(1, 0, 0), vec3i(0)), 0).x;
    let py = textureLoad(pressure, max(cell - vec3i(0, 1, 0), vec3i(0)), 0).x;
    let pz = textureLoad(pressure, max(cell - vec3i(0, 0, 1), vec3i(0)), 0).x;
    let projected = textureLoad(transported_velocity, id, 0).xyz - (p - vec3f(px, py, pz));
    textureStore(velocity_out, id, vec4f(select(projected, vec3f(0.0), id == vec3u(0)), 0.0));
}
