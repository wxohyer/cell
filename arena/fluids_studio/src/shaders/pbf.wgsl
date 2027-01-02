// XPBD Position Based Fluids (Macklin & Müller 2013; Macklin et al. 2014)
// + Akinci et al. 2012 边界体积与双向浮力反作用
// + Akinci et al. 2013 表面张力
// + XSPH 粘性与涡量约束

const PI: f32 = 3.14159265359;

struct FluidUniform {
    capacity: u32,
    range_start: u32,
    range_count: u32,
    boundary_start: u32,
    boundary_count: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
    h: f32,
    h2: f32,
    poly6_coeff: f32,
    spiky_grad_coeff: f32,
    rest_density: f32,
    compliance: f32,
    dt: f32,
    xsph_viscosity: f32,
    vorticity_eps: f32,
    surface_tension: f32,
    reaction_scale: f32,
    fluid_mass: f32,
};

fn poly6_from_r2(r2: f32, h2: f32, coeff: f32) -> f32 {
    if (r2 >= h2) {
        return 0.0;
    }
    let d = h2 - r2;
    return coeff * d * d * d;
}

fn spiky_grad(offset: vec3<f32>, h: f32, coeff: f32) -> vec3<f32> {
    let r2 = dot(offset, offset);
    if (r2 <= 1e-12 || r2 >= h * h) {
        return vec3<f32>(0.0);
    }
    let r = sqrt(r2);
    let d = h - r;
    return offset * (coeff * d * d / r);
}

fn cohesion_kernel(r: f32, h: f32) -> f32 {
    if (r <= 1e-6 || r >= h) {
        return 0.0;
    }
    let h9 = pow(h, 9.0);
    let coeff = 32.0 / (PI * h9);
    let t = h - r;
    if (2.0 * r > h) {
        return coeff * t * t * t * r * r * r;
    } else {
        let h6 = pow(h, 6.0);
        return coeff * (2.0 * t * t * t * r * r * r - h6 / 64.0);
    }
}

// ---------- Pass 1: 密度与拉格朗日乘子 lambda ----------
@group(0) @binding(0) var<uniform> fl: FluidUniform;
@group(0) @binding(1) var<storage, read> predicted_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> inv_mass: array<f32>;
@group(0) @binding(3) var<storage, read> boundary_vol: array<f32>;
@group(0) @binding(4) var<storage, read> sorted_indices: array<u32>;
@group(0) @binding(5) var<storage, read> nl_indices: array<u32>;
@group(0) @binding(6) var<storage, read> nl_counts: array<u32>;
@group(0) @binding(7) var<storage, read_write> density_buf: array<f32>;
@group(1) @binding(0) var<storage, read_write> lambda_buf: array<f32>;

@compute @workgroup_size(64)
fn compute_lambda(@builtin(global_invocation_id) gid: vec3<u32>) {
    let row = gid.x;
    if (row >= fl.capacity) {
        return;
    }
    let i = sorted_indices[row];
    if (i < fl.range_start || i >= fl.range_start + fl.range_count) {
        return;
    }
    let xi = predicted_pos[i].xyz;
    let cnt = nl_counts[row];
    let cap = fl.capacity;

    var rho = 0.0;
    var grad_sum = vec3<f32>(0.0);
    var grad_sq_sum = 0.0;

    for (var k = 0u; k < cnt; k++) {
        let j = nl_indices[k * cap + row];
        let offset = xi - predicted_pos[j].xyz;
        let bvol = boundary_vol[j];
        let is_boundary = bvol > 0.0;
        let mj = select(fl.fluid_mass, fl.rest_density * bvol, is_boundary);
        let imj = inv_mass[j];

        rho += mj * poly6_from_r2(dot(offset, offset), fl.h2, fl.poly6_coeff);
        let g = spiky_grad(offset, fl.h, fl.spiky_grad_coeff) * mj;
        grad_sum += g;
        grad_sq_sum += dot(g, g) * imj;
    }

    density_buf[i] = rho;
    let inv_rho0 = 1.0 / fl.rest_density;
    let c = rho * inv_rho0 - 1.0;
    if (c <= 0.0) {
        lambda_buf[i] = 0.0;
        return;
    }
    let grad_norm = (dot(grad_sum, grad_sum) * inv_mass[i] + grad_sq_sum) * (inv_rho0 * inv_rho0);
    let alpha_tilde = fl.compliance / max(fl.dt * fl.dt, 1e-10);
    lambda_buf[i] = -c / max(grad_norm + alpha_tilde, 1e-20);
}

// ---------- Pass 2: 位置修正 delta_x 与双向边界反作用 ----------
@group(0) @binding(0) var<uniform> pd_fl: FluidUniform;
@group(0) @binding(1) var<storage, read> pd_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> pd_inv_mass: array<f32>;
@group(0) @binding(3) var<storage, read> pd_bvol: array<f32>;
@group(0) @binding(4) var<storage, read> pd_sorted: array<u32>;
@group(0) @binding(5) var<storage, read> pd_nl_idx: array<u32>;
@group(0) @binding(6) var<storage, read> pd_nl_cnt: array<u32>;
@group(0) @binding(7) var<storage, read> pd_lambda: array<f32>;
@group(1) @binding(0) var<storage, read_write> delta_x: array<vec4<f32>>;
@group(1) @binding(1) var<storage, read_write> reaction_delta: array<atomic<i32>>;

@compute @workgroup_size(64)
fn compute_position_delta(@builtin(global_invocation_id) gid: vec3<u32>) {
    let row = gid.x;
    if (row >= pd_fl.capacity) {
        return;
    }
    let i = pd_sorted[row];
    if (i < pd_fl.range_start || i >= pd_fl.range_start + pd_fl.range_count) {
        return;
    }
    let xi = pd_pos[i].xyz;
    let li = pd_lambda[i];
    let cnt = pd_nl_cnt[row];
    let cap = pd_fl.capacity;
    var sum = vec3<f32>(0.0);

    for (var k = 0u; k < cnt; k++) {
        let j = pd_nl_idx[k * cap + row];
        let bvol = pd_bvol[j];
        let is_boundary = bvol > 0.0;
        let mj = select(pd_fl.fluid_mass, pd_fl.rest_density * bvol, is_boundary);
        let g = spiky_grad(xi - pd_pos[j].xyz, pd_fl.h, pd_fl.spiky_grad_coeff);
        sum += g * ((li + pd_lambda[j]) * mj);

        if (is_boundary && pd_fl.reaction_scale > 0.0 && li != 0.0) {
            let imj = pd_inv_mass[j];
            if (imj > 0.0 && j >= pd_fl.boundary_start && j < pd_fl.boundary_start + pd_fl.boundary_count) {
                let react = g * ((-li / pd_fl.rest_density) * mj * imj);
                let base = j * 3u;
                atomicAdd(&reaction_delta[base], i32(round(react.x * pd_fl.reaction_scale)));
                atomicAdd(&reaction_delta[base + 1u], i32(round(react.y * pd_fl.reaction_scale)));
                atomicAdd(&reaction_delta[base + 2u], i32(round(react.z * pd_fl.reaction_scale)));
            }
        }
    }
    let dx = (sum / pd_fl.rest_density) * pd_inv_mass[i];
    delta_x[i] = vec4<f32>(dx, 0.0);
}

// ---------- Pass 3: 应用位置修正 ----------
@group(0) @binding(0) var<uniform> ap_fl: FluidUniform;
@group(0) @binding(1) var<storage, read_write> ap_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> ap_dx: array<vec4<f32>>;

@compute @workgroup_size(64)
fn apply_delta(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local_i = gid.x;
    if (local_i >= ap_fl.range_count) {
        return;
    }
    let i = ap_fl.range_start + local_i;
    let p = ap_pos[i];
    ap_pos[i] = vec4<f32>(p.xyz + ap_dx[i].xyz, p.w);
}

// ---------- Pass 4a: Akinci 2013 色场法线 n_i = h Σ_j V_j ∇W(x_i - x_j) ----------
@group(0) @binding(0) var<uniform> cn_fl: FluidUniform;
@group(0) @binding(1) var<storage, read> cn_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> cn_bvol: array<f32>;
@group(0) @binding(3) var<storage, read> cn_sorted: array<u32>;
@group(0) @binding(4) var<storage, read> cn_nl_idx: array<u32>;
@group(0) @binding(5) var<storage, read> cn_nl_cnt: array<u32>;
@group(0) @binding(6) var<storage, read_write> cn_normal: array<vec4<f32>>;

@compute @workgroup_size(64)
fn compute_color_normal(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (cn_fl.surface_tension <= 0.0) {
        return;
    }
    let row = gid.x;
    if (row >= cn_fl.capacity) {
        return;
    }
    let i = cn_sorted[row];
    if (i < cn_fl.range_start || i >= cn_fl.range_start + cn_fl.range_count) {
        return;
    }
    let xi = cn_pos[i].xyz;
    let cnt = cn_nl_cnt[row];
    let cap = cn_fl.capacity;
    let fluid_vol = cn_fl.fluid_mass / max(cn_fl.rest_density, 1e-6);
    var sum = vec3<f32>(0.0);

    for (var k = 0u; k < cnt; k++) {
        let j = cn_nl_idx[k * cap + row];
        let bvol = cn_bvol[j];
        let vj = select(fluid_vol, bvol, bvol > 0.0);
        sum += spiky_grad(xi - cn_pos[j].xyz, cn_fl.h, cn_fl.spiky_grad_coeff) * vj;
    }
    cn_normal[i] = vec4<f32>(sum * cn_fl.h, 0.0);
}

// ---------- Pass 4b: Akinci 2013 表面张力（Cohesion + Curvature） ----------
@group(0) @binding(0) var<uniform> st_fl: FluidUniform;
@group(0) @binding(1) var<storage, read> st_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> st_vel: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> st_density: array<f32>;
@group(0) @binding(4) var<storage, read> st_sorted: array<u32>;
@group(0) @binding(5) var<storage, read> st_nl_idx: array<u32>;
@group(0) @binding(6) var<storage, read> st_nl_cnt: array<u32>;
@group(0) @binding(7) var<storage, read> st_bvol: array<f32>;
@group(1) @binding(0) var<storage, read> st_normal: array<vec4<f32>>;

@compute @workgroup_size(64)
fn apply_surface_tension(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (st_fl.surface_tension <= 0.0) {
        return;
    }
    let row = gid.x;
    if (row >= st_fl.capacity) {
        return;
    }
    let i = st_sorted[row];
    if (i < st_fl.range_start || i >= st_fl.range_start + st_fl.range_count) {
        return;
    }
    let xi = st_pos[i].xyz;
    let ni = st_normal[i].xyz;
    let rho_i = st_density[i];
    let cnt = st_nl_cnt[row];
    let cap = st_fl.capacity;
    let range_end = st_fl.range_start + st_fl.range_count;
    var accel = vec3<f32>(0.0);

    for (var k = 0u; k < cnt; k++) {
        let j = st_nl_idx[k * cap + row];
        if (j == i || st_bvol[j] > 0.0 || j < st_fl.range_start || j >= range_end) {
            continue;
        }
        let d = xi - st_pos[j].xyz;
        let r = length(d);
        if (r < 1e-20) {
            continue;
        }
        let k_ij = 2.0 * st_fl.rest_density / max(rho_i + st_density[j], 1.0);
        let c_val = cohesion_kernel(r, st_fl.h);
        let cohesion = -(d / r) * (st_fl.surface_tension * st_fl.fluid_mass * c_val);
        let curvature = -(ni - st_normal[j].xyz) * st_fl.surface_tension;
        accel += (cohesion + curvature) * k_ij;
    }
    let v = st_vel[i];
    st_vel[i] = vec4<f32>(v.xyz + accel * st_fl.dt, v.w);
}

// ---------- Pass 5a: XSPH 人工粘性（Macklin & Müller 2013 eq.17）与涡量 ω（eq.15） ----------
@group(0) @binding(0) var<uniform> xv_fl: FluidUniform;
@group(0) @binding(1) var<storage, read> xv_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> xv_vel_in: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> xv_vel_out: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> xv_sorted: array<u32>;
@group(0) @binding(5) var<storage, read> xv_nl_idx: array<u32>;
@group(0) @binding(6) var<storage, read> xv_nl_cnt: array<u32>;
@group(0) @binding(7) var<storage, read> xv_bvol: array<f32>;
@group(1) @binding(0) var<storage, read_write> xv_omega: array<vec4<f32>>;

@compute @workgroup_size(64)
fn xsph_and_vorticity(@builtin(global_invocation_id) gid: vec3<u32>) {
    let row = gid.x;
    if (row >= xv_fl.capacity) {
        return;
    }
    let i = xv_sorted[row];
    if (i < xv_fl.range_start || i >= xv_fl.range_start + xv_fl.range_count) {
        return;
    }
    let xi = xv_pos[i].xyz;
    let vi = xv_vel_in[i].xyz;
    let cnt = xv_nl_cnt[row];
    let cap = xv_fl.capacity;
    let fluid_vol = xv_fl.fluid_mass / max(xv_fl.rest_density, 1e-6);

    var xsph_sum = vec3<f32>(0.0);
    var omega = vec3<f32>(0.0);

    for (var k = 0u; k < cnt; k++) {
        let j = xv_nl_idx[k * cap + row];
        let bvol = xv_bvol[j];
        let vol_j = select(fluid_vol, bvol, bvol > 0.0);
        let d = xi - xv_pos[j].xyz;
        let vj = xv_vel_in[j].xyz;
        if (xv_fl.xsph_viscosity > 0.0) {
            let w = poly6_from_r2(dot(d, d), xv_fl.h2, xv_fl.poly6_coeff);
            xsph_sum += (vj - vi) * (w * vol_j);
        }
        if (xv_fl.vorticity_eps > 0.0) {
            let g = spiky_grad(d, xv_fl.h, xv_fl.spiky_grad_coeff);
            omega += cross(vi - vj, g) * vol_j;
        }
    }

    var new_v = vi;
    if (xv_fl.xsph_viscosity > 0.0) {
        new_v += xsph_sum * xv_fl.xsph_viscosity;
    }
    xv_vel_out[i] = vec4<f32>(new_v, 0.0);
    if (xv_fl.vorticity_eps > 0.0) {
        xv_omega[i] = vec4<f32>(omega, length(omega));
    }
}

@compute @workgroup_size(64)
fn copy_vel_out(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local_i = gid.x;
    if (local_i >= xv_fl.range_count) {
        return;
    }
    let i = xv_fl.range_start + local_i;
    // 注意：此处通过绑定把 vel_in / vel_out 反转实现拷贝
    xv_vel_out[i] = xv_vel_in[i];
}

// ---------- Pass 5b: 涡量约束力 η = ∇|ω| 与 ε(N × ω)（Macklin & Müller 2013 eq.16） ----------
@group(0) @binding(0) var<uniform> vc_fl: FluidUniform;
@group(0) @binding(1) var<storage, read> vc_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> vc_vel: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> vc_omega: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> vc_sorted: array<u32>;
@group(0) @binding(5) var<storage, read> vc_nl_idx: array<u32>;
@group(0) @binding(6) var<storage, read> vc_nl_cnt: array<u32>;
@group(0) @binding(7) var<storage, read> vc_bvol: array<f32>;

@compute @workgroup_size(64)
fn apply_vorticity_confinement(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (vc_fl.vorticity_eps <= 0.0) {
        return;
    }
    let row = gid.x;
    if (row >= vc_fl.capacity) {
        return;
    }
    let i = vc_sorted[row];
    if (i < vc_fl.range_start || i >= vc_fl.range_start + vc_fl.range_count) {
        return;
    }
    let xi = vc_pos[i].xyz;
    let om_i = vc_omega[i];
    let om_len_i = om_i.w;
    let cnt = vc_nl_cnt[row];
    let cap = vc_fl.capacity;
    let fluid_vol = vc_fl.fluid_mass / max(vc_fl.rest_density, 1e-6);
    var eta = vec3<f32>(0.0);

    for (var k = 0u; k < cnt; k++) {
        let j = vc_nl_idx[k * cap + row];
        if (vc_bvol[j] > 0.0) {
            continue;
        }
        let g = spiky_grad(xi - vc_pos[j].xyz, vc_fl.h, vc_fl.spiky_grad_coeff);
        eta += g * ((vc_omega[j].w - om_len_i) * fluid_vol);
    }

    let eta_len = length(eta);
    if (eta_len >= 1e-12) {
        let n = eta / eta_len;
        let force = cross(n, om_i.xyz) * vc_fl.vorticity_eps;
        let v = vc_vel[i];
        vc_vel[i] = vec4<f32>(v.xyz + force * vc_fl.dt, v.w);
    }
}
