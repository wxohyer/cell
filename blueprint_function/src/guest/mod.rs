//! Compute-task guest adapter and compile-time metadata. The metadata decoder
//! is available on Native and Web; raw pointer ABI helpers only exist in wasm32.

mod raw;
pub use raw::{
    GuestEntry, GuestLibraryDescription, RAW_RECORD_MAX_BYTES, RAW_SECTION_NAME, StaticCallable,
    StaticConstraints, StaticError, StaticField, StaticLibrary, StaticScalar, decode_raw_library,
    encode_raw_library, raw_record_len,
};

#[cfg(target_arch = "wasm32")]
mod abi;
#[cfg(target_arch = "wasm32")]
pub use abi::{allocate, invoke};

use crate::{
    native::{self, ValueBudget},
    *,
};

pub const ABI_VERSION: u32 = 1;

/// An executor-only table in the exact order of blueprint_library!'s explicit
/// exports. It never reclassifies a Task as a synchronous Blueprint Function.
pub struct GuestLibrary {
    spec: LibrarySpec,
    callables: Vec<NativeCallable>,
}

impl GuestLibrary {
    pub fn new(
        identity: LibraryIdentity,
        name: String,
        description: String,
        callables: Vec<NativeCallable>,
    ) -> NodeResult<Self> {
        let spec = LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: FUNCTION_LIBRARY_SCHEMA_VERSION,
            id: identity.id,
            namespace: identity.namespace,
            version: identity.version,
            name,
            description,
            functions: callables
                .iter()
                .map(|callable| callable.spec.clone())
                .collect(),
        };
        spec.validate(Default::default())
            .map_err(|error| NodeError::invalid_contract(error.to_string()))?;
        if callables.is_empty() {
            return Err(NodeError::invalid_contract(
                "guest library must export at least one compute Task",
            ));
        }
        for callable in &callables {
            wire::task_spec(&callable.spec)?;
            if !matches!(callable.invoker, NativeInvoker::Compute(_)) {
                return Err(NodeError::invalid_contract(
                    "guest can only invoke a compute Task adapter",
                ));
            }
        }
        Ok(Self { spec, callables })
    }

    pub fn spec(&self) -> &LibrarySpec {
        &self.spec
    }

    /// Execute one already isolated task body. Hosts must use the WASM backend
    /// for user code; this entry is also used by direct Rust conformance tests.
    pub fn invoke_task_body(
        &self,
        entry_key: u32,
        arguments: CallArguments,
        limits: InvocationLimits,
    ) -> NodeResult<OwnedOutputs> {
        let callable = self
            .callables
            .get(entry_key as usize)
            .ok_or_else(|| NodeError::invalid_input("unknown guest entry_key"))?;
        let mut budget = ValueBudget::new(limits);
        let prepared = native::prepare_inputs(&callable.spec, arguments, &mut budget)?;
        let NativeInvoker::Compute(invoke) = callable.invoker else {
            unreachable!("validated guest table")
        };
        let mut outputs = invoke(&prepared)
            .map_err(|error| native::validate_error(&callable.spec, error, limits))?;
        native::validate_outputs(&callable.spec, &mut outputs, &mut budget)?;
        Ok(outputs)
    }
}
