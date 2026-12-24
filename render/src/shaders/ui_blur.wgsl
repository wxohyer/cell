// Shared Dual Kawase Blur + Progressive Layer Composite + Backdrop Blur + Liquid Glass shaders.
// Compatible with Desktop, WebGPU, and WebGL2 (zero storage buffers, uniform control flow derivatives).

struct BlurUniform {
    // (1.0 / src_width, 1.0 / src_height, offset_scale, mode)
    texel_params: vec4<f32>,
    // (start_radius, end_radius, angle_rad, max_radius)
    prog_params: vec4<f32>,
    // (dst_min_x, dst_min_y, dst_size_x, dst_size_y) in normalized [0..1] target UV space
    dst_rect: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u_blur: BlurUniform;

@group(0) @binding(1)
var linear_sampler: sampler;

@group(0) @binding(2)
var tex_src: texture_2d<f32>;

@group(0) @binding(3)
var tex_mip1: texture_2d<f32>;

@group(0) @binding(4)
var tex_mip2: texture_2d<f32>;

@group(0) @binding(5)
var tex_mip3: texture_2d<f32>;

struct FsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local_uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) idx: u32) -> FsOut {
    var out: FsOut;
    let x = f32((idx & 1u) << 1u);
    let y = f32(idx & 2u);
    out.uv = vec2<f32>(x, y);
    out.local_uv = out.uv;
    out.position = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    return out;
}

@vertex
fn vs_rect(@builtin(vertex_index) idx: u32) -> FsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let local_uv = corners[idx];
    let target_uv = u_blur.dst_rect.xy + local_uv * u_blur.dst_rect.zw;
    var out: FsOut;
    out.uv = target_uv;
    out.local_uv = local_uv;
    out.position = vec4<f32>(target_uv.x * 2.0 - 1.0, 1.0 - target_uv.y * 2.0, 0.0, 1.0);
    return out;
}

// 5-tap Dual Kawase downsample (linear premultiplied space), clamped to valid crop UV
// (dst_rect.xy = max_valid_uv) so stale pixels outside a sub-rect copy never bleed into mips.
@fragment
fn fs_downsample(in: FsOut) -> @location(0) vec4<f32> {
    let half_px = u_blur.texel_params.xy * (0.5 * u_blur.texel_params.z);
    let uv_max = max(u_blur.dst_rect.xy, u_blur.texel_params.xy);
    let c = clamp(in.uv, vec2<f32>(0.0), uv_max);
    var sum = textureSampleLevel(tex_src, linear_sampler, c, 0.0) * 4.0;
    sum += textureSampleLevel(tex_src, linear_sampler, clamp(in.uv - half_px, vec2<f32>(0.0), uv_max), 0.0);
    sum += textureSampleLevel(tex_src, linear_sampler, clamp(in.uv + half_px, vec2<f32>(0.0), uv_max), 0.0);
    sum += textureSampleLevel(tex_src, linear_sampler, clamp(in.uv + vec2<f32>(half_px.x, -half_px.y), vec2<f32>(0.0), uv_max), 0.0);
    sum += textureSampleLevel(tex_src, linear_sampler, clamp(in.uv + vec2<f32>(-half_px.x, half_px.y), vec2<f32>(0.0), uv_max), 0.0);
    return sum * 0.125;
}

// 8-tap Dual Kawase upsample (linear premultiplied space).
@fragment
fn fs_upsample(in: FsOut) -> @location(0) vec4<f32> {
    let d = u_blur.texel_params.xy * (0.5 * u_blur.texel_params.z);
    var sum = vec4<f32>(0.0);
    sum += textureSampleLevel(tex_src, linear_sampler, in.uv + vec2<f32>(-d.x * 2.0, 0.0), 0.0);
    sum += textureSampleLevel(tex_src, linear_sampler, in.uv + vec2<f32>(-d.x, d.y), 0.0) * 2.0;
    sum += textureSampleLevel(tex_src, linear_sampler, in.uv + vec2<f32>(0.0, d.y * 2.0), 0.0);
    sum += textureSampleLevel(tex_src, linear_sampler, in.uv + vec2<f32>(d.x, d.y), 0.0) * 2.0;
    sum += textureSampleLevel(tex_src, linear_sampler, in.uv + vec2<f32>(d.x * 2.0, 0.0), 0.0);
    sum += textureSampleLevel(tex_src, linear_sampler, in.uv + vec2<f32>(d.x, -d.y), 0.0) * 2.0;
    sum += textureSampleLevel(tex_src, linear_sampler, in.uv + vec2<f32>(0.0, -d.y * 2.0), 0.0);
    sum += textureSampleLevel(tex_src, linear_sampler, in.uv + vec2<f32>(-d.x, -d.y), 0.0) * 2.0;
    return sum / 12.0;
}

fn sample_pyramid(uv: vec2<f32>, level: f32) -> vec4<f32> {
    let clamped = clamp(level, 0.0, 3.0);
    let c0 = textureSampleLevel(tex_src, linear_sampler, uv, 0.0);
    let c1 = textureSampleLevel(tex_mip1, linear_sampler, uv, 0.0);
    let c2 = textureSampleLevel(tex_mip2, linear_sampler, uv, 0.0);
    let c3 = textureSampleLevel(tex_mip3, linear_sampler, uv, 0.0);
    let w01 = mix(c0, c1, clamp(clamped, 0.0, 1.0));
    let w12 = mix(c1, c2, clamp(clamped - 1.0, 0.0, 1.0));
    let w23 = mix(c2, c3, clamp(clamped - 2.0, 0.0, 1.0));
    if (clamped < 1.0) {
        return w01;
    }
    if (clamped < 2.0) {
        return w12;
    }
    return w23;
}

// Single-pass Uniform or Progressive blur layer composite.
// Uses `in.local_uv` so progressive blur gradients span the actual layer bounds,
// and logarithmic Gaussian-scale mapping so radius 0..32px transitions monotonically from crisp to silky.
@fragment
fn fs_composite_layer(in: FsOut) -> @location(0) vec4<f32> {
    let mode = u_blur.texel_params.w;
    var radius = u_blur.prog_params.x;
    if (mode > 0.5) {
        let ang = u_blur.prog_params.z;
        let dir = vec2<f32>(sin(ang), -cos(ang));
        let t = clamp(dot(in.local_uv - vec2<f32>(0.5), dir) + 0.5, 0.0, 1.0);
        radius = mix(u_blur.prog_params.x, u_blur.prog_params.y, t);
    }
    let level = clamp(log2(1.0 + max(radius, 0.0) * 0.42), 0.0, 3.0);
    return sample_pyramid(in.uv, level);
}

@fragment
fn fs_blit(in: FsOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(tex_src, linear_sampler, in.uv, 0.0);
}
