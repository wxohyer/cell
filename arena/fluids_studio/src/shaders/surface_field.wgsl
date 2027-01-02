// Zhu & Bridson (2005) 3D 稀疏表面场构建（对应 src/fluids/render/SurfaceField.ts）
// 1. 三线性定点原子 Splat + 3 采样速度拉伸 + 8^3 Brick 标记
// 2. ±1 Brick 扩张
// 3. 3 趟可分离 1D 高斯模糊（含质心重映射 + 顺手清零）
// 4. 输出 rgba16float 3D 纹理（R=phi, G=volume_fraction, B=wall_proximity）

const FIXED: f32 = 65536.0;
const FIELD_BAND: f32 = 6.0;

struct FieldUniform {
    dims: vec4<u32>,          // nx, ny, nz, total_voxels
    bricks: vec4<u32>,        // bx, by, bz, total_bricks
    range: vec4<u32>,         // fluid_start, fluid_count, blur_taps, collider_count
    origin_voxel: vec4<f32>,  // grid_origin.xyz, voxel_size
    params: vec4<f32>,        // x=surface_radius_voxels, y=sigma_voxels, z=stretch_dt, w=max_stretch
    meniscus: vec4<f32>,      // x=meniscus_height_m, y=meniscus_width_m, z=vol_scale, w=0
    container_min: vec4<f32>, // xyz=container_min, w=container_enabled
    container_max: vec4<f32>, // xyz=container_max, w=closed_top
};

struct PrimitiveCollider {
    kind_and_pad: vec4<u32>, // x = kind (0=Plane, 1=Sphere, 2=OBB, 3=Capsule)
    p0: vec4<f32>,
    p1: vec4<f32>,
    quat: vec4<f32>,
    vel_and_fric: vec4<f32>,
    ang_vel: vec4<f32>,
};

fn quat_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn collider_sdf(p: vec3<f32>, c: PrimitiveCollider) -> f32 {
    let kind = c.kind_and_pad.x;
    if (kind == 0u) {
        return dot(c.p0.xyz, p) - c.p0.w;
    } else if (kind == 1u) {
        return length(p - c.p0.xyz) - c.p0.w;
    } else if (kind == 2u) {
        let q_inv = vec4<f32>(-c.quat.xyz, c.quat.w);
        let local = quat_rotate(q_inv, p - c.p0.xyz);
        let q = abs(local) - c.p1.xyz;
        return length(max(q, vec3<f32>(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
    } else if (kind == 3u) {
        let a = c.p0.xyz;
        let b = c.p1.xyz;
        let ab = b - a;
        let t = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-8), 0.0, 1.0);
        return length(p - (a + ab * t)) - c.p0.w;
    }
    return 1e3;
}

fn v_idx(x: u32, y: u32, z: u32, d: vec3<u32>) -> u32 {
    return (z * d.y + y) * d.x + x;
}

fn b_idx(bx: u32, by: u32, bz: u32, b: vec3<u32>) -> u32 {
    return (bz * b.y + by) * b.x + bx;
}

// ---------- Pass 1: Trilinear Atomic Splat ----------
@group(0) @binding(0) var<uniform> fu: FieldUniform;
@group(0) @binding(1) var<storage, read> positions: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> velocities: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> sum_m: array<atomic<i32>>;
@group(0) @binding(4) var<storage, read_write> sum_x: array<atomic<i32>>;
@group(0) @binding(5) var<storage, read_write> sum_y: array<atomic<i32>>;
@group(0) @binding(6) var<storage, read_write> sum_z: array<atomic<i32>>;
@group(0) @binding(7) var<storage, read_write> marked_bricks: array<atomic<u32>>;

fn splat_sample(world_p: vec3<f32>, weight: f32) {
    let voxel = fu.origin_voxel.w;
    let g = (world_p - fu.origin_voxel.xyz) / voxel - vec3<f32>(0.5);
    let base = vec3<i32>(floor(g));
    let f = g - vec3<f32>(base);
    let dims = fu.dims.xyz;
    let bricks = fu.bricks.xyz;

    for (var dz = 0; dz <= 1; dz++) {
        let wz = select(1.0 - f.z, f.z, dz == 1);
        let iz = base.z + dz;
        if (iz < 0 || iz >= i32(dims.z)) { continue; }
        for (var dy = 0; dy <= 1; dy++) {
            let wy = select(1.0 - f.y, f.y, dy == 1);
            let iy = base.y + dy;
            if (iy < 0 || iy >= i32(dims.y)) { continue; }
            for (var dx = 0; dx <= 1; dx++) {
                let wx = select(1.0 - f.x, f.x, dx == 1);
                let ix = base.x + dx;
                if (ix < 0 || ix >= i32(dims.x)) { continue; }
                let w = weight * wx * wy * wz;
                if (w <= 1e-5) { continue; }
                let idx = v_idx(u32(ix), u32(iy), u32(iz), dims);
                let off = g - vec3<f32>(f32(ix), f32(iy), f32(iz));
                atomicAdd(&sum_m[idx], i32(round(w * FIXED)));
                atomicAdd(&sum_x[idx], i32(round(w * off.x * FIXED)));
                atomicAdd(&sum_y[idx], i32(round(w * off.y * FIXED)));
                atomicAdd(&sum_z[idx], i32(round(w * off.z * FIXED)));

                let b = b_idx(u32(ix) >> 3u, u32(iy) >> 3u, u32(iz) >> 3u, bricks);
                atomicStore(&marked_bricks[b], 1u);
            }
        }
    }
}

@compute @workgroup_size(64)
fn splat(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local_i = gid.x;
    if (local_i >= fu.range.y) {
        return;
    }
    let i = fu.range.x + local_i;
    let p = positions[i].xyz;
    let v = velocities[i].xyz;
    let stretch_dt = fu.params.z;
    if (stretch_dt > 0.0) {
        var trail = v * stretch_dt;
        let len = length(trail);
        if (len > fu.params.w) {
            trail = trail * (fu.params.w / len);
        }
        if (len > fu.origin_voxel.w * 0.6) {
            splat_sample(p, 0.5);
            splat_sample(p - trail * 0.5, 0.3);
            splat_sample(p - trail, 0.2);
            return;
        }
    }
    splat_sample(p, 1.0);
}

// ---------- Pass 2: Brick 扩张（±1 砖块） ----------
@group(0) @binding(0) var<uniform> ex_fu: FieldUniform;
@group(0) @binding(1) var<storage, read> ex_marked: array<u32>;
@group(0) @binding(2) var<storage, read_write> active_bricks: array<u32>;

@compute @workgroup_size(64)
fn expand_bricks(@builtin(global_invocation_id) gid: vec3<u32>) {
    let id = gid.x;
    if (id >= ex_fu.bricks.w) {
        return;
    }
    let b = ex_fu.bricks.xyz;
    let bx = i32(id % b.x);
    let by = i32((id / b.x) % b.y);
    let bz = i32(id / (b.x * b.y));
    var any_set = 0u;
    for (var dz = -1; dz <= 1; dz++) {
        let nz = bz + dz;
        if (nz < 0 || nz >= i32(b.z)) { continue; }
        for (var dy = -1; dy <= 1; dy++) {
            let ny = by + dy;
            if (ny < 0 || ny >= i32(b.y)) { continue; }
            for (var dx = -1; dx <= 1; dx++) {
                let nx = bx + dx;
                if (nx < 0 || nx >= i32(b.x)) { continue; }
                if (ex_marked[b_idx(u32(nx), u32(ny), u32(nz), b)] != 0u) {
                    any_set = 1u;
                }
            }
        }
    }
    active_bricks[id] = any_set;
}

// ---------- Pass 3a: Blur X（从 4 个定点缓冲读取，顺手清零 marked_bricks） ----------
@group(0) @binding(0) var<uniform> bx_fu: FieldUniform;
@group(0) @binding(1) var<storage, read> bx_sum_m: array<i32>;
@group(0) @binding(2) var<storage, read> bx_sum_x: array<i32>;
@group(0) @binding(3) var<storage, read> bx_sum_y: array<i32>;
@group(0) @binding(4) var<storage, read> bx_sum_z: array<i32>;
@group(0) @binding(5) var<storage, read> bx_active: array<u32>;
@group(0) @binding(6) var<storage, read_write> bx_marked: array<u32>;
@group(0) @binding(7) var<storage, read_write> bx_out: array<vec4<f32>>;

fn gauss_w(k: i32, sigma: f32) -> f32 {
    let fk = f32(k);
    return exp(-0.5 * (fk * fk) / max(sigma * sigma, 1e-4));
}

@compute @workgroup_size(64)
fn blur_x(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx < bx_fu.bricks.w) {
        bx_marked[idx] = 0u;
    }
    if (idx >= bx_fu.dims.w) {
        return;
    }
    let d = bx_fu.dims.xyz;
    let x = idx % d.x;
    let y = (idx / d.x) % d.y;
    let z = idx / (d.x * d.y);
    let b = b_idx(x >> 3u, y >> 3u, z >> 3u, bx_fu.bricks.xyz);
    if (bx_active[b] == 0u) {
        bx_out[idx] = vec4<f32>(0.0);
        return;
    }

    let taps = i32(bx_fu.range.z);
    let sigma = bx_fu.params.y;
    let inv_fixed = 1.0 / FIXED;
    var acc = vec4<f32>(0.0);
    var w_norm = 0.0;

    for (var k = -taps; k <= taps; k++) {
        let sx = clamp(i32(x) + k, 0, i32(d.x) - 1);
        let w = gauss_w(k, sigma);
        w_norm += w;
        let sidx = v_idx(u32(sx), y, z, d);
        let m = f32(bx_sum_m[sidx]) * inv_fixed;
        if (m != 0.0) {
            let ox = f32(bx_sum_x[sidx]) * inv_fixed + m * f32(sx - i32(x));
            let oy = f32(bx_sum_y[sidx]) * inv_fixed;
            let oz = f32(bx_sum_z[sidx]) * inv_fixed;
            acc += vec4<f32>(m, ox, oy, oz) * w;
        }
    }
    bx_out[idx] = acc / max(w_norm, 1e-6);
}

// ---------- Pass 3b: Blur Y（顺手清零 4 个定点原子缓冲） ----------
@group(0) @binding(0) var<uniform> by_fu: FieldUniform;
@group(0) @binding(1) var<storage, read> by_in: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> by_active: array<u32>;
@group(0) @binding(3) var<storage, read_write> by_out: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> clr_m: array<i32>;
@group(0) @binding(5) var<storage, read_write> clr_x: array<i32>;
@group(0) @binding(6) var<storage, read_write> clr_y: array<i32>;
@group(0) @binding(7) var<storage, read_write> clr_z: array<i32>;

@compute @workgroup_size(64)
fn blur_y(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= by_fu.dims.w) {
        return;
    }
    // 顺手清零上一帧的 splat 原子缓冲
    clr_m[idx] = 0;
    clr_x[idx] = 0;
    clr_y[idx] = 0;
    clr_z[idx] = 0;

    let d = by_fu.dims.xyz;
    let x = idx % d.x;
    let y = (idx / d.x) % d.y;
    let z = idx / (d.x * d.y);
    let b = b_idx(x >> 3u, y >> 3u, z >> 3u, by_fu.bricks.xyz);
    if (by_active[b] == 0u) {
        by_out[idx] = vec4<f32>(0.0);
        return;
    }

    let taps = i32(by_fu.range.z);
    let sigma = by_fu.params.y;
    var acc = vec4<f32>(0.0);
    var w_norm = 0.0;

    for (var k = -taps; k <= taps; k++) {
        let sy = clamp(i32(y) + k, 0, i32(d.y) - 1);
        let w = gauss_w(k, sigma);
        w_norm += w;
        let s = by_in[v_idx(x, u32(sy), z, d)];
        if (s.x != 0.0) {
            let shifted = vec4<f32>(s.x, s.y, s.z + s.x * f32(sy - i32(y)), s.w);
            acc += shifted * w;
        }
    }
    by_out[idx] = acc / max(w_norm, 1e-6);
}

// ---------- Pass 3c & 4: Blur Z + 全碰撞体/隔板弯月面 + 实体雕刻 + 写入 3D HalfFloat 纹理 ----------
// 本 pass 共 3 个 storage buffer + 1 个 storage texture，严守 max_storage_buffers_per_shader_stage <= 8
@group(0) @binding(0) var<uniform> bz_fu: FieldUniform;
@group(0) @binding(1) var<storage, read> bz_in: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> bz_active: array<u32>;
@group(0) @binding(3) var field_tex: texture_storage_3d<rgba16float, write>;
@group(0) @binding(4) var<storage, read> bz_colliders: array<PrimitiveCollider>;

@compute @workgroup_size(64)
fn blur_z_and_finalize(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= bz_fu.dims.w) {
        return;
    }
    let d = bz_fu.dims.xyz;
    let x = idx % d.x;
    let y = (idx / d.x) % d.y;
    let z = idx / (d.x * d.y);
    let coord = vec3<i32>(i32(x), i32(y), i32(z));
    let b = b_idx(x >> 3u, y >> 3u, z >> 3u, bz_fu.bricks.xyz);

    if (bz_active[b] == 0u) {
        textureStore(field_tex, coord, vec4<f32>(FIELD_BAND, 0.0, 0.0, 1.0));
        return;
    }

    let taps = i32(bz_fu.range.z);
    let sigma = bz_fu.params.y;
    var acc = vec4<f32>(0.0);
    var w_norm = 0.0;

    for (var k = -taps; k <= taps; k++) {
        let sz = clamp(i32(z) + k, 0, i32(d.z) - 1);
        let w = gauss_w(k, sigma);
        w_norm += w;
        let s = bz_in[v_idx(x, y, u32(sz), d)];
        if (s.x != 0.0) {
            let shifted = vec4<f32>(s.x, s.y, s.z, s.w + s.x * f32(sz - i32(z)));
            acc += shifted * w;
        }
    }
    acc = acc / max(w_norm, 1e-6);

    var phi = FIELD_BAND;
    if (acc.x > 1e-5) {
        let mean_off = acc.yzw / acc.x;
        phi = min(length(mean_off) - bz_fu.params.x, FIELD_BAND);
    }

    // 计算到所有容器壁 + 全部图元碰撞体（6 面外墙 + 4 条旋转隔板等）的最小有符号距离 nearest (m)
    let voxel = bz_fu.origin_voxel.w;
    let wp = bz_fu.origin_voxel.xyz + (vec3<f32>(f32(x), f32(y), f32(z)) + vec3<f32>(0.5)) * voxel;
    var nearest = 1e3;
    if (bz_fu.container_min.w > 0.5) {
        let d_min = wp - bz_fu.container_min.xyz;
        let d_max = bz_fu.container_max.xyz - wp;
        nearest = min(nearest, min(d_min.x, d_max.x));
        nearest = min(nearest, min(d_min.z, d_max.z));
        nearest = min(nearest, d_min.y);
        if (bz_fu.container_max.w > 0.5) {
            nearest = min(nearest, d_max.y);
        }
    }
    let col_count = bz_fu.range.w;
    for (var ci = 0u; ci < col_count; ci++) {
        nearest = min(nearest, collider_sdf(wp, bz_colliders[ci]));
    }

    let prox = clamp(1.0 - max(nearest, 0.0) / max(bz_fu.meniscus.y, 1e-5), 0.0, 1.0);
    // 弯月面润湿（仅在液面 reach 范围内抬升，干墙上方绝不虚涨）
    let lift = bz_fu.meniscus.x / voxel;
    let reach = clamp(1.0 - phi / max(lift * 1.5, 1e-5), 0.0, 1.0);
    phi -= lift * prox * reach * reach;
    // 实体雕刻：彻底消除液体穿模隔板与箱壁
    if (nearest < 1e2) {
        phi = max(phi, -nearest / voxel);
    }
    phi = clamp(phi, -FIELD_BAND, FIELD_BAND);

    let vol_frac = clamp(acc.x * bz_fu.meniscus.z, 0.0, 4.0);
    textureStore(field_tex, coord, vec4<f32>(phi, vol_frac, prox, 1.0));
}
