//! Prepared, exact-package direct Number dispatch. All execution here is synchronous.
use super::*;
use cell_blueprint_function_wasm::sync_execution::{
    CallAdmission, CallBudget, CallIdentity, Cancellation, ChargeHook, FailureKind, Ledger,
    ReuseMode, SyncCharge,
};
#[cfg(not(target_arch = "wasm32"))]
use cell_blueprint_function_wasm::sync_reuse::NativeSyncRuntime as PlatformRuntime;
#[cfg(target_arch = "wasm32")]
use cell_blueprint_function_wasm::sync_web::WebSyncRuntime as PlatformRuntime;

pub(super) struct SyncNumberHost {
    libraries: Arc<crate::frozen_sync_input::PreparedSyncLibraries>,
    project: cell_id::CellId,
    ledger: Ledger,
    state: RunState,
    debug_scope: Option<InvocationScope>,
}
fn failure(kind: LibraryCallErrorKind, message: impl std::fmt::Display) -> LibraryCallError {
    LibraryCallError::new(kind, "cell.library.sync_number", message.to_string())
}
impl SyncNumberHost {
    pub(super) fn new(input: &PreparedRunInput) -> Result<Self, String> {
        Ok(Self {
            libraries: input.sync_functions.clone(),
            project: input.frozen.project.into_raw(),
            ledger: Ledger::new(500_000 * 1024, 1_000_000, 8192).map_err(|e| e.to_string())?,
            state: RunState::Running,
            debug_scope: None,
        })
    }
    pub(super) fn synchronize_gate(&mut self, state: RunState) {
        self.state = state;
        if state != RunState::Paused {
            self.debug_scope = None;
        }
    }
    pub(super) fn debug_enter(&mut self, scope: InvocationScope) {
        self.debug_scope = Some(scope);
    }
    pub(super) fn debug_leave(&mut self, scope: InvocationScope) {
        if self.debug_scope == Some(scope) {
            self.debug_scope = None;
        }
    }
    pub(super) fn authorize(
        &self,
        scope: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        scope
            .validate()
            .map_err(|e| failure(LibraryCallErrorKind::Protocol, e))?;
        if self.state != RunState::Running
            && !(self.state == RunState::Paused && self.debug_scope == Some(*scope))
        {
            return Err(failure(
                LibraryCallErrorKind::Permission,
                "current Run does not authorize this synchronous call",
            ));
        }
        let implementation = self.libraries.resolve(binding)?;
        let source = implementation.entry.package_source.ok_or_else(|| {
            failure(
                LibraryCallErrorKind::Protocol,
                "frozen package source absent",
            )
        })?;
        if source.project != self.project {
            return Err(failure(
                LibraryCallErrorKind::Permission,
                "package source belongs to another project",
            ));
        }
        Ok(())
    }
    pub(super) fn invoke(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        input: f64,
        meter: LibrarySyncMeter,
        deadline: web_time::Instant,
    ) -> Result<f64, LibraryCallError> {
        let admission = CallAdmission::begin();
        meter.restrict_deadline(deadline)?;
        self.authorize(scope, binding)?;
        if call.invocation != scope.invocation {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "synchronous call belongs to another invocation",
            ));
        }
        let implementation = self.libraries.resolve(binding)?;
        let source = implementation
            .entry
            .package_source
            .expect("authorize verified source");
        let mut owner = [0u8; 96];
        owner[..16].copy_from_slice(&scope.run.into_raw().to_bytes());
        owner[16..32].copy_from_slice(&scope.owner.owner.into_raw().to_bytes());
        owner[32..40].copy_from_slice(&scope.owner.generation.to_le_bytes());
        owner[40..56].copy_from_slice(&scope.instance.instance.into_raw().to_bytes());
        owner[56..64].copy_from_slice(&scope.instance.generation.to_le_bytes());
        owner[64..80].copy_from_slice(&scope.invocation.into_raw().to_bytes());
        owner[80..].copy_from_slice(&scope.task.into_raw().to_bytes());
        let mut origin = [0u8; 48];
        origin[..16].copy_from_slice(&source.project.to_bytes());
        origin[16..32].copy_from_slice(&source.asset.to_bytes());
        origin[32..].copy_from_slice(&source.revision.to_bytes());
        let identity = CallIdentity::new(
            &implementation.certificate,
            owner,
            origin,
            implementation.grant.generation(),
        )
        .map_err(|e| failure(LibraryCallErrorKind::Protocol, e))?;
        // Binding to an existing prepared Module cannot trigger compile or a Worker.
        // Initial product behavior deliberately uses the independent Fresh mode.
        let mut runtime = PlatformRuntime::from_prepared(
            implementation.code.clone(),
            identity.clone(),
            ReuseMode::Fresh,
        )
        .map_err(|e| failure(LibraryCallErrorKind::Protocol, e))?;
        let original_meter = meter.clone();
        // Sample elapsed first, remaining second. The backend anchors wall at
        // the original admission, so setup must be included exactly once.
        let elapsed = admission.elapsed();
        let remaining = deadline.saturating_duration_since(web_time::Instant::now());
        if remaining.is_zero() {
            return Err(failure(
                LibraryCallErrorKind::Timeout,
                "original application advance already expired",
            ));
        }
        let call_budget = CallBudget {
            wall: admission_wall(elapsed, remaining)?,
            ..Default::default()
        };
        let hook: ChargeHook = Arc::new(move |charge| match charge {
            SyncCharge::Initialize(units) => meter.initialize(units).is_ok(),
            SyncCharge::Output(bytes) => meter.reserve_output(bytes).is_ok(),
            SyncCharge::Execution(units) => meter.charge(units).is_ok(),
        });
        let expected = identity.clone();
        let grant = implementation.grant.clone();
        let output = runtime
            .invoke(
                admission,
                &identity,
                input,
                call_budget,
                &mut self.ledger,
                Cancellation::default(),
                hook,
                // RuntimeHost::library_sync_number owns the mandatory original
                // pre/post library_preflight (current live scope, frozen binding,
                // Run policy and current App grant). This opaque backend callback
                // additionally pins the full identity and that same revocable lease.
                move |current, _stage| {
                    if current == &expected && grant.is_active() {
                        Ok(())
                    } else {
                        Err(())
                    }
                },
                Box::new(()),
                Box::new(()),
            )
            .map_err(|e| {
                if let Some(original) = original_meter.failure() {
                    #[cfg(target_arch = "wasm32")]
                    if original.kind == LibraryCallErrorKind::Timeout {
                        let detail = format!(
                            "sdk_kind:{:?},sdk_message:{},execution:{},slice:{}",
                            e.kind,
                            e.message.chars().take(1536).collect::<String>(),
                            original_meter.execution_units_used(),
                            original_meter.slice_steps_used()
                        );
                        return original_meter
                            .append_timeout_diagnostic(&detail)
                            .unwrap_or(original);
                    }
                    return original;
                }
                if e.kind == FailureKind::Business {
                    if !implementation.certificate.supports_business_errors() {
                        return failure(
                            LibraryCallErrorKind::Protocol,
                            "Business signal returned for the no-error sync profile",
                        );
                    }
                    let Some(index) = e.business_index else {
                        return failure(
                            LibraryCallErrorKind::Protocol,
                            "Business signal omitted its frozen error index",
                        );
                    };
                    let Some(error) = implementation
                        .certificate
                        .business_errors()
                        .get(index as usize)
                    else {
                        return failure(
                            LibraryCallErrorKind::Protocol,
                            "Business signal index is outside the frozen declaration",
                        );
                    };
                    // Original VM precharges the frozen diagnostic copy before this Host call.
                    // No guest string, field or partial success value crosses this boundary.
                    return LibraryCallError::new(
                        LibraryCallErrorKind::Business,
                        &error.code,
                        &error.description,
                    );
                }
                let kind = match e.kind {
                    FailureKind::Permission => LibraryCallErrorKind::Permission,
                    FailureKind::Input => LibraryCallErrorKind::Input,
                    FailureKind::Budget | FailureKind::Fuel => LibraryCallErrorKind::Budget,
                    FailureKind::Cancelled => LibraryCallErrorKind::Cancelled,
                    FailureKind::Deadline => LibraryCallErrorKind::Timeout,
                    FailureKind::Trap => LibraryCallErrorKind::Trap,
                    FailureKind::Unavailable => LibraryCallErrorKind::Unavailable,
                    _ => LibraryCallErrorKind::Protocol,
                };
                failure(kind, e)
            })?;
        Ok(output.value())
    }
}

// With admission A, samples T1 <= T2 and original deadline D, this produces
// A + wall = D - (T2 - T1) <= D. The original VM meter remains authoritative.
fn admission_wall(
    elapsed: std::time::Duration,
    remaining: std::time::Duration,
) -> Result<std::time::Duration, LibraryCallError> {
    if remaining.is_zero() {
        return Err(failure(
            LibraryCallErrorKind::Timeout,
            "original application advance already expired",
        ));
    }
    elapsed
        .checked_add(remaining)
        .map(|wall| wall.min(std::time::Duration::from_secs(2)))
        .ok_or_else(|| failure(LibraryCallErrorKind::Timeout, "admission wall overflow"))
}

#[cfg(test)]
mod admission_wall_tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn sync_admission_wall_counts_setup_once_without_extending_original_deadline() {
        // Controlled monotonic clock: A=0, D=2000us, T1=1600us, T2=1700us.
        let wall = admission_wall(Duration::from_micros(1600), Duration::from_micros(300)).unwrap();
        assert_eq!(wall, Duration::from_micros(1900));
        assert!(Duration::from_micros(1700) < wall);
        assert!(wall <= Duration::from_micros(2000));
        // The former remaining-only wall would expire before backend admission.
        assert!(Duration::from_micros(1700) >= Duration::from_micros(300));
    }
    #[test]
    fn sync_admission_wall_expired_or_overflowed_original_time_never_renews() {
        assert!(admission_wall(Duration::from_millis(1), Duration::ZERO).is_err());
        assert!(admission_wall(Duration::MAX, Duration::from_nanos(1)).is_err());
        assert_eq!(
            admission_wall(Duration::from_secs(1), Duration::from_secs(2)).unwrap(),
            Duration::from_secs(2)
        );
    }
}
