//! Portable source IR for the explicitly bounded, direct Number WASM profile.
//! This is source generation input, never a certificate or executable authority.
use crate::{NodeError, NodeResult};

pub const PROFILE: &str = crate::definition::SYNC_NUMBER_WASM_PROFILE;
pub const MAX_PROGRAM_OPS: usize = 1024;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SyncNumberOp {
    Input,
    Constant(f64),
    Add,
    Subtract,
    Multiply,
    Divide,
    Negate,
    Abs,
    Min,
    Max,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SyncNumberProgram {
    operations: Vec<SyncNumberOp>,
}
impl SyncNumberProgram {
    /// Verify the closed expression and its complete stack shape before generation.
    pub fn new(operations: Vec<SyncNumberOp>) -> NodeResult<Self> {
        let invalid = || NodeError::invalid_input("invalid or excessive Number expression");
        if operations.is_empty() || operations.len() > MAX_PROGRAM_OPS {
            return Err(invalid());
        }
        let mut stack = 0usize;
        for operation in &operations {
            match operation {
                SyncNumberOp::Input => stack += 1,
                SyncNumberOp::Constant(value) => {
                    if !value.is_finite() {
                        return Err(invalid());
                    }
                    stack += 1;
                }
                SyncNumberOp::Negate | SyncNumberOp::Abs => {
                    if stack < 1 {
                        return Err(invalid());
                    }
                }
                _ => {
                    if stack < 2 {
                        return Err(invalid());
                    }
                    stack -= 1;
                }
            }
            if stack > 64 {
                return Err(invalid());
            }
        }
        if stack != 1 {
            return Err(invalid());
        }
        Ok(Self { operations })
    }
    pub fn operations(&self) -> &[SyncNumberOp] {
        &self.operations
    }
    /// Ordinary synchronous Rust oracle for the same finite Number expression.
    pub fn evaluate(&self, input: f64) -> NodeResult<f64> {
        let invalid = || NodeError::invalid_input("Number input/output must be finite");
        if !input.is_finite() {
            return Err(invalid());
        }
        // Match the Number ABI's normalized input. Constants and intermediate
        // values retain their IEEE signs until final output admission.
        let input = if input == 0.0 { 0.0 } else { input };
        let mut stack = Vec::with_capacity(64);
        for operation in &self.operations {
            match *operation {
                SyncNumberOp::Input => stack.push(input),
                SyncNumberOp::Constant(v) => stack.push(v),
                SyncNumberOp::Negate => {
                    let v = stack.last_mut().expect("validated stack");
                    *v = -*v;
                }
                SyncNumberOp::Abs => {
                    let v = stack.last_mut().expect("validated stack");
                    *v = v.abs();
                }
                op => {
                    let right = stack.pop().expect("validated stack");
                    let left = stack.pop().expect("validated stack");
                    stack.push(match op {
                        SyncNumberOp::Add => left + right,
                        SyncNumberOp::Subtract => left - right,
                        SyncNumberOp::Multiply => left * right,
                        SyncNumberOp::Divide => left / right,
                        SyncNumberOp::Min => wasm_min(left, right),
                        SyncNumberOp::Max => wasm_max(left, right),
                        _ => unreachable!(),
                    });
                }
            }
        }
        let value = stack.pop().expect("validated stack");
        if !value.is_finite() {
            return Err(invalid());
        }
        Ok(if value == 0.0 { 0.0 } else { value })
    }
}

// WebAssembly min/max propagate NaN and prescribe the sign when both operands
// are zero. Rust's ordinary min/max instead ignore a single NaN operand.
fn wasm_min(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else if left == 0.0 && right == 0.0 {
        f64::from_bits(left.to_bits() | right.to_bits())
    } else {
        left.min(right)
    }
}
fn wasm_max(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::NAN
    } else if left == 0.0 && right == 0.0 {
        f64::from_bits(left.to_bits() & right.to_bits())
    } else {
        left.max(right)
    }
}

#[cfg(test)]
mod ieee_tests {
    #[test]
    fn wasm_min_max_preserve_intermediate_zero_signs_and_propagate_nan() {
        for (left, right, min, max) in [
            (0.0f64, 0.0f64, 0.0f64, 0.0f64),
            (0.0, -0.0, -0.0, 0.0),
            (-0.0, 0.0, -0.0, 0.0),
            (-0.0, -0.0, -0.0, -0.0),
        ] {
            assert_eq!(super::wasm_min(left, right).to_bits(), min.to_bits());
            assert_eq!(super::wasm_max(left, right).to_bits(), max.to_bits());
        }
        for (left, right) in [(f64::NAN, 1.0), (1.0, f64::NAN), (f64::NAN, f64::NAN)] {
            assert!(super::wasm_min(left, right).is_nan());
            assert!(super::wasm_max(left, right).is_nan());
        }
    }
}
