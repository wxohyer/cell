// 隐式粘性求解器 (I - dt * nu * L) v = v0，Ping-Pong Jacobi 迭代。
// 对应 threejs-particle-fluids/src/fluids/ViscositySolver.ts，按网格槽位调度保证合并访存。

struct ViscUniform {
    capacity: u32,
    range_start: u32,
    range_count: u32,
    _pad: u32,
    h2: f32,
    poly6_coeff: f32,
    dt_nu_lap: f32, // dt * nu * (10 / h^2)
    fluid_mass_over_rho0: f32,
};

@group(0) @binding(0) var<uniform> vu: ViscUniform;
@group(0) @binding(1) var<storage, read> pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> v0: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> v_in: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> v_out: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read> sorted_indices: array<u32>;
@group(0) @binding(6) var<storage, read> nl_indices: array<u32>;
@group(0) @binding(7) var<storage, read> nl_counts: array<u32>;

fn poly6(r2: f32, h2: f32, coeff: f32) -> f32 {
    if (r2 >= h2) {
        return 0.0;
    }
    let d = h2 - r2;
    return coeff * d * d * d;
}

@compute @workgroup_size(64)
fn jacobi_step(@builtin(global_invocation_id) gid: vec3<u32>) {
    let row = gid.x;
    if (row >= vu.capacity) {
        return;
    }
    let i = sorted_indices[row];
    if (i < vu.range_start || i >= vu.range_start + vu.range_count) {
        return;
    }
    let xi = pos[i].xyz;
    let cnt = nl_counts[row];
    let cap = vu.capacity;

    var w_sum = 0.0;
    var weighted_v = vec3<f32>(0.0);

    for (var k = 0u; k < cnt; k++) {
        let j = nl_indices[k * cap + row];
        if (j == i) {
            continue;
        }
        let d = xi - pos[j].xyz;
        let w = poly6(dot(d, d), vu.h2, vu.poly6_coeff) * vu.fluid_mass_over_rho0;
        if (w > 0.0) {
            let is_fluid = j >= vu.range_start && j < vu.range_start + vu.range_count;
            let vj = select(vec3<f32>(0.0), v_in[j].xyz, is_fluid);
            weighted_v += vj * w;
            w_sum += w;
        }
    }

    let c = vu.dt_nu_lap;
    let rhs = v0[i].xyz + weighted_v * c;
    let diag = 1.0 + c * w_sum;
    v_out[i] = vec4<f32>(rhs / max(diag, 1e-6), 0.0);
}
