//! Scalar Rust function-library SDK. Registration and invocation share the pure
//! function-library contract; this crate owns neither projects nor a VM.

extern crate self as cell_blueprint_function;

#[cfg(target_arch = "wasm32")]
pub(crate) fn guest_ptr_u32(ptr: *const u8) -> Option<u32> {
    let addr = ptr as usize;
    if addr == 0 {
        return None;
    }
    u32::try_from(addr).ok()
}

pub mod buffer;
mod canonical;
mod catalog;
pub use catalog::LibraryCatalogEntry;
mod error;
pub mod guest;
pub mod host_task;
mod native;
pub mod node_v2;
pub mod object;
mod scalar;
mod static_author;
#[cfg(target_arch = "wasm32")]
pub(crate) mod step_arena;
pub mod sync_number;
pub mod sync_number_errors;
pub use static_author::StaticAuthorValue;
pub mod task;
pub mod typed;
pub mod wire;
pub use task::{
    BlueprintTask, BlueprintTaskReturn, NativeTask, NativeTaskPoll, OwnedTaskContext,
    PublicNumberWriteFailure, TaskCancellation, TaskLimits, TaskObservation, TaskObservationKind,
};

pub mod definition {
    pub use blueprint_definition::function_library::*;
}
pub use canonical::{
    canonical_contract_bytes, canonical_library_type_contract_bytes, contract_digest,
    library_type_contract_digest,
};
pub use cell_id::CellId;
pub use definition::*;
pub use error::{NodeError, NodeErrorKind, NodeResult};
pub use native::{
    BoundScalarEffect, BoundScalarQuery, CallArguments, EffectContext, InvocationLimits,
    NativeCallContext, NativeCallable, NativeInvoker, NativeLibrary, OwnedOutputs, PreparedInputs,
    QueryContext,
};
pub use scalar::{BlueprintOutputs, BlueprintScalar};

#[cfg(feature = "macros")]
pub use cell_blueprint_function_macros::{
    BlueprintData, BlueprintSnapshot, blueprint_function, blueprint_library, blueprint_node,
    blueprint_object, blueprint_sync_number, blueprint_sync_number_try,
};
