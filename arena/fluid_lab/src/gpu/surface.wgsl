// Positions and water depth are in metres. All colour arithmetic is linear.
struct Frame {
    eye: vec4f,
    forward: vec4f,
    right: vec4f,
    up: vec4f,
    optics: vec4f,
    controls: vec4f,
    domain: vec4f,
    ports: array<vec4f, 2>,
    baffles: array<vec4f, 32>,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var field: texture_2d<f32>;

struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) normal: vec3f,
    @location(2) water: vec4f,
    @location(3) @interpolate(flat) kind: u32,
}

fn sample_cell(q: vec2i) -> vec4f {
    let cell = clamp(q, vec2i(0), vec2i(i32(frame.controls.x)-1));
    return textureLoad(field, cell, 0);
}

// At cell corners average only the open neighbours. Solid cells neither
// pull the surface down at the wall nor contaminate the speed heat map.
fn surface(id: u32) -> Varying {
    let n = u32(frame.controls.x);
    let stride = n+3u;
    let ij = vec2i(i32(id % stride), i32(id / stride)) - vec2i(1);
    let q = clamp(ij, vec2i(0), vec2i(i32(n)));
    let skirt = any(q != ij);
    let a = sample_cell(q-vec2i(1,1));
    let b = sample_cell(q-vec2i(0,1));
    let c = sample_cell(q-vec2i(1,0));
    let d = sample_cell(q);
    let sum = a+b+c+d;
    let mean = sum.xyz / max(4.-sum.w,1.);
    let heights = vec4f(a.x,b.x,c.x,d.x) + mean.x * vec4f(a.w,b.w,c.w,d.w);
    let slope = vec2f(heights.y+heights.w-heights.x-heights.z,heights.z+heights.w-heights.x-heights.y);
    var v: Varying;
    v.p = vec3f(f32(q.x)*frame.optics.y, select(mean.x,0.,skirt), f32(q.y)*frame.optics.y);
    v.normal = vec3f(-slope.x, 2.*frame.optics.y, -slope.y);
    v.water = vec4f(mean,select(0.,1.,skirt));
    return v;
}

// The instrument deck and the impermeable baffle are closed boxes.
fn box_vertex(id: u32, kind: u32) -> Varying {
    let wall = kind>=3u;
    let face = id / 6u;
    let index = array<u32,6>(0,1,2,2,1,3)[id%6u];
    let st = vec2f(f32(index%2u),f32(index/2u));
    let w = f32(face%2u);
    var unit = vec3f(st.x, w, st.y);
    var normal = vec3f(0.,1.,0.);
    if face >= 4u {
        unit = vec3f(st,w);
        normal = vec3f(0.,0.,1.);
    } else if face >= 2u {
        unit = vec3f(w,st);
        normal = vec3f(1.,0.,0.);
    }
    var v: Varying;
    let bounds = frame.baffles[max(kind,3u)-3u];
    let lo = select(vec3f(-0.13,-0.30,-0.13),vec3f(bounds.x,0.,bounds.y),wall);
    let hi = select(vec3f(frame.optics.x+0.13,0.,frame.optics.x+0.13),vec3f(bounds.z,frame.domain.y,bounds.w),wall);
    v.p = mix(lo,hi,unit);
    v.normal = normal*(2.*w-1.);
    v.water = unit.xyzz;
    return v;
}

@vertex fn vertex(@builtin(vertex_index) id: u32, @builtin(instance_index) kind: u32) -> Varying {
    var v: Varying;
    if kind == 0u {
        let ndc = vec2f(f32(id%2u), f32(id/2u))*4.-1.;
        v.clip=vec4f(ndc,1.,1.);
        v.p = frame.forward.xyz + frame.optics.w*(ndc.x*frame.optics.z*frame.right.xyz+ndc.y*frame.up.xyz);
        return v;
    }
    if kind == 2u {
        v = surface(id);
    } else {
        v = box_vertex(id,kind);
    }
    v.kind = kind;
    let relative = v.p - frame.eye.xyz;
    let xy = vec2f(dot(relative,frame.right.xyz)/frame.optics.z,dot(relative,frame.up.xyz))/frame.optics.w;
    let z = dot(relative,frame.forward.xyz);
    v.clip = vec4f(xy,z-0.2,z);
    return v;
}

fn grid(p:vec2f, pixel:f32, spacing:f32) -> f32 {
    let d = abs(fract(p/spacing+vec2f(0.5))-vec2f(0.5))*spacing;
    return (1.-smoothstep(0.,pixel*1.05,min(d.x,d.y)))*(1.-smoothstep(0.18,0.62,pixel/spacing));
}

fn bench(ray:vec3f) -> vec3f {
    let p = frame.eye.xyz-ray*((frame.eye.y+0.30)/min(-0.001,ray.y));
    let d = abs(p.xz - vec2f(frame.optics.x*0.5))-vec2f(frame.optics.x*0.5+0.13);
    let edge = length(max(d,vec2f(0.)));
    let shade = smoothstep(0.,0.9,edge);
    let focus = exp(-0.02*dot(p.xz-vec2f(3.),p.xz-vec2f(3.)));
    let base = mix(vec3f(0.004,0.009,0.017),vec3f(0.017,0.037,0.056),focus);
    let line = grid(p.xz, 0.018, 1.) * focus;
    return (0.43 + 0.57*shade)*(base+line*vec3f(0.005,0.010,0.014));
}

fn tiled_floor(p:vec2f,pixel:f32) -> vec3f {
    let edge = min(p,vec2f(frame.optics.x)-p);
    let grout = 0.12*grid(p,pixel,0.5)+0.08*grid(p,pixel,1.);
    let facing = 0.9+0.1*dot(p,vec2f(-0.075,0.1));
    let seam = 0.76+0.24*smoothstep(0.,0.13,min(edge.x,edge.y));
    return vec3f(0.56,0.70,0.75)*facing*seam*(1.-grout);
}

fn port(p:vec2f, pixel:f32, color:vec3f) -> vec3f {
    var c = color;
    let inlet = p.x < frame.optics.x*0.5;
    let enabled = select(frame.controls.w,frame.controls.z,inlet)>0.;
    if enabled {
        let rect = frame.ports[select(1u,0u,inlet)];
        let d = max(rect.xy-p,p-rect.zw);
        let dist = max(d.x,d.y);
        let mark = select(vec3f(1.,0.42,0.08),vec3f(0.12,1.,0.72),inlet);
        let strip = 1.-smoothstep(0.006,0.006+pixel,abs(dist));
        let slats = smoothstep(0.2,0.45,abs(fract(p.y*7.)-0.5));
        let fill = (1.-smoothstep(-0.055,-0.045,dist)) * (0.13+0.26*slats);
        c = mix(c,mark,max(strip,fill));
    }
    return c;
}

fn deck(v:Varying,pixel:f32) -> vec3f {
    let p = v.p.xz;
    let edge = min(p,vec2f(frame.optics.x)-p);
    let rim = min(edge.x,edge.y);
    if v.normal.y>0.5 {
        let t = select(p.y,p.x,edge.x>edge.y);
        let notch = grid(vec2f(t,0.0625),pixel,0.125);
        let major = grid(vec2f(t,0.5),pixel,1.);
        let scale = notch*step(-0.060,rim)+major*step(-0.100,rim);
        var metal = vec3f(0.12,0.19,0.23) + scale*vec3f(0.23,0.35,0.37);
        metal += vec3f(0.23,0.28,0.32)*(1.-smoothstep(0.,0.02,rim+0.13));
        return mix(metal,port(p,pixel,tiled_floor(p,pixel))*wall_shade(v.p),smoothstep(-pixel,pixel,rim));
    }
    let bevel = 1.-smoothstep(0.,0.035,-v.p.y);
    let strip = 1.-smoothstep(0.,0.015,abs(v.p.y+0.22));
    let metal = vec3f(0.036,0.067,0.096)*(1.+v.p.y*2.2+v.normal.z*0.28);
    return metal + bevel*vec3f(0.12,0.18,0.22) + strip*vec3f(0.025,0.11,0.14);
}

fn baffle(v:Varying,pixel:f32) -> vec3f {
    let rect = frame.baffles[v.kind-3u];
    let edge = min(v.p.xz-rect.xy,rect.zw-v.p.xz);
    let seam = min(edge.x,edge.y);
    if v.normal.y > 0.5 {
        let bevel = 1.-smoothstep(0.,pixel*1.8,seam);
        let inset = 1.-smoothstep(0.,pixel,abs(seam-0.075));
        return vec3f(0.63,0.73,0.76)+0.24*bevel-0.14*inset;
    }
    let y = frame.domain.y-v.p.y;
    let band = smoothstep(0.09,0.11,y)-smoothstep(0.2,0.22,y);
    let body = mix(vec3f(0.13,0.20,0.24),vec3f(0.86,0.38,0.09),band);
    return body*(0.8+0.24*v.normal.z-0.2*v.normal.x);
}

fn sky(dir:vec3f) -> vec3f {
    let sheen = smoothstep(0.10,0.84,dir.y);
    let ambient = mix(vec3f(0.09,0.22,0.30),vec3f(0.60,0.82,1.),sheen);
    let panel = exp(-pow(abs((dir.x+0.43)*3.8),4.)-pow(abs((dir.z+0.73)*13.),2.));
    let strip = exp(-pow(abs((dir.x-0.17)*10.),2.)-pow(abs((dir.z+0.60)*4.),2.));
    let sun = pow(max(0.,dot(dir,normalize(vec3f(-0.49,0.77,-0.49)))),240.);
    let glint = pow(max(0.,dot(dir,normalize(vec3f(-0.17,0.56,-0.81)))),440.);
    return ambient + vec3f(1.,0.99,0.96)*(panel*0.75+strip*0.72+sun*6.0+glint*4.8);
}

fn heat(t:f32) -> vec3f {
    let cold = mix(vec3f(0.011,0.053,0.24),vec3f(0.0,0.74,0.82),smoothstep(0.,0.42,t));
    let warm = mix(vec3f(0.94,0.84,0.14),vec3f(0.98,0.12,0.032),smoothstep(0.72,1.,t));
    return mix(cold,warm,smoothstep(0.42,0.72,t));
}

// Contact attenuation near the static wall and a soft directional shadow.
fn wall_shade(p: vec3f) -> f32 {
    var shade = 1.;
    for (var i=0u; i<u32(frame.domain.x); i++) {
        let box = frame.baffles[i];
        let dist = max(box.xy-p.xz,p.xz-box.zw);
        let delta = (frame.domain.y-p.y)*vec2f(0.45,0.34);
        let projected = max(box.xy-p.xz,p.xz-box.zw-delta);
        let ambient = 0.76+0.24*smoothstep(0.,0.17,max(dist.x,dist.y));
        let direct = 0.55+0.45*smoothstep(-0.065,0.11,max(projected.x,projected.y));
        shade = min(shade,ambient*direct);
    }
    return shade;
}

fn water(v:Varying,pixel:f32) -> vec3f {
    let h = v.water.x;
    let speed = length(v.water.yz);
    let side = v.water.w>0.00001;
    let edge = min(v.p.xz,vec2f(frame.optics.x)-v.p.xz);
    let seam = min(edge.x,edge.y);
    let view = normalize(frame.eye.xyz-v.p);
    let n = normalize(v.normal * vec3f(1.32,1.,1.32));
    let facing = clamp(dot(n,view),0.,1.);
    let ray = refract(-view,n,0.7502);
    let path = h/max(0.22,-ray.y);
    let floor_p = clamp(v.p.xz+ray.xz*path,vec2f(0.),vec2f(frame.optics.x));
    let attenuation = exp(-vec3f(5.8,2.25,1.12)*path);
    let scatter = vec3f(0.001,0.108,0.295)*(0.78+0.30*n.y);
    let bed = tiled_floor(floor_p,pixel)*vec3f(0.32,1.22,1.14);
    let transmitted = mix(scatter,bed,attenuation);
    let fresnel = 0.069+0.87*pow(1.-facing,3.4);
    let reflected = sky(reflect(-view,n));
    let light = normalize(vec3f(-0.56,0.66,-0.50));
    let diffuse = 0.36 + 0.95*max(0.,dot(n,light));
    let fill = 0.76 + 0.45*smoothstep(-0.3,8.6,v.p.z-v.p.x*0.38);
    var color = mix(transmitted*diffuse*fill,reflected,fresnel);
    let crest = smoothstep(0.018,0.29,length(n.xz));
    color += vec3f(0.22,0.47,0.52)*crest*max(0.,dot(n,light));
    color *= (0.94+0.06*smoothstep(0.,0.14,seam));
    let contact = 1.-smoothstep(0.,pixel*1.5,seam);
    color += contact*vec3f(0.13,0.32,0.34);
    if side {
        let depth = max(0.,h-v.p.y);
        let side_n = normalize(vec2f(select(0.,1.,edge.x<edge.y),select(1.,0.,edge.x<edge.y)));
        let trans = exp(-depth*vec3f(9.0,4.8,2.4));
        color = (vec3f(0.003,0.078,0.18)+vec3f(0.028,0.36,0.42)*trans)*(0.78+0.22*side_n.y);
        color += vec3f(0.28,0.48,0.52)*(1.-smoothstep(0.,0.026,depth));
    }
    let mode = u32(frame.controls.y);
    if mode==1u || mode==2u {
        color = heat(select(h/1.2, speed/1.5,mode==2u)) * select(diffuse,0.57,side);
    } else if mode==3u && !side {
        color = mix(color,vec3f(0.002,0.025,0.061),0.80*grid(v.p.xz,pixel,frame.optics.y));
    }
    if !side {
        color = port(v.p.xz,pixel,color * wall_shade(v.p));
    }
    return color;
}

@fragment fn fragment(v:Varying) -> @location(0) vec4f {
    let footprint = fwidth(v.p.xz);
    let pixel = max(0.0001,0.5*(footprint.x+footprint.y));
    if v.kind==0u { return vec4f(bench(v.p),1.); }
    if v.kind==1u { return vec4f(deck(v,pixel),1.); }
    if v.kind>=3u { return vec4f(baffle(v,pixel),1.); }
    if v.water.x<=frame.domain.z { discard; }
    return vec4f(water(v,pixel),1.);
}
