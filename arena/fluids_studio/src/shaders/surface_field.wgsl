// Zhu & Bridson (2005) 3D 稀疏表面场构建（对应 src/fluids/render/SurfaceField.ts）
// 1. 三线性定点原子 Splat + 3 采样速度拉伸 + 8^3 Brick 标记
// 2. ±1 Brick 扩张
// 3. 3 趟可分离 1D 高斯模糊（含质心重映射 + 顺手清零）
// 4. 输出 rgba16float 3D 纹理（R=phi, G=volume_fraction, B=wall_proximity）

const FIXED: f32 = 65536.0;
const FIELD_BAND: f32 = 6.0;

struct FieldUniform {
    dims: vec4<u32>,        // nx, ny, nz, total_voxels
    bricks: vec4<u32>,      // bx, by, bz, total_bricks
    range: vec4<u32>,       // fluid_start, fluid_count, blur_taps, _pad
    origin_voxel: vec4<f32>,// min.xyz, voxel_size
    params: vec4<f32>,      // x=surface_radius_voxels, y=sigma_voxels, z=stretch_dt, w=max_stretch
    meniscus: vec4<f32>,    // x=meniscus_height_voxels, y=meniscus_width_voxels, z=inv_mass_ref, w=0
    bounds_max: vec4<f32>,  // container_max.xyz, closed_top
};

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

// ---------- Pass 3c & 4: Blur Z + 写入 3D HalfFloat 纹理 ----------
@group(0) @binding(0) var<uniform> bz_fu: FieldUniform;
@group(0) @binding(1) var<storage, read> bz_in: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> bz_active: array<u32>;
@group(0) @binding(3) var field_tex: texture_storage_3d<rgba16float, write>;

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

    // 计算到容器墙壁的距离（用于弯月面润湿）
    let voxel = bz_fu.origin_voxel.w;
    let wp = bz_fu.origin_voxel.xyz + (vec3<f32>(f32(x), f32(y), f32(z)) + vec3<f32>(0.5)) * voxel;
    let d_min = wp - bz_fu.origin_voxel.xyz;
    let d_max = bz_fu.bounds_max.xyz - wp;
    let wall_dist_x = min(d_min.x, d_max.x);
    let wall_dist_z = min(d_min.z, d_max.z);
    let wall_dist = min(wall_dist_x, wall_dist_z) / voxel;
    let wall_prox = clamp(1.0 - wall_dist / max(bz_fu.meniscus.y, 0.01), 0.0, 1.0);

    if (bz_active[b] == 0u) {
        textureStore(field_tex, coord, vec4<f32>(FIELD_BAND, 0.0, wall_prox, 1.0));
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
    let vol_frac = clamp(acc.x * bz_fu.meniscus.z, 0.0, 1.0);
    if (acc.x > 1e-4) {
        let mean_off = acc.yzw / acc.x;
        let dist_voxels = length(mean_off);
        // 弯月面润湿：靠近容器竖墙时略微放大有效液面半径
        let meniscus_boost = wall_prox * wall_prox * bz_fu.meniscus.x * 0.28;
        phi = clamp(dist_voxels - (bz_fu.params.x + meniscus_boost), -FIELD_BAND, FIELD_BAND);
    }

    textureStore(field_tex, coord, vec4<f32>(phi, vol_frac, wall_prox, 1.0));
}
