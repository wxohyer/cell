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
