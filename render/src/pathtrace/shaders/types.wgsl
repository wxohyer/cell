// CPU/GPU ABI is declared in prepare.rs. No floating atomics or storage textures.
struct Triangle {
    positions: array<vec4<f32>,3>, normals: array<vec4<f32>,3>, tangents: array<vec4<f32>,3>,
    uv01: array<vec4<f32>,3>, uv23: array<vec4<f32>,3>, colors: array<vec4<f32>,3>,
}
struct BvhNode { minimum:vec4<f32>, maximum:vec4<f32>, links:vec4<u32> }
struct Instance { world:array<vec4<f32>,3>, inverse:array<vec4<f32>,3>, normal:array<vec4<f32>,3>, header:vec4<u32> }
struct TextureBinding { image:vec4<u32>, transform:vec4<f32>, rotation:vec4<f32>, sampling:vec4<u32> }
const MATERIAL_RECORDS:u32=32u;
struct Material {
    base_color:vec4<f32>, emission:vec4<f32>, factors:vec4<f32>, flags:vec4<u32>, maps:array<TextureBinding,4>,
    extension_factors:vec4<f32>, specular_color:vec4<f32>, specular_maps:array<TextureBinding,2>, coat_factors:vec4<f32>, coat_tint:vec4<f32>
}
struct Light { header:vec4<u32>, p0:vec4<f32>, p1:vec4<f32>, p2:vec4<f32>, emission:vec4<f32> }
// Original semantic fields retain their first 80 bytes. Internal stride is 96.
struct Pixel { sum:vec4<f32>, count:vec4<u32>, catcher:vec4<f32>, albedo:vec4<f32>, normal:vec4<f32>, compensation:vec4<f32> }
// Each scalar round trip uses this invocation's existing Solid integer-atomic
// workgroup slot. Sequential components never share a slot with another lane.
fn pixel_round_observed(value:vec4<f32>)->vec4<f32> {
    let x=solid_round_observed(value.x);let y=solid_round_observed(value.y);
    let z=solid_round_observed(value.z);let w=solid_round_observed(value.w);
    return vec4<f32>(x,y,z,w);
}
// All valid radiance contributions use the same ordered compensated summation.
// Observable f32 stages prevent backend reassociation from cancelling the tail.
// No sample-count cutoff or scene-specific value enters this operation.
fn pixel_accumulate_radiance(pixel:ptr<function,Pixel>,value:vec4<f32>)->bool {
    let previous=(*pixel).sum;
    let adjusted=pixel_round_observed(value-(*pixel).compensation);
    let next=pixel_round_observed(previous+adjusted);
    let raised=pixel_round_observed(next-previous);
    let compensation=pixel_round_observed(raised-adjusted);
    if !all(next>=vec4<f32>(0.0)) || !all(next<vec4<f32>(3.4028234663852886e38))
        || !all(abs(compensation)<vec4<f32>(3.4028234663852886e38)) {return false;}
    (*pixel).sum=next;(*pixel).compensation=compensation;return true;
}
struct Parameters {
    origin:vec4<f32>, right:vec4<f32>, up:vec4<f32>, forward:vec4<f32>,
    image:vec4<u32>, settings:vec4<u32>, misc:vec4<u32>, env:vec4<u32>,
    environment:vec4<f32>, state:vec4<u32>, record_offsets:vec4<u32>,
    grounded_dome:vec4<f32>, grounded_center:vec4<f32>, catcher:vec4<f32>, light_power:vec4<f32>,
    sampling:vec4<u32>,
}

struct VisibilityMaterial { alpha_mode:f32, double_sided:u32 }
