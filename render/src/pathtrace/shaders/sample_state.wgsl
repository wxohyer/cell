// RenderJob caps samples at 65,536. Only the low 17 bits of this r32uint
// enter the RNG index, weight and CPU snapshot. The high byte records
// primary Blend guide variation (0 = no Blend, 1..255 = 0..1).
const PEAK_SHIFT: u32 = 17u;
const BLEND_SHIFT: u32 = 24u;
const SAMPLE_COUNT_MASK: u32 = (1u << PEAK_SHIFT) - 1u;
const PEAK_MASK: u32 = (1u << BLEND_SHIFT) - (1u << PEAK_SHIFT);

// The seven intervening bits hold the exponent and two leading mantissa
// bits of a nonnegative half. Only a coarse peak/mean ratio is needed.
fn blend_peak_bits(luma: f32) -> u32 {
    let packed = pack2x16float(vec2<f32>(min(luma, 65504.0), 0.0));
    return (packed >> 8u) << PEAK_SHIFT;
}

fn blend_peak_luma(state: u32) -> f32 {
    return unpack2x16float(((state & PEAK_MASK) >> PEAK_SHIFT) << 8u).x;
}
