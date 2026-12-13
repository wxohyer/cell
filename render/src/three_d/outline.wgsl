// Separable silhouette dilation/blur, expressed in logical pixels.
@group(0) @binding(0) var mask: texture_2d<f32>;
@group(0) @binding(1) var horizontal: texture_2d<f32>;
struct OutlineStyle {
    scale: vec4<f32>, // physical/logical scale.xy
    selected: vec4<f32>,
    hovered: vec4<f32>,
}
@group(0) @binding(2) var<uniform> style: OutlineStyle;
@vertex fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2<f32>(-1.0,-1.0), vec2<f32>(3.0,-1.0), vec2<f32>(-1.0,3.0));
    return vec4<f32>(p[i],0.0,1.0);
}
fn read_mask(p: vec2<i32>) -> vec2<f32> {
    let dimensions = vec2<i32>(textureDimensions(mask));
    if any(p < vec2<i32>(0)) || any(p >= dimensions) { return vec2<f32>(0.0); }
    return textureLoad(mask,p,0).rg;
}
fn read_horizontal(p: vec2<i32>) -> vec3<f32> {
    let dimensions = vec2<i32>(textureDimensions(horizontal));
    if any(p < vec2<i32>(0)) || any(p >= dimensions) { return vec3<f32>(0.0); }
    return textureLoad(horizontal,p,0).rgb;
}
@fragment fn fs_horizontal(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    var core = vec2<f32>(0.0); var glow = 0.0; var weight = 0.0;
    let radius = i32(ceil(6.0*style.scale.x));
    for (var x = -radius; x <= radius; x += 1) {
        let d = abs(f32(x))/style.scale.x;
        let m = read_mask(vec2<i32>(p.xy)+vec2<i32>(x,0));
        core = max(core, m * clamp(vec2<f32>(2.2,1.4)-d,vec2<f32>(0.0),vec2<f32>(1.0)));
        let w = exp(-0.5*d*d/6.25); glow += m.r*w; weight += w;
    }
    return vec4<f32>(core,glow/weight,1.0);
}
@fragment fn fs_composite(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let center = read_mask(vec2<i32>(p.xy));
    // Preserve the original surface/material; only draw outside the silhouette.
    if center.r > 0.5 { return vec4<f32>(0.0); }
    var core = vec2<f32>(0.0); var glow = 0.0; var weight = 0.0;
    let radius = i32(ceil(6.0*style.scale.y));
    for (var y = -radius; y <= radius; y += 1) {
        let d = abs(f32(y))/style.scale.y;
        let m = read_horizontal(vec2<i32>(p.xy)+vec2<i32>(0,y));
        core = max(core,m.rg*clamp(vec2<f32>(2.2,1.4)-d,vec2<f32>(0.0),vec2<f32>(1.0)));
        let w = exp(-0.5*d*d/6.25); glow += m.b*w; weight += w;
    }
    let selected = clamp(core.r*0.95 + glow/weight*0.65,0.0,1.0);
    let hover = core.g*(1.0-center.g)*0.7*(1.0-selected);
    // Linear premultiplied output, display-space highlight unaffected by scene exposure.
    return vec4<f32>(style.selected.rgb*selected + style.hovered.rgb*hover, selected+hover);
}
