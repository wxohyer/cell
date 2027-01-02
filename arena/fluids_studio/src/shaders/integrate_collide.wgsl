// XPBD 预测步、容器与图元碰撞投影、摩擦速度修正与位置反推速度（advect）。

struct StepUniform {
    count: u32,
    collider_count: u32,
    dt: f32,
    particle_radius: f32,
    gravity: vec4<f32>,       // xyz = gravity, w = radial_gravity_strength (>0 时向 radial_center 吸引)
    radial_center: vec4<f32>, // xyz = center, w = swirl_strength
    container_min: vec4<f32>, // xyz = min, w = container_enabled (1.0)
    container_max: vec4<f32>, // xyz = max, w = closed_top (1.0)
    container_friction: vec4<f32>, // x = friction, y = damping, z = max_speed, w = 0
};

// 图元类型：0=Plane, 1=Sphere, 2=Box(OBB), 3=Capsule
struct PrimitiveCollider {
    kind_and_pad: vec4<u32>, // x = kind
    p0: vec4<f32>,           // Plane: normal.xyz, offset.w; Sphere: center.xyz, radius.w; Box: center.xyz, 0; Capsule: a.xyz, radius.w
    p1: vec4<f32>,           // Box: half_extents.xyz, 0; Capsule: b.xyz, 0
    quat: vec4<f32>,         // Box: unit quaternion (x,y,z,w)
    vel_and_fric: vec4<f32>, // xyz = surface linear velocity, w = friction
    ang_vel: vec4<f32>,      // xyz = angular velocity around p0.xyz
};

@group(0) @binding(0) var<uniform> step: StepUniform;
@group(0) @binding(1) var<storage, read_write> positions: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> predicted_positions: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> velocities: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> inv_mass: array<f32>;
@group(0) @binding(5) var<storage, read> colliders: array<PrimitiveCollider>;

fn quat_conj(q: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(-q.xyz, q.w);
}

fn quat_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

@compute @workgroup_size(64)
fn predict(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= step.count) {
        return;
    }
    let pos = positions[i];
    let im = inv_mass[i];
    if (im <= 0.0) {
        predicted_positions[i] = pos;
        return;
    }
    var vel = velocities[i].xyz;
    var acc = step.gravity.xyz;
    if (step.gravity.w > 0.0) {
        let to_c = step.radial_center.xyz - pos.xyz;
        let len = length(to_c);
        // 与原型 liquids.ts:224 对齐：中心 0.25m 半径内线性柔和向心引力，避免球心奇点抖动
        acc += (to_c / max(len, 0.25)) * step.gravity.w;
    }
    if (step.radial_center.w != 0.0) {
        let rel = pos.xyz - step.radial_center.xyz;
        let r_xz = length(rel.xz);
        if (r_xz > 0.05) {
            let tangent = vec3<f32>(-rel.z / r_xz, 0.0, rel.x / r_xz);
            vel += tangent * (step.radial_center.w * step.dt);
        }
    }
    vel += acc * step.dt;
    let spd = length(vel);
    if (spd > step.container_friction.z) {
        vel = vel * (step.container_friction.z / spd);
    }
    velocities[i] = vec4<f32>(vel, 0.0);
    predicted_positions[i] = vec4<f32>(pos.xyz + vel * step.dt, pos.w);
}

fn project_primitive(p_in: vec3<f32>, r: f32, c: PrimitiveCollider) -> vec4<f32> {
    // 返回 (new_p.xyz, penetration > 0)
    let kind = c.kind_and_pad.x;
    if (kind == 0u) {
        // Plane: dot(n, x) >= offset + r
        let n = c.p0.xyz;
        let d = dot(n, p_in) - c.p0.w - r;
        if (d < 0.0) {
            return vec4<f32>(p_in - n * d, -d);
        }
        return vec4<f32>(p_in, 0.0);
    } else if (kind == 1u) {
        // Sphere
        let diff = p_in - c.p0.xyz;
        let dist = length(diff);
        let min_d = c.p0.w + r;
        if (dist < min_d) {
            let n = select(vec3<f32>(0.0, 1.0, 0.0), diff / dist, dist > 1e-6);
            return vec4<f32>(c.p0.xyz + n * min_d, min_d - dist);
        }
        return vec4<f32>(p_in, 0.0);
    } else if (kind == 2u) {
        // OBB Box
        let q_inv = quat_conj(c.quat);
        let local = quat_rotate(q_inv, p_in - c.p0.xyz);
        let half_e = c.p1.xyz + vec3<f32>(r);
        let q = abs(local) - half_e;
        if (q.x < 0.0 && q.y < 0.0 && q.z < 0.0) {
            // 在盒内：沿最小穿透轴推出
            var push_local = local;
            var pen = 0.0;
            if (q.x > q.y && q.x > q.z) {
                pen = -q.x;
                push_local.x = select(-half_e.x, half_e.x, local.x >= 0.0);
            } else if (q.y > q.z) {
                pen = -q.y;
                push_local.y = select(-half_e.y, half_e.y, local.y >= 0.0);
            } else {
                pen = -q.z;
                push_local.z = select(-half_e.z, half_e.z, local.z >= 0.0);
            }
            let world_p = c.p0.xyz + quat_rotate(c.quat, push_local);
            return vec4<f32>(world_p, pen);
        }
        return vec4<f32>(p_in, 0.0);
    } else if (kind == 3u) {
        // Capsule
        let a = c.p0.xyz;
        let b = c.p1.xyz;
        let ab = b - a;
        let ab_len2 = max(dot(ab, ab), 1e-8);
        let t = clamp(dot(p_in - a, ab) / ab_len2, 0.0, 1.0);
        let closest = a + ab * t;
        let diff = p_in - closest;
        let dist = length(diff);
        let min_d = c.p0.w + r;
        if (dist < min_d) {
            let n = select(vec3<f32>(0.0, 1.0, 0.0), diff / dist, dist > 1e-6);
            return vec4<f32>(closest + n * min_d, min_d - dist);
        }
        return vec4<f32>(p_in, 0.0);
    }
    return vec4<f32>(p_in, 0.0);
}

@compute @workgroup_size(64)
fn solve_colliders(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= step.count) {
        return;
    }
    if (inv_mass[i] <= 0.0) {
        return;
    }
    let r = step.particle_radius;
    var p = predicted_positions[i].xyz;

    // 1. 容器盒边界
    if (step.container_min.w > 0.5) {
        let bmin = step.container_min.xyz + vec3<f32>(r);
        let bmax = step.container_max.xyz - vec3<f32>(r);
        p.x = clamp(p.x, bmin.x, bmax.x);
        p.z = clamp(p.z, bmin.z, bmax.z);
        if (step.container_max.w > 0.5) {
            p.y = clamp(p.y, bmin.y, bmax.y);
        } else {
            p.y = max(p.y, bmin.y);
        }
    }

    // 2. 图元碰撞体
    for (var k = 0u; k < step.collider_count; k++) {
        let res = project_primitive(p, r, colliders[k]);
        p = res.xyz;
    }

    predicted_positions[i] = vec4<f32>(p, predicted_positions[i].w);
}

@compute @workgroup_size(64)
fn advect(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= step.count) {
        return;
    }
    let im = inv_mass[i];
    if (im <= 0.0) {
        return;
    }
    let old_p = positions[i].xyz;
    let new_p = predicted_positions[i].xyz;
    var vel = (new_p - old_p) / max(step.dt, 1e-6);

    // 容器摩擦与速度上限
    let r = step.particle_radius;
    if (step.container_min.w > 0.5 && step.container_friction.x > 0.0) {
        let bmin = step.container_min.xyz + vec3<f32>(r + 1e-4);
        let bmax = step.container_max.xyz - vec3<f32>(r + 1e-4);
        let on_wall = new_p.x <= bmin.x || new_p.x >= bmax.x
            || new_p.y <= bmin.y || (step.container_max.w > 0.5 && new_p.y >= bmax.y)
            || new_p.z <= bmin.z || new_p.z >= bmax.z;
        if (on_wall) {
            let damp = max(0.0, 1.0 - step.container_friction.x * step.dt * 6.0);
            vel *= damp;
        }
    }

    let spd = length(vel);
    if (spd > step.container_friction.z) {
        vel = vel * (step.container_friction.z / spd);
    }

    positions[i] = vec4<f32>(new_p, positions[i].w);
    velocities[i] = vec4<f32>(vel, 0.0);
}
