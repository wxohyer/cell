// Sheen uses a diffuse-bounce budget, like the Cycles microfiber closure.
// Base PBR keeps its own energy model; GGX compensation is never sheen energy.
// Quantize all four families together. Remapping one u24 selector through two
// nested mixtures can drop a positive base lobe smaller than a remapped bin.
fn sheen_probabilities(s:Surface,state:BsdfState,c:vec3<f32>,allow_diffuse:bool)->vec4<f32> {
    let fiber=max(max(s.sheen.x,s.sheen.y),s.sheen.z)*c.z;
    if !allow_diffuse || fiber==0.0 {return vec4<f32>(state.probability,0.0);}
    let weights=vec4<f32>(state.probability*(1.0-fiber),fiber);
    let total=dot(weights,vec4<f32>(1.0));
    if total<=0.0 {return vec4<f32>(0.0);}
    var remaining=16777216u;var bins=vec4<u32>(0u);
    for(var i=0u;i<4u;i++) {
        if weights[i]<=0.0 {continue;}
        var later=0u;
        for(var j=i+1u;j<4u;j++) {if weights[j]>0.0 {later++;}}
        if later==0u {bins[i]=remaining;}
        else {bins[i]=clamp(u32(round((weights[i]/total)*16777216.0)),1u,remaining-later);}
        remaining-=bins[i];
    }
    return vec4<f32>(bins)*(1.0/16777216.0);
}
fn evaluate_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,wi:vec3<f32>,allow_diffuse:bool,allow_glossy:bool)->Bsdf {
    if !CELL_ADVANCED_SURFACE || !any(s.sheen.xyz>vec3<f32>(0.0)) {return evaluate_base_prepared_bsdf(s,state,wo,wi,allow_diffuse,allow_glossy);}
    let mu=dot(s.normal,wo);let ni=dot(s.normal,wi);
    if mu<=0.0 || ni<=0.0 || dot(s.geometric,wi)<=0.0 {return Bsdf(vec3<f32>(0.0),0.0);}
    let c=sheen_coefficients(mu,s.sheen.w);let scale=sheen_base_scale(s.sheen.xyz,c);
    let probability=sheen_probabilities(s,state,c,allow_diffuse);
    // Evaluation accepts these unconditional family probabilities; its physical
    // value is independent of the chosen sampling proposal.
    var base_state=state;base_state.probability=probability.xyz;
    let base=evaluate_base_prepared_bsdf(s,base_state,wo,wi,allow_diffuse,allow_glossy);
    let pdf=sheen_density(transpose(sheen_frame(s.normal,wo))*wi,c);
    var value=base.value*scale;
    if allow_diffuse {value+=s.sheen.xyz*c.z*(pdf/ni);}
    return Bsdf(value,base.pdf+probability.w*pdf);
}
fn sample_prepared_bsdf(s:Surface,state:BsdfState,wo:vec3<f32>,allow_diffuse:bool,allow_glossy:bool,lobe:f32,u:vec2<f32>)->BsdfSample {
    if !CELL_ADVANCED_SURFACE || !any(s.sheen.xyz>vec3<f32>(0.0)) {return sample_base_prepared_bsdf(s,state,wo,allow_diffuse,allow_glossy,lobe,u);}
    let c=sheen_coefficients(dot(s.normal,wo),s.sheen.w);
    let probability=sheen_probabilities(s,state,c,allow_diffuse);
    if all(probability==vec4<f32>(0.0)) {return BsdfSample(s.normal,vec3<f32>(0.0),0.0,false,false);}
    let base_mass=probability.x+probability.y+probability.z;
    var wi:vec3<f32>;var glossy=false;
    if lobe>=base_mass {wi=sheen_frame(s.normal,wo)*sheen_sample_local(c,u);}
    else {
        // Select the corresponding original base family explicitly. Its
        // direction proposal uses u only; there is no lossy selector remap.
        var base_selector=0.0;
        if lobe>=probability.x+probability.y {base_selector=state.probability.x+state.probability.y;}
        else if lobe>=probability.x {base_selector=state.probability.x;}
        let base=sample_base_prepared_bsdf(s,state,wo,allow_diffuse,allow_glossy,base_selector,u);
        if base.pdf<=0.0 {return base;}
        if base.delta {
            let physical=base.weight*state.probability.x*sheen_base_scale(s.sheen.xyz,c);
            return BsdfSample(base.direction,physical/probability.x,probability.x,true,base.glossy);
        }
        wi=base.direction;glossy=base.glossy;
    }
    let b=evaluate_prepared_bsdf(s,state,wo,wi,allow_diffuse,allow_glossy);
    if b.pdf<=0.0 {return BsdfSample(wi,vec3<f32>(0.0),0.0,false,glossy);}
    return BsdfSample(wi,b.value*(max(dot(s.normal,wi),0.0)/b.pdf),b.pdf,false,glossy);
}
