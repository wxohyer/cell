// Mesh SDF 碰撞求解器（三线性采样 + 中心差分梯度 + 静/动摩擦）

struct SdfUniform {
    count: u32,
    nx: u32,
    ny: u32,
    nz: u32,
    origin: vec4<f32>,      // xyz = baked_origin, w = scale
    voxel_size: vec4<f32>,  // xyz = voxel_size, w = inv_scale
    position: vec4<f32>,    // xyz = world position, w = reach (particle_radius + thickness)
    rot_row0: vec4<f32>,    // world rotation matrix row 0, w = mu_s
    rot_row1: vec4<f32>,    // world rotation matrix row 1, w = mu_k
    rot_row2: vec4<f32>,    // world rotation matrix row 2, w = dt
};

@group(0) @binding(0) var<uniform> u: SdfUniform;
@group(0) @binding(1) var<storage, read> sdf_grid: array<f32>;
@group(0) @binding(2) var<storage, read> positions: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> predicted: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> velocities: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read> inv_mass: array<f32>;

fn rot_mul(v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        dot(u.rot_row0.xyz, v),
        dot(u.rot_row1.xyz, v),
        dot(u.rot_row2.xyz, v),
    );
}

fn inv_rot_mul(v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        u.rot_row0.x * v.x + u.rot_row1.x * v.y + u.rot_row2.x * v.z,
        u.rot_row0.y * v.x + u.rot_row1.y * v.y + u.rot_row2.y * v.z,
        u.rot_row0.z * v.x + u.rot_row1.z * v.y + u.rot_row2.z * v.z,
    );
}

fn sample_grid(ix: u32, iy: u32, iz: u32) -> f32 {
    let idx = (iz * u.ny + iy) * u.nx + ix;
    return sdf_grid[idx];
}

fn sample_sdf_local(x_local: vec3<f32>) -> f32 {
    let g = (x_local - u.origin.xyz) / u.voxel_size.xyz - vec3<f32>(0.5);
    let max_c = vec3<f32>(f32(u.nx - 1u), f32(u.ny - 1u), f32(u.nz - 1u));
    let gc = clamp(g, vec3<f32>(0.0), max_c - vec3<f32>(1e-4));
    let base = vec3<u32>(floor(gc));
    let f = gc - vec3<f32>(base);
    let x0 = base.x;
    let y0 = base.y;
    let z0 = base.z;
    let x1 = min(x0 + 1u, u.nx - 1u);
    let y1 = min(y0 + 1u, u.ny - 1u);
    let z1 = min(z0 + 1u, u.nz - 1u);

    let c000 = sample_grid(x0, y0, z0);
    let c100 = sample_grid(x1, y0, z0);
    let c010 = sample_grid(x0, y1, z0);
    let c110 = sample_grid(x1, y1, z0);
    let c001 = sample_grid(x0, y0, z1);
    let c101 = sample_grid(x1, y0, z1);
    let c011 = sample_grid(x0, y1, z1);
    let c111 = sample_grid(x1, y1, z1);

    let c00 = mix(c000, c100, f.x);
    let c10 = mix(c010, c110, f.x);
    let c01 = mix(c001, c101, f.x);
    let c11 = mix(c011, c111, f.x);
    let c0 = mix(c00, c10, f.y);
    let c1 = mix(c01, c11, f.y);
    return mix(c0, c1, f.z);
}

@compute @workgroup_size(64)
fn solve_sdf(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= u.count) {
        return;
    }
    if (inv_mass[i] <= 0.0) {
        return;
    }

    let x_world = predicted[i].xyz;
    let x_local = inv_rot_mul(x_world - u.position.xyz) * u.voxel_size.w;

    // 快速包围盒剔除
    let grid_extent = vec3<f32>(f32(u.nx), f32(u.ny), f32(u.nz)) * u.voxel_size.xyz;
    let rel = x_local - u.origin.xyz;
    if (any(rel < vec3<f32>(0.0)) || any(rel > grid_extent)) {
        return;
    }

    let phi_local = sample_sdf_local(x_local);
    let phi = phi_local * u.origin.w;
    let reach = u.position.w;
    if (phi >= reach) {
        return;
    }

    let eps = u.voxel_size.xyz;
    let gx = (sample_sdf_local(x_local + vec3<f32>(eps.x, 0.0, 0.0))
            - sample_sdf_local(x_local - vec3<f32>(eps.x, 0.0, 0.0))) / (2.0 * eps.x);
    let gy = (sample_sdf_local(x_local + vec3<f32>(0.0, eps.y, 0.0))
            - sample_sdf_local(x_local - vec3<f32>(0.0, eps.y, 0.0))) / (2.0 * eps.y);
    let gz = (sample_sdf_local(x_local + vec3<f32>(0.0, 0.0, eps.z))
            - sample_sdf_local(x_local - vec3<f32>(0.0, 0.0, eps.z))) / (2.0 * eps.z);

    let grad_world = rot_mul(vec3<f32>(gx, gy, gz));
    let gl = length(grad_world);
    if (gl < 1e-6) {
        return;
    }
    let n = grad_world / gl;
    let depth = reach - phi;
    var p = x_world + n * depth;

    // 静摩擦（沿切向限制相对位移）
    let mu_s = u.rot_row0.w;
    if (mu_s > 0.0) {
        let disp = p - positions[i].xyz;
        let t_disp = disp - n * dot(disp, n);
        let t_len = length(t_disp);
        if (t_len > 1e-7) {
            let max_slide = min(t_len, mu_s * depth);
            p -= t_disp * (max_slide / t_len);
        }
    }
    predicted[i] = vec4<f32>(p, predicted[i].w);

    // 动摩擦与法向速度反弹抑制
    var v = velocities[i].xyz;
    let vn = dot(v, n);
    if (vn < 0.0) {
        v -= n * vn;
    }
    let mu_k = u.rot_row1.w;
    if (mu_k > 0.0) {
        let vt = v - n * dot(v, n);
        let vt_len = length(vt);
        if (vt_len > 1e-6) {
            let damp = clamp(1.0 - mu_k * 0.25, 0.0, 1.0);
            v = n * dot(v, n) + vt * damp;
        }
    }
    velocities[i] = vec4<f32>(v, velocities[i].w);
}
