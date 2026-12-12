// Dual-mode random sampler:
// - Mode 0 (`CounterHash`): Decorrelated PCG4D.
// - Mode 1 (`Sobol`): Laine-Karras Owen-scrambled 4D Sobol + 64x64 Blue-Noise screen-space dither.

const SOBOL_FACTOR: f32 = 5.960464477539063e-8; // 1.0 / 16777216.0

const SOBOL_DIR_1 = array<u32, 32>(
    0x80000000u, 0xc0000000u, 0xa0000000u, 0xf0000000u,
    0x88000000u, 0xcc000000u, 0xaa000000u, 0xff000000u,
    0x80800000u, 0xc0c00000u, 0xa0a00000u, 0xf0f0f000u,
    0x88880000u, 0xcccc0000u, 0xaaaa0000u, 0xffff0000u,
    0x80008000u, 0xc000c000u, 0xa000a000u, 0xf000f000u,
    0x88008800u, 0xcc00cc00u, 0xaa00aa00u, 0xff00ff00u,
    0x80808080u, 0xc0c0c0c0u, 0xa0a0a0a0u, 0xf0f0f0f0u,
    0x88888888u, 0xccccccccu, 0xaaaaaaaau, 0xffffffffu
);

const SOBOL_DIR_2 = array<u32, 32>(
    0x80000000u, 0xc0000000u, 0x60000000u, 0x90000000u,
    0xe8000000u, 0x5c000000u, 0x8e000000u, 0xc5000000u,
    0x68800000u, 0x9cc00000u, 0xee600000u, 0x55900000u,
    0x80680000u, 0xc09c0000u, 0x60ee0000u, 0x90550000u,
    0xe8808000u, 0x5cc0c000u, 0x8e606000u, 0xc5909000u,
    0x6868e800u, 0x9c9c5c00u, 0xeeee8e00u, 0x5555c500u,
    0x8000e880u, 0xc0005cc0u, 0x60008e60u, 0x9000c590u,
    0xe8006868u, 0x5c009c9cu, 0x8e00eeeeu, 0xc5005555u
);

// Dimension four: x^3 + x + 1, initial numerators (1, 1, 5).
// The leading bits of the first two direction numbers are (1, 0),
// versus (1, 1) in dimension three. Four draws cover all four
// opacity/light quadrants even after nested scrambling.
const SOBOL_DIR_3 = array<u32, 32>(
    0x80000000u, 0x40000000u, 0xa0000000u, 0xd0000000u,
    0xe8000000u, 0x64000000u, 0x22000000u, 0x91000000u,
    0x4a800000u, 0xb7400000u, 0xc9a00000u, 0xf4900000u,
    0x68080000u, 0x24040000u, 0x820a0000u, 0x410d0000u,
    0xa28e8000u, 0xd3464000u, 0xeba22000u, 0x65991000u,
    0x228ca800u, 0x934f7400u, 0x4ba69a00u, 0xb5924900u,
    0xca800080u, 0xf7400040u, 0x69a000a0u, 0x249000d0u,
    0x800800e8u, 0x40040064u, 0xa00a0022u, 0xd00d0091u
);

const RNG_DIM_CAMERA: u32 = 0u;
const RNG_DIM_ALPHA: u32 = 1u;
const RNG_DIM_MEDIUM: u32 = 2u;
const RNG_DIM_NEE_SELECT: u32 = 3u;
const RNG_DIM_NEE_UV: u32 = 4u;
const RNG_DIM_LOBE: u32 = 5u;
const RNG_DIM_BSDF: u32 = 6u;
const RNG_DIM_ROULETTE: u32 = 7u;

var<private> rng_pcg_state: vec4<u32>;
var<private> rng_path_idx: u32;
var<private> rng_bounce_idx: u32;
var<private> rng_pixel_seed: u32;
var<private> rng_alpha_used: bool;
var<private> rng_use_sobol: bool;
var<private> rng_blue_dither: vec4<f32>;

fn pcg4d_step(v: ptr<function, vec4<u32>>) -> vec4<u32> {
    var s = *v * 1664525u + 1013904223u;
    s = s + s.yzxy * s.wxyz;
    s = s ^ (s >> vec4<u32>(16u));
    s = s + s.yzxy * s.wxyz;
    *v = s;
    return s;
}

fn murmur_hash(x_in: u32) -> u32 {
    var x = x_in;
    x ^= x >> 16u;
    x *= 0x85ebca6bu;
    x ^= x >> 13u;
    x *= 0xc2b2ae35u;
    x ^= x >> 16u;
    return x;
}

fn lk_scramble_u32(x_in: u32, seed: u32) -> u32 {
    var x = reverseBits(x_in) + seed;
    x ^= x * 0x6c50b47cu;
    x ^= x * 0xb82f1e52u;
    x ^= x * 0xc7afe638u;
    x ^= x * 0x8d22f6e6u;
    return reverseBits(x);
}

fn sobol_eval(index: u32, dirs: array<u32, 32>) -> u32 {
    var v = 0u;
    var idx = index;
    var bit = 0u;
    while idx != 0u && bit < 32u {
        if (idx & 1u) != 0u {
            v ^= dirs[bit];
        }
        idx = idx >> 1u;
        bit += 1u;
    }
    return v;
}

fn rng_init(seed: u32, pixel: vec2<u32>, sample_index: u32, sampling_mode: u32) {
    rng_path_idx = sample_index;
    rng_bounce_idx = 0u;
    rng_alpha_used = false;
    rng_use_sobol = sampling_mode != 0u;
    var s = vec4<u32>(
        pixel.x ^ (seed * 747796405u),
        pixel.y ^ (sample_index * 2891336453u),
        sample_index + 1u,
        seed ^ 0x9e3779b9u,
    );
    _ = pcg4d_step(&s);
    rng_pcg_state = s;
    if rng_use_sobol {
        // Scramble per pixel, stable across samples and dispatches. The dither
        // tile alone would repeat every 64 pixels in both screen directions.
        rng_pixel_seed = murmur_hash(seed ^ murmur_hash(pixel.y * params.dims_tile.x + pixel.x));
        let bn_coord = vec2<i32>(pixel % vec2<u32>(64u));
        rng_blue_dither = textureLoad(blue_noise_tex, bn_coord, 0);
    }
}

fn rng_next_bounce() {
    rng_bounce_idx += 1u;
    rng_alpha_used = false;
}

fn rng_counter4(effect: u32) -> vec4<f32> {
    var s = rng_pcg_state ^ vec4<u32>(effect * 0x9e3779b9u, rng_bounce_idx * 0x85ebca6bu, 0u, 0u);
    let out = pcg4d_step(&s);
    rng_pcg_state = s;
    return vec4<f32>(out >> vec4<u32>(8u)) * SOBOL_FACTOR;
}

fn rng_sobol4(dimension: u32) -> vec4<f32> {
    let dim_seed = murmur_hash(
        murmur_hash(rng_bounce_idx * 31u + dimension) ^ rng_pixel_seed
    );
    let shuffled = lk_scramble_u32(rng_path_idx, dim_seed);
    // Dimension one has direction numbers 1/2, 1/4, 1/8, ...
    let s1 = lk_scramble_u32(reverseBits(shuffled), dim_seed ^ 0x1b873593u);
    let s2 = lk_scramble_u32(sobol_eval(shuffled, SOBOL_DIR_1), dim_seed ^ 0xcc9e2d51u);
    let s3 = lk_scramble_u32(sobol_eval(shuffled, SOBOL_DIR_2), dim_seed ^ 0x52dce729u);
    let s4 = lk_scramble_u32(sobol_eval(shuffled, SOBOL_DIR_3), dim_seed ^ 0x38495ab5u);
    return vec4<f32>(vec4<u32>(s1, s2, s3, s4) >> vec4<u32>(8u)) * SOBOL_FACTOR;
}

fn rng_sample4(effect: u32) -> vec4<f32> {
    if !rng_use_sobol {
        return rng_counter4(effect);
    }
    let base = rng_sobol4(effect);
    // The per-pixel scramble already decorrelates camera rays. An additive
    // screen shift would split the pixel's aligned Sobol subcells.
    if effect == RNG_DIM_CAMERA {
        return base;
    }
    let rot = f32(rng_bounce_idx * 8u + effect) * 0.61803398875;
    return fract(base + fract(rng_blue_dither + vec4<f32>(rot)));
}

fn rand1(effect: u32) -> f32 {
    return clamp(rng_sample4(effect).x, 0.0, 0.99999994);
}

// Closest-hit and shadow queries can test several Blend surfaces in one
// bounce. A fixed phase shift of the same Sobol draw biases layer coverage.
fn rand_alpha() -> f32 {
    if !rng_use_sobol || rng_alpha_used {
        return rng_counter4(RNG_DIM_ALPHA).x;
    }
    rng_alpha_used = true;
    return rng_sobol4(RNG_DIM_NEE_UV).z;
}

// Share one unshifted Sobol point per bounce: xy samples the emitter,
// z tests the first Blend surface, w selects the light. A screen shift
// would split the strata at the opacity and light selection thresholds.
fn rand_light() -> vec3<f32> {
    if rng_use_sobol {
        return rng_sobol4(RNG_DIM_NEE_UV).xyw;
    }
    let pick = rng_counter4(RNG_DIM_NEE_SELECT).x;
    return vec3<f32>(rng_counter4(RNG_DIM_NEE_UV).xy, pick);
}

fn rand2(effect: u32) -> vec2<f32> {
    return clamp(rng_sample4(effect).xy, vec2<f32>(0.0), vec2<f32>(0.99999994));
}

fn rand3(effect: u32) -> vec3<f32> {
    return clamp(rng_sample4(effect).xyz, vec3<f32>(0.0), vec3<f32>(0.99999994));
}
