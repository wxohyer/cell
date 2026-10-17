//! One-call buffer transport. None of these tokens is a Runtime Bytes authority.
#[cfg(target_arch = "wasm32")]
mod abi;
mod context;
mod wire;
use crate::*;
#[cfg(target_arch = "wasm32")]
pub use abi::invoke;
pub(crate) use context::execute;
pub use context::{
    BlueprintBufferField, BlueprintBufferOutputs, BufferContext, BufferReader, BufferWriter, Bytes,
    FieldValue, OwnedOutputs, PreparedInputs,
};
use std::collections::BTreeMap;
pub use wire::{
    CompletedControl, HostCall, validate_completed, validate_completed_control,
    validate_completed_lengths, validate_request_lengths,
};
pub const PROFILE: &str = "cell.buffer.v1";
pub const IMPORT_MODULE: &str = PROFILE;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BufferLimits {
    pub control_bytes: usize,
    pub error_bytes: usize,
    pub chunk_bytes: usize,
    pub host_calls: usize,
    pub block_bytes: usize,
    pub input_bytes: usize,
    pub output_bytes: usize,
    pub processing_bytes: usize,
    pub slots: usize,
}
impl Default for BufferLimits {
    fn default() -> Self {
        Self {
            control_bytes: 65536,
            error_bytes: 4096,
            chunk_bytes: 65536,
            host_calls: 4096,
            block_bytes: 8388608,
            input_bytes: 16777216,
            output_bytes: 16777216,
            processing_bytes: 134217728,
            slots: 256,
        }
    }
}
impl BufferLimits {
    pub fn validate(self) -> NodeResult<()> {
        let hard = Self::default();
        for (value, maximum) in [
            (self.control_bytes, hard.control_bytes),
            (self.error_bytes, hard.error_bytes),
            (self.chunk_bytes, hard.chunk_bytes),
            (self.host_calls, hard.host_calls),
            (self.block_bytes, hard.block_bytes),
            (self.input_bytes, hard.input_bytes),
            (self.output_bytes, hard.output_bytes),
            (self.processing_bytes, hard.processing_bytes),
            (self.slots, hard.slots),
        ] {
            if value == 0 || value > maximum {
                return Err(NodeError::invalid_contract(
                    "buffer limits must be finite and only tighten the profile",
                ));
            }
        }
        Ok(())
    }
    pub(crate) fn scalar(self) -> InvocationLimits {
        InvocationLimits {
            scalar_bytes: 32768,
            total_bytes: self.control_bytes.saturating_mul(2),
            error_bytes: self.error_bytes,
            host_calls: 0,
        }
    }
}
#[derive(Debug, PartialEq)]
pub enum InputValue {
    Scalar(ScalarValue),
    Bytes(Vec<u8>),
}
#[derive(Debug, Default, PartialEq)]
pub struct CallArguments {
    pub inputs: BTreeMap<String, InputValue>,
    pub parameters: BTreeMap<String, ScalarValue>,
}
#[derive(Debug, Default, PartialEq)]
pub struct CompletedOutputs {
    pub scalars: BTreeMap<String, ScalarValue>,
    pub buffers: BTreeMap<String, Vec<u8>>,
}
pub fn task_spec(spec: &CallableSpec) -> NodeResult<()> {
    crate::native::require_non_named_contract(spec)?;
    crate::native::require_no_host_context(spec)?;
    if spec.call_kind != CallableKind::Task
        || spec.effect != CallableEffect::Compute
        || !spec.capabilities.is_empty()
        || spec.query_epoch != QueryEpoch::None
        || spec.state_model != CallableStateModel::Invocation
    {
        return Err(NodeError::invalid_contract(
            "buffer profile requires host-free Compute Task invocation state",
        ));
    }
    for field in spec.inputs.iter().chain(&spec.outputs) {
        field
            .constraints
            .validate_for(field.value_type)
            .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
        if field.value_type == ScalarType::Bytes && field.default.is_some() {
            return Err(NodeError::invalid_contract(
                "bytes has no persistent default",
            ));
        }
    }
    if spec
        .parameters
        .iter()
        .any(|f| f.value_type == ScalarType::Bytes)
    {
        return Err(NodeError::invalid_contract(
            "bytes cannot be an author parameter",
        ));
    }
    Ok(())
}
pub(crate) fn budget(message: &str) -> NodeError {
    NodeError::sdk(NodeErrorKind::BudgetExceeded, message)
}
pub(crate) fn bound(spec: &CallablePortSpec, limits: BufferLimits) -> usize {
    match spec.constraints {
        ScalarConstraints::Bytes { max_bytes } => (max_bytes as usize).min(limits.block_bytes),
        _ => limits.block_bytes,
    }
}
