// 布料 XPBD 约束求解器（拉伸、弯曲、长距系绳、空气动力学、邻域速度阻尼与顶点网格更新）

struct ClothUniform {
    offset: u32,
    particle_count: u32,
    dist_count: u32,
    bend_count: u32,
    tether_count: u32,
    tri_count: u32,
    grid_cols: u32,
    grid_rows: u32,
    dt: f32,
    stretch_compliance: f32,
    bend_compliance: f32,
    tether_compliance: f32,
    accum_scale: f32,
    drag_coeff: f32,
    lift_coeff: f32,
    damping: f32,
    wind: vec4<f32>,
};

fn quantize_delta(v: f32, scale: f32) -> i32 {
    return i32(round(clamp(v * scale, -1e9, 1e9)));
}

// --- Pass 1: 拉伸距离约束 ---
struct DistConstraint {
    i: u32,
    j: u32,
    rest_len: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> u: ClothUniform;
@group(0) @binding(1) var<storage, read> dist_list: array<DistConstraint>;
@group(0) @binding(2) var<storage, read> predicted: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> inv_mass: array<f32>;
@group(0) @binding(4) var<storage, read_write> accum_delta: array<atomic<i32>>;

@compute @workgroup_size(64)
fn solve_distance(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = gid.x;
    if (k >= u.dist_count) {
        return;
    }
    let c = dist_list[k];
    let pi = u.offset + c.i;
    let pj = u.offset + c.j;
    let wi = inv_mass[pi];
    let wj = inv_mass[pj];
    let w_sum = wi + wj;
    if (w_sum <= 0.0) {
        return;
    }
    let diff = predicted[pi].xyz - predicted[pj].xyz;
    let len = length(diff);
    if (len < 1e-7) {
        return;
    }
    let err = len - c.rest_len;
    let alpha = u.stretch_compliance / max(u.dt * u.dt, 1e-8);
    let dl = -err / (w_sum + alpha);
    let n = diff / len;
    let relax = 0.35;
    if (wi > 0.0) {
        let d = n * (dl * wi * relax);
        let base = pi * 3u;
        atomicAdd(&accum_delta[base + 0u], quantize_delta(d.x, u.accum_scale));
        atomicAdd(&accum_delta[base + 1u], quantize_delta(d.y, u.accum_scale));
        atomicAdd(&accum_delta[base + 2u], quantize_delta(d.z, u.accum_scale));
    }
    if (wj > 0.0) {
        let d = -n * (dl * wj * relax);
        let base = pj * 3u;
        atomicAdd(&accum_delta[base + 0u], quantize_delta(d.x, u.accum_scale));
        atomicAdd(&accum_delta[base + 1u], quantize_delta(d.y, u.accum_scale));
        atomicAdd(&accum_delta[base + 2u], quantize_delta(d.z, u.accum_scale));
    }
}

// --- Pass 2: 弯曲约束（跨对角二面角/跨越距离近似，数值极稳） ---
struct BendConstraint {
    i0: u32,
    i1: u32,
    i2: u32,
    i3: u32,
    rest_len: f32,
    _p0: f32,
    _p1: f32,
    _p2: f32,
};

@group(0) @binding(0) var<uniform> ub: ClothUniform;
@group(0) @binding(1) var<storage, read> bend_list: array<BendConstraint>;
@group(0) @binding(2) var<storage, read> pred_b: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> inv_mass_b: array<f32>;
@group(0) @binding(4) var<storage, read_write> accum_b: array<atomic<i32>>;

@compute @workgroup_size(64)
fn solve_bending(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = gid.x;
    if (k >= ub.bend_count) {
        return;
    }
    let b = bend_list[k];
    let p2 = ub.offset + b.i2;
    let p3 = ub.offset + b.i3;
    let w2 = inv_mass_b[p2];
    let w3 = inv_mass_b[p3];
    let w_sum = w2 + w3;
    if (w_sum <= 0.0) {
        return;
    }
    let diff = pred_b[p2].xyz - pred_b[p3].xyz;
    let len = length(diff);
    if (len < 1e-7) {
        return;
    }
    let err = len - b.rest_len;
    let alpha = ub.bend_compliance / max(ub.dt * ub.dt, 1e-8);
    let dl = -err / (w_sum + alpha);
    let n = diff / len;
    let relax = 0.25;
    if (w2 > 0.0) {
        let d = n * (dl * w2 * relax);
        let base = p2 * 3u;
        atomicAdd(&accum_b[base + 0u], quantize_delta(d.x, ub.accum_scale));
        atomicAdd(&accum_b[base + 1u], quantize_delta(d.y, ub.accum_scale));
        atomicAdd(&accum_b[base + 2u], quantize_delta(d.z, ub.accum_scale));
    }
    if (w3 > 0.0) {
        let d = -n * (dl * w3 * relax);
        let base = p3 * 3u;
        atomicAdd(&accum_b[base + 0u], quantize_delta(d.x, ub.accum_scale));
        atomicAdd(&accum_b[base + 1u], quantize_delta(d.y, ub.accum_scale));
        atomicAdd(&accum_b[base + 2u], quantize_delta(d.z, ub.accum_scale));
    }
}

// --- Pass 3: 长距系绳约束 (Kim et al. 2012) ---
struct TetherConstraint {
    particle: u32,
    anchor: u32,
    max_dist: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> ut: ClothUniform;
@group(0) @binding(1) var<storage, read> tether_list: array<TetherConstraint>;
@group(0) @binding(2) var<storage, read_write> pred_t: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> inv_mass_t: array<f32>;

@compute @workgroup_size(64)
fn solve_tethers(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = gid.x;
    if (k >= ut.tether_count) {
        return;
    }
    let t = tether_list[k];
    let pi = ut.offset + t.particle;
    let pa = ut.offset + t.anchor;
    let wi = inv_mass_t[pi];
    if (wi <= 0.0) {
        return;
    }
    let p = pred_t[pi].xyz;
    let a = pred_t[pa].xyz;
    let diff = p - a;
    let dist = length(diff);
    if (dist > t.max_dist && dist > 1e-6) {
        let err = dist - t.max_dist;
        let alpha = ut.tether_compliance / max(ut.dt * ut.dt, 1e-8);
        let corr = (err * wi) / (wi + alpha);
        pred_t[pi] = vec4<f32>(p - (diff / dist) * corr, pred_t[pi].w);
    }
}

// --- Pass 4: 空气动力学阻力与升力 (Keckeisen et al. 2004) ---
@group(0) @binding(0) var<uniform> ua: ClothUniform;
@group(0) @binding(1) var<storage, read> triangles: array<vec4<u32>>;
@group(0) @binding(2) var<storage, read> pred_a: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> vel_a: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> inv_mass_a: array<f32>;
@group(0) @binding(5) var<storage, read_write> accum_a: array<atomic<i32>>;

@compute @workgroup_size(64)
fn apply_aero(@builtin(global_invocation_id) gid: vec3<u32>) {
    let k = gid.x;
    if (k >= ua.tri_count) {
        return;
    }
    let tri = triangles[k];
    let p0 = ua.offset + tri.x;
    let p1 = ua.offset + tri.y;
    let p2 = ua.offset + tri.z;

    let x0 = pred_a[p0].xyz;
    let x1 = pred_a[p1].xyz;
    let x2 = pred_a[p2].xyz;
    let cr = cross(x1 - x0, x2 - x0);
    let area2 = length(cr);
    if (area2 < 1e-8) {
        return;
    }
    let area = 0.5 * area2;
    let n = cr / area2;
    let v_tri = (vel_a[p0].xyz + vel_a[p1].xyz + vel_a[p2].xyz) * (1.0 / 3.0);
    let v_rel = ua.wind.xyz - v_tri;
    let speed = length(v_rel);
    if (speed < 1e-5) {
        return;
    }
    let vn = dot(v_rel, n);
    let vn_c = clamp(vn, -6.0, 6.0);
    let spd_c = min(speed, 6.0);
    let drag_f = n * (ua.drag_coeff * area * vn_c * abs(vn_c));
    let lift_dir = cross(cross(v_rel, n), v_rel);
    let lift_len = length(lift_dir);
    var lift_f = vec3<f32>(0.0);
    if (lift_len > 1e-6) {
        lift_f = (lift_dir / lift_len) * (ua.lift_coeff * area * spd_c * abs(vn_c));
    }
    var impulse_dx = (drag_f + lift_f) * (ua.dt * ua.dt / 3.0);
    let max_dx = 0.015;
    let w0 = inv_mass_a[p0];
    let w1 = inv_mass_a[p1];
    let w2 = inv_mass_a[p2];
    if (w0 > 0.0) {
        var d = impulse_dx * w0;
        let l = length(d);
        if (l > max_dx) { d = d * (max_dx / l); }
        let base = p0 * 3u;
        atomicAdd(&accum_a[base + 0u], quantize_delta(d.x, ua.accum_scale));
        atomicAdd(&accum_a[base + 1u], quantize_delta(d.y, ua.accum_scale));
        atomicAdd(&accum_a[base + 2u], quantize_delta(d.z, ua.accum_scale));
    }
    if (w1 > 0.0) {
        var d = impulse_dx * w1;
        let l = length(d);
        if (l > max_dx) { d = d * (max_dx / l); }
        let base = p1 * 3u;
        atomicAdd(&accum_a[base + 0u], quantize_delta(d.x, ua.accum_scale));
        atomicAdd(&accum_a[base + 1u], quantize_delta(d.y, ua.accum_scale));
        atomicAdd(&accum_a[base + 2u], quantize_delta(d.z, ua.accum_scale));
    }
    if (w2 > 0.0) {
        var d = impulse_dx * w2;
        let l = length(d);
        if (l > max_dx) { d = d * (max_dx / l); }
        let base = p2 * 3u;
        atomicAdd(&accum_a[base + 0u], quantize_delta(d.x, ua.accum_scale));
        atomicAdd(&accum_a[base + 1u], quantize_delta(d.y, ua.accum_scale));
        atomicAdd(&accum_a[base + 2u], quantize_delta(d.z, ua.accum_scale));
    }
}

// --- Pass 5: 邻域速度平滑阻尼 ---
@group(0) @binding(0) var<uniform> ud: ClothUniform;
@group(0) @binding(1) var<storage, read> vel_in: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> inv_mass_d: array<f32>;
@group(0) @binding(3) var<storage, read_write> vel_out: array<vec4<f32>>;

@compute @workgroup_size(64)
fn damp_velocity(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local = gid.x;
    if (local >= ud.particle_count) {
        return;
    }
    let p = ud.offset + local;
    let v = vel_in[p];
    if (inv_mass_d[p] <= 0.0 || ud.damping <= 0.0) {
        vel_out[p] = v;
        return;
    }
    let cols = ud.grid_cols;
    let rows = ud.grid_rows;
    let ix = local % cols;
    let iy = local / cols;
    var sum = vec3<f32>(0.0);
    var cnt = 0.0;
    if (ix > 0u)        { sum += vel_in[p - 1u].xyz; cnt += 1.0; }
    if (ix + 1u < cols) { sum += vel_in[p + 1u].xyz; cnt += 1.0; }
    if (iy > 0u)        { sum += vel_in[p - cols].xyz; cnt += 1.0; }
    if (iy + 1u < rows) { sum += vel_in[p + cols].xyz; cnt += 1.0; }
    let mean = sum / max(cnt, 1.0);
    vel_out[p] = vec4<f32>(mix(v.xyz, mean, ud.damping), v.w);
}

@compute @workgroup_size(64)
fn copy_damped_vel(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local = gid.x;
    if (local >= ud.particle_count) {
        return;
    }
    let p = ud.offset + local;
    vel_out[p] = vel_in[p];
}

// --- Pass 6: 零拷贝更新布料渲染顶点缓冲（仅渲染端微平滑消除尖角锯齿 + 8 邻域平滑法线，不改变物理位置） ---
struct MeshVertexGpu {
    px: f32, py: f32, pz: f32,
    nx: f32, ny: f32, nz: f32,
};

@group(0) @binding(0) var<uniform> um: ClothUniform;
@group(0) @binding(1) var<storage, read> pos_m: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> verts_m: array<MeshVertexGpu>;

fn sample_cloth_p(ix: u32, iy: u32) -> vec3<f32> {
    return pos_m[um.offset + iy * um.grid_cols + ix].xyz;
}

@compute @workgroup_size(64)
fn update_cloth_mesh(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local = gid.x;
    if (local >= um.particle_count) {
        return;
    }
    let cols = um.grid_cols;
    let rows = um.grid_rows;
    let ix = local % cols;
    let iy = local / cols;
    let p = pos_m[um.offset + local].xyz;

    let lx = select(ix, ix - 1u, ix > 0u);
    let rx = select(ix, ix + 1u, ix + 1u < cols);
    let dy_i = select(iy, iy - 1u, iy > 0u);
    let uy_i = select(iy, iy + 1u, iy + 1u < rows);

    let p_l = sample_cloth_p(lx, iy);
    let p_r = sample_cloth_p(rx, iy);
    let p_d = sample_cloth_p(ix, dy_i);
    let p_u = sample_cloth_p(ix, uy_i);
    let p_ld = sample_cloth_p(lx, dy_i);
    let p_rd = sample_cloth_p(rx, dy_i);
    let p_lu = sample_cloth_p(lx, uy_i);
    let p_ru = sample_cloth_p(rx, uy_i);

    // 渲染端 8 邻域加权拉普拉斯平滑：消除尖锐三角形锯齿与耳尖刺突，同时保留真实垂褶起伏
    let is_interior = (ix > 0u && ix + 1u < cols && iy > 0u && iy + 1u < rows);
    var p_out = p;
    if (is_interior) {
        let avg8 = (p_l + p_r + p_d + p_u) * 0.175 + (p_ld + p_rd + p_lu + p_ru) * 0.075;
        p_out = mix(p, avg8, 0.58);
    } else if (ix > 0u && ix + 1u < cols) {
        // 上下边缘仅沿切线平滑
        p_out = mix(p, (p_l + p_r) * 0.5, 0.35);
    } else if (iy > 0u && iy + 1u < rows) {
        // 左右边缘仅沿切线平滑
        p_out = mix(p, (p_d + p_u) * 0.5, 0.35);
    }

    // 8 邻域各向同性平滑法线（彻底消除斜向折痕锯齿）
    let tx = (p_r - p_l) * 0.5 + (p_ru - p_lu + p_rd - p_ld) * 0.25;
    let ty = (p_u - p_d) * 0.5 + (p_ru - p_rd + p_lu - p_ld) * 0.25;
    let n = normalize(cross(tx, ty) + vec3<f32>(0.0, 1e-5, 0.0));
    verts_m[local] = MeshVertexGpu(p_out.x, p_out.y, p_out.z, n.x, n.y, n.z);
}
