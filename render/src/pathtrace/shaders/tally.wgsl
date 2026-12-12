// GPU utility kernels for fast 0 ms target resets and chunked CPU snapshot packing.

struct UtilityParams {
    // x: width, y: height, z: layer_count, w: flags (bit 0 = has_guides, bit 1 = has_catcher)
    dims: vec4<u32>,
    // x: pixel_offset, y: pixel_count, z: epoch, w: pad
    chunk: vec4<u32>,
}

@group(0) @binding(0) var<uniform> util_params: UtilityParams;
@group(0) @binding(1) var util_output_target: texture_storage_2d_array<r32float, read_write>;
@group(0) @binding(2) var util_sample_count: texture_storage_2d<r32uint, read_write>;
@group(0) @binding(3) var<storage, read_write> snapshot_out: array<u32>;

@compute @workgroup_size(8, 8, 1)
fn clear_targets(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= util_params.dims.x || gid.y >= util_params.dims.y {
        return;
    }
    let ipixel = vec2<i32>(i32(gid.x), i32(gid.y));
    textureStore(util_sample_count, ipixel, vec4<u32>(0u, 0u, 0u, 0u));
    let layers = util_params.dims.z;
    for (var layer = 0u; layer < layers; layer = layer + 1u) {
        textureStore(util_output_target, ipixel, i32(layer), vec4<f32>(0.0, 0.0, 0.0, 0.0));
    }
}

// The mapped chunk matches the CPU vectors. Use scalar words to avoid
// vec3 array padding. Plane offsets always use the current (possibly short) chunk.
fn pack_rgb(base: u32, rgb: vec3<f32>) {
    snapshot_out[base] = bitcast<u32>(rgb.x);
    snapshot_out[base + 1u] = bitcast<u32>(rgb.y);
    snapshot_out[base + 2u] = bitcast<u32>(rgb.z);
}

@compute @workgroup_size(64, 1, 1)
fn pack_snapshot_chunk(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= util_params.chunk.y {
        return;
    }
    let width = util_params.dims.x;
    let height = util_params.dims.y;
    let linear_idx = util_params.chunk.x + gid.x;
    if linear_idx >= width * height {
        return;
    }
    let ipixel = vec2<i32>(i32(linear_idx % width), i32(linear_idx / width));

    let r = textureLoad(util_output_target, ipixel, 0).x;
    let g = textureLoad(util_output_target, ipixel, 1).x;
    let b = textureLoad(util_output_target, ipixel, 2).x;
    let a = clamp(textureLoad(util_output_target, ipixel, 3).x, 0.0, 1.0);
    let spp = textureLoad(util_sample_count, ipixel).r & SAMPLE_COUNT_MASK;

    let has_guides = (util_params.dims.w & 1u) != 0u;
    let has_catcher = (util_params.dims.w & 2u) != 0u;

    let n = util_params.chunk.y;
    pack_rgb(4u * gid.x, max(vec3<f32>(r, g, b), vec3<f32>(0.0)));
    snapshot_out[4u * gid.x + 3u] = bitcast<u32>(a);
    snapshot_out[4u * n + gid.x] = spp;

    if has_guides {
        let alb = clamp(
            vec3<f32>(
                textureLoad(util_output_target, ipixel, 4).x,
                textureLoad(util_output_target, ipixel, 5).x,
                textureLoad(util_output_target, ipixel, 6).x,
            ),
            vec3<f32>(0.0),
            vec3<f32>(a),
        );
        let nrm = clamp(
            vec3<f32>(
                textureLoad(util_output_target, ipixel, 7).x,
                textureLoad(util_output_target, ipixel, 8).x,
                textureLoad(util_output_target, ipixel, 9).x,
            ),
            vec3<f32>(-a),
            vec3<f32>(a),
        );
        pack_rgb(5u * n + 3u * gid.x, alb);
        pack_rgb(8u * n + 3u * gid.x, nrm);
    }

    if has_catcher {
        let cu = max(textureLoad(util_output_target, ipixel, 10).x, 0.0);
        let cb = clamp(textureLoad(util_output_target, ipixel, 11).x, 0.0, cu);
        let cc = clamp(textureLoad(util_output_target, ipixel, 12).x, 0.0, max(1.0 - a, 0.0));
        pack_rgb(11u * n + 3u * gid.x, vec3<f32>(cu, cb, cc));
    }
}
