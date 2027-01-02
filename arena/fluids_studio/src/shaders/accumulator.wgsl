// 定点原子 vec3 累加器（复位、应用并清零）。

struct AccumUniform {
    count: u32,
    start: u32,
    inv_scale: f32,
    apply_scale: f32,
    headroom: f32,
    reset_overflow: u32,
    _pad0: u32,
    _pad1: u32,
};

@group(0) @binding(0) var<uniform> params: AccumUniform;
@group(0) @binding(1) var<storage, read_write> delta: array<atomic<i32>>;
@group(0) @binding(2) var<storage, read_write> overflow_flag: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read_write> dst_buf: array<vec4<f32>>;

@compute @workgroup_size(64)
fn reset(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= params.count * 3u) {
        return;
    }
    atomicStore(&delta[i], 0);
    if (params.reset_overflow != 0u && i == 0u) {
        atomicStore(&overflow_flag[0], 0u);
    }
}

@compute @workgroup_size(64)
fn apply(@builtin(global_invocation_id) gid: vec3<u32>) {
    let local_i = gid.x;
    if (local_i >= params.count) {
        return;
    }
    let p = params.start + local_i;
    let base = p * 3u;
    let tx = f32(atomicLoad(&delta[base]));
    let ty = f32(atomicLoad(&delta[base + 1u]));
    let tz = f32(atomicLoad(&delta[base + 2u]));
    let max_mag = max(abs(tx), max(abs(ty), abs(tz)));
    if (max_mag >= params.headroom) {
        atomicMax(&overflow_flag[0], 1u);
    }
    let change = vec3<f32>(tx, ty, tz) * (params.inv_scale * params.apply_scale);
    let cur = dst_buf[p];
    dst_buf[p] = vec4<f32>(cur.xyz + change, cur.w);

    atomicStore(&delta[base], 0);
    atomicStore(&delta[base + 1u], 0);
    atomicStore(&delta[base + 2u], 0);
}
