// Extended8 reuses identical typed wire records from the canonical PreparedScene.
@group(0) @binding(0) var<uniform> p:Parameters;
@group(0) @binding(1) var<storage,read> triangles:array<Triangle>;
@group(0) @binding(2) var<storage,read> scene_nodes:array<BvhNode>;
@group(0) @binding(3) var<storage,read> scene_instances:array<Instance>;
@group(0) @binding(4) var<storage,read> scene_materials:array<Material>;
@group(0) @binding(5) var<storage,read> scene_lights:array<Light>;
@group(0) @binding(6) var<storage,read> texels:array<vec4<f32>>;
@group(0) @binding(7) var<storage,read> energy_coefficients:array<vec4<f32>>;
@group(0) @binding(8) var<storage,read_write> pixels:array<Pixel>;
fn load_node(index:u32)->BvhNode { return scene_nodes[index]; }
fn load_instance(index:u32)->Instance { return scene_instances[index]; }
fn load_material(index:u32)->Material { return scene_materials[index]; }
fn load_light(index:u32)->Light { return scene_lights[index]; }
fn bsdf_table_texel(index:u32)->vec4<f32> { return energy_coefficients[index]; }

fn load_visibility_material(index:u32)->VisibilityMaterial {
    return VisibilityMaterial(scene_materials[index].factors.w,scene_materials[index].flags.x);
}
