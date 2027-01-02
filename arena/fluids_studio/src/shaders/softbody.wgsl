// 软体求解器（全局 + 局部形状匹配、极分解、粒子间接触、Akinci 动态边界体积）

struct SoftbodyUniform {
    num_bodies: u32,
    capacity: u32,
    span_start: u32,
    span_count: u32,
    dt: f32,
    particle_radius: f32,
    h: f32,
    poly6_coeff: f32,
    local_mode: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

struct BodyMeta {
    start: u32,
    count: u32,
    surface_count: u32,
    _pad: u32,
    compliance: f32,
    _p0: f32,
    _p1: f32,
    _p2: f32,
};

// --- Pass 1: 逐体全局质心 + 极分解旋转 ---
@group(0) @binding(0) var<uniform> u: SoftbodyUniform;
@group(0) @binding(1) var<storage, read> bodies: array<BodyMeta>;
@group(0) @binding(2) var<storage, read> predicted: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> rest_offsets: array<vec4<f32>>; // xyz=q_i, w=compliance
@group(0) @binding(4) var<storage, read> weights: array<f32>;
@group(0) @binding(5) var<storage, read_write> body_centers: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> body_rotations: array<vec4<f32>>; // 3 rows per body

fn quat_to_mat3(q: vec4<f32>) -> mat3x3<f32> {
    let x = q.x; let y = q.y; let z = q.z; let w = q.w;
    return mat3x3<f32>(
        vec3<f32>(1.0 - 2.0*(y*y + z*z), 2.0*(x*y + w*z),       2.0*(x*z - w*y)),
        vec3<f32>(2.0*(x*y - w*z),       1.0 - 2.0*(x*x + z*z), 2.0*(y*z + w*x)),
        vec3<f32>(2.0*(x*z + w*y),       2.0*(y*z - w*x),       1.0 - 2.0*(x*x + y*y)),
    );
}

// Müller et al. 2016 迭代四元数极分解：从 3x3 协方差矩阵 A 提取最优旋转 R。
fn extract_rotation(a: mat3x3<f32>, q_init: vec4<f32>, iters: u32) -> vec4<f32> {
    var q = normalize(q_init);
    for (var k = 0u; k < iters; k++) {
        let r = quat_to_mat3(q);
        let omega_num = cross(r[0], a[0]) + cross(r[1], a[1]) + cross(r[2], a[2]);
        let omega_den = abs(dot(r[0], a[0]) + dot(r[1], a[1]) + dot(r[2], a[2])) + 1e-6;
        let omega = omega_num / omega_den;
        let w_len = length(omega);
        if (w_len < 1e-6) {
            break;
        }
        // 钳制单步旋转角避免奇异翻转产生 180° 尖峰炸飞软体
        let step_angle = min(w_len, 1.0);
        let half_w = 0.5 * step_angle;
        let dq = vec4<f32>((omega / w_len) * sin(half_w), cos(half_w));
        // q = dq * q
        let nq = vec4<f32>(
            dq.w * q.x + dq.x * q.w + dq.y * q.z - dq.z * q.y,
            dq.w * q.y - dq.x * q.z + dq.y * q.w + dq.z * q.x,
            dq.w * q.z + dq.x * q.y - dq.y * q.x + dq.z * q.w,
            dq.w * q.w - dq.x * q.x - dq.y * q.y - dq.z * q.z,
        );
        q = normalize(nq);
    }
    return q;
}

@compute @workgroup_size(64)
fn solve_body_frames(@builtin(global_invocation_id) gid: vec3<u32>) {
    let b = gid.x;
    if (b >= u.num_bodies) {
        return;
    }
    let body_meta = bodies[b];
    var com = vec3<f32>(0.0);
    var w_sum = 0.0;
    for (var k = 0u; k < body_meta.count; k++) {
        let idx = body_meta.start + k;
        let w = weights[idx];
        com += predicted[idx].xyz * w;
        w_sum += w;
    }
    com /= max(w_sum, 1e-6);
    body_centers[b] = vec4<f32>(com, 1.0);

    // 协方差矩阵 A = sum_i w_i * (p_i - com) * q_i^T (列主序)
    var c0 = vec3<f32>(0.0);
    var c1 = vec3<f32>(0.0);
    var c2 = vec3<f32>(0.0);
    for (var k = 0u; k < body_meta.count; k++) {
        let idx = body_meta.start + k;
        let w = weights[idx];
        let dp = predicted[idx].xyz - com;
        let q = rest_offsets[idx].xyz;
        c0 += dp * (w * q.x);
        c1 += dp * (w * q.y);
        c2 += dp * (w * q.z);
    }
    let a = mat3x3<f32>(c0, c1, c2);
    let q_rot = extract_rotation(a, vec4<f32>(0.0, 0.0, 0.0, 1.0), 12u);
    let r = quat_to_mat3(q_rot);
    // 存为 3 个行向量（与参考实现 bodyRotations 布局一致）
    body_rotations[b * 3u + 0u] = vec4<f32>(r[0].x, r[1].x, r[2].x, q_rot.x);
    body_rotations[b * 3u + 1u] = vec4<f32>(r[0].y, r[1].y, r[2].y, q_rot.y);
    body_rotations[b * 3u + 2u] = vec4<f32>(r[0].z, r[1].z, r[2].z, q_rot.z);
}

// --- Pass 2: 全局形状匹配位置投影 ---
@group(0) @binding(0) var<uniform> ug: SoftbodyUniform;
@group(0) @binding(1) var<storage, read> particle_body: array<u32>;
@group(0) @binding(2) var<storage, read_write> pred_g: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> rest_g: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> inv_mass_g: array<f32>;
@group(0) @binding(5) var<storage, read> centers_g: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read> rots_g: array<vec4<f32>>;

@compute @workgroup_size(64)
fn apply_global_match(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local = gid.x;
    if (local >= ug.span_count) {
        return;
    }
    let idx = ug.span_start + local;
    let w = inv_mass_g[idx];
    if (w <= 0.0) {
        return;
    }
    let b = particle_body[idx];
    if (b == 0xffffffffu) {
        return;
    }
    let com = centers_g[b].xyz;
    let r0 = rots_g[b * 3u + 0u].xyz;
    let r1 = rots_g[b * 3u + 1u].xyz;
    let r2 = rots_g[b * 3u + 2u].xyz;
    let q = rest_g[idx].xyz;
    let compliance = rest_g[idx].w;
    let goal = com + vec3<f32>(dot(r0, q), dot(r1, q), dot(r2, q));
    let alpha_tilde = compliance / max(ug.dt * ug.dt, 1e-8);
    let stiffness = w / (w + alpha_tilde);
    let cur = pred_g[idx].xyz;
    pred_g[idx] = vec4<f32>(cur + (goal - cur) * stiffness, pred_g[idx].w);
}

// --- Pass 3: 局部形状匹配（Müller & Chentanez 2011） ---
@group(0) @binding(0) var<uniform> ul: SoftbodyUniform;
@group(0) @binding(1) var<storage, read> pred_in: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> rest_l: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> inv_mass_l: array<f32>;
@group(0) @binding(4) var<storage, read> nbr_offsets: array<u32>;
@group(0) @binding(5) var<storage, read> nbr_indices: array<u32>;
@group(0) @binding(6) var<storage, read_write> pred_out: array<vec4<f32>>;

@compute @workgroup_size(64)
fn solve_local_match(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local = gid.x;
    if (local >= ul.span_count) {
        return;
    }
    let i = ul.span_start + local;
    let w = inv_mass_l[i];
    if (w <= 0.0) {
        pred_out[i] = pred_in[i];
        return;
    }
    let start_k = nbr_offsets[i];
    let to = nbr_offsets[i + 1u];
    let deg = to - start_k;
    if (deg <= 1u) {
        pred_out[i] = pred_in[i];
        return;
    }

    var com_cur = vec3<f32>(0.0);
    var com_rest = vec3<f32>(0.0);
    for (var k = start_k; k < to; k++) {
        let j = nbr_indices[k];
        com_cur += pred_in[j].xyz;
        com_rest += rest_l[j].xyz;
    }
    let inv_deg = 1.0 / f32(deg);
    com_cur *= inv_deg;
    com_rest *= inv_deg;

    var c0 = vec3<f32>(0.0);
    var c1 = vec3<f32>(0.0);
    var c2 = vec3<f32>(0.0);
    for (var k = start_k; k < to; k++) {
        let j = nbr_indices[k];
        let dp = pred_in[j].xyz - com_cur;
        let dq = rest_l[j].xyz - com_rest;
        c0 += dp * dq.x;
        c1 += dp * dq.y;
        c2 += dp * dq.z;
    }
    let reg = (ul.particle_radius * ul.particle_radius) * 0.2;
    c0.x += reg;
    c1.y += reg;
    c2.z += reg;
    let q_rot = extract_rotation(mat3x3<f32>(c0, c1, c2), vec4<f32>(0.0, 0.0, 0.0, 1.0), 8u);
    let r = quat_to_mat3(q_rot);
    let qi = rest_l[i].xyz - com_rest;
    let goal = com_cur + r * qi;

    let compliance = rest_l[i].w;
    let alpha_tilde = compliance / max(ul.dt * ul.dt, 1e-8);
    let stiffness = w / (w + alpha_tilde);
    let cur = pred_in[i].xyz;
    var dx = (goal - cur) * (stiffness * 0.65);
    let max_step = max(ul.particle_radius * 0.75, 0.012);
    let dx_len = length(dx);
    if (dx_len > max_step) {
        dx = dx * (max_step / dx_len);
    }
    pred_out[i] = vec4<f32>(cur + dx, pred_in[i].w);
}

@compute @workgroup_size(64)
fn copy_local_out(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local = gid.x;
    if (local >= ul.span_count) {
        return;
    }
    let i = ul.span_start + local;
    pred_out[i] = pred_in[i];
}

// --- Pass 4: 粒子间固-固接触碰撞（跨碰撞组或自碰撞） ---
@group(0) @binding(0) var<uniform> uc: SoftbodyUniform;
@group(0) @binding(1) var<storage, read> pred_c: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> inv_mass_c: array<f32>;
@group(0) @binding(3) var<storage, read> cgroup: array<u32>;
@group(0) @binding(4) var<storage, read> sorted_idx: array<u32>;
@group(0) @binding(5) var<storage, read> nbr_list: array<u32>;
@group(0) @binding(6) var<storage, read> nbr_cnt: array<u32>;
@group(0) @binding(7) var<storage, read_write> delta_c: array<vec4<f32>>;

@compute @workgroup_size(64)
fn solve_particle_contacts(@builtin(global_invocation_id) gid: vec3<u32>) {
    let slot = gid.x;
    if (slot >= uc.capacity) {
        return;
    }
    let pi = sorted_idx[slot];
    if (pi < uc.span_start || pi >= uc.span_start + uc.span_count) {
        return;
    }
    let wi = inv_mass_c[pi];
    if (wi <= 0.0) {
        delta_c[pi] = vec4<f32>(0.0);
        return;
    }
    let gi = cgroup[pi];
    let xi = pred_c[pi].xyz;
    let min_dist = 2.0 * uc.particle_radius;
    let n_cnt = nbr_cnt[slot];
    var corr = vec3<f32>(0.0);
    var hits = 0.0;

    for (var k = 0u; k < n_cnt; k++) {
        // nbr_list 已直接存放粒子 ID（hash_grid.wgsl: nl_indices = nl_sorted_indices[cand]）
        let pj = nbr_list[k * uc.capacity + slot];
        if (pj == pi || pj < uc.span_start || pj >= uc.span_start + uc.span_count) {
            continue;
        }
        let gj = cgroup[pj];
        if (gi != 0u && gi == gj) {
            continue;
        }
        let wj = inv_mass_c[pj];
        let w_sum = wi + wj;
        if (w_sum <= 0.0) {
            continue;
        }
        let diff = xi - pred_c[pj].xyz;
        let d2 = dot(diff, diff);
        if (d2 < min_dist * min_dist && d2 > 1e-10) {
            let d = sqrt(d2);
            let push = (min_dist - d) * (wi / w_sum);
            corr += (diff / d) * push;
            hits += 1.0;
        }
    }
    if (hits > 0.0) {
        delta_c[pi] = vec4<f32>(corr / max(hits, 1.0) * 0.85, 0.0);
    } else {
        delta_c[pi] = vec4<f32>(0.0);
    }
}

@group(0) @binding(0) var<uniform> uac: SoftbodyUniform;
@group(0) @binding(1) var<storage, read_write> pred_ac: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> delta_ac: array<vec4<f32>>;

@compute @workgroup_size(64)
fn apply_contact_delta(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local = gid.x;
    if (local >= uac.span_count) {
        return;
    }
    let idx = uac.span_start + local;
    pred_ac[idx] = vec4<f32>(pred_ac[idx].xyz + delta_ac[idx].xyz, pred_ac[idx].w);
}

// --- Pass 5: Akinci 2012 动态边界体积 V_b = 1 / sum_k W(x_b - x_k) ---
@group(0) @binding(0) var<uniform> ub: SoftbodyUniform;
@group(0) @binding(1) var<storage, read> pred_b: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> sorted_b: array<u32>;
@group(0) @binding(3) var<storage, read> nbr_list_b: array<u32>;
@group(0) @binding(4) var<storage, read> nbr_cnt_b: array<u32>;
@group(0) @binding(5) var<storage, read> is_boundary: array<u32>;
@group(0) @binding(6) var<storage, read_write> boundary_vol: array<f32>;

@compute @workgroup_size(64)
fn compute_boundary_volume(@builtin(global_invocation_id) gid: vec3<u32>) {
    let slot = gid.x;
    if (slot >= ub.capacity) {
        return;
    }
    let pi = sorted_b[slot];
    if (is_boundary[pi] == 0u) {
        boundary_vol[pi] = 0.0;
        return;
    }
    let xi = pred_b[pi].xyz;
    let h2 = ub.h * ub.h;
    var w_sum = ub.poly6_coeff * h2 * h2 * h2; // self（下方循环跳过 pj == pi，避免溢出或重复计入）
    let n_cnt = nbr_cnt_b[slot];
    for (var k = 0u; k < n_cnt; k++) {
        // nbr_list_b 已直接存放粒子 ID，避免对 sorted_b 双重解引用
        let pj = nbr_list_b[k * ub.capacity + slot];
        if (pj == pi || is_boundary[pj] == 0u) {
            continue;
        }
        let d = xi - pred_b[pj].xyz;
        let r2 = dot(d, d);
        if (r2 < h2) {
            let diff = h2 - r2;
            w_sum += ub.poly6_coeff * diff * diff * diff;
        }
    }
    boundary_vol[pi] = 1.0 / max(w_sum, 1e-6);
}
