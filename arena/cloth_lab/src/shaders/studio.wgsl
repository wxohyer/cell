// The same positions feed the sun and camera passes, including both sides of
// the thin cloth. IDs: floor 0, proxy 1, brass 1.25, cloth 2–2.25, gel 3,
// nylon 4, sewn facing/lining 5–5.7, capsule 6, sewn studio plinth 9.15–9.55.
struct Frame {
    camera_vp: mat4x4<f32>,
    light_vp: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    capsule: vec4<f32>,
    capsule_shape: vec4<f32>,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow: texture_depth_2d;
@group(0) @binding(2) var shadow_cmp: sampler_comparison;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv_material: vec3<f32>,
}

struct Surface {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv_material: vec3<f32>,
}

fn deform_stage(v: Vertex) -> vec3<f32> {
    if (v.uv_material.z > 7.4 && v.uv_material.z < 7.5) {
        return v.position + vec3(0.0, frame.capsule.y, 0.0);
    }
    if (v.uv_material.z > 5.9 && v.uv_material.z < 6.1) {
        return frame.capsule.xyz + frame.capsule.w * v.normal
            + vec3(0.0, frame.capsule_shape.x * v.position.y, 0.0);
    }
    return v.position;
}

@vertex fn shadow_vertex(v: Vertex) -> @builtin(position) vec4<f32> {
    return frame.light_vp * vec4(deform_stage(v), 1.0);
}

@vertex fn surface_vertex(v: Vertex) -> Surface {
    let p = deform_stage(v);
    return Surface(frame.camera_vp * vec4(p, 1.0), p, v.normal, v.uv_material);
}

fn visibility(p: vec3<f32>, geometric_normal: vec3<f32>, floor_hit: bool) -> f32 {
    let q = frame.light_vp * vec4(p, 1.0);
    let uv = q.xy * vec2(0.5, -0.5) + 0.5;
    if (any(uv < vec2(0.004)) || any(uv > vec2(0.996)) || q.z <= 0.0 || q.z >= 1.0) {
        return 1.0;
    }
    let texel = 1.0 / vec2<f32>(textureDimensions(shadow));
    if (floor_hit) {
        // The ground only receives shadows, so a wider 5x5 tent has no self bias.
        let footprint = select(1.6,3.05,frame.capsule_shape.z > 0.5);
        var sum = 0.0;
        for (var y = -2; y <= 2; y++) {
            for (var x = -2; x <= 2; x++) {
                let weight = f32((3 - abs(x)) * (3 - abs(y)));
                let tap = uv + vec2<f32>(f32(x), f32(y)) * footprint * texel;
                sum += weight * textureSampleCompareLevel(shadow, shadow_cmp, tap, q.z - 0.00005);
            }
        }
        return sum / 81.0;
    }
    // Cover the complete 2x2 PCF footprint, accounting for the *triangle*
    // slope, not the smooth shading normal. The uniform stores sun width /
    // depth range, converting UV texel widths to normalized depth.
    let cosine = clamp(abs(dot(geometric_normal, frame.light.xyz)), 0.16, 1.0);
    let slope = sqrt(max(1.0 - cosine * cosine, 0.0)) / cosine;
    let depth = q.z - (0.00006 + 2.65 * texel.x * slope * frame.light.w);
    if (frame.capsule_shape.z > 0.5) {
        // Wider fixture light, still a depth-map shadow in both passes.
        let biased = q.z - (0.00009+3.30*texel.x*slope*frame.light.w);
        var soft = 0.0;
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let offset = vec2<f32>(f32(x),f32(y))*2.45*texel;
                let weight = f32((2-abs(x))*(2-abs(y)));
                soft += weight*textureSampleCompareLevel(shadow,shadow_cmp,uv+offset,biased);
            }
        }
        return soft*0.0625;
    }
    let t = 0.83 * texel;
    return 0.25 * (
        textureSampleCompareLevel(shadow, shadow_cmp, uv + vec2( t.x,  t.y), depth)
      + textureSampleCompareLevel(shadow, shadow_cmp, uv + vec2( t.x, -t.y), depth)
      + textureSampleCompareLevel(shadow, shadow_cmp, uv + vec2(-t.x,  t.y), depth)
      + textureSampleCompareLevel(shadow, shadow_cmp, uv + vec2(-t.x, -t.y), depth));
}

fn safe_unit(v: vec3<f32>) -> vec3<f32> {
    return v * inverseSqrt(max(dot(v, v), 1e-10));
}


// Shared for the close Sewn view and its fixed-camera stress panels. Fine
// yarn tone is anchored to rest UV; derivatives suppress texture shimmer.
struct Differentials {
    dx: vec3<f32>,
    dy: vec3<f32>,
    ux: vec2<f32>,
    uy: vec2<f32>,
}

fn sewn_material(s: Surface, n: vec3<f32>, v: vec3<f32>, sun: f32, d: Differentials) -> vec3<f32> {
    let uv = s.uv_material.xy;
    let id = s.uv_material.z;
    let lining = id > 5.4;
    let cotton = (id > 5.1 && id < 5.4) || id > 5.6;
    let teal = select(vec3(0.024,0.206,0.265), vec3(0.154,0.078,0.247), lining);
    let oat = select(vec3(0.55,0.395,0.247), vec3(0.30,0.167,0.17), lining);
    let dye = select(teal, oat, cotton);

    let warp = safe_unit(d.dx * d.uy.y - d.dy * d.ux.y);
    let weft = safe_unit(cross(n, warp));
    let counts = select(vec2(108.0,132.0), vec2(112.0,137.0), cotton);
    let p = uv * counts;
    let footprint = (abs(d.ux) + abs(d.uy)) * counts;
    let a = exp2(-3.6 * footprint.x * footprint.x);
    let b = exp2(-3.6 * footprint.y * footprint.y);
    let f = sin(6.2831853 * p.x) * a;
    let g = sin(6.2831853 * p.y) * b;
    let yarn = 0.44 * f + 0.40 * g + 0.16 * f * g;
    let mottling = sin(19.0*uv.x + 2.8*sin(13.0*uv.y)) * sin(29.0*uv.y + 2.1*cos(12.0*uv.x));
    let weave = 1.0 + select(0.076,0.16,cotton)*yarn + select(0.011,0.027,cotton)*mottling;

    let ex = min(uv.x,1.0-uv.x);
    let ey = min(uv.y,1.0-uv.y);
    let edge = min(ex,ey);
    let width_uv = abs(d.ux) + abs(d.uy);
    let edge_px = max(select(width_uv.y,width_uv.x,ex < ey),0.0002);
    let bound_edge = 1.0 - smoothstep(0.019 - edge_px*0.5, 0.023 + edge_px*0.5, edge);
    let stitch_axis = select(uv.x,uv.y,ex < ey);
    let stitch_px = max(select(width_uv.x,width_uv.y,ex < ey)*57.0,0.001);
    let gap = abs(fract(stitch_axis*57.0)-0.5);
    let dash = (1.0-smoothstep(0.24,0.24+stitch_px,gap))*exp2(-stitch_px*stitch_px);
    let stitch = (1.0-smoothstep(0.0008,0.0019+edge_px,abs(edge-0.013))) * dash
        * min(1.0, 0.004/edge_px);
    let thread = select(vec3(0.53,0.61,0.53),vec3(0.69,0.55,0.37),cotton);
    let dyed = mix(dye*weave*(1.0-0.24*bound_edge), thread, 0.74*stitch);

    // Broad studio key with a cool low side fill. Only the physical direct
    // lobe is attenuated by the real shadow in the close view.
    let key = frame.light.xyz;
    let fill = normalize(vec3(0.73,0.09,0.68));
    let broad_key = clamp(0.37 + 0.63*dot(n,key),0.0,1.0);
    let broad_fill = clamp(0.27 + 0.73*dot(n,fill),0.0,1.0);
    let shade = 0.23 + 0.65*broad_key*mix(0.52,1.0,sun) + 0.20*broad_fill;
    let h = safe_unit(v + key);
    let nh = clamp(dot(n,h),0.0,1.0);
    let nv = clamp(dot(n,v),0.0,1.0);
    let ht = dot(h,warp);
    let hb = dot(h,weft);
    let broad_strip = exp2(-(4.8 * ht * ht + 16.5 * hb * hb))*pow(nh,7.0);
    let satin = 0.19*broad_strip*mix(0.70,1.0,sun)
              + 0.09*pow(nh,28.0)*sun + 0.075*pow(1.0-nv,2.5);
    let soft_nap = 0.027*pow(nh,4.0) + 0.13*pow(1.0-nv,2.1);
    return dyed*shade + select(vec3(0.59,0.83,0.91)*satin, vec3(0.82,0.71,0.53)*soft_nap,cotton);
}

// A pair of broad analytic studio cards. These are approximated light
// reflections, not a measured HDR environment and not metallic cloth.
fn studio_card(r: vec3<f32>, axis: vec3<f32>, extent: vec2<f32>) -> f32 {
    let up = safe_unit(vec3(0.0,1.0,0.0) - axis * axis.y);
    let side = cross(axis,up);
    let facing = dot(r,axis);
    let q = abs(vec2(dot(r,side),dot(r,up))) / max(0.2,facing);
    let rectangle = vec2(1.0) - smoothstep(extent,extent+vec2(0.18,0.22),q);
    return smoothstep(0.15,0.65,facing) * rectangle.x * rectangle.y;
}

fn velvet(s: Surface, n: vec3<f32>, v: vec3<f32>, sun: f32, d: Differentials) -> vec3<f32> {
    let uv = s.uv_material.xy;
    let lining = s.uv_material.z > 5.4;
    let l = frame.light.xyz;
    let fill = safe_unit(vec3(0.86,0.18,-0.47));
    let rimlight = safe_unit(vec3(0.47,0.24,0.85));
    let nv = max(0.0,dot(n,v));
    let nl = dot(n,l);
    let h = safe_unit(l+v);
    let nh = clamp(dot(n,h),0.0,1.0);
    let yarn_axis = safe_unit(d.dx*d.uy.x-d.dy*d.ux.x);
    let anisotropy = dot(h,yarn_axis);
    let nap = pow(max(0.0,1.0-nh*nh),0.78) * exp2(-7.0*anisotropy*anisotropy);
    let edge_scatter = pow(1.0-nv,3.4) * (0.22+0.78*abs(dot(n,rimlight)));
    let base = select(vec3(0.36,0.018,0.043),vec3(0.272,0.014,0.041),lining);
    let reflected = reflect(-v,n);
    let soft_key = studio_card(reflected,l,vec2(0.21,0.54));
    let soft_fill = studio_card(reflected,fill,vec2(0.24,0.44));
    let key = clamp(0.29+0.71*nl,0.0,1.0) * mix(0.51,1.0,sun);
    let bounce = clamp(0.25+0.75*dot(n,fill),0.0,1.0);

    let texels = uv*vec2(154.0,133.0);
    let footprint = (abs(d.ux)+abs(d.uy))*vec2(154.0,133.0);
    let grain = dot(sin(6.2831853*texels)*exp2(-4.2*footprint*footprint),vec2(0.017,0.010));
    let ex = min(uv.x,1.0-uv.x);
    let ey = min(uv.y,1.0-uv.y);
    let edge = min(ex,ey);
    let fw = abs(d.ux)+abs(d.uy);
    let edge_aa = max(select(fw.y,fw.x,ex<ey),0.0002);
    let stitch_uv = select(uv.x,uv.y,ex<ey)*60.0;
    let touch = max(select(fw.x,fw.y,ex<ey)*60.0,0.001);
    let dash = 1.0-smoothstep(0.24,0.24+touch,abs(fract(stitch_uv)-0.5));
    let thread = (1.0-smoothstep(0.0006,0.0015+edge_aa,abs(edge-0.0115)))
            * dash * exp2(-touch*touch)*min(1.0,0.003/edge_aa);
    let seam = 1.0-smoothstep(0.013-edge_aa,0.019+edge_aa,edge);
    let dyed = mix(base*(1.0+grain)*(1.0-0.17*seam),vec3(0.36,0.095,0.115),0.62*thread);
    let lighting = 0.16 + 0.83*key + 0.24*bounce;
    let grazing = (0.044*nap + 0.22*edge_scatter) * mix(0.56,1.0,sun);
    let gloss = (0.11*soft_key + 0.045*soft_fill) * exp2(-4.0*anisotropy*anisotropy);
    return dyed*lighting + vec3(0.91,0.245,0.32)*(grazing+gloss);
}

fn steel_probe(n: vec3<f32>, v: vec3<f32>, sun: f32) -> vec3<f32> {
    let r = reflect(-v,n);
    let warm = studio_card(r,frame.light.xyz,vec2(0.21,0.48));
    let cool = studio_card(r,safe_unit(vec3(0.75,0.52,-0.41)),vec2(0.14,0.33));
    let rim = studio_card(r,safe_unit(vec3(0.18,0.37,0.92)),vec2(0.18,0.62));
    let strip = studio_card(r,safe_unit(vec3(-0.47,0.10,-0.88)),vec2(0.08,0.64));
    let bounce = 1.0-smoothstep(-0.76,-0.09,r.y);
    let ceiling = smoothstep(0.47,0.95,r.y);
    let fresnel = pow(1.0-max(0.0,dot(n,v)),4.0);
    let lateral = smoothstep(-0.68,0.51,r.x);
    let environment = vec3(0.044,0.054,0.072) + 0.070*bounce + 0.16*ceiling + 0.069*lateral;
    let cards = 0.74*warm*vec3(1.0,0.86,0.74) + 0.58*cool*vec3(0.66,0.81,1.0)
        + 0.26*rim*vec3(0.55,0.69,1.0) + 0.26*strip*vec3(0.76,0.87,1.0);
    let pointed = smoothstep(-0.14,0.36,dot(n,frame.light.xyz))*sun;
    let light = environment*(0.63+0.28*pointed+0.19*fresnel) + cards;
    return light/(1.0+0.26*light);
}

fn report_material(s: Surface, side: f32, d: Differentials) -> vec3<f32> {
    let id = s.uv_material.z;
    let uv = s.uv_material.xy;
    let v = vec3(0.0,0.0,1.0);
    let n0 = safe_unit(s.normal);
    let n = select(-n0,n0,n0.z >= 0.0);
    if (id > 4.5 && id < 5.9) {
        return sewn_material(s,n,v,1.0,d);
    }
    if (id > 8.7) {
        // The neutral stage plate sits at the actual feet, with small soft
        // contact hints confined to this non-colliding display prop.
        let foot = min(abs(uv.x-0.0555),abs(uv.x-0.9445));
        let d0 = vec2(foot/0.102,(uv.y-0.506)/0.29);
        let d1 = d0*2.6;
        let shadow_hint = 0.19*exp(-dot(d0,d0)) + 0.48*exp(-dot(d1,d1));
        let outer = min(min(uv.x,1.0-uv.x),min(uv.y,1.0-uv.y));
        let border = 1.0-smoothstep(0.008,0.033,outer);
        return (vec3(0.083,0.099,0.114)*mix(0.82,1.03,uv.y) + 0.031*border)*(1.0-shadow_hint);
    }
    if (id > 7.8) {
        let cell = uv * side;
        let boundary = abs(fract(cell + 0.5) - 0.5);
        let wire = 1.0-smoothstep(0.002,0.011,min(boundary.x,boundary.y));
        let outer = min(min(uv.x,1.0-uv.x),min(uv.y,1.0-uv.y));
        let rim = 1.0-smoothstep(0.0,0.0045,outer);
        let panel = select(vec3(0.018,0.034,0.050),vec3(0.030,0.026,0.055),id>8.1);
        let accent = select(vec3(0.074,0.21,0.29),vec3(0.21,0.14,0.34),id>8.1);
        return panel * mix(0.76,1.26,uv.y) + 0.008*wire + accent*rim;
    }
    let l = frame.light.xyz;
    let h = safe_unit(v+l);
    let wrap = clamp(0.35+0.65*dot(n,l),0.0,1.0);
    let soft = 0.17*pow(clamp(dot(n,h),0.0,1.0),16.0);
    let bare = select(vec3(0.115,0.146,0.176),vec3(0.46,0.27,0.118),id>1.12);
    let colors = select(bare,vec3(0.50,0.143,0.048),id>5.9);
    return colors*(0.30+0.71*wrap) + vec3(0.67,0.80,0.92)*soft;
}

fn output_color(linear: vec3<f32>) -> vec4<f32> {
    if (frame.eye.w > 0.5) {
        let rgb = select(12.92*linear, 1.055*pow(max(linear,vec3(0.0)),vec3(1.0/2.4))-0.055,linear>vec3(0.0031308));
        return vec4(rgb,1.0);
    }
    return vec4(linear,1.0);
}

@fragment fn shade(s: Surface) -> @location(0) vec4<f32> {
    let uv = s.uv_material.xy;
    let id = s.uv_material.z;
    let d = Differentials(dpdx(s.world),dpdy(s.world),dpdx(uv),dpdy(uv));
    let stress_side = frame.capsule_shape.y;
    if (stress_side > 0.0) {
        return output_color(report_material(s,stress_side,d));
    }
    let v = safe_unit(frame.eye.xyz - s.world);
    let l = frame.light.xyz;
    let h = safe_unit(v + l);
    let n0 = safe_unit(s.normal);
    let n = select(-n0, n0, dot(n0, v) >= 0.0);
    let nl = dot(n, l);
    let nv = max(dot(n, v), 0.0);
    let nh = max(dot(n, h), 0.0);
    let rim = pow(max(1.0 - nv, 0.0), 3.0);
    let reflected = reflect(-v, n);
    let geometric_normal = safe_unit(cross(d.dx,d.dy));
    let drop = frame.capsule_shape.z > 2.5;
    let crumple = frame.capsule_shape.z > 1.5 && !drop;
    let showroom = frame.capsule_shape.z > 0.5 && !crumple && !drop;
    let deck = showroom && id > 9.45;
    // Lift the planar receiver a few millimeters for comparison only. The
    // unchanged deck geometry still casts onto the floor.
    let drop_receiver_bias = select(0.0,0.012,drop && id > 10.95);
    let shadow_p = s.world + vec3(0.0,select(0.0,0.008,deck),0.0) + l*drop_receiver_bias;
    let sun = visibility(shadow_p,geometric_normal,id < 0.5 || deck);
    let ambient = 0.26 + 0.20 * n.y;
    let key = sun * max(nl, 0.0);
    // Evaluate derivatives in uniform flow. Both the measurement grid and
    // the fabric edge treatment fade continuously at subpixel scales.
    let grid_point = s.world.xz * 2.0;
    let grid_dist = abs(fract(grid_point + 0.5) - 0.5) / max(fwidth(grid_point), vec2(1e-5));
    let grid = 1.0 - smoothstep(0.0, 1.0, min(grid_dist.x, grid_dist.y));
    let edge = min(min(uv.x, uv.y), min(1.0 - uv.x, 1.0 - uv.y));
    let aa = max(fwidth(edge),0.0003);
    let stitch_aa = min(0.1,max(fwidth(uv.x),0.002));
    let weave = uv * 160.0;
    let threads = sin(6.283185 * weave.x) * sin(6.283185 * weave.y);
    let filtering = 1.0 - smoothstep(0.12, 0.38, length(fwidth(weave)));
    if (id > 4.5 && id < 5.9) {
        let satin = id < 5.1 || (id > 5.4 && id < 5.6);
        if (showroom && satin) {
            return output_color(velvet(s,n,v,sun,d));
        }
        return output_color(sewn_material(s,n,v,sun,d));
    }
    if (showroom && id > 5.9 && id < 6.1) {
        return output_color(steel_probe(n,v,sun));
    }
    if (showroom && id > 9.0) {
        let top = smoothstep(9.16,9.54,id);
        let base = mix(vec3(0.027,0.037,0.052),vec3(0.185,0.217,0.25),top);
        let card = studio_card(reflected,l,vec2(0.35,0.48));
        return output_color(base*(0.32+0.68*sun)+vec3(0.67,0.79,0.94)*(0.14*card+0.06*rim));
    }
    if (drop && id > 10.95) {
        let cotton = id > 11.1;
        let hem = 1.0 - smoothstep(0.016-aa,0.016+aa,edge);
        let seam = (1.0-smoothstep(0.0009,0.0014+aa,abs(edge-0.018)))
            * min(1.0,0.003/max(aa,0.0003));
        let front = dot(n0,v) >= 0.0;
        let base = select(vec3(0.35,0.11,0.034),vec3(0.61,0.25,0.055),front);
        let dye = select(base,base*vec3(0.72,0.81,0.90),cotton);
        let softly_lit = 0.27 + 0.65*key + 0.16*max(-nl,0.0) + 0.06*max(n.y,0.0);
        let wrap = select(0.13,0.058,cotton) * rim * (0.39+0.61*sun)
            + select(0.105,0.020,cotton) * pow(nh,19.0)*sun;
        let weft = 1.0+select(0.034,0.090,cotton)*threads*filtering;
        let colored = dye * (1.0-0.43*hem)*weft*softly_lit
            + wrap*vec3(0.96,0.64,0.35) + seam*vec3(0.58,0.42,0.21)*0.32;
        return output_color(colored);
    }
    if (crumple && id > 9.99) {
        let steel = vec3(0.155,0.185,0.222) * (0.32+0.68*sun) + 0.07 * rim;
        if (id < 10.25) {
            return output_color(steel * select(1.0,0.58,id > 10.1));
        }
        let amber = vec3(1.0,0.39,0.086);
        let cyan = vec3(0.27,0.73,0.93);
        return output_color(select(amber,cyan,id > 10.45)*select(0.83,0.42,id > 10.7));
    }
    var rgb: vec3<f32>;
    if (id < 0.5) {
        let near = exp(-0.052 * dot(s.world.xz, s.world.xz));
        let ground = vec3(0.15, 0.189, 0.235) + 0.022 * grid;
        rgb = mix(vec3(0.027, 0.040, 0.063), ground * (0.36 + 0.64 * sun), near);
        if (showroom || crumple || drop) {
            let pool = exp(-0.16 * dot(s.world.xz * vec2(0.78,1.0),s.world.xz * vec2(0.78,1.0)));
            let horizon = smoothstep(0.02,0.31,abs(v.y));
            let studio_floor = vec3(0.016,0.022,0.033) + horizon*vec3(0.010,0.013,0.020)
                + pool*vec3(0.102,0.116,0.137)*(0.23+0.77*sun);
            let range = dot(s.world.xz,s.world.xz);
            rgb = mix(vec3(0.027,0.040,0.063),studio_floor,exp(-0.0065*range));
            if (drop) {
                // A diffuse floor pool and almost invisible joint lines give
                // contact a spatial cue without putting props under the sheet.
                rgb += (vec3(0.030,0.036,0.041)*grid+vec3(0.039,0.039,0.042))*pool*(0.24+0.76*sun);
            }
            if (crumple) {
                let radial = sqrt(range);
                let ring = 1.0-smoothstep(0.005,0.016,abs(radial-1.89));
                let halo = exp(-1.4*range);
                rgb += vec3(0.055,0.081,0.12)*ring*(0.38+0.62*sun);
                rgb += vec3(0.018,0.024,0.032)*halo*sun;
            }
        }
    } else if (id < 1.5) {
        let base = select(vec3(0.185, 0.255, 0.31), vec3(0.51, 0.33, 0.12), id > 1.12);
        rgb = base * (ambient + 0.74 * key) + 0.22 * pow(nh, 36.0) * sun + 0.07 * rim;
    } else if (id < 2.5) {
        // Filtered weave and two fine woven borders are carried in rest UV,
        // not screen coordinates. The soft rim is a preview sheen, not IBL.
        let hem = 1.0 - smoothstep(0.022 - aa, 0.022 + aa, edge);
        let seam_dist = min(abs(edge - 0.013), abs(edge - 0.031));
        let seam = (1.0 - smoothstep(0.0, 0.002 + aa, seam_dist)) * min(1.0, 0.003 / aa);
        let cotton = id > 2.12;
        let dyed = select(vec3(0.025, 0.286, 0.44), vec3(0.51, 0.431, 0.302), cotton);
        let trim = select(vec3(0.80, 0.625, 0.36), vec3(0.13, 0.097, 0.06), cotton);
        let base = mix(dyed * (1.0 - 0.56 * hem), trim, seam);
        let fabric = base * (1.0 + 0.095 * threads * filtering);
        let sheen = select(
            0.30 * rim * (0.38 + 0.62 * sun) + 0.155 * pow(nh, 21.0) * sun,
            0.082 * rim + 0.017 * pow(nh, 7.0) * sun,
            cotton
        );
        rgb = fabric * (ambient + 0.93 * key + 0.13 * max(-nl, 0.0))
            + vec3(0.64, 0.845, 0.98) * sheen;
    } else if (id < 3.5) {
        // Opaque gel preview: broad wrapped lighting and a glossy softbox
        // reflection keep silhouette and compression legible during contact.
        let softbox = smoothstep(0.84, 0.98, dot(reflected, normalize(vec3(0.62, 0.76, -0.18))));
        // Only direct light should depend on the shadow map. A wrapped
        // ambient lobe keeps grazing faces free of false shadow terminators.
        let light = 0.21 + 0.14 * n.y + 0.24 * max(0.0, 0.70 * nl + 0.30) + 0.64 * key;
        rgb = vec3(0.95, 0.162, 0.078) * light + vec3(1.0, 0.52, 0.25) * 0.34 * rim
            + 0.68 * pow(nh, 65.0) * smoothstep(0.0, 0.16, nl) * sun + 0.34 * softbox;
    } else if (id < 4.5) {
        // Broad, low-frequency nylon sheen gives the pressurized loft
        // a readable falloff without world-space (sliding) thread detail.
        let seam = smoothstep(0.76 - stitch_aa, 0.94 + stitch_aa, uv.x);
        let base = mix(vec3(0.231, 0.143, 0.466), vec3(0.076, 0.048, 0.187), seam);
        // A diffuse fabric tends to soften tiny self-shadow details; the
        // actual silhouette still casts the full floor shadow.
        let lit = max(nl, 0.0) * mix(0.58, 1.0, sun);
        let nylon = 0.29 + 0.16 * n.y + 0.76 * lit;
        let gloss = 0.12 * pow(nh, 12.0) * mix(0.56, 1.0, sun) * (1.0 - 0.62 * seam);
        rgb = base * nylon + vec3(0.65, 0.64, 1.0) * (gloss + 0.19 * rim);
    } else if (id < 7.8) {
        // Warm satin-painted probe. It stays visible with collision disabled
        // for the same kinematic path and front depth occlusion.
        let platen = id > 7.4 && id < 7.5;
        let metallic = select(vec3(0.58, 0.17, 0.064), vec3(0.14, 0.23, 0.29), platen);
        let spherical_fill = 0.22 + 0.10 * n.y + 0.96 * key;
        let lobe = 0.28 * pow(nh, 20.0) * sun + 0.065 * rim;
        rgb = metallic * spherical_fill + select(vec3(0.86, 0.66, 0.42), vec3(0.59, 0.74, 0.88), platen) * lobe;
    }
    return output_color(rgb);
}
