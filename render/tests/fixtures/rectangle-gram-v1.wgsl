// Frozen exact function from Cell b8bf3953561d343ec86cf1526b0799177e5bb60f
// render/src/pathtrace/shaders/trace.wgsl; test-only old Gram control.
// Function UTF-8 SHA256: 7849aa060346762e1695fc4b56f5f622925c234add1650ec48efcba310de7d19
fn rectangle_hit(ray:Ray,light:Light,maximum:f32)->vec3<f32> {
    if ray.shadow_endpoint_light!=NONE {return shadow_segment_rectangle_hit(ray,light,maximum);}
    let u=light.p1.xyz;let v=light.p2.xyz;let n=cross(u,v);let denominator=dot(n,ray.direction);
    if abs(denominator)<1e-12 {return vec3<f32>(-1.0);}
    let distance=dot(light.p0.xyz-ray.origin,n)/denominator;
    if distance<=0.0 || distance>=maximum {return vec3<f32>(-1.0);}
    let delta=ray.origin+distance*ray.direction-light.p0.xyz;
    let uu=dot(u,u);let uv=dot(u,v);let vv=dot(v,v);let divisor=uu*vv-uv*uv;
    let a=(dot(delta,u)*vv-dot(delta,v)*uv)/divisor;
    let b=(dot(delta,v)*uu-dot(delta,u)*uv)/divisor;
    if a>=0.0 && a<=1.0 && b>=0.0 && b<=1.0 {return vec3<f32>(distance,a,b);}
    return vec3<f32>(-1.0);
}
