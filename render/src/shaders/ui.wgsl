struct ScreenUniform {
    size: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> screen: ScreenUniform;

@group(1) @binding(0)
var glyph_texture: texture_2d<f32>;

@group(1) @binding(1)
var glyph_sampler: sampler;

struct TextureInfo {
    scale: vec2<f32>;
    offset: vec2<f32>;
};

struct TextureInfoBuffer {
    data: array<TextureInfo>,
};

@group(2) @binding(0)
var image_atlas: texture_2d<f32>;

@group(2) @binding(1)
var image_sampler: sampler;

@group(2) @binding(2)
var<storage, read> texture_infos: TextureInfoBuffer;

struct VSIn {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) mode: f32,
    @location(4) clip_min: vec2<f32>,
    @location(5) clip_max: vec2<f32>,
    @location(6) data: vec4<f32>,
};

struct VSOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) mode: f32,
    @location(3) clip_min: vec2<f32>,
    @location(4) clip_max: vec2<f32>,
    @location(5) data: vec4<f32>,
    @location(6) screen_pos: vec2<f32>,
};

@vertex
fn vs_main(input: VSIn) -> VSOut {
    let ndc = vec2<f32>(
        (input.position.x / screen.size.x) * 2.0 - 1.0,
        1.0 - (input.position.y / screen.size.y) * 2.0,
    );
    var out: VSOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.color = input.color;
    out.uv = input.uv;
    out.mode = input.mode;
    out.clip_min = input.clip_min;
    out.clip_max = input.clip_max;
    out.data = input.data;
    out.screen_pos = input.position;
    return out;
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> vec3<f32> {
    let hue = fract(h);
    let c = v * s;
    let h6 = hue * 6.0;
    let x = c * (1.0 - abs(h6 % 2.0 - 1.0));
    var rgb = vec3<f32>(0.0, 0.0, 0.0);
    if (h6 < 1.0) {
        rgb = vec3<f32>(c, x, 0.0);
    } else if (h6 < 2.0) {
        rgb = vec3<f32>(x, c, 0.0);
    } else if (h6 < 3.0) {
        rgb = vec3<f32>(0.0, c, x);
    } else if (h6 < 4.0) {
        rgb = vec3<f32>(0.0, x, c);
    } else if (h6 < 5.0) {
        rgb = vec3<f32>(x, 0.0, c);
    } else {
        rgb = vec3<f32>(c, 0.0, x);
    }
    let m = v - c;
    return rgb + vec3<f32>(m, m, m);
}

@fragment
fn fs_main(input: VSOut) -> @location(0) vec4<f32> {
    if (
        input.screen_pos.x < input.clip_min.x || input.screen_pos.x > input.clip_max.x ||
        input.screen_pos.y < input.clip_min.y || input.screen_pos.y > input.clip_max.y
    ) {
        discard;
    }

    if (input.mode > 4.5) {
        let index = u32(max(input.data.x, 0.0));
        let count = texture_infos.data.length();
        if (count == 0u) {
            return vec4<f32>(0.0, 0.0, 0.0, 0.0);
        }
        let clamped = min(index, count - 1u);
        let info = texture_infos.data[clamped];
        let uv = input.uv * info.scale + info.offset;
        let sample = textureSample(image_atlas, image_sampler, uv);
        return sample * input.color;
    }

    if (input.mode > 3.5) {
        let t = clamp(input.uv.x, 0.0, 1.0);
        let hsv = hsv_to_rgb(input.data.x, input.data.y, input.data.z);
        return vec4<f32>(hsv, t);
    }

    if (input.mode > 2.5) {
        let hue = clamp(input.uv.x, 0.0, 1.0);
        let rgb = hsv_to_rgb(hue, 1.0, 1.0);
        let alpha = clamp(input.data.x, 0.0, 1.0);
        return vec4<f32>(rgb, alpha);
    }

    if (input.mode > 1.5) {
        let saturation = clamp(input.uv.x, 0.0, 1.0);
        let value = clamp(1.0 - input.uv.y, 0.0, 1.0);
        let rgb = hsv_to_rgb(input.data.x, saturation, value);
        let alpha = clamp(input.data.y, 0.0, 1.0);
        return vec4<f32>(rgb, alpha);
    }

    if (input.mode > 0.5) {
        let alpha = textureSample(glyph_texture, glyph_sampler, input.uv).r;
        return vec4<f32>(input.color.rgb, input.color.a * alpha);
    }
    return input.color;
}
