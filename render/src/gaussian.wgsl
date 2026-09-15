// Analytic perspective Jacobian applied to R diag(scale²) Rᵀ, then a screen-space
// Cholesky factor maps a 3-sigma unit disk to the anisotropic projected ellipse.
struct Camera { view_projection:mat4x4<f32>, viewport:vec4<f32>, eye_degree:vec4<f32> }
@group(0) @binding(0) var<uniform> camera:Camera;
struct Input {
    @location(0) center_opacity:vec4<f32>,
    @location(1) covariance_a:vec4<f32>,
    @location(2) covariance_b:vec4<f32>,
    @location(3) color:vec4<f32>,
}
struct Output {
    @builtin(position) position:vec4<f32>,
    @location(0) local:vec2<f32>,
    @location(1) color:vec4<f32>,
}
@vertex fn vs_main(input:Input,@builtin(vertex_index) vertex:u32)->Output {
    let corners=array<vec2<f32>,6>(vec2(-3.,-3.),vec2(3.,-3.),vec2(3.,3.),vec2(-3.,-3.),vec2(3.,3.),vec2(-3.,3.));
    var out:Output;
    out.position=vec4(2.,2.,2.,1.);out.local=corners[vertex];out.color=vec4(input.color.rgb,input.center_opacity.w);
    let vp=camera.view_projection;
    let clip=vp*vec4(input.center_opacity.xyz,1.);
    if clip.w<=0.000001 || clip.z<0. || clip.z>clip.w {return out;}
    let ndc=clip.xyz/clip.w;
    let row_x=vec3(vp[0].x,vp[1].x,vp[2].x);
    let row_y=vec3(vp[0].y,vp[1].y,vp[2].y);
    let row_w=vec3(vp[0].w,vp[1].w,vp[2].w);
    let jx=(row_x-ndc.x*row_w)/clip.w*camera.viewport.x*0.5;
    let jy=(row_y-ndc.y*row_w)/clip.w*camera.viewport.y*0.5;
    let ca=input.covariance_a;let cb=input.covariance_b;
    let covariance=mat3x3(vec3(ca.x,ca.y,ca.z),vec3(ca.y,ca.w,cb.x),vec3(ca.z,cb.x,cb.y));
    let a=dot(jx,covariance*jx)+0.3;
    let b=dot(jx,covariance*jy);
    let c=dot(jy,covariance*jy)+0.3;
    if !(a>0. && c>0. && a<1e30 && c<1e30) {return out;}
    let l00=sqrt(a);let l10=b/l00;let l11=sqrt(max(c-l10*l10,0.3));
    let local=corners[vertex];
    let offset=vec2(l00*local.x,l10*local.x+l11*local.y)*2./camera.viewport.xy;
    out.position=vec4((ndc.xy+offset)*clip.w,clip.z,clip.w);
    return out;
}
@fragment fn fs_main(input:Output)->@location(0) vec4<f32> {
    let radius_squared=dot(input.local,input.local);
    if radius_squared>9. {discard;}
    let alpha=min(0.99,input.color.a*exp(-0.5*radius_squared));
    if alpha<1./255. {discard;}
    return vec4(input.color.rgb*alpha,alpha);
}
