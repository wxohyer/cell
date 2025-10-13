//! Scalar constants and helper functions that are frequently reused across
//! the math crate.

/// Archimedes' constant π.
pub const PI: f32 = std::f32::consts::PI;
/// Full rotation in radians (τ = 2π).
pub const TAU: f32 = std::f32::consts::TAU;
/// Half rotation in radians (π / 2).
pub const HALF_PI: f32 = std::f32::consts::FRAC_PI_2;
/// Quarter rotation in radians (π / 4).
pub const QUARTER_PI: f32 = std::f32::consts::FRAC_PI_4;
/// Conversion factor from degrees to radians.
pub const DEG_TO_RAD: f32 = PI / 180.0;
/// Conversion factor from radians to degrees.
pub const RAD_TO_DEG: f32 = 180.0 / PI;
/// Smallest difference between two representable `f32` values greater than 1.
pub const EPSILON: f32 = f32::EPSILON;

/// Converts degrees to radians.
#[inline]
pub fn deg_to_rad(degrees: f32) -> f32 {
    degrees * DEG_TO_RAD
}

/// Converts radians to degrees.
#[inline]
pub fn rad_to_deg(radians: f32) -> f32 {
    radians * RAD_TO_DEG
}

/// Clamps `value` so it lies within the inclusive `[min, max]` range.
#[inline]
pub fn clamp(value: f32, min: f32, max: f32) -> f32 {
    debug_assert!(min <= max, "clamp requires min <= max");
    value.max(min).min(max)
}

/// Clamps `value` to the unit interval `[0, 1]`.
#[inline]
pub fn saturate(value: f32) -> f32 {
    clamp(value, 0.0, 1.0)
}

/// Performs a linear interpolation between `a` and `b` using parameter `t`.
#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Computes the interpolation parameter for `value` within the range `[a, b]`.
///
/// Returns `0.0` if `a` and `b` are equal.
#[inline]
pub fn inverse_lerp(a: f32, b: f32, value: f32) -> f32 {
    let denom = b - a;
    if denom.abs() <= EPSILON {
        0.0
    } else {
        (value - a) / denom
    }
}

/// Remaps `value` from the range `[from_min, from_max]` into `[to_min, to_max]`.
#[inline]
pub fn remap(value: f32, from_min: f32, from_max: f32, to_min: f32, to_max: f32) -> f32 {
    let t = inverse_lerp(from_min, from_max, value);
    lerp(to_min, to_max, t)
}

/// Smoothly interpolates between `0.0` and `1.0` using cubic Hermite blending.
#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = saturate(inverse_lerp(edge0, edge1, x));
    t * t * (3.0 - 2.0 * t)
}

/// Repeats `value` so that it wraps around the range `[0, length)`.
#[inline]
pub fn repeat(value: f32, length: f32) -> f32 {
    debug_assert!(length > 0.0, "repeat expects a positive length");
    value - length * (value / length).floor()
}

/// Ping-pongs `value` within the range `[0, length]`.
#[inline]
pub fn ping_pong(value: f32, length: f32) -> f32 {
    let length2 = length * 2.0;
    let m = repeat(value, length2);
    length - (m - length).abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degrees_and_radians_roundtrip() {
        let degrees = 180.0_f32;
        assert!((rad_to_deg(deg_to_rad(degrees)) - degrees).abs() < 1e-5);
    }

    #[test]
    fn smoothstep_matches_reference() {
        assert!((smoothstep(0.0, 1.0, -1.0) - 0.0).abs() < 1e-5);
        assert!((smoothstep(0.0, 1.0, 0.5) - 0.5).abs() < 1e-5);
        assert!((smoothstep(0.0, 1.0, 2.0) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn ping_pong_stays_within_range() {
        let length = 3.0;
        for i in -10..10 {
            let value = ping_pong(i as f32, length);
            assert!(value >= 0.0 && value <= length, "{} not in range", value);
        }
    }
}
