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
