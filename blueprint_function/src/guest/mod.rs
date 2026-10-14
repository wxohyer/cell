//! Compute-task guest adapter and compile-time metadata. The metadata decoder
//! is available on Native and Web; raw pointer ABI helpers only exist in wasm32.

pub(crate) mod raw;
pub use raw::{
    BUFFER_RAW_SECTION_NAME, GuestEntry, GuestLibraryDescription, RAW_RECORD_MAX_BYTES,
    RAW_SECTION_NAME, StaticCallable, StaticConstraints, StaticError, StaticField, StaticLibrary,
    StaticScalar, buffer_raw_record_len, decode_buffer_raw_library, decode_raw_library,
    encode_buffer_raw_library, encode_raw_library, raw_record_len,
};

#[cfg(target_arch = "wasm32")]
mod abi;
#[cfg(target_arch = "wasm32")]
pub use abi::{allocate, allocate_typed, invoke, invoke_typed};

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
        Self::new_profile(identity, name, description, callables, false, None)
    }
    pub fn new_buffer(
        identity: LibraryIdentity,
        name: String,
        description: String,
        callables: Vec<NativeCallable>,
    ) -> NodeResult<Self> {
        Self::new_profile(identity, name, description, callables, true, None)
    }
    pub fn new_typed(
        identity: LibraryIdentity,
        name: String,
        description: String,
        types: Vec<blueprint_definition::TypeDeclaration>,
        callables: Vec<NativeCallable>,
    ) -> NodeResult<Self> {
        Self::new_profile(identity, name, description, callables, false, Some(types))
    }
    pub fn invoke_typed_task_body(
        &self,
        entry_key: u32,
        arguments: crate::typed::CallArguments,
        limits: crate::typed::DataLimits,
    ) -> NodeResult<crate::typed::OwnedOutputs> {
        let callable = self
            .callables
            .get(entry_key as usize)
            .ok_or_else(|| NodeError::invalid_input("unknown typed entry_key"))?;
        if callable.spec.call_kind != CallableKind::Task {
            return Err(NodeError::invalid_contract(
                "typed guest body requires actual Task",
            ));
        }
        crate::typed::execute(&self.spec, callable, arguments, limits)
    }
    fn new_profile(
        identity: LibraryIdentity,
        name: String,
        description: String,
        callables: Vec<NativeCallable>,
        buffer_profile: bool,
        types: Option<Vec<blueprint_definition::TypeDeclaration>>,
    ) -> NodeResult<Self> {
        let typed_profile = types.is_some();
        let spec = LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: FUNCTION_LIBRARY_SCHEMA_VERSION,
            id: identity.id,
            namespace: identity.namespace,
            version: identity.version,
            name,
            description,
            types: types.unwrap_or_default(),
            functions: callables
                .iter()
                .map(|callable| callable.spec.clone())
                .collect(),
        };
        if !typed_profile {
            native::require_untyped_library(&spec)?;
        }
        spec.validate(Default::default())
            .map_err(|error| NodeError::invalid_contract(error.to_string()))?;
        if callables.is_empty() {
            return Err(NodeError::invalid_contract(
                "guest library must export at least one compute Task",
            ));
        }
        for callable in &callables {
            if typed_profile {
                crate::typed::typed_spec(&spec, &callable.spec)?;
                if callable.spec.call_kind != CallableKind::Task {
                    return Err(NodeError::invalid_contract(
                        "typed guest requires compute Task",
                    ));
                }
            } else if buffer_profile {
                buffer::task_spec(&callable.spec)?;
            } else {
                wire::task_spec(&callable.spec)?;
            }
            if !(if typed_profile {
                matches!(callable.invoker, NativeInvoker::TypedCompute(_))
            } else {
                matches!(
                    (buffer_profile, callable.invoker),
                    (false, NativeInvoker::Compute(_)) | (true, NativeInvoker::BufferCompute(_))
                )
            }) {
                return Err(NodeError::invalid_contract(
                    "guest can only invoke a compute Task adapter",
                ));
            }
        }
        Ok(Self { spec, callables })
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn buffer_callable(&self, entry_key: u32) -> NodeResult<&NativeCallable> {
        self.callables
            .get(entry_key as usize)
            .ok_or_else(|| NodeError::invalid_input("unknown buffer entry_key"))
    }
    pub fn invoke_buffer_task_body(
        &self,
        entry_key: u32,
        arguments: buffer::CallArguments,
        limits: buffer::BufferLimits,
    ) -> NodeResult<buffer::CompletedOutputs> {
        native::require_untyped_library(&self.spec)?;
        let callable = self
            .callables
            .get(entry_key as usize)
            .ok_or_else(|| NodeError::invalid_input("unknown buffer entry_key"))?;
        let host = buffer::HostCall::prepare(&callable.spec, arguments, limits)?;
        buffer::execute(callable, host)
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
        native::require_untyped_library(&self.spec)?;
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
