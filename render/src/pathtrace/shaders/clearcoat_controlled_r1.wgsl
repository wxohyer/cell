// Controlled first rough Recipe only; owner-derived source/configuration.
fn rough_coat_poly_cs(count:u32)->vec2<f32> {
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
fn controlled_r1_schlick(eta:f32,c:f32)->f32 {let ratio=(eta-1.0)/(eta+1.0);let f0=ratio*ratio;let y=1.0-clamp(c,0.0,1.0);let y2=y*y;return f0+(1.0-f0)*(y2*y2*y);}
// Controlled Recipe exact-normal alpha1 VNDF equivalent map; no resampling.
struct NormalR1Direction {wi:vec3<f32>,failure:u32,counts:vec2<u32>}
fn normal_r1_direction(u:vec2<f32>)->NormalR1Direction {
 var out:NormalR1Direction;out.failure=COAT_CAP;
 let raw=bitcast<vec2<u32>>(u);var counts:vec2<u32>;
 for(var i=0u;i<2u;i++) {
  let mag=raw[i]&0x7fffffffu;if mag==0u {counts[i]=0u;continue;}
  let exponent=(mag>>23u)&255u;
  if (raw[i]&0x80000000u)!=0u || exponent<103u || exponent>126u {return out;}
  let shift=126u-exponent;let mantissa=(mag&0x7fffffu)|0x800000u;
  if (mantissa&((1u<<shift)-1u))!=0u {return out;}
  counts[i]=mantissa>>shift;
 }
 let az=1.0-2.0*u.x;
 let radius=2.0*sqrt(u.x*(1.0-u.x));
 let cs=rough_coat_poly_cs(counts.y);
 return NormalR1Direction(vec3<f32>(radius*cs,az),0u,counts);
}
// ControlledRecipe only. Factory must freeze the restricted geometry/profile.
fn private_r1_axis(v:vec3<f32>,positive:bool)->bool {
 let x=bitcast<u32>(v.x)&0x7fffffffu;let y=bitcast<u32>(v.y)&0x7fffffffu;
 return x==0u && y==0u && bitcast<u32>(v.z)==select(0xbf800000u,0x3f800000u,positive);
}
// Exact axis frames only. The +Z branch retains the original local graph.
fn private_r1_axis_id(v:vec3<f32>)->u32 {
 if private_r1_axis(v,true) {return 0u;}
 if private_r1_axis(v,false) {return 1u;}
 if private_r1_axis(v.yzx,true) {return 2u;}
 if private_r1_axis(v.zxy,true) {return 3u;}
 if private_r1_axis(v.yzx,false) {return 4u;}
 if private_r1_axis(v.zxy,false) {return 5u;}
 return 6u;
}
fn private_r1_to_local(v:vec3<f32>,axis:u32)->vec3<f32> {
 if axis==0u {return v;}
 if axis==1u {return vec3<f32>(v.x,-v.y,-v.z);}
 if axis==2u {return vec3<f32>(-v.z,v.y,v.x);}
 if axis==3u {return vec3<f32>(v.x,-v.z,v.y);}
 if axis==4u {return vec3<f32>(v.z,v.y,-v.x);}
 return vec3<f32>(v.x,v.z,-v.y);
}
fn private_r1_from_local(v:vec3<f32>,axis:u32)->vec3<f32> {
 if axis==0u {return v;}
 if axis==1u {return vec3<f32>(v.x,-v.y,-v.z);}
 if axis==2u {return vec3<f32>(v.z,v.y,-v.x);}
 if axis==3u {return vec3<f32>(v.x,v.z,-v.y);}
 if axis==4u {return vec3<f32>(-v.z,v.y,v.x);}
 return vec3<f32>(v.x,-v.z,v.y);
}
fn private_r1_direction_ok(wi:vec3<f32>)->bool {
 let raw=vec3<u32>(bitcast<u32>(wi.x),bitcast<u32>(wi.y),bitcast<u32>(wi.z));
 if any((raw&vec3<u32>(0x7f800000u))==vec3<u32>(0x7f800000u)) || any(abs(wi)>vec3<f32>(1.0+1.0/262144.0)) {return false;}
 let length2=dot(wi,wi);return thin_finite(length2) && abs(length2-1.0)<=1.0/262144.0;
}
fn private_r1_eval(wi:vec3<f32>,eta:f32)->Bsdf {
 // Exact normal outgoing, same +Z physical frame. Stable alpha1 D/R.
 if wi.z<=0.0 {return Bsdf(vec3<f32>(0.0),0.0);}
 let cosine=sqrt(0.5*(1.0+wi.z));
 let F=controlled_r1_schlick(eta,cosine);
 return Bsdf(vec3<f32>(F/(2.0*PI*(1.0+wi.z))),1.0/(4.0*PI));
}
fn private_r1_integrate(ray:Ray,key:SampleKey)->ThinPathSample {
if (p.settings.y!=1u && p.settings.y!=2u) || p.settings.w<1u || p.misc.x<=2u
  || p.state.z!=0u || p.catcher.y!=0.0 {return ThinPathSample(vec4<f32>(0.0),vec4<f32>(0.0),vec4<f32>(0.0),THIN_PATH_BSDF);}
 let hit=trace_scene(ray,primary_maximum(ray.direction),false);
 if hit.kind!=1u {return ThinPathSample(vec4<f32>(0.0),vec4<f32>(0.0),vec4<f32>(0.0),THIN_PATH_BSDF);}
 let s=surface(hit,ray);
 let normal=vec4<f32>(s.normal,0.0);let albedo=vec4<f32>(0.0,0.0,0.0,1.0);
 let axis=private_r1_axis_id(s.normal);
 if axis==6u || private_r1_axis_id(-ray.direction)!=axis
  || private_r1_axis_id(s.geometric)!=axis {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
let material=load_material(load_instance(hit.instance).header.y);
 if any(material.coat_factors!=vec4<f32>(1.0,1.0,1.5,0.0)) || any(material.coat_tint!=vec4<f32>(0.0)) {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
 let eta=material.coat_factors.z;
 var radiance=vec3<f32>(0.0);
 let direct=sample_light(s.position,sample_group(key,SAMPLE_BEAUTY,2u,p.sampling.x));
 if direct.pdf>0.0 && any(direct.radiance>vec3<f32>(0.0)) {
if !private_r1_direction_ok(direct.direction) {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
  let local_direct=private_r1_to_local(direct.direction,axis);
  let b=private_r1_eval(local_direct,eta);
  if b.pdf>0.0 {
   let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
   let shadow=shadow_connection(s.position+s.geometric*epsilon,direct,sample_seed(key,SAMPLE_SHADOW_ALPHA,0u));
   if !shadow.valid {return thin_failure_sample(albedo,normal,THIN_PATH_INPUT);}
   if !shadow_scene(shadow.ray,shadow.maximum) {
    var mis=1.0;if direct.delta==0u && p.settings.y>1u {mis=power_heuristic(direct.pdf,b.pdf);}
    let physical=thin_nee_physical(vec3<f32>(1.0),b.value,direct.radiance,vec3<f32>(1.0),local_direct.z,direct.pdf);
    if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
    let added=thin_radiance_add(radiance,physical.value,mis);
    if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
    radiance=added.value;
   }
  }
 }
 if p.settings.y>1u {
  let u=sample_group(key,SAMPLE_BEAUTY,3u,p.sampling.x).yz;
  let generated=normal_r1_direction(u);
  if generated.failure!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
let local_wi=generated.wi;
let wi=private_r1_from_local(local_wi,axis);
  if !private_r1_direction_ok(wi) {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
  // Exact dyadic sign preserves the original half-domain null mass.
  if local_wi.z>0.0 {
   let b=private_r1_eval(local_wi,eta);
   let epsilon=max(p.environment.w,max(max(abs(s.position.x),abs(s.position.y)),abs(s.position.z))*2e-6);
   let continuation=point_ray(s.position+s.geometric*epsilon,wi,sample_seed(key,SAMPLE_CONTINUATION_ALPHA,0u));
   let next=trace_scene(continuation,FAR,true);
   if next.kind!=0u {return thin_failure_sample(albedo,normal,THIN_PATH_BSDF);}
   let throughput=b.value*(local_wi.z/b.pdf);
   let physical=thin_endpoint_physical(throughput,environment_radiance(wi));
   if physical.failure_mask!=0u {return thin_failure_sample(albedo,normal,physical.failure_mask);}
   let mis=power_heuristic(b.pdf,environment_probability()*environment_pdf(wi));
   let added=thin_radiance_add(radiance,physical.value,mis);
   if added.failure_mask!=0u {return thin_failure_sample(albedo,normal,added.failure_mask);}
   radiance=added.value;
  }
 }
 return ThinPathSample(vec4<f32>(radiance,1.0),albedo,normal,0u);
}
// Controlled runtime Recipe entry. Host resource-read permission remains with the Host.
@compute @workgroup_size(64)
fn controlled_r1_trace_main(@builtin(global_invocation_id) id:vec3<u32>) {
 solid_lane_index=id.x%64u;
 if id.x>=p.image.w {return;}
 let index=p.image.z+id.x;if index>=p.image.x*p.image.y {return;}
 // 与普通入口共用页内存储下标，采样仍使用全局 index。
 let local_index=index-(p.sampling.w>>1u);
 var pixel=pixels[local_index];
 if pixel.count.y!=p.state.x {pixel=Pixel(vec4<f32>(0.0),vec4<u32>(0u,p.state.x,0u,0u),vec4<f32>(0.0),vec4<f32>(0.0),vec4<f32>(0.0),vec4<f32>(0.0));}
 if pixel.count.x>=16777216u {return;}
 let pixel_xy=vec2<u32>(index%p.image.x,index/p.image.x);
 let key=SampleKey(pixel_xy,pixel.count.x,p.settings.x);
 let jitter=sample_group(key,SAMPLE_BEAUTY,0u,p.sampling.x).xy;
 let screen=(vec2<f32>(pixel_xy)+jitter)/vec2<f32>(p.image.xy)*2.0-vec2<f32>(1.0);
 let ray=primary_ray(screen,sample_seed(key,SAMPLE_PRIMARY_ALPHA,0u));
 let sample=private_r1_integrate(ray,key);
 if sample.failure_mask!=0u {
  pixel.count.w|=sample.failure_mask;pixel.count.z=min(pixel.count.z+1u,255u);
 }else if all(sample.value>=vec4<f32>(0.0)) && all(sample.value<vec4<f32>(1e25)) {
  if pixel_accumulate_radiance(&pixel,sample.value) {
   pixel.albedo+=sample.albedo;pixel.normal+=sample.normal;
  }else {pixel.count.w|=THIN_PATH_NUMERIC;pixel.count.z=min(pixel.count.z+1u,255u);}
 }else {
  pixel.count.w|=THIN_PATH_NUMERIC;pixel.count.z=min(pixel.count.z+1u,255u);
 }
 pixel.count.x++;pixels[local_index]=pixel;
}
