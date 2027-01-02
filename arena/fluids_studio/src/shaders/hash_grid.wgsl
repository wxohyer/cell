// Morton 空间哈希 + 6-Pass GPU Counting Sort（Blelloch 前缀和）+ 列主序槽位 NeighborList。
// 每个 BindGroup 严格控制在 <= 8 个 storage buffer，保证 WebGPU / Metal 全平台兼容。

const BLOCK_SIZE: u32 = 256u;
const MAX_NEIGHBORS: u32 = 64u;

struct GridParams {
    capacity: u32,
    table_size: u32,
    table_mask: u32,
    num_blocks: u32,
    inv_cell_size: f32,
    radius_sq: f32,
    range_start: u32,
    range_count: u32,
    origin: vec4<f32>,
};

fn expand_bits_10(v_in: u32) -> u32 {
    var v = v_in & 0x3FFu;
    v = (v | (v << 16u)) & 0x030000FFu;
    v = (v | (v << 8u))  & 0x0300F00Fu;
    v = (v | (v << 4u))  & 0x030C30C3u;
    v = (v | (v << 2u))  & 0x09249249u;
    return v;
}

fn morton_hash_cell(cx: i32, cy: i32, cz: i32, mask: u32) -> vec2<u32> {
    let ux = cx + 512;
    let uy = cy + 512;
    let uz = cz + 512;
    if (ux >= 0 && ux < 1024 && uy >= 0 && uy < 1024 && uz >= 0 && uz < 1024) {
        let m = expand_bits_10(u32(ux)) | (expand_bits_10(u32(uy)) << 1u) | (expand_bits_10(u32(uz)) << 2u);
        return vec2<u32>(m & mask, 0u);
    }
    // 超出 ±512 格时回退到 Teschner 2003 质数哈希并置溢出标志。
    let h = (u32(cx) * 73856093u) ^ (u32(cy) * 19349663u) ^ (u32(cz) * 83492791u);
    return vec2<u32>(h & mask, 1u);
}

// ---------- Pass 0 & 1: 清零与直方图 ----------
@group(0) @binding(0) var<uniform> grid: GridParams;
@group(0) @binding(1) var<storage, read> predicted_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> cell_counts: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read_write> particle_cell: array<u32>;
@group(0) @binding(4) var<storage, read_write> particle_rank: array<u32>;
@group(0) @binding(5) var<storage, read_write> overflow_flag: array<atomic<u32>>;

@compute @workgroup_size(64)
fn clear_counts(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i < grid.table_size) {
        atomicStore(&cell_counts[i], 0u);
    }
    if (i == 0u) {
        atomicStore(&overflow_flag[0], 0u);
    }
}

@compute @workgroup_size(64)
fn histogram(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= grid.capacity) {
        return;
    }
    let rel = (predicted_pos[i].xyz - grid.origin.xyz) * grid.inv_cell_size;
    let c = vec3<i32>(floor(rel));
    let hm = morton_hash_cell(c.x, c.y, c.z, grid.table_mask);
    let bucket = hm.x;
    if (hm.y != 0u) {
        atomicStore(&overflow_flag[0], 1u);
    }
    particle_cell[i] = bucket;
    particle_rank[i] = atomicAdd(&cell_counts[bucket], 1u);
}

// ---------- Pass 2 & 3 & 4: Blelloch 分块前缀和 ----------
@group(0) @binding(0) var<uniform> scan_grid: GridParams;
@group(0) @binding(1) var<storage, read> scan_counts: array<u32>;
@group(0) @binding(2) var<storage, read_write> cell_starts: array<u32>;
@group(0) @binding(3) var<storage, read_write> cell_ends: array<u32>;
@group(0) @binding(4) var<storage, read_write> block_sums: array<u32>;

var<workgroup> smem: array<u32, 256>;

@compute @workgroup_size(256)
fn block_scan(
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
) {
    let tid = lid.x;
    let gid = wid.x * BLOCK_SIZE + tid;
    let val = select(0u, scan_counts[gid], gid < scan_grid.table_size);
    smem[tid] = val;
    workgroupBarrier();

    // Up-sweep
    var offset = 1u;
    loop {
        if (offset >= BLOCK_SIZE) { break; }
        let idx = (tid + 1u) * offset * 2u - 1u;
        if (idx < BLOCK_SIZE) {
            smem[idx] += smem[idx - offset];
        }
        offset <<= 1u;
        workgroupBarrier();
    }

    if (tid == 0u) {
        block_sums[wid.x] = smem[BLOCK_SIZE - 1u];
        smem[BLOCK_SIZE - 1u] = 0u;
    }
    workgroupBarrier();

    // Down-sweep
    offset = BLOCK_SIZE >> 1u;
    loop {
        if (offset == 0u) { break; }
        let idx = (tid + 1u) * offset * 2u - 1u;
        if (idx < BLOCK_SIZE) {
            let t = smem[idx - offset];
            smem[idx - offset] = smem[idx];
            smem[idx] += t;
        }
        offset >>= 1u;
        workgroupBarrier();
    }

    if (gid < scan_grid.table_size) {
        cell_starts[gid] = smem[tid];
    }
}

@compute @workgroup_size(256)
fn scan_block_sums(@builtin(local_invocation_id) lid: vec3<u32>) {
    // 支持最多 256 * 256 = 65536 桶的 1-workgroup 扫描；若超过 256 块则分块串行累加（单线程 < 4096 步在 GPU 上极快）。
    let tid = lid.x;
    let n = scan_grid.num_blocks;
    if (n <= BLOCK_SIZE) {
        smem[tid] = select(0u, block_sums[tid], tid < n);
        workgroupBarrier();
        var offset = 1u;
        loop {
            if (offset >= BLOCK_SIZE) { break; }
            let idx = (tid + 1u) * offset * 2u - 1u;
            if (idx < BLOCK_SIZE) {
                smem[idx] += smem[idx - offset];
            }
            offset <<= 1u;
            workgroupBarrier();
        }
        if (tid == 0u) {
            smem[BLOCK_SIZE - 1u] = 0u;
        }
        workgroupBarrier();
        offset = BLOCK_SIZE >> 1u;
        loop {
            if (offset == 0u) { break; }
            let idx = (tid + 1u) * offset * 2u - 1u;
            if (idx < BLOCK_SIZE) {
                let t = smem[idx - offset];
                smem[idx - offset] = smem[idx];
                smem[idx] += t;
            }
            offset >>= 1u;
            workgroupBarrier();
        }
        if (tid < n) {
            block_sums[tid] = smem[tid];
        }
    } else if (tid == 0u) {
        var acc = 0u;
        for (var b = 0u; b < n; b++) {
            let v = block_sums[b];
            block_sums[b] = acc;
            acc += v;
        }
    }
}

@compute @workgroup_size(256)
fn finalize_ranges(
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
) {
    let gid = wid.x * BLOCK_SIZE + lid.x;
    if (gid >= scan_grid.table_size) {
        return;
    }
    let start = cell_starts[gid] + block_sums[wid.x];
    cell_starts[gid] = start;
    cell_ends[gid] = start + scan_counts[gid];
}

// ---------- Pass 5: Scatter 到排序槽位 ----------
@group(0) @binding(0) var<uniform> sc_grid: GridParams;
@group(0) @binding(1) var<storage, read> sc_pred_pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> sc_cell: array<u32>;
@group(0) @binding(3) var<storage, read> sc_rank: array<u32>;
@group(0) @binding(4) var<storage, read> sc_starts: array<u32>;
@group(0) @binding(5) var<storage, read_write> sorted_indices: array<u32>;
@group(0) @binding(6) var<storage, read_write> slot_of: array<u32>;
@group(0) @binding(7) var<storage, read_write> sorted_pred_pos: array<vec4<f32>>;

@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= sc_grid.capacity) {
        return;
    }
    let slot = sc_starts[sc_cell[i]] + sc_rank[i];
    sorted_indices[slot] = i;
    slot_of[i] = slot;
    sorted_pred_pos[slot] = sc_pred_pos[i];
}

// ---------- NeighborList 构建（列主序：k * capacity + row） ----------
@group(0) @binding(0) var<uniform> nl_grid: GridParams;
@group(0) @binding(1) var<storage, read> nl_sorted_indices: array<u32>;
@group(0) @binding(2) var<storage, read> nl_sorted_pos: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> nl_cell_starts: array<u32>;
@group(0) @binding(4) var<storage, read> nl_cell_ends: array<u32>;
@group(0) @binding(5) var<storage, read_write> nl_indices: array<u32>;
@group(0) @binding(6) var<storage, read_write> nl_counts: array<u32>;
@group(0) @binding(7) var<storage, read_write> nl_overflow: array<atomic<u32>>;

@compute @workgroup_size(1)
fn reset_nl_overflow() {
    atomicStore(&nl_overflow[0], 0u);
}

@compute @workgroup_size(64)
fn build_neighbor_list(@builtin(global_invocation_id) gid: vec3<u32>) {
    let row = gid.x;
    if (row >= nl_grid.capacity) {
        return;
    }
    let i = nl_sorted_indices[row];
    if (i < nl_grid.range_start || i >= nl_grid.range_start + nl_grid.range_count) {
        return;
    }
    let xi = nl_sorted_pos[row].xyz;
    let base_cell = vec3<i32>(floor((xi - nl_grid.origin.xyz) * nl_grid.inv_cell_size));
    var count = 0u;
    let cap = nl_grid.capacity;
    let r2 = nl_grid.radius_sq;

    for (var dz = -1; dz <= 1; dz++) {
        for (var dy = -1; dy <= 1; dy++) {
            for (var dx = -1; dx <= 1; dx++) {
                let hm = morton_hash_cell(base_cell.x + dx, base_cell.y + dy, base_cell.z + dz, nl_grid.table_mask);
                let bucket = hm.x;
                let s = nl_cell_starts[bucket];
                let e = nl_cell_ends[bucket];
                for (var cand = s; cand < e; cand++) {
                    let xj = nl_sorted_pos[cand].xyz;
                    let d = xi - xj;
                    if (dot(d, d) < r2) {
                        if (count < MAX_NEIGHBORS) {
                            nl_indices[count * cap + row] = nl_sorted_indices[cand];
                            count += 1u;
                        } else {
                            atomicStore(&nl_overflow[0], 1u);
                        }
                    }
                }
            }
        }
    }
    nl_counts[row] = count;
}
