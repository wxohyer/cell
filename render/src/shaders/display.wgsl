// Scene-linear -> display-linear. Alpha and transfer encoding stay at the caller.
// Profiles: 0 narkowicz-fit-srgb-v1; 1 linear-clamp-srgb-v1.
fn display_channel(x:f32,profile:u32)->f32 {
    let word=bitcast<u32>(x);
    // Detect NaN by its representation, before any floating-point comparison.
    if (word&0x7f800000u)==0x7f800000u && (word&0x007fffffu)!=0u {return 0.0;}
    if x<=0.0 {return 0.0;}
    if profile==1u {return min(x,1.0);}
    var mapped:f32;
    if x<=1e18 {
        // Same operation order as the original production fitted curve.
        mapped=(x*(2.51*x+0.03))/(x*(2.43*x+0.59)+0.14);
    } else {
        let r=1.0/x;
        mapped=(2.51+0.03*r)/(2.43+0.59*r+0.14*r*r);
    }
    return clamp(mapped,0.0,1.0);
}
fn display_map(rgb:vec3<f32>,profile:u32)->vec3<f32> {
    return vec3<f32>(display_channel(rgb.x,profile),display_channel(rgb.y,profile),display_channel(rgb.z,profile));
}
