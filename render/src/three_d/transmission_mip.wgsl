@group(0) @binding(0) var source: texture_2d<f32>;
@vertex fn vs_main(@builtin(vertex_index) index:u32)->@builtin(position) vec4<f32> {
    let p=array<vec2<f32>,3>(vec2<f32>(-1.,-1.),vec2<f32>(3.,-1.),vec2<f32>(-1.,3.));
    return vec4<f32>(p[index],0.,1.);
}
@fragment fn fs_main(@builtin(position) position:vec4<f32>)->@location(0) vec4<f32> {
    let size=textureDimensions(source);
    let target_size=max(size/2u,vec2<u32>(1u));
    let p=vec2<u32>(position.xy);
    let lo=p*size/target_size;
    let hi=(p+1u)*size/target_size;
    var sum=vec4<f32>(0.0);
    for(var y=lo.y;y<hi.y;y++) {for(var x=lo.x;x<hi.x;x++) {sum+=textureLoad(source,vec2<i32>(i32(x),i32(y)),0);}}
    return sum/f32((hi.x-lo.x)*(hi.y-lo.y));
}
