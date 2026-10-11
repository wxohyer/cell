//! Application runtime state. This crate has no Project writer, UI tree or renderer.
mod debug;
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
mod limits;
pub use clock::{ClockError, FakeClock, RuntimeClock};
pub use limits::RunLimits;

mod error;
mod events;
mod registry;
mod value_boundary;
pub use error::{RuntimeError, RuntimeErrorKind, RuntimeResult};
pub use registry::{OwnerKind, OwnerState};

mod binding_plan;
mod host_events;
mod instance;
mod public;
mod public_slot;
pub use host_events::{HostEventRoute, InstanceObservation};
pub use public::{PublicCallObservation, PublicEndpointLease};
mod close;
pub use close::CloseReport;

mod service;
pub use service::{CancelDisposition, HostTaskLifetime, ServiceCompletion, ServiceWaitObservation};
mod observation;
pub use observation::{OwnerObservation, PublicInterfaceObservation};
mod host;
mod session;
pub use host::{HostDispatcher, NullHost};
pub use session::{RunObservation, RunSession, RunState, TickReport};

mod bridge;
mod scheduler;
pub use scheduler::TaskCompletion;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod debug_inspection_tests;
