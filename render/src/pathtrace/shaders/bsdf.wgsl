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
