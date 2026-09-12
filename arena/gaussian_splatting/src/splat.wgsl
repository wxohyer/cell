// Independent implementation of covariance projection and energy-compensated screen filtering.
struct Gaussian {
    center_opacity: vec4f,
    covariance_a: vec4f,
    covariance_b: vec4f,
    color: vec4f,
}
struct Camera {
    matrix: mat4x4f,
    origin: vec4f,
    viewport: vec4f, // physical width, height, pixel variance, opacity multiplier
    settings: vec4f, // compensation enabled, scale multiplier
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage,read> cloud: array<Gaussian>;
@group(0) @binding(2) var<storage,read> order: array<u32>;
struct VertexOut {
    @builtin(position) clip: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) color_opacity: vec4f,
}
fn linear_rgb(c:vec3f)->vec3f {
    return select(pow((c+vec3f(0.055))/1.055,vec3f(2.4)),c/12.92,c<=vec3f(0.04045));
}
@vertex fn vs_main(@builtin(vertex_index) vertex:u32,@builtin(instance_index) instance:u32)->VertexOut {
    let g=cloud[order[instance]];
    let center=camera.matrix*vec4f(g.center_opacity.xyz-camera.origin.xyz,1.);
    var out:VertexOut;
    out.clip=vec4f(2.,2.,2.,1.);out.local=vec2f(0.);out.color_opacity=vec4f(0.);
    if center.w<=0.00001 || center.z<0. || center.z>center.w {return out;}
    let a=g.covariance_a;let b=g.covariance_b;
    let covariance=mat3x3f(vec3f(a.x,a.y,a.z),vec3f(a.y,a.w,b.x),vec3f(a.z,b.x,b.y))*camera.settings.y*camera.settings.y;
    // Differentiate homogeneous projection directly in world space. Works for perspective
    // and orthographic views, and uses exactly the Mesh camera/origin convention.
    let row_x=vec3f(camera.matrix[0].x,camera.matrix[1].x,camera.matrix[2].x);
    let row_y=vec3f(camera.matrix[0].y,camera.matrix[1].y,camera.matrix[2].y);
    let row_w=vec3f(camera.matrix[0].w,camera.matrix[1].w,camera.matrix[2].w);
    let jx=(row_x*center.w-row_w*center.x)/(center.w*center.w)*(camera.viewport.x*0.5);
    let jy=(row_y*center.w-row_w*center.y)/(center.w*center.w)*(camera.viewport.y*0.5);
    let raw=vec3f(dot(jx,covariance*jx),dot(jx,covariance*jy),dot(jy,covariance*jy));
    let c=raw+vec3f(camera.viewport.z,0.,camera.viewport.z);
    let det=max(0.,raw.x*raw.z-raw.y*raw.y);
    let det_filtered=max(1e-10,c.x*c.z-c.y*c.y);
    var opacity=g.center_opacity.w*camera.viewport.w;
    if camera.settings.x>0.5 {opacity*=sqrt(det/det_filtered);}
    if opacity<1./255. {return out;}
    let middle=(c.x+c.z)*0.5;
    let radius=sqrt(max(0.,0.25*(c.x-c.z)*(c.x-c.z)+c.y*c.y));
    let major=max(1e-6,middle+radius);let minor=max(1e-6,middle-radius);
    var direction=vec2f(1.,0.);
    if abs(c.y)>1e-6 {direction=normalize(vec2f(c.y,major-c.x));}
    else if c.z>c.x {direction=vec2f(0.,1.);}
    let corner=vec2f(f32(vertex&1u)*2.-1.,f32((vertex>>1u)&1u)*2.-1.);
    let offset=3.*(corner.x*sqrt(major)*direction+corner.y*sqrt(minor)*vec2f(-direction.y,direction.x));
    out.clip=vec4f(center.xy+offset*2./camera.viewport.xy*center.w,center.z,center.w);
    out.local=corner*3.;
    out.color_opacity=vec4f(linear_rgb(g.color.xyz),min(0.99,opacity));
    return out;
}
@fragment fn fs_main(in:VertexOut)->@location(0) vec4f {
    let radius=dot(in.local,in.local);
    if radius>9. {discard;}
    let alpha=in.color_opacity.w*exp(-0.5*radius);
    if alpha<1./255. {discard;}
    return vec4f(in.color_opacity.rgb*alpha,alpha);
}
