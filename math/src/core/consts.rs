//! Frequently used scalar constants for the math crate.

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
