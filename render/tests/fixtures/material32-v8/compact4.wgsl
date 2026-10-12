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
const MATERIAL_RECORDS:u32=32u;
struct Material {
    base_color:vec4<f32>, emission:vec4<f32>, factors:vec4<f32>, flags:vec4<u32>, maps:array<TextureBinding,4>,
    extension_factors:vec4<f32>, specular_color:vec4<f32>, specular_maps:array<TextureBinding,2>, coat_factors:vec4<f32>, coat_tint:vec4<f32>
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
// Mandatory finite scene-derived transport specialization. PipelineCache supplies
// false/true from actual PreparedThinState; there is no runtime caller flag.
override CELL_THIN_TRANSPORT:bool;
override CELL_COAT_TRANSPORT:bool;
// Default preserves old standalone opaque fixture producers; formal PipelineCache
// always derives this specialization from checked PreparedSolidState.
override CELL_SOLID_TRANSPORT:bool=false;
// Frozen material capability, derived by CPU preparation and included in the
// bounded pipeline key. Default true keeps standalone numerical probes complete.
override CELL_ADVANCED_SURFACE:bool=true;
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
struct Surface { position:vec3<f32>, geometric:vec3<f32>, normal:vec3<f32>, base:vec3<f32>, emission:vec3<f32>, metallic:f32, roughness:f32, dielectric_f0:vec3<f32>, dielectric_f90:f32, tangent:vec4<f32>, anisotropy:vec2<f32>, anisotropy_energy:u32 , sheen:vec4<f32> }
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
    if CELL_SOLID_TRANSPORT {return solid_box_near(ray,node,maximum);}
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
    if CELL_SOLID_TRANSPORT {return solid_triangle_hit(ray,triangle_index,maximum,double_sided,false);}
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
// Exclusion is one already-observed mesh pair at its exact observed t.
// A known interior owner with triangle NONE classifies zero-distance exits
// without excluding geometry after a scattering event.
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
    if CELL_SOLID_TRANSPORT && instance_index==window.excluded_instance && window.excluded_triangle!=NONE {
        if triangle_index==window.excluded_triangle {return vec3<f32>(-1.0);}
        let plane=triangles[triangle_index].positions[0].w;
        if plane>0.0 && plane==triangles[window.excluded_triangle].positions[0].w {return vec3<f32>(-1.0);}
    }
    var candidate=accepted_triangle(ray,triangle_index,material_index,visibility,maximum,instance_index);
    if CELL_SOLID_TRANSPORT && instance_index==window.excluded_instance {
        if window.excluded_triangle==NONE {
            // An interior scattering event retains owner-side information, but
            // never excludes a face or changes positive-distance tangent rules.
            if candidate.x<0.0 {
                let boundary=solid_triangle_hit(ray,triangle_index,maximum,visibility.double_sided,true);
                if boundary.x==0.0 {candidate=boundary;}
            }
        } else {candidate=solid_triangle_hit(ray,triangle_index,maximum,visibility.double_sided,true);}
        if candidate.x==0.0 {
            let tri=triangles[triangle_index];let entering=solid_qsign(solid_plane_distance(ray,tri).denominator)<0;
            // At a known boundary origin, only a crossing from the current
            // owner-side is an event. Positive-distance mismatches still fail.
            if entering==solid_origin_inside {return vec3<f32>(-1.0);}
        }
    }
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
                if candidate.x>0.0 || (CELL_SOLID_TRANSPORT && candidate.x==0.0 && instance_index==window.excluded_instance) {hit=Hit(candidate.x,candidate.yz,index,instance_index,NONE,1u);}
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
    var anisotropy_tangent=vec4<f32>(0.0);var anisotropy=vec2<f32>(0.0);var energy_index=0u;
    if CELL_ADVANCED_SURFACE && m.emission.w>0.0 {
        var local_tangent=triangle.tangents[0]*w.x+triangle.tangents[1]*w.y+triangle.tangents[2]*w.z;
        // Missing authored tangents use local +X, transported by the instance.
        // The frame helper handles its isolated normal-aligned singularity.
        if dot(local_tangent.xyz,local_tangent.xyz)<1e-16 {local_tangent=vec4<f32>(1.0,0.0,0.0,1.0);}
        let sign=select(1.0,-1.0,local_tangent.w<0.0)*select(1.0,-1.0,inst.header.z!=0u);
        anisotropy_tangent=vec4<f32>(vector(inst.world,local_tangent.xyz),sign);
        anisotropy=vec2<f32>(m.emission.w,bitcast<f32>(m.flags.w));
        energy_index=u32(m.coat_factors.w);
    }
    let sheen=select(vec4<f32>(0.0),m.coat_tint,CELL_ADVANCED_SURFACE && m.specular_color.w==-1.0);
    var emission_scale=1.0;
    if any(sheen.xyz>vec3<f32>(0.0)) {
        emission_scale=sheen_base_scale(sheen.xyz,sheen_coefficients(dot(normal,-ray.direction),sheen.w));
    }
    return Surface(ray.origin+hit.distance*ray.direction,geometric,normal,base.xyz,emission*emission_scale,clamp(m.factors.x*mr.z,0.0,1.0),roughness,dielectric_f0,specular_weight,anisotropy_tangent,anisotropy,energy_index,sheen);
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
        // Directional fiber attenuation must also affect sampled emission.
        // Reuse the same complete normal/texture evaluation as a BSDF hit.
        if CELL_ADVANCED_SURFACE && m.specular_color.w==-1.0 && any(emission>vec3<f32>(0.0)) {
            let delta=light_position-position;let distance=length(delta);
            let emitter_ray=point_ray(position,delta/max(distance,1e-20),0u);
            let emitter_hit=Hit(distance,bary,light.header.z,light.header.y,NONE,1u);
            emission=surface(emitter_hit,emitter_ray).emission;
        }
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
    var previous_environment_nee=true;
    var diffuse_depth=0u;var glossy_depth=0u;
    var albedo=vec4<f32>(0.0);var normal=vec4<f32>(0.0);
    for(var depth=0u;depth<p.settings.y;depth++) {
        var maximum=FAR;if depth==0u {maximum=primary_maximum(ray.direction);}
        let hit=trace_scene(ray,maximum,depth>0u);
        if hit.kind==0u {
            // Display background only affects camera visibility; all secondary rays retain HDR lighting.
            if depth==0u && p.state.w!=0u {return PathSample(vec4<f32>(0.0),albedo,normal);}
            var weight=1.0;if depth>0u && !previous_delta && previous_environment_nee {weight=power_heuristic(previous_pdf,environment_probability()*environment_pdf(ray.direction));}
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
        // A constant environment has no spatial light proposal advantage for a
        // pure Lambert surface. Use its cosine proposal when a continuation is
        // available; the endpoint must also know that no light strategy ran.
        let environment_nee=!((!CELL_ADVANCED_SURFACE || all(s.sheen.xyz==vec3<f32>(0.0))) && p.env.y==1u && p.env.z==1u && p.misc.z==0u
            && allow_diffuse && depth+1u<p.settings.y && depth+1u<p.misc.x
            && all(bsdf_state.f0==vec3<f32>(0.0)) && bsdf_state.f90==0.0
            && all(bsdf_state.ms==vec3<f32>(0.0))
            && all(bsdf_state.diffuse>=vec3<f32>(0.0)) && all(bsdf_state.diffuse<=vec3<f32>(1.0))
            && any(bsdf_state.diffuse>vec3<f32>(0.0))
            && bsdf_state.coupling.x>0.0 && bsdf_state.coupling.x<=1.0
            && bsdf_state.coupling.y>0.0 && bsdf_state.coupling.y<=1.0
            && all(bsdf_state.probability==vec3<f32>(0.0,0.0,1.0)));
        if environment_nee {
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
        }
        if depth+1u>=p.settings.y {break;}
        let bsdf_sample=sample_group(key,SAMPLE_BEAUTY,group+1u,p.sampling.x);
        let lobe=bsdf_sample.x;let u=bsdf_sample.yz;
        let b=sample_prepared_bsdf(s,bsdf_state,wo,allow_diffuse,allow_glossy,lobe,u);let wi=b.direction;
        if b.pdf<=0.0 {break;}
        if b.glossy {glossy_depth++;} else {diffuse_depth++;}
        throughput*=b.weight;previous_pdf=b.pdf;previous_delta=b.delta;
        previous_environment_nee=environment_nee;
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
    solid_lane_index=id.x%64u;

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
        if CELL_SOLID_TRANSPORT {let sample=integrate_solid(ray,key);value=sample.value;albedo=sample.albedo;normal=sample.normal;failure_mask=sample.failure_mask;}
        else if CELL_COAT_TRANSPORT {let sample=integrate_coated(ray,key);value=sample.value;albedo=sample.albedo;normal=sample.normal;failure_mask=sample.failure_mask;}
        else if !CELL_THIN_TRANSPORT {let sample=integrate(ray,key);value=sample.value;albedo=sample.albedo;normal=sample.normal;}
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
    return bsdf_energy_sample_offset(roughness,mu,0u);
}
fn bsdf_correlated_energy_sample(roughness:f32,mu:f32)->BsdfEnergy {
    return bsdf_energy_sample_offset(roughness,mu,16641u);
}
// This fixed-eta coat table stores (E,R,Eavg,Ravg), where R already includes Fresnel.
fn bsdf_coat_fresnel_energy(roughness:f32,mu:f32)->BsdfEnergy {
    return bsdf_energy_sample_offset(roughness,mu,33282u);
}
fn bsdf_coat_fresnel_pass(roughness:f32,mu:f32)->f32 {
    let energy=bsdf_coat_fresnel_energy(roughness,mu);
    // Node losses are interpolated before R near one can round away support.
    return clamp(energy.loss.x+energy.loss.y,0.0,1.0);
}
fn bsdf_energy_sample_offset(roughness:f32,mu:f32,table_offset:u32)->BsdfEnergy {
    let alpha=max(roughness*roughness,0.001);
    let row=clamp(log2(alpha/0.001)*(128.0/9.965784284662087),0.0,128.0);let r=min(u32(row),127u);
    let coordinate=clamp(log2(max(mu,1e-6)/1e-6)*(128.0/19.931568569324174),0.0,128.0);let c=min(u32(coordinate),127u);
    let a=exp2(-19.931568569324174+f32(c)*(19.931568569324174/128.0));
    let b=exp2(-19.931568569324174+f32(c+1u)*(19.931568569324174/128.0));
    let t=clamp((mu-a)/(b-a),0.0,1.0);
    let offset=p.env.w+table_offset+r*129u+c;
    let low0=bsdf_table_texel(offset).xy;let low1=bsdf_table_texel(offset+1u).xy;
    let high0=bsdf_table_texel(offset+129u).xy;let high1=bsdf_table_texel(offset+130u).xy;
    let directional=mix(mix(low0,low1,t),mix(high0,high1,t),row-f32(r));
    let directional_loss=mix(mix(energy_loss(low0),energy_loss(low1),t),
                             mix(energy_loss(high0),energy_loss(high1),t),row-f32(r));
    // Hemisphere averages are constant across each cosine row. Interpolating them
    // through mu adds direction-dependent rounding, amplified by the small 1-Eavg
    // denominator near the smooth limit, and breaks BSDF reciprocity.
    let average_offset=p.env.w+table_offset+r*129u;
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
    if CELL_ADVANCED_SURFACE && s.anisotropy.x>0.0 {return prepare_anisotropic_bsdf(s,wo,allow_glossy);}
    return prepare_bsdf_at_cosine(s,clamp(dot(s.normal,wo),0.0,1.0),allow_diffuse,allow_glossy);
}
// Layer adapters may already own an independently normalized geometric cosine.
// The opaque entry above retains its original dot/clamp and arithmetic body.
fn prepare_bsdf_at_cosine(s:Surface,mu:f32,allow_diffuse:bool,allow_glossy:bool)->BsdfState {
    return prepare_bsdf_at_cosine_model(s,mu,allow_diffuse,allow_glossy,false);
}
// Energy/coupling algebra is shared; each layer supplies its matching SS model.
fn prepare_bsdf_at_cosine_model(s:Surface,mu:f32,allow_diffuse:bool,allow_glossy:bool,correlated:bool)->BsdfState {
    let is_delta=smooth_bsdf(s);
    var e:vec4<f32>;var loss:vec4<f32>;var ms_log=0.0;var dielectric_ms=vec3<f32>(0.0);var metal_ms=vec3<f32>(0.0);
    if is_delta {e=vec4<f32>(1.0,pow(1.0-mu,5.0),1.0,1.0/21.0);loss=vec4<f32>(0.0,schlick_complement(mu),0.0,20.0/21.0);}
    else {
        var sampled:BsdfEnergy;
        if correlated {sampled=bsdf_correlated_energy_sample(s.roughness,mu);}
        else {sampled=bsdf_energy_sample(s.roughness,mu);}
        e=sampled.moments;loss=sampled.loss;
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
fn evaluate_base_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,wi:vec3<f32>,allow_diffuse:bool,allow_glossy:bool)->Bsdf {
    if CELL_ADVANCED_SURFACE && s.anisotropy.x>0.0 {return evaluate_anisotropic_bsdf(s,state,wo,wi,allow_glossy);}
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
fn sample_base_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,allow_diffuse:bool,allow_glossy:bool,lobe:f32,u:vec2<f32>)->BsdfSample {
    var frame=basis(s.normal);
    if CELL_ADVANCED_SURFACE && s.anisotropy.x>0.0 {frame=anisotropic_frame(s.normal,s.tangent,s.anisotropy.y);}
    let single=lobe<state.probability.x;
    let glossy=lobe<state.probability.x+state.probability.y;
    var wi:vec3<f32>;
    if single && state.is_delta {
        wi=reflect(-wo,s.normal);
        if dot(s.geometric,wi)<=0.0 {return BsdfSample(wi,vec3<f32>(0.0),0.0,true,true);}
        return BsdfSample(wi,fresnel(state.f0,vec3<f32>(state.f90),dot(s.normal,wo))/state.probability.x,state.probability.x,true,true);
    }
    if single {
        var h:vec3<f32>;
        if CELL_ADVANCED_SURFACE && s.anisotropy.x>0.0 {h=frame*anisotropic_visible_normal(transpose(frame)*wo,anisotropic_axes(s.roughness,s.anisotropy.x),u);}
        else {h=frame*sample_visible_ggx(transpose(frame)*wo,max(s.roughness*s.roughness,0.001),u);}
        wi=reflect(-wo,h);
    }
    else if glossy {
        let mu=sample_ms_cosine(max(s.roughness*s.roughness,0.001),state.ms_log,u.x);
        let radius=sqrt(max(0.0,1.0-mu*mu));let phi=2.0*PI*u.y;
        wi=frame*vec3<f32>(radius*cos(phi),radius*sin(phi),mu);
    }
    else {let r=sqrt(u.x);let phi=2.0*PI*u.y;wi=frame*vec3<f32>(r*cos(phi),r*sin(phi),sqrt(max(0.0,1.0-u.x)));}
    let b=evaluate_base_prepared_bsdf(s,state,wo,wi,allow_diffuse,allow_glossy);
    if b.pdf<=0.0 {return BsdfSample(wi,vec3<f32>(0.0),0.0,false,glossy);}
    return BsdfSample(wi,b.value*(max(dot(s.normal,wi),0.0)/b.pdf),b.pdf,false,glossy);
}

// Two alpha axes, not an alpha/cosine albedo table. Each texel is the
// cosine-weighted joint integral (E*Tc, (E-B)*Tc, (1-E)*Tc, smoothComplement*Tc).
fn bsdf_layer_diffuse_energy(base_roughness:f32,coat_roughness:f32)->vec4<f32> {
 let row=clamp(log2(max(base_roughness*base_roughness,0.001)/0.001)*(128.0/9.965784284662087),0.0,128.0);
 let col=clamp(log2(max(coat_roughness*coat_roughness,0.001)/0.001)*(128.0/9.965784284662087),0.0,128.0);
 let r=min(u32(row),127u);let c=min(u32(col),127u);
 let offset=p.env.w+49923u+r*129u+c;
 return mix(mix(bsdf_table_texel(offset),bsdf_table_texel(offset+1u),col-f32(c)),
            mix(bsdf_table_texel(offset+129u),bsdf_table_texel(offset+130u),col-f32(c)),row-f32(r));
}

// Scalar pure-metal profile. These moments are generated for the actual two
// GGX axes; reusing the isotropic loss causes substantial furnace failure.
fn anisotropic_energy(s:Surface,direction:vec3<f32>)->BsdfEnergy {
    let frame=anisotropic_frame(s.normal,s.tangent,s.anisotropy.y);
    let v=transpose(frame)*direction;let mu=clamp(v.z,1e-6,1.0);
    let coordinate=clamp(log2(mu/1e-6)*(128.0/19.931568569324174),0.0,128.0);
    let row=min(u32(coordinate),127u);
    let lo=exp2(-19.931568569324174+f32(row)*(19.931568569324174/128.0));
    let hi=exp2(-19.931568569324174+f32(row+1u)*(19.931568569324174/128.0));
    let t=clamp((mu-lo)/(hi-lo),0.0,1.0);
    var phi=0.0;
    if dot(v.xy,v.xy)>1e-20 {phi=atan2(abs(v.y),abs(v.x));}
    let azimuth=clamp(phi*(64.0/PI),0.0,32.0);let col=min(u32(azimuth),31u);
    let offset=s.anisotropy_energy+row*33u+col;
    let low0=texels[offset];let low1=texels[offset+1u];
    let high0=texels[offset+33u];let high1=texels[offset+34u];
    let k=azimuth-f32(col);
    let moments=mix(mix(low0,low1,k),mix(high0,high1,k),t);
    let dl=mix(mix(energy_loss(low0.xy),energy_loss(low1.xy),k),mix(energy_loss(high0.xy),energy_loss(high1.xy),k),t);
    // A single stored mean is independent of viewing direction.
    let average=texels[s.anisotropy_energy].zw;
    return BsdfEnergy(vec4<f32>(moments.xy,average),vec4<f32>(dl,energy_loss(average)));
}
fn prepare_anisotropic_bsdf(s:Surface,wo:vec3<f32>,allow_glossy:bool)->BsdfState {
    let e=anisotropic_energy(s,wo);
    let ms=multiple_scatter(s.base,vec3<f32>(1.0),e.moments.z);
    var weights=vec3<f32>(0.0);
    if allow_glossy {
        weights.x=positive_energy_proxy(s.base*e.moments.x+(vec3<f32>(1.0)-s.base)*e.moments.y);
        weights.y=positive_energy_proxy(ms*e.loss.x);
    }
    let alpha=s.roughness*s.roughness;
    return BsdfState(s.base,1.0,ms,vec3<f32>(0.0),e.moments,e.loss,vec4<f32>(0.0),quantized_lobe_probabilities(weights),log(1.0+1.0/(alpha*alpha)),false);
}
fn evaluate_anisotropic_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,wi:vec3<f32>,allow_glossy:bool)->Bsdf {
    let no=dot(s.normal,wo);let ni=dot(s.normal,wi);
    if !allow_glossy || no<=0.0 || ni<=0.0 || dot(s.geometric,wi)<=0.0 {return Bsdf(vec3<f32>(0.0),0.0);}
    let frame=anisotropic_frame(s.normal,s.tangent,s.anisotropy.y);let local=transpose(frame);
    let h=normalize(wo+wi);let axes=anisotropic_axes(s.roughness,s.anisotropy.x);
    let d=anisotropic_d(local*h,axes);let go=anisotropic_g1(local*wo,axes);let gi=anisotropic_g1(local*wi,axes);
    let incoming=anisotropic_energy(s,wi);
    let single=fresnel(s.base,vec3<f32>(1.0),dot(wo,h))*d*go*gi/(4.0*no*ni);
    let multiple=state.ms*state.outgoing_loss.x*incoming.loss.x/(PI*max(state.outgoing_loss.z,1e-8));
    let pdf=state.probability.x*d*go/(4.0*no)+state.probability.y*ms_proposal_pdf(s.roughness*s.roughness,state.ms_log,ni);
    return Bsdf(single+multiple,pdf);
}
// Scalar anisotropic GGX shared by the path tracer and raster direct lighting.
// Disney/Cycles aspect mapping; area-equivalent alpha remains roughness squared.
fn anisotropic_axes(roughness:f32,strength:f32)->vec2<f32> {
    let aspect=sqrt(1.0-0.9*strength);
    let alpha=roughness*roughness;
    return vec2<f32>(alpha/aspect,alpha*aspect);
}
fn anisotropic_d(h:vec3<f32>,a:vec2<f32>)->f32 {
    let q=vec3<f32>(h.xy/a,h.z);let d=dot(q,q);
    return 1.0/(3.141592653589793*a.x*a.y*d*d);
}
fn anisotropic_g1(v:vec3<f32>,a:vec2<f32>)->f32 {
    let stretched=a*v.xy;
    return 2.0*v.z/(v.z+sqrt(v.z*v.z+dot(stretched,stretched)));
}
// Heitz 2018 visible-normal sampling. Reflections below the surface retain
// their null-event probability; never resample them or renormalize the PDF.
fn anisotropic_visible_normal(v:vec3<f32>,a:vec2<f32>,u:vec2<f32>)->vec3<f32> {
    let vh=normalize(vec3<f32>(a*v.xy,v.z));
    let length2=dot(vh.xy,vh.xy);var t1=vec3<f32>(1.0,0.0,0.0);
    if length2>1e-20 {t1=vec3<f32>(-vh.y,vh.x,0.0)*inverseSqrt(length2);}
    let t2=cross(vh,t1);let r=sqrt(u.x);let phi=6.283185307179586*u.y;
    let x=r*cos(phi);var y=r*sin(phi);let blend=0.5*(1.0+vh.z);
    y=(1.0-blend)*sqrt(max(0.0,1.0-x*x))+blend*y;
    let h=x*t1+y*t2+sqrt(max(0.0,1.0-x*x-y*y))*vh;
    return normalize(vec3<f32>(a*h.xy,max(0.0,h.z)));
}
fn anisotropic_frame(n:vec3<f32>,tangent:vec4<f32>,rotation:f32)->mat3x3<f32> {
    var t=tangent.xyz-n*dot(tangent.xyz,n);
    if dot(t,t)<1e-16 {
        // A deterministic last resort at the projected local-X singularity.
        var axis=vec3<f32>(1.0,0.0,0.0);
        if abs(n.x)>0.9 {axis=vec3<f32>(0.0,1.0,0.0);}
        t=axis-n*dot(axis,n);
    }
    t=normalize(t);let handedness=select(1.0,-1.0,tangent.w<0.0);
    let b=cross(n,t)*handedness;let c=cos(rotation);let s=sin(rotation);
    return mat3x3<f32>(t*c+b*s,b*c-t*s,n);
}
// SPDX-License-Identifier: Apache-2.0
// LTC volume-fit data by Tizian Zeltner, Brent Burley, Matt Jen-Yuan Chiang (2022).
// Converted from tizian/ltc-sheen fitting/python/data/ltc_table_sheen_volume.cpp.
// See render/docs/cloth-sheen.md for source hash, license and fitting limitations.
const SHEEN_LTC_TABLE=array<vec3<f32>,1024>(
    vec3<f32>(0.01415, 0.00060, 0.00001),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.01941, -0.00232, 0.05839),
    vec3<f32>(0.01741, -0.00581, 0.00071),
    vec3<f32>(0.04610, -0.00769, 0.00007),
    vec3<f32>(0.10367, -0.00740, 0.00002),
    vec3<f32>(0.06244, -0.02445, 0.00000),
    vec3<f32>(0.23927, -0.00242, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.01927, -0.01424, 0.38834),
    vec3<f32>(0.01895, -0.00218, 0.09768),
    vec3<f32>(0.03002, -0.00194, 0.01072),
    vec3<f32>(0.03912, -0.00384, 0.00150),
    vec3<f32>(0.04938, -0.00668, 0.00039),
    vec3<f32>(0.05239, -0.01107, 0.00012),
    vec3<f32>(0.06018, -0.00746, 0.00006),
    vec3<f32>(0.06520, -0.01591, 0.00003),
    vec3<f32>(0.08253, -0.01052, 0.00002),
    vec3<f32>(0.21093, -0.01495, 0.00002),
    vec3<f32>(0.12785, -0.01530, 0.00001),
    vec3<f32>(0.19030, -0.01428, 0.00001),
    vec3<f32>(0.15254, -0.01276, 0.00000),
    vec3<f32>(0.16585, -0.02071, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.03084, -0.04909, 0.55348),
    vec3<f32>(0.03764, -0.00710, 0.29827),
    vec3<f32>(0.03952, -0.00236, 0.11755),
    vec3<f32>(0.04092, -0.00201, 0.03677),
    vec3<f32>(0.04433, -0.00298, 0.00983),
    vec3<f32>(0.05014, -0.00546, 0.00288),
    vec3<f32>(0.05570, -0.00834, 0.00101),
    vec3<f32>(0.06215, -0.01121, 0.00046),
    vec3<f32>(0.06660, -0.01294, 0.00023),
    vec3<f32>(0.07902, -0.01692, 0.00014),
    vec3<f32>(0.10099, -0.01639, 0.00010),
    vec3<f32>(0.10794, -0.01738, 0.00006),
    vec3<f32>(0.10632, -0.02032, 0.00004),
    vec3<f32>(0.12623, -0.01947, 0.00003),
    vec3<f32>(0.13931, -0.02354, 0.00002),
    vec3<f32>(0.15353, -0.02910, 0.00002),
    vec3<f32>(0.16109, -0.02565, 0.00001),
    vec3<f32>(0.14583, -0.02903, 0.00001),
    vec3<f32>(0.27891, -0.03066, 0.00001),
    vec3<f32>(0.22622, -0.03044, 0.00001),
    vec3<f32>(0.18932, -0.04045, 0.00001),
    vec3<f32>(0.20219, -0.03226, 0.00000),
    vec3<f32>(0.30269, -0.03443, 0.00000),
    vec3<f32>(0.38379, -0.03023, 0.00000),
    vec3<f32>(0.39038, -0.03610, 0.00000),
    vec3<f32>(0.46310, -0.02022, 0.00000),
    vec3<f32>(0.44663, -0.02590, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.00000, 0.00000, 0.00000),
    vec3<f32>(0.04118, -0.10668, 0.63273),
    vec3<f32>(0.05152, -0.02772, 0.42999),
    vec3<f32>(0.05724, -0.00717, 0.24931),
    vec3<f32>(0.05863, -0.00421, 0.13040),
    vec3<f32>(0.05952, -0.00351, 0.05910),
    vec3<f32>(0.06149, -0.00399, 0.02430),
    vec3<f32>(0.06448, -0.00522, 0.00981),
    vec3<f32>(0.07004, -0.00676, 0.00433),
    vec3<f32>(0.07774, -0.00866, 0.00200),
    vec3<f32>(0.08632, -0.01099, 0.00105),
    vec3<f32>(0.09629, -0.01332, 0.00062),
    vec3<f32>(0.10592, -0.01590, 0.00039),
    vec3<f32>(0.10718, -0.01724, 0.00024),
    vec3<f32>(0.12207, -0.02041, 0.00018),
    vec3<f32>(0.13413, -0.02237, 0.00013),
    vec3<f32>(0.13702, -0.02503, 0.00009),
    vec3<f32>(0.15294, -0.02664, 0.00008),
    vec3<f32>(0.15121, -0.02803, 0.00006),
    vec3<f32>(0.17652, -0.03188, 0.00005),
    vec3<f32>(0.19532, -0.03147, 0.00004),
    vec3<f32>(0.20831, -0.03346, 0.00003),
    vec3<f32>(0.19762, -0.03476, 0.00002),
    vec3<f32>(0.24202, -0.03464, 0.00002),
    vec3<f32>(0.32995, -0.03125, 0.00002),
    vec3<f32>(0.30857, -0.03303, 0.00002),
    vec3<f32>(0.39596, -0.03009, 0.00002),
    vec3<f32>(0.38346, -0.03198, 0.00001),
    vec3<f32>(0.42503, -0.02518, 0.00001),
    vec3<f32>(0.41592, -0.03195, 0.00001),
    vec3<f32>(0.42512, -0.01668, 0.00001),
    vec3<f32>(0.36714, -0.02978, 0.00001),
    vec3<f32>(0.46502, -0.00394, 0.00001),
    vec3<f32>(0.05088, -0.16006, 0.67021),
    vec3<f32>(0.06485, -0.05552, 0.50797),
    vec3<f32>(0.07697, -0.01274, 0.34475),
    vec3<f32>(0.08334, -0.00932, 0.22264),
    vec3<f32>(0.08654, -0.00582, 0.13300),
    vec3<f32>(0.08950, -0.00507, 0.07375),
    vec3<f32>(0.09263, -0.00531, 0.03867),
    vec3<f32>(0.09711, -0.00616, 0.02006),
    vec3<f32>(0.10113, -0.00792, 0.01032),
    vec3<f32>(0.10913, -0.00949, 0.00570),
    vec3<f32>(0.11586, -0.01167, 0.00324),
    vec3<f32>(0.12425, -0.01421, 0.00197),
    vec3<f32>(0.12986, -0.01635, 0.00122),
    vec3<f32>(0.13530, -0.01858, 0.00080),
    vec3<f32>(0.15037, -0.02237, 0.00059),
    vec3<f32>(0.15165, -0.02450, 0.00040),
    vec3<f32>(0.15858, -0.02714, 0.00030),
    vec3<f32>(0.16660, -0.03145, 0.00022),
    vec3<f32>(0.18051, -0.03321, 0.00018),
    vec3<f32>(0.18022, -0.03295, 0.00013),
    vec3<f32>(0.19896, -0.03492, 0.00012),
    vec3<f32>(0.21095, -0.03365, 0.00009),
    vec3<f32>(0.21862, -0.03733, 0.00008),
    vec3<f32>(0.23861, -0.03930, 0.00007),
    vec3<f32>(0.25384, -0.03879, 0.00006),
    vec3<f32>(0.27394, -0.03580, 0.00005),
    vec3<f32>(0.28563, -0.04089, 0.00004),
    vec3<f32>(0.29160, -0.03604, 0.00003),
    vec3<f32>(0.29300, -0.03863, 0.00003),
    vec3<f32>(0.33458, -0.03575, 0.00002),
    vec3<f32>(0.36514, -0.02621, 0.00002),
    vec3<f32>(0.38746, 0.00124, 0.00002),
    vec3<f32>(0.06054, -0.18133, 0.68765),
    vec3<f32>(0.07710, -0.08871, 0.55387),
    vec3<f32>(0.09569, -0.02800, 0.41042),
    vec3<f32>(0.10917, -0.01456, 0.29613),
    vec3<f32>(0.11813, -0.01052, 0.20481),
    vec3<f32>(0.12469, -0.00904, 0.13463),
    vec3<f32>(0.12958, -0.00864, 0.08432),
    vec3<f32>(0.13406, -0.00898, 0.05135),
    vec3<f32>(0.13801, -0.01019, 0.03073),
    vec3<f32>(0.14324, -0.01110, 0.01861),
    vec3<f32>(0.14801, -0.01354, 0.01132),
    vec3<f32>(0.15359, -0.01614, 0.00706),
    vec3<f32>(0.15945, -0.01922, 0.00454),
    vec3<f32>(0.16688, -0.02116, 0.00304),
    vec3<f32>(0.17552, -0.02363, 0.00212),
    vec3<f32>(0.17956, -0.02606, 0.00145),
    vec3<f32>(0.18275, -0.02887, 0.00102),
    vec3<f32>(0.19293, -0.03270, 0.00078),
    vec3<f32>(0.20081, -0.03492, 0.00059),
    vec3<f32>(0.20817, -0.03607, 0.00046),
    vec3<f32>(0.21658, -0.03714, 0.00036),
    vec3<f32>(0.22866, -0.03827, 0.00030),
    vec3<f32>(0.23912, -0.03832, 0.00025),
    vec3<f32>(0.24736, -0.03918, 0.00020),
    vec3<f32>(0.26573, -0.04071, 0.00017),
    vec3<f32>(0.26821, -0.04382, 0.00013),
    vec3<f32>(0.28767, -0.03860, 0.00012),
    vec3<f32>(0.30592, -0.03690, 0.00010),
    vec3<f32>(0.31228, -0.04032, 0.00008),
    vec3<f32>(0.35297, -0.03136, 0.00008),
    vec3<f32>(0.35570, -0.02365, 0.00006),
    vec3<f32>(0.37077, -0.00281, 0.00006),
    vec3<f32>(0.07075, -0.18042, 0.69478),
    vec3<f32>(0.08974, -0.10806, 0.58263),
    vec3<f32>(0.11306, -0.04959, 0.45689),
    vec3<f32>(0.13241, -0.02418, 0.35318),
    vec3<f32>(0.14704, -0.01632, 0.26617),
    vec3<f32>(0.15763, -0.01333, 0.19342),
    vec3<f32>(0.16591, -0.01204, 0.13650),
    vec3<f32>(0.17258, -0.01177, 0.09391),
    vec3<f32>(0.17781, -0.01198, 0.06299),
    vec3<f32>(0.18234, -0.01284, 0.04183),
    vec3<f32>(0.18700, -0.01408, 0.02782),
    vec3<f32>(0.19101, -0.01571, 0.01845),
    vec3<f32>(0.19657, -0.01794, 0.01259),
    vec3<f32>(0.20165, -0.02041, 0.00864),
    vec3<f32>(0.20731, -0.02235, 0.00604),
    vec3<f32>(0.21150, -0.02516, 0.00421),
    vec3<f32>(0.21692, -0.02822, 0.00303),
    vec3<f32>(0.22536, -0.03168, 0.00228),
    vec3<f32>(0.23235, -0.03631, 0.00172),
    vec3<f32>(0.23720, -0.03840, 0.00129),
    vec3<f32>(0.24295, -0.04024, 0.00099),
    vec3<f32>(0.25154, -0.04645, 0.00079),
    vec3<f32>(0.26200, -0.04435, 0.00066),
    vec3<f32>(0.26907, -0.04644, 0.00052),
    vec3<f32>(0.28040, -0.04369, 0.00044),
    vec3<f32>(0.28922, -0.05007, 0.00034),
    vec3<f32>(0.30452, -0.04809, 0.00029),
    vec3<f32>(0.31567, -0.04719, 0.00024),
    vec3<f32>(0.33294, -0.04179, 0.00021),
    vec3<f32>(0.35084, -0.03537, 0.00019),
    vec3<f32>(0.37226, -0.02633, 0.00017),
    vec3<f32>(0.37956, 0.00196, 0.00013),
    vec3<f32>(0.08222, -0.17531, 0.69794),
    vec3<f32>(0.10394, -0.13135, 0.60100),
    vec3<f32>(0.13034, -0.08092, 0.49085),
    vec3<f32>(0.15361, -0.04065, 0.39802),
    vec3<f32>(0.17244, -0.02431, 0.31773),
    vec3<f32>(0.18620, -0.01864, 0.24683),
    vec3<f32>(0.19671, -0.01620, 0.18787),
    vec3<f32>(0.20509, -0.01498, 0.13964),
    vec3<f32>(0.21199, -0.01460, 0.10220),
    vec3<f32>(0.21726, -0.01487, 0.07319),
    vec3<f32>(0.22245, -0.01549, 0.05252),
    vec3<f32>(0.22702, -0.01665, 0.03747),
    vec3<f32>(0.23174, -0.01802, 0.02685),
    vec3<f32>(0.23571, -0.01985, 0.01915),
    vec3<f32>(0.23966, -0.02185, 0.01375),
    vec3<f32>(0.24384, -0.02424, 0.00996),
    vec3<f32>(0.24877, -0.02636, 0.00733),
    vec3<f32>(0.25548, -0.02871, 0.00552),
    vec3<f32>(0.26047, -0.03133, 0.00415),
    vec3<f32>(0.26863, -0.03455, 0.00322),
    vec3<f32>(0.27404, -0.03705, 0.00247),
    vec3<f32>(0.28088, -0.03931, 0.00194),
    vec3<f32>(0.29010, -0.04546, 0.00157),
    vec3<f32>(0.29704, -0.04797, 0.00126),
    vec3<f32>(0.30559, -0.04990, 0.00102),
    vec3<f32>(0.31519, -0.04903, 0.00082),
    vec3<f32>(0.32721, -0.04842, 0.00069),
    vec3<f32>(0.33828, -0.04495, 0.00059),
    vec3<f32>(0.35424, -0.04310, 0.00048),
    vec3<f32>(0.36868, -0.03925, 0.00042),
    vec3<f32>(0.38570, -0.02709, 0.00037),
    vec3<f32>(0.39707, 0.00103, 0.00030),
    vec3<f32>(0.09597, -0.17397, 0.69862),
    vec3<f32>(0.11972, -0.15003, 0.61474),
    vec3<f32>(0.14796, -0.10394, 0.51662),
    vec3<f32>(0.17350, -0.06278, 0.43321),
    vec3<f32>(0.19481, -0.03698, 0.35989),
    vec3<f32>(0.21136, -0.02667, 0.29352),
    vec3<f32>(0.22369, -0.02186, 0.23483),
    vec3<f32>(0.23330, -0.01962, 0.18491),
    vec3<f32>(0.24109, -0.01854, 0.14298),
    vec3<f32>(0.24787, -0.01810, 0.10960),
    vec3<f32>(0.25359, -0.01829, 0.08309),
    vec3<f32>(0.25878, -0.01882, 0.06268),
    vec3<f32>(0.26320, -0.01990, 0.04689),
    vec3<f32>(0.26831, -0.02103, 0.03539),
    vec3<f32>(0.27305, -0.02243, 0.02666),
    vec3<f32>(0.27810, -0.02425, 0.02015),
    vec3<f32>(0.28206, -0.02611, 0.01519),
    vec3<f32>(0.28734, -0.02809, 0.01160),
    vec3<f32>(0.29228, -0.03045, 0.00888),
    vec3<f32>(0.29719, -0.03211, 0.00683),
    vec3<f32>(0.30256, -0.03413, 0.00531),
    vec3<f32>(0.30857, -0.03666, 0.00417),
    vec3<f32>(0.31652, -0.03882, 0.00334),
    vec3<f32>(0.32438, -0.04150, 0.00270),
    vec3<f32>(0.33291, -0.04323, 0.00220),
    vec3<f32>(0.34012, -0.04376, 0.00178),
    vec3<f32>(0.35087, -0.04590, 0.00148),
    vec3<f32>(0.36243, -0.04591, 0.00123),
    vec3<f32>(0.37467, -0.04202, 0.00101),
    vec3<f32>(0.38986, -0.03859, 0.00087),
    vec3<f32>(0.40394, -0.03046, 0.00073),
    vec3<f32>(0.41719, 0.00025, 0.00061),
    vec3<f32>(0.11173, -0.17686, 0.69840),
    vec3<f32>(0.13694, -0.16229, 0.62456),
    vec3<f32>(0.16797, -0.12071, 0.53780),
    vec3<f32>(0.19358, -0.08778, 0.46227),
    vec3<f32>(0.21571, -0.05746, 0.39486),
    vec3<f32>(0.23427, -0.03882, 0.33234),
    vec3<f32>(0.24900, -0.03044, 0.27724),
    vec3<f32>(0.26011, -0.02620, 0.22722),
    vec3<f32>(0.26884, -0.02412, 0.18345),
    vec3<f32>(0.27668, -0.02290, 0.14737),
    vec3<f32>(0.28326, -0.02247, 0.11687),
    vec3<f32>(0.28928, -0.02235, 0.09223),
    vec3<f32>(0.29445, -0.02283, 0.07219),
    vec3<f32>(0.29932, -0.02349, 0.05639),
    vec3<f32>(0.30454, -0.02444, 0.04424),
    vec3<f32>(0.30943, -0.02562, 0.03460),
    vec3<f32>(0.31431, -0.02725, 0.02709),
    vec3<f32>(0.31861, -0.02859, 0.02113),
    vec3<f32>(0.32326, -0.03047, 0.01656),
    vec3<f32>(0.32881, -0.03199, 0.01309),
    vec3<f32>(0.33479, -0.03417, 0.01041),
    vec3<f32>(0.34094, -0.03618, 0.00831),
    vec3<f32>(0.34705, -0.03771, 0.00665),
    vec3<f32>(0.35341, -0.03920, 0.00534),
    vec3<f32>(0.36079, -0.04070, 0.00434),
    vec3<f32>(0.36863, -0.04138, 0.00355),
    vec3<f32>(0.37512, -0.04066, 0.00288),
    vec3<f32>(0.38607, -0.04125, 0.00241),
    vec3<f32>(0.39611, -0.03916, 0.00200),
    vec3<f32>(0.41085, -0.03764, 0.00170),
    vec3<f32>(0.42341, -0.02956, 0.00142),
    vec3<f32>(0.43959, 0.00020, 0.00123),
    vec3<f32>(0.12869, -0.17952, 0.69766),
    vec3<f32>(0.15653, -0.16921, 0.63215),
    vec3<f32>(0.18847, -0.13634, 0.55391),
    vec3<f32>(0.21397, -0.10854, 0.48615),
    vec3<f32>(0.23632, -0.08164, 0.42355),
    vec3<f32>(0.25652, -0.05663, 0.36707),
    vec3<f32>(0.27273, -0.04256, 0.31348),
    vec3<f32>(0.28564, -0.03522, 0.26549),
    vec3<f32>(0.29568, -0.03124, 0.22185),
    vec3<f32>(0.30413, -0.02895, 0.18403),
    vec3<f32>(0.31142, -0.02760, 0.15141),
    vec3<f32>(0.31801, -0.02688, 0.12380),
    vec3<f32>(0.32424, -0.02653, 0.10104),
    vec3<f32>(0.32941, -0.02669, 0.08149),
    vec3<f32>(0.33479, -0.02714, 0.06598),
    vec3<f32>(0.33933, -0.02784, 0.05291),
    vec3<f32>(0.34444, -0.02878, 0.04275),
    vec3<f32>(0.34892, -0.02988, 0.03428),
    vec3<f32>(0.35415, -0.03136, 0.02771),
    vec3<f32>(0.35873, -0.03261, 0.02222),
    vec3<f32>(0.36457, -0.03429, 0.01807),
    vec3<f32>(0.36975, -0.03567, 0.01456),
    vec3<f32>(0.37684, -0.03742, 0.01195),
    vec3<f32>(0.38258, -0.03792, 0.00969),
    vec3<f32>(0.39038, -0.03954, 0.00798),
    vec3<f32>(0.39755, -0.04002, 0.00653),
    vec3<f32>(0.40428, -0.04014, 0.00534),
    vec3<f32>(0.41192, -0.03889, 0.00441),
    vec3<f32>(0.42141, -0.03739, 0.00368),
    vec3<f32>(0.43074, -0.03386, 0.00307),
    vec3<f32>(0.44659, -0.02810, 0.00264),
    vec3<f32>(0.46013, 0.00013, 0.00224),
    vec3<f32>(0.14693, -0.17953, 0.69641),
    vec3<f32>(0.17828, -0.17294, 0.63746),
    vec3<f32>(0.20991, -0.14837, 0.56861),
    vec3<f32>(0.23513, -0.12458, 0.50592),
    vec3<f32>(0.25809, -0.10127, 0.44888),
    vec3<f32>(0.27850, -0.07912, 0.39646),
    vec3<f32>(0.29576, -0.05884, 0.34628),
    vec3<f32>(0.30999, -0.04715, 0.30001),
    vec3<f32>(0.32128, -0.04041, 0.25727),
    vec3<f32>(0.33053, -0.03637, 0.21872),
    vec3<f32>(0.33854, -0.03401, 0.18530),
    vec3<f32>(0.34549, -0.03244, 0.15569),
    vec3<f32>(0.35212, -0.03165, 0.13073),
    vec3<f32>(0.35806, -0.03113, 0.10901),
    vec3<f32>(0.36371, -0.03104, 0.09059),
    vec3<f32>(0.36901, -0.03134, 0.07509),
    vec3<f32>(0.37416, -0.03173, 0.06205),
    vec3<f32>(0.37907, -0.03225, 0.05112),
    vec3<f32>(0.38378, -0.03304, 0.04199),
    vec3<f32>(0.38887, -0.03406, 0.03458),
    vec3<f32>(0.39366, -0.03515, 0.02839),
    vec3<f32>(0.39953, -0.03594, 0.02356),
    vec3<f32>(0.40534, -0.03728, 0.01946),
    vec3<f32>(0.41134, -0.03825, 0.01604),
    vec3<f32>(0.41832, -0.03910, 0.01337),
    vec3<f32>(0.42583, -0.03960, 0.01115),
    vec3<f32>(0.43323, -0.03950, 0.00925),
    vec3<f32>(0.44084, -0.03877, 0.00766),
    vec3<f32>(0.44897, -0.03647, 0.00639),
    vec3<f32>(0.45832, -0.03283, 0.00536),
    vec3<f32>(0.47095, -0.02659, 0.00456),
    vec3<f32>(0.48340, -0.00002, 0.00390),
    vec3<f32>(0.16755, -0.17802, 0.69548),
    vec3<f32>(0.20139, -0.17499, 0.64297),
    vec3<f32>(0.23191, -0.15708, 0.57917),
    vec3<f32>(0.25781, -0.13619, 0.52314),
    vec3<f32>(0.28103, -0.11601, 0.47074),
    vec3<f32>(0.30124, -0.09763, 0.42115),
    vec3<f32>(0.31874, -0.07926, 0.37424),
    vec3<f32>(0.33379, -0.06262, 0.33015),
    vec3<f32>(0.34648, -0.05277, 0.29017),
    vec3<f32>(0.35662, -0.04616, 0.25188),
    vec3<f32>(0.36536, -0.04217, 0.21825),
    vec3<f32>(0.37289, -0.03952, 0.18762),
    vec3<f32>(0.37956, -0.03771, 0.16043),
    vec3<f32>(0.38585, -0.03664, 0.13705),
    vec3<f32>(0.39167, -0.03576, 0.11638),
    vec3<f32>(0.39736, -0.03561, 0.09898),
    vec3<f32>(0.40272, -0.03531, 0.08360),
    vec3<f32>(0.40787, -0.03537, 0.07050),
    vec3<f32>(0.41311, -0.03577, 0.05948),
    vec3<f32>(0.41811, -0.03606, 0.04991),
    vec3<f32>(0.42324, -0.03657, 0.04182),
    vec3<f32>(0.42871, -0.03725, 0.03523),
    vec3<f32>(0.43459, -0.03790, 0.02974),
    vec3<f32>(0.44015, -0.03830, 0.02485),
    vec3<f32>(0.44634, -0.03850, 0.02085),
    vec3<f32>(0.45322, -0.03897, 0.01764),
    vec3<f32>(0.46073, -0.03886, 0.01489),
    vec3<f32>(0.46815, -0.03764, 0.01243),
    vec3<f32>(0.47699, -0.03576, 0.01052),
    vec3<f32>(0.48579, -0.03199, 0.00882),
    vec3<f32>(0.49728, -0.02678, 0.00762),
    vec3<f32>(0.50776, -0.00003, 0.00638),
    vec3<f32>(0.19101, -0.17570, 0.69518),
    vec3<f32>(0.22471, -0.17630, 0.64677),
    vec3<f32>(0.25559, -0.16233, 0.58896),
    vec3<f32>(0.28173, -0.14459, 0.53726),
    vec3<f32>(0.30495, -0.12739, 0.48924),
    vec3<f32>(0.32541, -0.11162, 0.44375),
    vec3<f32>(0.34337, -0.09667, 0.40045),
    vec3<f32>(0.35848, -0.08188, 0.35844),
    vec3<f32>(0.37152, -0.06821, 0.31901),
    vec3<f32>(0.38267, -0.05887, 0.28296),
    vec3<f32>(0.39205, -0.05240, 0.24905),
    vec3<f32>(0.40013, -0.04793, 0.21813),
    vec3<f32>(0.40731, -0.04499, 0.19041),
    vec3<f32>(0.41385, -0.04300, 0.16557),
    vec3<f32>(0.41996, -0.04151, 0.14360),
    vec3<f32>(0.42572, -0.04033, 0.12396),
    vec3<f32>(0.43136, -0.03975, 0.10719),
    vec3<f32>(0.43675, -0.03947, 0.09240),
    vec3<f32>(0.44210, -0.03943, 0.07951),
    vec3<f32>(0.44729, -0.03917, 0.06811),
    vec3<f32>(0.45254, -0.03889, 0.05809),
    vec3<f32>(0.45786, -0.03887, 0.04960),
    vec3<f32>(0.46336, -0.03909, 0.04242),
    vec3<f32>(0.46904, -0.03903, 0.03607),
    vec3<f32>(0.47514, -0.03922, 0.03098),
    vec3<f32>(0.48162, -0.03917, 0.02650),
    vec3<f32>(0.48829, -0.03827, 0.02249),
    vec3<f32>(0.49548, -0.03702, 0.01911),
    vec3<f32>(0.50339, -0.03465, 0.01630),
    vec3<f32>(0.51184, -0.03118, 0.01385),
    vec3<f32>(0.52150, -0.02485, 0.01187),
    vec3<f32>(0.53151, -0.00021, 0.01004),
    vec3<f32>(0.21608, -0.17314, 0.69404),
    vec3<f32>(0.24910, -0.17599, 0.65077),
    vec3<f32>(0.28069, -0.16514, 0.59738),
    vec3<f32>(0.30724, -0.15021, 0.55038),
    vec3<f32>(0.33032, -0.13557, 0.50616),
    vec3<f32>(0.35096, -0.12161, 0.46415),
    vec3<f32>(0.36879, -0.10876, 0.42260),
    vec3<f32>(0.38457, -0.09665, 0.38393),
    vec3<f32>(0.39755, -0.08454, 0.34548),
    vec3<f32>(0.40917, -0.07412, 0.31090),
    vec3<f32>(0.41915, -0.06463, 0.27757),
    vec3<f32>(0.42790, -0.05848, 0.24745),
    vec3<f32>(0.43555, -0.05371, 0.21932),
    vec3<f32>(0.44253, -0.05046, 0.19400),
    vec3<f32>(0.44886, -0.04821, 0.17119),
    vec3<f32>(0.45491, -0.04588, 0.15001),
    vec3<f32>(0.46058, -0.04438, 0.13153),
    vec3<f32>(0.46590, -0.04412, 0.11577),
    vec3<f32>(0.47137, -0.04304, 0.10099),
    vec3<f32>(0.47670, -0.04215, 0.08803),
    vec3<f32>(0.48207, -0.04161, 0.07655),
    vec3<f32>(0.48730, -0.04144, 0.06667),
    vec3<f32>(0.49275, -0.04059, 0.05763),
    vec3<f32>(0.49832, -0.04032, 0.05000),
    vec3<f32>(0.50411, -0.03974, 0.04326),
    vec3<f32>(0.51004, -0.03905, 0.03745),
    vec3<f32>(0.51646, -0.03800, 0.03233),
    vec3<f32>(0.52320, -0.03639, 0.02793),
    vec3<f32>(0.53028, -0.03436, 0.02410),
    vec3<f32>(0.53801, -0.03031, 0.02070),
    vec3<f32>(0.54612, -0.02493, 0.01799),
    vec3<f32>(0.55540, 0.00004, 0.01521),
    vec3<f32>(0.24162, -0.17052, 0.69373),
    vec3<f32>(0.27454, -0.17439, 0.65370),
    vec3<f32>(0.30746, -0.16579, 0.60556),
    vec3<f32>(0.33408, -0.15358, 0.56229),
    vec3<f32>(0.35697, -0.14112, 0.52099),
    vec3<f32>(0.37775, -0.12867, 0.48220),
    vec3<f32>(0.39587, -0.11735, 0.44396),
    vec3<f32>(0.41165, -0.10700, 0.40686),
    vec3<f32>(0.42539, -0.09729, 0.37145),
    vec3<f32>(0.43716, -0.08817, 0.33754),
    vec3<f32>(0.44735, -0.07945, 0.30538),
    vec3<f32>(0.45639, -0.07137, 0.27528),
    vec3<f32>(0.46453, -0.06390, 0.24688),
    vec3<f32>(0.47188, -0.05902, 0.22137),
    vec3<f32>(0.47840, -0.05627, 0.19867),
    vec3<f32>(0.48473, -0.05274, 0.17677),
    vec3<f32>(0.49060, -0.05014, 0.15718),
    vec3<f32>(0.49627, -0.04809, 0.13948),
    vec3<f32>(0.50156, -0.04704, 0.12389),
    vec3<f32>(0.50672, -0.04617, 0.10988),
    vec3<f32>(0.51205, -0.04471, 0.09688),
    vec3<f32>(0.51720, -0.04402, 0.08560),
    vec3<f32>(0.52258, -0.04284, 0.07528),
    vec3<f32>(0.52812, -0.04140, 0.06603),
    vec3<f32>(0.53331, -0.04084, 0.05819),
    vec3<f32>(0.53939, -0.03922, 0.05082),
    vec3<f32>(0.54508, -0.03852, 0.04467),
    vec3<f32>(0.55110, -0.03648, 0.03901),
    vec3<f32>(0.55773, -0.03362, 0.03404),
    vec3<f32>(0.56432, -0.02977, 0.02969),
    vec3<f32>(0.57204, -0.02257, 0.02565),
    vec3<f32>(0.58012, 0.00013, 0.02208),
    vec3<f32>(0.26781, -0.16726, 0.69374),
    vec3<f32>(0.30184, -0.17130, 0.65782),
    vec3<f32>(0.33546, -0.16494, 0.61300),
    vec3<f32>(0.36236, -0.15479, 0.57350),
    vec3<f32>(0.38543, -0.14389, 0.53560),
    vec3<f32>(0.40587, -0.13313, 0.49892),
    vec3<f32>(0.42394, -0.12315, 0.46321),
    vec3<f32>(0.43980, -0.11396, 0.42810),
    vec3<f32>(0.45355, -0.10555, 0.39357),
    vec3<f32>(0.46600, -0.09751, 0.36179),
    vec3<f32>(0.47658, -0.08994, 0.33055),
    vec3<f32>(0.48605, -0.08303, 0.30167),
    vec3<f32>(0.49437, -0.07661, 0.27438),
    vec3<f32>(0.50188, -0.07012, 0.24851),
    vec3<f32>(0.50886, -0.06435, 0.22461),
    vec3<f32>(0.51521, -0.06079, 0.20331),
    vec3<f32>(0.52114, -0.05751, 0.18338),
    vec3<f32>(0.52686, -0.05490, 0.16512),
    vec3<f32>(0.53234, -0.05237, 0.14824),
    vec3<f32>(0.53760, -0.05016, 0.13281),
    vec3<f32>(0.54305, -0.04763, 0.11850),
    vec3<f32>(0.54802, -0.04636, 0.10604),
    vec3<f32>(0.55334, -0.04452, 0.09447),
    vec3<f32>(0.55850, -0.04311, 0.08417),
    vec3<f32>(0.56350, -0.04186, 0.07499),
    vec3<f32>(0.56858, -0.04059, 0.06675),
    vec3<f32>(0.57426, -0.03828, 0.05906),
    vec3<f32>(0.57961, -0.03642, 0.05240),
    vec3<f32>(0.58579, -0.03293, 0.04618),
    vec3<f32>(0.59207, -0.02837, 0.04061),
    vec3<f32>(0.59839, -0.02183, 0.03571),
    vec3<f32>(0.60588, 0.00014, 0.03099),
    vec3<f32>(0.29552, -0.16307, 0.69478),
    vec3<f32>(0.33034, -0.16735, 0.66097),
    vec3<f32>(0.36464, -0.16269, 0.62010),
    vec3<f32>(0.39162, -0.15439, 0.58318),
    vec3<f32>(0.41468, -0.14491, 0.54812),
    vec3<f32>(0.43479, -0.13568, 0.51374),
    vec3<f32>(0.45273, -0.12677, 0.48033),
    vec3<f32>(0.46884, -0.11827, 0.44784),
    vec3<f32>(0.48278, -0.11077, 0.41543),
    vec3<f32>(0.49535, -0.10366, 0.38456),
    vec3<f32>(0.50635, -0.09707, 0.35481),
    vec3<f32>(0.51611, -0.09088, 0.32656),
    vec3<f32>(0.52482, -0.08505, 0.29983),
    vec3<f32>(0.53261, -0.07920, 0.27402),
    vec3<f32>(0.53981, -0.07391, 0.25049),
    vec3<f32>(0.54631, -0.06982, 0.22916),
    vec3<f32>(0.55239, -0.06584, 0.20899),
    vec3<f32>(0.55818, -0.06111, 0.18974),
    vec3<f32>(0.56348, -0.05885, 0.17283),
    vec3<f32>(0.56875, -0.05560, 0.15672),
    vec3<f32>(0.57406, -0.05216, 0.14161),
    vec3<f32>(0.57898, -0.04974, 0.12804),
    vec3<f32>(0.58395, -0.04738, 0.11552),
    vec3<f32>(0.58890, -0.04525, 0.10412),
    vec3<f32>(0.59356, -0.04361, 0.09392),
    vec3<f32>(0.59866, -0.04122, 0.08435),
    vec3<f32>(0.60366, -0.03869, 0.07566),
    vec3<f32>(0.60857, -0.03626, 0.06785),
    vec3<f32>(0.61392, -0.03267, 0.06058),
    vec3<f32>(0.61896, -0.02853, 0.05418),
    vec3<f32>(0.62446, -0.02146, 0.04812),
    vec3<f32>(0.63114, 0.00013, 0.04224),
    vec3<f32>(0.32493, -0.15800, 0.69636),
    vec3<f32>(0.36044, -0.16239, 0.66479),
    vec3<f32>(0.39500, -0.15918, 0.62662),
    vec3<f32>(0.42214, -0.15229, 0.59208),
    vec3<f32>(0.44504, -0.14422, 0.55948),
    vec3<f32>(0.46513, -0.13589, 0.52832),
    vec3<f32>(0.48260, -0.12801, 0.49686),
    vec3<f32>(0.49819, -0.12058, 0.46577),
    vec3<f32>(0.51220, -0.11368, 0.43550),
    vec3<f32>(0.52491, -0.10715, 0.40640),
    vec3<f32>(0.53607, -0.10121, 0.37791),
    vec3<f32>(0.54604, -0.09561, 0.35063),
    vec3<f32>(0.55497, -0.09044, 0.32440),
    vec3<f32>(0.56304, -0.08553, 0.29963),
    vec3<f32>(0.57042, -0.08073, 0.27592),
    vec3<f32>(0.57716, -0.07643, 0.25430),
    vec3<f32>(0.58338, -0.07244, 0.23411),
    vec3<f32>(0.58922, -0.06816, 0.21474),
    vec3<f32>(0.59463, -0.06506, 0.19748),
    vec3<f32>(0.59983, -0.06156, 0.18085),
    vec3<f32>(0.60510, -0.05721, 0.16496),
    vec3<f32>(0.60997, -0.05394, 0.15071),
    vec3<f32>(0.61473, -0.05071, 0.13745),
    vec3<f32>(0.61957, -0.04764, 0.12513),
    vec3<f32>(0.62409, -0.04512, 0.11401),
    vec3<f32>(0.62852, -0.04243, 0.10365),
    vec3<f32>(0.63251, -0.04049, 0.09444),
    vec3<f32>(0.63750, -0.03634, 0.08526),
    vec3<f32>(0.64231, -0.03217, 0.07697),
    vec3<f32>(0.64613, -0.02798, 0.06969),
    vec3<f32>(0.65086, -0.02084, 0.06274),
    vec3<f32>(0.65651, -0.00002, 0.05589),
    vec3<f32>(0.35603, -0.15221, 0.69769),
    vec3<f32>(0.39159, -0.15659, 0.66832),
    vec3<f32>(0.42682, -0.15414, 0.63306),
    vec3<f32>(0.45440, -0.14815, 0.60175),
    vec3<f32>(0.47706, -0.14135, 0.57114),
    vec3<f32>(0.49652, -0.13430, 0.54130),
    vec3<f32>(0.51370, -0.12720, 0.51227),
    vec3<f32>(0.52869, -0.12066, 0.48316),
    vec3<f32>(0.54234, -0.11418, 0.45520),
    vec3<f32>(0.55442, -0.10835, 0.42705),
    vec3<f32>(0.56541, -0.10297, 0.39979),
    vec3<f32>(0.57520, -0.09810, 0.37306),
    vec3<f32>(0.58426, -0.09325, 0.34799),
    vec3<f32>(0.59238, -0.08885, 0.32368),
    vec3<f32>(0.59985, -0.08462, 0.30051),
    vec3<f32>(0.60666, -0.08047, 0.27914),
    vec3<f32>(0.61307, -0.07647, 0.25902),
    vec3<f32>(0.61890, -0.07278, 0.24017),
    vec3<f32>(0.62438, -0.06918, 0.22242),
    vec3<f32>(0.62953, -0.06581, 0.20569),
    vec3<f32>(0.63458, -0.06234, 0.18950),
    vec3<f32>(0.63958, -0.05873, 0.17436),
    vec3<f32>(0.64422, -0.05531, 0.16053),
    vec3<f32>(0.64882, -0.05182, 0.14758),
    vec3<f32>(0.65331, -0.04822, 0.13555),
    vec3<f32>(0.65733, -0.04527, 0.12469),
    vec3<f32>(0.66150, -0.04160, 0.11431),
    vec3<f32>(0.66582, -0.03748, 0.10458),
    vec3<f32>(0.66990, -0.03270, 0.09545),
    vec3<f32>(0.67332, -0.02788, 0.08731),
    vec3<f32>(0.67675, -0.02071, 0.07957),
    vec3<f32>(0.68186, 0.00002, 0.07179),
    vec3<f32>(0.38874, -0.14547, 0.69990),
    vec3<f32>(0.42458, -0.14938, 0.67322),
    vec3<f32>(0.46012, -0.14757, 0.63986),
    vec3<f32>(0.48761, -0.14257, 0.61072),
    vec3<f32>(0.51008, -0.13671, 0.58210),
    vec3<f32>(0.52938, -0.13046, 0.55452),
    vec3<f32>(0.54611, -0.12415, 0.52757),
    vec3<f32>(0.56050, -0.11845, 0.49993),
    vec3<f32>(0.57333, -0.11284, 0.47308),
    vec3<f32>(0.58470, -0.10773, 0.44623),
    vec3<f32>(0.59503, -0.10264, 0.42075),
    vec3<f32>(0.60417, -0.09831, 0.39479),
    vec3<f32>(0.61278, -0.09386, 0.37078),
    vec3<f32>(0.62064, -0.08976, 0.34736),
    vec3<f32>(0.62794, -0.08593, 0.32486),
    vec3<f32>(0.63473, -0.08203, 0.30393),
    vec3<f32>(0.64102, -0.07852, 0.28339),
    vec3<f32>(0.64684, -0.07474, 0.26497),
    vec3<f32>(0.65232, -0.07134, 0.24680),
    vec3<f32>(0.65750, -0.06788, 0.23017),
    vec3<f32>(0.66247, -0.06462, 0.21383),
    vec3<f32>(0.66730, -0.06134, 0.19836),
    vec3<f32>(0.67176, -0.05808, 0.18437),
    vec3<f32>(0.67590, -0.05475, 0.17126),
    vec3<f32>(0.68040, -0.05106, 0.15847),
    vec3<f32>(0.68408, -0.04764, 0.14730),
    vec3<f32>(0.68813, -0.04367, 0.13611),
    vec3<f32>(0.69178, -0.03955, 0.12594),
    vec3<f32>(0.69592, -0.03412, 0.11582),
    vec3<f32>(0.69962, -0.02813, 0.10669),
    vec3<f32>(0.70287, -0.02016, 0.09818),
    vec3<f32>(0.70573, 0.00006, 0.09005),
    vec3<f32>(0.42286, -0.13764, 0.70253),
    vec3<f32>(0.45893, -0.14091, 0.67808),
    vec3<f32>(0.49450, -0.13944, 0.64711),
    vec3<f32>(0.52171, -0.13527, 0.61953),
    vec3<f32>(0.54404, -0.13016, 0.59306),
    vec3<f32>(0.56282, -0.12479, 0.56710),
    vec3<f32>(0.57891, -0.11949, 0.54128),
    vec3<f32>(0.59290, -0.11426, 0.51588),
    vec3<f32>(0.60505, -0.10951, 0.48993),
    vec3<f32>(0.61587, -0.10470, 0.46536),
    vec3<f32>(0.62546, -0.10029, 0.44072),
    vec3<f32>(0.63399, -0.09638, 0.41598),
    vec3<f32>(0.64186, -0.09229, 0.39289),
    vec3<f32>(0.64911, -0.08880, 0.36972),
    vec3<f32>(0.65567, -0.08519, 0.34812),
    vec3<f32>(0.66186, -0.08157, 0.32779),
    vec3<f32>(0.66775, -0.07846, 0.30734),
    vec3<f32>(0.67323, -0.07504, 0.28886),
    vec3<f32>(0.67844, -0.07174, 0.27113),
    vec3<f32>(0.68333, -0.06833, 0.25452),
    vec3<f32>(0.68809, -0.06521, 0.23828),
    vec3<f32>(0.69262, -0.06204, 0.22301),
    vec3<f32>(0.69697, -0.05878, 0.20869),
    vec3<f32>(0.70127, -0.05553, 0.19491),
    vec3<f32>(0.70529, -0.05205, 0.18216),
    vec3<f32>(0.70896, -0.04825, 0.17048),
    vec3<f32>(0.71278, -0.04429, 0.15888),
    vec3<f32>(0.71635, -0.03988, 0.14822),
    vec3<f32>(0.71997, -0.03495, 0.13785),
    vec3<f32>(0.72323, -0.02900, 0.12826),
    vec3<f32>(0.72673, -0.02079, 0.11891),
    vec3<f32>(0.72944, 0.00004, 0.11016),
    vec3<f32>(0.45873, -0.12835, 0.70614),
    vec3<f32>(0.49433, -0.13100, 0.68304),
    vec3<f32>(0.52949, -0.12981, 0.65400),
    vec3<f32>(0.55633, -0.12616, 0.62850),
    vec3<f32>(0.57809, -0.12174, 0.60424),
    vec3<f32>(0.59634, -0.11714, 0.57985),
    vec3<f32>(0.61180, -0.11273, 0.55495),
    vec3<f32>(0.62517, -0.10827, 0.53092),
    vec3<f32>(0.63669, -0.10407, 0.50671),
    vec3<f32>(0.64685, -0.09994, 0.48305),
    vec3<f32>(0.65584, -0.09624, 0.45902),
    vec3<f32>(0.66376, -0.09244, 0.43645),
    vec3<f32>(0.67113, -0.08921, 0.41315),
    vec3<f32>(0.67765, -0.08575, 0.39173),
    vec3<f32>(0.68370, -0.08256, 0.37068),
    vec3<f32>(0.68930, -0.07941, 0.35059),
    vec3<f32>(0.69443, -0.07619, 0.33162),
    vec3<f32>(0.69947, -0.07326, 0.31286),
    vec3<f32>(0.70415, -0.07019, 0.29534),
    vec3<f32>(0.70855, -0.06708, 0.27878),
    vec3<f32>(0.71287, -0.06409, 0.26263),
    vec3<f32>(0.71661, -0.06080, 0.24796),
    vec3<f32>(0.72066, -0.05775, 0.23332),
    vec3<f32>(0.72451, -0.05456, 0.21962),
    vec3<f32>(0.72821, -0.05117, 0.20663),
    vec3<f32>(0.73152, -0.04735, 0.19465),
    vec3<f32>(0.73501, -0.04351, 0.18279),
    vec3<f32>(0.73849, -0.03929, 0.17160),
    vec3<f32>(0.74160, -0.03433, 0.16118),
    vec3<f32>(0.74481, -0.02845, 0.15104),
    vec3<f32>(0.74776, -0.02023, 0.14164),
    vec3<f32>(0.75105, 0.00006, 0.13208),
    vec3<f32>(0.49554, -0.11754, 0.70978),
    vec3<f32>(0.53027, -0.11957, 0.68862),
    vec3<f32>(0.56475, -0.11844, 0.66139),
    vec3<f32>(0.59075, -0.11545, 0.63717),
    vec3<f32>(0.61170, -0.11182, 0.61414),
    vec3<f32>(0.62919, -0.10788, 0.59143),
    vec3<f32>(0.64398, -0.10410, 0.56846),
    vec3<f32>(0.65664, -0.10044, 0.54542),
    vec3<f32>(0.66758, -0.09697, 0.52211),
    vec3<f32>(0.67700, -0.09338, 0.49989),
    vec3<f32>(0.68535, -0.09011, 0.47731),
    vec3<f32>(0.69283, -0.08701, 0.45504),
    vec3<f32>(0.69943, -0.08398, 0.43352),
    vec3<f32>(0.70556, -0.08119, 0.41218),
    vec3<f32>(0.71100, -0.07822, 0.39227),
    vec3<f32>(0.71624, -0.07555, 0.37245),
    vec3<f32>(0.72083, -0.07263, 0.35421),
    vec3<f32>(0.72523, -0.06975, 0.33639),
    vec3<f32>(0.72925, -0.06691, 0.31941),
    vec3<f32>(0.73339, -0.06419, 0.30275),
    vec3<f32>(0.73715, -0.06130, 0.28712),
    vec3<f32>(0.74070, -0.05852, 0.27199),
    vec3<f32>(0.74402, -0.05539, 0.25799),
    vec3<f32>(0.74744, -0.05231, 0.24427),
    vec3<f32>(0.75049, -0.04891, 0.23147),
    vec3<f32>(0.75399, -0.04558, 0.21879),
    vec3<f32>(0.75685, -0.04169, 0.20716),
    vec3<f32>(0.75973, -0.03736, 0.19611),
    vec3<f32>(0.76249, -0.03256, 0.18534),
    vec3<f32>(0.76538, -0.02662, 0.17518),
    vec3<f32>(0.76785, -0.01865, 0.16553),
    vec3<f32>(0.77115, 0.00005, 0.15588),
    vec3<f32>(0.53272, -0.10493, 0.71478),
    vec3<f32>(0.56610, -0.10643, 0.69461),
    vec3<f32>(0.59929, -0.10534, 0.66938),
    vec3<f32>(0.62423, -0.10298, 0.64618),
    vec3<f32>(0.64430, -0.10006, 0.62412),
    vec3<f32>(0.66087, -0.09686, 0.60285),
    vec3<f32>(0.67490, -0.09377, 0.58132),
    vec3<f32>(0.68693, -0.09079, 0.55910),
    vec3<f32>(0.69725, -0.08792, 0.53711),
    vec3<f32>(0.70612, -0.08524, 0.51494),
    vec3<f32>(0.71373, -0.08232, 0.49425),
    vec3<f32>(0.72045, -0.07970, 0.47333),
    vec3<f32>(0.72654, -0.07708, 0.45290),
    vec3<f32>(0.73215, -0.07461, 0.43265),
    vec3<f32>(0.73731, -0.07219, 0.41291),
    vec3<f32>(0.74188, -0.06976, 0.39410),
    vec3<f32>(0.74597, -0.06728, 0.37624),
    vec3<f32>(0.74997, -0.06490, 0.35873),
    vec3<f32>(0.75337, -0.06230, 0.34249),
    vec3<f32>(0.75709, -0.05978, 0.32632),
    vec3<f32>(0.76060, -0.05720, 0.31088),
    vec3<f32>(0.76378, -0.05462, 0.29607),
    vec3<f32>(0.76659, -0.05180, 0.28230),
    vec3<f32>(0.76955, -0.04891, 0.26889),
    vec3<f32>(0.77230, -0.04571, 0.25622),
    vec3<f32>(0.77514, -0.04252, 0.24377),
    vec3<f32>(0.77793, -0.03908, 0.23184),
    vec3<f32>(0.78043, -0.03509, 0.22064),
    vec3<f32>(0.78282, -0.03041, 0.21005),
    vec3<f32>(0.78468, -0.02457, 0.20018),
    vec3<f32>(0.78754, -0.01737, 0.19021),
    vec3<f32>(0.78995, 0.00006, 0.18089),
    vec3<f32>(0.56932, -0.09075, 0.71955),
    vec3<f32>(0.60103, -0.09168, 0.70070),
    vec3<f32>(0.63267, -0.09087, 0.67652),
    vec3<f32>(0.65651, -0.08897, 0.65469),
    vec3<f32>(0.67543, -0.08664, 0.63411),
    vec3<f32>(0.69104, -0.08420, 0.61379),
    vec3<f32>(0.70419, -0.08174, 0.59365),
    vec3<f32>(0.71550, -0.07948, 0.57227),
    vec3<f32>(0.72506, -0.07710, 0.55184),
    vec3<f32>(0.73326, -0.07491, 0.53105),
    vec3<f32>(0.74047, -0.07278, 0.51035),
    vec3<f32>(0.74675, -0.07074, 0.49002),
    vec3<f32>(0.75230, -0.06867, 0.47031),
    vec3<f32>(0.75728, -0.06656, 0.45135),
    vec3<f32>(0.76209, -0.06453, 0.43250),
    vec3<f32>(0.76616, -0.06249, 0.41451),
    vec3<f32>(0.76990, -0.06046, 0.39705),
    vec3<f32>(0.77334, -0.05835, 0.38038),
    vec3<f32>(0.77650, -0.05612, 0.36453),
    vec3<f32>(0.77934, -0.05390, 0.34929),
    vec3<f32>(0.78214, -0.05159, 0.33447),
    vec3<f32>(0.78495, -0.04919, 0.32031),
    vec3<f32>(0.78732, -0.04660, 0.30694),
    vec3<f32>(0.78980, -0.04409, 0.29376),
    vec3<f32>(0.79245, -0.04133, 0.28119),
    vec3<f32>(0.79502, -0.03835, 0.26903),
    vec3<f32>(0.79706, -0.03500, 0.25765),
    vec3<f32>(0.79938, -0.03151, 0.24642),
    vec3<f32>(0.80116, -0.02721, 0.23605),
    vec3<f32>(0.80364, -0.02228, 0.22580),
    vec3<f32>(0.80529, -0.01553, 0.21630),
    vec3<f32>(0.80743, 0.00008, 0.20694),
    vec3<f32>(0.60446, -0.07481, 0.72541),
    vec3<f32>(0.63433, -0.07540, 0.70789),
    vec3<f32>(0.66433, -0.07476, 0.68481),
    vec3<f32>(0.68668, -0.07333, 0.66418),
    vec3<f32>(0.70457, -0.07166, 0.64427),
    vec3<f32>(0.71943, -0.06986, 0.62480),
    vec3<f32>(0.73164, -0.06808, 0.60530),
    vec3<f32>(0.74200, -0.06634, 0.58563),
    vec3<f32>(0.75088, -0.06465, 0.56577),
    vec3<f32>(0.75865, -0.06301, 0.54574),
    vec3<f32>(0.76531, -0.06140, 0.52594),
    vec3<f32>(0.77096, -0.05975, 0.50704),
    vec3<f32>(0.77604, -0.05817, 0.48812),
    vec3<f32>(0.78047, -0.05654, 0.46984),
    vec3<f32>(0.78462, -0.05499, 0.45179),
    vec3<f32>(0.78846, -0.05337, 0.43440),
    vec3<f32>(0.79171, -0.05168, 0.41775),
    vec3<f32>(0.79502, -0.04998, 0.40149),
    vec3<f32>(0.79763, -0.04815, 0.38649),
    vec3<f32>(0.80039, -0.04639, 0.37146),
    vec3<f32>(0.80272, -0.04448, 0.35737),
    vec3<f32>(0.80522, -0.04252, 0.34354),
    vec3<f32>(0.80755, -0.04044, 0.33020),
    vec3<f32>(0.80954, -0.03811, 0.31798),
    vec3<f32>(0.81129, -0.03571, 0.30606),
    vec3<f32>(0.81256, -0.03305, 0.29475),
    vec3<f32>(0.81479, -0.03031, 0.28330),
    vec3<f32>(0.81667, -0.02709, 0.27265),
    vec3<f32>(0.81865, -0.02350, 0.26226),
    vec3<f32>(0.82066, -0.01932, 0.25205),
    vec3<f32>(0.82209, -0.01368, 0.24262),
    vec3<f32>(0.82367, 0.00002, 0.23366),
    vec3<f32>(0.63783, -0.05754, 0.73110),
    vec3<f32>(0.66580, -0.05784, 0.71450),
    vec3<f32>(0.69379, -0.05736, 0.69314),
    vec3<f32>(0.71493, -0.05642, 0.67318),
    vec3<f32>(0.73184, -0.05529, 0.65409),
    vec3<f32>(0.74566, -0.05410, 0.63543),
    vec3<f32>(0.75715, -0.05290, 0.61665),
    vec3<f32>(0.76684, -0.05171, 0.59776),
    vec3<f32>(0.77502, -0.05055, 0.57875),
    vec3<f32>(0.78192, -0.04938, 0.56005),
    vec3<f32>(0.78802, -0.04824, 0.54142),
    vec3<f32>(0.79346, -0.04716, 0.52249),
    vec3<f32>(0.79805, -0.04606, 0.50438),
    vec3<f32>(0.80183, -0.04480, 0.48754),
    vec3<f32>(0.80557, -0.04364, 0.47040),
    vec3<f32>(0.80900, -0.04245, 0.45369),
    vec3<f32>(0.81218, -0.04128, 0.43725),
    vec3<f32>(0.81485, -0.03999, 0.42211),
    vec3<f32>(0.81744, -0.03873, 0.40702),
    vec3<f32>(0.81962, -0.03727, 0.39305),
    vec3<f32>(0.82179, -0.03580, 0.37945),
    vec3<f32>(0.82385, -0.03429, 0.36620),
    vec3<f32>(0.82598, -0.03268, 0.35338),
    vec3<f32>(0.82778, -0.03089, 0.34141),
    vec3<f32>(0.82910, -0.02898, 0.33004),
    vec3<f32>(0.83055, -0.02688, 0.31907),
    vec3<f32>(0.83184, -0.02463, 0.30846),
    vec3<f32>(0.83322, -0.02206, 0.29842),
    vec3<f32>(0.83509, -0.01925, 0.28818),
    vec3<f32>(0.83626, -0.01574, 0.27866),
    vec3<f32>(0.83803, -0.01128, 0.26919),
    vec3<f32>(0.83936, -0.00001, 0.26038),
    vec3<f32>(0.66881, -0.03902, 0.73750),
    vec3<f32>(0.69495, -0.03917, 0.72144),
    vec3<f32>(0.72127, -0.03890, 0.70116),
    vec3<f32>(0.74089, -0.03836, 0.68204),
    vec3<f32>(0.75676, -0.03768, 0.66379),
    vec3<f32>(0.76971, -0.03701, 0.64562),
    vec3<f32>(0.78031, -0.03631, 0.62792),
    vec3<f32>(0.78909, -0.03559, 0.61014),
    vec3<f32>(0.79688, -0.03488, 0.59193),
    vec3<f32>(0.80339, -0.03421, 0.57344),
    vec3<f32>(0.80909, -0.03354, 0.55536),
    vec3<f32>(0.81375, -0.03284, 0.53793),
    vec3<f32>(0.81807, -0.03212, 0.52063),
    vec3<f32>(0.82174, -0.03140, 0.50374),
    vec3<f32>(0.82535, -0.03066, 0.48732),
    vec3<f32>(0.82861, -0.02992, 0.47141),
    vec3<f32>(0.83083, -0.02915, 0.45633),
    vec3<f32>(0.83320, -0.02828, 0.44181),
    vec3<f32>(0.83559, -0.02745, 0.42730),
    vec3<f32>(0.83745, -0.02649, 0.41385),
    vec3<f32>(0.84005, -0.02553, 0.40059),
    vec3<f32>(0.84070, -0.02440, 0.38881),
    vec3<f32>(0.84245, -0.02332, 0.37643),
    vec3<f32>(0.84401, -0.02210, 0.36506),
    vec3<f32>(0.84503, -0.02076, 0.35431),
    vec3<f32>(0.84665, -0.01940, 0.34339),
    vec3<f32>(0.84777, -0.01782, 0.33324),
    vec3<f32>(0.84905, -0.01601, 0.32345),
    vec3<f32>(0.84999, -0.01390, 0.31425),
    vec3<f32>(0.85072, -0.01143, 0.30523),
    vec3<f32>(0.85236, -0.00812, 0.29632),
    vec3<f32>(0.85341, 0.00002, 0.28782),
    vec3<f32>(0.69740, -0.01972, 0.74339),
    vec3<f32>(0.72178, -0.01980, 0.72804),
    vec3<f32>(0.74630, -0.01969, 0.70892),
    vec3<f32>(0.76475, -0.01946, 0.69082),
    vec3<f32>(0.77931, -0.01916, 0.67367),
    vec3<f32>(0.79173, -0.01888, 0.65573),
    vec3<f32>(0.80171, -0.01860, 0.63826),
    vec3<f32>(0.81003, -0.01833, 0.62090),
    vec3<f32>(0.81725, -0.01802, 0.60355),
    vec3<f32>(0.82283, -0.01768, 0.58677),
    vec3<f32>(0.82781, -0.01737, 0.56971),
    vec3<f32>(0.83251, -0.01712, 0.55229),
    vec3<f32>(0.83628, -0.01681, 0.53567),
    vec3<f32>(0.83983, -0.01645, 0.51970),
    vec3<f32>(0.84284, -0.01610, 0.50407),
    vec3<f32>(0.84559, -0.01577, 0.48879),
    vec3<f32>(0.84790, -0.01538, 0.47446),
    vec3<f32>(0.85013, -0.01498, 0.46044),
    vec3<f32>(0.85214, -0.01455, 0.44710),
    vec3<f32>(0.85384, -0.01407, 0.43403),
    vec3<f32>(0.85537, -0.01356, 0.42174),
    vec3<f32>(0.85665, -0.01304, 0.41005),
    vec3<f32>(0.85860, -0.01251, 0.39844),
    vec3<f32>(0.85961, -0.01189, 0.38755),
    vec3<f32>(0.86039, -0.01119, 0.37756),
    vec3<f32>(0.86098, -0.01040, 0.36805),
    vec3<f32>(0.86192, -0.00953, 0.35846),
    vec3<f32>(0.86278, -0.00857, 0.34911),
    vec3<f32>(0.86425, -0.00751, 0.33962),
    vec3<f32>(0.86491, -0.00614, 0.33144),
    vec3<f32>(0.86581, -0.00433, 0.32300),
    vec3<f32>(0.86677, 0.00002, 0.31508),
    vec3<f32>(0.72363, 0.00000, 0.74973),
    vec3<f32>(0.74617, -0.00002, 0.73527),
    vec3<f32>(0.76908, 0.00000, 0.71668),
    vec3<f32>(0.78618, -0.00002, 0.69953),
    vec3<f32>(0.79981, -0.00003, 0.68291),
    vec3<f32>(0.81110, -0.00001, 0.66623),
    vec3<f32>(0.82060, -0.00001, 0.64940),
    vec3<f32>(0.82853, -0.00004, 0.63212),
    vec3<f32>(0.83504, -0.00002, 0.61545),
    vec3<f32>(0.84058, -0.00003, 0.59849),
    vec3<f32>(0.84521, -0.00005, 0.58226),
    vec3<f32>(0.84932, -0.00002, 0.56605),
    vec3<f32>(0.85275, -0.00000, 0.55034),
    vec3<f32>(0.85605, -0.00001, 0.53461),
    vec3<f32>(0.85877, -0.00001, 0.51974),
    vec3<f32>(0.86129, -0.00001, 0.50561),
    vec3<f32>(0.86320, -0.00005, 0.49191),
    vec3<f32>(0.86521, -0.00004, 0.47875),
    vec3<f32>(0.86654, -0.00002, 0.46632),
    vec3<f32>(0.86846, -0.00002, 0.45401),
    vec3<f32>(0.86997, -0.00001, 0.44209),
    vec3<f32>(0.87153, 0.00003, 0.43044),
    vec3<f32>(0.87288, 0.00002, 0.42005),
    vec3<f32>(0.87352, 0.00003, 0.40990),
    vec3<f32>(0.87465, 0.00004, 0.39997),
    vec3<f32>(0.87549, 0.00003, 0.39069),
    vec3<f32>(0.87626, 0.00006, 0.38171),
    vec3<f32>(0.87676, 0.00004, 0.37342),
    vec3<f32>(0.87714, 0.00006, 0.36523),
    vec3<f32>(0.87859, 0.00006, 0.35675),
    vec3<f32>(0.87952, 0.00009, 0.34897),
    vec3<f32>(0.87958, 0.00003, 0.34187),
);
// Zeltner/Burley/Chiang 2022 volume LTC. Same 32x32 coefficients and bilinear
// coordinates as Cycles. This fitted BRDF is only approximately reciprocal.
fn sheen_coefficients(mu:f32,roughness:f32)->vec3<f32> {
    let q=vec2<f32>(clamp(mu,0.0,1.0),clamp(roughness,0.001,1.0))*31.0;
    let ij=min(vec2<u32>(q),vec2<u32>(30u));let f=q-vec2<f32>(ij);
    let i=ij.y*32u+ij.x;
    let coefficients=mix(mix(SHEEN_LTC_TABLE[i],SHEEN_LTC_TABLE[i+1u],f.x),
                         mix(SHEEN_LTC_TABLE[i+32u],SHEEN_LTC_TABLE[i+33u],f.x),f.y);
    // The measured fit has a zero-response corner. Do not divide by its zero
    // transform; this is the same closure validity predicate as Cycles.
    if coefficients.x<1e-5 || coefficients.z<1e-5 {return vec3<f32>(1.0,0.0,0.0);}
    return coefficients;
}
fn sheen_frame(n:vec3<f32>,v:vec3<f32>)->mat3x3<f32> {
    var t=v-n*dot(n,v);
    if dot(t,t)<1e-12 {
        var helper=vec3<f32>(0.0,0.0,1.0);
        if abs(n.z)>0.999 {helper=vec3<f32>(0.0,1.0,0.0);}
        t=cross(helper,n);
    }
    t=normalize(t);return mat3x3<f32>(t,cross(n,t),n);
}
// Solid-angle density, which already contains the incoming cosine.
fn sheen_density(local:vec3<f32>,coefficients:vec3<f32>)->f32 {
    if local.z<=0.0 || coefficients.z==0.0 {return 0.0;}
    let v=vec3<f32>(coefficients.x*local.x+coefficients.y*local.z,coefficients.x*local.y,local.z);
    let square=dot(v,v);let ratio=coefficients.x/square;
    return (1.0/3.141592653589793)*local.z*ratio*ratio;
}
fn sheen_sample_local(coefficients:vec3<f32>,u:vec2<f32>)->vec3<f32> {
    let radius=sqrt(u.x);let phi=6.283185307179586*u.y;
    let z=sqrt(max(0.0,1.0-u.x));
    return normalize(vec3<f32>(radius*cos(phi)-coefficients.y*z,radius*sin(phi),coefficients.x*z));
}
fn sheen_base_scale(color:vec3<f32>,coefficients:vec3<f32>)->f32 {
    return 1.0-max(max(color.x,color.y),color.z)*coefficients.z;
}
// Sheen uses a diffuse-bounce budget, like the Cycles microfiber closure.
// Base PBR keeps its own energy model; GGX compensation is never sheen energy.
// Quantize all four families together. Remapping one u24 selector through two
// nested mixtures can drop a positive base lobe smaller than a remapped bin.
fn sheen_probabilities(s:Surface,state:BsdfState,c:vec3<f32>,allow_diffuse:bool)->vec4<f32> {
    let fiber=max(max(s.sheen.x,s.sheen.y),s.sheen.z)*c.z;
    if !allow_diffuse || fiber==0.0 {return vec4<f32>(state.probability,0.0);}
    let weights=vec4<f32>(state.probability*(1.0-fiber),fiber);
    let total=dot(weights,vec4<f32>(1.0));
    if total<=0.0 {return vec4<f32>(0.0);}
    var remaining=16777216u;var bins=vec4<u32>(0u);
    for(var i=0u;i<4u;i++) {
        if weights[i]<=0.0 {continue;}
        var later=0u;
        for(var j=i+1u;j<4u;j++) {if weights[j]>0.0 {later++;}}
        if later==0u {bins[i]=remaining;}
        else {bins[i]=clamp(u32(round((weights[i]/total)*16777216.0)),1u,remaining-later);}
        remaining-=bins[i];
    }
    return vec4<f32>(bins)*(1.0/16777216.0);
}
fn evaluate_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,wi:vec3<f32>,allow_diffuse:bool,allow_glossy:bool)->Bsdf {
    if !CELL_ADVANCED_SURFACE || !any(s.sheen.xyz>vec3<f32>(0.0)) {return evaluate_base_prepared_bsdf(s,state,wo,wi,allow_diffuse,allow_glossy);}
    let mu=dot(s.normal,wo);let ni=dot(s.normal,wi);
    if mu<=0.0 || ni<=0.0 || dot(s.geometric,wi)<=0.0 {return Bsdf(vec3<f32>(0.0),0.0);}
    let c=sheen_coefficients(mu,s.sheen.w);let scale=sheen_base_scale(s.sheen.xyz,c);
    let probability=sheen_probabilities(s,state,c,allow_diffuse);
    // Evaluation accepts these unconditional family probabilities; its physical
    // value is independent of the chosen sampling proposal.
    var base_state=state;base_state.probability=probability.xyz;
    let base=evaluate_base_prepared_bsdf(s,base_state,wo,wi,allow_diffuse,allow_glossy);
    let pdf=sheen_density(transpose(sheen_frame(s.normal,wo))*wi,c);
    var value=base.value*scale;
    if allow_diffuse {value+=s.sheen.xyz*c.z*(pdf/ni);}
    return Bsdf(value,base.pdf+probability.w*pdf);
}
fn sample_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,allow_diffuse:bool,allow_glossy:bool,lobe:f32,u:vec2<f32>)->BsdfSample {
    if !CELL_ADVANCED_SURFACE || !any(s.sheen.xyz>vec3<f32>(0.0)) {return sample_base_prepared_bsdf(s,state,wo,allow_diffuse,allow_glossy,lobe,u);}
    let c=sheen_coefficients(dot(s.normal,wo),s.sheen.w);
    let probability=sheen_probabilities(s,state,c,allow_diffuse);
    if all(probability==vec4<f32>(0.0)) {return BsdfSample(s.normal,vec3<f32>(0.0),0.0,false,false);}
    let base_mass=probability.x+probability.y+probability.z;
    var wi:vec3<f32>;var glossy=false;
    if lobe>=base_mass {wi=sheen_frame(s.normal,wo)*sheen_sample_local(c,u);}
    else {
        // Select the corresponding original base family explicitly. Its
        // direction proposal uses u only; there is no lossy selector remap.
        var base_selector=0.0;
        if lobe>=probability.x+probability.y {base_selector=state.probability.x+state.probability.y;}
        else if lobe>=probability.x {base_selector=state.probability.x;}
        let base=sample_base_prepared_bsdf(s,state,wo,allow_diffuse,allow_glossy,base_selector,u);
        if base.pdf<=0.0 {return base;}
        if base.delta {
            let physical=base.weight*state.probability.x*sheen_base_scale(s.sheen.xyz,c);
            return BsdfSample(base.direction,physical/probability.x,probability.x,true,base.glossy);
        }
        wi=base.direction;glossy=base.glossy;
    }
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
// Exact dot of the received binary32 bits. No floating arithmetic precedes
// the final bitcast. Caller must check valid, then integer sign, then underflow.
// This helper does not certify the upstream normal/direction construction.
struct RoughDotResult {
    value: f32,
    bits: u32,
    sign: i32,
    // Exact positive sum whose round-to-nearest-even value is +0.
    underflow: bool,
    valid: bool,
}
struct RoughDotWords { limb: array<u32, 10> }
struct RoughDotProduct { lo: u32, hi: u32 }

// a,b are at most 24 bits. middle < 2^25, lo multiplication fits u32,
// and the final hi is at most 16 bits. All carry arithmetic is unsigned.
fn rough_dot_mul24(a: u32, b: u32) -> RoughDotProduct {
    let al = a & 65535u;
    let ah = a >> 16u;
    let bl = b & 65535u;
    let bh = b >> 16u;
    let low = al * bl;
    let middle = ah * bl + al * bh;
    let lo = low + ((middle & 65535u) << 16u);
    let hi = ah * bh + (middle >> 16u) + select(0u, 1u, lo < low);
    return RoughDotProduct(lo, hi);
}

// Product occupies at most 48 bits, shift is in [0,252]. Its highest
// possible occupied bit is 299 after summing three admitted products;
// 320 bits therefore covers the complete Q298 signed-dot magnitude.
fn rough_dot_place(product: RoughDotProduct, shift: u32) -> RoughDotWords {
    var out: RoughDotWords;
    let slot = shift >> 5u;
    let offset = shift & 31u;
    if offset == 0u {
        out.limb[slot] = product.lo;
        out.limb[slot + 1u] = product.hi;
    } else {
        out.limb[slot] = product.lo << offset;
        out.limb[slot + 1u] = (product.hi << offset) | (product.lo >> (32u - offset));
        out.limb[slot + 2u] = product.hi >> (32u - offset);
    }
    return out;
}

fn rough_dot_compare(a: RoughDotWords, b: RoughDotWords) -> i32 {
    for (var i = 10u; i > 0u; i--) {
        let slot = i - 1u;
        if a.limb[slot] < b.limb[slot] { return -1; }
        if a.limb[slot] > b.limb[slot] { return 1; }
    }
    return 0;
}

fn rough_dot_add(a: RoughDotWords, b: RoughDotWords) -> RoughDotWords {
    var out: RoughDotWords;
    var carry = 0u;
    for (var i = 0u; i < 10u; i++) {
        let sum = a.limb[i] + b.limb[i];
        let next = sum + carry;
        carry = select(0u, 1u, (sum < a.limb[i]) || (next < sum));
        out.limb[i] = next;
    }
    // Domain bound prevents a carry past limb9. This is not a generic
    // arbitrary-width integer API.
    return out;
}

// Precondition a>=b, established by rough_dot_compare.
fn rough_dot_subtract(a: RoughDotWords, b: RoughDotWords) -> RoughDotWords {
    var out: RoughDotWords;
    var borrow = 0u;
    for (var i = 0u; i < 10u; i++) {
        let difference = a.limb[i] - b.limb[i];
        let next = difference - borrow;
        borrow = select(0u, 1u, (a.limb[i] < b.limb[i]) || (difference < borrow));
        out.limb[i] = next;
    }
    return out;
}

fn rough_dot_highest(a: RoughDotWords) -> i32 {
    for (var i = 10u; i > 0u; i--) {
        let slot = i - 1u;
        let word = a.limb[slot];
        if word != 0u {
            return i32(slot * 32u + 31u - countLeadingZeros(word));
        }
    }
    return -1;
}

fn rough_dot_bit(a: RoughDotWords, index: u32) -> bool {
    return ((a.limb[index >> 5u] >> (index & 31u)) & 1u) != 0u;
}

// True if any bit below the exclusive bit limit is set.
fn rough_dot_sticky(a: RoughDotWords, limit: u32) -> bool {
    let slot = limit >> 5u;
    let remainder = limit & 31u;
    for (var i = 0u; i < slot; i++) {
        if a.limb[i] != 0u { return true; }
    }
    if remainder != 0u {
        return (a.limb[slot] & ((1u << remainder) - 1u)) != 0u;
    }
    return false;
}

// Low 32 bits after shifting right. Current rounding shifts are [149,276].
fn rough_dot_extract(a: RoughDotWords, shift: u32) -> u32 {
    let slot = shift >> 5u;
    let offset = shift & 31u;
    var out = a.limb[slot] >> offset;
    if offset != 0u && slot + 1u < 10u {
        out |= a.limb[slot + 1u] << (32u - offset);
    }
    return out;
}

fn rough_dot_round_bits(magnitude: RoughDotWords, negative: bool) -> u32 {
    let highest = rough_dot_highest(magnitude);
    if highest < 0 { return 0u; }
    var exponent = highest - 298;
    var shift = 149u; // f32 subnormal unit = 2^-149 = 2^149 in Q298.
    if exponent >= -126 { shift = u32(highest - 23); }
    var significand = rough_dot_extract(magnitude, shift);
    let guard = rough_dot_bit(magnitude, shift - 1u);
    let sticky = rough_dot_sticky(magnitude, shift - 1u);
    if guard && (sticky || (significand & 1u) != 0u) {
        significand += 1u;
    }
    let sign_bit = select(0u, 0x80000000u, negative);
    if exponent < -126 {
        // Rounding can promote max subnormal to min normal (0x00800000).
        return sign_bit | significand;
    }
    if significand == 0x01000000u {
        significand >>= 1u;
        exponent += 1;
    }
    return sign_bit | (u32(exponent + 127) << 23u) | (significand & 0x007fffffu);
}

fn rough_dot(a: vec3<f32>, b: vec3<f32>) -> RoughDotResult {
    let abits = bitcast<vec3<u32>>(a);
    let bbits = bitcast<vec3<u32>>(b);
    let amag = abits & vec3<u32>(0x7fffffffu);
    let bmag = bbits & vec3<u32>(0x7fffffffu);
    // 0x3f800020 = exactly 1+2^-18. The ordered integer comparison also
    // rejects NaN and infinity. Subnormal input bits are accepted, not flushed.
    if any(amag > vec3<u32>(0x3f800020u)) || any(bmag > vec3<u32>(0x3f800020u)) {
        return RoughDotResult(0.0, 0u, 0, false, false);
    }
    var magnitude: RoughDotWords;
    var direction = 0;
    for (var i = 0u; i < 3u; i++) {
        let ae = amag[i] >> 23u;
        let be = bmag[i] >> 23u;
        var am = amag[i] & 0x007fffffu;
        var bm = bmag[i] & 0x007fffffu;
        if ae != 0u { am |= 0x00800000u; }
        if be != 0u { bm |= 0x00800000u; }
        if am == 0u || bm == 0u { continue; }
        let product = rough_dot_mul24(am, bm);
        let term = rough_dot_place(product, max(ae, 1u) + max(be, 1u) - 2u);
        let term_negative = ((abits[i] ^ bbits[i]) & 0x80000000u) != 0u;
        let term_direction = select(1, -1, term_negative);
        if direction == 0 {
            magnitude = term;
            direction = term_direction;
        } else if direction == term_direction {
            magnitude = rough_dot_add(magnitude, term);
        } else {
            let order = rough_dot_compare(magnitude, term);
            if order > 0 {
                magnitude = rough_dot_subtract(magnitude, term);
            } else if order < 0 {
                magnitude = rough_dot_subtract(term, magnitude);
                direction = term_direction;
            } else {
                magnitude = RoughDotWords();
                direction = 0;
            }
        }
    }
    let bits = rough_dot_round_bits(magnitude, direction < 0);
    let underflow = direction > 0 && (bits & 0x7fffffffu) == 0u;
    return RoughDotResult(bitcast<f32>(bits), bits, direction, underflow, true);
}
// Candidate compensated bisector. Near-unit inputs are checked below.
// Q46 norm difference is taken before float conversion; no local/world Z admission.
// Numeric and world-frame qualification remain separate from production capability.
struct RoughPairQ64 { lo:u32, hi:u32 }
struct RoughPairSignedQ64 { magnitude:RoughPairQ64, negative:u32 }
struct RoughPairHalfDebug {
    h:vec3<f32>, sum:vec3<f32>, qa:RoughPairQ64, qb:RoughPairQ64,
    difference:RoughPairSignedQ64, qaf:f32, qbf:f32, df:f32,
    sa:f32, sb:f32, k:f32, fault:u32
}
fn rough_pair_qadd(a:RoughPairQ64,b:RoughPairQ64)->RoughPairQ64 {
    let lo=a.lo+b.lo;
    return RoughPairQ64(lo,a.hi+b.hi+select(0u,1u,lo<a.lo));
}
fn rough_pair_qless(a:RoughPairQ64,b:RoughPairQ64)->bool {
    return (a.hi<b.hi)||((a.hi==b.hi)&&(a.lo<b.lo));
}
fn rough_pair_qsub(a:RoughPairQ64,b:RoughPairQ64)->RoughPairQ64 {
    // Precondition a>=b. Modular lo and explicit borrow implement exact subtraction.
    return RoughPairQ64(a.lo-b.lo,a.hi-b.hi-select(0u,1u,a.lo<b.lo));
}
fn rough_pair_qshr(a:RoughPairQ64,n:u32)->RoughPairQ64 {
    // Guard every shift width; WGSL shift-count modulo is not intended here.
    if n==0u {return a;}
    if n<32u {return RoughPairQ64((a.lo>>n)|(a.hi<<(32u-n)),a.hi>>n);}
    if n==32u {return RoughPairQ64(a.hi,0u);}
    if n<64u {return RoughPairQ64(a.hi>>(n-32u),0u);}
    return RoughPairQ64(0u,0u);
}
fn rough_pair_square24(m:u32)->RoughPairQ64 {
    let l=m&65535u; let h=m>>16u;
    // l*l fits u32; middle <= 2*65535*255 < 2^25.
    let p0=l*l; let middle=(l*h)*2u;
    let lo=p0+(middle<<16u);
    let hi=h*h+(middle>>16u)+select(0u,1u,lo<p0);
    return RoughPairQ64(lo,hi);
}
fn rough_pair_square_q46_raw(raw:u32)->RoughPairQ64 {
    let mag=raw&0x7fffffffu; let exponent=mag>>23u;
    var m=mag&0x7fffffu;
    // Precondition finite abs <= 1+2^-18: exponent<=127.
    if exponent!=0u {m|=0x800000u;}
    var shift=252u; // subnormal exact x=m*2^-149 -> square*2^46=m²*2^-252
    if exponent!=0u {shift=254u-2u*exponent;}
    return rough_pair_qshr(rough_pair_square24(m),shift);
}
fn rough_pair_norm_q46(v:vec3<f32>)->RoughPairQ64 {
    // Scalar bitcasts avoid vector packed-storage conversion issues.
    let x=rough_pair_square_q46_raw(bitcast<u32>(v.x));
    let y=rough_pair_square_q46_raw(bitcast<u32>(v.y));
    let z=rough_pair_square_q46_raw(bitcast<u32>(v.z));
    return rough_pair_qadd(rough_pair_qadd(x,y),z);
}
fn rough_pair_unit_valid(v:vec3<f32>)->bool {
 let raw=bitcast<vec3<u32>>(v)&vec3<u32>(0x7fffffffu);
 if any(raw>vec3<u32>(0x3f800020u)) {return false;}
 let q=rough_pair_norm_q46(v);
 return !rough_pair_qless(q,RoughPairQ64(0xe0000000u,0x3fffu))
  && !rough_pair_qless(RoughPairQ64(0x20000000u,0x4000u),rough_pair_qadd(q,RoughPairQ64(3u,0u)));
}
fn rough_pair_q46_float(a:RoughPairQ64)->f32 {
    // Exact powers of two. Convert only AFTER integer subtraction for differences.
    return f32(a.hi)*0x1p-14f+f32(a.lo)*0x1p-46f;
}
fn rough_pair_signed_difference(b:RoughPairQ64,a:RoughPairQ64)->RoughPairSignedQ64 {
    if rough_pair_qless(b,a) {return RoughPairSignedQ64(rough_pair_qsub(a,b),1u);}
    return RoughPairSignedQ64(rough_pair_qsub(b,a),0u);
}
fn rough_pair_q46_halfvector(a:vec3<f32>,b:vec3<f32>)->RoughPairHalfDebug {
    var out:RoughPairHalfDebug;
    out.fault=1u;
    let ar=vec3<u32>(bitcast<u32>(a.x),bitcast<u32>(a.y),bitcast<u32>(a.z))&vec3<u32>(0x7fffffffu);
    let br=vec3<u32>(bitcast<u32>(b.x),bitcast<u32>(b.y),bitcast<u32>(b.z))&vec3<u32>(0x7fffffffu);
    // Near-unit raw vectors; world-axis independent. No positive cosine cutoff.
    if any(ar>vec3<u32>(0x3f800020u))||any(br>vec3<u32>(0x3f800020u)) {return out;}
    let qa=rough_pair_norm_q46(a); let qb=rough_pair_norm_q46(b);
    // exact norm enclosure [Q/2^46,(Q+3)/2^46], envelope 1±2^-17.
    let lower=RoughPairQ64(0xe0000000u,0x3fffu);
    let upper=RoughPairQ64(0x20000000u,0x4000u);
    if rough_pair_qless(qa,lower)||rough_pair_qless(qb,lower) {return out;}
    if rough_pair_qless(upper,rough_pair_qadd(qa,RoughPairQ64(3u,0u)))||rough_pair_qless(upper,rough_pair_qadd(qb,RoughPairQ64(3u,0u))) {return out;}
    let difference=rough_pair_signed_difference(qb,qa);
    let qaf=rough_pair_q46_float(qa); let qbf=rough_pair_q46_float(qb);
    let df=select(rough_pair_q46_float(difference.magnitude),-rough_pair_q46_float(difference.magnitude),difference.negative!=0u);
    let sa=sqrt(qaf); let sb=sqrt(qbf); let d=sa+sb;
    let k=df/(d*d);
    let sum=(a+b)+k*(a-b);
    // Reuses canonical scale-first implementation. No duplicate normalize.
    out=RoughPairHalfDebug(safe_normalize(sum),sum,qa,qb,difference,qaf,qbf,df,sa,sb,k,0u);
    return out;
}
// Scalar SS GGX coat with direction-albedo normalized Lambert coupling.
// Schlick/uncorrelated Smith; shared E/B data is an approximation, not a Cycles identity.
fn rough_lambert_poly_cs(count:u32)->vec2<f32> {
 let quadrant=count>>22u;let fraction=count&4194303u;let mirror=fraction>2097152u;
 let distance=select(fraction,4194304u-fraction,mirror);
 let theta=(f32(distance)*(1.0/4194304.0))*bitcast<f32>(0x3fc90fdbu);
 let x2=theta*theta;
 var s=bitcast<f32>(0x2f309231u);
 s=s*x2+bitcast<f32>(0xb2d7322bu);
 s=s*x2+bitcast<f32>(0x3638ef1du);
 s=s*x2+bitcast<f32>(0xb9500d01u);
 s=s*x2+bitcast<f32>(0x3c088889u);
 s=s*x2+bitcast<f32>(0xbe2aaaabu);
 s=s*x2+bitcast<f32>(0x3f800000u);
 s=s*theta;
 var c=bitcast<f32>(0xad49cba5u);
 c=c*x2+bitcast<f32>(0x310f76c7u);
 c=c*x2+bitcast<f32>(0xb493f27eu);
 c=c*x2+bitcast<f32>(0x37d00d01u);
 c=c*x2+bitcast<f32>(0xbab60b61u);
 c=c*x2+bitcast<f32>(0x3d2aaaabu);
 c=c*x2+bitcast<f32>(0xbf000000u);
 c=c*x2+bitcast<f32>(0x3f800000u);
 if mirror {let save=s;s=c;c=save;}
 if quadrant==1u {let save=s;s=c;c=-save;}
 else if quadrant==2u {s=-s;c=-c;}
 else if quadrant==3u {let save=s;s=-c;c=save;}
 return vec2<f32>(c,s);
}

struct RoughLambertPrepared {
 params:CoatScalar, normal:vec3<f32>, geometric:vec3<f32>, wo:vec3<f32>,
 base:vec3<f32>, view_pass:f32, probability:vec4<f32>, bins:vec4<u32>, wo_length:f32, proxies:vec4<f32>,
 raw_normal:vec3<f32>, raw_geometric:vec3<f32>, normal_length:f32,
 allow_diffuse:bool, allow_glossy:bool, failure:u32, exact_normal_view:bool,
 outgoing_energy:BsdfEnergy, pass_average:f32, reflectance:f32, proposal_kind:u32
}
struct RoughLambertEvaluation {bsdf:Bsdf, failure:u32, coat_value:f32, coat_pdf:f32, beta:vec3<f32>, cosine:f32, incoming_pass:f32, incoming_energy:BsdfEnergy}
fn rough_lambert_fresnel(eta:f32,c:f32)->f32 {
 let ratio=(eta-1.0)/(eta+1.0);let f0=ratio*ratio;
 let y=1.0-clamp(c,0.0,1.0);let y2=y*y;
 return f0+(1.0-f0)*(y2*y2*y);
}
fn rough_lambert_vector_finite(v:vec3<f32>)->bool {
 return all((bitcast<vec3<u32>>(v)&vec3<u32>(0x7f800000u))!=vec3<u32>(0x7f800000u));
}
fn rough_lambert_same_bits(a:f32,b:f32)->bool {
 let x=bitcast<u32>(a);let y=bitcast<u32>(b);
 return x==y || ((x&0x7fffffffu)==0u && (y&0x7fffffffu)==0u);
}
fn prepare_rough_lambert_coat(s:Surface,wo:vec3<f32>,p:CoatScalar,allow_d:bool,allow_g:bool)->RoughLambertPrepared {
 var state:RoughLambertPrepared;
 state.params=p;state.normal=safe_normalize(s.normal);state.geometric=safe_normalize(s.geometric);state.wo=wo;
 state.raw_normal=s.normal;state.raw_geometric=s.geometric;
 state.base=s.base;state.allow_diffuse=allow_d;state.allow_glossy=allow_g;
 // Exact raw identity is a normal direction, including arbitrary world frames.
 // Do not let a rounded matrix dot product invent its azimuthal orientation.
 state.exact_normal_view=rough_lambert_same_bits(wo.x,s.normal.x)
  && rough_lambert_same_bits(wo.y,s.normal.y) && rough_lambert_same_bits(wo.z,s.normal.z);
 state.failure=COAT_CAP;
 if !thin_finite(p.roughness) || p.roughness<0.25 || p.roughness>1.0 || p.ior!=1.5
  || !thin_finite(p.weight) || !(p.weight==1.0 || (p.weight>=COAT_MIN && p.weight<=1.0-COAT_MIN))
  || !rough_lambert_vector_finite(s.base) || any(s.base<vec3<f32>(0.0)) || any(s.base>vec3<f32>(1.0))
  || s.metallic!=0.0 || any(s.dielectric_f0!=vec3<f32>(0.0)) || s.dielectric_f90!=0.0
  || any(s.emission!=vec3<f32>(0.0)) {return state;}
 for(var c=0u;c<3u;c++) {
  if !thin_finite(p.tint[c]) || thin_bsdf_negative(p.tint[c]) || p.tint[c]>1.0
   || (thin_positive_bits(p.tint[c]) && p.tint[c]<COAT_MIN)
   || thin_bsdf_negative(s.base[c]) {return state;}
 }
 if !rough_pair_unit_valid(wo) || !rough_pair_unit_valid(s.normal)
  || !rough_pair_unit_valid(s.geometric) {return state;}
 state.wo_length=sqrt(rough_pair_q46_float(rough_pair_norm_q46(wo)));
 state.normal_length=sqrt(rough_pair_q46_float(rough_pair_norm_q46(s.normal)));
 let outgoing=rough_dot(s.normal,wo);
 if !outgoing.valid || outgoing.sign<=0 {return state;}
 let mu=outgoing.value/(state.normal_length*state.wo_length);
 if outgoing.underflow || !thin_finite(mu) || mu<=0.0 {state.failure=COAT_NUMERIC;return state;}
 state.failure=0u;
 // Two exact proposal subdomains avoid a rounded generic cap boundary.
 // r1 is uniform over the shading hemisphere for every positive view.
 // Raw normal identity admits the conditioned normal-incidence GGX law.
 state.proposal_kind=select(0u,1u,state.exact_normal_view);
 if p.roughness==1.0 {state.proposal_kind=2u;}
 state.outgoing_energy=bsdf_energy_sample(p.roughness,mu);
 let ratio=(p.ior-1.0)/(p.ior+1.0);let f0=ratio*ratio;
 // SS-only coat: do not borrow the base's multiple-scattering compensation.
 state.view_pass=dielectric_transmittance(f0,1.0,0.0,state.outgoing_energy.moments.xy,state.outgoing_energy.loss.xy);
 state.pass_average=dielectric_transmittance(f0,1.0,0.0,state.outgoing_energy.moments.zw,state.outgoing_energy.loss.zw);
 state.reflectance=f0*state.outgoing_energy.moments.x+(1.0-f0)*state.outgoing_energy.moments.y;
 if !thin_finite(state.pass_average) || state.pass_average<=0.0 {state.failure=COAT_NUMERIC;return state;}
 let coat_proxy=select(0.0,p.weight*state.reflectance,allow_g);
 let base_scale=vec3<f32>(1.0-p.weight)+p.weight*p.tint*p.tint*state.view_pass;
 let base_proxy=select(0.0,positive_energy_proxy(s.base*base_scale),allow_d);
 state.proxies=vec4<f32>(coat_proxy,0.0,0.0,base_proxy);
 let pmf=thin_four_pmf(state.proxies);
 if pmf.valid==0u {state.failure=COAT_NUMERIC;return state;}
 state.bins=pmf.bins;state.probability=vec4<f32>(pmf.bins)*(1.0/16777216.0);
 return state;
}
fn evaluate_rough_lambert_coat(state:RoughLambertPrepared,wi:vec3<f32>)->RoughLambertEvaluation {
 var out:RoughLambertEvaluation;
 out.failure=state.failure;
 if state.failure!=0u {return out;}
 if !rough_lambert_vector_finite(wi) {out.failure=COAT_NUMERIC;return out;}
 let outgoing=rough_dot(state.raw_normal,state.wo);let incoming=rough_dot(state.raw_normal,wi);
 let geometric=rough_dot(state.raw_geometric,wi);
 if !outgoing.valid || !incoming.valid || !geometric.valid {out.failure=COAT_NUMERIC;return out;}
 // Actual no-support is a null event. No positive-direction cutoff or resampling.
 if outgoing.sign<=0 || incoming.sign<=0 || geometric.sign<=0 {return out;}
 if outgoing.underflow || incoming.underflow || geometric.underflow {out.failure=COAT_NUMERIC;return out;}
 if state.bins.x+state.bins.w==0u {return out;}
 let alpha=state.params.roughness*state.params.roughness;let a2=alpha*alpha;
 let pair=rough_pair_q46_halfvector(state.wo,wi);
 if pair.fault!=0u || all(pair.h==vec3<f32>(0.0)) {out.failure=COAT_NUMERIC;return out;}
 let h=pair.h;let frame=basis(state.normal);
 let local_h=transpose(frame)*h;
 let denominator=local_h.x*local_h.x+local_h.y*local_h.y+a2*local_h.z*local_h.z;
 let D=a2/(PI*denominator*denominator);
 // G1(mu)/mu is finite at the horizon; cancel both explicit cosine divisions.
 let raw_mo=outgoing.value/(state.normal_length*pair.sa);
 let raw_mi=incoming.value/(state.normal_length*pair.sb);
 if !thin_finite(raw_mo) || !thin_finite(raw_mi) || raw_mo<=0.0 || raw_mi<=0.0 {out.failure=COAT_NUMERIC;return out;}
 let mo=clamp(raw_mo,0.0,1.0);let mi=clamp(raw_mi,0.0,1.0);
 out.cosine=mi;
 let ro=mo+sqrt(a2+(1.0-a2)*mo*mo);
 let ri=mi+sqrt(a2+(1.0-a2)*mi*mi);
 let cosine=0.5*(dot(state.wo,h)/pair.sa+dot(wi,h)/pair.sb);
 let F=rough_lambert_fresnel(state.params.ior,cosine);
 if state.allow_glossy {
  out.coat_value=state.params.weight*(F*D/(ro*ri));
  out.coat_pdf=D/(2.0*ro);
  if state.proposal_kind==1u {out.coat_pdf=(D*(1.0+a2))*0.25;}
  else if state.proposal_kind==2u {out.coat_pdf=1.0/(2.0*PI);}
 }
 out.incoming_energy=bsdf_energy_sample(state.params.roughness,mi);
 let ratio=(state.params.ior-1.0)/(state.params.ior+1.0);let f0=ratio*ratio;
 let pass_i=dielectric_transmittance(f0,1.0,0.0,out.incoming_energy.moments.xy,out.incoming_energy.loss.xy);
 out.incoming_pass=pass_i;
 // Normalize only Lambert. Applying this average divisor to a mirror/PBR
 // base would violate its energy bound, so source admission remains separate.
 let covered=(state.view_pass*pass_i)/state.pass_average;
 out.beta=vec3<f32>(1.0-state.params.weight)+state.params.weight*state.params.tint*state.params.tint*covered;
 var base_value=vec3<f32>(0.0);var base_pdf=0.0;
 if state.allow_diffuse {base_value=(state.base/PI)*out.beta;base_pdf=mi/PI;}
 let value=vec3<f32>(out.coat_value)+base_value;
 let pdf=state.probability.x*out.coat_pdf+state.probability.w*base_pdf;
 if !rough_lambert_vector_finite(value) || any(value<vec3<f32>(0.0))
  || !thin_finite(pdf) || pdf<=0.0 {out.failure=COAT_NUMERIC;return out;}
 out.bsdf=Bsdf(value,pdf);
 return out;
}
fn rough_lambert_visible_ggx(wo:vec3<f32>,alpha:f32,u:vec2<f32>,counts:vec2<u32>,cs:vec2<f32>)->vec3<f32> {
 let v=safe_normalize(vec3<f32>(alpha*wo.xy,wo.z));
 let xy_scale=max(abs(v.x),abs(v.y));var t1=vec3<f32>(1.0,0.0,0.0);
 if xy_scale>0.0 {
  let xy=v.xy/xy_scale;t1=vec3<f32>(-xy.y,xy.x,0.0)*inverseSqrt(dot(xy,xy));
 }
 let t2=cross(v,t1);let radius=sqrt(u.x);let a=radius*cs.x;let b=radius*cs.y;
 let delta=f32(16777216u-counts.x)*(1.0/16777216.0);
 let B=sqrt(delta+b*b);let Q=B+abs(b);let small=delta/Q;
 let C=select(Q,small,b>=0.0);let E=select(small,Q,b>=0.0);
 let blend=0.5*(1.0+clamp(v.z,0.0,1.0));
 let y=(1.0-blend)*B+blend*b;
 let z2=(blend*C)*(2.0*(1.0-blend)*B+blend*E);
 let h=a*t1+y*t2+sqrt(z2)*v;
 return safe_normalize(vec3<f32>(alpha*h.xy,max(0.0,h.z)));
}
fn sample_rough_lambert_coat(state:RoughLambertPrepared,selector:u32,u:vec2<f32>)->CoatSample {
 if state.failure!=0u {return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),state.failure);}
 if any(u<vec2<f32>(0.0)) || any(u>=vec2<f32>(1.0)) || !thin_finite(u.x) || !thin_finite(u.y) {
  return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),COAT_CAP);
 }
 let counts=vec2<u32>(u*16777216.0);
 if any(vec2<f32>(counts)*(1.0/16777216.0)!=u) {
  return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),COAT_CAP);
 }
 let family=thin_four_select(ThinFourPmf(state.bins,1u),selector);
 if family==THIN_NO_FAMILY {
  let fault=select(COAT_CAP,0u,selector<16777216u && all(state.bins==vec4<u32>(0u)));
  return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),fault);
 }
 if family!=0u && family!=3u {return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),COAT_CAP);}
 let wi=rough_lambert_direction(state,family,u,counts);
 let evaluated=evaluate_rough_lambert_coat(state,wi);
 if evaluated.failure!=0u || evaluated.bsdf.pdf==0.0 {
  return CoatSample(BsdfSample(wi,vec3<f32>(0.0),0.0,false,family==0u),evaluated.failure);
 }
 var weight:vec3<f32>;var fault=0u;
 for(var c=0u;c<3u;c++) {
  let product=thin_bsdf_checked_product(evaluated.bsdf.value[c],evaluated.cosine);
  let divided=thin_bsdf_checked_divide(product.value,evaluated.bsdf.pdf);
  weight[c]=divided.value;fault|=product.fault_mask|divided.fault_mask;
 }
 return CoatSample(BsdfSample(wi,weight,evaluated.bsdf.pdf,false,family==0u),fault);
}

// Direction construction shared by layer adapters; no intermediate f/PDF/weight.
fn rough_lambert_direction(state:RoughLambertPrepared,family:u32,u:vec2<f32>,counts:vec2<u32>)->vec3<f32> {
 let frame=basis(state.normal);let cs=rough_lambert_poly_cs(counts.y);var wi:vec3<f32>;
 if family==0u && state.proposal_kind!=0u {
  let delta=f32(16777216u-counts.x)*(1.0/16777216.0);
  var z=delta;var radial=sqrt(u.x*(1.0+delta));
  if state.proposal_kind==1u {
   let alpha=state.params.roughness*state.params.roughness;let a2=alpha*alpha;
   // Equivalent to bounded normal-incidence VNDF reflection. Positive terms
   // retain the last u24 bin; no rejection loop or surviving-mass adjustment.
   let den=delta+a2*(2.0-delta);
   z=((1.0+a2)*delta)/den;
   radial=sqrt(((2.0*a2*u.x)/den)*((2.0*(delta+a2))/den));
  }
  if counts.x==0u {z=1.0;radial=0.0;}
  z=clamp(z,0.0,1.0);
  wi=safe_normalize(frame*vec3<f32>(radial*cs,z));
 } else if family==0u {
  var local_wo=transpose(frame)*state.wo;
  if state.exact_normal_view {local_wo=vec3<f32>(0.0,0.0,1.0);}
  let h=safe_normalize(frame*rough_lambert_visible_ggx(local_wo,state.params.roughness*state.params.roughness,u,counts,cs));
  wi=safe_normalize(reflect(-state.wo,h));
 } else if family==3u {
  let radius=sqrt(u.x);
  wi=safe_normalize(frame*vec3<f32>(radius*cs,sqrt(1.0-u.x)));
 } else {return vec3<f32>(0.0);}
 return wi;
}
// Reciprocal bounded SS coat over a height-correlated Smith GGX reflective PBR base.
// Joint-normalized covered diffuse restores its internal return; specular
// min(T_o,T_i) retains the directional energy budget without a second attenuation.
// This is a declared layer approximation, not a Cycles Principled identity.
// The outer IOR=1.5 coat uses exact dielectric Fresnel and a matching SS albedo.
// Scalar source admission and numerical diagnostics remain independently checked.
struct RoughPbrPrepared {
 surface:Surface,base:BsdfState,coat:RoughLambertPrepared,
 probability:vec4<f32>,bins:vec4<u32>,proxies:vec4<f32>,
 mu_o:f32,joint_pass:f32,allow_diffuse:bool,allow_glossy:bool,failure:u32
}
struct RoughPbrEvaluation {
 bsdf:Bsdf,beta:vec3<f32>,conditionals:vec4<f32>,
 coat_value:f32,incoming_pass:f32,cosine:f32,
 incoming_energy:BsdfEnergy,failure:u32
}
fn prepare_rough_pbr_coat(s:Surface,wo:vec3<f32>,p:CoatScalar,allow_d:bool,allow_g:bool)->RoughPbrPrepared {
 var state:RoughPbrPrepared;state.surface=s;state.allow_diffuse=allow_d;state.allow_glossy=allow_g;
 state.failure=COAT_CAP;
 if !rough_lambert_vector_finite(s.base) || any(s.base<vec3<f32>(0.0)) || any(s.base>vec3<f32>(1.0))
  || !thin_finite(s.metallic) || s.metallic<0.0 || s.metallic>1.0
  || !thin_finite(s.roughness) || s.roughness<0.0 || s.roughness>1.0
  || !rough_lambert_vector_finite(s.dielectric_f0) || any(s.dielectric_f0<vec3<f32>(0.0))
  || !thin_finite(s.dielectric_f90) || s.dielectric_f90<0.0 || s.dielectric_f90>1.0
  {return state;}
 for(var c=0u;c<3u;c++) {
  if thin_bsdf_negative(s.base[c]) || thin_bsdf_negative(s.dielectric_f0[c])
   || (bitcast<u32>(s.emission[c])&0x7fffffffu)!=0u {return state;}
 }
 if thin_bsdf_negative(s.metallic) || thin_bsdf_negative(s.roughness) || thin_bsdf_negative(s.dielectric_f90) {return state;}
 for(var c=0u;c<3u;c++) {if (bitcast<u32>(s.dielectric_f0[c])&0x7fffffffu)>(bitcast<u32>(s.dielectric_f90)&0x7fffffffu) {return state;}}
 for(var c=0u;c<3u;c++) {
  if !thin_bsdf_normal_or_zero(s.base[c]) || !thin_bsdf_normal_or_zero(s.dielectric_f0[c]) {state.failure=COAT_NUMERIC;return state;}
 }
 if !thin_bsdf_normal_or_zero(s.metallic) || !thin_bsdf_normal_or_zero(s.dielectric_f90) {state.failure=COAT_NUMERIC;return state;}
 // This local surface describes only the coat kernel. The original Surface is
 // retained above and feeds every base SS/MS/diffuse/delta term below.
 var coat_surface=s;coat_surface.base=vec3<f32>(0.0);coat_surface.metallic=0.0;
 coat_surface.dielectric_f0=vec3<f32>(0.0);coat_surface.dielectric_f90=0.0;
 state.coat=prepare_rough_lambert_coat(coat_surface,wo,p,false,true);
 if state.coat.failure!=0u {state.failure=state.coat.failure;return state;}
 state.mu_o=clamp(rough_dot(s.normal,wo).value/(state.coat.normal_length*state.coat.wo_length),0.0,1.0);
 let coat_energy=bsdf_coat_fresnel_energy(p.roughness,state.mu_o);
 state.coat.reflectance=coat_energy.moments.y;
 state.coat.view_pass=clamp(coat_energy.loss.x+coat_energy.loss.y,0.0,1.0);
 state.coat.pass_average=clamp(coat_energy.loss.z+coat_energy.loss.w,0.0,1.0);
 if state.coat.view_pass<=0.0 || state.coat.pass_average<=0.0 {state.failure=COAT_NUMERIC;return state;}
 state.base=prepare_bsdf_at_cosine_model(s,state.mu_o,allow_d,allow_g,true);
 // A zero covered diffuse contribution consumes neither J nor hidden products.
 var needs_joint=false;
 for(var c=0u;c<3u;c++) {
  needs_joint=needs_joint || (allow_d && state.base.coupling.y>0.0 && state.base.diffuse[c]>0.0 && p.tint[c]>0.0);
 }
 if needs_joint {
  let joint=bsdf_layer_diffuse_energy(s.roughness,p.roughness);
  var first=thin_bsdf_checked_product(1.0-s.dielectric_f90,joint.x);
  var second=thin_bsdf_checked_product(s.dielectric_f90-state.base.coupling.z,joint.y);
  var third=thin_bsdf_checked_product(1.0-state.base.coupling.w,joint.z);
  if state.base.is_delta {
   first=thin_bsdf_checked_product(1.0-s.dielectric_f90,joint.x+joint.z);
   second=thin_bsdf_checked_product(s.dielectric_f90-state.base.coupling.z,joint.w);
   third=ThinBsdfChecked(0.0,0u);
  }
  state.joint_pass=first.value+second.value+third.value;
  if (first.fault_mask|second.fault_mask|third.fault_mask)!=0u || !thin_finite(state.joint_pass) || state.joint_pass<=0.0 {state.failure=COAT_NUMERIC;return state;}
 }

 let attenuation=rough_pbr_attenuation(p,state.coat.view_pass,1.0);
 if attenuation.failure_mask!=0u {state.failure=COAT_NUMERIC;return state;}
 let scale=attenuation.value;
 var ss=vec3<f32>(0.0);var ms=vec3<f32>(0.0);var diffuse=vec3<f32>(0.0);var fault=0u;
 for(var c=0u;c<3u;c++) {
  if allow_g && scale[c]>0.0 {
   let low=thin_bsdf_checked_product(state.base.f0[c],state.base.outgoing.x);
   let high=thin_bsdf_checked_product(state.base.f90-state.base.f0[c],state.base.outgoing.y);
   let scaled=thin_bsdf_checked_product(scale[c],low.value+high.value);
   let lost=thin_bsdf_checked_product(state.base.ms[c],state.base.outgoing_loss.x);
   let scaled_ms=thin_bsdf_checked_product(scale[c],lost.value);
   ss[c]=scaled.value;ms[c]=scaled_ms.value;
   fault|=low.fault_mask|high.fault_mask|scaled.fault_mask|lost.fault_mask|scaled_ms.fault_mask;
  }
  if allow_d && state.base.coupling.y>0.0 && scale[c]>0.0 && state.base.diffuse[c]>0.0 {
   let transmitted=thin_bsdf_checked_product(state.base.diffuse[c],state.base.coupling.x);
   let scaled=thin_bsdf_checked_product(scale[c],transmitted.value);
   diffuse[c]=scaled.value;fault|=transmitted.fault_mask|scaled.fault_mask;
  }
 }
 let reflected=thin_bsdf_checked_product(p.weight,state.coat.reflectance);
 if allow_g {fault|=reflected.fault_mask;}
 if fault!=0u {state.failure=COAT_NUMERIC;return state;}
 let weights=vec4<f32>(select(0.0,reflected.value,allow_g),positive_energy_proxy(ss),positive_energy_proxy(ms),positive_energy_proxy(diffuse));
 let pmf=thin_four_pmf(weights);
 if pmf.valid==0u {state.failure=COAT_NUMERIC;return state;}
 state.proxies=weights;state.bins=pmf.bins;state.probability=vec4<f32>(pmf.bins)*(1.0/16777216.0);
 state.failure=0u;return state;
}
fn rough_pbr_attenuation(p:CoatScalar,pass_o:f32,pass_i:f32)->CoatScale {
 var out:CoatScale;
 for(var c=0u;c<3u;c++) {
  let tint2=thin_bsdf_checked_product(p.tint[c],p.tint[c]);
  let covered=thin_bsdf_checked_product(p.weight,tint2.value);
  let transmitted=thin_bsdf_checked_product(covered.value,min(pass_o,pass_i));
  out.value[c]=(1.0-p.weight)+transmitted.value;
  out.failure_mask|=tint2.fault_mask|covered.fault_mask|transmitted.fault_mask;
 }
 return out;
}
fn evaluate_rough_pbr_coat(state:RoughPbrPrepared,wi:vec3<f32>)->RoughPbrEvaluation {
 var out:RoughPbrEvaluation;out.failure=state.failure;
 if state.failure!=0u {return out;}
 let support=rough_pbr_incoming(state.coat,wi);
 if support.failure!=0u {out.failure=support.failure;return out;}
 if !support.positive {return out;}
 out.cosine=support.cosine;out.incoming_pass=support.transmittance;
 let attenuation=rough_pbr_attenuation(state.coat.params,state.coat.view_pass,support.transmittance);
 if attenuation.failure_mask!=0u {out.failure=COAT_NUMERIC;return out;}
 out.beta=attenuation.value;
 let s=state.surface;let base=state.base;let mi=support.cosine;
 var incoming:BsdfEnergy;
 if base.is_delta {
  incoming.moments=vec4<f32>(1.0,pow(1.0-mi,5.0),1.0,1.0/21.0);
  incoming.loss=vec4<f32>(0.0,schlick_complement(mi),0.0,20.0/21.0);
 } else {incoming=bsdf_correlated_energy_sample(s.roughness,mi);}
 out.incoming_energy=incoming;
 var value=vec3<f32>(0.0);var diffuse_value=vec3<f32>(0.0);var conditionals=vec4<f32>(0.0);
 if state.allow_glossy {
  let layer=rough_pbr_coat_value_pdf(state.coat,wi);
  if layer.failure!=0u {out.failure=COAT_NUMERIC;return out;}
  if !all((bitcast<vec2<u32>>(layer.value)&vec2<u32>(0x7f800000u))!=vec2<u32>(0x7f800000u)) || any(layer.value<vec2<f32>(0.0)) {out.failure=COAT_NUMERIC;return out;}
  out.coat_value=layer.value.x;conditionals.x=layer.value.y;
 }
 if state.allow_diffuse && base.coupling.y>0.0 {
  var ti=dielectric_transmittance(base.coupling.z,s.dielectric_f90,base.coupling.w,incoming.moments.xy,incoming.loss.xy);
  if base.is_delta {ti=smooth_dielectric_transmittance(base.coupling.z,s.dielectric_f90,mi);}
  // Uncovered base retains its original coupling. Covered diffuse uses the
  // joint hemispherical normalization; it is not scaled by specular beta.
  for(var c=0u;c<3u;c++) {
   if base.diffuse[c]<=0.0 {continue;}
   let has_uncovered=state.coat.params.weight<1.0;
   let has_covered=state.coat.params.tint[c]>0.0;
   if !has_uncovered && !has_covered {continue;}
   let b=thin_bsdf_checked_product(base.diffuse[c],base.coupling.x);
   let bt=thin_bsdf_checked_product(b.value,ti);
   var fault=b.fault_mask|bt.fault_mask;
   if has_uncovered {
    let un=thin_bsdf_checked_product(1.0-state.coat.params.weight,bt.value);
    let uncovered=thin_bsdf_checked_divide(un.value,PI*base.coupling.y);
    fault|=un.fault_mask|uncovered.fault_mask;diffuse_value[c]=uncovered.value;
   }
   if has_covered {
    let tint2=thin_bsdf_checked_product(state.coat.params.tint[c],state.coat.params.tint[c]);
    let covered=thin_bsdf_checked_product(state.coat.params.weight,tint2.value);
    let coated=thin_bsdf_checked_product(covered.value,bt.value);
    let outgoing=thin_bsdf_checked_product(coated.value,state.coat.view_pass);
    let incoming=thin_bsdf_checked_product(outgoing.value,out.incoming_pass);
    let normalized=thin_bsdf_checked_divide(incoming.value,PI*state.joint_pass);
    fault|=tint2.fault_mask|covered.fault_mask|coated.fault_mask|outgoing.fault_mask|incoming.fault_mask|normalized.fault_mask;
    diffuse_value[c]+=normalized.value;
   }
   if fault!=0u {out.failure=COAT_NUMERIC;return out;}
  }
  conditionals.w=mi/PI;
 }
 if state.allow_glossy && !base.is_delta {
  let pair=rough_pair_q46_halfvector(state.coat.wo,wi);
  if pair.fault!=0u || all(pair.h==vec3<f32>(0.0)) {out.failure=COAT_NUMERIC;return out;}
  let local_h=transpose(basis(state.coat.normal))*pair.h;
  let alpha=max(s.roughness*s.roughness,0.001);let a2=alpha*alpha;
  let den=local_h.x*local_h.x+local_h.y*local_h.y+a2*local_h.z*local_h.z;
  let D=a2/(PI*den*den);
  let mo=state.mu_o;let root_o=sqrt(a2+(1.0-a2)*mo*mo);let root_i=sqrt(a2+(1.0-a2)*mi*mi);
  let ro=mo+root_o;
  let cosine=0.5*(dot(state.coat.wo,pair.h)/pair.sa+dot(wi,pair.h)/pair.sb);
  value+=fresnel(base.f0,vec3<f32>(base.f90),cosine)*(D/(2.0*(mi*root_o+mo*root_i)));
  value+=base.ms*base.outgoing_loss.x*incoming.loss.x/(PI*max(base.outgoing_loss.z,1e-8));
  conditionals.y=D/(2.0*ro);
  conditionals.z=ms_proposal_pdf(alpha,base.ms_log,mi);
 }
 out.conditionals=conditionals;
 var f=vec3<f32>(0.0);
 for(var c=0u;c<3u;c++) {
  let scaled=thin_bsdf_checked_product(out.beta[c],value[c]);
  if scaled.fault_mask!=0u {out.failure=COAT_NUMERIC;return out;}
  f[c]=out.coat_value+scaled.value+diffuse_value[c];
 }
 let pdf=dot(state.probability,conditionals);
 if !rough_lambert_vector_finite(f) || any(f<vec3<f32>(0.0)) || !thin_finite(pdf) || pdf<0.0 {out.failure=COAT_NUMERIC;return out;}
 if pdf==0.0 && (thin_positive_bits(f.x) || thin_positive_bits(f.y) || thin_positive_bits(f.z)) {out.failure=COAT_NUMERIC;return out;}
 out.bsdf=Bsdf(f,pdf);return out;
}
fn sample_rough_pbr_coat(state:RoughPbrPrepared,selector:u32,u:vec2<f32>)->CoatSample {
 if state.failure!=0u {return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),state.failure);}
 if !thin_finite(u.x) || !thin_finite(u.y) || any(u<vec2<f32>(0.0)) || any(u>=vec2<f32>(1.0)) {
  return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),COAT_CAP);
 }
 let counts=vec2<u32>(u*16777216.0);
 if any(vec2<f32>(counts)*(1.0/16777216.0)!=u) {return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),COAT_CAP);}
 let family=thin_four_select(ThinFourPmf(state.bins,1u),selector);
 if family==THIN_NO_FAMILY {
  let fault=select(COAT_CAP,0u,selector<16777216u && all(state.bins==vec4<u32>(0u)));
  return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),fault);
 }
 let frame=basis(state.coat.normal);let cs=rough_lambert_poly_cs(counts.y);var wi:vec3<f32>;
 if family==0u {
  wi=rough_lambert_direction(state.coat,0u,u,counts);
 } else if family==1u && state.base.is_delta {
  wi=safe_normalize(reflect(-state.coat.wo/state.coat.wo_length,state.coat.normal));
  let geometric=rough_dot(state.coat.raw_geometric,wi);
  if !geometric.valid {return CoatSample(BsdfSample(wi,vec3<f32>(0.0),0.0,true,true),COAT_NUMERIC);}
  if geometric.sign<=0 {return CoatSample(BsdfSample(wi,vec3<f32>(0.0),0.0,true,true),0u);}
  if geometric.underflow {return CoatSample(BsdfSample(wi,vec3<f32>(0.0),0.0,true,true),COAT_NUMERIC);}
  // A continuous coat lobe contributes no mass at the base mirror atom.
  let dot_i=rough_dot(state.coat.raw_normal,wi);
  let length_i=sqrt(rough_pair_q46_float(rough_pair_norm_q46(wi)));
  if !dot_i.valid || dot_i.underflow || dot_i.sign<=0 {return CoatSample(BsdfSample(wi,vec3<f32>(0.0),0.0,true,true),COAT_NUMERIC);}
  let raw_mi=dot_i.value/(state.coat.normal_length*length_i);
  if !thin_finite(raw_mi) || raw_mi<=0.0 {return CoatSample(BsdfSample(wi,vec3<f32>(0.0),0.0,true,true),COAT_NUMERIC);}
  let mi=clamp(raw_mi,0.0,1.0);
  let pass_i=bsdf_coat_fresnel_pass(state.coat.params.roughness,mi);
  let attenuation=rough_pbr_attenuation(state.coat.params,state.coat.view_pass,pass_i);
  let reflected=fresnel(state.base.f0,vec3<f32>(state.base.f90),state.mu_o);
  var weight:vec3<f32>;var fault=attenuation.failure_mask;
  for(var c=0u;c<3u;c++) {
   let mass=thin_bsdf_checked_product(attenuation.value[c],reflected[c]);
   let v=thin_bsdf_checked_divide(mass.value,state.probability.y);
   weight[c]=v.value;fault|=mass.fault_mask|v.fault_mask;
  }
  return CoatSample(BsdfSample(wi,weight,state.probability.y,true,true),fault);
 } else if family==1u {
  var local_wo=transpose(frame)*state.coat.wo;
  if state.coat.exact_normal_view {local_wo=vec3<f32>(0.0,0.0,1.0);}
  let h=safe_normalize(frame*rough_lambert_visible_ggx(local_wo,max(state.surface.roughness*state.surface.roughness,0.001),u,counts,cs));
  wi=safe_normalize(reflect(-state.coat.wo,h));
 } else if family==2u {
  let mu=sample_ms_cosine(max(state.surface.roughness*state.surface.roughness,0.001),state.base.ms_log,u.x);
  wi=safe_normalize(frame*vec3<f32>(sqrt(max(0.0,1.0-mu*mu))*cs,mu));
 } else {
  wi=safe_normalize(frame*vec3<f32>(sqrt(u.x)*cs,sqrt(1.0-u.x)));
 }
 let evaluated=evaluate_rough_pbr_coat(state,wi);
 if evaluated.failure!=0u || evaluated.bsdf.pdf==0.0 {return CoatSample(BsdfSample(wi,vec3<f32>(0.0),0.0,false,family!=3u),evaluated.failure);}
 var weight:vec3<f32>;var fault=0u;
 for(var c=0u;c<3u;c++) {
  let product=thin_bsdf_checked_product(evaluated.bsdf.value[c],evaluated.cosine);
  let divided=thin_bsdf_checked_divide(product.value,evaluated.bsdf.pdf);
  weight[c]=divided.value;fault|=product.fault_mask|divided.fault_mask;
 }
 return CoatSample(BsdfSample(wi,weight,evaluated.bsdf.pdf,false,family!=3u),fault);
}

// Geometry and coat transmission do not require a continuous reflection event.
// In particular diffuse-only paths must not execute unused halfvector/SS graphs.
struct RoughPbrIncoming {cosine:f32,transmittance:f32,positive:bool,failure:u32}
fn rough_pbr_incoming(coat:RoughLambertPrepared,wi:vec3<f32>)->RoughPbrIncoming {
 var out:RoughPbrIncoming;
 if !rough_lambert_vector_finite(wi) {out.failure=COAT_NUMERIC;return out;}
 let incoming=rough_dot(coat.raw_normal,wi);let geometric=rough_dot(coat.raw_geometric,wi);
 if !incoming.valid || !geometric.valid {out.failure=COAT_NUMERIC;return out;}
 if incoming.sign<=0 || geometric.sign<=0 {return out;}
 if incoming.underflow || geometric.underflow || !rough_pair_unit_valid(wi) {out.failure=COAT_NUMERIC;return out;}
 let length_i=sqrt(rough_pair_q46_float(rough_pair_norm_q46(wi)));
 let mu=incoming.value/(coat.normal_length*length_i);
 if !thin_finite(mu) || mu<=0.0 {out.failure=COAT_NUMERIC;return out;}
 out.cosine=clamp(mu,0.0,1.0);
 out.transmittance=bsdf_coat_fresnel_pass(coat.params.roughness,out.cosine);
 out.positive=true;return out;
}

// Outer air-to-coat dielectric interface; admitted eta is exactly 1.5.
fn rough_pbr_exact_coat_fresnel(cosine:f32)->f32 {
 let c=clamp(cosine,0.0,1.0);let t=sqrt(1.0-(1.0-c*c)/2.25);
 let rs=(c-1.5*t)/(c+1.5*t);let rp=(1.5*c-t)/(1.5*c+t);
 return 0.5*(rs*rs+rp*rp);
}
// Geometry was already checked by incoming support; retain the same conditional
// VNDF/normal-conditioned/uniform proposal as the historical coat sampler.
// Faults are explicit finite payloads; neither shader constants nor runtime NaN
// carry control flow. This private result does not change any storage ABI.
struct RoughPbrCoatValuePdf {value:vec2<f32>,failure:u32}
fn rough_pbr_coat_value_pdf(coat:RoughLambertPrepared,wi:vec3<f32>)->RoughPbrCoatValuePdf {
 let pair=rough_pair_q46_halfvector(coat.wo,wi);
 if pair.fault!=0u || all(pair.h==vec3<f32>(0.0)) {return RoughPbrCoatValuePdf(vec2<f32>(0.0),COAT_NUMERIC);}
 let local_h=transpose(basis(coat.normal))*pair.h;
 let alpha=coat.params.roughness*coat.params.roughness;let a2=alpha*alpha;
 let den=local_h.x*local_h.x+local_h.y*local_h.y+a2*local_h.z*local_h.z;
 let D=a2/(PI*den*den);
 let mo=clamp(rough_dot(coat.raw_normal,coat.wo).value/(coat.normal_length*pair.sa),0.0,1.0);
 let mi=clamp(rough_dot(coat.raw_normal,wi).value/(coat.normal_length*pair.sb),0.0,1.0);
 let ro=mo+sqrt(a2+(1.0-a2)*mo*mo);let ri=mi+sqrt(a2+(1.0-a2)*mi*mi);
 let c=0.5*(dot(coat.wo,pair.h)/pair.sa+dot(wi,pair.h)/pair.sb);
 var pdf=D/(2.0*ro);
 if coat.proposal_kind==1u {pdf=(D*(1.0+a2))*0.25;}
 else if coat.proposal_kind==2u {pdf=1.0/(2.0*PI);}
 let value=vec2<f32>(coat.params.weight*(rough_pbr_exact_coat_fresnel(c)*D/(ro*ri)),pdf);
 if !all((bitcast<vec2<u32>>(value)&vec2<u32>(0x7f800000u))!=vec2<u32>(0x7f800000u)) || any(value<vec2<f32>(0.0)) {return RoughPbrCoatValuePdf(vec2<f32>(0.0),COAT_NUMERIC);}
 return RoughPbrCoatValuePdf(value,0u);
}
// Compensated scalar VNDF/Fresnel arithmetic for internal interfaces.
// The scalar identity preserves the same full-VNDF law; directions remain f32.
// All q scalar arithmetic represents a hi/lo f32 expansion. No f64 GPU needed.
// Per-invocation integer atomic round trip makes the rounded hi bits observable.
// Each lane owns its slot; no cross-lane communication or floating atomic exists.
var<workgroup> solid_rounding_slots:array<atomic<u32>,64>;
var<private> solid_lane_index:u32;
fn solid_round_observed(x:f32)->f32 {
 atomicStore(&solid_rounding_slots[solid_lane_index],bitcast<u32>(x));
 return bitcast<f32>(atomicLoad(&solid_rounding_slots[solid_lane_index]));
}
fn solid_q(x:f32)->vec2<f32> {return vec2<f32>(x,0.0);}
fn solid_qadd(a:vec2<f32>,b:vec2<f32>)->vec2<f32> {
 var big=a;var small=b;if abs(b.x)>abs(a.x) {big=b;small=a;}
 let sum=solid_round_observed(big.x+small.x);
 let z=solid_round_observed(sum-big.x);
 let tail=solid_round_observed(small.x-z);
 let low_sum=solid_round_observed(big.y+small.y);
 let residual=solid_round_observed(tail+low_sum);
 let hi=solid_round_observed(sum+residual);
 let raised=solid_round_observed(hi-sum);
 let lo=solid_round_observed(residual-raised);
 return vec2<f32>(hi,lo);
}
fn solid_qsub(a:vec2<f32>,b:vec2<f32>)->vec2<f32> {
 // Equal rounded hi parts make the residual a subtraction of stored lows.
 // Test raw integer identity before a backend can rewrite (a/b)*b to a.
 if bitcast<u32>(a.x)==bitcast<u32>(b.x) {return vec2<f32>(a.y-b.y,0.0);}
 return solid_qadd(a,-b);
}
fn solid_qmul(a:vec2<f32>,b:vec2<f32>)->vec2<f32> {
 let p=solid_round_observed(a.x*b.x);
 let e=((fma(a.x,b.x,-p)+a.x*b.y)+a.y*b.x)+a.y*b.y;
 let h=solid_round_observed(p+e);let raise=solid_round_observed(h-p);return vec2<f32>(h,solid_round_observed(e-raise));
}
fn solid_qdiv(a:vec2<f32>,b:vec2<f32>)->vec2<f32> {
 let q=solid_round_observed(a.x/b.x);let rem=solid_qsub(a,solid_qmul(solid_q(q),b));
 let correction=(rem.x+rem.y)/b.x;
 return solid_qadd(solid_q(q),solid_q(correction));
}
fn solid_qsqrt(a:vec2<f32>)->vec2<f32> {
 let h=solid_round_observed(sqrt(a.x));let rem=solid_qsub(a,solid_qmul(solid_q(h),solid_q(h)));
 let correction=(rem.x+rem.y)/(2.0*h);
 return solid_qadd(solid_q(h),solid_q(correction));
}
struct SolidQCS { c:vec2<f32>,s:vec2<f32> }
fn solid_qcs(count:u32)->SolidQCS {
 let quadrant=count>>22u;let fraction=count&4194303u;let mirror=fraction>2097152u;
 let distance=select(fraction,4194304u-fraction,mirror);
 let theta=solid_qmul(solid_q(f32(distance)*(1.0/4194304.0)),vec2<f32>(bitcast<f32>(0x3fc90fdbu),bitcast<f32>(0xb33bbd2eu)));
 let x2=solid_qmul(theta,theta);
 var sine=vec2<f32>(bitcast<f32>(0x1eb8dc78u),bitcast<f32>(0x921230a9u));var cosine=vec2<f32>(bitcast<f32>(0x20f2a15du),bitcast<f32>(0x13804045u));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xa317a4dau),bitcast<f32>(0x9650282bu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xa53413c3u),bitcast<f32>(0x97ee5f66u)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x274a963cu),bitcast<f32>(0x9afcf52bu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x29573f9fu),bitcast<f32>(0x1c667704u)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xab573f9fu),bitcast<f32>(0x9e667704u)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xad49cba5u),bitcast<f32>(0xa08c07cau)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x2f309231u),bitcast<f32>(0xa2c5792fu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x310f76c7u),bitcast<f32>(0x24ff8d8au)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xb2d7322bu),bitcast<f32>(0xa5fea89cu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xb493f27eu),bitcast<f32>(0x2808760au)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x3638ef1du),bitcast<f32>(0x292ad8e6u)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x37d00d01u),bitcast<f32>(0xaabfcbfdu)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xb9500d01u),bitcast<f32>(0x2c3fcbfdu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xbab60b61u),bitcast<f32>(0x2e13e93fu)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x3c088889u),bitcast<f32>(0xafeeeeefu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x3d2aaaabu),bitcast<f32>(0xb0aaaaabu)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0xbe2aaaabu),bitcast<f32>(0x31aaaaabu)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0xbf000000u),bitcast<f32>(0x00000000u)));
 sine=solid_qadd(solid_qmul(sine,x2),vec2<f32>(bitcast<f32>(0x3f800000u),bitcast<f32>(0x00000000u)));
 cosine=solid_qadd(solid_qmul(cosine,x2),vec2<f32>(bitcast<f32>(0x3f800000u),bitcast<f32>(0x00000000u)));
 sine=solid_qmul(sine,theta);
 if mirror {let old=sine;sine=cosine;cosine=old;}
 if quadrant==1u {let old=sine;sine=cosine;cosine=-old;}
 else if quadrant==2u {sine=-sine;cosine=-cosine;}
 else if quadrant==3u {let old=sine;sine=-cosine;cosine=old;}
 return SolidQCS(cosine,sine);
}
fn solid_q_visible_cosine(wo:vec3<f32>,alpha:f32,counts:vec2<u32>)->vec2<f32> {
 let a=solid_q(alpha);let wz=solid_q(wo.z);
 let xy2=solid_qadd(solid_qmul(solid_q(wo.x),solid_q(wo.x)),solid_qmul(solid_q(wo.y),solid_q(wo.y)));
 var axy=solid_q(0.0);
 if xy2.x>0.0 {axy=solid_qmul(a,solid_qsqrt(xy2));}
 let L=solid_qsqrt(solid_qadd(solid_qmul(axy,axy),solid_qmul(wz,wz)));
 let vz=solid_qdiv(wz,L);let vx=solid_qdiv(axy,L);
 let blend=solid_qmul(solid_q(0.5),solid_qadd(solid_q(1.0),vz));
 let u=solid_q(f32(counts.x)*(1.0/16777216.0));
 let delta=solid_q(f32(16777216u-counts.x)*(1.0/16777216.0));
 let cs=solid_qcs(counts.y);var rad=solid_q(0.0);
 if counts.x!=0u {rad=solid_qsqrt(u);}
 let b=solid_qmul(rad,cs.s);let B=solid_qsqrt(solid_qadd(delta,solid_qmul(b,b)));
 let positive=b.x>=0.0;let Q=solid_qadd(B,select(-b,b,positive));
 let small=solid_qdiv(delta,Q);let C=select(Q,small,positive);let E=select(small,Q,positive);
 let one_minus=solid_qsub(solid_q(1.0),blend);
 let y=solid_qadd(solid_qmul(one_minus,B),solid_qmul(blend,b));
 let z2=solid_qmul(solid_qmul(blend,C),solid_qadd(solid_qmul(solid_qmul(solid_q(2.0),one_minus),B),solid_qmul(blend,E)));
 let diskz=solid_qsqrt(z2);
 let nhz=solid_qadd(solid_qmul(y,vx),solid_qmul(diskz,vz));let a2=solid_qmul(a,a);
 let length=solid_qsqrt(solid_qadd(a2,solid_qmul(solid_qsub(solid_q(1.0),a2),solid_qmul(nhz,nhz))));
 return solid_qdiv(solid_qmul(L,diskz),length);
}
// Output shares production SolidFresnel struct. qcos retains cosine low part.
fn solid_q_fresnel(eta:f32,qcos:vec2<f32>)->SolidFresnel {
 if eta==1.0 {return SolidFresnel(0.0,1.0,qcos.x,false);}
 let a=solid_q(eta);
 let beta=solid_qadd(solid_qsub(solid_qmul(a,a),solid_q(1.0)),solid_qmul(qcos,qcos));
 if beta.x<=0.0 {return SolidFresnel(1.0,0.0,0.0,true);}
 let root=solid_qsqrt(beta);let ct=solid_qdiv(root,a);
 let ep=solid_qmul(solid_qmul(a,a),qcos);
 let ds=solid_qadd(qcos,root);let dp=solid_qadd(ep,root);
 let rs=solid_qdiv(solid_qsub(qcos,root),ds);let rp=solid_qdiv(solid_qsub(ep,root),dp);
 let R=solid_qmul(solid_q(0.5),solid_qadd(solid_qmul(rs,rs),solid_qmul(rp,rp)));
 let T=solid_qmul(solid_q(2.0),solid_qadd(solid_qmul(solid_qdiv(qcos,ds),solid_qdiv(root,ds)),solid_qmul(solid_qdiv(ep,dp),solid_qdiv(root,dp))));
 return SolidFresnel(clamp(R.x,0.0,1.0),clamp(T.x,0.0,1.0),ct.x,false);
}
// Closed dielectric interface. eta = n_target / n_current; radiance transport.
// Height-correlated Smith single scattering. Medium changes belong to the path,
// and occur only after a successful transmitted event, never on reflection/null.
struct SolidFresnel { r:f32,t:f32,ct:f32,tir:bool }
struct SolidEvaluation { value:f32,pdf:f32 }
struct SolidSample { direction:vec3<f32>,weight:f32,pdf:f32,transmitted:bool,delta:bool,fault:u32,reflection_bins:u32 }
fn solid_fresnel(eta:f32,cosine:f32)->SolidFresnel {
 let c=clamp(abs(cosine),0.0,1.0);
 if eta==1.0 {return SolidFresnel(0.0,1.0,c,false);}
 if c==0.0 {return SolidFresnel(1.0,0.0,0.0,true);}
 // Forward eta avoids losing the raw f32 interface in a rounded reciprocal.
 let eta2=eta*eta;let difference=(eta-1.0)*(eta+1.0);
 let c2=c*c;let cm1=c2-1.0;let c2_error=fma(c,c,-c2);
 // TwoSum also retains the subtraction residual at small c; no reciprocal
 // or canceled c² low part is allowed to move the near-critical Fresnel mass.
 let bv=cm1-c2;let subtraction_error=(c2-(cm1-bv))+(-1.0-bv);
 let beta=fma(eta,eta,cm1)+(c2_error+subtraction_error);
 if beta<=0.0 {return SolidFresnel(1.0,0.0,0.0,true);}
 let root=sqrt(beta);let ct=root/eta;
 let a_s=c;let b_s=root;let a_p=eta2*c;let b_p=root;
 let ds=a_s+b_s;let dp=a_p+b_p;
 var rs=(a_s-b_s)/ds;var rp=(a_p-b_p)/dp;
 if abs(eta-1.0)<0.01 {rs=-difference/(ds*ds);rp=difference*(c2*(1.0+eta2)-1.0)/(dp*dp);}
 let R=0.5*(rs*rs+rp*rp);
 let T=0.5*(4.0*(a_s/ds)*(b_s/ds)+4.0*(a_p/dp)*(b_p/dp));
 return SolidFresnel(clamp(R,0.0,1.0),clamp(T,0.0,1.0),ct,false);
}
fn solid_reflection_bins(f:SolidFresnel)->u32 {
 if f.t==0.0 {return 16777216u;}
 if f.r==0.0 {return 0u;}
 return clamp(u32(round(f.r*16777216.0)),1u,16777215u);
}
fn solid_delta(alpha:f32,eta:f32)->bool {return alpha<=0.000014142135624 || eta==1.0;}
fn solid_eval(alpha:f32,eta:f32,wo:vec3<f32>,wi:vec3<f32>)->SolidEvaluation {
 if !(alpha>=0.0 && alpha<=1.0 && eta>=0.25 && eta<=4.0 && abs(dot(wo,wo)-1.0)<0.0002 && abs(dot(wi,wi)-1.0)<0.0002) {return SolidEvaluation(0.0,0.0);}
 if wo.z<=0.0 || wi.z==0.0 || solid_delta(alpha,eta) {return SolidEvaluation(0.0,0.0);}
 let reflection=wi.z>0.0;
 var h=safe_normalize(wo+wi);
 if !reflection {h=safe_normalize(wo+eta*wi);}
 if h.z<0.0 {h=-h;}
 let oh=dot(wo,h);let ih=dot(wi,h);
 if oh<=0.0 || ih==0.0 || (reflection && ih<0.0) || (!reflection && ih>0.0) {return SolidEvaluation(0.0,0.0);}
 let a2=alpha*alpha;let den=h.x*h.x+h.y*h.y+a2*h.z*h.z;let D=a2/(PI*den*den);
 let mo=wo.z;let mi=abs(wi.z);let ro=sqrt(a2+(1.0-a2)*mo*mo);let ri=sqrt(a2+(1.0-a2)*mi*mi);
 let gden=mi*ro+mo*ri;let F=solid_fresnel(eta,oh);let bins=solid_reflection_bins(F);
 if reflection {return SolidEvaluation(F.r*D/(2.0*gden),f32(bins)*(1.0/16777216.0)*D/(2.0*(mo+ro)));}
 if F.t==0.0 {return SolidEvaluation(0.0,0.0);}
 let d=ih+oh/eta;let d2=d*d;
 if d2==0.0 {return SolidEvaluation(0.0,0.0);}
 let q=f32(16777216u-bins)*(1.0/16777216.0);
 let ph=2.0*D*oh/(mo+ro);let jac=abs(ih)/d2;
 let value=F.t*(2.0*D*oh*abs(ih))/(gden*d2*eta*eta);
 return SolidEvaluation(value,q*ph*jac);
}
fn solid_sample(alpha:f32,eta:f32,wo:vec3<f32>,selector:u32,u:vec2<f32>)->SolidSample {
 var out:SolidSample;
 if !(alpha>=0.0 && alpha<=1.0 && eta>=0.25 && eta<=4.0 && wo.z>0.0 && abs(dot(wo,wo)-1.0)<0.0002 && all(u>=vec2<f32>(0.0)) && all(u<vec2<f32>(1.0))) || selector>=16777216u {out.fault=THIN_PATH_NUMERIC;return out;}
 let delta=solid_delta(alpha,eta);var h=vec3<f32>(0.0,0.0,1.0);
 if !delta {
  let counts=vec2<u32>(u*16777216.0);
  h=rough_lambert_visible_ggx(wo,alpha,u,counts,rough_lambert_poly_cs(counts.y));
 }
 let oh=dot(wo,h);var F=solid_fresnel(eta,oh);
 // Leaving a higher-index medium can amplify one rounded cosine into a
 // different critical-angle event mass. Keep its scalar low part and use
 // the same compensated F for the actual event, physical weight and record.
 if eta<1.0 {
  var qcos=solid_q(wo.z);
  if !delta {qcos=solid_q_visible_cosine(wo,alpha,vec2<u32>(u*16777216.0));}
  F=solid_q_fresnel(eta,qcos);
 }
 let bins=solid_reflection_bins(F);
 out.reflection_bins=bins;let reflected=selector<bins;out.transmitted=!reflected;out.delta=delta;
 if reflected {out.direction=safe_normalize(reflect(-wo,h));}
 else {out.direction=safe_normalize(-wo/eta+(oh/eta-F.ct)*h);}
 if (reflected && out.direction.z<=0.0) || (!reflected && out.direction.z>=0.0) {return out;}
 if delta {
  let q=f32(select(16777216u-bins,bins,reflected))*(1.0/16777216.0);out.pdf=q;
  let physical=select(F.t/(eta*eta),F.r,reflected);
  let checked=thin_bsdf_checked_divide(physical,q);out.weight=checked.value;
  if checked.fault_mask!=0u {out.fault=THIN_PATH_NUMERIC;}
 } else {
  let e=solid_eval(alpha,eta,wo,out.direction);
  // Keep the continuous density evaluated at the actual rounded direction,
  // while using the selector mass that produced this event. Reconstructing a
  // sharp lobe from its f32 direction can otherwise move the distribution.
  var actual_h=safe_normalize(wo+out.direction);
  if !reflected {actual_h=safe_normalize(wo+eta*out.direction);}
  if actual_h.z<0.0 {actual_h=-actual_h;}
  let evaluated_bins=solid_reflection_bins(solid_fresnel(eta,dot(wo,actual_h)));
  let sampled_mass=select(16777216u-bins,bins,reflected);
  let evaluated_mass=select(16777216u-evaluated_bins,evaluated_bins,reflected);
  if e.pdf==0.0 || evaluated_mass==0u {return out;}
  out.pdf=e.pdf*(f32(sampled_mass)/f32(evaluated_mass));
  if out.pdf==0.0 {return out;}
  let product=thin_bsdf_checked_product(e.value,abs(out.direction.z));
  let checked=thin_bsdf_checked_divide(product.value,out.pdf);out.weight=checked.value;
  if (product.fault_mask|checked.fault_mask)!=0u {out.fault=THIN_PATH_NUMERIC;}
 }
 return out;
}
// Controlled smooth scalar surface layer, included in the coat specialization.
// Calls canonical old BSDF eval/sample/PDF and shared four-family u24 allocation.
// No new refraction, medium, independent normal or texture role is implied.
const COAT_CAP:u32=1u;
const COAT_NUMERIC:u32=2u;
const COAT_MIN:f32=1.0/65536.0;
struct CoatScalar {weight:f32,roughness:f32,ior:f32,tint:vec3<f32>}
struct CoatPrepared {
    base:BsdfState,mirror_direction:vec3<f32>,mirror_value:vec3<f32>,
    probability:vec4<f32>,bins:vec4<u32>,params:CoatScalar,
    view_pass:f32,enabled:u32,failure_mask:u32,
    allow_diffuse:bool,allow_glossy:bool,rough_layer:RoughLambertPrepared,rough_pbr:RoughPbrPrepared
}
struct CoatEvaluation {bsdf:Bsdf,failure_mask:u32}
struct CoatSample {sample:BsdfSample,failure_mask:u32}
struct CoatScale {value:vec3<f32>,failure_mask:u32}
fn coat_endpoints(eta:f32)->vec2<f32> {
    if eta==0.0 {return vec2<f32>(1.0);}
    if eta==1.0 {return vec2<f32>(0.0);}
    let ratio=(eta-1.0)/(eta+1.0);return vec2<f32>(ratio*ratio,1.0);
}
fn coat_pass(params:CoatScalar,mu:f32)->f32 {
    let endpoints=coat_endpoints(params.ior);
    // The old stable complement preserves grazing positive support; never use
    // the two-interface ThinSheet coefficient for this single coating interface.
    return smooth_dielectric_transmittance(endpoints.x,endpoints.y,mu);
}
fn coat_base_scale(state:CoatPrepared,mu_i:f32)->CoatScale {
    let p=state.params;let pass_i=coat_pass(p,mu_i);
    var value:vec3<f32>;var fault=0u;
    for(var c=0u;c<3u;c++) {
        let tint2=thin_bsdf_checked_product(p.tint[c],p.tint[c]);
        let covered=thin_bsdf_checked_product(p.weight,tint2.value);
        let outgoing=thin_bsdf_checked_product(covered.value,state.view_pass);
        let incoming=thin_bsdf_checked_product(outgoing.value,pass_i);
        value[c]=(1.0-p.weight)+incoming.value;
        fault|=tint2.fault_mask|covered.fault_mask|outgoing.fault_mask|incoming.fault_mask;
        if !thin_finite(value[c]) || !thin_bsdf_normal_or_zero(value[c]) {fault|=COAT_NUMERIC;}
    }
    return CoatScale(value,fault);
}
fn prepare_smooth_coat(s:Surface,wo:vec3<f32>,p:CoatScalar,allow_diffuse:bool,allow_glossy:bool)->CoatPrepared {
    var state:CoatPrepared;
    state.params=p;state.allow_diffuse=allow_diffuse;state.allow_glossy=allow_glossy;
    if p.weight!=0.0 && p.roughness!=0.0 && p.ior!=1.0 {
        if (bitcast<u32>(s.metallic)&0x7fffffffu)!=0u || (bitcast<u32>(s.dielectric_f90)&0x7fffffffu)!=0u {
            state.enabled=3u;
            state.rough_pbr=prepare_rough_pbr_coat(s,wo,p,allow_diffuse,allow_glossy);
            state.failure_mask=state.rough_pbr.failure;
            state.bins=state.rough_pbr.bins;state.probability=state.rough_pbr.probability;
            return state;
        }
        state.enabled=2u;
        state.rough_layer=prepare_rough_lambert_coat(s,wo,p,allow_diffuse,allow_glossy);
        state.failure_mask=state.rough_layer.failure;
        state.bins=state.rough_layer.bins;state.probability=state.rough_layer.probability;
        return state;
    }
    // Exact zero-weight branch precedes all coat calculations and checks.
    state.base=prepare_bsdf(s,wo,allow_diffuse,allow_glossy);
    if p.weight==0.0 {return state;}
    state.enabled=1u;
    if !thin_finite(p.weight) || !(p.weight==1.0 || (p.weight>=COAT_MIN && p.weight<=1.0-COAT_MIN))
        || !thin_finite(p.roughness) || p.roughness<0.0 || p.roughness>1.0
        || (p.roughness!=0.0 && p.ior!=1.0) || !thin_finite(p.ior)
        || !(p.ior==0.0 || p.ior==1.0 || (p.ior>=1.01 && p.ior<=4.0)) {
        state.failure_mask=COAT_CAP;return state;
    }
    for(var c=0u;c<3u;c++) {
        if !thin_finite(p.tint[c]) || p.tint[c]<0.0 || p.tint[c]>1.0
            || (thin_positive_bits(p.tint[c]) && p.tint[c]<COAT_MIN) {
            state.failure_mask=COAT_CAP;return state;
        }
    }
    let mu=dot(s.normal,wo);
    if !thin_finite(mu) || mu<1.0/1048576.0 || mu>1.0 {
        state.failure_mask=COAT_NUMERIC;return state;
    }
    let endpoints=coat_endpoints(p.ior);
    // Exact matched IOR has F0=F90=0 and pass=1 for every direction.
    // Authored roughness remains packed, but no coat reflection exists to sample.
    state.view_pass=coat_pass(p,mu);
    let coat_r=fresnel(vec3<f32>(endpoints.x),vec3<f32>(endpoints.y),mu).x;
    // Reuse canonical delta geometry/direction. This local surface/state does
    // not change the underlying author material or base physical BSDF.
    var coat_surface=s;coat_surface.roughness=0.0;coat_surface.metallic=0.0;
    coat_surface.dielectric_f0=vec3<f32>(endpoints.x);coat_surface.dielectric_f90=endpoints.y;
    var coat_delta=prepare_bsdf(coat_surface,wo,false,true);
    coat_delta.probability=vec3<f32>(1.0,0.0,0.0);
    let mirror=sample_prepared_bsdf(coat_surface,coat_delta,wo,false,true,0.0,vec2<f32>(0.0));
    state.mirror_direction=mirror.direction;
    var base_r=vec3<f32>(0.0);
    if state.base.is_delta && allow_glossy {
        var base_delta=state.base;base_delta.probability=vec3<f32>(1.0,0.0,0.0);
        base_r=sample_prepared_bsdf(s,base_delta,wo,allow_diffuse,allow_glossy,0.0,vec2<f32>(0.0)).weight;
    }
    if mirror.pdf>0.0 {
        let scale=coat_base_scale(state,mu);state.failure_mask|=scale.failure_mask;
        let coat_weight=thin_bsdf_checked_product(p.weight,coat_r);
        if allow_glossy {state.failure_mask|=coat_weight.fault_mask;}
        for(var c=0u;c<3u;c++) {
            let old_scaled=thin_bsdf_checked_product(scale.value[c],base_r[c]);
            state.mirror_value[c]=old_scaled.value+select(0.0,coat_weight.value,allow_glossy);
            state.failure_mask|=old_scaled.fault_mask;
            if !thin_finite(state.mirror_value[c]) {state.failure_mask|=COAT_NUMERIC;}
        }
    }
    let coat_proxy=select(0.0,p.weight*coat_r,allow_glossy);
    // Proposal upper proxy only, not the physical pairwise attenuation.
    let base_proxy=max(max((1.0-p.weight)+p.weight*p.tint.x*p.tint.x*state.view_pass,
                           (1.0-p.weight)+p.weight*p.tint.y*p.tint.y*state.view_pass),
                           (1.0-p.weight)+p.weight*p.tint.z*p.tint.z*state.view_pass);
    let pmf=thin_four_pmf(vec4<f32>(coat_proxy,base_proxy*state.base.probability));
    if pmf.valid==0u {state.failure_mask=COAT_NUMERIC;return state;}
    state.bins=pmf.bins;state.probability=vec4<f32>(pmf.bins)*(1.0/16777216.0);
    return state;
}
fn evaluate_smooth_coat(s:Surface,state:CoatPrepared,wo:vec3<f32>,wi:vec3<f32>)->CoatEvaluation {
    if state.enabled==3u {
        let evaluated=evaluate_rough_pbr_coat(state.rough_pbr,wi);
        return CoatEvaluation(evaluated.bsdf,evaluated.failure);
    }
    if state.enabled==2u {
        let evaluated=evaluate_rough_lambert_coat(state.rough_layer,wi);
        return CoatEvaluation(evaluated.bsdf,evaluated.failure);
    }
    if state.enabled==0u {
        return CoatEvaluation(evaluate_prepared_bsdf(s,state.base,wo,wi,state.allow_diffuse,state.allow_glossy),0u);
    }
    if state.failure_mask!=0u {return CoatEvaluation(Bsdf(vec3<f32>(0.0),0.0),state.failure_mask);}
    // Pure atoms have no solid-angle support at any wi.
    if state.probability.y+state.probability.z+state.probability.w==0.0
        || (state.base.is_delta && state.probability.z+state.probability.w==0.0) {
        return CoatEvaluation(Bsdf(vec3<f32>(0.0),0.0),0u);
    }
    let mu=dot(s.normal,wi);let geometric=dot(s.geometric,wi);
    if thin_finite(mu) && thin_finite(geometric) && (mu<=0.0 || geometric<=0.0) {
        return CoatEvaluation(Bsdf(vec3<f32>(0.0),0.0),0u);
    }
    if !thin_finite(mu) || !thin_finite(geometric) || mu<1.0/1048576.0 || mu>1.0 {
        return CoatEvaluation(Bsdf(vec3<f32>(0.0),0.0),COAT_NUMERIC);
    }
    let old=evaluate_prepared_bsdf(s,state.base,wo,wi,state.allow_diffuse,state.allow_glossy);
    // Both mirror atoms are excluded from solid-angle PDF. Continuous base
    // SS/MS/D retain their canonical conditional proposals and full physical f.
    var pdf=0.0;
    for(var family=0u;family<3u;family++) {
        if state.probability[family+1u]==0.0 {continue;}
        var conditional=state.base;conditional.probability=vec3<f32>(0.0);conditional.probability[family]=1.0;
        let b=evaluate_prepared_bsdf(s,conditional,wo,wi,state.allow_diffuse,state.allow_glossy);
        pdf+=state.probability[family+1u]*b.pdf;
    }
    let scale=coat_base_scale(state,mu);var value:vec3<f32>;var fault=scale.failure_mask;
    for(var c=0u;c<3u;c++) {
        let product=thin_bsdf_checked_product(scale.value[c],old.value[c]);
        value[c]=product.value;fault|=product.fault_mask;
    }
    if !thin_finite(pdf) || !thin_bsdf_normal_or_zero(pdf) || pdf<0.0 {fault|=COAT_NUMERIC;}
    return CoatEvaluation(Bsdf(value,pdf),fault);
}
fn sample_smooth_coat(s:Surface,state:CoatPrepared,wo:vec3<f32>,selector:u32,u:vec2<f32>)->CoatSample {
    if state.enabled==3u {return sample_rough_pbr_coat(state.rough_pbr,selector,u);}
    if state.enabled==2u {return sample_rough_lambert_coat(state.rough_layer,selector,u);}
    if state.enabled==0u {
        return CoatSample(sample_prepared_bsdf(s,state.base,wo,state.allow_diffuse,state.allow_glossy,
            f32(selector)*(1.0/16777216.0),u),0u);
    }
    if state.failure_mask!=0u {return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),state.failure_mask);}
    let family=thin_four_select(ThinFourPmf(state.bins,1u),selector);
    if family==THIN_NO_FAMILY {
        let fault=select(COAT_NUMERIC,0u,selector<16777216u && all(state.bins==vec4<u32>(0u)));
        return CoatSample(BsdfSample(vec3<f32>(0.0),vec3<f32>(0.0),0.0,false,false),fault);
    }
    if family==0u || (family==1u && state.base.is_delta) {
        let q=state.probability.x+select(0.0,state.probability.y,state.base.is_delta);
        if q<=0.0 || dot(s.geometric,state.mirror_direction)<=0.0 {return CoatSample(BsdfSample(state.mirror_direction,vec3<f32>(0.0),0.0,true,true),0u);}
        var weight:vec3<f32>;var fault=0u;
        for(var c=0u;c<3u;c++) {
            let divided=thin_bsdf_checked_divide(state.mirror_value[c],q);
            weight[c]=divided.value;fault|=divided.fault_mask;
        }
        return CoatSample(BsdfSample(state.mirror_direction,weight,q,true,true),fault);
    }
    var conditional=state.base;conditional.probability=vec3<f32>(0.0);conditional.probability[family-1u]=1.0;
    let direction=sample_prepared_bsdf(s,conditional,wo,state.allow_diffuse,state.allow_glossy,0.5,u).direction;
    let evaluated=evaluate_smooth_coat(s,state,wo,direction);
    if evaluated.bsdf.pdf<=0.0 {return CoatSample(BsdfSample(direction,vec3<f32>(0.0),0.0,false,family!=3u),evaluated.failure_mask);}
    var weight:vec3<f32>;var fault=evaluated.failure_mask;
    for(var c=0u;c<3u;c++) {
        let product=thin_bsdf_checked_product(evaluated.bsdf.value[c],max(dot(s.normal,direction),0.0));
        let divided=thin_bsdf_checked_divide(product.value,evaluated.bsdf.pdf);
        weight[c]=divided.value;fault|=product.fault_mask|divided.fault_mask;
    }
    return CoatSample(BsdfSample(direction,weight,evaluated.bsdf.pdf,false,family!=3u),fault);
}
// Homogeneous RGB channel-mixture free-flight estimator. The density in the
// denominator includes all three possible sampling channels (PBRT v3 15.2).
// A collision carries sigma_s * Tr / mean(sigma_t * Tr); a boundary carries
// Tr / mean(Tr). Thus absorption is neither duplicated nor omitted.
struct SubsurfaceFlight { distance:f32, weight:vec3<f32>, collision:bool }
fn subsurface_flight(extinction:vec3<f32>,albedo:vec3<f32>,maximum:f32,randoms:vec2<f32>)->SubsurfaceFlight {
 let channel=min(u32(randoms.x*3.0),2u);
 let distance=-log(max(1.0-randoms.y,0.000000059604644775390625))/extinction[channel];
 let collision=distance<maximum;let travelled=min(distance,maximum);
 let tr=exp(-extinction*travelled);
 let density=select(tr,extinction*tr,collision);
 let pdf=(density.x+density.y+density.z)/3.0;
 if pdf<=0.0 {return SubsurfaceFlight(travelled,vec3<f32>(0.0),collision);}
 return SubsurfaceFlight(travelled,select(tr,tr*extinction*albedo,collision)/pdf,collision);
}
// Positive g follows incoming travel. Sampling the normalized HG phase makes
// phase/pdf exactly one; no cosine or additional albedo belongs at this event.
fn subsurface_phase(direction:vec3<f32>,g:f32,randoms:vec2<f32>)->vec3<f32> {
 let t=2.0*randoms.x-1.0;let denominator=1.0+g*t;
 // Algebraically expanded inverse CDF avoids subtracting near-equal terms at g=0.
 let mu=clamp((2.0*t+g*(t*t+3.0)+2.0*g*g*t+g*g*g*(t*t-1.0))/(2.0*denominator*denominator),-1.0,1.0);
 let sine=sqrt(max(0.0,1.0-mu*mu));let phi=2.0*PI*randoms.y;
 return safe_normalize(basis(direction)*vec3<f32>(sine*cos(phi),sine*sin(phi),mu));
}

fn subsurface_phase_pdf(incoming:vec3<f32>,outgoing:vec3<f32>,g:f32)->f32 {
 let denominator=1.0+g*g-2.0*g*clamp(dot(incoming,outgoing),-1.0,1.0);
 return (1.0-g*g)/(4.0*PI*denominator*sqrt(denominator));
}

// Identify the endpoint chosen by the existing joint light proposal. The
// ordinary LightSample layout and opaque renderer arithmetic stay unchanged.
fn subsurface_light_index(u:vec4<f32>)->u32 {
 if u.x<environment_probability() {return NONE;}
 var lo=0u;var hi=p.misc.z;
 loop {if lo>=hi {break;}let mid=lo+(hi-lo)/2u;if bitcast<f32>(load_light(mid).header.w)<=u.y {lo=mid+1u;}else {hi=mid;}}
 return min(lo,p.misc.z-1u);
}

// A straight connection is exact only across equal-index, non-scattering
// boundaries. It samples no approximate refracted or Fresnel shadow path.
// The current path's remaining boundary/glossy budgets bound this traversal.
struct SubsurfaceConnection { attenuation:vec3<f32>, fault:u32 }
fn subsurface_connection(position:vec3<f32>,direction:vec3<f32>,distance:f32,endpoint_light:u32,
 count:u32,owner_input:array<u32,8>,index_input:array<f32,8>,sigma_input:array<vec3<f32>,8>,boundary_budget:u32,
 seed:u32)->SubsurfaceConnection {
 var owners=owner_input;var indices=index_input;var extinction=sigma_input;var medium_count=count;
 var ray=point_ray(position,direction,seed);var remaining=distance;var attenuation=vec3<f32>(1.0);
 var window=RayInterval(0.0,owners[medium_count-1u],NONE,0.0);var boundaries=0u;
 for(var step=0u;step<33u;step++) {
  solid_origin_inside=false;
  for(var j=0u;j<medium_count;j++) {if owners[j]==window.excluded_instance {solid_origin_inside=true;}}
  let hit=trace_scene_interval(ray,remaining,true,window);
  // Diagnose a missing closed boundary before Beer underflows to zero.
  if hit.kind==0u && distance==FAR && medium_count>0u {return SubsurfaceConnection(vec3<f32>(0.0),THIN_PATH_BSDF);}
  let travelled=select(hit.distance,remaining,hit.kind==0u);
  if medium_count>0u {attenuation*=exp(-extinction[medium_count-1u]*travelled);}
  if all(attenuation==vec3<f32>(0.0)) {return SubsurfaceConnection(attenuation,0u);}
  if hit.kind==0u {return SubsurfaceConnection(attenuation,0u);}
  if endpoint_light!=NONE {
   let light=load_light(endpoint_light);
   if (hit.kind==2u && hit.light==endpoint_light) || (hit.kind==1u && light.header.x==4u && hit.instance==light.header.y && hit.triangle==light.header.z) {return SubsurfaceConnection(attenuation,0u);}
  }
  if hit.kind!=1u || boundaries>=boundary_budget {return SubsurfaceConnection(vec3<f32>(0.0),0u);}
  let instance=load_instance(hit.instance);let material=load_material(instance.header.y);
  if material.flags.z==0u {return SubsurfaceConnection(vec3<f32>(0.0),0u);}
  let face=triangles[hit.triangle];
  let entering=solid_qsign(solid_plane_distance(local_ray(ray,instance),face).denominator)<0;
  var current_index=1.0;var target_index=1.0;
  if medium_count>0u {current_index=indices[medium_count-1u];}
  if entering {target_index=material.specular_color.w;}
  else {
   if medium_count==0u {return SubsurfaceConnection(vec3<f32>(0.0),THIN_PATH_BSDF);}
   if owners[medium_count-1u]!=hit.instance {return SubsurfaceConnection(vec3<f32>(0.0),THIN_PATH_BSDF);}
   if medium_count>1u {target_index=indices[medium_count-2u];}
  }
  if target_index!=current_index {return SubsurfaceConnection(vec3<f32>(0.0),0u);}
  if entering {
   if medium_count==8u {return SubsurfaceConnection(vec3<f32>(0.0),THIN_PATH_BSDF);}
   for(var j=0u;j<medium_count;j++) {if owners[j]==hit.instance {return SubsurfaceConnection(vec3<f32>(0.0),THIN_PATH_BSDF);}}
   // The complete SSS closure is selected once, on entry. Its physical weight
   // belongs here; phase continuation already corrects its u24 lottery.
   if material.flags.z==2u {attenuation*=material.coat_factors.y;}
   owners[medium_count]=hit.instance;indices[medium_count]=target_index;
   extinction[medium_count]=material.coat_tint.xyz;medium_count++;
  } else {medium_count--;}
  let u=clamp(hit.bary.x,0.0,1.0);let v=clamp(hit.bary.y,0.0,1.0-u);
  let local_point=face.positions[0].xyz+u*(face.positions[1].xyz-face.positions[0].xyz)+v*(face.positions[2].xyz-face.positions[0].xyz);
  let boundary=point(instance.world,clamp(local_point,min(face.positions[0].xyz,min(face.positions[1].xyz,face.positions[2].xyz)),max(face.positions[0].xyz,max(face.positions[1].xyz,face.positions[2].xyz))));
  remaining=max(0.0,remaining-hit.distance);boundaries++;
  ray=point_ray(boundary,direction,seed);window=RayInterval(0.0,hit.instance,hit.triangle,0.0);
 }
 return SubsurfaceConnection(vec3<f32>(0.0),0u);
}
var<private> solid_origin_inside:bool;
// Conservative traversal boxes may visit extra nodes, but primitive tests
// still enforce exact shared-edge signs and t. This does not inflate surfaces.
fn solid_box_near(ray:Ray,node:BvhNode,maximum:f32)->f32 {
 let size=node.maximum.xyz-node.minimum.xyz;
 let magnitude=max(abs(node.minimum.xyz),abs(node.maximum.xyz));
 let scale=max(max(max(size.x,size.y),size.z),max(max(magnitude.x,magnitude.y),magnitude.z));
 let padding=max(scale*0.00000095367431640625,1e-20);
 let lower=node.minimum.xyz-vec3<f32>(padding);let upper=node.maximum.xyz+vec3<f32>(padding);
 var near=0.0;var far=maximum;
 for(var axis=0u;axis<3u;axis++) {
  let d=ray.direction[axis];let o=ray.origin[axis];
  if d==0.0 {if o<lower[axis] || o>upper[axis] {return -1.0;}}
  else {let a=(lower[axis]-o)/d;let b=(upper[axis]-o)/d;near=max(near,min(a,b));far=min(far,max(a,b));if near>far {return -1.0;}}
 }
 if far<near {return -1.0;}return near;
}
// Shared-edge coherent sheared intersection for qualified closed glass scenes.
// Every shared projected vertex has the same arithmetic, and opposite edge
// orders use separately observed f32 products. No epsilon admits outside hits.
fn solid_qsign(x:vec2<f32>)->i32 {
 if x.x>0.0 || (x.x==0.0 && x.y>0.0) {return 1;}
 if x.x<0.0 || (x.x==0.0 && x.y<0.0) {return -1;}return 0;
}
fn solid_edge(a:array<vec2<f32>,2>,b:array<vec2<f32>,2>)->vec2<f32> {
 return solid_qsub(solid_qmul(a[0],b[1]),solid_qmul(a[1],b[0]));
}
struct SolidPlaneDistance { numerator:vec2<f32>, denominator:vec2<f32> }
fn solid_plane_distance(ray:Ray,tri:Triangle)->SolidPlaneDistance {
 // Plane distance preserves an exact boundary origin; weighted vertex
 // distances can leave a tiny positive residual after cancellation at t=0.
 var v1:array<vec2<f32>,3>;var v2:array<vec2<f32>,3>;
 for(var axis=0u;axis<3u;axis++) {
  v1[axis]=solid_qsub(solid_q(tri.positions[1][axis]),solid_q(tri.positions[0][axis]));
  v2[axis]=solid_qsub(solid_q(tri.positions[2][axis]),solid_q(tri.positions[0][axis]));
 }
 var plane:array<vec2<f32>,3>;
 plane[0]=solid_qsub(solid_qmul(v1[1],v2[2]),solid_qmul(v1[2],v2[1]));
 plane[1]=solid_qsub(solid_qmul(v1[2],v2[0]),solid_qmul(v1[0],v2[2]));
 plane[2]=solid_qsub(solid_qmul(v1[0],v2[1]),solid_qmul(v1[1],v2[0]));
 var numerator=solid_q(0.0);var denominator=solid_q(0.0);
 for(var axis=0u;axis<3u;axis++) {
  numerator=solid_qadd(numerator,solid_qmul(plane[axis],solid_qsub(solid_q(tri.positions[0][axis]),solid_q(ray.origin[axis]))));
  denominator=solid_qadd(denominator,solid_qmul(plane[axis],solid_q(ray.direction[axis])));
 }
 return SolidPlaneDistance(numerator,denominator);
}
fn solid_triangle_hit(ray:Ray,index:u32,maximum:f32,double_sided:u32,allow_zero:bool)->vec3<f32> {
 let tri=triangles[index];let normal=cross(tri.positions[1].xyz-tri.positions[0].xyz,tri.positions[2].xyz-tri.positions[0].xyz);
 if double_sided==0u && dot(normal,ray.direction)>=0.0 {return vec3<f32>(-1.0);}
 let ad=abs(ray.direction);var kz=0u;if ad.y>ad.x {kz=1u;}if ad.z>ad[kz] {kz=2u;}
 if ray.direction[kz]==0.0 {return vec3<f32>(-1.0);}
 var kx=(kz+1u)%3u;var ky=(kx+1u)%3u;
 if ray.direction[kz]<0.0 {let old=kx;kx=ky;ky=old;}
 let dk=solid_q(ray.direction[kz]);let dx=solid_q(ray.direction[kx]);let dy=solid_q(ray.direction[ky]);
 var projected:array<array<vec2<f32>,2>,3>;
 for(var i=0u;i<3u;i++) {
  let x=solid_qsub(solid_q(tri.positions[i][kx]),solid_q(ray.origin[kx]));
  let y=solid_qsub(solid_q(tri.positions[i][ky]),solid_q(ray.origin[ky]));
  let z=solid_qsub(solid_q(tri.positions[i][kz]),solid_q(ray.origin[kz]));
  // Homogeneous shear avoids a rounded direction ratio moving an exact edge.
  projected[i]=array<vec2<f32>,2>(solid_qsub(solid_qmul(x,dk),solid_qmul(z,dx)),solid_qsub(solid_qmul(y,dk),solid_qmul(z,dy)));

 }
 let e0=solid_edge(projected[1],projected[2]);let e1=solid_edge(projected[2],projected[0]);let e2=solid_edge(projected[0],projected[1]);
 let s0=solid_qsign(e0);let s1=solid_qsign(e1);let s2=solid_qsign(e2);
 if min(s0,min(s1,s2))<0 && max(s0,max(s1,s2))>0 {return vec3<f32>(-1.0);}
 // A single exact shared-edge hit whose adjacent outward faces have opposite
 // crossing signs is a zero-thickness tangential contact. It changes no medium.
 // This uses prepared adjacency, no distance epsilon or stack-error fallback.
 let zero_count=u32(s0==0)+u32(s1==0)+u32(s2==0);
 if zero_count==1u && !allow_zero {
  let edge=select(select(2u,1u,s1==0),0u,s0==0);
  let tags=vec3<f32>(tri.positions[1].w,tri.positions[2].w,tri.normals[1].w);
  if tags[edge]>0.0 {
   let adjacent=triangles[u32(tags[edge])-1u];
   let adjacent_normal=cross(adjacent.positions[1].xyz-adjacent.positions[0].xyz,adjacent.positions[2].xyz-adjacent.positions[0].xyz);
   let side=solid_qsign(solid_plane_distance(ray,tri).denominator);let other=solid_qsign(solid_plane_distance(ray,adjacent).denominator);
   if (side<0 && other>=0) || (side>0 && other<=0) {return vec3<f32>(-1.0);}
  }
 }
 let det=solid_qadd(solid_qadd(e0,e1),e2);if solid_qsign(det)==0 {return vec3<f32>(-1.0);}
 let plane_distance=solid_plane_distance(ray,tri);
 if solid_qsign(plane_distance.denominator)==0 {return vec3<f32>(-1.0);}
 let t=solid_qdiv(plane_distance.numerator,plane_distance.denominator);
 if solid_qsign(t)<0 || (!allow_zero && solid_qsign(t)==0) || solid_qsign(solid_qsub(t,solid_q(maximum)))>=0 {return vec3<f32>(-1.0);}
 return vec3<f32>(t.x,solid_qdiv(e1,det).x,solid_qdiv(e2,det).x);
}
// Frozen closed dielectric path. Only successful transmission changes medium.
// Ordinary visibility blocks glass; no straight-shadow or caustic approximation.
fn integrate_solid(initial:Ray,key:SampleKey)->ThinPathSample {
 var window=ray_interval_none();var ray=initial;var throughput=vec3<f32>(1.0);var radiance=vec3<f32>(0.0);
 var previous_pdf=0.0;var previous_delta=false;var diffuse_depth=0u;var glossy_depth=0u;
 var volume_anchor=false;var anchor_position=vec3<f32>(0.0);var anchor_direction=vec3<f32>(0.0);
 var medium_count=0u;var owners:array<u32,8>;var indices:array<f32,8>;var sigma:array<vec3<f32>,8>;
 var albedo=vec4<f32>(0.0);var normal=vec4<f32>(0.0);
 for(var depth=0u;depth<p.settings.y;depth++) {
  var maximum=FAR;if depth==0u {maximum=primary_maximum(ray.direction);}
  solid_origin_inside=false;
  for(var j=0u;j<medium_count;j++) {if owners[j]==window.excluded_instance {solid_origin_inside=true;}}
  let hit=trace_scene_interval(ray,maximum,depth>0u,window);
  let group=2u+4u*depth;
  if medium_count>0u {
   if hit.kind==0u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
   let medium_material=load_material(load_instance(owners[medium_count-1u]).header.y);
   if medium_material.flags.z==2u {
    let flight_randoms=sample_group(key,SAMPLE_BEAUTY,group+3u,p.sampling.x);
    let flight=subsurface_flight(sigma[medium_count-1u],medium_material.base_color.xyz,hit.distance,flight_randoms.xy);
    for(var c=0u;c<3u;c++) {
     let product=thin_bsdf_checked_product(throughput[c],flight.weight[c]);
     if product.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}throughput[c]=product.value;
    }
    if !all(throughput<vec3<f32>(1e25)) || any(throughput<vec3<f32>(0.0)) {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}
    if all(throughput==vec3<f32>(0.0)) {break;}
    if flight.collision {
     if depth+1u>=p.settings.y || diffuse_depth>=p.settings.z {break;}
     diffuse_depth++;
     let position=ray.origin+ray.direction*flight.distance;
     let light_randoms=sample_group(key,SAMPLE_BEAUTY,group,p.sampling.x);
     let direct=sample_light(position,light_randoms);
     if direct.pdf>0.0 && any(direct.radiance>vec3<f32>(0.0)) {
      let phase=subsurface_phase_pdf(ray.direction,direct.direction,medium_material.coat_factors.x);
      let boundary_budget=min(p.settings.y-depth-2u,p.settings.w-glossy_depth);
      let connection=subsurface_connection(position,direct.direction,direct.distance,subsurface_light_index(light_randoms),
       medium_count,owners,indices,sigma,boundary_budget,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
      if connection.fault!=0u {return thin_failure_sample(albedo,normal,connection.fault);}
      var weight=1.0;if direct.delta==0u {weight=power_heuristic(direct.pdf,phase);}
      let physical=thin_nee_physical(throughput,vec3<f32>(phase),direct.radiance,connection.attenuation,1.0,direct.pdf);
      if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
      let sum=thin_radiance_add(radiance,physical.value,weight);
      if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;
     }
     let phase_randoms=sample_group(key,SAMPLE_BEAUTY,group+1u,p.sampling.x);
     let direction=subsurface_phase(ray.direction,medium_material.coat_factors.x,phase_randoms.xy);
     // Conditional direction MIS uses the same HG/light PDFs on both sides.
     // Free-flight/closure/RR probabilities stay in the continuation weights;
     // mixing those probabilities into just one MIS side would be biased.
     previous_pdf=subsurface_phase_pdf(ray.direction,direction,medium_material.coat_factors.x);
     previous_delta=false;volume_anchor=true;anchor_position=position;anchor_direction=direction;
     // No boundary offset or owner mutation for a true interior event.
     ray=point_ray(position,direction,sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));
     // A very short free flight may round back onto the exact owner boundary.
     // Preserve known owner-side classification without excluding any face.
     window=RayInterval(0.0,owners[medium_count-1u],NONE,0.0);
     if depth+1u>=p.misc.x {
      let probability=clamp(max(max(throughput.x,throughput.y),throughput.z)*indices[medium_count-1u]*indices[medium_count-1u],0.05,0.95);
      if sample_1d(key,SAMPLE_BEAUTY,4u*(group+2u),p.sampling.x)>=probability {break;}throughput/=probability;
     }
     continue;
    }
   } else {throughput*=exp(-sigma[medium_count-1u]*hit.distance);}
   if all(throughput==vec3<f32>(0.0)) {break;}
  }
  if hit.kind==0u {
   if depth==0u && p.state.w!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,0u);}
   var weight=1.0;if depth>0u && !previous_delta {weight=power_heuristic(previous_pdf,environment_probability()*environment_pdf(ray.direction));}
   let physical=thin_endpoint_physical(throughput,environment_radiance(ray.direction));
   if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
   let sum=thin_radiance_add(radiance,physical.value,weight);if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;break;
  }
  if hit.kind==2u {
   let light=load_light(hit.light);
   if dot(cross(light.p1.xyz,light.p2.xyz),-ray.direction)>0.0 {
    var weight=1.0;if depth>0u && !previous_delta {var endpoint_ray=ray;var endpoint_hit=hit;
     if volume_anchor {endpoint_ray.origin=anchor_position;endpoint_hit.distance=length(ray.origin+ray.direction*hit.distance-anchor_position);}
     weight=power_heuristic(previous_pdf,emissive_pdf(endpoint_hit,endpoint_ray));}
    let physical=thin_endpoint_physical(throughput,light.emission.xyz);if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
    let sum=thin_radiance_add(radiance,physical.value,weight);if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;
   }break;
  }
  var s=surface(hit,ray);let wo=-ray.direction;
  if depth==0u {albedo=vec4<f32>(s.base,1.0);normal=vec4<f32>(s.normal,0.0);}
  if any(s.emission>vec3<f32>(0.0)) {
   var weight=1.0;if depth>0u && !previous_delta {var endpoint_ray=ray;var endpoint_hit=hit;
     if volume_anchor {endpoint_ray.origin=anchor_position;endpoint_hit.distance=length(ray.origin+ray.direction*hit.distance-anchor_position);}
     weight=power_heuristic(previous_pdf,emissive_pdf(endpoint_hit,endpoint_ray));}
   let physical=thin_endpoint_physical(throughput,s.emission);if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
   let sum=thin_radiance_add(radiance,physical.value,weight);if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;
  }
  let allow_d=diffuse_depth<p.settings.z;let allow_g=glossy_depth<p.settings.w;if !allow_d && !allow_g {break;}
  let instance=load_instance(hit.instance);let material=load_material(instance.header.y);let subsurface=material.flags.z==2u;var glass=material.flags.z!=0u;
  if glass {
   let face=triangles[hit.triangle];let u=clamp(hit.bary.x,0.0,1.0);let v=clamp(hit.bary.y,0.0,1.0-u);
   // Affine reconstruction preserves constant face coordinates. The bounds
   // only correct rounded barycentrics of an already accepted intersection.
   let local_point=face.positions[0].xyz+u*(face.positions[1].xyz-face.positions[0].xyz)+v*(face.positions[2].xyz-face.positions[0].xyz);
   s.position=point(instance.world,clamp(local_point,min(face.positions[0].xyz,min(face.positions[1].xyz,face.positions[2].xyz)),max(face.positions[0].xyz,max(face.positions[1].xyz,face.positions[2].xyz))));
  }
  var eta=1.0;var entering=false;var target_index=1.0;var target_sigma=vec3<f32>(0.0);
  var current_index=1.0;var current_sigma=vec3<f32>(0.0);
  if medium_count>0u {current_index=indices[medium_count-1u];current_sigma=sigma[medium_count-1u];}
  if glass {
   if !allow_g {break;}
   let tri=triangles[hit.triangle];let outward=safe_normalize(vector(instance.normal,cross(tri.positions[1].xyz-tri.positions[0].xyz,tri.positions[2].xyz-tri.positions[0].xyz)));
   entering=solid_qsign(solid_plane_distance(local_ray(ray,instance),tri).denominator)<0;
   if entering {
    target_index=material.specular_color.w;target_sigma=material.coat_tint.xyz;
    for(var j=0u;j<medium_count;j++) {if owners[j]==hit.instance {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}}
   } else {
    if medium_count==0u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
    if owners[medium_count-1u]!=hit.instance {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
    if medium_count>1u {target_index=indices[medium_count-2u];target_sigma=sigma[medium_count-2u];}
   }
   eta=target_index/current_index;
  }
  var randoms=sample_group(key,SAMPLE_BEAUTY,group+1u,p.sampling.x);
  if subsurface && entering {
   // Select the complete reflective or random-walk closure only on entry.
   // Exit is always the owned medium boundary and never pays weight again.
   let weight=material.coat_factors.y;
   let probability=round(weight*16777216.0)/16777216.0;
   glass=randoms.x<probability;
   if glass {throughput*=weight/probability;randoms.x=randoms.x/probability;}
   else {throughput*=(1.0-weight)/(1.0-probability);randoms.x=(randoms.x-probability)/(1.0-probability);}
  }
  // The scattering closure crosses the actual geometric boundary. Interpolated
  // shading normals cannot redefine a participating medium or its interface.
  // The reflective mixture component keeps its ordinary PBR shading normal.
  if subsurface && glass {s.normal=s.geometric;}
  let frame=basis(s.normal);let local_wo=transpose(frame)*wo;let alpha=s.roughness*s.roughness;
  var opaque:BsdfState;if !glass {opaque=prepare_bsdf(s,wo,allow_d,allow_g);}
  var direct:LightSample;
  if !subsurface {direct=sample_light(s.position,sample_group(key,SAMPLE_BEAUTY,group,p.sampling.x));}
  // Subsurface entry/exit uses only closure sampling. This first estimator has
  // no boundary/volume NEE, so its endpoint contribution must not be MIS-dimmed.
  if !subsurface && direct.pdf>0.0 && any(direct.radiance>vec3<f32>(0.0)) {
   var value=vec3<f32>(0.0);var pdf=0.0;var cosine=dot(s.normal,direct.direction);var shadow_sigma=current_sigma;
   if glass {
    let evaluated=solid_eval(alpha,eta,local_wo,transpose(frame)*direct.direction);value=vec3<f32>(evaluated.value);pdf=evaluated.pdf;
    if cosine<0.0 {shadow_sigma=target_sigma;}
    cosine=abs(cosine);
   } else {let evaluated=evaluate_prepared_bsdf(s,opaque,wo,direct.direction,allow_d,allow_g);value=evaluated.value;pdf=evaluated.pdf;}
   if pdf>0.0 && cosine>0.0 {
    let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
    let side=select(-1.0,1.0,dot(s.geometric,direct.direction)>0.0);
    let shadow=point_ray(s.position+side*s.geometric*epsilon,direct.direction,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
    if !shadow_scene(shadow,max(0.0,direct.distance-2.0*epsilon)) {
     var weight=1.0;if direct.delta==0u && depth+1u<p.settings.y {weight=power_heuristic(direct.pdf,pdf);}
     let attenuation=exp(-shadow_sigma*direct.distance);
     let physical=thin_nee_physical(throughput,value,direct.radiance,attenuation,cosine,direct.pdf);
     if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
     let sum=thin_radiance_add(radiance,physical.value,weight);if sum.failure_mask!=0u {return thin_failure_sample(albedo,normal,sum.failure_mask);}radiance=sum.value;
    }
   }
  }
  if depth+1u>=p.settings.y {break;}
  var sampled:BsdfSample;var transmitted=false;
  if glass {
   let candidate=solid_sample(alpha,eta,local_wo,u32(randoms.x*16777216.0),randoms.yz);
   if candidate.fault!=0u {return thin_failure_sample(albedo,normal,candidate.fault);}
   let wi=safe_normalize(frame*candidate.direction);
   if (candidate.transmitted && dot(wi,s.geometric)>=0.0) || (!candidate.transmitted && dot(wi,s.geometric)<=0.0) {break;}
   sampled=BsdfSample(wi,vec3<f32>(candidate.weight),candidate.pdf,candidate.delta,true);transmitted=candidate.transmitted;
  } else {sampled=sample_prepared_bsdf(s,opaque,wo,allow_d,allow_g,randoms.x,randoms.yz);}
  if sampled.pdf<=0.0 {break;}
  if sampled.glossy {glossy_depth++;} else {diffuse_depth++;}
  for(var c=0u;c<3u;c++) {
   let product=thin_bsdf_checked_product(throughput[c],sampled.weight[c]);if product.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}throughput[c]=product.value;
  }
  if glass && transmitted {
   if entering {
    if medium_count==8u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
    owners[medium_count]=hit.instance;indices[medium_count]=target_index;sigma[medium_count]=target_sigma;medium_count++;
   } else {medium_count--;}
  }
  // A matched-index boundary is a straight delta connection, not a new
  // scattering anchor. Preserve both direction and HG PDF through it.
  let preserve_anchor=volume_anchor && glass && transmitted && eta==1.0;
  if preserve_anchor {sampled.direction=anchor_direction;}
  else {volume_anchor=false;previous_pdf=sampled.pdf;previous_delta=sampled.delta || subsurface;}
  if !all(throughput<vec3<f32>(1e25)) || any(throughput<vec3<f32>(0.0)) {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}
  if all(throughput==vec3<f32>(0.0)) {break;}
  if depth+1u>=p.misc.x {
   var eta_scale=1.0;if medium_count>0u {eta_scale=indices[medium_count-1u]*indices[medium_count-1u];}
   let probability=clamp(max(max(throughput.x,throughput.y),throughput.z)*eta_scale,0.05,0.95);
   if sample_1d(key,SAMPLE_BEAUTY,4u*(group+2u),p.sampling.x)>=probability {break;}
   throughput/=probability;
  }
  let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
  let side=select(-1.0,1.0,dot(sampled.direction,s.geometric)>0.0);
  if glass {
   // Preserve the geometric optical segment at sharp adjacent faces. A normal
   // offset can jump past a second boundary near an edge. A straight departing
   // ray cannot reintersect its previous planar primitive, so exclude that
   // primitive rather than skipping a positive world-distance interval.
   ray=point_ray(s.position,sampled.direction,sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));
   window=RayInterval(0.0,hit.instance,hit.triangle,0.0);
  } else {
   ray=point_ray(s.position+side*s.geometric*epsilon,sampled.direction,sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));window=ray_interval_none();
  }
 }
 return ThinPathSample(vec4<f32>(radiance,1.0),albedo,normal,0u);
}
// Specialized coated path uses the canonical layer helper. Original opaque integrate stays byte-stable.
fn integrate_coated(initial:Ray,key:SampleKey)->ThinPathSample {
    var ray=initial;var throughput=vec3<f32>(1.0);var radiance=vec3<f32>(0.0);var previous_pdf=0.0;var previous_delta=false;
    var diffuse_depth=0u;var glossy_depth=0u;
    var albedo=vec4<f32>(0.0);var normal=vec4<f32>(0.0);
    for(var depth=0u;depth<p.settings.y;depth++) {
        var maximum=FAR;if depth==0u {maximum=primary_maximum(ray.direction);}
        let hit=trace_scene(ray,maximum,depth>0u);
        if hit.kind==0u {
            // Display background only affects camera visibility; all secondary rays retain HDR lighting.
            if depth==0u && p.state.w!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,0u);}
            var weight=1.0;if depth>0u && !previous_delta {weight=power_heuristic(previous_pdf,environment_probability()*environment_pdf(ray.direction));}
            var visible_direction=ray.direction;
            if depth==0u {visible_direction=grounded_background_direction(ray.origin,ray.direction,p.grounded_dome,p.grounded_center);}
            let physical=thin_endpoint_physical(throughput,environment_radiance(visible_direction));
            if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
            let added=thin_radiance_add(radiance,physical.value,weight);
            if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
            radiance=added.value;break;
        }
        if hit.kind==2u {
            let light=load_light(hit.light);if dot(cross(light.p1.xyz,light.p2.xyz),-ray.direction)>0.0 {
                var weight=1.0;if depth>0u && !previous_delta {weight=power_heuristic(previous_pdf,emissive_pdf(hit,ray));}
                let physical=thin_endpoint_physical(throughput,light.emission.xyz);
                if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
                let added=thin_radiance_add(radiance,physical.value,weight);
                if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
                radiance=added.value;
            }break;
        }
        let s=surface(hit,ray);let wo=-ray.direction;
        // Identical accepted primary hit, jitter and alpha domain as beauty; no second trace.
        if depth==0u {
            albedo=vec4<f32>(clamp(s.base,vec3<f32>(0.0),vec3<f32>(1.0)),1.0);
            normal=vec4<f32>(s.normal,0.0);
        }
        if any(s.emission>vec3<f32>(0.0)) {var emission_weight=1.0;if depth>0u && !previous_delta {emission_weight=power_heuristic(previous_pdf,emissive_pdf(hit,ray));}let physical=thin_endpoint_physical(throughput,s.emission);
            if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
            let added=thin_radiance_add(radiance,physical.value,emission_weight);
            if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
            radiance=added.value;}
        let allow_diffuse=diffuse_depth<p.settings.z;let allow_glossy=glossy_depth<p.settings.w;
        if !allow_diffuse && !allow_glossy {break;}
        let material=load_material(load_instance(hit.instance).header.y);
        let bsdf_state=prepare_smooth_coat(s,wo,CoatScalar(material.coat_factors.x,material.coat_factors.y,material.coat_factors.z,material.coat_tint.xyz),allow_diffuse,allow_glossy);
        if bsdf_state.failure_mask!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,THIN_PATH_BSDF);}
        let group=2u+4u*depth;
        let direct=sample_light(s.position,sample_group(key,SAMPLE_BEAUTY,group,p.sampling.x));
        if direct.pdf>0.0 && any(direct.radiance>vec3<f32>(0.0)) {
            let evaluated=evaluate_smooth_coat(s,bsdf_state,wo,direct.direction);
            if evaluated.failure_mask!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,THIN_PATH_BSDF);}
            let b=evaluated.bsdf;
            var direct_cosine=dot(s.normal,direct.direction);
            if bsdf_state.enabled==2u || bsdf_state.enabled==3u {
                var layer=bsdf_state.rough_layer;
                if bsdf_state.enabled==3u {layer=bsdf_state.rough_pbr.coat;}
                let exact=rough_dot(layer.raw_normal,direct.direction);
                let length_i=sqrt(rough_pair_q46_float(rough_pair_norm_q46(direct.direction)));
                direct_cosine=exact.value/(layer.normal_length*length_i);
                if !exact.valid || (exact.sign>0 && (exact.underflow || direct_cosine<=0.0)) {
                    return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);
                }
                direct_cosine=clamp(direct_cosine,0.0,1.0);
            }
            if b.pdf>0.0 && direct_cosine>0.0 {
                let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
                let shadow=point_ray(s.position+s.geometric*epsilon,direct.direction,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
                let blocked=shadow_scene(shadow,max(0.0,direct.distance-2.0*epsilon));
                if !blocked {var weight=1.0;if direct.delta==0u && depth+1u<p.settings.y {weight=power_heuristic(direct.pdf,b.pdf);}let physical=thin_nee_physical(throughput,b.value,direct.radiance,vec3<f32>(1.0),direct_cosine,direct.pdf);
                    if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
                    let added=thin_radiance_add(radiance,physical.value,weight);
                    if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
                    radiance=added.value;}
            }
        }
        if depth+1u>=p.settings.y {break;}
        let bsdf_sample=sample_group(key,SAMPLE_BEAUTY,group+1u,p.sampling.x);
        let lobe=bsdf_sample.x;let u=bsdf_sample.yz;
        let sampled=sample_smooth_coat(s,bsdf_state,wo,u32(lobe*16777216.0),u);
        if sampled.failure_mask!=0u {return ThinPathSample(vec4<f32>(0.0),albedo,normal,THIN_PATH_BSDF);}
        let b=sampled.sample;let wi=b.direction;
        if b.pdf<=0.0 {break;}
        if b.glossy {glossy_depth++;} else {diffuse_depth++;}
        for(var c=0u;c<3u;c++) {
            let product=thin_bsdf_checked_product(throughput[c],b.weight[c]);
            if product.fault_mask!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_NUMERIC);}
            throughput[c]=product.value;
        }
        previous_pdf=b.pdf;previous_delta=b.delta;
        if !all(throughput<vec3<f32>(1e25)) || !all(throughput>=vec3<f32>(0.0)) {return ThinPathSample(vec4<f32>(0.0),albedo,normal,THIN_PATH_NUMERIC);}
        // The first profile keeps RR inactive until this bounded path ends.
        if all(throughput==vec3<f32>(0.0)) {break;}
        let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
        ray=point_ray(s.position+s.geometric*epsilon,safe_normalize(wi),sample_seed(key,SAMPLE_CONTINUATION_ALPHA,depth));
    }
    return ThinPathSample(vec4<f32>(radiance,1.0),albedo,normal,0u);
}
