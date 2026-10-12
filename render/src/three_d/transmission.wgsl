// Frozen opaque layer. Each glass draw pairs only with its own nearest backface depth.
@group(3) @binding(0) var transmission_color: texture_2d<f32>;
@group(3) @binding(1) var transmission_depth: texture_depth_2d;
@group(3) @binding(2) var transmission_exit_depth: texture_depth_2d;
@group(3) @binding(3) var transmission_sampler: sampler;
fn transmission_rect()->vec4<f32> {
    if camera.content_rect.w>0.0 {return camera.content_rect;}
    return vec4<f32>(0.0,0.0,vec2<f32>(textureDimensions(transmission_depth)));
}
fn transmission_world(pixel:vec2<f32>,depth:f32)->vec3<f32> {
    let rect=transmission_rect();
    let uv=(pixel-rect.xy)/rect.zw;
    let h=camera.inverse*vec4<f32>(uv.x*2.0-1.0,1.0-uv.y*2.0,depth,1.0);
    return h.xyz / select(h.w,1e-10,abs(h.w)<1e-10);
}
fn transmission_screen(world:vec3<f32>)->vec3<f32> {
    let h=camera.view_projection*vec4<f32>(world,1.0);
    if h.w<=0.0 {return vec3<f32>(-1.0,-1.0,-1.0);}
    let ndc=h.xyz/h.w;
    let rect=transmission_rect();
    return vec3<f32>(rect.xy+(ndc.xy*vec2<f32>(0.5,-0.5)+0.5)*rect.zw,ndc.z);
}
fn raster_transmission(input:VertexOutput,n:vec3<f32>,v:vec3<f32>,base:vec3<f32>,roughness:f32)->vec3<f32> {
    let spec=raster_dielectric_specular(input);
    if material.extension_factors.w<=0.0 {return vec3<f32>(0.0);}
    let ior=material.extension_factors.w;
    let eta=1.0/ior;
    let ct2=1.0-eta*eta*(1.0-pow(clamp(dot(n,v),0.0,1.0),2.0));
    // A zero-thickness sheet exits into the same medium, so its net direction is straight.
    // Matching indices remove the optical interface, including at grazing incidence.
    let direction=select(-v,refract(-v,n,eta),material.transmission.y>0.5 && ior!=1.0);
    if dot(direction,direction)<1e-12 || (ior!=1.0 && ct2<=0.0) {return vec3<f32>(0.0);}
    let ci=clamp(dot(n,v),0.0,1.0);
    let fresnel=spec.f0+(vec3<f32>(spec.f90)-spec.f0)*pow(1.0-ci,5.0);
    let pixel=vec2<i32>(input.position.xy);
    let exit_depth=textureLoad(transmission_exit_depth,pixel,0);
    var distance=0.0;
    if material.transmission.y>0.5 && exit_depth>input.position.z+1e-7 && exit_depth<1.0 {
        let paired=transmission_world(input.position.xy,exit_depth);
        // Camera-axis chord projected onto the local tangent slab, then onto the refracted ray.
        let chord=length(paired-input.world);
        distance=select(chord*ci/max(abs(dot(n,direction)),1e-4),chord,ior==1.0);
    }
    var absorption=vec3<f32>(1.0);
    if distance>0.0 {
        let zero_mask=u32(material.volume_log.w);
        for(var channel=0u;channel<3u;channel++) {
            if (zero_mask&(1u<<channel))!=0u {absorption[channel]=0.0;}
            else if material.volume_log[channel]==0.0 || material.transmission.w==2.0 {absorption[channel]=1.0;}
            else if material.transmission.w==1.0 {absorption[channel]=0.0;}
            else {absorption[channel]=exp(material.volume_log[channel]*distance/material.transmission.z);}
        }
    }
    // Continuous preview approximation: matching IOR has no surface blur. Author roughness
    // remains unchanged; screen and environment filtering use the same effective width.
    let transmission_roughness=roughness*clamp(2.0*(ior-1.0),0.0,1.0);
    let lod=transmission_roughness*f32(textureNumLevels(transmission_color)-1u);
    var incoming=textureSampleLevel(studio_radiance,studio_sampler,studio_direction(direction),transmission_roughness*6.0).rgb*camera.studio.x;
    let rect=transmission_rect();
    let opaque_here=textureLoad(transmission_depth,pixel,0);
    let reference_depth=min(opaque_here,0.9999);
    let reference_world=transmission_world(input.position.xy,reference_depth);
    let max_distance=max(length(reference_world-input.world)*2.0,distance*2.0);
    let start=input.world+direction*distance;
    // Fixed bounded ray march over the frozen opaque layer. Glass/Blend are absent from it.
    for(var step=0u;step<32u;step++) {
        let t=max_distance*f32(step+1u)/32.0;
        let projected=transmission_screen(start+direction*t);
        if projected.z<0.0 || projected.z>1.0 || any(projected.xy<rect.xy) || any(projected.xy>=rect.xy+rect.zw) {break;}
        let coord=vec2<i32>(projected.xy);
        let opaque=textureLoad(transmission_depth,coord,0);
        if opaque<1.0 && opaque>input.position.z+1e-6 && projected.z>=opaque {
            let uv=projected.xy/vec2<f32>(textureDimensions(transmission_color));
            incoming=textureSampleLevel(transmission_color,transmission_sampler,uv,lod).rgb;
            break;
        }
    }
    // Background has no opaque depth. Sample the refracted exit projection when still visible.
    if opaque_here>=1.0 {
        let projected=transmission_screen(start);
        if projected.z>=0.0 && all(projected.xy>=rect.xy) && all(projected.xy<rect.xy+rect.zw) {
            let uv=projected.xy/vec2<f32>(textureDimensions(transmission_color));
            incoming=textureSampleLevel(transmission_color,transmission_sampler,uv,lod).rgb;
        }
    }
    return incoming*absorption*base*(vec3<f32>(1.0)-fresnel)*material.transmission.x;
}
