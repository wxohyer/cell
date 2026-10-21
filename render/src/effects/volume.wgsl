// Static cavity atlas plus finite analytic fields. All distances are in the authored volume frame.
// Dimensionless octave/filament response constants define this generic procedural-gas profile.
// Geometry, clocks, seed, colors, extinction and every inverse-distance frequency are authored data.
struct Occluder {
    center: vec4<f32>,
    parameters: vec4<f32>,
    profile: array<vec4<f32>, 48>,
};
struct FlowNode { position_radius: vec4<f32>, travel_arc: vec4<f32> };
struct Flow {
    parameters: vec4<f32>,
    fade_concentration: vec4<f32>,
    density: vec4<f32>,
    nodes: array<FlowNode, 64>,
};
struct Volume {
    inverse_view_projection: mat4x4<f32>,
    relative_world_to_local: mat4x4<f32>,
    screen_rect: vec4<f32>,
    bounds_min: vec4<f32>, bounds_max: vec4<f32>,
    mask_min: vec4<f32>, mask_max: vec4<f32>, mask_layout: vec4<f32>,
    chamber: vec4<f32>, chamber_top: vec4<f32>, chamber_feather: vec4<f32>,
    head_min: vec4<f32>, head_max: vec4<f32>, head_feather: vec4<f32>,
    time: vec4<f32>, tint: vec4<f32>, optics: vec4<f32>, optics_more: vec4<f32>,
    noise: vec4<f32>, advection: vec4<f32>, detail_advection: vec4<f32>,
    lighting: vec4<f32>, cold_color: vec4<f32>, soot_color: vec4<f32>,
    ignition_position: vec4<f32>, ignition: vec4<f32>,
    warm_color: vec4<f32>, hot_color: vec4<f32>, counts: vec4<f32>,
    occluders: array<Occluder, 4>,
    flows: array<Flow, 2>,
};
@group(0) @binding(0) var<uniform> volume: Volume;
@group(0) @binding(1) var mask_atlas: texture_2d<f32>;
@group(0) @binding(2) var mask_sampler: sampler;
@group(1) @binding(0) var opaque_depth: texture_depth_2d;

@vertex fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 6>(vec2(0.,0.),vec2(1.,0.),vec2(0.,1.),vec2(0.,1.),vec2(1.,0.),vec2(1.,1.));
    return vec4(mix(volume.screen_rect.xy, volume.screen_rect.zw, corners[index]), 0., 1.);
}
fn hash(p_in: vec3<f32>) -> f32 {
    var p = fract((p_in + volume.counts.w * .0137) * .1031);
    p += vec3(dot(p, p.yzx + vec3(33.33)));
    return fract((p.x + p.y) * p.z);
}
fn noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p); f = f*f*(3.-2.*f);
    return mix(mix(mix(hash(i),hash(i+vec3(1.,0.,0.)),f.x),
        mix(hash(i+vec3(0.,1.,0.)),hash(i+vec3(1.,1.,0.)),f.x),f.y),
        mix(mix(hash(i+vec3(0.,0.,1.)),hash(i+vec3(1.,0.,1.)),f.x),
        mix(hash(i+vec3(0.,1.,1.)),hash(i+vec3(1.,1.,1.)),f.x),f.y),f.z);
}
fn fbm(p: vec3<f32>) -> f32 {
    return noise(p)*.58 + noise(p*2.03+vec3(4.1))*.28 + noise(p*4.01+vec3(8.3))*.14;
}
fn slice_sample(uv: vec2<f32>, slice: f32) -> f32 {
    let tile = vec2(slice % volume.mask_layout.y, floor(slice / volume.mask_layout.y));
    let dimensions = vec2(volume.mask_min.w, volume.mask_max.w);
    // Bounds describe voxel outer faces: center(i) = (i + .5) / dimensions.
    // Clamp inside this tile before XY filtering so the neighbouring Z slice cannot bleed.
    let pixel = tile * dimensions + clamp(uv*dimensions,vec2(.5),dimensions-vec2(.5));
    return textureSampleLevel(mask_atlas,mask_sampler,pixel/vec2<f32>(textureDimensions(mask_atlas)),0.).r;
}
fn mask_value(p: vec3<f32>) -> f32 {
    let uvw = (p-volume.mask_min.xyz)/(volume.mask_max.xyz-volume.mask_min.xyz);
    if any(uvw < vec3(0.)) || any(uvw > vec3(1.)) { return 0.; }
    let z = clamp(uvw.z*volume.mask_layout.x-.5,0.,volume.mask_layout.x-1.);
    return mix(slice_sample(uvw.xy,floor(z)),slice_sample(uvw.xy,min(floor(z)+1.,volume.mask_layout.x-1.)),fract(z));
}
fn profile_radius(index: u32, y: f32) -> f32 {
    let count = u32(volume.occluders[index].parameters.x);
    for(var i=1u; i<48u; i+=1u) {
        if i>=count { break; }
        let a = volume.occluders[index].profile[i-1u].xy;
        let b = volume.occluders[index].profile[i].xy;
        if y>=a.x && y<=b.x { return mix(a.y,b.y,clamp((y-a.x)/max(1e-7,b.x-a.x),0.,1.)); }
    }
    return 0.;
}
fn free_space(p: vec3<f32>) -> f32 {
    var value = mask_value(p);
    // This function is consumed only by field's same strict cutoff. Every occluder
    // multiplies by [0,1], so later profiles cannot restore a discarded sample.
    if value < .004 { return value; }
    for(var i=0u; i<4u; i+=1u) {
        if i>=u32(volume.counts.y) { break; }
        let center = volume.occluders[i].center.xyz;
        let radial_distance = distance(p.xz,center.xz);
        if radial_distance>=volume.occluders[i].parameters.z { continue; }
        let radius = profile_radius(i,p.y-center.y);
        if radius>0. {
            value *= smoothstep(radius,radius+max(1e-7,volume.occluders[i].parameters.y),radial_distance);
            if value < .004 { return value; }
        }
    }
    return value;
}
fn rotate(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let s=sin(angle); let c=cos(angle);
    return vec2(c*p.x-s*p.y,s*p.x+c*p.y);
}
// density, flow tracer concentration, heat, soot
fn field(p: vec3<f32>) -> vec4<f32> {
    let free = free_space(p);
    if free < .004 { return vec4(0.); }
    let radius = distance(p.xz,volume.chamber.xy);
    let radial = 1.-smoothstep(max(0.,volume.chamber.z-volume.chamber_feather.x),volume.chamber.z,radius);
    let floor_gate = smoothstep(volume.chamber.w,volume.chamber.w+volume.chamber_feather.y,p.y);
    let top_gate = 1.-smoothstep(volume.chamber_top.x-volume.chamber_feather.z,volume.chamber_top.x,p.y);
    var chamber = radial*floor_gate*top_gate;
    if volume.head_min.w>.5 {
        let lo = smoothstep(volume.head_min.xyz,volume.head_min.xyz+max(volume.head_feather.xyz,vec3(1e-7)),p);
        let hi = 1.-smoothstep(volume.head_max.xyz-max(volume.head_feather.xyz,vec3(1e-7)),volume.head_max.xyz,p);
        chamber = max(chamber,lo.x*lo.y*lo.z*hi.x*hi.y*hi.z*floor_gate);
    }
    chamber *= volume.chamber_top.w;
    var material = vec3(p.x-volume.chamber.x,(p.y-volume.chamber.w)/max(volume.chamber_top.z,volume.chamber_top.x-volume.chamber.w)*volume.chamber_top.y,p.z-volume.chamber.y);
    let rotated = rotate(material.xz,volume.time.x*volume.optics_more.w);
    material = vec3(rotated.x,material.y,rotated.y);
    // Cloud turbulence only contributes inside the exact analytic chamber support. Keep
    // the original operations/sample locations when it contributes; no density approximation.
    var detail = 0.;
    var cloud_density = 0.;
    if chamber > 0. {
        let q = material*volume.noise.x + volume.time.x*volume.advection.xyz + vec3(0.,0.,.3);
        let n = fbm(q+vec3(0.,noise(material*volume.noise.y)*volume.noise.z,0.));
        detail = fbm(material*volume.noise.w+volume.time.x*volume.detail_advection.xyz);
        let fill = clamp((n-volume.advection.w)*volume.detail_advection.w,0.,1.)*(.65+.35*detail);
        cloud_density = chamber*fill*volume.chamber_feather.w;
    }
    var jet=0.; var tracer=0.; var soot=0.;
    for(var flow_index=0u; flow_index<2u; flow_index+=1u) {
        if flow_index>=u32(volume.counts.z) { break; }
        let count=u32(volume.flows[flow_index].parameters.x);
        if volume.flows[flow_index].parameters.y<=0. { continue; }
        var best=1e20; var travel=0.; var arc=0.; var cross_uv=vec2(0.); var tube=0.;
        for(var k=1u; k<33u; k+=1u) {
            if k>=count { break; }
            let a=volume.flows[flow_index].nodes[k-1u];
            let b=volume.flows[flow_index].nodes[k];
            let delta=b.position_radius.xyz-a.position_radius.xyz;
            let segment_length=max(length(delta),1e-7); let tangent=delta/segment_length;
            let u=clamp(dot(p-a.position_radius.xyz,tangent)/segment_length,0.,1.);
            let radius=max(mix(a.position_radius.w,b.position_radius.w,u),1e-7);
            let off=p-(a.position_radius.xyz+delta*u); let rr=length(off)/radius;
            if rr<best {
                best=rr;
                var reference=vec3(0.,0.,1.);
                if abs(tangent.z)>.95 { reference=vec3(1.,0.,0.); }
                let normal=normalize(cross(reference,tangent)); let binormal=cross(tangent,normal);
                cross_uv=vec2(dot(off,normal),dot(off,binormal))/radius;
                travel=mix(a.travel_arc.x,b.travel_arc.x,u); arc=mix(a.travel_arc.y,b.travel_arc.y,u);
            }
            tube=max(tube,1.-smoothstep(.60,1.08,rr));
        }
        let total=volume.flows[flow_index].nodes[count-1u].travel_arc;
        let fraction=clamp(arc/max(total.y,1e-7),0.,1.);
        let fade=volume.flows[flow_index].fade_concentration;
        let entrance=smoothstep(fade.x,max(fade.x+1e-7,fade.y),fraction);
        let concentration=mix(fade.z,fade.w,smoothstep(fade.x,max(fade.x+1e-7,fade.y),fraction));
        tube*=entrance*concentration*volume.flows[flow_index].parameters.y;
        // A zero tube still contributes the original far-field soot when smoke and soot
        // are enabled. Do not discard that billow dependency or change chamber coloration.
        let needs_soot = volume.time.w > 0. && volume.optics.w > 0.;
        if tube <= 0. && !needs_soot { continue; }
        let flow_travel=mix(travel,total.x-travel,volume.flows[flow_index].parameters.w);
        let longitudinal=(flow_travel-volume.flows[flow_index].parameters.z)*volume.optics_more.y;
        let transverse=rotate(cross_uv,arc*volume.optics_more.z);
        var flow_q=vec3(longitudinal,transverse*2.6);
        let curl=.22*vec2(sin(longitudinal*.7),cos(longitudinal*.61));
        flow_q=vec3(flow_q.x,flow_q.yz+curl);
        let billow=fbm(flow_q*.48+vec3(7.2,2.4,5.1));
        if tube > 0. {
            let distortion=volume.time.w*volume.optics_more.x*vec2(sin(longitudinal*1.6+billow*4.),cos(longitudinal*1.3+billow*3.));
            flow_q=vec3(flow_q.x,flow_q.yz+distortion);
            let wisps=smoothstep(.27,.72,fbm(flow_q));
            var flow_density=tube*(.12+1.65*wisps*wisps)*volume.flows[flow_index].density.x;
            flow_density*=mix(1.,volume.optics.z*(.8+.5*billow),volume.time.w);
            jet=max(jet,flow_density); tracer=max(tracer,tube*concentration);
        }
        soot=max(soot,volume.time.w*clamp(volume.optics.w*(.10+1.35*smoothstep(.38,.73,billow)),0.,1.));
    }
    let density=max(cloud_density,jet)*free*volume.optics.y;
    // The caller uses exactly this threshold. Its unused tracer/heat/soot channels cannot
    // influence integration for an empty sample, so skip only that unobservable work.
    if !(density > .0003) { return vec4(density,0.,0.,0.); }
    var heat=0.;
    if volume.warm_color.w > 0. {
        if chamber <= 0. {
            detail = fbm(material*volume.noise.w+volume.time.x*volume.detail_advection.xyz);
        }
        let front=clamp(volume.ignition_position.w*volume.ignition.x-distance(p,volume.ignition_position.xyz)*volume.ignition.y+detail*volume.ignition.z-volume.ignition.w,0.,1.);
        heat=front*volume.warm_color.w*(.55+.7*detail);
    }
    return vec4(density,clamp(tracer,0.,1.),heat,soot);
}
fn local_position(ndc: vec3<f32>) -> vec3<f32> {
    let world = volume.inverse_view_projection*vec4(ndc,1.);
    return (volume.relative_world_to_local*vec4(world.xyz/world.w,1.)).xyz;
}
@fragment fn fs_main(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    // Only zero optical depth guarantees identity compositing. Intensity==0 still absorbs
    // the existing background and must retain its black-smoke alpha contribution.
    if volume.optics.x == 0. || volume.optics.y == 0. || volume.time.z == 0. { return vec4(0.); }
    let dimensions=vec2<f32>(textureDimensions(opaque_depth));
    let ndc=vec2(pixel.x/dimensions.x*2.-1.,1.-pixel.y/dimensions.y*2.);
    let ro=local_position(vec3(ndc,0.));
    let far=local_position(vec3(ndc,.999));
    let rd=normalize(far-ro);
    // Avoid infinities at parallel AABB faces while retaining each direction's sign.
    let safe=select(vec3(1e-8),vec3(-1e-8),rd<vec3(0.));
    let inv=1./select(safe,rd,abs(rd)>vec3(1e-8));
    let aa=(volume.bounds_min.xyz-ro)*inv; let bb=(volume.bounds_max.xyz-ro)*inv;
    let mn=min(aa,bb); let mx=max(aa,bb);
    let entry=max(0.,max(mn.x,max(mn.y,mn.z))); var exit=min(mx.x,min(mx.y,mx.z));
    let raw=textureLoad(opaque_depth,vec2<i32>(pixel.xy),0);
    if raw<1. {
        let stop=dot(local_position(vec3(ndc,raw))-ro,rd);
        exit=min(exit,stop);
    }
    if exit<=entry { return vec4(0.); }
    let count=u32(volume.counts.x); let step=(exit-entry)/f32(count);
    var color=vec3(0.); var alpha=0.;
    for(var i=0u; i<128u; i+=1u) {
        if i>=count || alpha>.985 { break; }
        let p=ro+rd*(entry+(f32(i)+.5)*step);
        let f=field(p);
        if f.x>.0003 {
            let rim=clamp((p.y-volume.chamber.w)/max(volume.chamber_top.z,volume.chamber_top.x-volume.chamber.w),0.,1.);
            let lit=volume.lighting.x+volume.lighting.y*rim+volume.lighting.z*fbm(p*volume.lighting.w+vec3(5.));
            var cold=volume.cold_color.rgb*lit*mix(.82,1.22,f.y);
            cold=mix(cold,volume.soot_color.rgb*(.7+.6*lit),f.w);
            let fire=mix(volume.warm_color.rgb,volume.hot_color.rgb,clamp(f.z*.85,0.,1.));
            let radiance=mix(cold,fire,clamp(f.z,0.,1.))*volume.tint.rgb*volume.time.y;
            let a=1.-exp(-f.x*step*volume.optics.x*volume.time.z);
            color+=(1.-alpha)*radiance*a; alpha+=(1.-alpha)*a;
        }
    }
    return vec4(color,alpha);
}
