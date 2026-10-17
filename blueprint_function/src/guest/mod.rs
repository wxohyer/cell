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

pub use crate::host_task::{encode_host_task_raw_library, host_task_raw_record_len};

pub use crate::animator_host::{animator_raw_record_len, encode_animator_raw_library};
pub use crate::public_number_host::{
    encode_public_number_raw_library, public_number_raw_record_len,
};
pub const ABI_VERSION: u32 = 1;

/// An executor-only table in the exact order of blueprint_library!'s explicit
/// exports. It never reclassifies a Task as a synchronous Blueprint Function.
pub struct GuestLibrary {
    spec: LibrarySpec,
    callables: Vec<NativeCallable>,
}

impl GuestLibrary {
    pub fn new_animator(
        identity: LibraryIdentity,
        name: String,
        description: String,
        callables: Vec<NativeCallable>,
    ) -> NodeResult<Self> {
        if callables.is_empty() {
            return Err(NodeError::invalid_contract(
                "Animator guest requires exports",
            ));
        }
        let library = NativeLibrary::new(
            identity,
            name,
            description,
            callables.clone(),
            "guest-animator".into(),
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )?;
        for c in &callables {
            crate::animator_host::task_spec(&c.spec)?;
            if !matches!(c.invoker, NativeInvoker::TaskFactory(_)) {
                return Err(NodeError::invalid_contract(
                    "Animator guest requires real factory",
                ));
            }
        }
        Ok(Self {
            spec: library.spec().clone(),
            callables,
        })
    }
    pub fn new_public_number(
        identity: LibraryIdentity,
        name: String,
        description: String,
        callables: Vec<NativeCallable>,
    ) -> NodeResult<Self> {
        if callables.is_empty() {
            return Err(NodeError::invalid_contract(
                "public Number guest requires exports",
            ));
        }
        let library = NativeLibrary::new(
            identity,
            name,
            description,
            callables.clone(),
            "guest-public-number".into(),
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )?;
        for c in &callables {
            crate::public_number_host::task_spec(&c.spec)?;
            if !matches!(c.invoker, NativeInvoker::TaskFactory(_)) {
                return Err(NodeError::invalid_contract(
                    "public Number guest requires real factory",
                ));
            }
        }
        Ok(Self {
            spec: library.spec().clone(),
            callables,
        })
    }
    pub fn new_host_task(
        identity: LibraryIdentity,
        name: String,
        description: String,
        callables: Vec<NativeCallable>,
    ) -> NodeResult<Self> {
        if callables.is_empty() {
            return Err(NodeError::invalid_contract(
                "Host guest requires nonempty explicit exports",
            ));
        }
        let library = NativeLibrary::new(
            identity,
            name,
            description,
            callables.clone(),
            "guest-host-task".into(),
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )?;
        for c in &callables {
            crate::host_task::task_spec(&c.spec)?;
            if !matches!(c.invoker, NativeInvoker::TaskFactory(_)) {
                return Err(NodeError::invalid_contract(
                    "Host guest requires real TaskFactory",
                ));
            }
        }
        Ok(Self {
            spec: library.spec().clone(),
            callables,
        })
    }
    pub(crate) fn start_host_task(
        &self,
        entry: u32,
        args: CallArguments,
    ) -> NodeResult<NativeTask> {
        let c = self
            .callables
            .get(entry as usize)
            .ok_or_else(|| NodeError::invalid_input("unknown host entry"))?;
        let NativeInvoker::TaskFactory(f) = c.invoker else {
            return Err(NodeError::invalid_contract("not TaskFactory"));
        };
        crate::task::start(
            c.spec.clone(),
            args,
            TaskLimits {
                max_observations: 32,
                max_observation_bytes: 4096,
                invocation: InvocationLimits {
                    host_calls: 32,
                    ..Default::default()
                },
                ..Default::default()
            },
            TaskCancellation::new(),
            f,
        )
    }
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
        mut callables: Vec<NativeCallable>,
        buffer_profile: bool,
        types: Option<Vec<blueprint_definition::TypeDeclaration>>,
    ) -> NodeResult<Self> {
        let typed_profile = types.is_some();
        let mut header_text = FUNCTION_LIBRARY_SCHEMA_ID.len();
        for (s, max) in [
            (&identity.id, 128),
            (&identity.version, 64),
            (&name, 1024),
            (&description, 16384),
        ] {
            if s.len() > max {
                return Err(NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "library header text exceeded before spec clone",
                ));
            }
            header_text += s.len();
        }
        crate::typed::preflight_registration(
            types.as_deref().unwrap_or(&[]),
            &callables,
            header_text,
        )?;
        if let Some(types) = &types {
            crate::typed::normalize_registration_defaults(types, &mut callables)?;
        }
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
            .map_err(NodeError::contract_validation)?;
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
