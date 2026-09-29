//! Application runtime state. This crate has no Project writer, UI tree or renderer.
mod clock;
mod limits;
pub use clock::{ClockError, FakeClock, RuntimeClock};
pub use limits::RunLimits;

mod error;
mod events;
mod registry;
pub use error::{RuntimeError, RuntimeErrorKind, RuntimeResult};
pub use registry::{OwnerKind, OwnerState};

mod host_events;
mod instance;
mod public;
pub use host_events::{HostEventRoute, InstanceObservation};
pub use public::PublicEndpointLease;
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
