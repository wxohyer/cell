struct ShadowParameters { matrix: mat4x4<f32>, params: vec4<f32> }
@group(3) @binding(0) var shadow_depth: texture_depth_2d;
@group(3) @binding(1) var shadow_sampler: sampler_comparison;
@group(3) @binding(2) var<uniform> shadow: ShadowParameters;
fn direct_shadow(world:vec3<f32>,normal:vec3<f32>,light:vec3<f32>,index:u32,receive:f32)->f32 {
    if receive < 0.5 || shadow.params.x < 0.0 || index != u32(shadow.params.x) {return 1.0;}
    return shadow_visibility(world,normal,light);
}
fn environment_visibility(world:vec3<f32>, normal:vec3<f32>, receive:f32)->f32 {
    if receive < 0.5 || shadow.params.x >= 0.0 {return 1.0;}
    let light=-normalize(vec3<f32>(shadow.matrix[0].z,shadow.matrix[1].z,shadow.matrix[2].z));
    let weight=(-shadow.params.x)*smoothstep(-0.32,0.3,dot(normal,light));
    if weight < 0.001 {return 1.0;}
    // A single lobe is not a complete environment shadow. Use it as a
    // local visibility correction; a distant first blocker must not blacken
    // a whole connected assembly. Range is a fraction of the fitted map depth.
    let position=shadow.matrix*vec4<f32>(world,1.0);
    let uv=vec2<f32>(position.x*0.5+0.5,0.5-position.y*0.5);
    if any(uv<vec2<f32>(0.0))||any(uv>=vec2<f32>(1.0))||position.z<0.0||position.z>1.0{return 1.0;}
    let depth=position.z-shadow.params.y-shadow.params.z*(1.0-max(dot(normal,light),0.0));
    let size=vec2<i32>(textureDimensions(shadow_depth,0));
    let pixel=vec2<i32>(uv*vec2<f32>(size));
    var blocked=0.0;
    for(var y=-1;y<=1;y++){for(var x=-1;x<=1;x++){
        let tap=clamp(pixel+vec2<i32>(x,y),vec2<i32>(0),size-vec2<i32>(1));
        let separation=depth-textureLoad(shadow_depth,tap,0);
        blocked+=select(0.0,1.0-smoothstep(0.10,0.32,separation),separation>0.0);
    }}
    return 1.0-weight*blocked/9.0;
}
fn shadow_visibility(world:vec3<f32>,normal:vec3<f32>,light:vec3<f32>)->f32 {
    let position=shadow.matrix*vec4<f32>(world,1.0);
    let uv=vec2<f32>(position.x*0.5+0.5,0.5-position.y*0.5);
    if any(uv<vec2<f32>(0.0))||any(uv>vec2<f32>(1.0))||position.z<0.0||position.z>1.0{return 1.0;}
    let depth=position.z-shadow.params.y-shadow.params.z*(1.0-max(dot(normal,light),0.0));
    var sum=0.0;
    for(var y=-1;y<=1;y++){for(var x=-1;x<=1;x++){
        sum+=textureSampleCompareLevel(shadow_depth,shadow_sampler,uv+vec2<f32>(f32(x),f32(y))*shadow.params.w,depth);
    }}
    return sum/9.0;
}
