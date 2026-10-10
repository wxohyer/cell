@group(0) @binding(0) var<uniform> p:Parameters;
@group(0) @binding(1) var<storage,read> triangles:array<Triangle>;
@group(0) @binding(2) var<storage,read> records:array<vec4<u32>>;
@group(0) @binding(3) var<storage,read> texels:array<vec4<f32>>;
@group(0) @binding(4) var<storage,read_write> pixels:array<Pixel>;
// Four-storage-buffer ABI for the formal Host's downlevel device. CPU prepare packs
// exact 16-byte records; field offsets remain explicit and audited against prepare.rs.
fn load_node(index:u32)->BvhNode {
    let offset=p.record_offsets.x+index*3u;
    return BvhNode(bitcast<vec4<f32>>(records[offset]),bitcast<vec4<f32>>(records[offset+1u]),records[offset+2u]);
}
fn load_instance(index:u32)->Instance {
    let offset=p.record_offsets.y+index*10u;var value:Instance;
    for(var i=0u;i<3u;i++) {
        value.world[i]=bitcast<vec4<f32>>(records[offset+i]);
        value.inverse[i]=bitcast<vec4<f32>>(records[offset+3u+i]);
        value.normal[i]=bitcast<vec4<f32>>(records[offset+6u+i]);
    }
    value.header=records[offset+9u];return value;
}
fn load_material(index:u32)->Material {
    let offset=p.record_offsets.z+index*MATERIAL_RECORDS;var value:Material;
    value.base_color=bitcast<vec4<f32>>(records[offset]);
    value.emission=bitcast<vec4<f32>>(records[offset+1u]);
    value.factors=bitcast<vec4<f32>>(records[offset+2u]);
    value.flags=records[offset+3u];
    // Keep each aggregate slot explicit. The two mutable-array fill loops in
    // the 30-record material reproduced a zero base-color binding in Metal;
    // the actual-device byte/sampling/Job regression covers this access path.
    value.maps[0u]=TextureBinding(records[offset+4u],bitcast<vec4<f32>>(records[offset+5u]),bitcast<vec4<f32>>(records[offset+6u]),records[offset+7u]);
    value.maps[1u]=TextureBinding(records[offset+8u],bitcast<vec4<f32>>(records[offset+9u]),bitcast<vec4<f32>>(records[offset+10u]),records[offset+11u]);
    value.maps[2u]=TextureBinding(records[offset+12u],bitcast<vec4<f32>>(records[offset+13u]),bitcast<vec4<f32>>(records[offset+14u]),records[offset+15u]);
    value.maps[3u]=TextureBinding(records[offset+16u],bitcast<vec4<f32>>(records[offset+17u]),bitcast<vec4<f32>>(records[offset+18u]),records[offset+19u]);
    value.extension_factors=bitcast<vec4<f32>>(records[offset+20u]);
    value.specular_color=bitcast<vec4<f32>>(records[offset+21u]);
    value.specular_maps[0u]=TextureBinding(records[offset+22u],bitcast<vec4<f32>>(records[offset+23u]),bitcast<vec4<f32>>(records[offset+24u]),records[offset+25u]);
    value.specular_maps[1u]=TextureBinding(records[offset+26u],bitcast<vec4<f32>>(records[offset+27u]),bitcast<vec4<f32>>(records[offset+28u]),records[offset+29u]);
    value.coat_factors=bitcast<vec4<f32>>(records[offset+30u]);
    value.coat_tint=bitcast<vec4<f32>>(records[offset+31u]);
    return value;
}
fn load_light(index:u32)->Light {
    let offset=p.record_offsets.w+index*5u;
    return Light(records[offset],bitcast<vec4<f32>>(records[offset+1u]),bitcast<vec4<f32>>(records[offset+2u]),bitcast<vec4<f32>>(records[offset+3u]),bitcast<vec4<f32>>(records[offset+4u]));
}

fn bsdf_table_texel(index:u32)->vec4<f32> { return texels[index]; }

fn load_visibility_material(index:u32)->VisibilityMaterial {
    // Only the factors/flags records are needed until an alpha-tested hit is found.
    let offset=p.record_offsets.z+index*MATERIAL_RECORDS;
    return VisibilityMaterial(bitcast<vec4<f32>>(records[offset+2u]).w,records[offset+3u].x);
}
