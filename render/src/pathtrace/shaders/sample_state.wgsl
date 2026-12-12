// RenderJob caps samples at 65,536. The high byte of the r32uint counter
// records primary Blend guide variation (0 = no Blend, 1..255 = 0..1).
// Never include it in the RNG index, weight or CPU snapshot.
const BLEND_SHIFT: u32 = 24u;
const SAMPLE_COUNT_MASK: u32 = (1u << BLEND_SHIFT) - 1u;
