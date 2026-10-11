// Zeltner/Burley/Chiang 2022 volume LTC. Same 32x32 coefficients and bilinear
// coordinates as Cycles. This fitted BRDF is only approximately reciprocal.
fn sheen_coefficients(mu:f32,roughness:f32)->vec3<f32> {
    let q=vec2<f32>(clamp(mu,0.0,1.0),clamp(roughness,0.001,1.0))*31.0;
    let ij=min(vec2<u32>(q),vec2<u32>(30u));let f=q-vec2<f32>(ij);
    let i=ij.y*32u+ij.x;
    let coefficients=mix(mix(SHEEN_LTC_TABLE[i],SHEEN_LTC_TABLE[i+1u],f.x),
                         mix(SHEEN_LTC_TABLE[i+32u],SHEEN_LTC_TABLE[i+33u],f.x),f.y);
    // The measured fit has a zero-response corner. Do not divide by its zero
    // transform; this is the same closure validity predicate as Cycles.
    if coefficients.x<1e-5 || coefficients.z<1e-5 {return vec3<f32>(1.0,0.0,0.0);}
    return coefficients;
}
fn sheen_frame(n:vec3<f32>,v:vec3<f32>)->mat3x3<f32> {
    var t=v-n*dot(n,v);
    if dot(t,t)<1e-12 {
        var helper=vec3<f32>(0.0,0.0,1.0);
        if abs(n.z)>0.999 {helper=vec3<f32>(0.0,1.0,0.0);}
        t=cross(helper,n);
    }
    t=normalize(t);return mat3x3<f32>(t,cross(n,t),n);
}
// Solid-angle density, which already contains the incoming cosine.
fn sheen_density(local:vec3<f32>,coefficients:vec3<f32>)->f32 {
    if local.z<=0.0 || coefficients.z==0.0 {return 0.0;}
    let v=vec3<f32>(coefficients.x*local.x+coefficients.y*local.z,coefficients.x*local.y,local.z);
    let square=dot(v,v);let ratio=coefficients.x/square;
    return (1.0/3.141592653589793)*local.z*ratio*ratio;
}
fn sheen_sample_local(coefficients:vec3<f32>,u:vec2<f32>)->vec3<f32> {
    let radius=sqrt(u.x);let phi=6.283185307179586*u.y;
    let z=sqrt(max(0.0,1.0-u.x));
    return normalize(vec3<f32>(radius*cos(phi)-coefficients.y*z,radius*sin(phi),coefficients.x*z));
}
fn sheen_base_scale(color:vec3<f32>,coefficients:vec3<f32>)->f32 {
    return 1.0-max(max(color.x,color.y),color.z)*coefficients.z;
}
