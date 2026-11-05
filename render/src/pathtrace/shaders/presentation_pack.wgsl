// Pixel96 remains the sole accumulation/readback ABI, including guides and Kahan state.
struct Pixel { sum: vec4<f32>, count: vec4<u32>, catcher: vec4<f32>, albedo: vec4<f32>, normal: vec4<f32>, compensation: vec4<f32> }
// Reuse the last admitted trace uniform; publication creates no unbudgeted upload.
struct Parameters {
    origin: vec4<f32>, right: vec4<f32>, up: vec4<f32>, forward: vec4<f32>,
    image: vec4<u32>, settings: vec4<u32>, misc: vec4<u32>, env: vec4<u32>,
    environment: vec4<f32>, state: vec4<u32>, record_offsets: vec4<u32>,
    grounded_dome: vec4<f32>, grounded_center: vec4<f32>, catcher: vec4<f32>, light_power: vec4<f32>,
    sampling: vec4<u32>,
}
@group(0) @binding(0) var<uniform> params: Parameters;
@group(0) @binding(1) var<storage, read> accumulation: array<Pixel>;
@group(0) @binding(2) var<storage, read_write> presentation: array<PresentationPixel>;

@compute @workgroup_size(64)
fn pack_main(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let local_index = id.y * groups.x * 64u + id.x;
    // sampling.w 低位保留原标志，高位给出当前累积页的全局起点。
    let index = (params.sampling.w >> 1u) + local_index;
    if local_index >= arrayLength(&accumulation) || index >= params.image.x * params.image.y { return; }
    let pixel = accumulation[local_index];
    var packed = PresentationPixel(vec4<f32>(0.0), vec4<f32>(0.0));
    if pixel.count.x > 0u && pixel.count.y == params.state.x {
        packed.mean = pixel.sum / f32(pixel.count.x);
        packed.catcher = vec4<f32>(pixel.catcher.xyz / f32(pixel.count.x), 0.0);
    }
    presentation[index] = packed;
}
