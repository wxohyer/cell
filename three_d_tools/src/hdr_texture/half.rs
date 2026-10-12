//! Deterministic environment-profile f32 -> IEEE binary16. No renderer dependency.
use crate::{ImportResult, types::invalid};

pub(super) fn encode(value: f32) -> ImportResult<u16> {
    if !value.is_finite() || value < 0.0 || value > 65504.0 {
        return Err(invalid(
            "HDR RGB must be finite, nonnegative and no greater than 65504",
        ));
    }
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 255) as i32 - 127;
    if exponent < -25 {
        return Ok(sign);
    }
    let fraction = bits & 0x7f_ffff;
    if exponent < -14 {
        return Ok(sign | round_even(fraction | 0x80_0000, (-exponent - 1) as u32) as u16);
    }
    Ok(sign | ((((exponent + 15) as u16) << 10) + round_even(fraction, 13) as u16))
}
fn round_even(value: u32, shift: u32) -> u32 {
    let integer = value >> shift;
    let remainder = value & ((1 << shift) - 1);
    let midpoint = 1 << (shift - 1);
    integer + u32::from(remainder > midpoint || (remainder == midpoint && integer & 1 != 0))
}
pub(super) fn decode(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = u32::from((bits >> 10) & 31);
    let fraction = u32::from(bits & 1023);
    if exponent == 0 {
        let magnitude = fraction as f32 * f32::from_bits(103 << 23);
        f32::from_bits(sign | magnitude.to_bits())
    } else {
        f32::from_bits(sign | ((exponent + 112) << 23) | (fraction << 13))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn every_nonnegative_finite_half_roundtrips_and_signed_zero_is_preserved() {
        for bits in 0..=0x7bff {
            assert_eq!(encode(decode(bits)).unwrap(), bits);
        }
        assert_eq!(encode(-0.0).unwrap(), 0x8000);
        assert_eq!(decode(0x8000).to_bits(), (-0.0f32).to_bits());
        for value in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            -f32::from_bits(1),
            65505.0,
            f32::MAX,
        ] {
            assert!(encode(value).is_err(), "{value}");
        }
        assert_eq!(encode(65504.0).unwrap(), 0x7bff);
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn every_half_midpoint_rounds_to_even_with_adjacent_f32_on_both_sides() {
        for lower in 0..0x7bffu16 {
            let midpoint = (decode(lower) + decode(lower + 1)) * 0.5;
            let even = lower + (lower & 1);
            assert_eq!(encode(midpoint).unwrap(), even, "{lower:#x}");
            assert_eq!(
                encode(f32::from_bits(midpoint.to_bits() - 1)).unwrap(),
                lower
            );
            assert_eq!(
                encode(f32::from_bits(midpoint.to_bits() + 1)).unwrap(),
                lower + 1
            );
        }
        assert_eq!(encode(f32::from_bits(1)).unwrap(), 0);
        assert_eq!(encode(2f32.powi(-24)).unwrap(), 1);
        assert_eq!(encode(2f32.powi(-25)).unwrap(), 0);
    }
}
