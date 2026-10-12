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
