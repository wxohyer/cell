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
