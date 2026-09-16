// Analytic perspective Jacobian applied to R diag(scale²) Rᵀ, then a screen-space
// Cholesky factor maps a 3-sigma unit disk to the anisotropic projected ellipse.
struct Camera { view_projection:mat4x4<f32>, viewport:vec4<f32>, eye_degree:vec4<f32> }
@group(0) @binding(0) var<uniform> camera:Camera;
struct SourceSplat {
    covariance_a:vec4<f32>, covariance_b:vec4<f32>,
    sh:array<vec4<f32>,16>,
}
@group(0) @binding(1) var<storage,read> source:array<SourceSplat>;
struct Input { @location(0) center:vec3<f32>, @location(1) index:u32 }
fn linear(v:vec3<f32>)->vec3<f32> {
    let c=clamp(v,vec3(0.),vec3(1.));
    return select(pow((c+vec3(0.055))/1.055,vec3(2.4)),c/12.92,c<=vec3(0.04045));
}
fn radiance(s:SourceSplat, direction:vec3<f32>)->vec3<f32> {
    let x=direction.x;let y=direction.y;let z=direction.z;
    let xx=x*x;let yy=y*y;let zz=z*z;
    let basis=array<f32,16>(
        0.2820948,-0.48860252*y,0.48860252*z,-0.48860252*x,
        1.0925485*x*y,-1.0925485*y*z,0.31539157*(2.*zz-xx-yy),
        -1.0925485*x*z,0.54627424*(xx-yy),-0.5900436*y*(3.*xx-yy),
        2.8906114*x*y*z,-0.4570458*y*(4.*zz-xx-yy),
        0.37317634*z*(2.*zz-3.*xx-3.*yy),-0.4570458*x*(4.*zz-xx-yy),
        1.4453057*z*(xx-yy),-0.5900436*x*(xx-3.*yy));
    let degree=u32(camera.eye_degree.w)+1u;
    var color=vec3(0.5);
    for(var i=0u;i<degree*degree;i=i+1u) {color+=basis[i]*s.sh[i].rgb;}
    return linear(color);
}
struct Output {
    @builtin(position) position:vec4<f32>,
    @location(0) local:vec2<f32>,
    @location(1) color:vec4<f32>,
}
@vertex fn vs_main(input:Input,@builtin(vertex_index) vertex:u32)->Output {
    let splat=source[input.index];
    let center=input.center;
    let delta=center-camera.eye_degree.xyz;
    let rgb=radiance(splat,delta/max(length(delta),1e-12));
    let corners=array<vec2<f32>,6>(vec2(-3.,-3.),vec2(3.,-3.),vec2(3.,3.),vec2(-3.,-3.),vec2(3.,3.),vec2(-3.,3.));
    var out:Output;
    out.position=vec4(2.,2.,2.,1.);out.local=corners[vertex];out.color=vec4(rgb,splat.covariance_b.z);
    let vp=camera.view_projection;
    let clip=vp*vec4(center,1.);
    if clip.w<=0.000001 || clip.z<0. || clip.z>clip.w {return out;}
    let ndc=clip.xyz/clip.w;
    let row_x=vec3(vp[0].x,vp[1].x,vp[2].x);
    let row_y=vec3(vp[0].y,vp[1].y,vp[2].y);
    let row_w=vec3(vp[0].w,vp[1].w,vp[2].w);
    let jx=(row_x-ndc.x*row_w)/clip.w*camera.viewport.x*0.5;
    let jy=(row_y-ndc.y*row_w)/clip.w*camera.viewport.y*0.5;
    let ca=splat.covariance_a;let cb=splat.covariance_b;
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
