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
// Keep the named array type identical in Ray storage and helper arguments.
// Metal does not implicitly convert separate generated array wrapper structs.
alias ShadowQPoint=array<vec2<f32>,3>;
struct Ray {
    origin:vec3<f32>, direction:vec3<f32>, alpha_seed:u32,
    origin_x:vec3<f32>, origin_y:vec3<f32>, direction_x:vec3<f32>, direction_y:vec3<f32>, primary:bool,
    shadow_endpoint_light:u32,
    shadow_origin_q:ShadowQPoint, shadow_endpoint_q:ShadowQPoint, shadow_world_distance:f32,
    shadow_forward_rows:array<vec4<f32>,3>, shadow_mirrored:u32
}
var<private> shadow_query_fault:u32;
struct TextureFootprint { dx:vec2<f32>, dy:vec2<f32>, primary:bool, conservative:bool }
fn point_ray(origin:vec3<f32>,direction:vec3<f32>,seed:u32)->Ray {
    let q=ShadowQPoint(vec2<f32>(origin.x,0.0),vec2<f32>(origin.y,0.0),vec2<f32>(origin.z,0.0));
    let forward=array<vec4<f32>,3>(vec4<f32>(1.0,0.0,0.0,0.0),vec4<f32>(0.0,1.0,0.0,0.0),vec4<f32>(0.0,0.0,1.0,0.0));
    return Ray(origin,direction,seed,vec3<f32>(0.0),vec3<f32>(0.0),vec3<f32>(0.0),vec3<f32>(0.0),false,NONE,q,q,0.0,forward,0u);
}
fn shadow_transform_point(rows:array<vec4<f32>,3>,value:ShadowQPoint)->ShadowQPoint {
    var result:ShadowQPoint;
    for(var axis=0u;axis<3u;axis++) {
        var sum=solid_q(rows[axis].w);
        for(var component=0u;component<3u;component++) {
            sum=solid_qadd(sum,solid_qmul(solid_q(rows[axis][component]),value[component]));
        }
        result[axis]=sum;
    }
    return result;
}
fn local_ray(ray:Ray,inst:Instance)->Ray {
    var local=point_ray(point(inst.inverse,ray.origin),vector(inst.inverse,ray.direction),ray.alpha_seed);
    local.shadow_endpoint_light=ray.shadow_endpoint_light;
    if ray.shadow_endpoint_light!=NONE {
        // Packed forward/inverse are not exact mutual inverses. Keep the two
        // visibility endpoints in world coordinates; transform geometry with
        // the same packed forward authority for every queried instance.
        local.shadow_origin_q=ray.shadow_origin_q;
        local.shadow_endpoint_q=ray.shadow_endpoint_q;
        local.shadow_world_distance=ray.shadow_world_distance;
        for(var axis=0u;axis<3u;axis++) {local.shadow_forward_rows[axis]=inst.world[axis];}
        local.shadow_mirrored=inst.header.z;
    }
    if ray.primary {
        local.origin_x=point(inst.inverse,ray.origin_x);local.origin_y=point(inst.inverse,ray.origin_y);
        local.direction_x=vector(inst.inverse,ray.direction_x);local.direction_y=vector(inst.inverse,ray.direction_y);local.primary=true;
    }
    return local;
}
fn plane_bary(t:Triangle,origin:vec3<f32>,direction:vec3<f32>)->vec3<f32> {
    let e1=t.positions[1].xyz-t.positions[0].xyz;let e2=t.positions[2].xyz-t.positions[0].xyz;
    if geometry_scale_risk(max_abs3(e1)) || geometry_scale_risk(max_abs3(e2)) || geometry_scale_risk(max_abs3(direction)) {
        let divisor=geometry_scale(max(max_abs3(e1),max(max_abs3(e2),max(max_abs3(t.positions[0].xyz-origin),max_abs3(direction)))));
        let a=e1/divisor;let b=e2/divisor;let d=direction/divisor;
        let n=safe_normalize(cross(a,b));let denominator=dot(n,d);
        if abs(denominator)<=1e-7*length(d) {return vec3<f32>(0.0);}
        let relative=(origin-t.positions[0].xyz)/divisor;
        let distance=-dot(n,relative)/denominator;
        let delta=relative+distance*d;
        let area=dot(cross(a,b),n);if area<=0.0 {return vec3<f32>(0.0);}
        let bary=vec2<f32>(dot(cross(delta,b),n),dot(cross(a,delta),n))/area;
        if !all(abs(bary)<vec2<f32>(1e25)) {return vec3<f32>(0.0);}
        return vec3<f32>(bary,1.0);
    }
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
// Endpoint metadata changes visibility only. BSDF/phase, radiance and MIS retain
// the proposal evaluated at the original, unoffset shading/volume position.
struct LightSample { direction:vec3<f32>, radiance:vec3<f32>, distance:f32, pdf:f32, delta:u32, endpoint:vec3<f32>, endpoint_light:u32 }
struct ShadowConnection { ray:Ray, maximum:f32, valid:bool }
fn shadow_connection(origin:vec3<f32>,light:LightSample,seed:u32)->ShadowConnection {
    var result=ShadowConnection(point_ray(origin,light.direction,seed),light.distance,true);
    // Environment and directional proposals retain their original direction
    // and infinite range, without reconstructing a distant surrogate endpoint.
    if light.endpoint_light==NONE {return result;}
    result.valid=false;
    // Scalar bitcasts also cover Metal's packed_float3 struct members; a vec3
    // bitcast can lower to an invalid packed_float3 -> uint3 as_type conversion.
    if light.endpoint_light>=p.misc.z
        || (bitcast<u32>(origin.x)&0x7f800000u)==0x7f800000u
        || (bitcast<u32>(origin.y)&0x7f800000u)==0x7f800000u
        || (bitcast<u32>(origin.z)&0x7f800000u)==0x7f800000u
        || (bitcast<u32>(light.endpoint.x)&0x7f800000u)==0x7f800000u
        || (bitcast<u32>(light.endpoint.y)&0x7f800000u)==0x7f800000u
        || (bitcast<u32>(light.endpoint.z)&0x7f800000u)==0x7f800000u {return result;}
    let delta=light.endpoint-origin;let distance=length(delta);
    if !(distance>0.0 && distance<3.4028234663852886e38) {return result;}
    let direction=delta/distance;
    if (bitcast<u32>(direction.x)&0x7f800000u)==0x7f800000u
        || (bitcast<u32>(direction.y)&0x7f800000u)==0x7f800000u
        || (bitcast<u32>(direction.z)&0x7f800000u)==0x7f800000u {return result;}
    result.ray=point_ray(origin,direction,seed);
    result.ray.shadow_endpoint_light=light.endpoint_light;
    result.ray.shadow_endpoint_q=ShadowQPoint(solid_q(light.endpoint.x),solid_q(light.endpoint.y),solid_q(light.endpoint.z));
    result.ray.shadow_world_distance=distance;
    result.maximum=distance;result.valid=true;return result;
}
// A planar selected primitive has only its sampled endpoint on this finite
// segment. Exclude that exact primitive, never the emitter's whole instance or
// a distance band that could hide another surface immediately before the light.
fn shadow_endpoint_triangle(ray:Ray,triangle_index:u32,instance_index:u32)->bool {
    if ray.shadow_endpoint_light==NONE {return false;}
    let light=load_light(ray.shadow_endpoint_light);
    return light.header.x==4u && light.header.y==instance_index && light.header.z==triangle_index;
}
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
// Ordinary geometry keeps its original arithmetic. Exceptional local scales
// are divided by a positive power of two before products can lose their range.
fn max_abs3(v:vec3<f32>)->f32 {return max(max(abs(v.x),abs(v.y)),abs(v.z));}
fn geometry_scale_risk(scale:f32)->bool {return scale>0.0 && (scale<0.00000095367431640625 || scale>1048576.0);}
fn geometry_scale(scale:f32)->f32 {
    return bitcast<f32>(max(bitcast<u32>(scale)&0x7f800000u,0x00800000u));
}
fn geometric_normal(inst:Instance,e1:vec3<f32>,e2:vec3<f32>)->vec3<f32> {
    let a=max_abs3(e1);let b=max_abs3(e2);
    let matrix_scale=max(max_abs3(inst.normal[0].xyz),max(max_abs3(inst.normal[1].xyz),max_abs3(inst.normal[2].xyz)));
    if !geometry_scale_risk(a) && !geometry_scale_risk(b) && !geometry_scale_risk(matrix_scale) {
        return safe_normalize(vector(inst.normal,cross(e1,e2)));
    }
    if a==0.0 || b==0.0 || matrix_scale==0.0 {return vec3<f32>(0.0);}
    let local=safe_normalize(cross(e1/geometry_scale(a),e2/geometry_scale(b)));
    let divisor=geometry_scale(matrix_scale);
    let transformed=vec3<f32>(dot(inst.normal[0].xyz/divisor,local),dot(inst.normal[1].xyz/divisor,local),dot(inst.normal[2].xyz/divisor,local));
    return safe_normalize(transformed);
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
    if ray.shadow_endpoint_light!=NONE {return shadow_segment_box_near(ray,node,maximum);}
    if CELL_SOLID_TRANSPORT {return solid_box_near(ray,node,maximum);}
    var near=0.0; var far=maximum;
    for(var axis=0u;axis<3u;axis++) {
        let d=ray.direction[axis]; let o=ray.origin[axis];
        if d==0.0 { if o<node.minimum[axis] || o>node.maximum[axis] {return -1.0;} }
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


fn scaled_triangle_hit(e1:vec3<f32>,e2:vec3<f32>,delta:vec3<f32>,direction:vec3<f32>,maximum:f32,double_sided:u32)->vec3<f32> {
    let normal=cross(e1,e2);
    if double_sided==0u && dot(normal,direction)>=0.0 {return vec3<f32>(-1.0);}
    let q=cross(direction,e2);let determinant=dot(e1,q);
    if abs(determinant)<=1e-7*length(normal)*length(direction) {return vec3<f32>(-1.0);}
    let inverse=1.0/determinant;
    let u=dot(delta,q)*inverse;if u<0.0 || u>1.0 {return vec3<f32>(-1.0);}
    let r=cross(delta,e1);let v=dot(direction,r)*inverse;
    if v<0.0 || u+v>1.0 {return vec3<f32>(-1.0);}
    let distance=dot(e2,r)*inverse;
    if distance<=0.0 || distance>=maximum {return vec3<f32>(-1.0);}
    return vec3<f32>(distance,u,v);
}
fn triangle_hit(ray:Ray,triangle_index:u32,maximum:f32,double_sided:u32)->vec3<f32> {
    if ray.shadow_endpoint_light!=NONE {
        // Finite visibility is the open segment between two explicit q points,
        // never the rounded normalized direction multiplied by a float range.
        return solid_triangle_hit(ray,triangle_index,maximum,double_sided,!CELL_SOLID_TRANSPORT);
    }
    if CELL_SOLID_TRANSPORT {return solid_triangle_hit(ray,triangle_index,maximum,double_sided,false);}
    // Opaque traversal never loads normals, tangents, UVs or vertex colors.
    let p0=triangles[triangle_index].positions[0].xyz;
    let e1=triangles[triangle_index].positions[1].xyz-p0;
    let e2=triangles[triangle_index].positions[2].xyz-p0;
    let delta=ray.origin-p0;
    if geometry_scale_risk(max_abs3(e1)) || geometry_scale_risk(max_abs3(e2)) || geometry_scale_risk(max_abs3(ray.direction)) {
        // Scale the entire local coordinate system, including direction, so t
        // remains the original world ray parameter. Cull only after scaling.
        let divisor=geometry_scale(max(max_abs3(e1),max(max_abs3(e2),max(max_abs3(delta),max_abs3(ray.direction)))));
        return scaled_triangle_hit(e1/divisor,e2/divisor,delta/divisor,ray.direction/divisor,maximum,double_sided);
    }
    let normal=cross(e1,e2);
    if double_sided==0u && dot(normal,ray.direction)>=0.0 {return vec3<f32>(-1.0);}
    let q=cross(ray.direction,e2);let determinant=dot(e1,q);
    // Preserve world t in the unnormalized local ray; use a scale-relative parallel test.
    if abs(determinant)<=1e-7*length(normal)*length(ray.direction) {return vec3<f32>(-1.0);}
    let inverse=1.0/determinant;
    let u=dot(delta,q)*inverse;
    if u<0.0 || u>1.0 {return vec3<f32>(-1.0);}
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
    if shadow_endpoint_triangle(ray,triangle_index,instance_index) {return vec3<f32>(-1.0);}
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
    // Keep this ahead of owner-side zero-distance recovery, which can call the
    // solid primitive directly after accepted_triangle returned a miss.
    if shadow_endpoint_triangle(ray,triangle_index,instance_index) {return vec3<f32>(-1.0);}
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
            let tri=triangles[triangle_index];let entering=solid_qsign(solid_crossing_distance(ray,tri).denominator)<0;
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
fn rectangle_q_cross(a:ShadowQPoint,b:ShadowQPoint)->ShadowQPoint {
    return ShadowQPoint(
        solid_qsub(solid_qmul(a[1],b[2]),solid_qmul(a[2],b[1])),
        solid_qsub(solid_qmul(a[2],b[0]),solid_qmul(a[0],b[2])),
        solid_qsub(solid_qmul(a[0],b[1]),solid_qmul(a[1],b[0])));
}
fn rectangle_q_dot(a:ShadowQPoint,b:ShadowQPoint)->vec2<f32> {
    return solid_qadd(solid_qadd(solid_qmul(a[0],b[0]),solid_qmul(a[1],b[1])),solid_qmul(a[2],b[2]));
}
fn rectangle_scale_exponent(scale:f32)->i32 {
    // geometry_scale returns a positive, normal power of two.
    return i32((bitcast<u32>(scale)>>23u)&255u)-127;
}
fn rectangle_power(exponent:i32)->f32 {
    // Only normal powers are formed; larger combined exponents remain integers.
    return bitcast<f32>(u32(exponent+127)<<23u);
}
fn rectangle_q_bounded_ratio(numerator:vec2<f32>,denominator:vec2<f32>,
    exponent:i32,maximum:f32,open_upper:bool)->vec2<f32> {
    if solid_qsign(numerator)==0 {return solid_q(0.0);}
    // Normalize both q operands before division. Restoring independent column
    // scales as L/U first could overflow even when the final coordinate is <=1.
    let ns=geometry_scale(abs(numerator.x));let ds=geometry_scale(abs(denominator.x));
    let n=numerator/ns;let d=denominator/ds;
    let shift=exponent+rectangle_scale_exponent(ns)-rectangle_scale_exponent(ds);
    let bound_scale=geometry_scale(maximum);
    let relative=shift-rectangle_scale_exponent(bound_scale);
    // Normalized operands lie in [1,2), up to their retained q tails. Beyond
    // these separated exponent bands the ordering is strict without products.
    if relative>=3 {return solid_q(-1.0);}
    if relative>-3 {
        let left=solid_qmul(n,solid_q(rectangle_power(relative)));
        let right=solid_qmul(d,solid_q(maximum/bound_scale));
        let order=solid_qsign(solid_qsub(left,right));
        if order>0 || (open_upper && order==0) {return solid_q(-1.0);}
    }
    let quotient=solid_qdiv(n,d);
    if !shadow_q_finite(quotient) {shadow_query_fault|=16u;return solid_q(-1.0);}
    // The bound comparison is complete before the result is rounded to f32.
    // Underflow of a face coordinate may round it to zero, never admit a point
    // outside the closed face. A nonrepresentable positive t is diagnosed below.
    if shift < -149 {return solid_q(0.0);}
    var result:vec2<f32>;
    if shift < -126 {
        result=solid_qmul(solid_qmul(quotient,solid_q(rectangle_power(shift+126))),solid_q(rectangle_power(-126)));
    } else {
        result=solid_qmul(quotient,solid_q(rectangle_power(shift)));
    }
    if !shadow_q_finite(result) {shadow_query_fault|=16u;return solid_q(-1.0);}
    return result;
}
fn rectangle_hit(ray:Ray,light:Light,maximum:f32)->vec3<f32> {
    if ray.shadow_endpoint_light!=NONE {return shadow_segment_rectangle_hit(ray,light,maximum);}
    // Solve the actual ray against corner + a*u + b*v. The Gram determinant
    // squares a narrow parallelogram's area and can cancel to zero in f32.
    // q triple products retain the edge signs without a geometric epsilon.
    // Each column owns its scale: a distant unit light must not shrink u/v/d
    // until their triple product underflows. No FAR endpoint is constructed.
    let us=geometry_scale(max_abs3(light.p1.xyz));let vs=geometry_scale(max_abs3(light.p2.xyz));
    let ds=geometry_scale(max_abs3(ray.direction));
    let u=shadow_q_point(light.p1.xyz/us);let v=shadow_q_point(light.p2.xyz/vs);
    let direction=shadow_q_point(ray.direction/ds);
    // Subtract positions in a range-safe domain, then independently normalize
    // the delta. Its net power may exceed f32; retain that power as an integer.
    let ps=geometry_scale(max(max_abs3(ray.origin),max_abs3(light.p0.xyz)));
    let offset=shadow_q_difference(shadow_q_point(ray.origin/ps),shadow_q_point(light.p0.xyz/ps));
    let ls=geometry_scale(shadow_q_magnitude(offset));
    let delta=shadow_q_scaled(offset,ls);
    let delta_exponent=rectangle_scale_exponent(ps)+rectangle_scale_exponent(ls);
    let q=rectangle_q_cross(direction,v);let r=rectangle_q_cross(delta,u);
    var determinant=rectangle_q_dot(u,q);
    var a=rectangle_q_dot(delta,q);var b=rectangle_q_dot(direction,r);
    var numerator=rectangle_q_dot(v,r);
    if !shadow_q_finite(determinant) || !shadow_q_finite(a) || !shadow_q_finite(b) || !shadow_q_finite(numerator) {
        shadow_query_fault|=16u;return vec3<f32>(-1.0);
    }
    let sign=solid_qsign(determinant);
    if sign==0 {return vec3<f32>(-1.0);}
    // Geometry blocks from either side; the integrator separately applies the
    // original cross(u,v) emission sidedness.
    if sign<0 {determinant=-determinant;a=-a;b=-b;numerator=-numerator;}
    if solid_qsign(a)<0 || solid_qsign(b)<0 || solid_qsign(numerator)<=0 || maximum<=0.0 {return vec3<f32>(-1.0);}
    let face_a=rectangle_q_bounded_ratio(a,determinant,delta_exponent-rectangle_scale_exponent(us),1.0,false);
    if face_a.x<0.0 {return vec3<f32>(-1.0);}
    let face_b=rectangle_q_bounded_ratio(b,determinant,delta_exponent-rectangle_scale_exponent(vs),1.0,false);
    if face_b.x<0.0 {return vec3<f32>(-1.0);}
    let distance=rectangle_q_bounded_ratio(numerator,determinant,delta_exponent-rectangle_scale_exponent(ds),maximum,true);
    if distance.x<0.0 {return vec3<f32>(-1.0);}
    if distance.x==0.0 {shadow_query_fault|=16u;return vec3<f32>(-1.0);}
    return vec3<f32>(distance.x,face_a.x,face_b.x);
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
            if i==ray.shadow_endpoint_light {continue;}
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
        if i==ray.shadow_endpoint_light {continue;}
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
    let ng=geometric_normal(inst,triangle.positions[1].xyz-triangle.positions[0].xyz,triangle.positions[2].xyz-triangle.positions[0].xyz);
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
    return LightSample(direction,environment_radiance(direction),FAR,environment_probability()*environment_pixel_pdf(index),0u,vec3<f32>(0.0),NONE);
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
    if light.header.x==1u {return LightSample(-safe_normalize(light.p1.xyz),light.emission.xyz,FAR,choose_pdf,1u,vec3<f32>(0.0),NONE);}
    if light.header.x==0u || light.header.x==2u {
        let delta=light.p0.xyz-position;let distance=length(delta);let direction=delta/max(distance,1e-20);var attenuation=1.0/max(distance*distance,1e-20);
        if light.p0.w>0.0 {attenuation*=clamp(1.0-pow(distance/light.p0.w,4.0),0.0,1.0);}
        // Preparation rejects lost nonzero penumbras; only an explicitly equal
        // raw angle pair has width zero and retains the hard-cone branch.
        if light.header.x==2u {let cos_theta=dot(-direction,safe_normalize(light.p1.xyz));let width=light.p1.w-light.p2.w;var cone=select(0.0,1.0,cos_theta>=light.p2.w);if width>0.0 {cone=clamp((cos_theta-light.p2.w)/width,0.0,1.0);}attenuation*=cone*cone;}
        return LightSample(direction,light.emission.xyz*attenuation,distance,choose_pdf,1u,light.p0.xyz,index);
    }
    var light_position:vec3<f32>;var emission=light.emission.xyz;var normal:vec3<f32>;var double_sided=false;
    if light.header.x==3u {light_position=light.p0.xyz+light.p1.xyz*u.z+light.p2.xyz*u.w;normal=safe_normalize(cross(light.p1.xyz,light.p2.xyz));}
    else {
        let root=sqrt(u.z);let bary=vec2<f32>(1.0-root,u.w*root);
        light_position=light.p0.xyz*(1.0-bary.x-bary.y)+light.p1.xyz*bary.x+light.p2.xyz*bary.y;
        let tri=triangles[light.header.z];let inst=load_instance(light.header.y);let m=load_material(inst.header.y);
        normal=geometric_normal(inst,tri.positions[1].xyz-tri.positions[0].xyz,tri.positions[2].xyz-tri.positions[0].xyz);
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
    if cosine<=0.0 {return LightSample(direction,vec3<f32>(0.0),distance,0.0,0u,light_position,index);}
    return LightSample(direction,emission,distance,choose_pdf*distance*distance/max(light.emission.w*cosine,1e-20),0u,light_position,index);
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
            else {let tri=triangles[hit.triangle];let inst=load_instance(hit.instance);normal=geometric_normal(inst,tri.positions[1].xyz-tri.positions[0].xyz,tri.positions[2].xyz-tri.positions[0].xyz);double_sided=load_material(inst.header.y).flags.x!=0u;}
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
                    let shadow=shadow_connection(s.position+s.geometric*epsilon,direct,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
                    // A negative finite sample is rejected by trace_main's
                    // existing invalid-sample accounting, never treated clear.
                    if !shadow.valid {return PathSample(vec4<f32>(-1.0),albedo,normal);}
                    let blocked=shadow_scene(shadow.ray,shadow.maximum);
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
                let connection_ray=shadow_connection(s.position+s.geometric*epsilon,direct,sample_seed(key,SAMPLE_SHADOW_ALPHA,depth));
                if !connection_ray.valid {return thin_failure_sample(albedo,normal,THIN_PATH_INPUT);}
                let shadow=thin_optical_shadow(connection_ray.ray,connection_ray.maximum,depth,p.settings.y);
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
    let shadow=shadow_connection(position+vec3<f32>(0.0,epsilon,0.0),direct,sample_seed(key,SAMPLE_RECEIVER_SHADOW,0u));
    if !shadow.valid {return vec4<f32>(0.0,0.0,0.0,1.0);}
    result.x=weight;
    if shadow_scene(shadow.ray,shadow.maximum) {result.y=weight;}
    if shadow_query_fault!=0u {return vec4<f32>(0.0,0.0,0.0,1.0);}
    return result;
}
// Float guides are accumulated only with valid beauty samples. Normal sums retain
// length lost to subpixel mixing; do not re-normalize the pixel mean.
@compute @workgroup_size(64) fn trace_main(@builtin(global_invocation_id) id:vec3<u32>) {
    solid_lane_index=id.x%64u;
    shadow_query_fault=0u;

    if id.x>=p.image.w {return;}let index=p.image.z+id.x;if index>=p.image.x*p.image.y {return;}
    // 低位保留原 thin 标志；全局编号仍用于相机和随机序列，只转换存储下标。
    let local_index=index-(p.sampling.w>>1u);
    var pixel=pixels[local_index];if pixel.count.y!=p.state.x {pixel=Pixel(vec4<f32>(0.0),vec4<u32>(0u,p.state.x,0u,0u),vec4<f32>(0.0),vec4<f32>(0.0),vec4<f32>(0.0),vec4<f32>(0.0));}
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
    failure_mask|=shadow_query_fault;
    if failure_mask!=0u {
        pixel.count.w|=failure_mask;pixel.count.z=min(pixel.count.z+1u,255u);
    }else if all(value>=vec4<f32>(0.0)) && all(value<vec4<f32>(1e25))
        && all(albedo>=vec4<f32>(0.0)) && all(albedo<=vec4<f32>(1.0))
        && all(abs(normal.xyz)<=vec3<f32>(1.000001)) {
        if pixel_accumulate_radiance(&pixel,value) {
        pixel.albedo+=albedo;pixel.normal+=normal;
        if p.state.z==0u && value.w==0.0 && p.catcher.y!=0.0 {
            let receiver=receiver_statistics(ray,key);
            pixel.catcher+=vec4<f32>(receiver.xyz,0.0);
            if receiver.w!=0.0 {
                pixel.count.z=min(pixel.count.z+1u,255u);
                pixel.count.w|=shadow_query_fault;
            }
        }
        }else{
            pixel.count.z=min(pixel.count.z+1u,255u);
            if CELL_THIN_TRANSPORT {pixel.count.w|=THIN_PATH_NUMERIC;}
        }
    }else{
        pixel.count.z=min(pixel.count.z+1u,255u);
        if CELL_THIN_TRANSPORT {pixel.count.w|=THIN_PATH_NUMERIC;}
    }
    pixel.count.x++;pixels[local_index]=pixel;
}
