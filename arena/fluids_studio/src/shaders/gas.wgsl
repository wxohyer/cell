// 气体与无质量烟雾示踪粒子（环形缓冲发射、空气速度场平流、热源浮力与旋涡叶片）

struct GasUniform {
    tracer_capacity: u32,
    spawn_start: u32,
    spawn_count: u32,
    air_start: u32,
    air_count: u32,
    table_size: u32,
    _pad0: u32,
    _pad1: u32,
    dt: f32,
    lifetime: f32,
    cell_size: f32,
    h: f32,
    buoyancy: f32,
    cooling: f32,
    swirl: f32,
    _pad2: f32,
    bounds_min: vec4<f32>,
    bounds_max: vec4<f32>,
    heat_source: vec4<f32>, // xyz = center, w = radius
    grid_origin: vec4<f32>, // xyz = HashGrid origin（与 hash_grid.wgsl 对齐）
};

// --- Pass 1: 环形缓冲发射示踪粒子 ---
@group(0) @binding(0) var<uniform> u: GasUniform;
@group(0) @binding(1) var<storage, read> spawns: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> smoke_pos: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> smoke_vel: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> smoke_age: array<f32>;
@group(0) @binding(5) var<storage, read_write> smoke_alive: array<u32>;

@compute @workgroup_size(64)
fn spawn_tracers(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = gid.x;
    if (k >= u.spawn_count) {
        return;
    }
    let slot = (u.spawn_start + k) % u.tracer_capacity;
    smoke_pos[slot] = vec4<f32>(spawns[k].xyz, 0.0);
    smoke_vel[slot] = vec4<f32>(0.0);
    smoke_age[slot] = 0.0;
    smoke_alive[slot] = 1u;
}

// --- Pass 2: 空气温度加热、指数冷却与 Boussinesq 浮力 + 旋涡叶片 ---
@group(0) @binding(0) var<uniform> uh: GasUniform;
@group(0) @binding(1) var<storage, read> air_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> air_vel: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> air_temp: array<f32>;

@compute @workgroup_size(64)
fn update_air_heat(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local = gid.x;
    if (local >= uh.air_count) {
        return;
    }
    let p_idx = uh.air_start + local;
    let p = air_pos[p_idx].xyz;
    var temp = air_temp[local] * exp(-uh.cooling * uh.dt);

    // 底部热源喷口加热
    let d_src = length(p - uh.heat_source.xyz);
    if (d_src < uh.heat_source.w) {
        temp = 1.0;
    }
    air_temp[local] = temp;

    var v = air_vel[p_idx].xyz;
    // Boussinesq 浮力（相对环境参考温度 0.12）
    v.y += uh.buoyancy * (temp - 0.12) * uh.dt;

    // 侧壁导流叶片切向旋涡驱动（围绕 Y 轴）
    if (uh.swirl > 0.0) {
        let r_xz = vec2<f32>(p.x - uh.heat_source.x, p.z - uh.heat_source.z);
        let r_len = length(r_xz);
        if (r_len > 0.06) {
            let tangent = vec3<f32>(-r_xz.y / r_len, 0.0, r_xz.x / r_len);
            let wall_weight = smoothstep(0.15, 0.55, r_len) * (1.0 - smoothstep(1.2, 1.8, p.y));
            v += tangent * (uh.swirl * 3.5 * wall_weight * uh.dt);
        }
    }
    air_vel[p_idx] = vec4<f32>(v, air_vel[p_idx].w);
}

// --- Pass 3: 烟雾示踪粒子随空气速度场 SPH 平流 ---
fn expand_bits(v_in: u32) -> u32 {
    var v = v_in & 0x000003ffu;
    v = (v | (v << 16u)) & 0x030000ffu;
    v = (v | (v << 8u))  & 0x0300f00fu;
    v = (v | (v << 4u))  & 0x030c30c3u;
    v = (v | (v << 2u))  & 0x09249249u;
    return v;
}

fn cell_hash(c: vec3<i32>, table_size: u32) -> u32 {
    let shifted = c + vec3<i32>(512, 512, 512);
    if (all(shifted >= vec3<i32>(0)) && all(shifted < vec3<i32>(1024))) {
        let code = expand_bits(u32(shifted.x))
                 | (expand_bits(u32(shifted.y)) << 1u)
                 | (expand_bits(u32(shifted.z)) << 2u);
        return code % table_size;
    }
    let h = u32(c.x * 73856093) ^ u32(c.y * 19349663) ^ u32(c.z * 83492791);
    return h % table_size;
}

@group(0) @binding(0) var<uniform> ua: GasUniform;
@group(0) @binding(1) var<storage, read_write> s_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> s_vel: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> s_age: array<f32>;
@group(0) @binding(4) var<storage, read_write> s_alive: array<u32>;
@group(0) @binding(5) var<storage, read> sorted_idx: array<u32>;
@group(0) @binding(6) var<storage, read> cell_starts: array<u32>;
@group(0) @binding(7) var<storage, read> cell_ends: array<u32>;

@group(1) @binding(0) var<storage, read> f_pos: array<vec4<f32>>;
@group(1) @binding(1) var<storage, read> f_vel: array<vec4<f32>>;

@compute @workgroup_size(64)
fn advect_tracers(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= ua.tracer_capacity) {
        return;
    }
    if (s_alive[i] == 0u) {
        return;
    }
    let age = s_age[i] + ua.dt;
    if (age >= ua.lifetime) {
        s_alive[i] = 0u;
        return;
    }
    s_age[i] = age;

    let pos = s_pos[i].xyz;
    let base_cell = vec3<i32>(floor((pos - ua.grid_origin.xyz) / ua.cell_size));
    let h2 = ua.h * ua.h;

    var v_sum = vec3<f32>(0.0);
    var w_sum = 0.0;
    for (var dz = -1; dz <= 1; dz++) {
        for (var dy = -1; dy <= 1; dy++) {
            for (var dx = -1; dx <= 1; dx++) {
                let h_idx = cell_hash(base_cell + vec3<i32>(dx, dy, dz), ua.table_size);
                let start = cell_starts[h_idx];
                let end = cell_ends[h_idx];
                for (var s = start; s < end; s++) {
                    let pj = sorted_idx[s];
                    if (pj < ua.air_start || pj >= ua.air_start + ua.air_count) {
                        continue;
                    }
                    let d = pos - f_pos[pj].xyz;
                    let r2 = dot(d, d);
                    if (r2 < h2) {
                        let diff = h2 - r2;
                        let w = diff * diff * diff;
                        v_sum += f_vel[pj].xyz * w;
                        w_sum += w;
                    }
                }
            }
        }
    }

    var v = s_vel[i].xyz * 0.96 + vec3<f32>(0.0, 0.35 * ua.dt, 0.0);
    if (w_sum > 1e-8) {
        v = v_sum / w_sum;
    }
    let next_pos = pos + v * ua.dt;
    if (any(next_pos < ua.bounds_min.xyz) || any(next_pos > ua.bounds_max.xyz)) {
        s_alive[i] = 0u;
        return;
    }
    s_pos[i] = vec4<f32>(next_pos, 0.0);
    s_vel[i] = vec4<f32>(v, 0.0);
}
