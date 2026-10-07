// Plain f, solid-angle mixture PDF, and a separate discrete mirror event.
// GGX uses uncorrelated Smith G1(wo)*G1(wi), matching the generated albedo LUT.
// Compensation is a reciprocal Kulla/Conty-style separable lobe, not a
// microsurface random walk. Its colored Fresnel factor is a geometric series.
struct BsdfState {
    f0:vec3<f32>, ms:vec3<f32>, diffuse:vec3<f32>,
    outgoing:vec4<f32>, average:vec4<f32>, probability:vec3<f32>, is_delta:bool
}
struct BsdfSample { direction:vec3<f32>, weight:vec3<f32>, pdf:f32, delta:bool, glossy:bool }
fn schlick_complement(mu:f32)->f32 {
    let x=clamp(mu,0.0,1.0);
    // 1-(1-x)^5 in a form that retains small positive grazing residuals.
    return clamp(x*(5.0+x*(-10.0+x*(10.0+x*(-5.0+x)))),0.0,1.0);
}
fn fresnel(f0:vec3<f32>,cosine:f32)->vec3<f32> {return f0+(vec3<f32>(1.0)-f0)*pow(clamp(1.0-cosine,0.0,1.0),5.0);}
fn ggx_d(noh:f32,alpha:f32)->f32 {
    let a2=alpha*alpha;
    // Equivalent form avoids subtracting near-equal floats near the smooth peak.
    let d=max(1.0-noh*noh,0.0)+a2*noh*noh;
    return a2/(PI*d*d);
}
fn smith_g1(nov:f32,alpha:f32)->f32 {return 2.0*nov/(nov+sqrt(alpha*alpha+(1.0-alpha*alpha)*nov*nov));}
fn smooth_bsdf(s:Surface)->bool {return s.roughness*s.roughness<0.001;}
fn bsdf_energy(roughness:f32,mu:f32)->vec4<f32> {
    let alpha=max(roughness*roughness,0.001);
    let row=clamp(log2(alpha/0.001)*(128.0/9.965784284662087),0.0,128.0);let r=min(u32(row),127u);
    let coordinate=clamp(log2(max(mu,1e-6)/1e-6)*(128.0/19.931568569324174),0.0,128.0);let c=min(u32(coordinate),127u);
    let a=exp2(-19.931568569324174+f32(c)*(19.931568569324174/128.0));
    let b=exp2(-19.931568569324174+f32(c+1u)*(19.931568569324174/128.0));
    let t=clamp((mu-a)/(b-a),0.0,1.0);
    let offset=p.env.w+r*129u+c;
    let directional=mix(mix(bsdf_table_texel(offset).xy,bsdf_table_texel(offset+1u).xy,t),
                        mix(bsdf_table_texel(offset+129u).xy,bsdf_table_texel(offset+130u).xy,t),row-f32(r));
    // Hemisphere averages are constant across each cosine row. Interpolating them
    // through mu adds direction-dependent rounding, amplified by the small 1-Eavg
    // denominator near the smooth limit, and breaks BSDF reciprocity.
    let average_offset=p.env.w+r*129u;
    let average_low=bsdf_table_texel(average_offset).zw;
    let average=average_low+(bsdf_table_texel(average_offset+129u).zw-average_low)*(row-f32(r));
    return vec4<f32>(directional,average);
}
fn bsdf_reflectance(f0:vec3<f32>,ms:vec3<f32>,energy:vec2<f32>)->vec3<f32> {
    return clamp(f0*energy.x+(vec3<f32>(1.0)-f0)*energy.y+ms*(1.0-energy.x),vec3<f32>(0.0),vec3<f32>(1.0));
}
fn prepare_bsdf(s:Surface,wo:vec3<f32>,allow_diffuse:bool,allow_glossy:bool)->BsdfState {
    let f0=mix(vec3<f32>(0.04),s.base,s.metallic);
    let is_delta=smooth_bsdf(s);let mu=clamp(dot(s.normal,wo),0.0,1.0);
    var e=bsdf_energy(s.roughness,mu);
    let favg=f0+(vec3<f32>(1.0)-f0)/21.0;
    var ms=favg*favg*e.z/max(vec3<f32>(1.0)-favg*(1.0-e.z),vec3<f32>(1e-8));
    if is_delta {e=vec4<f32>(1.0,pow(1.0-mu,5.0),1.0,1.0/21.0);ms=vec3<f32>(0.0);}
    let reflectance=bsdf_reflectance(f0,ms,e.xy);
    let average=bsdf_reflectance(f0,ms,e.zw);
    let diffuse=s.base*(1.0-s.metallic);
    var weights=vec3<f32>(0.0);
    if allow_glossy {weights.x=luminance(f0*e.x+(vec3<f32>(1.0)-f0)*e.y);weights.y=luminance(ms*(1.0-e.x));}
    if allow_diffuse {
        var remaining=vec3<f32>(1.0)-reflectance;
        if is_delta {remaining=(vec3<f32>(1.0)-f0)*schlick_complement(mu);}
        weights.z=luminance(diffuse*remaining);
    }
    // Sampling probabilities have no physical weighting role. Keep every positive
    // component supported; evaluator and sampler use this same view-dependent PMF.
    let sum=weights.x+weights.y+weights.z;
    if sum>0.0 {
        weights/=sum;
        if is_delta {
            // Smooth has only mirror and diffuse. Encode the threshold on the
            // actual u24 lobe grid and derive the complementary mass from it:
            // p_mirror must not round to one while p_diffuse remains positive.
            if weights.x>0.0 && weights.z>0.0 {
                let bins=clamp(round(weights.x*16777216.0),1.0,16777215.0);
                weights.x=bins*(1.0/16777216.0);weights.z=1.0-weights.x;
            } else if weights.x>0.0 {weights=vec3<f32>(1.0,0.0,0.0);}
            else if weights.z>0.0 {weights=vec3<f32>(0.0,0.0,1.0);}
        }
    }
    return BsdfState(f0,ms,diffuse,e,vec4<f32>(average,0.0),weights,is_delta);
}
fn evaluate_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,wi:vec3<f32>,allow_diffuse:bool,allow_glossy:bool)->Bsdf {
    let nov=dot(s.normal,wo);let nol=dot(s.normal,wi);
    if nov<=0.0 || nol<=0.0 || dot(s.geometric,wi)<=0.0 {return Bsdf(vec3<f32>(0.0),0.0);}
    var incoming=bsdf_energy(s.roughness,nol);
    if state.is_delta {incoming=vec4<f32>(1.0,pow(1.0-nol,5.0),1.0,1.0/21.0);}
    var value=vec3<f32>(0.0);var specular_pdf=0.0;
    if allow_diffuse {
        if state.is_delta {
            // Algebraic smooth limit of the same energy-coupled diffuse lobe.
            // Avoid subtracting two rounded reflectances close to one.
            value+=state.diffuse*(vec3<f32>(1.0)-state.f0)
                * ((21.0/(20.0*PI))*schlick_complement(nov)*schlick_complement(nol));
        } else {
            let to=vec3<f32>(1.0)-bsdf_reflectance(state.f0,state.ms,state.outgoing.xy);
            let ti=vec3<f32>(1.0)-bsdf_reflectance(state.f0,state.ms,incoming.xy);
            let ta=vec3<f32>(1.0)-state.average.xyz;
            value+=state.diffuse*to*ti/(PI*max(ta,vec3<f32>(1e-8)));
        }
    }
    if allow_glossy && !state.is_delta {
        let h=safe_normalize(wo+wi);let noh=max(dot(s.normal,h),0.0);let voh=max(dot(wo,h),0.0);
        let alpha=max(s.roughness*s.roughness,0.001);let d=ggx_d(noh,alpha);let gv=smith_g1(nov,alpha);
        value+=fresnel(state.f0,voh)*d*gv*smith_g1(nol,alpha)/(4.0*nov*nol);
        value+=state.ms*(1.0-state.outgoing.x)*(1.0-incoming.x)/(PI*max(1.0-state.outgoing.z,1e-8));
        specular_pdf=d*gv/(4.0*nov);
    }
    return Bsdf(value,state.probability.x*specular_pdf+(state.probability.y+state.probability.z)*nol/PI);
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
fn sample_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,allow_diffuse:bool,allow_glossy:bool,lobe:f32,u:vec2<f32>)->BsdfSample {
    let frame=basis(s.normal);
    let single=lobe<state.probability.x;
    let glossy=lobe<state.probability.x+state.probability.y;
    var wi:vec3<f32>;
    if single && state.is_delta {
        wi=reflect(-wo,s.normal);
        if dot(s.geometric,wi)<=0.0 {return BsdfSample(wi,vec3<f32>(0.0),0.0,true,true);}
        return BsdfSample(wi,fresnel(state.f0,dot(s.normal,wo))/state.probability.x,state.probability.x,true,true);
    }
    if single {let h=frame*sample_visible_ggx(transpose(frame)*wo,max(s.roughness*s.roughness,0.001),u);wi=reflect(-wo,h);}
    else {let r=sqrt(u.x);let phi=2.0*PI*u.y;wi=frame*vec3<f32>(r*cos(phi),r*sin(phi),sqrt(max(0.0,1.0-u.x)));}
    let b=evaluate_prepared_bsdf(s,state,wo,wi,allow_diffuse,allow_glossy);
    if b.pdf<=0.0 {return BsdfSample(wi,vec3<f32>(0.0),0.0,false,glossy);}
    return BsdfSample(wi,b.value*(max(dot(s.normal,wi),0.0)/b.pdf),b.pdf,false,glossy);
}
