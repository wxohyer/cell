//! Application runtime state. This crate has no Project writer, UI tree or renderer.
mod debug;
mod debug_calls;
pub use debug_calls::{DebugWait, DebugWaitKind};
mod debug_inspection;
mod debug_source_policy;
pub use debug::{
    DebugAdvanceReport, DebugFrameLease, DebugInstallPermit, DebugPermitId, DebugTarget,
    DebugTargetState, DebugTaskLease, DebugVariablePage, DebugVariableRow,
};
pub use debug_inspection::{
    DebugHistoryEntry, DebugHistoryLease, DebugHistoryLimits, DebugHistoryVariablePage,
    DebugVariableSite,
};
mod clock;
mod library_animator_tasks;
mod library_object_context;
pub use library_animator_tasks::{LibraryAnimatorTaskOperation, LibraryAnimatorTaskPermit};
mod library_observations;
pub use library_object_context::LibraryObjectContext;
mod library_types;
pub use library_observations::{
    LIBRARY_LOG_CAPABILITY, LIBRARY_PROGRESS_CAPABILITY, LibraryObservation,
    LibraryObservationKind, LibraryObservationPermit,
};
mod limits;
pub use clock::{ClockError, FakeClock, RuntimeClock};
pub use library_types::LibraryTypeClosureCandidate;
pub use limits::RunLimits;

mod bytes;
#[cfg(test)]
mod typed_task_tests;
mod typed_tasks;
pub use typed_tasks::{LibraryTaskTypedCompletion, LibraryTaskTypedPermit};
mod canonical_admission;
mod error;
mod events;
mod registry;
mod type_source_boundary;
mod value_boundary;
pub use bytes::{LibraryTaskBytesCompletion, LibraryTaskBytesPermit};
pub use error::{RuntimeError, RuntimeErrorKind, RuntimeResult};
pub use registry::{OwnerKind, OwnerState};

mod binding_plan;
mod host_events;
mod instance;
mod public;
mod public_slot;
pub use host_events::{HostEventRoute, InstanceObservation};
pub use public::{
    LibraryPublicNumberContext, LibraryPublicNumberTaskPermit, PublicCallObservation,
    PublicEndpointLease,
};
mod close;
pub use close::CloseReport;

mod service;
pub use service::{CancelDisposition, HostTaskLifetime, ServiceCompletion, ServiceWaitObservation};
mod observation;
pub use observation::{OwnerObservation, PublicInterfaceObservation};
mod host;
mod session;
pub use host::{HostDispatcher, LibraryHostPolicy, NullHost};
pub use session::{RunObservation, RunSession, RunState, TickReport};

mod bridge;
mod scheduler;
pub use scheduler::{LibraryTaskCompletionOutcome, TaskCompletion};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod debug_inspection_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "tests/debug_host_p5.rs"]
mod debug_host_p5;

#[cfg(test)]
mod bytes_tests;

#[cfg(test)]
mod type_source_tests;

#[cfg(test)]
mod library_type_tests;

#[cfg(test)]
mod numeric_fanout_tests;

#[cfg(test)]
mod library_capture_tests;

#[cfg(test)]
mod typed_parameter_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod library_object_context_tests;

mod numeric_batch;
pub use numeric_batch::{
    NumericBatchHandle, NumericBatchLimits, NumericBatchResult, NumericFunctionHandle,
    NumericSample,
};
