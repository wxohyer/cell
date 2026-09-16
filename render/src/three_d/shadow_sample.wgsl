struct ShadowParameters { matrix: mat4x4<f32>, params: vec4<f32> }
@group(3) @binding(0) var shadow_depth: texture_depth_2d;
@group(3) @binding(1) var shadow_sampler: sampler_comparison;
@group(3) @binding(2) var<uniform> shadow: ShadowParameters;
fn direct_shadow(world:vec3<f32>,normal:vec3<f32>,light:vec3<f32>,index:u32,receive:f32)->f32 {
    if receive < 0.5 || index != u32(shadow.params.x) {return 1.0;}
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
