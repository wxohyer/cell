// Coordinates in bricks, shared by all scalar grid divisors.
struct SmokeRegion {
    origin: vec3i, count: i32,
    extent: vec3i, shift: i32,
    slot: vec4i,
}
@group(0) @binding(0) var<uniform> region: SmokeRegion;
@group(0) @binding(1) var density: texture_3d<f32>;
@group(0) @binding(2) var pages: texture_2d<f32>;
@group(0) @binding(3) var boxes: texture_2d<f32>;
@group(0) @binding(4) var linearSampler: sampler;
@group(0) @binding(5) var atlas: texture_storage_3d<r16float,write>;

@compute @workgroup_size(4,4,4)
fn packSmoke(@builtin(global_invocation_id) gid: vec3u) {
    let edge = textureDimensions(atlas).x;
    let p = vec3f(region.origin) + (vec3f(gid) + 0.5) / f32(edge) * vec3f(region.extent);
    let brick = vec3i(floor(p));
    var value = 0.;
    for (var i = 0; i < region.count; i++) {
        let box = fireProBox(boxes, u32(i));
        if all(brick >= box.origin) && all(brick < box.origin + box.size) {
            let shift = u32(region.shift);
            value = fireProField(density, linearSampler, pages, box, shift, p * f32(1u << shift)).x;
            break;
        }
    }
    let dst = vec3i(gid) + vec3i(0,0,region.slot.x * i32(edge));
    textureStore(atlas, dst, vec4f(max(0.,value)));
}
