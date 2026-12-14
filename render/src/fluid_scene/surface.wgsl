// Per-vertex loads keep the pipeline compatible with devices without vertex storage buffers.
struct Frame {
    model: mat4x4f,
    tint: vec4f,
    baffle: vec4f,
    params: vec4f,
    color_opacity: vec4f,
    absorption_roughness: vec4f,
    refraction_scale: vec4f,
}
@group(1) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(1) var field: texture_2d<f32>;

struct Output {
    @builtin(position) clip: vec4f,
    @location(3) world: vec3f,
    @location(0) normal: vec3f,
    @location(1) water: vec3f,
    @location(2) @interpolate(flat) wall: u32,
    @location(4) foam: f32,
}

// Negative depths encode solid cells. Zero is open, dry ground.
fn sample_cell(q: vec2i) -> vec3f {
    let raw=textureLoad(field,clamp(q,vec2i(0),vec2i(i32(frame.params.x)-1)),0).xy;
    return vec3f(max(raw.x,0.),select(0.,1.,raw.x<0.),raw.y);
}

@vertex fn vertex(@builtin(vertex_index) id: u32) -> Output {
    let n=u32(frame.params.x);
    let stride=n+2u;
    let idx=array<u32,6>(0,2,1,1,2,3)[id%6u];
    let corner=vec2u(idx%2u,idx/2u);
    let block=id/6u;
    var v:Output;
    var p:vec3f;
    if block < stride*stride {
        // Additional edge ring closes the wet sides down to the floor.
        let ij=vec2i(vec2u(block%stride,block/stride)+corner)-vec2i(1);
        let q=clamp(ij,vec2i(0),vec2i(i32(n)));
        let skirt=any(ij!=q);
        let a=sample_cell(q-vec2i(1,1));
        let b=sample_cell(q-vec2i(0,1));
        let c=sample_cell(q-vec2i(1,0));
        let d=sample_cell(q);
        let sum=a+b+c+d;
        let h=sum.x/max(4.-sum.y,1.);
        let heights=vec4f(a.x,b.x,c.x,d.x)+h*vec4f(a.y,b.y,c.y,d.y);
        let slope=vec2f(heights.y+heights.w-heights.x-heights.z,heights.z+heights.w-heights.x-heights.y);
        let dx=frame.params.y/f32(n);
        p=vec3f(f32(q.x)*dx,select(h,0.,skirt),f32(q.y)*dx);
        v.normal=vec3f(-slope.x,2.*dx,-slope.y);
        v.water=vec3f(h,p.y,select(0.,1.,skirt));
        v.foam = sum.z / max(4. - sum.y, 1.);
    } else {
        let face=block-stride*stride;
        let st=vec2f(corner);
        let w=f32(face%2u);
        var unit=vec3f(st.x,w,st.y);
        var normal=vec3f(0.,1.,0.);
        if face>=4u {
            unit=vec3f(st,w);
            normal=vec3f(0.,0.,1.);
        } else if face>=2u {
            unit=vec3f(w,st);
            normal=vec3f(1.,0.,0.);
        }
        p=mix(vec3f(frame.baffle.x,0.,frame.baffle.y),vec3f(frame.baffle.z,frame.params.w,frame.baffle.w),unit);
        v.normal=normal*(2.*w-1.);
        v.wall=1u;
    }
    p-=vec3f(0.5,0.,0.5)*frame.params.y;
    v.world=(frame.model*vec4f(p,1.)).xyz;
    v.clip=camera.view_projection*vec4f(v.world,1.);
    v.normal=(frame.model*vec4f(v.normal,0.)).xyz;
    return v;
}

// The color and depth pair is frozen after opaque models and baffles. We
// never read either of the attachments currently being written.
@group(2) @binding(0) var background: texture_2d<f32>;
@group(2) @binding(1) var scene_z: texture_depth_2d;
@group(2) @binding(3) var background_sampler: sampler;

fn eye_ray(v: Output) -> vec3f {
    if camera.eye.w==0. { return -camera.forward.xyz; }
    return normalize(camera.eye.xyz-v.world);
}
fn water_normal(v: Output) -> vec3f {
    let side=cross(dpdy(v.world),dpdx(v.world));
    if v.water.z>0.0001 {
        return normalize(side);
    }
    return normalize(v.normal);
}

fn reflected_sky(ray:vec3f, rough:f32) -> vec3f {
    if camera.studio.x>0. {
        return textureSampleLevel(studio_radiance,studio_sampler,studio_direction(ray),rough*6.).rgb*camera.studio.x;
    }
    // Procedural sky and softbox in the standalone preview (no HDR probe).
    let elevation=clamp(ray.y,0.,1.);
    let sky=mix(vec3f(2.72,3.48,4.10),vec3f(0.055,0.15,0.36),smoothstep(0.,0.84,elevation));
    let softness=rough*rough;
    let light=normalize(vec3f(-0.43,0.63,-0.64));
    let lobe=pow(clamp(dot(ray,light),0.,1.),mix(72.,4.,softness));
    let strip=(ray.y+ray.x*0.13-0.57)/(0.058+0.28*softness);
    let panel=exp(-strip*strip)*smoothstep(0.,0.55,-ray.z);
    return sky + vec3f(5.2,6.4,7.)*(lobe+0.6*panel)/(1.+10.*softness);
}

fn direct(v:Output, n:vec3f, eye:vec3f, rough:f32) -> vec3f {
    var sum=vec3f(0.);
    let power=mix(240.,6.,rough*rough);
    // The scene light buffer also contains GPU-generated fire emitters.
    for(var i=0u;i<u32(camera.settings.z);i++) {
        let light=camera.lights[i];
        if light.color_intensity.w<=0. {continue;}
        var dir=-light.direction_range.xyz;
        var strength=light.color_intensity.w;
        if light.position_kind.w!=0. {
            let to_light=light.position_kind.xyz-v.world;
            let d2=max(dot(to_light,to_light),1e-5);
            dir=to_light*inverseSqrt(d2);
            strength/=max(d2,0.04);
            let range=light.direction_range.w;
            if range>0. {
                let ratio=d2/(range*range);
                strength*=max(1.-ratio*ratio,0.);
            }
            if light.position_kind.w==2. {
                strength*=clamp((dot(-dir,light.direction_range.xyz)-light.cone.y)/max(0.0001,light.cone.x-light.cone.y),0.,1.);
            }
        }
        let h=eye+dir;
        let nh=clamp(dot(n,h)*inverseSqrt(max(dot(h,h),1e-8)),0.,1.);
        let spec=(power+2.)*0.0033*pow(nh,power);
        sum+=light.color_intensity.rgb*strength*max(0.,dot(n,dir))*(spec+frame.color_opacity.rgb*0.045);
    }
    return sum;
}

fn compose(v:Output, n:vec3f, eye:vec3f, behind:vec3f, path:f32) -> vec4f {
    let rough=frame.absorption_roughness.w;
    let cosine=clamp(abs(dot(n,eye)),0.,1.);
    // Schlick at an air/water interface, n = 1.333. Rough water retains a
    // wider but dimmer grazing lobe. Optical path is in world metres.
    let f=0.02037+(0.97963-0.52*rough)*pow(1.-cosine,5.);
    let sky=reflected_sky(reflect(-eye,n),rough);
    let opacity=frame.color_opacity.w;
    let transmittance=exp(-frame.absorption_roughness.rgb*path);
    let base=frame.color_opacity.rgb;
    let shallow=mix(behind,base,opacity);
    var body=mix(base*0.58,shallow,transmittance);
    var reflected=sky*f;
    if v.water.z>0.0001 {
        // The side of the pool is a cut through the water column. Both
        // sunlight and sky fill fall off below the local free surface.
        let below=max(v.water.x-v.water.y,0.)*frame.refraction_scale.y;
        body*=exp(-(frame.absorption_roughness.rgb+vec3f(2.,1.45,0.75))*below);
        reflected*=0.15*exp(-2.2*below);
    } else {
        // Shade small waves by their actual slope, with a broad key and
        // forward scatter on steep faces. A level tank has no such highlights.
        let slope=length(n.xz);
        let facing=dot(n.xz,vec2f(-0.79,-0.61))/max(slope,0.0001);
        let crest=smoothstep(0.001,0.15,slope)*(1.-0.6*rough);
        body*=1.+0.58*facing*crest;
        reflected+=vec3f(0.19,0.37,0.40)*crest*(0.64+0.54*facing);
    }
    var water=body*(1.-f)+reflected+direct(v,n,eye,rough);
    if v.water.z <= 0.0001 && v.foam > 0.01 {
        // Entrained air replaces part of the specular lobe. Wet depth,
        // silhouette and alpha retain their original meaning.
        let light = 0.55 + 0.25*clamp(n.y,0.,1.);
        water = mix(water,vec3f(0.93,0.98,1.)*light+0.32*reflected,v.foam);
    }
    let wet=smoothstep(frame.params.z,0.018,v.water.x);
    let coast=1.-smoothstep(0.005,0.063,v.water.x);
    let rim=vec3f(0.04,0.12,0.14)*coast;
    let result=mix(behind,(water+rim)*frame.tint.rgb,clamp(frame.tint.a*wet,0.,1.));
    return vec4f(result,1.);
}

// No snapshot or mip chain on Low. The baffles use this pipeline on all
// tiers so that they are visible through the water and can occlude it.
@fragment fn simple(v:Output)->@location(0) vec4f {
    let n=water_normal(v);
    if v.wall!=0u {
        let sun=normalize(vec3f(-0.42,0.78,-0.39));
        return vec4f(vec3f(0.5,0.62,0.7)*(0.32+0.72*max(0.,dot(n,sun))),1.);
    }
    if v.water.x<=frame.params.z {discard;}
    let eye=eye_ray(v);
    let path=v.water.x*frame.refraction_scale.y/max(0.33,abs(dot(eye,n)));
    return compose(v,n,eye,frame.color_opacity.rgb*0.76,path);
}

fn unproject(pixel:vec2f,z:f32,rect:vec4f) -> vec3f {
    let uv=(pixel-rect.xy)/rect.zw;
    let h=camera.inverse*vec4f(2.*uv.x-1.,1.-2.*uv.y,z,1.);
    return h.xyz/max(h.w,0.000001);
}

@fragment fn surface(v:Output)->@location(0) vec4f {
    let n=water_normal(v);
    if v.water.x<=frame.params.z {discard;}
    let eye=eye_ray(v);
    let dims=vec2f(textureDimensions(scene_z));
    let rect=select(vec4f(0.,0.,dims),camera.content_rect,camera.content_rect.w>0.);
    let pixel=v.clip.xy;
    let depth=textureLoad(scene_z,vec2i(pixel),0);
    let rough=frame.absorption_roughness.w;
    let levels=textureNumLevels(background)-1u;
    let lod=rough*rough*f32(levels)*0.7;
    let incident=refract(-eye,faceForward(n,-eye,n),1./1.333);
    let thickness=v.water.x*frame.refraction_scale.y;
    var path=thickness/max(abs(incident.y),0.25);
    if depth<1. {
        path=min(path,length(unproject(pixel,depth,rect)-v.world));
    }
    let raw=textureLoad(background,vec2i(pixel),0).rgb;
    var behind=raw;
    let bend=frame.refraction_scale.x;
    if bend>0. && path>0.0001 {
        // Balanced projects the refracted endpoint once. High traverses
        // the bounded segment to catch a submerged obstacle before the bed.
        let count=select(1u,8u,levels>0u);
        for(var i=1u;i<=count;i++) {
            let t=f32(i)*path/f32(count);
            let clip=camera.view_projection*vec4f(v.world+incident*t,1.);
            if clip.w<=0. { break; }
            let ndc=clip.xyz/clip.w;
            let point=rect.xy+(ndc.xy*vec2f(0.5,-0.5)+0.5)*rect.zw;
            let sample_at=mix(pixel,point,bend);
            let border=min(sample_at-rect.xy,rect.xy+rect.zw-sample_at);
            let edge=min(border.x,border.y);
            if edge<1. || ndc.z<=0. || ndc.z>1. {break;}
            let z=textureLoad(scene_z,vec2i(sample_at),0);
            // Do not pull a foreground object across the wet silhouette.
            if z<=v.clip.z+1e-6 || (z>=1. && depth<1.) {break;}
            if z<1. && ndc.z<z && i<count { continue; }
            let hit=textureSampleLevel(background,background_sampler,sample_at/dims,lod).rgb;
            behind=mix(raw,hit,smoothstep(1.,6.,edge));
            if z<1. {
                path=min(path,length(unproject(sample_at,z,rect)-v.world));
            }
            break;
        }
    }
    return compose(v,n,eye,behind,path);
}

struct Marker {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}
@vertex fn marker_vertex(@builtin(vertex_index) id:u32,@location(0) p:vec3f)->Marker {
    let q=array<vec2f,6>(vec2f(-1.,-1.),vec2f(1.,-1.),vec2f(-1.,1.),vec2f(-1.,1.),vec2f(1.,-1.),vec2f(1.,1.))[id];
    let right=normalize(camera.inverse[0].xyz);
    let up=normalize(camera.inverse[1].xyz);
    let center=(frame.model*vec4f(p+vec3f(0.,0.022,0.),1.)).xyz;
    let point=center+(q.x*right+q.y*up)*0.038*frame.refraction_scale.y;
    return Marker(camera.view_projection*vec4f(point,1.),q);
}
@fragment fn marker_fragment(v:Marker)->@location(0) vec4f {
    let r=length(v.uv);
    if r>1. {discard;}
    return vec4f(mix(vec3f(2.2,1.64,0.42),vec3f(0.96,0.43,0.04),smoothstep(0.45,0.96,r)),1.);
}
