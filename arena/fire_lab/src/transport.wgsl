@group(0) @binding(3) var next_field: texture_storage_3d<rgba16float, write>;

@group(0) @binding(4) var velocity: texture_3d<f32>;

fn transport_velocity(p: vec3f) -> vec3f {
    let uvw = (p - FIELD_MIN) / FIELD_SIZE;
    let half_cell = 0.5 / vec3f(textureDimensions(velocity));
    let x = textureSampleLevel(velocity, linear_sampler, uvw + vec3f(half_cell.x, 0, 0), 0).x;
    let y = textureSampleLevel(velocity, linear_sampler, uvw + vec3f(0, half_cell.y, 0), 0).y;
    let z = textureSampleLevel(velocity, linear_sampler, uvw + vec3f(0, 0, half_cell.z), 0).z;
    return vec3f(x, y, z);
}

// Campfire 寿命响应曲线的原函数。烟量在寿命 0.2 处达到峰值，热量在此达到满响应。
fn smoke_integral(life: f32) -> f32 {
    let a = min(life, 0.2);
    let b = clamp(life - 0.2, 0.0, 0.3);
    return 2.5 * a * a + b - b * b / 0.6;
}

fn heat_integral(life: f32) -> f32 {
    let a = min(life, 0.2);
    return 2.5 * a * a + max(life - 0.2, 0.0);
}

@compute @workgroup_size(4, 4, 4)
fn transport(@builtin(global_invocation_id) cell: vec3u) {
    let dimensions = textureDimensions(field);
    if any(cell >= dimensions) {
        return;
    }
    if frame.reset.x != 0u {
        textureStore(next_field, cell, vec4f(0.0));
        return;
    }

    let p = FIELD_MIN + (vec3f(cell) + 0.5) / vec3f(dimensions) * FIELD_SIZE;
    let dt = frame.simulation.y;
    let time = frame.simulation.x;
    let local_velocity = transport_velocity(p);
    let upstream = p - dt * local_velocity;
    let advected = sample_field(upstream);

    var life = max(0.0, advected.z - dt / LIFESPAN);
    var heat = advected.y * exp(-0.62 * dt)
        + 3.0 * LIFESPAN * (heat_integral(advected.z) - heat_integral(life));
    var smoke = advected.x * pow(0.94, dt)
        + 1.2 * LIFESPAN * (smoke_integral(advected.z) - smoke_integral(life));
    if frame.simulation.z > 0.0 {
        let radius = length(p.xz);
        let flicker = noise(vec3f(p.xz * 6.8, time * 4.7));
        let disc = 1.0 - smoothstep(0.46, 0.8, radius + 0.24 * (0.5 - flicker));
        let layer = 1.0 - smoothstep(0.035, 0.17, abs(p.y - 0.27));
        let source = disc * layer * smoothstep(0.13, 0.6, flicker);
        life = max(life, source);
        heat = max(heat, source * 3.8);
    }
    let box_uv = (p - FIELD_MIN) / FIELD_SIZE;
    let rim = min(min(box_uv.x, 1.0 - box_uv.x), min(box_uv.z, 1.0 - box_uv.z));
    let fade = smoothstep(0.0, 0.1, min(rim, 1.0 - box_uv.y));
    textureStore(next_field, cell, vec4f(vec3f(smoke, heat, life) * fade, 0.0));
}
