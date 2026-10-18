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

// A straight connection is exact only across equal-index, non-scattering
// boundaries. It samples no approximate refracted or Fresnel shadow path.
// The current path's remaining boundary/glossy budgets bound this traversal.
struct SubsurfaceConnection { attenuation:vec3<f32>, fault:u32 }
fn subsurface_connection(position:vec3<f32>,light:LightSample,
 count:u32,owner_input:array<u32,8>,index_input:array<f32,8>,sigma_input:array<vec3<f32>,8>,boundary_budget:u32,
 seed:u32)->SubsurfaceConnection {
 var owners=owner_input;var indices=index_input;var extinction=sigma_input;var medium_count=count;
 let initial=shadow_connection(position,light,seed);
 if !initial.valid {return SubsurfaceConnection(vec3<f32>(0.0),THIN_PATH_INPUT);}
 var ray=initial.ray;var remaining=initial.maximum;var attenuation=vec3<f32>(1.0);
 var window=RayInterval(0.0,owners[medium_count-1u],NONE,0.0);var boundaries=0u;
 for(var step=0u;step<33u;step++) {
  solid_origin_inside=false;
  for(var j=0u;j<medium_count;j++) {if owners[j]==window.excluded_instance {solid_origin_inside=true;}}
  let hit=trace_scene_interval(ray,remaining,true,window);
  // Diagnose a missing closed boundary before Beer underflows to zero.
  if hit.kind==0u && light.distance==FAR && medium_count>0u {return SubsurfaceConnection(vec3<f32>(0.0),THIN_PATH_BSDF);}
  let travelled=select(hit.distance,remaining,hit.kind==0u);
  if medium_count>0u {attenuation*=exp(-extinction[medium_count-1u]*travelled);}
  if all(attenuation==vec3<f32>(0.0)) {return SubsurfaceConnection(attenuation,0u);}
  if hit.kind==0u {return SubsurfaceConnection(attenuation,0u);}
  if hit.kind!=1u || boundaries>=boundary_budget {return SubsurfaceConnection(vec3<f32>(0.0),0u);}
  let instance=load_instance(hit.instance);let material=load_material(instance.header.y);
  if material.flags.z==0u {return SubsurfaceConnection(vec3<f32>(0.0),0u);}
  let face=triangles[hit.triangle];
  let entering=solid_qsign(solid_crossing_distance(local_ray(ray,instance),face).denominator)<0;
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
  boundaries++;
  if light.endpoint_light!=NONE {
   // Boundary reconstruction may round off the original line. Reconnect to
   // the same proposal endpoint; never aim along a stale direction or shorten
   // the segment by an epsilon band. Beer still uses each travelled segment
   // once, while phase/proposal/MIS retain the original LightSample above.
   let next=shadow_connection(boundary,light,seed);
   if !next.valid {return SubsurfaceConnection(vec3<f32>(0.0),THIN_PATH_INPUT);}
   ray=next.ray;remaining=next.maximum;
  } else {
   remaining=max(0.0,remaining-hit.distance);
   ray=point_ray(boundary,light.direction,seed);
  }
  // Both branches start at the reconstructed boundary. Its excluded event is
  // t=0 in the new world-parameter ray, independent of the changed direction.
  window=RayInterval(0.0,hit.instance,hit.triangle,0.0);
 }
 return SubsurfaceConnection(vec3<f32>(0.0),0u);
}
