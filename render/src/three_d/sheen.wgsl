fn raster_sheen_direct(n:vec3<f32>,v:vec3<f32>,l:vec3<f32>,base:vec3<f32>)->vec3<f32> {
    if material.specular_map_flags.z!=1u {return base;}
    // A normal map can face away from the raster view. Retain its existing
    // base shading and omit this invalid fiber closure, continuously at weight 0.
    if dot(n,v)<=0.0 {return base;}
    let c=sheen_coefficients(dot(n,v),material.volume_log.w);
    let pdf=sheen_density(transpose(sheen_frame(n,v))*l,c);
    return base*sheen_base_scale(material.volume_log.xyz,c)+material.volume_log.xyz*c.z*pdf;
}
// Sixteen deterministic LTC samples of the HDR cube. This evaluates the sheen
// distribution itself; reusing the GGX split-sum LUT would be the wrong BRDF.
// Finite sample count and filtered HDR remain real-time approximation boundaries.
fn raster_sheen_ibl(n:vec3<f32>,v:vec3<f32>,base:vec3<f32>)->vec3<f32> {
    if material.specular_map_flags.z!=1u {return base;}
    // A normal map can face away from the raster view. Retain its existing
    // base shading and omit this invalid fiber closure, continuously at weight 0.
    if dot(n,v)<=0.0 {return base;}
    let c=sheen_coefficients(dot(n,v),material.volume_log.w);
    let scale=sheen_base_scale(material.volume_log.xyz,c);
    if c.z==0.0 {return base;}
    let frame=sheen_frame(n,v);var illumination=vec3<f32>(0.0);
    for(var i=0u;i<16u;i++) {
        let u=vec2<f32>((f32(i)+0.5)/16.0,fract(f32(i)*0.618033988749895));
        let direction=frame*sheen_sample_local(c,u);
        illumination+=textureSampleLevel(studio_radiance,studio_sampler,studio_direction(direction),0.0).rgb;
    }
    return base*scale+material.volume_log.xyz*c.z*(illumination/16.0);
}
