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
