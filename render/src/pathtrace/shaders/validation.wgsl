// 只归约发布所需的校验事实；原始像素和 guide 仍由完整快照读取。
struct Pixel {
    sum:vec4<f32>, count:vec4<u32>, catcher:vec4<f32>,
    albedo:vec4<f32>, normal:vec4<f32>, compensation:vec4<f32>,
}
struct ValidationParameters { image:vec4<u32>, mode:vec4<u32> }
struct ValidationSummary {
    visited:atomic<u32>, min_spp:atomic<u32>, max_spp:atomic<u32>,
    invalid_samples:atomic<u32>, diagnostics:atomic<u32>, flags:atomic<u32>,
    first_bad:atomic<u32>, reserved:atomic<u32>,
}
@group(0) @binding(0) var<uniform> validation:ValidationParameters;
@group(0) @binding(1) var<storage,read> validation_pixels:array<Pixel>;
@group(0) @binding(2) var<storage,read_write> summary:ValidationSummary;

var<workgroup> visited:array<u32,64>;
var<workgroup> min_spp:array<u32,64>;
var<workgroup> max_spp:array<u32,64>;
var<workgroup> invalid_samples:array<u32,64>;
var<workgroup> diagnostics:array<u32,64>;
var<workgroup> flags:array<u32,64>;
var<workgroup> first_bad:array<u32,64>;

fn validation_finite(v:vec4<f32>)->bool {
    return all((bitcast<vec4<u32>>(v)&vec4<u32>(0x7fffffffu))<vec4<u32>(0x7f800000u));
}

@compute @workgroup_size(64)
fn validate_main(@builtin(global_invocation_id) id:vec3<u32>,
                 @builtin(local_invocation_index) lane:u32) {
    visited[lane]=0u;min_spp[lane]=0xffffffffu;max_spp[lane]=0u;
    invalid_samples[lane]=0u;diagnostics[lane]=0u;flags[lane]=0u;
    first_bad[lane]=0xffffffffu;
    let index=validation.mode.w+id.x;
    if id.x<arrayLength(&validation_pixels) && index<validation.image.x*validation.image.y {
        let pixel=validation_pixels[id.x];
        visited[lane]=1u;
        var spp=0u;
        if pixel.count.y==validation.image.z {
            spp=pixel.count.x;
            // 逐像素上限是 255，总像素上限是 2^24，求和不会溢出 u32。
            invalid_samples[lane]=min(pixel.count.z,255u);
            diagnostics[lane]=pixel.count.w;
            if pixel.count.z>255u {flags[lane]|=2u;}
        } else {flags[lane]|=1u;}
        min_spp[lane]=spp;max_spp[lane]=spp;
        if spp!=validation.image.w {flags[lane]|=4u;}
        if !validation_finite(pixel.compensation) {flags[lane]|=8u;}
        if !validation_finite(pixel.sum) {flags[lane]|=128u;}
        let scale=select(0.0,1.0/f32(spp),spp>0u);
        let mean=pixel.sum*scale;
        // 与 CPU 完整快照使用相同的 guide/receiver 范围和容差。
        if validation.mode.x==0u {
            let albedo=pixel.albedo*scale;
            let normal=pixel.normal.xyz*scale;
            let coverage=albedo.w;
            if !validation_finite(albedo) || !validation_finite(vec4<f32>(normal,0.0))
                || !(coverage>=0.0 && coverage<=1.000001)
                || !all(albedo.xyz>=vec3<f32>(0.0))
                || !all(albedo.xyz<=vec3<f32>(coverage+1e-6))
                || !all(abs(normal)<=vec3<f32>(coverage+1e-6)) {
                flags[lane]|=16u;
            }
            if validation.mode.y!=0u && abs(coverage-mean.w)>1e-6 {flags[lane]|=32u;}
            if validation.mode.z!=0u {
                let catcher=pixel.catcher.xyz*scale;
                if !validation_finite(vec4<f32>(catcher,mean.w))
                    || !all(catcher>=vec3<f32>(0.0)) || catcher.y>catcher.x
                    || !(mean.w>=0.0 && mean.w<=1.000001)
                    || catcher.z>max(1.0-mean.w,0.0)+1e-6 {flags[lane]|=64u;}
            }
        }
        if flags[lane]!=0u || diagnostics[lane]!=0u || invalid_samples[lane]!=0u {
            first_bad[lane]=index;
        }
    }
    workgroupBarrier();
    // 先在工作组内合并，避免每个像素争用同一组全局原子量。
    for(var stride=32u;stride>0u;stride/=2u) {
        if lane<stride {
            visited[lane]+=visited[lane+stride];
            min_spp[lane]=min(min_spp[lane],min_spp[lane+stride]);
            max_spp[lane]=max(max_spp[lane],max_spp[lane+stride]);
            invalid_samples[lane]+=invalid_samples[lane+stride];
            diagnostics[lane]|=diagnostics[lane+stride];
            flags[lane]|=flags[lane+stride];
            first_bad[lane]=min(first_bad[lane],first_bad[lane+stride]);
        }
        workgroupBarrier();
    }
    if lane==0u {
        atomicAdd(&summary.visited,visited[0]);
        atomicMin(&summary.min_spp,min_spp[0]);
        atomicMax(&summary.max_spp,max_spp[0]);
        atomicAdd(&summary.invalid_samples,invalid_samples[0]);
        atomicOr(&summary.diagnostics,diagnostics[0]);
        atomicOr(&summary.flags,flags[0]);
        atomicMin(&summary.first_bad,first_bad[0]);
    }
}
