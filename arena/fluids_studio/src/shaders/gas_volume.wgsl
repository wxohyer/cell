// 3D 体积烟雾体素化、分离式高斯模糊、单次散射自阴影与体积光线步进渲染

struct GasVolUniform {
    nx: u32,
    ny: u32,
    nz: u32,
    tracer_capacity: u32,
    min_bounds: vec4<f32>, // xyz = min, w = lifetime
    extent: vec4<f32>,     // xyz = extent, w = density_mul
    light_dir: vec4<f32>,  // xyz = normalized light dir, w = extinction
    color_lit: vec4<f32>,
    color_shadow: vec4<f32>,
    edge_fade: vec4<f32>,  // x = sides, y = bottom, z = top, w = steps
};

// 严格对齐 gpu/camera.rs::CameraUniform 布局（否则 camera_pos / viewport 读到错误矩阵行导致全部 discard！）
struct CameraUniform {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    viewport: vec4<f32>,
};

fn voxel_idx(x: u32, y: u32, z: u32, nx: u32, ny: u32) -> u32 {
    return (z * ny + y) * nx + x;
}

// --- Compute 1: clear & splat ---
@group(0) @binding(0) var<uniform> u: GasVolUniform;
@group(0) @binding(1) var<storage, read> smoke_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> smoke_age: array<f32>;
@group(0) @binding(3) var<storage, read> smoke_alive: array<u32>;
@group(0) @binding(4) var<storage, read_write> ticks: array<atomic<u32>>;

@compute @workgroup_size(64)
fn clear_ticks(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx < u.nx * u.ny * u.nz) {
        atomicStore(&ticks[idx], 0u);
    }
}

@compute @workgroup_size(64)
fn splat_tracers(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= u.tracer_capacity || smoke_alive[i] == 0u) {
        return;
    }
    let scale = vec3<f32>(f32(u.nx - 1u), f32(u.ny - 1u), f32(u.nz - 1u));
    let p = (smoke_pos[i].xyz - u.min_bounds.xyz) / u.extent.xyz * scale;
    if (any(p < vec3<f32>(1.0)) || any(p >= scale - vec3<f32>(1.0))) {
        return;
    }
    let base = vec3<u32>(floor(p));
    let f = fract(p);
    let grain = fract(sin(f32(i) * 12.9898) * 43758.5453) * 1.2 + 0.4;
    let fade = max(1.0 - smoke_age[i] / max(u.min_bounds.w, 1e-4), 0.0) * grain;

    for (var dz = 0u; dz < 2u; dz++) {
        let wz = select(1.0 - f.z, f.z, dz == 1u);
        for (var dy = 0u; dy < 2u; dy++) {
            let wy = select(1.0 - f.y, f.y, dy == 1u);
            for (var dx = 0u; dx < 2u; dx++) {
                let wx = select(1.0 - f.x, f.x, dx == 1u);
                let w = wx * wy * wz * fade;
                let idx = voxel_idx(base.x + dx, base.y + dy, base.z + dz, u.nx, u.ny);
                atomicAdd(&ticks[idx], u32(w * 65536.0));
            }
        }
    }
}

// --- Compute 2: separable 7-tap Gaussian blur (X from ticks, Y, Z) ---
@group(0) @binding(0) var<uniform> ub: GasVolUniform;
@group(0) @binding(1) var<storage, read> ticks_ro: array<u32>;
@group(0) @binding(2) var<storage, read> blur_in: array<f32>;
@group(0) @binding(3) var<storage, read_write> blur_out: array<f32>;

const GAUSS_W = array<f32, 7>(0.006, 0.0606, 0.2417, 0.3829, 0.2417, 0.0606, 0.006);

@compute @workgroup_size(64)
fn blur_x_from_ticks(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    let total = ub.nx * ub.ny * ub.nz;
    if (idx >= total) { return; }
    let x = i32(idx % ub.nx);
    let y = (idx / ub.nx) % ub.ny;
    let z = idx / (ub.nx * ub.ny);
    var sum = 0.0;
    for (var k = -3; k <= 3; k++) {
        let nx = u32(clamp(x + k, 0, i32(ub.nx) - 1));
        sum += (f32(ticks_ro[voxel_idx(nx, y, z, ub.nx, ub.ny)]) / 65536.0) * GAUSS_W[k + 3];
    }
    blur_out[idx] = sum;
}

@compute @workgroup_size(64)
fn blur_y(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    let total = ub.nx * ub.ny * ub.nz;
    if (idx >= total) { return; }
    let x = idx % ub.nx;
    let y = i32((idx / ub.nx) % ub.ny);
    let z = idx / (ub.nx * ub.ny);
    var sum = 0.0;
    for (var k = -3; k <= 3; k++) {
        let ny = u32(clamp(y + k, 0, i32(ub.ny) - 1));
        sum += blur_in[voxel_idx(x, ny, z, ub.nx, ub.ny)] * GAUSS_W[k + 3];
    }
    blur_out[idx] = sum;
}

@compute @workgroup_size(64)
fn blur_z(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    let total = ub.nx * ub.ny * ub.nz;
    if (idx >= total) { return; }
    let x = idx % ub.nx;
    let y = (idx / ub.nx) % ub.ny;
    let z = i32(idx / (ub.nx * ub.ny));
    var sum = 0.0;
    for (var k = -3; k <= 3; k++) {
        let nz = u32(clamp(z + k, 0, i32(ub.nz) - 1));
        sum += blur_in[voxel_idx(x, y, nz, ub.nx, ub.ny)] * GAUSS_W[k + 3];
    }
    blur_out[idx] = sum;
}

// --- Compute 3: lighting & pack into 3D rgba16float texture ---
@group(0) @binding(0) var<uniform> ul: GasVolUniform;
@group(0) @binding(1) var<storage, read> density_buf: array<f32>;
@group(0) @binding(2) var vol_tex: texture_storage_3d<rgba16float, write>;

fn ramp(d: f32, w: f32) -> f32 {
    if (w <= 0.0) { return 1.0; }
    return smoothstep(0.0, w, d);
}

fn sample_density_world(world: vec3<f32>) -> f32 {
    let unit = (world - ul.min_bounds.xyz) / ul.extent.xyz;
    if (any(unit < vec3<f32>(0.0)) || any(unit > vec3<f32>(1.0))) {
        return 0.0;
    }
    let edge = min(unit, vec3<f32>(1.0) - unit);
    let fade = ramp(min(edge.x, edge.z), ul.edge_fade.x)
             * ramp(unit.y, ul.edge_fade.y)
             * ramp(1.0 - unit.y, ul.edge_fade.z);
    let scale = vec3<f32>(f32(ul.nx - 1u), f32(ul.ny - 1u), f32(ul.nz - 1u));
    let p = clamp(unit * scale, vec3<f32>(0.0), scale - vec3<f32>(1e-3));
    let base = vec3<u32>(floor(p));
    let f = fract(p);
    let x1 = min(base.x + 1u, ul.nx - 1u);
    let y1 = min(base.y + 1u, ul.ny - 1u);
    let z1 = min(base.z + 1u, ul.nz - 1u);
    let c000 = density_buf[voxel_idx(base.x, base.y, base.z, ul.nx, ul.ny)];
    let c100 = density_buf[voxel_idx(x1, base.y, base.z, ul.nx, ul.ny)];
    let c010 = density_buf[voxel_idx(base.x, y1, base.z, ul.nx, ul.ny)];
    let c110 = density_buf[voxel_idx(x1, y1, base.z, ul.nx, ul.ny)];
    let c001 = density_buf[voxel_idx(base.x, base.y, z1, ul.nx, ul.ny)];
    let c101 = density_buf[voxel_idx(x1, base.y, z1, ul.nx, ul.ny)];
    let c011 = density_buf[voxel_idx(base.x, y1, z1, ul.nx, ul.ny)];
    let c111 = density_buf[voxel_idx(x1, y1, z1, ul.nx, ul.ny)];
    let c0 = mix(mix(c000, c100, f.x), mix(c010, c110, f.x), f.y);
    let c1 = mix(mix(c001, c101, f.x), mix(c011, c111, f.x), f.y);
    return mix(c0, c1, f.z) * ul.light_dir.w * ul.extent.w * fade;
}

@compute @workgroup_size(64)
fn bake_lighting(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    let total = ul.nx * ul.ny * ul.nz;
    if (idx >= total) { return; }
    let x = idx % ul.nx;
    let y = (idx / ul.nx) % ul.ny;
    let z = idx / (ul.nx * ul.ny);
    let uvw = (vec3<f32>(f32(x), f32(y), f32(z)) + vec3<f32>(0.5)) / vec3<f32>(f32(ul.nx), f32(ul.ny), f32(ul.nz));
    let world = ul.min_bounds.xyz + uvw * ul.extent.xyz;
    let d = sample_density_world(world);
    let sun = normalize(ul.light_dir.xyz);
    let taps = array<f32, 6>(0.03, 0.07, 0.13, 0.22, 0.36, 0.58);
    var shadow = 0.0;
    var prev = 0.0;
    for (var k = 0; k < 6; k++) {
        let dist = taps[k];
        shadow += sample_density_world(world + sun * dist) * (dist - prev);
        prev = dist;
    }
    let light = exp(-shadow * 2.5) * 0.7 + exp(-shadow * 0.35) * 0.3;
    textureStore(vol_tex, vec3<i32>(i32(x), i32(y), i32(z)), vec4<f32>(d, light, 0.0, 1.0));
}

// --- Render: 体积光线步进 ---
@group(0) @binding(0) var<uniform> cam: CameraUniform;
@group(0) @binding(1) var<uniform> ur: GasVolUniform;
@group(0) @binding(2) var vol_tex_ro: texture_3d<f32>;
@group(0) @binding(3) var vol_sampler: sampler;
@group(0) @binding(4) var scene_depth: texture_depth_2d;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
};

const BOX_POS = array<vec3<f32>, 8>(
    vec3<f32>(0.0, 0.0, 0.0), vec3<f32>(1.0, 0.0, 0.0),
    vec3<f32>(1.0, 1.0, 0.0), vec3<f32>(0.0, 1.0, 0.0),
    vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 1.0),
    vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(0.0, 1.0, 1.0),
);
// 外向逆时针绕序（配合 cull_mode = Front 仅渲染盒背面，确保相机在盒内或盒外都正确光步进）
const BOX_IDX = array<u32, 36>(
    // -Z
    0u, 2u, 1u, 0u, 3u, 2u,
    // +Z
    4u, 5u, 6u, 4u, 6u, 7u,
    // -X
    0u, 7u, 3u, 0u, 4u, 7u,
    // +X
    1u, 2u, 6u, 1u, 6u, 5u,
    // +Y
    3u, 7u, 6u, 3u, 6u, 2u,
    // -Y
    0u, 1u, 5u, 0u, 5u, 4u,
);

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let unit = BOX_POS[BOX_IDX[vid]];
    let world = ur.min_bounds.xyz + unit * ur.extent.xyz;
    var out: VsOut;
    out.clip_pos = cam.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let ro = cam.camera_pos.xyz;
    let rd = normalize(in.world_pos - ro);
    let inv_rd = 1.0 / select(rd, vec3<f32>(1e-6), abs(rd) < vec3<f32>(1e-6));
    let t0 = (ur.min_bounds.xyz - ro) * inv_rd;
    let t1 = (ur.min_bounds.xyz + ur.extent.xyz - ro) * inv_rd;
    let tmin = min(t0, t1);
    let tmax = max(t0, t1);
    let t_start = max(max(tmin.x, tmin.y), max(tmin.z, 0.0));
    var t_end = min(min(tmax.x, tmax.y), tmax.z);

    // 与场景不透明深度裁剪
    let pix = vec2<i32>(in.clip_pos.xy);
    let depth = textureLoad(scene_depth, pix, 0);
    if (depth < 0.9999) {
        let uv = in.clip_pos.xy / cam.viewport.xy;
        let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
        let wp = cam.inv_view_proj * ndc;
        let opaque_dist = length(wp.xyz / wp.w - ro);
        t_end = min(t_end, opaque_dist);
    }
    if (t_end <= t_start) {
        discard;
    }

    let steps = max(u32(ur.edge_fade.w), 8u);
    let dt = (t_end - t_start) / f32(steps);
    let jitter = fract(sin(dot(in.clip_pos.xy, vec2<f32>(12.9898, 78.233))) * 43758.5453);
    var t = t_start + dt * jitter;
    var transmittance = 1.0;
    var radiance = vec3<f32>(0.0);

    for (var s = 0u; s < steps; s++) {
        let p = ro + rd * t;
        let uvw = (p - ur.min_bounds.xyz) / ur.extent.xyz;
        let field = textureSampleLevel(vol_tex_ro, vol_sampler, uvw, 0.0);
        let density = field.r;
        if (density > 0.005) {
            let shade = mix(ur.color_shadow.rgb, ur.color_lit.rgb, field.g);
            let alpha = 1.0 - exp(-density * dt);
            radiance += shade * alpha * transmittance;
            transmittance *= (1.0 - alpha);
            if (transmittance < 0.015) {
                break;
            }
        }
        t += dt;
    }
    let out_alpha = 1.0 - transmittance;
    if (out_alpha < 0.002) {
        discard;
    }
    return vec4<f32>(radiance / max(out_alpha, 1e-4), out_alpha);
}
