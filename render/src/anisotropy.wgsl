// Scalar anisotropic GGX shared by the path tracer and raster direct lighting.
// Disney/Cycles aspect mapping; area-equivalent alpha remains roughness squared.
fn anisotropic_axes(roughness:f32,strength:f32)->vec2<f32> {
    let aspect=sqrt(1.0-0.9*strength);
    let alpha=roughness*roughness;
    return vec2<f32>(alpha/aspect,alpha*aspect);
}
fn anisotropic_d(h:vec3<f32>,a:vec2<f32>)->f32 {
    let q=vec3<f32>(h.xy/a,h.z);let d=dot(q,q);
    return 1.0/(3.141592653589793*a.x*a.y*d*d);
}
fn anisotropic_g1(v:vec3<f32>,a:vec2<f32>)->f32 {
    let stretched=a*v.xy;
    return 2.0*v.z/(v.z+sqrt(v.z*v.z+dot(stretched,stretched)));
}
// Heitz 2018 visible-normal sampling. Reflections below the surface retain
// their null-event probability; never resample them or renormalize the PDF.
fn anisotropic_visible_normal(v:vec3<f32>,a:vec2<f32>,u:vec2<f32>)->vec3<f32> {
    let vh=normalize(vec3<f32>(a*v.xy,v.z));
    let length2=dot(vh.xy,vh.xy);var t1=vec3<f32>(1.0,0.0,0.0);
    if length2>1e-20 {t1=vec3<f32>(-vh.y,vh.x,0.0)*inverseSqrt(length2);}
    let t2=cross(vh,t1);let r=sqrt(u.x);let phi=6.283185307179586*u.y;
    let x=r*cos(phi);var y=r*sin(phi);let blend=0.5*(1.0+vh.z);
    y=(1.0-blend)*sqrt(max(0.0,1.0-x*x))+blend*y;
    let h=x*t1+y*t2+sqrt(max(0.0,1.0-x*x-y*y))*vh;
    return normalize(vec3<f32>(a*h.xy,max(0.0,h.z)));
}
fn anisotropic_frame(n:vec3<f32>,tangent:vec4<f32>,rotation:f32)->mat3x3<f32> {
    var t=tangent.xyz-n*dot(tangent.xyz,n);
    if dot(t,t)<1e-16 {
        // A deterministic last resort at the projected local-X singularity.
        var axis=vec3<f32>(1.0,0.0,0.0);
        if abs(n.x)>0.9 {axis=vec3<f32>(0.0,1.0,0.0);}
        t=axis-n*dot(axis,n);
    }
    t=normalize(t);let handedness=select(1.0,-1.0,tangent.w<0.0);
    let b=cross(n,t)*handedness;let c=cos(rotation);let s=sin(rotation);
    return mat3x3<f32>(t*c+b*s,b*c-t*s,n);
}
