// dome-plane-v1: shared camera-visible projection; lighting never calls this.
fn grounded_background_direction(origin: vec3<f32>, direction: vec3<f32>, dome: vec4<f32>, center: vec4<f32>) -> vec3<f32> {
    if dome.w == 0.0 { return direction; }
    let relative = vec3<f32>(origin.x-center.x, (origin.y-dome.z)-dome.x, origin.z-center.y) / dome.y;
    let squared = dot(relative, relative);
    let floor_y = -dome.x/dome.y;
    if squared >= 1.0 || relative.y < floor_y { return direction; }
    let d = normalize(direction);
    let along = dot(relative, d);
    let discriminant = along*along + 1.0 - squared;
    if discriminant <= 0.0 { return direction; }
    var travel = sqrt(discriminant)-along;
    if d.y < -1e-12 {
        let floor_t = (floor_y-relative.y)/d.y;
        if floor_t >= 0.0 && floor_t < travel { travel = floor_t; }
    }
    let hit = relative+travel*d;
    let magnitude = dot(hit, hit);
    if magnitude <= 0.0 { return direction; }
    return hit*inverseSqrt(magnitude);
}
// Certified generated unit-normal means, author-code 1/kappa convention.
// RGB8 radial dead zone is our conservative policy, not part of the paper.
const NORMAL_QUANTIZATION_BOUND:f32=0.0067923563;
fn unit_mean_roughness(roughness:f32,mean_length:f32)->f32 {
    if !(mean_length>NORMAL_QUANTIZATION_BOUND && mean_length<1e25) {return roughness;}
    let l=min(mean_length+NORMAL_QUANTIZATION_BOUND,1.0);
    let numerator=max(0.0,1.0-l*l);
    if numerator==0.0 {return roughness;}
    let denominator=l*(3.0-l*l);
    let alpha=roughness*roughness;let alpha_squared=alpha*alpha;
    // Saturate before division, including poorly concentrated valid distributions.
    if numerator>=denominator*(1.0-alpha_squared) {return 1.0;}
    return sqrt(sqrt(alpha_squared+numerator/denominator));
}
// CPU/GPU ABI is declared in prepare.rs. No floating atomics or storage textures.
struct Triangle {
    positions: array<vec4<f32>,3>, normals: array<vec4<f32>,3>, tangents: array<vec4<f32>,3>,
    uv01: array<vec4<f32>,3>, uv23: array<vec4<f32>,3>, colors: array<vec4<f32>,3>,
}
struct BvhNode { minimum:vec4<f32>, maximum:vec4<f32>, links:vec4<u32> }
struct Instance { world:array<vec4<f32>,3>, inverse:array<vec4<f32>,3>, normal:array<vec4<f32>,3>, header:vec4<u32> }
struct TextureBinding { image:vec4<u32>, transform:vec4<f32>, rotation:vec4<f32>, sampling:vec4<u32> }
const MATERIAL_RECORDS:u32=30u;
struct Material {
    base_color:vec4<f32>, emission:vec4<f32>, factors:vec4<f32>, flags:vec4<u32>, maps:array<TextureBinding,4>,
    extension_factors:vec4<f32>, specular_color:vec4<f32>, specular_maps:array<TextureBinding,2>
}
struct Light { header:vec4<u32>, p0:vec4<f32>, p1:vec4<f32>, p2:vec4<f32>, emission:vec4<f32> }
struct Pixel { sum:vec4<f32>, count:vec4<u32>, catcher:vec4<f32>, albedo:vec4<f32>, normal:vec4<f32> }
struct Parameters {
    origin:vec4<f32>, right:vec4<f32>, up:vec4<f32>, forward:vec4<f32>,
    image:vec4<u32>, settings:vec4<u32>, misc:vec4<u32>, env:vec4<u32>,
    environment:vec4<f32>, state:vec4<u32>, record_offsets:vec4<u32>,
    grounded_dome:vec4<f32>, grounded_center:vec4<f32>, catcher:vec4<f32>, light_power:vec4<f32>,
    sampling:vec4<u32>,
}

struct VisibilityMaterial { alpha_mode:f32, double_sided:u32 }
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
// Mandatory finite scene-derived transport specialization. PipelineCache supplies
// false/true from actual PreparedThinState; there is no runtime caller flag.
override CELL_THIN_TRANSPORT:bool;
const PI:f32=3.141592653589793;
const FAR:f32=1e30;
const NONE:u32=0xffffffffu;
struct Ray {
    origin:vec3<f32>, direction:vec3<f32>, alpha_seed:u32,
    origin_x:vec3<f32>, origin_y:vec3<f32>, direction_x:vec3<f32>, direction_y:vec3<f32>, primary:bool
}
struct TextureFootprint { dx:vec2<f32>, dy:vec2<f32>, primary:bool, conservative:bool }
fn point_ray(origin:vec3<f32>,direction:vec3<f32>,seed:u32)->Ray {
    return Ray(origin,direction,seed,vec3<f32>(0.0),vec3<f32>(0.0),vec3<f32>(0.0),vec3<f32>(0.0),false);
}
fn local_ray(ray:Ray,inst:Instance)->Ray {
    var local=point_ray(point(inst.inverse,ray.origin),vector(inst.inverse,ray.direction),ray.alpha_seed);
    if ray.primary {
        local.origin_x=point(inst.inverse,ray.origin_x);local.origin_y=point(inst.inverse,ray.origin_y);
        local.direction_x=vector(inst.inverse,ray.direction_x);local.direction_y=vector(inst.inverse,ray.direction_y);local.primary=true;
    }
    return local;
}
fn plane_bary(t:Triangle,origin:vec3<f32>,direction:vec3<f32>)->vec3<f32> {
    let e1=t.positions[1].xyz-t.positions[0].xyz;let e2=t.positions[2].xyz-t.positions[0].xyz;
    let scale=max(length(e1),length(e2));let a=e1/scale;let b=e2/scale;
    let n=safe_normalize(cross(a,b));let denominator=dot(n,direction);
    if abs(denominator)<=1e-7*length(direction) {return vec3<f32>(0.0);}
    let distance=dot(n,t.positions[0].xyz-origin)/denominator;
    let delta=(origin+distance*direction-t.positions[0].xyz)/scale;
    // Cross products avoid catastrophic aa*bb-ab*ab cancellation for skinny local
    // triangles made visible by nonuniform instance scales. Do not square area.
    let divisor=dot(cross(a,b),n);
    if divisor<=0.0 {return vec3<f32>(0.0);}
    let bary=vec2<f32>(dot(cross(delta,b),n),dot(cross(a,delta),n))/divisor;
    if !all(abs(bary)<vec2<f32>(1e25)) {return vec3<f32>(0.0);}
    return vec3<f32>(bary,1.0);
}
fn footprint(t:Triangle,local:Ray,bary:vec2<f32>)->TextureFootprint {
    if !local.primary {return TextureFootprint(vec2<f32>(0.0),vec2<f32>(0.0),false,false);}
    let x=plane_bary(t,local.origin_x,local.direction_x);let y=plane_bary(t,local.origin_y,local.direction_y);
    return TextureFootprint(x.xy-bary,y.xy-bary,true,x.z==0.0 || y.z==0.0);
}
struct Hit { distance:f32, bary:vec2<f32>, triangle:u32, instance:u32, light:u32, kind:u32 }
struct Surface { position:vec3<f32>, geometric:vec3<f32>, normal:vec3<f32>, base:vec3<f32>, emission:vec3<f32>, metallic:f32, roughness:f32, dielectric_f0:vec3<f32>, dielectric_f90:f32 }
struct Bsdf { value:vec3<f32>, pdf:f32 }
struct LightSample { direction:vec3<f32>, radiance:vec3<f32>, distance:f32, pdf:f32, delta:u32 }
struct PathSample { value:vec4<f32>, albedo:vec4<f32>, normal:vec4<f32> }
struct ThinPathSample { value:vec4<f32>, albedo:vec4<f32>, normal:vec4<f32>, failure_mask:u32 }

fn hash(v:u32)->u32 { var x=v; x^=x>>16u; x*=0x7feb352du; x^=x>>15u; x*=0x846ca68bu; return x^(x>>16u); }
// Independent MC regression harnesses use this helper. trace_main uses fixed
// SampleKey addresses exclusively; no path decision consumes this mutable stream.
fn random(state:ptr<function,u32>)->f32 { *state=hash(*state+0x9e3779b9u); return f32(*state>>8u)*(1.0/16777216.0); }
fn luminance(c:vec3<f32>)->f32 { return dot(c,vec3<f32>(0.2126,0.7152,0.0722)); }
fn safe_normalize(v:vec3<f32>)->vec3<f32> {
    // Scaling before the dot product preserves tiny normals and avoids squared overflow.
    let exponent=bitcast<vec3<u32>>(v)&vec3<u32>(0x7f800000u);
    if any(exponent==vec3<u32>(0x7f800000u)) {return vec3<f32>(0.0);}
    let scale=max(max(abs(v.x),abs(v.y)),abs(v.z));
    if scale==0.0 {return vec3<f32>(0.0);}
    let scaled=v/scale;
    return scaled*inverseSqrt(dot(scaled,scaled));
}
fn point(rows:array<vec4<f32>,3>,v:vec3<f32>)->vec3<f32> { let q=vec4<f32>(v,1.0); return vec3<f32>(dot(rows[0],q),dot(rows[1],q),dot(rows[2],q)); }
fn vector(rows:array<vec4<f32>,3>,v:vec3<f32>)->vec3<f32> { return vec3<f32>(dot(rows[0].xyz,v),dot(rows[1].xyz,v),dot(rows[2].xyz,v)); }
fn miss(distance:f32)->Hit { return Hit(distance,vec2<f32>(0.0),0u,0u,NONE,0u); }
fn power_heuristic(a:f32,b:f32)->f32 { let maximum=max(a,b); if maximum<=0.0 { return 0.0; } let x=a/maximum; let y=b/maximum; return x*x/(x*x+y*y); }
fn interpolate_uv(a:vec4<f32>,b:vec4<f32>,c:vec4<f32>,w:vec3<f32>)->vec4<f32> {
    // Retain the weighted form for small varying endpoints, but preserve their
    // convex range: constant UVs must stay exact even when the weights round.
    return clamp(a*w.x+b*w.y+c*w.z,min(a,min(b,c)),max(a,max(b,c)));
}
fn uv_of(t:Triangle,bary:vec2<f32>,uv_set:u32)->vec2<f32> {
    let w=vec3<f32>(1.0-bary.x-bary.y,bary.x,bary.y);
    if uv_set<2u { let q=interpolate_uv(t.uv01[0],t.uv01[1],t.uv01[2],w); if uv_set==0u {return q.xy;} return q.zw; }
    let q=interpolate_uv(t.uv23[0],t.uv23[1],t.uv23[2],w); if uv_set==2u {return q.xy;} return q.zw;
}
fn uv_derivative(t:Triangle,d:vec2<f32>,uv_set:u32)->vec2<f32> {
    let base=uv_of(t,vec2<f32>(0.0),uv_set);
    return (uv_of(t,vec2<f32>(1.0,0.0),uv_set)-base)*d.x+(uv_of(t,vec2<f32>(0.0,1.0),uv_set)-base)*d.y;
}
fn wrapped_index(value:i32,size:i32,mode:u32)->i32 {
    if mode==1u { return clamp(value,0,size-1); }
    if mode==2u { let period=2*size; let q=((value%period)+period)%period; return select(q,period-1-q,q>=size); }
    return ((value%size)+size)%size;
}
fn texture_fetch(binding:TextureBinding,image:vec3<u32>,xy:vec2<i32>)->vec4<f32> {
    let x=wrapped_index(xy.x,i32(image.y),binding.sampling.x);
    let y=wrapped_index(xy.y,i32(image.z),binding.sampling.y);
    return texels[image.x+u32(y)*image.y+u32(x)];
}
fn texture_level(binding:TextureBinding,uv:vec2<f32>,level:u32,spatial_filter:u32)->vec4<f32> {
    var image=binding.image.xyz;
    for(var i=0u;i<level;i++) {image=vec3<u32>(image.x+image.y*image.z,max(image.yz/2u,vec2<u32>(1u)));}
    let coordinate=uv*vec2<f32>(image.yz)-vec2<f32>(0.5);
    if spatial_filter==0u {return texture_fetch(binding,image,vec2<i32>(floor(coordinate+vec2<f32>(0.5))));}
    let low=vec2<i32>(floor(coordinate));let f=fract(coordinate);
    return mix(mix(texture_fetch(binding,image,low),texture_fetch(binding,image,low+vec2<i32>(1,0)),f.x),
        mix(texture_fetch(binding,image,low+vec2<i32>(0,1)),texture_fetch(binding,image,low+vec2<i32>(1,1)),f.x),f.y);
}
fn texture_transform(binding:TextureBinding,uv:vec2<f32>)->vec2<f32> {
    let scaled=uv*binding.transform.zw;
    return vec2<f32>(binding.rotation.x*scaled.x-binding.rotation.y*scaled.y,binding.rotation.y*scaled.x+binding.rotation.x*scaled.y);
}
struct TextureSample { value:vec4<f32>, mip_lod:f32 }
fn texture_sample_query(binding:TextureBinding,t:Triangle,bary:vec2<f32>,f:TextureFootprint,force_base:bool)->TextureSample {
    if binding.image.y==0u {return TextureSample(vec4<f32>(1.0),0.0);}
    let source=uv_of(t,bary,binding.image.w);
    var uv=texture_transform(binding,source)+binding.transform.xy;
    var rho=0.0;var spatial_filter=binding.sampling.z;var lod=0.0;
    let mip=(binding.sampling.w>>1u)&3u;
    if f.primary {
        let dx=texture_transform(binding,uv_derivative(t,f.dx,binding.image.w))*vec2<f32>(binding.image.yz);
        let dy=texture_transform(binding,uv_derivative(t,f.dy,binding.image.w))*vec2<f32>(binding.image.yz);
        rho=max(length(dx),length(dy));
        if f.conservative || !(rho>=0.0 && rho<1e25) {rho=1e25;}
        if rho<=1.0 {spatial_filter=binding.sampling.w&1u;}
        // A forced base query still uses the original derivatives for min/mag selection.
        if mip>0u && !force_base {lod=clamp(log2(max(rho,1e-20)),0.0,binding.rotation.z-1.0);}
    }
    // Derivatives precede wrap; only the sample coordinate is reduced.
    if binding.sampling.x==0u {uv.x=fract(uv.x);} else if binding.sampling.x==2u {uv.x=uv.x-2.0*floor(uv.x*0.5);} else {uv.x=clamp(uv.x,0.0,1.0);}
    if binding.sampling.y==0u {uv.y=fract(uv.y);} else if binding.sampling.y==2u {uv.y=uv.y-2.0*floor(uv.y*0.5);} else {uv.y=clamp(uv.y,0.0,1.0);}
    if mip!=2u {
        let selected=u32(floor(lod+0.5));
        return TextureSample(texture_level(binding,uv,selected,spatial_filter),f32(selected));
    }
    let low=u32(floor(lod));let high=min(low+1u,u32(binding.rotation.z)-1u);
    return TextureSample(mix(texture_level(binding,uv,low,spatial_filter),texture_level(binding,uv,high,spatial_filter),fract(lod)),lod);
}
fn texture_sample_detail(binding:TextureBinding,t:Triangle,bary:vec2<f32>,f:TextureFootprint)->TextureSample {
    return texture_sample_query(binding,t,bary,f,false);
}
fn texture_sample(binding:TextureBinding,t:Triangle,bary:vec2<f32>,f:TextureFootprint)->vec4<f32> {
    return texture_sample_detail(binding,t,bary,f).value;
}
fn material_texture_binding(m:Material,map:u32)->TextureBinding {
    if map<4u {return m.maps[map];}
    return m.specular_maps[map-4u];
}
fn material_texture_sample(m:Material,map:u32,t:Triangle,bary:vec2<f32>,f:TextureFootprint)->TextureSample {
    // Apply the optional policy to every primary Mask binding, independent of the
    // BaseColor LOD, so differently sized/transformed maps cannot toggle each other.
    // Actual camera jitter samples the supplied base material with its declared
    // spatial filters. This cannot restore source shrinkage or fix bilinear edge RGB.
    let force_base=p.sampling.z==1u && f.primary && m.factors.w>=0.0;
    return texture_sample_query(material_texture_binding(m,map),t,bary,f,force_base);
}
fn vertex_color(t:Triangle,bary:vec2<f32>)->vec4<f32> {
    // Preserve the convex attribute range, including constant alpha=1 at cutoff=1.
    // Keep the weighted form: differences can cancel tiny nonconstant endpoints.
    let w=vec3<f32>(1.0-bary.x-bary.y,bary.x,bary.y);
    let value=t.colors[0]*w.x+t.colors[1]*w.y+t.colors[2]*w.z;
    return clamp(value,min(t.colors[0],min(t.colors[1],t.colors[2])),max(t.colors[0],max(t.colors[1],t.colors[2])));
}
fn opacity(t:Triangle,m:Material,bary:vec2<f32>,f:TextureFootprint)->f32 {
    return m.base_color.w*vertex_color(t,bary).w*material_texture_sample(m,0u,t,bary,f).value.w;
}
// Returns the unchanged ray parameter at box entry, or -1 for a miss.
fn box_near(ray:Ray,node:BvhNode,maximum:f32)->f32 {
    var near=0.0; var far=maximum;
    for(var axis=0u;axis<3u;axis++) {
        let d=ray.direction[axis]; let o=ray.origin[axis];
        if abs(d)<1e-20 { if o<node.minimum[axis] || o>node.maximum[axis] {return -1.0;} }
        else { let a=(node.minimum[axis]-o)/d; let b=(node.maximum[axis]-o)/d; near=max(near,min(a,b)); far=min(far,max(a,b)); if near>far {return -1.0;} }
    }
    if far<near {return -1.0;}
    return near;
}
struct TraversalEntry { node:u32, near:f32 }
fn push_children(ray:Ray,node:BvhNode,maximum:f32,stack:ptr<function,array<TraversalEntry,64>>,count:ptr<function,u32>) {
    let left=TraversalEntry(node.links.x,box_near(ray,load_node(node.links.x),maximum));
    let right=TraversalEntry(node.links.y,box_near(ray,load_node(node.links.y),maximum));
    // Far child first: the nearer child is popped next and can tighten the hit distance.
    var first=left;var second=right;
    if left.near>right.near {first=right;second=left;}
    if second.near>=0.0 {(*stack)[*count]=second;*count+=1u;}
    if first.near>=0.0 {(*stack)[*count]=first;*count+=1u;}
}


fn triangle_hit(ray:Ray,triangle_index:u32,maximum:f32,double_sided:u32)->vec3<f32> {
    // Opaque traversal never loads normals, tangents, UVs or vertex colors.
    let p0=triangles[triangle_index].positions[0].xyz;
    let e1=triangles[triangle_index].positions[1].xyz-p0;
    let e2=triangles[triangle_index].positions[2].xyz-p0;
    let normal=cross(e1,e2);
    if double_sided==0u && dot(normal,ray.direction)>=0.0 {return vec3<f32>(-1.0);}
    let q=cross(ray.direction,e2);let determinant=dot(e1,q);
    // Preserve world t in the unnormalized local ray; use a scale-relative parallel test.
    if abs(determinant)<=1e-7*length(normal)*length(ray.direction) {return vec3<f32>(-1.0);}
    let inverse=1.0/determinant;let delta=ray.origin-p0;
    let u=dot(delta,q)*inverse;if u<0.0 || u>1.0 {return vec3<f32>(-1.0);}
    let r=cross(delta,e1);let v=dot(ray.direction,r)*inverse;
    if v<0.0 || u+v>1.0 {return vec3<f32>(-1.0);}
    let distance=dot(e2,r)*inverse;
    if distance<=0.0 || distance>=maximum {return vec3<f32>(-1.0);}
    return vec3<f32>(distance,u,v);
}
// Inclusive world-ray parameter window. Local instance rays stay unnormalized.
// Exclusion is only one already-observed mesh pair at its exact observed t.
struct RayInterval { minimum_t:f32, excluded_instance:u32, excluded_triangle:u32, excluded_t:f32 }
fn ray_interval_none()->RayInterval {return RayInterval(0.0,NONE,NONE,0.0);}
// Share the exact sidedness and alpha decision for nearest and shadow rays.
fn accepted_triangle(ray:Ray,triangle_index:u32,material_index:u32,visibility:VisibilityMaterial,maximum:f32,instance_index:u32)->vec3<f32> {
    let candidate=triangle_hit(ray,triangle_index,maximum,visibility.double_sided);
    if candidate.x>0.0 && (visibility.alpha_mode>=0.0 || visibility.alpha_mode==-2.0) {
        // Defer the large value loads and texture sampling to confirmed Mask/Blend hits.
        let tri=triangles[triangle_index];let material=load_material(material_index);
        let f=footprint(tri,ray,candidate.yz);
        if visibility.alpha_mode>=0.0 {
            if opacity(tri,material,candidate.yz,f)<visibility.alpha_mode {return vec3<f32>(-1.0);}
        } else {
            // Source addresses survive BLAS/TLAS payload permutation. Prepared
            // indices remain hit/light lookup addresses, not Alpha random keys.
            let source_triangle=u32(tri.normals[0].w);
            let source_instance=load_instance(instance_index).header.w;
            let seed=hash(ray.alpha_seed^hash(source_triangle^0x68bc21ebu)^hash(source_instance^0x02e5be93u));
            let threshold=f32(seed>>8u)*(1.0/16777216.0);
            if threshold>=clamp(opacity(tri,material,candidate.yz,f),0.0,1.0) {return vec3<f32>(-1.0);}
        }
    }
    return candidate;
}
fn accepted_triangle_interval(ray:Ray,triangle_index:u32,material_index:u32,visibility:VisibilityMaterial,
    maximum:f32,instance_index:u32,window:RayInterval)->vec3<f32> {
    let candidate=accepted_triangle(ray,triangle_index,material_index,visibility,maximum,instance_index);
    if candidate.x>0.0 && (candidate.x<window.minimum_t
        || (instance_index==window.excluded_instance && triangle_index==window.excluded_triangle
            && candidate.x==window.excluded_t)) {return vec3<f32>(-1.0);}
    return candidate;
}
fn trace_blas(ray:Ray,instance_index:u32,current:Hit)->Hit {
    return trace_blas_interval(ray,instance_index,current,ray_interval_none());
}
fn trace_blas_interval(ray:Ray,instance_index:u32,current:Hit,window:RayInterval)->Hit {
    let inst=load_instance(instance_index);
    let local=local_ray(ray,inst);
    let near=box_near(local,load_node(inst.header.x),current.distance);
    if near<0.0 {return current;}
    let visibility=load_visibility_material(inst.header.y);
    var hit=current;var stack:array<TraversalEntry,64>;stack[0]=TraversalEntry(inst.header.x,near);var count=1u;
    loop {
        if count==0u {break;}count--;let entry=stack[count];
        if entry.near>hit.distance {continue;}let node=load_node(entry.node);
        if node.links.w>0u {
            for(var i=0u;i<node.links.w;i++) {
                let index=node.links.z+i;let candidate=accepted_triangle_interval(local,index,inst.header.y,visibility,hit.distance,instance_index,window);
                if candidate.x>0.0 {hit=Hit(candidate.x,candidate.yz,index,instance_index,NONE,1u);}
            }
        } else {push_children(local,node,hit.distance,&stack,&count);}
    }
    return hit;
}
fn shadow_blas(ray:Ray,instance_index:u32,maximum:f32)->bool {
    let inst=load_instance(instance_index);
    let local=local_ray(ray,inst);
    let near=box_near(local,load_node(inst.header.x),maximum);
    if near<0.0 {return false;}
    let visibility=load_visibility_material(inst.header.y);
    var stack:array<TraversalEntry,64>;stack[0]=TraversalEntry(inst.header.x,near);var count=1u;
    loop {
        if count==0u {break;}count--;let node=load_node(stack[count].node);
        if node.links.w>0u {
            for(var i=0u;i<node.links.w;i++) {
                if accepted_triangle(local,node.links.z+i,inst.header.y,visibility,maximum,instance_index).x>0.0 {return true;}
            }
        } else {push_children(local,node,maximum,&stack,&count);}
    }
    return false;
}
fn rectangle_hit(ray:Ray,light:Light,maximum:f32)->vec3<f32> {
    let u=light.p1.xyz;let v=light.p2.xyz;let n=cross(u,v);let denominator=dot(n,ray.direction);
    if abs(denominator)<1e-12 {return vec3<f32>(-1.0);}
    let distance=dot(light.p0.xyz-ray.origin,n)/denominator;
    if distance<=0.0 || distance>=maximum {return vec3<f32>(-1.0);}
    let delta=ray.origin+distance*ray.direction-light.p0.xyz;
    let uu=dot(u,u);let uv=dot(u,v);let vv=dot(v,v);let divisor=uu*vv-uv*uv;
    let a=(dot(delta,u)*vv-dot(delta,v)*uv)/divisor;
    let b=(dot(delta,v)*uu-dot(delta,u)*uv)/divisor;
    if a>=0.0 && a<=1.0 && b>=0.0 && b<=1.0 {return vec3<f32>(distance,a,b);}
    return vec3<f32>(-1.0);
}
fn trace_scene(ray:Ray,maximum:f32,include_lights:bool)->Hit {
    return trace_scene_interval(ray,maximum,include_lights,ray_interval_none());
}
fn trace_scene_interval(ray:Ray,maximum:f32,include_lights:bool,window:RayInterval)->Hit {
    var hit=miss(maximum);
    if p.misc.w>0u {
        let near=box_near(ray,load_node(p.misc.y),maximum);
        var stack:array<TraversalEntry,64>;var count=0u;
        if near>=0.0 {stack[0]=TraversalEntry(p.misc.y,near);count=1u;}
        loop {
            if count==0u {break;}count--;let entry=stack[count];
            if entry.near>hit.distance {continue;}let node=load_node(entry.node);
            if node.links.w>0u {for(var i=0u;i<node.links.w;i++){hit=trace_blas_interval(ray,node.links.z+i,hit,window);}}
            else {push_children(ray,node,hit.distance,&stack,&count);}
        }
    }
    // Studio analytic lights illuminate and appear in reflections, but do not cover the camera.
    // Emissive mesh visibility is unchanged; shadow_scene still treats rectangles as blockers.
    if include_lights {
        for(var i=0u;i<p.state.y;i++) {
            let light=load_light(i);if light.header.x!=3u {continue;}
            let candidate=rectangle_hit(ray,light,hit.distance);
            if candidate.x>0.0 && candidate.x>=window.minimum_t {hit=Hit(candidate.x,candidate.yz,0u,0u,i,2u);}
        }
    }
    return hit;
}
fn shadow_scene(ray:Ray,maximum:f32)->bool {
    // Visibility only: never find the closest blocker or construct its shaded surface.
    for(var i=0u;i<p.state.y;i++) {
        let light=load_light(i);if light.header.x!=3u {continue;}
        if rectangle_hit(ray,light,maximum).x>0.0 {return true;}
    }
    if p.misc.w==0u {return false;}
    let near=box_near(ray,load_node(p.misc.y),maximum);
    if near<0.0 {return false;}
    var stack:array<TraversalEntry,64>;stack[0]=TraversalEntry(p.misc.y,near);var count=1u;
    loop {
        if count==0u {break;}count--;let node=load_node(stack[count].node);
        if node.links.w>0u {
            for(var i=0u;i<node.links.w;i++) {if shadow_blas(ray,node.links.z+i,maximum) {return true;}}
        } else {push_children(ray,node,maximum,&stack,&count);}
    }
    return false;
}
fn surface(hit:Hit,ray:Ray)->Surface {
    let triangle=triangles[hit.triangle]; let inst=load_instance(hit.instance); let m=load_material(inst.header.y);
    let w=vec3<f32>(1.0-hit.bary.x-hit.bary.y,hit.bary.x,hit.bary.y);
    let f=footprint(triangle,local_ray(ray,inst),hit.bary);
    let ng=safe_normalize(vector(inst.normal,cross(triangle.positions[1].xyz-triangle.positions[0].xyz,triangle.positions[2].xyz-triangle.positions[0].xyz)));
    var normal=safe_normalize(vector(inst.normal,triangle.normals[0].xyz*w.x+triangle.normals[1].xyz*w.y+triangle.normals[2].xyz*w.z));
    if dot(normal,ng)<0.0 {normal=-normal;}
    var normal_mean_length=1.0;var filter_normal_mean=false;
    if m.maps[2].image.y>0u {
        let tangent=triangle.tangents[0]*w.x+triangle.tangents[1]*w.y+triangle.tangents[2]*w.z;
        let wt=vector(inst.world,tangent.xyz); let t=safe_normalize(wt-normal*dot(wt,normal));
        let sign=select(1.0,-1.0,tangent.w<0.0)*select(1.0,-1.0,inst.header.z!=0u);
        let b=cross(normal,t)*sign;
        let sampled=material_texture_sample(m,2u,triangle,hit.bary,f);
        let mapped=sampled.value.xyz*2.0-vec3<f32>(1.0);
        filter_normal_mean=p.sampling.y==1u && f.primary && sampled.mip_lod>0.0
            && m.maps[2].rotation.w==1.0 && m.factors.z==1.0;
        if filter_normal_mean {normal_mean_length=length(mapped);}
        normal=safe_normalize(t*mapped.x*m.factors.z+b*mapped.y*m.factors.z+normal*mapped.z);
        if dot(normal,ng)<0.0 {normal=-normal;}
    }
    var geometric=ng; if dot(geometric,ray.direction)>0.0 {geometric=-geometric;normal=-normal;}
    if dot(normal,-ray.direction)<=0.0 {normal=geometric;}
    let base=m.base_color*material_texture_sample(m,0u,triangle,hit.bary,f).value*vertex_color(triangle,hit.bary);
    let mr=material_texture_sample(m,1u,triangle,hit.bary,f).value;
    let emission=m.emission.xyz*material_texture_sample(m,3u,triangle,hit.bary,f).value.xyz;
    var roughness=clamp(m.factors.y*mr.y,0.0,1.0);
    if filter_normal_mean {roughness=unit_mean_roughness(roughness,normal_mean_length);}
    let specular_weight=clamp(m.extension_factors.z*material_texture_sample(m,4u,triangle,hit.bary,f).value.w,0.0,1.0);
    let color_texture=material_texture_sample(m,5u,triangle,hit.bary,f).value.xyz;
    let ior_f0=select(m.extension_factors.y,1.0,m.extension_factors.w==1.0);
    // Multiply before clamping. IOR-first also keeps IOR=1 with a very large
    // accepted color factor finite, even at a saturated texture sample.
    let dielectric_f0=specular_weight*clamp((ior_f0*m.specular_color.xyz)*color_texture,vec3<f32>(0.0),vec3<f32>(1.0));
    return Surface(ray.origin+hit.distance*ray.direction,geometric,normal,base.xyz,emission,clamp(m.factors.x*mr.z,0.0,1.0),roughness,dielectric_f0,specular_weight);
}
fn basis(n:vec3<f32>)->mat3x3<f32> {
    var helper=vec3<f32>(0.0,0.0,1.0); if abs(n.z)>0.999 {helper=vec3<f32>(0.0,1.0,0.0);}
    let x=safe_normalize(cross(helper,n)); return mat3x3<f32>(x,cross(n,x),n);
}
fn world_to_environment(d:vec3<f32>)->vec3<f32>{return vec3<f32>(p.environment.x*d.x-p.environment.y*d.z,d.y,p.environment.y*d.x+p.environment.x*d.z);}
fn environment_to_world(d:vec3<f32>)->vec3<f32>{return vec3<f32>(p.environment.x*d.x+p.environment.y*d.z,d.y,-p.environment.y*d.x+p.environment.x*d.z);}
fn environment_index(direction:vec3<f32>)->u32 {
    let d=world_to_environment(direction);
    let u=fract(atan2(d.z,d.x)/(2.0*PI)+0.5);let v=atan2(length(d.xz),d.y)/PI;
    let x=min(u32(u*f32(p.env.y)),p.env.y-1u);let y=min(u32(v*f32(p.env.z)),p.env.z-1u);
    return y*p.env.y+x;
}
fn environment_radiance(direction:vec3<f32>)->vec3<f32>{return texels[p.env.x+environment_index(direction)].xyz*p.environment.z;}
fn environment_pixel_pdf(index:u32)->f32 {
    let row=index/p.env.y;var before=0.0;
    if index>0u {before=texels[p.env.x+index-1u].w;}
    let mass=max(0.0,texels[p.env.x+index].w-before);
    let cap_row=min(row,p.env.z-1u-row);let step=PI/f32(p.env.z);
    // Half-angle difference is stable at both poles, unlike cos(theta0)-cos(theta1).
    let solid_angle=(2.0*PI/f32(p.env.y))*2.0*sin((f32(cap_row)+0.5)*step)*sin(0.5*step);
    return mass/solid_angle;
}
fn environment_pdf(direction:vec3<f32>)->f32 {return environment_pixel_pdf(environment_index(direction));}
fn environment_probability()->f32 {
    // CPU preparation sets effective intensity to zero for an all-black HDR.
    // With no lights keep a valid environment-only distribution, even in a dark scene.
    if p.misc.z==0u {return 1.0;}
    if p.environment.z<=0.0 {return 0.0;}
    // Jointly normalized CPU powers; division avoids overflowing a runtime product.
    // Zero estimated emission is not a black proof, so declared lights retain support.
    let competitor=p.light_power.y/max(p.light_power.z,1e-30);
    return clamp(p.light_power.x/max(p.light_power.x+competitor,1e-30),0.02,0.98);
}
fn sample_environment(u:vec3<f32>)->LightSample {
    let value=u.x;var lo=0u;var hi=p.env.y*p.env.z;
    loop {if lo>=hi {break;}let mid=lo+(hi-lo)/2u;if texels[p.env.x+mid].w<=value {lo=mid+1u;}else{hi=mid;}}
    let index=min(lo,p.env.y*p.env.z-1u);let x=index%p.env.y;let y=index/p.env.y;
    let phi=2.0*PI*((f32(x)+u.y)/f32(p.env.y)-0.5);
    let cap_row=min(y,p.env.z-1u-y);let step=PI/f32(p.env.z);
    let a=sin(0.5*f32(cap_row)*step);
    let q=2.0*a*a+u.z*2.0*sin((f32(cap_row)+0.5)*step)*sin(0.5*step);
    // Store the small 1-cos(theta) complement; y itself may round to +/-1 in f32.
    let cos_theta=select(1.0-q,q-1.0,y>=(p.env.z+1u)/2u);
    let sin_theta=sqrt(max(0.0,q*(2.0-q)));
    let direction=environment_to_world(vec3<f32>(sin_theta*cos(phi),cos_theta,sin_theta*sin(phi)));
    return LightSample(direction,environment_radiance(direction),FAR,environment_probability()*environment_pixel_pdf(index),0u);
}
fn light_probability(index:u32)->f32 {
    var before=0.0;if index>0u {before=bitcast<f32>(load_light(index-1u).header.w);}
    return max(0.0,bitcast<f32>(load_light(index).header.w)-before)*(1.0-environment_probability());
}
fn sample_light(position:vec3<f32>,u:vec4<f32>)->LightSample {
    if u.x<environment_probability() {return sample_environment(u.yzw);}
    let value=u.y;var lo=0u;var hi=p.misc.z;
    loop {if lo>=hi {break;}let mid=lo+(hi-lo)/2u;if bitcast<f32>(load_light(mid).header.w)<=value {lo=mid+1u;}else{hi=mid;}}
    let index=min(lo,p.misc.z-1u);let light=load_light(index);let choose_pdf=light_probability(index);
    if light.header.x==1u {return LightSample(-safe_normalize(light.p1.xyz),light.emission.xyz,FAR,choose_pdf,1u);}
    if light.header.x==0u || light.header.x==2u {
        let delta=light.p0.xyz-position;let distance=length(delta);let direction=delta/max(distance,1e-20);var attenuation=1.0/max(distance*distance,1e-20);
        if light.p0.w>0.0 {attenuation*=clamp(1.0-pow(distance/light.p0.w,4.0),0.0,1.0);}
        if light.header.x==2u {let cos_theta=dot(-direction,safe_normalize(light.p1.xyz));let width=light.p1.w-light.p2.w;var cone=select(0.0,1.0,cos_theta>=light.p2.w);if width>1e-6 {cone=clamp((cos_theta-light.p2.w)/width,0.0,1.0);}attenuation*=cone*cone;}
        return LightSample(direction,light.emission.xyz*attenuation,distance,choose_pdf,1u);
    }
    var light_position:vec3<f32>;var emission=light.emission.xyz;var normal:vec3<f32>;var double_sided=false;
    if light.header.x==3u {light_position=light.p0.xyz+light.p1.xyz*u.z+light.p2.xyz*u.w;normal=safe_normalize(cross(light.p1.xyz,light.p2.xyz));}
    else {
        let root=sqrt(u.z);let bary=vec2<f32>(1.0-root,u.w*root);
        light_position=light.p0.xyz*(1.0-bary.x-bary.y)+light.p1.xyz*bary.x+light.p2.xyz*bary.y;
        let tri=triangles[light.header.z];let inst=load_instance(light.header.y);let m=load_material(inst.header.y);
        normal=safe_normalize(vector(inst.normal,cross(tri.positions[1].xyz-tri.positions[0].xyz,tri.positions[2].xyz-tri.positions[0].xyz)));
        double_sided=m.flags.x!=0u;emission=m.emission.xyz*texture_sample(m.maps[3],tri,bary,TextureFootprint(vec2<f32>(0.0),vec2<f32>(0.0),false,false)).xyz;
        if m.factors.w>=0.0 && opacity(tri,m,bary,TextureFootprint(vec2<f32>(0.0),vec2<f32>(0.0),false,false))<m.factors.w {emission=vec3<f32>(0.0);}
        // NEE samples the full triangle area; include expected emitter coverage here.
        // BSDF-hit emission is already selected by accepted_triangle and is not scaled again.
        if m.factors.w==-2.0 {emission*=clamp(opacity(tri,m,bary,TextureFootprint(vec2<f32>(0.0),vec2<f32>(0.0),false,false)),0.0,1.0);}
    }
    let delta=light_position-position;let distance=length(delta);let direction=delta/max(distance,1e-20);var cosine=dot(normal,-direction);
    if double_sided {cosine=abs(cosine);}
    if cosine<=0.0 {return LightSample(direction,vec3<f32>(0.0),distance,0.0,0u);}
    return LightSample(direction,emission,distance,choose_pdf*distance*distance/max(light.emission.w*cosine,1e-20),0u);
}
fn emissive_pdf(hit:Hit,ray:Ray)->f32 {
    var index=hit.light;
    if hit.kind==1u {
        // CPU emitter table is sorted by (instance, triangle), after the analytic-light prefix.
        var lo=p.state.y;var hi=p.misc.z;
        loop {if lo>=hi {break;}let mid=lo+(hi-lo)/2u;let entry=load_light(mid);if entry.header.y<hit.instance || (entry.header.y==hit.instance && entry.header.z<hit.triangle) {lo=mid+1u;}else{hi=mid;}}
        index=lo;
        if index>=p.misc.z {return 0.0;}
        if load_light(index).header.y!=hit.instance || load_light(index).header.z!=hit.triangle {return 0.0;}
    }
    if index<p.misc.z {
        let light=load_light(index);
            var normal:vec3<f32>;var double_sided=false;
            if hit.kind==2u {normal=safe_normalize(cross(light.p1.xyz,light.p2.xyz));}
            else {let tri=triangles[hit.triangle];let inst=load_instance(hit.instance);normal=safe_normalize(vector(inst.normal,cross(tri.positions[1].xyz-tri.positions[0].xyz,tri.positions[2].xyz-tri.positions[0].xyz)));double_sided=load_material(inst.header.y).flags.x!=0u;}
            var cosine=dot(normal,-ray.direction);if double_sided {cosine=abs(cosine);}
            if cosine<=0.0 {return 0.0;}
            return light_probability(index)*hit.distance*hit.distance/max(light.emission.w*cosine,1e-20);
    }
    return 0.0;
}
// Projection extents are CPU validated. Clip distances are measured along camera -Z.
fn camera_ray(screen:vec2<f32>,seed:u32)->Ray {
    var origin=p.origin.xyz;
    var direction=safe_normalize(p.forward.xyz+screen.x*p.right.xyz-screen.y*p.up.xyz);
    if p.origin.w==1.0 {
        direction=p.forward.xyz;
        origin+=screen.x*p.right.xyz-screen.y*p.up.xyz;
    }
    if p.right.w>0.0 {origin+=direction*(p.right.w/max(dot(direction,p.forward.xyz),1e-20));}
    return point_ray(origin,direction,seed);
}
fn primary_ray(screen:vec2<f32>,seed:u32)->Ray {
    var ray=camera_ray(screen,seed);
    let x=camera_ray(screen+vec2<f32>(2.0/f32(p.image.x),0.0),seed);
    let y=camera_ray(screen+vec2<f32>(0.0,2.0/f32(p.image.y)),seed);
    ray.origin_x=x.origin;ray.origin_y=y.origin;ray.direction_x=x.direction;ray.direction_y=y.direction;ray.primary=true;
    return ray;
}
fn primary_maximum(direction:vec3<f32>)->f32 {
    if p.up.w==0.0 {return FAR;}
    return min(FAR,(p.up.w-p.right.w)/max(dot(direction,p.forward.xyz),1e-20));
}
fn integrate(initial:Ray,key:SampleKey)->PathSample {
    var ray=initial;var throughput=vec3<f32>(1.0);var radiance=vec3<f32>(0.0);var previous_pdf=0.0;var previous_delta=false;
    var diffuse_depth=0u;var glossy_depth=0u;
    var albedo=vec4<f32>(0.0);var normal=vec4<f32>(0.0);
    for(var depth=0u;depth<p.settings.y;depth++) {
        var maximum=FAR;if depth==0u {maximum=primary_maximum(ray.direction);}
        let hit=trace_scene(ray,maximum,depth>0u);
        if hit.kind==0u {
            // Display background only affects camera visibility; all secondary rays retain HDR lighting.
            if depth==0u && p.state.w!=0u {return PathSample(vec4<f32>(0.0),albedo,normal);}
            var weight=1.0;if depth>0u && !previous_delta {weight=power_heuristic(previous_pdf,environment_probability()*environment_pdf(ray.direction));}
            var visible_direction=ray.direction;
            if depth==0u {visible_direction=grounded_background_direction(ray.origin,ray.direction,p.grounded_dome,p.grounded_center);}
            radiance+=throughput*environment_radiance(visible_direction)*weight;break;
        }
        if hit.kind==2u {
            let light=load_light(hit.light);if dot(cross(light.p1.xyz,light.p2.xyz),-ray.direction)>0.0 {
                var weight=1.0;if depth>0u && !previous_delta {weight=power_heuristic(previous_pdf,emissive_pdf(hit,ray));}
                radiance+=throughput*light.emission.xyz*weight;
            }break;
        }
        let s=surface(hit,ray);let wo=-ray.direction;
        // Identical accepted primary hit, jitter and alpha domain as beauty; no second trace.
        if depth==0u {
            albedo=vec4<f32>(clamp(s.base,vec3<f32>(0.0),vec3<f32>(1.0)),1.0);
            normal=vec4<f32>(s.normal,0.0);
        }
        if any(s.emission>vec3<f32>(0.0)) {var emission_weight=1.0;if depth>0u && !previous_delta {emission_weight=power_heuristic(previous_pdf,emissive_pdf(hit,ray));}radiance+=throughput*s.emission*emission_weight;}
        let allow_diffuse=diffuse_depth<p.settings.z;let allow_glossy=glossy_depth<p.settings.w;
        if !allow_diffuse && !allow_glossy {break;}
        let bsdf_state=prepare_bsdf(s,wo,allow_diffuse,allow_glossy);
        let group=2u+4u*depth;
        let direct=sample_light(s.position,sample_group(key,SAMPLE_BEAUTY,group,p.sampling.x));
        if direct.pdf>0.0 && any(direct.radiance>vec3<f32>(0.0)) {
            let b=evaluate_prepared_bsdf(s,bsdf_state,wo,direct.direction,allow_diffuse,allow_glossy);
            if b.pdf>0.0 && dot(s.normal,direct.direction)>0.0 {
                let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
                let shadow=point_ray(s.position+s.geometric*epsilon,direct.direction,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
                let blocked=shadow_scene(shadow,max(0.0,direct.distance-2.0*epsilon));
                if !blocked {var weight=1.0;if direct.delta==0u && depth+1u<p.settings.y {weight=power_heuristic(direct.pdf,b.pdf);}radiance+=throughput*b.value*direct.radiance*(dot(s.normal,direct.direction)*weight/direct.pdf);}
            }
        }
        if depth+1u>=p.settings.y {break;}
        let bsdf_sample=sample_group(key,SAMPLE_BEAUTY,group+1u,p.sampling.x);
        let lobe=bsdf_sample.x;let u=bsdf_sample.yz;
        let b=sample_prepared_bsdf(s,bsdf_state,wo,allow_diffuse,allow_glossy,lobe,u);let wi=b.direction;
        if b.pdf<=0.0 {break;}
        if b.glossy {glossy_depth++;} else {diffuse_depth++;}
        throughput*=b.weight;previous_pdf=b.pdf;previous_delta=b.delta;
        if !all(throughput<vec3<f32>(1e25)) || !all(throughput>=vec3<f32>(0.0)) {return PathSample(vec4<f32>(-1.0),albedo,normal);}
        if depth+1u>=p.misc.x {let probability=clamp(max(max(throughput.x,throughput.y),throughput.z),0.05,0.95);if sample_1d(key,SAMPLE_BEAUTY,(group+2u)*4u,p.sampling.x)>=probability {break;}throughput/=probability;}
        let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
        ray=point_ray(s.position+s.geometric*epsilon,safe_normalize(wi),sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));
    }
    return PathSample(vec4<f32>(radiance,1.0),albedo,normal);
}
struct ThinRadianceTerm {value:vec3<f32>,failure_mask:u32}
fn thin_endpoint_physical(throughput:vec3<f32>,emission:vec3<f32>)->ThinRadianceTerm {
    var out=ThinRadianceTerm(vec3<f32>(0.0),0u);
    for(var c=0u;c<3u;c++) {
        if throughput[c]==0.0 || emission[c]==0.0 {continue;}
        let product=thin_bsdf_checked_product(throughput[c],emission[c]);out.value[c]=product.value;
        if product.fault_mask!=0u {out.failure_mask|=THIN_PATH_NUMERIC;}
    }
    return out;
}
fn thin_nee_physical(throughput:vec3<f32>,value:vec3<f32>,emission:vec3<f32>,transmittance:vec3<f32>,cosine:f32,pdf:f32)->ThinRadianceTerm {
    var out=ThinRadianceTerm(vec3<f32>(0.0),0u);
    for(var c=0u;c<3u;c++) {
        if throughput[c]==0.0 || value[c]==0.0 || emission[c]==0.0 || transmittance[c]==0.0 || cosine==0.0 {continue;}
        let a=thin_bsdf_checked_product(throughput[c],value[c]);
        let b=thin_bsdf_checked_product(a.value,emission[c]);
        let d=thin_bsdf_checked_product(b.value,cosine);
        let attenuated=thin_bsdf_checked_product(d.value,transmittance[c]);
        let e=thin_bsdf_checked_divide(attenuated.value,pdf);out.value[c]=e.value;
        if (a.fault_mask|b.fault_mask|d.fault_mask|attenuated.fault_mask|e.fault_mask)!=0u {out.failure_mask|=THIN_PATH_NUMERIC;}
    }
    return out;
}
fn thin_radiance_add(radiance:vec3<f32>,physical:vec3<f32>,strategy:f32)->ThinRadianceTerm {
    if !thin_finite(strategy) || strategy<0.0 || strategy>1.0 {
        return ThinRadianceTerm(radiance,THIN_PATH_NUMERIC);
    }
    // Heuristic weight rounding/FTZ may discard its tiny tail. Physical factors
    // have already passed checked products; never classify that approximation as
    // proof that the exact weighted energy is zero.
    let value=radiance+physical*strategy;
    if !all(value>=vec3<f32>(0.0)) || !all(value<vec3<f32>(1e25)) {
        return ThinRadianceTerm(value,THIN_PATH_NUMERIC);
    }
    return ThinRadianceTerm(value,0u);
}
fn thin_failure_sample(albedo:vec4<f32>,normal:vec4<f32>,mask:u32)->ThinPathSample {
    return ThinPathSample(vec4<f32>(-1.0),albedo,normal,mask);
}
fn integrate_mixed_thin(initial:Ray,key:SampleKey)->ThinPathSample {
    var ray=initial;var maximum=primary_maximum(initial.direction);
    var window=ray_interval_none();var previous_hit=miss(maximum);var straight=false;
    var throughput=vec3<f32>(1.0);var radiance=vec3<f32>(0.0);
    var diffuse_depth=0u;var glossy_depth=0u;
    var anchor=thin_empty_anchor();var albedo=vec4<f32>(0.0);var normal=vec4<f32>(0.0);
    // Positive-scene capability requires D/G/RR >= M; no RR survival factor is
    // omitted from joint PDFs because RR is inactive within this finite profile.
    if p.settings.y==0u || p.settings.y>32u || p.settings.z<p.settings.y
        || p.settings.w<p.settings.y || p.misc.x<p.settings.y {
        return thin_failure_sample(albedo,normal,THIN_PATH_INPUT);
    }
    for(var depth=0u;depth<p.settings.y;depth++) {
        let hit=trace_scene_interval(ray,maximum,depth>0u,window);
        if straight && hit.kind!=0u {
            if hit.distance<previous_hit.distance || (hit.distance==previous_hit.distance && hit.instance==previous_hit.instance && hit.triangle==previous_hit.triangle) {
                return thin_failure_sample(albedo,normal,THIN_PATH_QUERY);
            }
            if hit.distance==previous_hit.distance {
                return thin_failure_sample(albedo,normal,THIN_PATH_COINCIDENT);
            }
        }
        if hit.kind==0u {
            if depth==0u && p.state.w!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,0u);}
            var pl=0.0;if anchor.continuous!=0u {pl=environment_probability()*environment_pdf(ray.direction);}
            let weight=thin_bsdf_endpoint_weight(anchor,pl,p.settings.y);
            if weight.failure_mask!=0u {return thin_failure_sample(albedo,normal,weight.failure_mask);}
            let physical=thin_endpoint_physical(throughput,environment_radiance(ray.direction));
            if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
            let added=thin_radiance_add(radiance,physical.value,weight.value);
            if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
            radiance=added.value;break;
        }
        if hit.kind==2u {
            let light=load_light(hit.light);
            if dot(cross(light.p1.xyz,light.p2.xyz),-ray.direction)>0.0 {
                var pl=0.0;if anchor.continuous!=0u {pl=thin_anchor_emissive_pdf(anchor,hit,ray);}
                let weight=thin_bsdf_endpoint_weight(anchor,pl,p.settings.y);
                if weight.failure_mask!=0u {return thin_failure_sample(albedo,normal,weight.failure_mask);}
                let physical=thin_endpoint_physical(throughput,light.emission.xyz);
                if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
                let added=thin_radiance_add(radiance,physical.value,weight.value);
                if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
                radiance=added.value;
            }
            break;
        }
        let s=surface(hit,ray);let wo=-ray.direction;
        if depth==0u {albedo=vec4<f32>(clamp(s.base,vec3<f32>(0.0),vec3<f32>(1.0)),1.0);normal=vec4<f32>(s.normal,0.0);}
        if any(s.emission>vec3<f32>(0.0)) {
            var pl=0.0;if anchor.continuous!=0u {pl=thin_anchor_emissive_pdf(anchor,hit,ray);}
            let weight=thin_bsdf_endpoint_weight(anchor,pl,p.settings.y);
            if weight.failure_mask!=0u {return thin_failure_sample(albedo,normal,weight.failure_mask);}
            let physical=thin_endpoint_physical(throughput,s.emission);
            if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
            let added=thin_radiance_add(radiance,physical.value,weight.value);
            if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
            radiance=added.value;
        }
        let material=load_material(load_instance(hit.instance).header.y);
        let enabled=thin_active_material(material);
        let factor=select(0.0,material.extension_factors.x,enabled);
        let eta=material.specular_color.w;
        let allow_diffuse=diffuse_depth<p.settings.z;let allow_glossy=glossy_depth<p.settings.w;
        if !allow_diffuse && !allow_glossy {break;}
        let bsdf=prepare_thin_bsdf(s,wo,factor,eta,allow_diffuse,allow_glossy);
        if bsdf.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
        let group=2u+4u*depth;
        let direct=sample_light(s.position,sample_group(key,SAMPLE_BEAUTY,group,p.sampling.x));
        if !thin_finite(direct.pdf) || thin_bsdf_negative(direct.pdf) {
            return thin_failure_sample(albedo,normal,THIN_PATH_INPUT);
        }
        if direct.pdf>0.0 && any(direct.radiance>vec3<f32>(0.0)) {
            let evaluated=evaluate_prepared_thin_bsdf(s,bsdf,wo,direct.direction);
            if evaluated.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
            let b=evaluated.bsdf;
            if b.pdf>0.0 && dot(s.normal,direct.direction)>0.0 && any(b.value>vec3<f32>(0.0)) {
                let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
                let shadow_ray=point_ray(s.position+s.geometric*epsilon,direct.direction,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
                let shadow=thin_optical_shadow(shadow_ray,max(0.0,direct.distance-2.0*epsilon),depth,p.settings.y);
                if shadow.failure_mask!=0u {return thin_failure_sample(albedo,normal,shadow.failure_mask);}
                var connection=thin_empty_anchor();connection.position=s.position;connection.depth=depth;connection.continuous=1u;
                let pdf=thin_positive_log2(b.pdf);
                if pdf.valid==0u {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}
                connection.base_log2_pdf=pdf.value;
                if all(shadow.transmittance==vec3<f32>(0.0)) { /* finite zero contribution */ }
                else {
                    let physical=thin_nee_physical(throughput,b.value,direct.radiance,shadow.transmittance,dot(s.normal,direct.direction),direct.pdf);
                    if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
                    // Physical Tr was multiplied exactly once inside the checked
                    // channel product, after testing all zero-support factors.
                    let weight=thin_mis_weights(connection,direct.pdf,direct.delta,shadow,p.settings.y);
                    if weight.failure_mask!=0u {return thin_failure_sample(albedo,normal,weight.failure_mask);}
                    let added=thin_radiance_add(radiance,physical.value,weight.weights.x);
                    if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
                    radiance=added.value;
                }
            }
        }
        if depth+1u>=p.settings.y {break;}
        let random=sample_group(key,SAMPLE_BEAUTY,group+1u,p.sampling.x);
        let selector=u32(random.x*16777216.0);
        let sampled=sample_prepared_thin_bsdf(s,bsdf,wo,selector,random.yz);
        if sampled.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
        let b=sampled.sample;
        if b.pdf<=0.0 {break;}
        if b.glossy {glossy_depth++;}else{diffuse_depth++;}
        for(var c=0u;c<3u;c++) {
            let product=thin_bsdf_checked_product(throughput[c],b.weight[c]);
            throughput[c]=product.value;
            if product.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}
        }
        if !all(throughput<vec3<f32>(1e25)) || !all(throughput>=vec3<f32>(0.0)) {
            return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);
        }
        // Exact zero energy is normal termination, before irrelevant later faults.
        if all(throughput==vec3<f32>(0.0)) {break;}
        anchor=thin_anchor_after_sample(anchor,s.position,depth,sampled);
        if anchor.failure_mask!=0u {return thin_failure_sample(albedo,normal,anchor.failure_mask);}
        if enabled && sampled.family==3u {
            // Retain the ray origin, direction, differential footprint and maximum.
            // Global t keeps the nearest next representable/coincident layer visible.
            window=RayInterval(hit.distance,hit.instance,hit.triangle,hit.distance);
            previous_hit=hit;straight=true;
        }else{
            let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
            ray=point_ray(s.position+s.geometric*epsilon,safe_normalize(b.direction),sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));
            maximum=FAR;window=ray_interval_none();straight=false;
        }
    }
    return ThinPathSample(vec4<f32>(radiance,1.0),albedo,normal,0u);
}

// A directly illuminated unit-albedo Lambert receiver: two radiance-luma
// estimators Y(E)/PI and coverage; host readback averages over all primary samples.
// Single light sampling has no BSDF counterpart, so its MIS weight is exactly one.
// The independent domain never advances beauty RNG or changes Blend coverage.
fn receiver_statistics(ray:Ray,key:SampleKey)->vec4<f32> {
    if p.catcher.y==0.0 || ray.direction.y>=-1e-12 || ray.origin.y<p.catcher.x {return vec4<f32>(0.0);}
    let distance=(p.catcher.x-ray.origin.y)/ray.direction.y;
    if distance<=0.0 || distance>=primary_maximum(ray.direction) {return vec4<f32>(0.0);}
    let position=ray.origin+distance*ray.direction;
    if any((bitcast<vec3<u32>>(position)&vec3<u32>(0x7f800000u))==vec3<u32>(0x7f800000u)) {return vec4<f32>(0.0,0.0,0.0,1.0);}
    let direct=sample_light(position,sample_group(key,SAMPLE_RECEIVER,0u,p.sampling.x));
    var result=vec4<f32>(0.0,0.0,1.0,0.0);
    if (bitcast<u32>(direct.pdf)&0x7f800000u)==0x7f800000u || direct.pdf<0.0
        || any((bitcast<vec3<u32>>(direct.direction)&vec3<u32>(0x7f800000u))==vec3<u32>(0x7f800000u)) {return vec4<f32>(0.0,0.0,0.0,1.0);}
    if direct.pdf==0.0 || direct.direction.y<=0.0 {return result;}
    let weight=luminance(direct.radiance)*direct.direction.y/(PI*direct.pdf);
    if !(weight>=0.0 && weight<1e25) {return vec4<f32>(0.0,0.0,0.0,1.0);}
    let epsilon=max(p.environment.w,max(max(abs(position.x),abs(position.y)),abs(position.z))*2e-6);
    let shadow=point_ray(position+vec3<f32>(0.0,epsilon,0.0),direct.direction,sample_seed(key,SAMPLE_RECEIVER_SHADOW,0u));
    result.x=weight;
    if shadow_scene(shadow,max(0.0,direct.distance-2.0*epsilon)) {result.y=weight;}
    return result;
}
// Float guides are accumulated only with valid beauty samples. Normal sums retain
// length lost to subpixel mixing; do not re-normalize the pixel mean.
@compute @workgroup_size(64) fn trace_main(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=p.image.w {return;}let index=p.image.z+id.x;if index>=p.image.x*p.image.y {return;}
    var pixel=pixels[index];if pixel.count.y!=p.state.x {pixel=Pixel(vec4<f32>(0.0),vec4<u32>(0u,p.state.x,0u,0u),vec4<f32>(0.0),vec4<f32>(0.0),vec4<f32>(0.0));}
    if pixel.count.x>=16777216u {return;}
    let pixel_xy=vec2<u32>(index%p.image.x,index/p.image.x);
    let key=SampleKey(pixel_xy,pixel.count.x,p.settings.x);
    let jitter=sample_group(key,SAMPLE_BEAUTY,0u,p.sampling.x).xy;
    let xy=vec2<f32>(pixel_xy)+jitter;
    let screen=xy/vec2<f32>(p.image.xy)*2.0-vec2<f32>(1.0);
    // Candidate coverage uses an independent counter domain; it never consumes beauty dimensions.
    let ray=primary_ray(screen,sample_seed(key,SAMPLE_PRIMARY_ALPHA,0u));let direction=ray.direction;var value:vec4<f32>;var failure_mask=0u;
    var albedo=vec4<f32>(0.0);var normal=vec4<f32>(0.0);
    if p.state.z==0u {
        if !CELL_THIN_TRANSPORT {let sample=integrate(ray,key);value=sample.value;albedo=sample.albedo;normal=sample.normal;}
        else {let sample=integrate_mixed_thin(ray,key);value=sample.value;albedo=sample.albedo;normal=sample.normal;failure_mask=sample.failure_mask;}
    }
    else {
        let hit=trace_scene(ray,primary_maximum(ray.direction),false);value=vec4<f32>(0.0,0.0,0.0,1.0);
        if hit.kind!=0u {
            if p.state.z==1u {
                var normal:vec3<f32>;if hit.kind==1u {normal=surface(hit,ray).normal;}else{let light=load_light(hit.light);normal=safe_normalize(cross(light.p1.xyz,light.p2.xyz));if dot(normal,direction)>0.0 {normal=-normal;}}
                value=vec4<f32>(normal*0.5+vec3<f32>(0.5),1.0);
            } else {value=vec4<f32>(vec3<f32>(1.0-exp(-hit.distance/p.forward.w)),1.0);}
        }
    }
    if failure_mask!=0u {
        pixel.count.w|=failure_mask;pixel.count.z=min(pixel.count.z+1u,255u);
    }else if all(value>=vec4<f32>(0.0)) && all(value<vec4<f32>(1e25))
        && all(albedo>=vec4<f32>(0.0)) && all(albedo<=vec4<f32>(1.0))
        && all(abs(normal.xyz)<=vec3<f32>(1.000001)) {
        pixel.sum+=value;pixel.albedo+=albedo;pixel.normal+=normal;
        if p.state.z==0u && value.w==0.0 && p.catcher.y!=0.0 {
            let receiver=receiver_statistics(ray,key);
            pixel.catcher+=vec4<f32>(receiver.xyz,0.0);
            if receiver.w!=0.0 {
                pixel.count.z=min(pixel.count.z+1u,255u);
            }
        }
    }else{
        pixel.count.z=min(pixel.count.z+1u,255u);
        if CELL_THIN_TRANSPORT {pixel.count.w|=THIN_PATH_NUMERIC;}
    }
    pixel.count.x++;pixels[index]=pixel;
}
// Fixed-address sampling. Four-dimensional direction numbers are mathematical data
// from Burley 2020 supplemental materials; index shuffle and nested scrambling
// follow the paper's base-two construction. No sample count, epoch or wall clock.
struct SampleKey { pixel:vec2<u32>, index:u32, seed:u32 }
const SAMPLE_BEAUTY:u32=0u;
const SAMPLE_PRIMARY_ALPHA:u32=1u;
const SAMPLE_SHADOW_ALPHA:u32=2u;
const SAMPLE_CONTINUATION_ALPHA:u32=3u;
const SAMPLE_RECEIVER:u32=4u;
const SAMPLE_RECEIVER_SHADOW:u32=5u;
const SAMPLE_DIRECTIONS:array<vec4<u32>,32> = array<vec4<u32>,32>(
    vec4<u32>(0x80000000u, 0x80000000u, 0x80000000u, 0x80000000u),
    vec4<u32>(0x40000000u, 0xc0000000u, 0xc0000000u, 0xc0000000u),
    vec4<u32>(0x20000000u, 0xa0000000u, 0x60000000u, 0x20000000u),
    vec4<u32>(0x10000000u, 0xf0000000u, 0x90000000u, 0x50000000u),
    vec4<u32>(0x08000000u, 0x88000000u, 0xe8000000u, 0xf8000000u),
    vec4<u32>(0x04000000u, 0xcc000000u, 0x5c000000u, 0x74000000u),
    vec4<u32>(0x02000000u, 0xaa000000u, 0x8e000000u, 0xa2000000u),
    vec4<u32>(0x01000000u, 0xff000000u, 0xc5000000u, 0x93000000u),
    vec4<u32>(0x00800000u, 0x80800000u, 0x68800000u, 0xd8800000u),
    vec4<u32>(0x00400000u, 0xc0c00000u, 0x9cc00000u, 0x25400000u),
    vec4<u32>(0x00200000u, 0xa0a00000u, 0xee600000u, 0x59e00000u),
    vec4<u32>(0x00100000u, 0xf0f00000u, 0x55900000u, 0xe6d00000u),
    vec4<u32>(0x00080000u, 0x88880000u, 0x80680000u, 0x78080000u),
    vec4<u32>(0x00040000u, 0xcccc0000u, 0xc09c0000u, 0xb40c0000u),
    vec4<u32>(0x00020000u, 0xaaaa0000u, 0x60ee0000u, 0x82020000u),
    vec4<u32>(0x00010000u, 0xffff0000u, 0x90550000u, 0xc3050000u),
    vec4<u32>(0x00008000u, 0x80008000u, 0xe8808000u, 0x208f8000u),
    vec4<u32>(0x00004000u, 0xc000c000u, 0x5cc0c000u, 0x51474000u),
    vec4<u32>(0x00002000u, 0xa000a000u, 0x8e606000u, 0xfbea2000u),
    vec4<u32>(0x00001000u, 0xf000f000u, 0xc5909000u, 0x75d93000u),
    vec4<u32>(0x00000800u, 0x88008800u, 0x6868e800u, 0xa0858800u),
    vec4<u32>(0x00000400u, 0xcc00cc00u, 0x9c9c5c00u, 0x914e5400u),
    vec4<u32>(0x00000200u, 0xaa00aa00u, 0xeeee8e00u, 0xdbe79e00u),
    vec4<u32>(0x00000100u, 0xff00ff00u, 0x5555c500u, 0x25db6d00u),
    vec4<u32>(0x00000080u, 0x80808080u, 0x8000e880u, 0x58800080u),
    vec4<u32>(0x00000040u, 0xc0c0c0c0u, 0xc0005cc0u, 0xe54000c0u),
    vec4<u32>(0x00000020u, 0xa0a0a0a0u, 0x60008e60u, 0x79e00020u),
    vec4<u32>(0x00000010u, 0xf0f0f0f0u, 0x9000c590u, 0xb6d00050u),
    vec4<u32>(0x00000008u, 0x88888888u, 0xe8006868u, 0x800800f8u),
    vec4<u32>(0x00000004u, 0xccccccccu, 0x5c009c9cu, 0xc00c0074u),
    vec4<u32>(0x00000002u, 0xaaaaaaaau, 0x8e00eeeeu, 0x200200a2u),
    vec4<u32>(0x00000001u, 0xffffffffu, 0xc5005555u, 0x50050093u),
);
fn sample_base(key:SampleKey,domain:u32)->u32 {
    var seed=hash(key.seed^0x51633e2du);
    seed=hash(seed^hash(key.pixel.x+0x68bc21ebu));
    seed=hash(seed^hash(key.pixel.y+0x02e5be93u));
    return hash(seed^hash(domain+0x967a889bu));
}
// Counter domain remains independent of the low-discrepancy profile. Used for
// variable-count alpha candidates, with instance/triangle identity added at hit.
fn sample_seed(key:SampleKey,domain:u32,dimension:u32)->u32 {
    return hash(sample_base(key,domain)^hash(key.index+0x9e3779b9u)^hash(dimension+0x7f4a7c15u));
}
fn sample_permute(value:u32,seed:u32)->u32 {
    var x=value+seed;
    x^=x*0x6c50b47cu; x^=x*0xb82f1e52u;
    x^=x*0xc7afe638u; x^=x*0x8d22f6e6u;
    return x;
}
fn sample_nested(value:u32,seed:u32)->u32 {
    return reverseBits(sample_permute(reverseBits(value),seed));
}
fn sample_combine(seed:u32,value:u32)->u32 {
    return seed^(value+(seed<<6u)+(seed>>2u));
}
fn sample_group_bits(key:SampleKey,domain:u32,group:u32,profile:u32)->vec4<u32> {
    if profile==0u {
        let d=group*4u;
        return vec4<u32>(sample_seed(key,domain,d),sample_seed(key,domain,d+1u),
            sample_seed(key,domain,d+2u),sample_seed(key,domain,d+3u));
    }
    // The same group seed shuffles the index for all four dimensions. Each
    // value then has a distinct nested scramble. Changing index never reseeds.
    let seed=hash(sample_base(key,domain)^hash(group+0x7f4a7c15u));
    var index=sample_nested(key.index,seed); var value=vec4<u32>(0u); var bit=0u;
    loop {
        if (index&1u)!=0u {value^=SAMPLE_DIRECTIONS[bit];}
        index>>=1u; bit++;
        if index==0u || bit==32u {break;}
    }
    return vec4<u32>(sample_nested(value.x,sample_combine(seed,0u)),
        sample_nested(value.y,sample_combine(seed,1u)),sample_nested(value.z,sample_combine(seed,2u)),
        sample_nested(value.w,sample_combine(seed,3u)));
}
fn sample_bits(key:SampleKey,domain:u32,dimension:u32,profile:u32)->u32 {
    return sample_group_bits(key,domain,dimension/4u,profile)[dimension%4u];
}
fn sample_group(key:SampleKey,domain:u32,group:u32,profile:u32)->vec4<f32> {
    return vec4<f32>(sample_group_bits(key,domain,group,profile)>>vec4<u32>(8u))*(1.0/16777216.0);
}
fn sample_1d(key:SampleKey,domain:u32,dimension:u32,profile:u32)->f32 {
    return f32(sample_bits(key,domain,dimension,profile)>>8u)*(1.0/16777216.0);
}
// Plain f, solid-angle mixture PDF, and a separate discrete mirror event.
// GGX uses uncorrelated Smith G1(wo)*G1(wi), matching the generated albedo LUT.
// Compensation is a reciprocal Kulla/Conty-style separable lobe, not a
// microsurface random walk. Its colored Fresnel factor is a geometric series.
struct BsdfState {
    f0:vec3<f32>, f90:f32, ms:vec3<f32>, diffuse:vec3<f32>,
    // coupling = outgoing scalar T, hemisphere scalar T, dominant dielectric F0, dominant MS.
    outgoing:vec4<f32>, outgoing_loss:vec4<f32>, coupling:vec4<f32>, probability:vec3<f32>, ms_log:f32, is_delta:bool
}
struct BsdfSample { direction:vec3<f32>, weight:vec3<f32>, pdf:f32, delta:bool, glossy:bool }
fn schlick_complement(mu:f32)->f32 {
    let x=clamp(mu,0.0,1.0);
    // 1-(1-x)^5 in a form that retains small positive grazing residuals.
    return clamp(x*(5.0+x*(-10.0+x*(10.0+x*(-5.0+x)))),0.0,1.0);
}
fn fresnel(f0:vec3<f32>,f90:vec3<f32>,cosine:f32)->vec3<f32> {return f0+(f90-f0)*pow(clamp(1.0-cosine,0.0,1.0),5.0);}
fn ggx_d(noh:f32,alpha:f32)->f32 {
    let a2=alpha*alpha;
    // Equivalent form avoids subtracting near-equal floats near the smooth peak.
    let d=max(1.0-noh*noh,0.0)+a2*noh*noh;
    return a2/(PI*d*d);
}
fn smith_g1(nov:f32,alpha:f32)->f32 {return 2.0*nov/(nov+sqrt(alpha*alpha+(1.0-alpha*alpha)*nov*nov));}
fn smooth_bsdf(s:Surface)->bool {return s.roughness*s.roughness<0.001;}
// Losses are interpolated before moments near one round to f32. Reconstructing
// 1-E afterwards can erase positive MS support or amplify point-value error.
// loss = (1-E, E-B, 1-Eavg, Eavg-Bavg), using the same stored coefficients.
struct BsdfEnergy { moments:vec4<f32>, loss:vec4<f32> }
fn energy_loss(value:vec2<f32>)->vec2<f32> {return vec2<f32>(1.0-value.x,value.x-value.y);}
fn bsdf_energy_sample(roughness:f32,mu:f32)->BsdfEnergy {
    let alpha=max(roughness*roughness,0.001);
    let row=clamp(log2(alpha/0.001)*(128.0/9.965784284662087),0.0,128.0);let r=min(u32(row),127u);
    let coordinate=clamp(log2(max(mu,1e-6)/1e-6)*(128.0/19.931568569324174),0.0,128.0);let c=min(u32(coordinate),127u);
    let a=exp2(-19.931568569324174+f32(c)*(19.931568569324174/128.0));
    let b=exp2(-19.931568569324174+f32(c+1u)*(19.931568569324174/128.0));
    let t=clamp((mu-a)/(b-a),0.0,1.0);
    let offset=p.env.w+r*129u+c;
    let low0=bsdf_table_texel(offset).xy;let low1=bsdf_table_texel(offset+1u).xy;
    let high0=bsdf_table_texel(offset+129u).xy;let high1=bsdf_table_texel(offset+130u).xy;
    let directional=mix(mix(low0,low1,t),mix(high0,high1,t),row-f32(r));
    let directional_loss=mix(mix(energy_loss(low0),energy_loss(low1),t),
                             mix(energy_loss(high0),energy_loss(high1),t),row-f32(r));
    // Hemisphere averages are constant across each cosine row. Interpolating them
    // through mu adds direction-dependent rounding, amplified by the small 1-Eavg
    // denominator near the smooth limit, and breaks BSDF reciprocity.
    let average_offset=p.env.w+r*129u;
    let average_low=bsdf_table_texel(average_offset).zw;
    let average_high=bsdf_table_texel(average_offset+129u).zw;
    let average=average_low+(average_high-average_low)*(row-f32(r));
    let loss_low=energy_loss(average_low);let loss_high=energy_loss(average_high);
    let average_loss=loss_low+(loss_high-loss_low)*(row-f32(r));
    return BsdfEnergy(vec4<f32>(directional,average),vec4<f32>(directional_loss,average_loss));
}
fn bsdf_energy(roughness:f32,mu:f32)->vec4<f32> {return bsdf_energy_sample(roughness,mu).moments;}
fn multiple_scatter(f0:vec3<f32>,f90:vec3<f32>,average_energy:f32)->vec3<f32> {
    let average=f0+(f90-f0)/21.0;
    let denominator=(vec3<f32>(1.0)-average)+average*average_energy;
    return clamp(average*average*average_energy/max(denominator,vec3<f32>(1e-8)),vec3<f32>(0.0),vec3<f32>(1.0));
}
fn bsdf_reflectance(f0:vec3<f32>,f90:vec3<f32>,ms:vec3<f32>,energy:vec2<f32>)->vec3<f32> {
    return clamp(f0*energy.x+(f90-f0)*energy.y+ms*(1.0-energy.x),vec3<f32>(0.0),vec3<f32>(1.0));
}
fn dielectric_transmittance(f0:f32,f90:f32,ms:f32,energy:vec2<f32>,loss:vec2<f32>)->f32 {
    // Nonnegative decomposition of 1-R. Avoid subtracting a rounded R close to 1.
    return clamp((1.0-f90)*energy.x+(f90-f0)*loss.y+(1.0-ms)*loss.x,0.0,1.0);
}
fn smooth_dielectric_transmittance(f0:f32,f90:f32,mu:f32)->f32 {
    return (1.0-f90)+(f90-f0)*schlick_complement(mu);
}
fn positive_energy_proxy(energy:vec3<f32>)->f32 {
    let value=luminance(energy);
    return select(max(max(energy.x,energy.y),energy.z),value,value>0.0);
}
fn quantized_lobe_probabilities(weights:vec3<f32>)->vec3<f32> {
    let total=weights.x+weights.y+weights.z;
    if total<=0.0 {return vec3<f32>(0.0);}
    // A single active family owns the full selector domain exactly. Even x/x
    // can round below one through a backend's reciprocal multiplication; no
    // later active family would receive that last bin in the general branch.
    if weights.y==0.0 && weights.z==0.0 {return vec3<f32>(1.0,0.0,0.0);}
    let p=weights/total;let bins=16777216.0;
    let has_y=select(0.0,1.0,weights.y>0.0);let has_z=select(0.0,1.0,weights.z>0.0);
    var x=0.0;var y=0.0;var z=0.0;
    if weights.x>0.0 {x=clamp(round(p.x*bins),1.0,bins-has_y-has_z);}
    if weights.y>0.0 {
        if weights.z>0.0 {y=clamp(round(p.y*bins),1.0,bins-x-1.0);}
        else {y=bins-x;}
    }
    if weights.z>0.0 {z=bins-x-y;}
    return vec3<f32>(x,y,z)*(1.0/16777216.0);
}
// Exactly 15,938,355 of the u24 selector bins; derive the remaining mass
// from this value rather than an independently rounded 0.05 literal.
const MS_HORIZON_MASS:f32=15938355.0/16777216.0;
fn stable_expm1_nonnegative(z:f32)->f32 {
    // Degree-six series: at z<=1/8 its analytic relative remainder is below
    // 8e-10, before f32 operation rounding. Positive first bins do not cancel.
    if z<=0.125 {return z*(1.0+z*(0.5+z*(1.0/6.0+z*(1.0/24.0+z*(1.0/120.0+z/720.0)))));}
    return exp(z)-1.0;
}
fn ms_proposal_pdf(alpha:f32,log_norm:f32,mu:f32)->f32 {
    let cosine=max(mu,0.0)/PI;
    let horizon=cosine/((alpha*alpha+mu*mu)*log_norm);
    return MS_HORIZON_MASS*horizon+(1.0-MS_HORIZON_MASS)*cosine;
}
fn sample_ms_cosine(alpha:f32,log_norm:f32,u:f32)->f32 {
    if u<MS_HORIZON_MASS {
        let remapped=clamp(u/MS_HORIZON_MASS,0.0,1.0);
        return clamp(alpha*sqrt(stable_expm1_nonnegative(remapped*log_norm)),0.0,1.0);
    }
    let remapped=clamp((u-MS_HORIZON_MASS)/(1.0-MS_HORIZON_MASS),0.0,1.0);
    return sqrt(max(1.0-remapped,0.0));
}
fn prepare_bsdf(s:Surface,wo:vec3<f32>,allow_diffuse:bool,allow_glossy:bool)->BsdfState {
    let is_delta=smooth_bsdf(s);let mu=clamp(dot(s.normal,wo),0.0,1.0);
    var e:vec4<f32>;var loss:vec4<f32>;var ms_log=0.0;var dielectric_ms=vec3<f32>(0.0);var metal_ms=vec3<f32>(0.0);
    if is_delta {e=vec4<f32>(1.0,pow(1.0-mu,5.0),1.0,1.0/21.0);loss=vec4<f32>(0.0,schlick_complement(mu),0.0,20.0/21.0);}
    else {
        let sampled=bsdf_energy_sample(s.roughness,mu);e=sampled.moments;loss=sampled.loss;
        // One log per rough prepared state, shared by NEE/evaluate and sampling.
        // Compute even when the production MS PMF is zero, so an independent
        // legal alternative mixture can still use this normalized proposal.
        let alpha=max(s.roughness*s.roughness,0.001);ms_log=log(1.0+1.0/(alpha*alpha));
        dielectric_ms=multiple_scatter(s.dielectric_f0,vec3<f32>(s.dielectric_f90),e.z);
        metal_ms=multiple_scatter(s.base,vec3<f32>(1.0),e.z);
    }
    // SS is linear in its endpoints. MS is nonlinear and must be evaluated
    // independently before mixing physical dielectric and metal lobes.
    let dielectric=1.0-s.metallic;
    let f0=dielectric*s.dielectric_f0+s.metallic*s.base;
    let f90=vec3<f32>(dielectric*s.dielectric_f90+s.metallic);
    let ms=dielectric*dielectric_ms+s.metallic*metal_ms;
    let dominant=max(max(s.dielectric_f0.x,s.dielectric_f0.y),s.dielectric_f0.z);
    let dominant_ms=max(max(dielectric_ms.x,dielectric_ms.y),dielectric_ms.z);
    var to=dielectric_transmittance(dominant,s.dielectric_f90,dominant_ms,e.xy,loss.xy);
    var ta=dielectric_transmittance(dominant,s.dielectric_f90,dominant_ms,e.zw,loss.zw);
    if is_delta {
        to=smooth_dielectric_transmittance(dominant,s.dielectric_f90,mu);
        ta=(1.0-s.dielectric_f90)+(s.dielectric_f90-dominant)*(20.0/21.0);
    }
    let diffuse=s.base*dielectric;
    var weights=vec3<f32>(0.0);
    if allow_glossy {weights.x=positive_energy_proxy(f0*e.x+(f90-f0)*e.y);weights.y=positive_energy_proxy(ms*loss.x);}
    if allow_diffuse && ta>0.0 {weights.z=positive_energy_proxy(diffuse*to);}
    return BsdfState(f0,f90.x,ms,diffuse,e,loss,vec4<f32>(to,ta,dominant,dominant_ms),quantized_lobe_probabilities(weights),ms_log,is_delta);
}
fn evaluate_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,wi:vec3<f32>,allow_diffuse:bool,allow_glossy:bool)->Bsdf {
    let nov=dot(s.normal,wo);let nol=dot(s.normal,wi);
    if nov<=0.0 || nol<=0.0 || dot(s.geometric,wi)<=0.0 {return Bsdf(vec3<f32>(0.0),0.0);}
    var incoming:vec4<f32>;var incoming_loss:vec4<f32>;
    if state.is_delta {incoming=vec4<f32>(1.0,pow(1.0-nol,5.0),1.0,1.0/21.0);incoming_loss=vec4<f32>(0.0,schlick_complement(nol),0.0,20.0/21.0);}
    else {let sampled=bsdf_energy_sample(s.roughness,nol);incoming=sampled.moments;incoming_loss=sampled.loss;}
    var value=vec3<f32>(0.0);var specular_pdf=0.0;var multiple_pdf=0.0;
    if allow_diffuse && state.coupling.y>0.0 {
        var ti=dielectric_transmittance(state.coupling.z,s.dielectric_f90,state.coupling.w,incoming.xy,incoming_loss.xy);
        if state.is_delta {ti=smooth_dielectric_transmittance(state.coupling.z,s.dielectric_f90,nol);}
        value+=state.diffuse*(state.coupling.x*ti/(PI*state.coupling.y));
    }
    if allow_glossy && !state.is_delta {
        let h=safe_normalize(wo+wi);let noh=max(dot(s.normal,h),0.0);let voh=max(dot(wo,h),0.0);
        let alpha=max(s.roughness*s.roughness,0.001);let d=ggx_d(noh,alpha);let gv=smith_g1(nov,alpha);
        value+=fresnel(state.f0,vec3<f32>(state.f90),voh)*d*gv*smith_g1(nol,alpha)/(4.0*nov*nol);
        value+=state.ms*state.outgoing_loss.x*incoming_loss.x/(PI*max(state.outgoing_loss.z,1e-8));
        specular_pdf=d*gv/(4.0*nov);
        multiple_pdf=ms_proposal_pdf(alpha,state.ms_log,nol);
    }
    return Bsdf(value,state.probability.x*specular_pdf+state.probability.y*multiple_pdf+state.probability.z*nol/PI);
}
fn evaluate_bsdf(s:Surface,wo:vec3<f32>,wi:vec3<f32>,allow_diffuse:bool,allow_glossy:bool)->Bsdf {
    return evaluate_prepared_bsdf(s,prepare_bsdf(s,wo,allow_diffuse,allow_glossy),wo,wi,allow_diffuse,allow_glossy);
}
// Heitz GGX VNDF: PDF is D(h)*G1(wo)/(4*N.wo) after reflection.
fn sample_visible_ggx(wo:vec3<f32>,alpha:f32,u:vec2<f32>)->vec3<f32> {
    let v=safe_normalize(vec3<f32>(alpha*wo.xy,wo.z));
    let length_squared=v.x*v.x+v.y*v.y;var t1=vec3<f32>(1.0,0.0,0.0);
    if length_squared>1e-20 {t1=vec3<f32>(-v.y,v.x,0.0)*inverseSqrt(length_squared);}
    let t2=cross(v,t1);let r=sqrt(u.x);let phi=2.0*PI*u.y;let a=r*cos(phi);var b=r*sin(phi);
    let weight=0.5*(1.0+v.z);b=(1.0-weight)*sqrt(max(0.0,1.0-a*a))+weight*b;
    let nh=a*t1+b*t2+sqrt(max(0.0,1.0-a*a-b*b))*v;
    return safe_normalize(vec3<f32>(alpha*nh.xy,max(0.0,nh.z)));
}
fn sample_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,allow_diffuse:bool,allow_glossy:bool,lobe:f32,u:vec2<f32>)->BsdfSample {
    let frame=basis(s.normal);
    let single=lobe<state.probability.x;
    let glossy=lobe<state.probability.x+state.probability.y;
    var wi:vec3<f32>;
    if single && state.is_delta {
        wi=reflect(-wo,s.normal);
        if dot(s.geometric,wi)<=0.0 {return BsdfSample(wi,vec3<f32>(0.0),0.0,true,true);}
        return BsdfSample(wi,fresnel(state.f0,vec3<f32>(state.f90),dot(s.normal,wo))/state.probability.x,state.probability.x,true,true);
    }
    if single {let h=frame*sample_visible_ggx(transpose(frame)*wo,max(s.roughness*s.roughness,0.001),u);wi=reflect(-wo,h);}
    else if glossy {
        let mu=sample_ms_cosine(max(s.roughness*s.roughness,0.001),state.ms_log,u.x);
        let radius=sqrt(max(0.0,1.0-mu*mu));let phi=2.0*PI*u.y;
        wi=frame*vec3<f32>(radius*cos(phi),radius*sin(phi),mu);
    }
    else {let r=sqrt(u.x);let phi=2.0*PI*u.y;wi=frame*vec3<f32>(r*cos(phi),r*sin(phi),sqrt(max(0.0,1.0-u.x)));}
    let b=evaluate_prepared_bsdf(s,state,wo,wi,allow_diffuse,allow_glossy);
    if b.pdf<=0.0 {return BsdfSample(wi,vec3<f32>(0.0),0.0,false,glossy);}
    return BsdfSample(wi,b.value*(max(dot(s.normal,wi),0.0)/b.pdf),b.pdf,false,glossy);
}
// Independent T2a math only. Not included in the production opaque integrator.
// Scalar unpolarized convention: average interface s/p before the sheet series.
struct ThinScalarPair { reflection:f32, transmission:f32, valid:u32 }
struct ThinFourPmf { bins:vec4<u32>, valid:u32 }
const THIN_SELECTOR_BINS:u32=16777216u;
const THIN_NO_FAMILY:u32=0xffffffffu;

fn thin_finite(value:f32)->bool {
    return (bitcast<u32>(value)&0x7f800000u)!=0x7f800000u;
}
fn thin_positive_bits(value:f32)->bool {
    let bits=bitcast<u32>(value);
    return (bits&0x80000000u)==0u && (bits&0x7fffffffu)!=0u;
}
fn thin_scalar_fresnel(ior:f32,signed_cosine:f32)->ThinScalarPair {
    if !thin_finite(ior) || !thin_finite(signed_cosine)
        || !(ior==0.0 || (ior>=1.0 && ior<=4.0)) || abs(signed_cosine)>1.0 {
        return ThinScalarPair(0.0,0.0,0u);
    }
    // The existing IOR-zero marker means infinite-IOR reflection, not eta=1.
    if ior==0.0 {return ThinScalarPair(1.0,0.0,1u);}
    // Index matching must precede the grazing branch: eta=1,c=0 is no interface.
    if ior==1.0 {return ThinScalarPair(0.0,1.0,1u);}
    let c=abs(signed_cosine);
    if c==0.0 {return ThinScalarPair(1.0,0.0,1u);}
    let inverse=1.0/ior;
    let difference=(1.0-inverse)*(1.0+inverse);
    let ct=sqrt(difference+(c*inverse)*(c*inverse));
    let a_s=c*inverse;let b_s=ct;
    let a_p=c;let b_p=ct*inverse;
    let denominator_s=a_s+b_s;let denominator_p=a_p+b_p;
    if denominator_s<=0.0 || denominator_p<=0.0 {
        return ThinScalarPair(0.0,0.0,0u);
    }
    // Rationalize the near-equal amplitudes. At eta just above one, direct
    // a-b cancellation failed the frozen small-coefficient relative gate.
    var amplitude_s=(a_s-b_s)/denominator_s;
    if abs(a_s-b_s)<=0.5*denominator_s {
        amplitude_s=-difference/(denominator_s*denominator_s);
    }
    let inverse_squared=inverse*inverse;
    var amplitude_p=(a_p-b_p)/denominator_p;
    if abs(a_p-b_p)<=0.5*denominator_p {
        amplitude_p=difference*(c*c*(1.0+inverse_squared)-inverse_squared)
            /(denominator_p*denominator_p);
    }
    let r_s=amplitude_s*amplitude_s;let r_p=amplitude_p*amplitude_p;
    let reflection=0.5*(r_s+r_p);
    // Independent U retains positive grazing residuals when rounded F is one.
    var u_s=1.0-r_s;var u_p=1.0-r_p;
    // Complement is stable when U>=1/2; independent U is required only at
    // higher reflection, where subtracting rounded R could erase grazing T.
    if r_s>0.5 {u_s=4.0*(a_s/denominator_s)*(b_s/denominator_s);}
    if r_p>0.5 {u_p=4.0*(a_p/denominator_p)*(b_p/denominator_p);}
    let transmission=0.5*(u_s+u_p);
    if !thin_finite(reflection) || !thin_finite(transmission)
        || reflection<0.0 || reflection>1.0 || transmission<0.0 || transmission>1.0 {
        // Invalid candidates remain invalid. Preserve their actual values for
        // the standalone raw diagnostic rather than masking the failed range.
        return ThinScalarPair(reflection,transmission,0u);
    }
    // valid checks parameter domain and finite results; it is not an FTZ or
    // relative-error certificate for every representable grazing cosine.
    return ThinScalarPair(reflection,transmission,1u);
}

// Exact common power-of-two proposal scaling. Caller supplies shift=127-maxExp
// in [-127,126]; the greatest normal weight maps to [1,2), sum stays below 8.
// Tiny derived proposal values can be zero here; ORIGINAL input bits continue
// to own positive support and a minimum selector bin in thin_four_pmf.
fn thin_scaled_weight(value:f32,shift:i32)->f32 {
    let bits=bitcast<u32>(value)&0x7fffffffu;
    if bits==0u {return 0.0;}
    let exponent=i32((bits>>23u)&0xffu);let mantissa=bits&0x7fffffu;
    if exponent>0 {
        let shifted_exponent=exponent+shift;
        if shifted_exponent<=0 {return 0.0;} // less than minNormal; far below half a u24 bin
        return bitcast<f32>((u32(shifted_exponent)<<23u)|mantissa);
    }
    let power=shift-149;
    // Even the largest subnormal mantissa here is <2^23. If power<-126,
    // scaled value <2^-104 and its expected u24 mass <2^-80. Keep support below.
    if power < -126 {return 0.0;}
    let scale=bitcast<f32>(u32(power+127)<<23u);
    return f32(mantissa)*scale;
}
fn thin_sheet_coefficients(ior:f32,signed_cosine:f32)->ThinScalarPair {
    let single=thin_scalar_fresnel(ior,signed_cosine);
    if single.valid==0u {return single;}
    let denominator=1.0+single.reflection;
    return ThinScalarPair(2.0*single.reflection/denominator,
        single.transmission/denominator,1u);
}

// Pure proposal masses. Physical coefficients are never replaced by these bins.
// Input nonzero bit support survives a scaled tiny weight rounding to zero.
// A multi-family all-subnormal maximum is explicitly unsupported, rather than pretending
// the possibly FTZ division produced a normalized distribution.
fn thin_four_pmf(weights:vec4<f32>)->ThinFourPmf {
    var remaining_families=0u;
    for(var i=0u;i<4u;i++) {
        let bits=bitcast<u32>(weights[i]);
        if !thin_finite(weights[i]) || ((bits&0x80000000u)!=0u && (bits&0x7fffffffu)!=0u) {
            return ThinFourPmf(vec4<u32>(0u),0u);
        }
        if thin_positive_bits(weights[i]) {remaining_families++;}
    }
    if remaining_families==0u {return ThinFourPmf(vec4<u32>(0u),1u);}
    var counts=vec4<u32>(0u);
    if remaining_families==1u {
        for(var i=0u;i<4u;i++) {
            if thin_positive_bits(weights[i]) {counts[i]=THIN_SELECTOR_BINS;}
        }
        return ThinFourPmf(counts,1u);
    }
    let weight_bits=bitcast<vec4<u32>>(weights)&vec4<u32>(0x7fffffffu);
    let maximum=max(max(weight_bits.x,weight_bits.y),max(weight_bits.z,weight_bits.w));
    let maximum_exponent=i32((maximum>>23u)&0xffu);
    if maximum_exponent==0 {
        return ThinFourPmf(vec4<u32>(0u),0u);
    }
    let shift=127-maximum_exponent;
    let scaled=vec4<f32>(thin_scaled_weight(weights.x,shift),thin_scaled_weight(weights.y,shift),
        thin_scaled_weight(weights.z,shift),thin_scaled_weight(weights.w,shift));
    let total=scaled.x+scaled.y+scaled.z+scaled.w;
    if !thin_finite(total) || total<=0.0 {return ThinFourPmf(vec4<u32>(0u),0u);}
    var remaining=THIN_SELECTOR_BINS;
    for(var i=0u;i<4u;i++) {
        if !thin_positive_bits(weights[i]) {continue;}
        remaining_families--;
        var count=remaining;
        if remaining_families>0u {
            let expected=u32(round((scaled[i]/total)*f32(THIN_SELECTOR_BINS)));
            count=clamp(expected,1u,remaining-remaining_families);
        }
        counts[i]=count;remaining-=count;
    }
    return ThinFourPmf(counts,1u);
}
fn thin_four_select(pmf:ThinFourPmf,selector:u32)->u32 {
    if pmf.valid==0u || selector>=THIN_SELECTOR_BINS {return THIN_NO_FAMILY;}
    var end=0u;
    for(var i=0u;i<4u;i++) {
        end+=pmf.bins[i];
        if selector<end {return i;}
    }
    return THIN_NO_FAMILY;
}
// Internal standalone helper. NOT included by the production integrator.
// Dependencies are the real opaque BSDF and the already-qualified ThinScalar.
// Caller qualifies geometry and supplies the formal eta-derived legacy F0;
// this helper does not re-encode authored f64 IOR or prove that relationship.
// selector is a valid u24 value, including on the unchanged opaque branch.
const THIN_BSDF_INPUT:u32=1u;
const THIN_BSDF_MATERIAL:u32=2u;
const THIN_BSDF_MU:u32=4u;
const THIN_BSDF_TINT:u32=8u;
const THIN_BSDF_COEFFICIENT:u32=16u;
const THIN_BSDF_PRODUCT:u32=32u;
const THIN_BSDF_PMF:u32=64u;
const THIN_BSDF_CHOICE:u32=128u;
const THIN_BSDF_OPAQUE_EVENT:u32=4u;
const THIN_BSDF_MIN:f32=1.0/65536.0;
const THIN_BSDF_MIN_MU:f32=1.0/1048576.0;
struct ThinBsdfState {
    opaque:BsdfState, reflection:vec3<f32>, transmission:vec3<f32>,
    diffuse_albedo:vec3<f32>, probability:vec4<f32>, bins:vec4<u32>,
    factor:f32, thin_enabled:u32, fault_mask:u32,
    allow_diffuse:bool, allow_glossy:bool
}
struct ThinBsdfSample { sample:BsdfSample, family:u32, fault_mask:u32 }
struct ThinBsdfEvaluation { bsdf:Bsdf, fault_mask:u32 }
struct ThinBsdfChecked { value:f32, fault_mask:u32 }
fn thin_bsdf_negative(value:f32)->bool {
    let bits=bitcast<u32>(value);
    return (bits&0x80000000u)!=0u && (bits&0x7fffffffu)!=0u;
}
fn thin_bsdf_normal_or_zero(value:f32)->bool {
    let bits=bitcast<u32>(value)&0x7fffffffu;
    return bits==0u || ((bits&0x7f800000u)!=0u && (bits&0x7f800000u)!=0x7f800000u);
}
fn thin_bsdf_checked_product(a:f32,b:f32)->ThinBsdfChecked {
    let value=a*b;
    if !thin_finite(a) || !thin_finite(b) || thin_bsdf_negative(a) || thin_bsdf_negative(b)
        || !thin_finite(value) || thin_bsdf_negative(value) {
        return ThinBsdfChecked(value,THIN_BSDF_COEFFICIENT);
    }
    if thin_positive_bits(a) && thin_positive_bits(b)
        && (!thin_positive_bits(value) || !thin_bsdf_normal_or_zero(value)) {
        return ThinBsdfChecked(value,THIN_BSDF_PRODUCT);
    }
    return ThinBsdfChecked(value,0u);
}
fn thin_bsdf_checked_divide(a:f32,b:f32)->ThinBsdfChecked {
    let value=a/b;
    if !thin_finite(a) || !thin_finite(b) || thin_bsdf_negative(a) || !thin_positive_bits(b)
        || !thin_finite(value) || thin_bsdf_negative(value) {
        return ThinBsdfChecked(value,THIN_BSDF_COEFFICIENT);
    }
    if thin_positive_bits(a) && (!thin_positive_bits(value) || !thin_bsdf_normal_or_zero(value)) {
        return ThinBsdfChecked(value,THIN_BSDF_PRODUCT);
    }
    return ThinBsdfChecked(value,0u);
}
fn thin_bsdf_max_rgb(value:vec3<f32>)->f32 { return max(max(value.x,value.y),value.z); }
fn thin_bsdf_null_sample(direction:vec3<f32>)->BsdfSample {
    return BsdfSample(direction,vec3<f32>(0.0),0.0,false,false);
}
fn prepare_thin_bsdf(s:Surface,wo:vec3<f32>,t:f32,eta:f32,
    allow_diffuse:bool,allow_glossy:bool)->ThinBsdfState {
    var out:ThinBsdfState;
    out.factor=t;out.allow_diffuse=allow_diffuse;out.allow_glossy=allow_glossy;
    // Exact legacy branch, including its original PMF, arithmetic and flags.
    if t==0.0 {
        out.opaque=prepare_bsdf(s,wo,allow_diffuse,allow_glossy);
        return out;
    }
    out.thin_enabled=1u;
    if !thin_finite(t) || !(t==1.0 || (t>=THIN_BSDF_MIN && t<=1.0-THIN_BSDF_MIN))
        || !thin_finite(eta) || !(eta==0.0 || eta==1.0 || (eta>=1.01 && eta<=4.0)) {
        out.fault_mask=THIN_BSDF_INPUT;return out;
    }
    if s.roughness!=0.0 || s.metallic!=0.0 || s.dielectric_f90!=1.0
        || !all(s.dielectric_f0>=vec3<f32>(0.0)) || !all(s.dielectric_f0<=vec3<f32>(1.0))
        || s.dielectric_f0.x!=s.dielectric_f0.y || s.dielectric_f0.y!=s.dielectric_f0.z
        || !all(s.emission==vec3<f32>(0.0)) || !allow_diffuse || !allow_glossy {
        out.fault_mask=THIN_BSDF_MATERIAL;return out;
    }
    let mu=dot(s.normal,wo);
    if !thin_finite(mu) || mu<THIN_BSDF_MIN_MU || mu>1.0 {
        out.fault_mask=THIN_BSDF_MU;return out;
    }
    for(var c=0u;c<3u;c++) {
        if !thin_finite(s.base[c]) || thin_bsdf_negative(s.base[c]) || s.base[c]>1.0
            || (thin_positive_bits(s.base[c]) && s.base[c]<THIN_BSDF_MIN) {
            out.fault_mask=THIN_BSDF_TINT;return out;
        }
    }
    out.opaque=prepare_bsdf(s,wo,true,true);
    let sheet=thin_sheet_coefficients(eta,mu);
    if sheet.valid==0u {out.fault_mask=THIN_BSDF_COEFFICIENT;return out;}
    // A local pure-mirror proposal returns the OLD physical mirror weight
    // directly. Do not copy Fresnel, basis, geometric rules or divide/recover it.
    var mirror=out.opaque;mirror.probability=vec3<f32>(1.0,0.0,0.0);
    let old_r=sample_prepared_bsdf(s,mirror,wo,true,true,0.0,vec2<f32>(0.0)).weight;
    for(var c=0u;c<3u;c++) {
        let old_scaled=thin_bsdf_checked_product(1.0-t,old_r[c]);
        let sheet_scaled=thin_bsdf_checked_product(t,sheet.reflection);
        let trans_scalar=thin_bsdf_checked_product(t,sheet.transmission);
        let trans_color=thin_bsdf_checked_product(trans_scalar.value,s.base[c]);
        let old_d=thin_bsdf_checked_product(out.opaque.diffuse[c],out.opaque.coupling.x);
        let d_scaled=thin_bsdf_checked_product(1.0-t,old_d.value);
        out.reflection[c]=old_scaled.value+sheet_scaled.value;
        out.transmission[c]=trans_color.value;out.diffuse_albedo[c]=d_scaled.value;
        out.fault_mask|=old_scaled.fault_mask|sheet_scaled.fault_mask|trans_scalar.fault_mask
            |trans_color.fault_mask|old_d.fault_mask|d_scaled.fault_mask;
        if !thin_finite(out.reflection[c]) || out.reflection[c]<0.0 || out.reflection[c]>1.0
            || !thin_bsdf_normal_or_zero(out.reflection[c]) {
            out.fault_mask|=THIN_BSDF_COEFFICIENT;
        }
    }
    if out.fault_mask!=0u {return out;}
    // Proposal only. Never replace physical coefficients with quantized masses.
    let pmf=thin_four_pmf(vec4<f32>(thin_bsdf_max_rgb(out.reflection),0.0,
        thin_bsdf_max_rgb(out.diffuse_albedo),thin_bsdf_max_rgb(out.transmission)));
    if pmf.valid==0u {out.fault_mask=THIN_BSDF_PMF;return out;}
    out.bins=pmf.bins;out.probability=vec4<f32>(pmf.bins)*(1.0/16777216.0);
    return out;
}
fn evaluate_prepared_thin_bsdf(s:Surface,state:ThinBsdfState,wo:vec3<f32>,wi:vec3<f32>)->ThinBsdfEvaluation {
    if state.thin_enabled==0u {
        return ThinBsdfEvaluation(evaluate_prepared_bsdf(s,state.opaque,wo,wi,
            state.allow_diffuse,state.allow_glossy),0u);
    }
    if state.fault_mask!=0u {return ThinBsdfEvaluation(Bsdf(vec3<f32>(0.0),0.0),state.fault_mask);}
    if state.probability.z==0.0 {return ThinBsdfEvaluation(Bsdf(vec3<f32>(0.0),0.0),0u);}
    // Classify actual geometric no-support BEFORE any density can underflow.
    let nov=dot(s.normal,wo);let mu=dot(s.normal,wi);let geometric=dot(s.geometric,wi);
    if thin_finite(nov) && thin_finite(mu) && thin_finite(geometric)
        && (nov<=0.0 || mu<=0.0 || geometric<=0.0) {
        return ThinBsdfEvaluation(Bsdf(vec3<f32>(0.0),0.0),0u);
    }
    if !thin_finite(nov) || !thin_finite(mu) || !thin_finite(geometric)
        || nov<THIN_BSDF_MIN_MU || nov>1.0 || mu<THIN_BSDF_MIN_MU || mu>1.0 {
        return ThinBsdfEvaluation(Bsdf(vec3<f32>(0.0),0.0),THIN_BSDF_MU);
    }
    var pure_d=state.opaque;pure_d.probability=vec3<f32>(0.0,0.0,1.0);
    let old=evaluate_prepared_bsdf(s,pure_d,wo,wi,true,true);
    // A legal positive cosine has normal-range pure-D density. Zero here is
    // numeric failure; it is not evidence of geometric no-support.
    if !thin_finite(old.pdf) || old.pdf<=0.0 {
        return ThinBsdfEvaluation(Bsdf(vec3<f32>(0.0),0.0),THIN_BSDF_COEFFICIENT);
    }
    var value:vec3<f32>;var fault_mask=0u;
    for(var c=0u;c<3u;c++) {
        let scaled=thin_bsdf_checked_product(1.0-state.factor,old.value[c]);
        value[c]=scaled.value;fault_mask|=scaled.fault_mask;
    }
    let density=thin_bsdf_checked_product(state.probability.z,old.pdf);
    fault_mask|=density.fault_mask;
    return ThinBsdfEvaluation(Bsdf(value,density.value),fault_mask);
}
fn sample_prepared_thin_bsdf(s:Surface,state:ThinBsdfState,wo:vec3<f32>,selector:u32,u:vec2<f32>)->ThinBsdfSample {
    if state.thin_enabled==0u {
        return ThinBsdfSample(sample_prepared_bsdf(s,state.opaque,wo,state.allow_diffuse,
            state.allow_glossy,f32(selector)*(1.0/16777216.0),u),THIN_BSDF_OPAQUE_EVENT,0u);
    }
    if state.fault_mask!=0u {return ThinBsdfSample(thin_bsdf_null_sample(vec3<f32>(0.0)),THIN_NO_FAMILY,state.fault_mask);}
    let family=thin_four_select(ThinFourPmf(state.bins,1u),selector);
    if family==THIN_NO_FAMILY {
        if all(state.bins==vec4<u32>(0u)) && selector<THIN_SELECTOR_BINS {
            return ThinBsdfSample(thin_bsdf_null_sample(vec3<f32>(0.0)),family,0u);
        }
        return ThinBsdfSample(thin_bsdf_null_sample(vec3<f32>(0.0)),family,THIN_BSDF_CHOICE);
    }
    var b:BsdfSample;
    var coefficient:vec3<f32>;
    if family==0u {
        var mirror=state.opaque;mirror.probability=vec3<f32>(1.0,0.0,0.0);
        b=sample_prepared_bsdf(s,mirror,wo,true,true,0.0,u);
        if b.pdf==0.0 {return ThinBsdfSample(b,family,0u);}
        coefficient=state.reflection;
    } else if family==3u {
        b=BsdfSample(-wo,vec3<f32>(0.0),state.probability.w,true,true);
        coefficient=state.transmission;
    } else if family==2u {
        var pure_d=state.opaque;pure_d.probability=vec3<f32>(0.0,0.0,1.0);
        b=sample_prepared_bsdf(s,pure_d,wo,true,true,0.5,u);
        if b.pdf==0.0 {return ThinBsdfSample(b,family,0u);}
        var fault_mask=0u;
        let mu=dot(s.normal,b.direction);
        if !thin_finite(mu) || mu<THIN_BSDF_MIN_MU || mu>1.0 {
            return ThinBsdfSample(thin_bsdf_null_sample(b.direction),family,THIN_BSDF_MU);
        }
        for(var c=0u;c<3u;c++) {
            let physical=thin_bsdf_checked_product(1.0-state.factor,b.weight[c]);
            let weighted=thin_bsdf_checked_divide(physical.value,state.probability.z);
            b.weight[c]=weighted.value;fault_mask|=physical.fault_mask|weighted.fault_mask;
        }
        let density=thin_bsdf_checked_product(state.probability.z,b.pdf);
        b.pdf=density.value;
        return ThinBsdfSample(b,family,fault_mask|density.fault_mask);
    } else {
        return ThinBsdfSample(thin_bsdf_null_sample(vec3<f32>(0.0)),family,THIN_BSDF_CHOICE);
    }
    var fault_mask=0u;
    for(var c=0u;c<3u;c++) {
        let weighted=thin_bsdf_checked_divide(coefficient[c],state.probability[family]);
        b.weight[c]=weighted.value;fault_mask|=weighted.fault_mask;
    }
    b.pdf=state.probability[family];b.delta=true;b.glossy=true;
    return ThinBsdfSample(b,family,fault_mask);
}
// Internal Optical/MIS functions. Not included by the production integrator.
// Depends on the unique RayInterval query, real Surface/BSDF/light functions,
// and the separately tested ThinScalar + ThinBsdf modules. Caller qualification
// supplies the actual closed source, scene Blend restriction and flat geometry.
const THIN_PATH_INPUT:u32=1u;
const THIN_PATH_QUERY:u32=2u;
const THIN_PATH_COINCIDENT:u32=4u;
const THIN_PATH_LIMIT:u32=8u;
const THIN_PATH_NUMERIC:u32=16u;
const THIN_PATH_EVENT:u32=32u;
const THIN_PATH_BSDF:u32=64u;
const THIN_PATH_ACTIVE:u32=1u;
struct ThinMisAnchor {
    position:vec3<f32>,base_log2_pdf:f32,
    depth:u32,sheet_count:u32,log2_q_chain:f32,
    continuous:u32,failure_mask:u32
}
struct ThinOpticalShadow {
    transmittance:vec3<f32>,log2_q_chain:f32,
    sheet_count:u32,bsdf_reachable:u32,depth_truncated:u32,
    blocked:u32,q_support:u32,failure_mask:u32,minimum_cursor:f32
}
struct ThinLog {value:f32,valid:u32}
struct ThinMisPair {weights:vec2<f32>,failure_mask:u32}
fn thin_positive_log2(value:f32)->ThinLog {
    let bits=bitcast<u32>(value);let exponent=(bits>>23u)&255u;let fraction=bits&0x7fffffu;
    if (bits&0x80000000u)!=0u || exponent==255u || (exponent==0u && fraction==0u) {
        return ThinLog(0.0,0u);
    }
    // Integer mantissa survives FTZ; no reciprocal/subnormal float operation.
    if exponent==0u {return ThinLog(log2(f32(fraction))-149.0,1u);}
    return ThinLog(f32(i32(exponent)-127)+log2(1.0+f32(fraction)*(1.0/8388608.0)),1u);
}
fn thin_empty_anchor()->ThinMisAnchor {
    return ThinMisAnchor(vec3<f32>(0.0),0.0,0u,0u,0.0,0u,0u);
}
fn thin_anchor_after_sample(previous:ThinMisAnchor,position:vec3<f32>,depth:u32,
    event:ThinBsdfSample)->ThinMisAnchor {
    var next=thin_empty_anchor();next.failure_mask=previous.failure_mask;
    if event.fault_mask!=0u {next.failure_mask|=THIN_PATH_BSDF;return next;}
    if event.family==3u {
        next=previous;
        let q=thin_positive_log2(event.sample.pdf);
        if q.valid==0u || event.sample.pdf>1.0 || !event.sample.delta {
            next.failure_mask|=THIN_PATH_EVENT;return next;
        }
        if previous.continuous!=0u {
            if previous.sheet_count>=32u {next.failure_mask|=THIN_PATH_LIMIT;return next;}
            next.sheet_count++;next.log2_q_chain+=q.value;
            if !thin_finite(next.log2_q_chain) {next.failure_mask|=THIN_PATH_NUMERIC;}
        }
        return next;
    }
    if event.family>4u && event.family!=THIN_NO_FAMILY {
        next.failure_mask|=THIN_PATH_EVENT;return next;
    }
    // A real unsupported/absorbed sample ends the path without competition.
    if event.sample.pdf==0.0 {return next;}
    // Every real mirror clears continuous competition. All ordinary non-delta
    // events (including rough SS/MS), not merely diffuse, install the full PDF.
    if event.sample.delta {return next;}
    if event.family==THIN_NO_FAMILY && event.sample.pdf==0.0 {return next;}
    let pdf=thin_positive_log2(event.sample.pdf);
    if pdf.valid==0u || !all(vec3<bool>(thin_finite(position.x),thin_finite(position.y),thin_finite(position.z))) {
        next.failure_mask|=THIN_PATH_EVENT;return next;
    }
    next.position=position;next.depth=depth;next.base_log2_pdf=pdf.value;next.continuous=1u;
    return next;
}
fn thin_log_pair(log_nee:f32,log_bsdf:f32)->ThinMisPair {
    if !thin_finite(log_nee) || !thin_finite(log_bsdf) {return ThinMisPair(vec2<f32>(0.0),THIN_PATH_NUMERIC);}
    let delta=2.0*(log_bsdf-log_nee);
    if !thin_finite(delta) {return ThinMisPair(vec2<f32>(0.0),THIN_PATH_NUMERIC);}
    // Tail rounding concerns proposal heuristics only, never physical Tr.
    let tail=exp2(-abs(delta));let small=tail/(1.0+tail);
    if delta>=0.0 {return ThinMisPair(vec2<f32>(small,1.0-small),0u);}
    return ThinMisPair(vec2<f32>(1.0-small,small),0u);
}
fn thin_mis_weights(anchor:ThinMisAnchor,light_pdf:f32,direct_delta:u32,
    shadow:ThinOpticalShadow,max_bounces:u32)->ThinMisPair {
    if anchor.failure_mask!=0u || shadow.failure_mask!=0u {
        return ThinMisPair(vec2<f32>(0.0),anchor.failure_mask|shadow.failure_mask);
    }
    if max_bounces==0u || max_bounces>64u || anchor.depth>=max_bounces
        || anchor.sheet_count>32u || shadow.sheet_count>32u
        || !thin_finite(light_pdf) || thin_bsdf_negative(light_pdf) {
        return ThinMisPair(vec2<f32>(0.0),THIN_PATH_INPUT);
    }
    // Fresh NEE anchors carry zero prior sheets. Endpoint use also includes the
    // anchor's already-traversed chain; neither count nor q may be dropped.
    let sheets=anchor.sheet_count+shadow.sheet_count;
    if sheets>max_bounces-anchor.depth-1u || shadow.depth_truncated!=0u || shadow.blocked!=0u {
        return ThinMisPair(vec2<f32>(0.0),0u);
    }
    let reachable=anchor.depth+1u+sheets<max_bounces && shadow.bsdf_reachable!=0u;
    if direct_delta!=0u || anchor.continuous==0u || !reachable || shadow.q_support==0u {
        return ThinMisPair(vec2<f32>(1.0,0.0),0u);
    }
    if light_pdf==0.0 {return ThinMisPair(vec2<f32>(0.0,1.0),0u);}
    let pl=thin_positive_log2(light_pdf);
    if pl.valid==0u {return ThinMisPair(vec2<f32>(0.0),THIN_PATH_INPUT);}
    let pb=anchor.base_log2_pdf+anchor.log2_q_chain+shadow.log2_q_chain;
    return thin_log_pair(pl.value,pb);
}

fn thin_active_material(m:Material)->bool {return (m.flags.y&THIN_PATH_ACTIVE)!=0u;}
fn thin_optical_shadow(ray:Ray,maximum:f32,anchor_depth:u32,max_bounces:u32)->ThinOpticalShadow {
    var out=ThinOpticalShadow(vec3<f32>(1.0),0.0,0u,0u,0u,0u,1u,0u,0.0);
    // anchor_depth here is the consumed transport depth at this query origin,
    // including any prior straight chain. Fresh NEE origin has no prior chain.
    if !thin_finite(maximum) || maximum<0.0 || max_bounces==0u || max_bounces>64u || anchor_depth>=max_bounces {
        out.failure_mask=THIN_PATH_INPUT;return out;
    }
    var previous=miss(maximum);var has_previous=false;var window=ray_interval_none();
    loop {
        let hit=trace_scene_interval(ray,maximum,true,window);
        if hit.kind==0u {
            out.bsdf_reachable=select(0u,1u,anchor_depth+1u+out.sheet_count<max_bounces);return out;
        }
        if hit.kind==2u {out.transmittance=vec3<f32>(0.0);out.blocked=1u;return out;}
        let inst=load_instance(hit.instance);let m=load_material(inst.header.y);
        if thin_active_material(m) && out.sheet_count>=max_bounces-anchor_depth-1u {
            out.transmittance=vec3<f32>(0.0);out.depth_truncated=1u;return out;
        }
        if has_previous {
            if hit.distance<previous.distance || (hit.instance==previous.instance && hit.triangle==previous.triangle && hit.distance==previous.distance) {
                out.failure_mask=THIN_PATH_QUERY;return out;
            }
            if hit.distance==previous.distance {out.failure_mask=THIN_PATH_COINCIDENT;return out;}
        }
        if !thin_active_material(m) {out.transmittance=vec3<f32>(0.0);out.blocked=1u;return out;}
        if out.sheet_count>=32u {out.failure_mask=THIN_PATH_LIMIT;return out;}
        let s=surface(hit,ray);
        let state=prepare_thin_bsdf(s,-ray.direction,m.extension_factors.x,m.specular_color.w,true,true);
        if state.fault_mask!=0u {out.failure_mask=THIN_PATH_BSDF;return out;}
        out.sheet_count++;
        if all(state.transmission==vec3<f32>(0.0)) {
            out.transmittance=vec3<f32>(0.0);out.blocked=1u;out.q_support=0u;return out;
        }
        let q=thin_positive_log2(state.probability.w);
        if q.valid==0u {out.failure_mask=THIN_PATH_NUMERIC;return out;}
        out.log2_q_chain+=q.value;
        if !thin_finite(out.log2_q_chain) {out.failure_mask=THIN_PATH_NUMERIC;return out;}
        for(var c=0u;c<3u;c++) {
            let product=thin_bsdf_checked_product(out.transmittance[c],state.transmission[c]);
            out.transmittance[c]=product.value;
            if product.fault_mask!=0u {out.failure_mask|=THIN_PATH_NUMERIC;}
        }
        if out.failure_mask!=0u {return out;}
        // Exact zero contribution needs no subsequent material/query work.
        // This is distinct from a positive product that underflowed above.
        if all(out.transmittance==vec3<f32>(0.0)) {out.blocked=1u;return out;}
        previous=hit;has_previous=true;out.minimum_cursor=hit.distance;
        window=RayInterval(hit.distance,hit.instance,hit.triangle,hit.distance);
    }
    // Validator requires a typed tail return; never turn an unexpected fallthrough clear.
    out.failure_mask|=THIN_PATH_QUERY;return out;
}
// Rebuild the old emissive PDF query at the continuous anchor. The endpoint's
// true position is supplied by its hit ray; no last-sheet distance enters PL.
fn thin_anchor_emissive_pdf(anchor:ThinMisAnchor,endpoint:Hit,endpoint_ray:Ray)->f32 {
    let position=endpoint_ray.origin+endpoint.distance*endpoint_ray.direction;
    let distance=dot(position-anchor.position,endpoint_ray.direction);
    if !thin_finite(distance) || distance<=0.0 {return 0.0;}
    // Preserve the connection's original direction/solid-angle measure, including
    // the first legacy surface offset approximation. Never renormalize delta.
    let ray=point_ray(anchor.position,endpoint_ray.direction,endpoint_ray.alpha_seed);
    var hit=endpoint;hit.distance=distance;return emissive_pdf(hit,ray);
}
struct ThinEndpointWeight {value:f32,failure_mask:u32}
fn thin_bsdf_endpoint_weight(anchor:ThinMisAnchor,light_pdf:f32,max_bounces:u32)->ThinEndpointWeight {
    if anchor.failure_mask!=0u {return ThinEndpointWeight(0.0,anchor.failure_mask);}
    if !thin_finite(light_pdf) || thin_bsdf_negative(light_pdf) {return ThinEndpointWeight(0.0,THIN_PATH_INPUT);}
    // A mirror/all-delta path has no NEE competition and retains full emission.
    // This endpoint contract differs from NEE-only pair.x on an empty anchor.
    if anchor.continuous==0u {return ThinEndpointWeight(1.0,0u);}
    if max_bounces==0u || max_bounces>64u || anchor.depth>=max_bounces || anchor.sheet_count>32u {
        return ThinEndpointWeight(0.0,THIN_PATH_INPUT);
    }
    if anchor.sheet_count>=max_bounces-anchor.depth-1u {return ThinEndpointWeight(0.0,0u);}
    let empty=ThinOpticalShadow(vec3<f32>(1.0),0.0,0u,1u,0u,0u,1u,0u,0.0);
    let pair=thin_mis_weights(anchor,light_pdf,0u,empty,max_bounces);
    return ThinEndpointWeight(pair.weights.y,pair.failure_mask);
}
