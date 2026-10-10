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
