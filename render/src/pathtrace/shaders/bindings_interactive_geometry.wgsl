// Mesh triangle and BLAS records are resident in one device-local storage arena.
// Leaf triangles address 18-record slots. A high bit marks arena node addresses.
// TLAS links keep canonical preparation indices for directly uploading refits.
@group(0) @binding(0) var<uniform> p:Parameters;
@group(0) @binding(1) var<storage,read> mesh_arena:array<vec4<u32>>;
@group(0) @binding(2) var<storage,read> records:array<vec4<u32>>;
@group(0) @binding(3) var<storage,read> texels:array<vec4<f32>>;
@group(0) @binding(4) var<storage,read_write> pixels:array<Pixel>;
fn load_node(index:u32)->BvhNode {
    if index >= 0x80000000u {
        let offset = index & 0x7fffffffu;
        return BvhNode(bitcast<vec4<f32>>(mesh_arena[offset]),bitcast<vec4<f32>>(mesh_arena[offset+1u]),mesh_arena[offset+2u]);
    }
    let offset=(index-p.misc.y)*3u;
    return BvhNode(bitcast<vec4<f32>>(records[offset]),bitcast<vec4<f32>>(records[offset+1u]),records[offset+2u]);
}
fn mesh_triangle_stream(offset:u32)->array<vec4<f32>,3> {
    return array<vec4<f32>,3>(bitcast<vec4<f32>>(mesh_arena[offset]),bitcast<vec4<f32>>(mesh_arena[offset+1u]),bitcast<vec4<f32>>(mesh_arena[offset+2u]));
}
fn load_triangle(index:u32)->Triangle {
    let offset=index*18u;
    return Triangle(mesh_triangle_stream(offset),mesh_triangle_stream(offset+3u),mesh_triangle_stream(offset+6u),
        mesh_triangle_stream(offset+9u),mesh_triangle_stream(offset+12u),mesh_triangle_stream(offset+15u));
}
