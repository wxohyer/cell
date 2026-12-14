// Per-vertex loads keep the pipeline compatible with devices without vertex storage buffers.
struct Frame {
    projection: mat4x4f,
    model: mat4x4f,
    tint: vec4f,
    baffle: vec4f,
    params: vec4f,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var field: texture_2d<f32>;

struct Output {
    @builtin(position) clip: vec4f,
    @location(0) normal: vec3f,
    @location(1) water: vec3f,
    @location(2) @interpolate(flat) wall: u32,
}

// Negative depths encode solid cells. Zero is open, dry ground.
fn sample_cell(q: vec2i) -> vec2f {
    let h=textureLoad(field,clamp(q,vec2i(0),vec2i(i32(frame.params.x)-1)),0).x;
    return vec2f(max(h,0.),select(0.,1.,h<0.));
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
    v.clip=frame.projection*frame.model*vec4f(p,1.);
    v.normal=(frame.model*vec4f(v.normal,0.)).xyz;
    return v;
}

@fragment fn fragment(v:Output)->@location(0) vec4f {
    let normal=normalize(v.normal);
    let sun=normalize(vec3f(-0.42,0.78,-0.39));
    let diffuse=max(0.,dot(normal,sun));
    let h=v.water.x;
    var color:vec3f;
    if v.wall!=0u {
        color=vec3f(0.5,0.62,0.7)*(0.32+0.72*diffuse);
    } else {
        if h<=frame.params.z {discard;}
        let deep=vec3f(0.006,0.12,0.29);
        let shallow=vec3f(0.012,0.68,0.73);
        color=mix(shallow,deep,1.-exp(-h*1.5))*(0.55+0.7*diffuse);
        let light=normalize(vec3f(-0.18,0.97,-0.12));
        color+=vec3f(0.59,0.82,0.91)*pow(max(0.,dot(normal,light)),86.);
        color+=vec3f(0.17,0.4,0.46)*smoothstep(0.008,0.3,length(normal.xz));
        if v.water.z>0.00001 {
            let depth=max(0.,h-v.water.y);
            color=mix(vec3f(0.018,0.44,0.56),deep,1.-exp(-depth*4.));
        }
    }
    return vec4f(color*frame.tint.rgb,1.);
}
