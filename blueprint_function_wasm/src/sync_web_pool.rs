//! Certificate-gated synchronous browser instances. Preparation alone is asynchronous.
//! One actual Instance may be retained only after a fully accepted, cleaned call.
use crate::sync_execution::*;
use crate::sync_execution::{MAX_WALL, error, web_clock_ms};
use crate::sync_policy::{MAX_EXECUTION_UNITS, OUTPUT_BYTES};
use crate::sync_web::PreparedSyncCode;
use cell_blueprint_function::{ScalarType, ScalarValue};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use wasm_bindgen::{JsCast, prelude::*};

struct Frame {
    window: WebCallWindow,
    limit: u32,
    used: u32,
    cancel: Cancellation,
    meter: ChargeHook,
    failure: Option<FailureKind>,
}
impl Frame {
    fn gate(&self) -> Result<(), FailureKind> {
        if self.cancel.is_cancelled() {
            Err(FailureKind::Cancelled)
        } else if !self.window.is_live() {
            Err(FailureKind::Deadline)
        } else {
            Ok(())
        }
    }
    fn charge(&mut self) -> Result<(), JsValue> {
        let fault = self
            .gate()
            .err()
            .or_else(|| (self.used >= self.limit).then_some(FailureKind::Budget));
        if let Some(kind) = fault {
            self.failure = Some(kind);
            return Err(JsValue::from_str("stateless invocation gate"));
        }
        if !(self.meter)(SyncCharge::Execution(1)) {
            self.failure = Some(FailureKind::Budget);
            return Err(JsValue::from_str("caller execution budget"));
        }
        self.used += 1;
        if let Err(kind) = self.gate() {
            self.failure = Some(kind);
            return Err(JsValue::from_str("expired during charge"));
        }
        Ok(())
    }
}
struct Slot {
    _instance: js_sys::WebAssembly::Instance,
    run: js_sys::Function,
    _charge: Closure<dyn FnMut() -> Result<(), JsValue>>,
    frame: Rc<RefCell<Option<Frame>>>,
    poisoned: Rc<Cell<bool>>,
    id: u64,
}
pub struct WebSyncRuntime {
    prepared: Arc<PreparedSyncCode>,
    scope: CallScope,
    mode: ReuseMode,
    idle: Option<Slot>,
    stats: Statistics,
    unknown_completion: bool,
}
fn duration(from: f64, to: f64) -> Duration {
    if from.is_finite() && to.is_finite() && to >= from {
        Duration::try_from_secs_f64((to - from) / 1000.0).unwrap_or(Duration::MAX)
    } else {
        Duration::MAX
    }
}
impl WebSyncRuntime {
    pub fn from_prepared(
        prepared: Arc<PreparedSyncCode>,
        identity: CallIdentity,
        mode: ReuseMode,
    ) -> Result<Self, SyncError> {
        if identity.binding_digest() != prepared.binding_digest() {
            return Err(error(
                FailureKind::Identity,
                "prepared certificate binding differs",
            ));
        }
        Ok(Self {
            prepared,
            scope: identity.reuse_scope(),
            mode,
            idle: None,
            stats: Statistics::default(),
            unknown_completion: false,
        })
    }
    pub fn statistics(&self) -> Statistics {
        let mut stats = self.stats;
        stats.idle_instances = usize::from(self.idle.is_some());
        stats.instances_discarded = stats
            .instances_created
            .saturating_sub(stats.idle_instances as u64);
        stats
    }
    pub fn retire_idle(&mut self) {
        drop(self.idle.take());
    }
    pub fn set_reuse_mode(&mut self, mode: ReuseMode) {
        if self.mode != mode {
            self.retire_idle();
            self.mode = mode;
        }
    }
    fn instantiate(&mut self) -> Result<Slot, SyncError> {
        let frame: Rc<RefCell<Option<Frame>>> = Rc::new(RefCell::new(None));
        let poisoned = Rc::new(Cell::new(false));
        let callback_frame = frame.clone();
        let callback_poison = poisoned.clone();
        let charge = Closure::wrap(Box::new(move || -> Result<(), JsValue> {
            let Ok(mut frame) = callback_frame.try_borrow_mut() else {
                callback_poison.set(true);
                return Err(JsValue::from_str("reentrant stateless charge"));
            };
            let Some(frame) = frame.as_mut() else {
                callback_poison.set(true);
                return Err(JsValue::from_str("missing invocation frame"));
            };
            frame.charge()
        }) as Box<dyn FnMut() -> Result<(), JsValue>>);
        let imports = js_sys::Object::new();
        let namespace = js_sys::Object::new();
        js_sys::Reflect::set(&namespace, &JsValue::from_str("charge"), charge.as_ref())
            .map_err(|_| error(FailureKind::Protocol, "charge import construction"))?;
        js_sys::Reflect::set(&imports, &JsValue::from_str("cell_sync"), &namespace)
            .map_err(|_| error(FailureKind::Protocol, "charge namespace construction"))?;
        // Certified original code has no state/start/imports; derived code has only this charge.
        let instance = js_sys::WebAssembly::Instance::new(self.prepared.module(), &imports)
            .map_err(|_| {
                error(
                    FailureKind::Protocol,
                    "certified instance construction failed",
                )
            })?;
        if poisoned.get() {
            return Err(error(
                FailureKind::Protocol,
                "unexpected initialization callback",
            ));
        }
        let run = js_sys::Reflect::get(&instance.exports(), &JsValue::from_str("run"))
            .ok()
            .and_then(|v| v.dyn_into::<js_sys::Function>().ok())
            .ok_or_else(|| error(FailureKind::Protocol, "certified run export missing"))?;
        self.stats.instances_created = self
            .stats
            .instances_created
            .checked_add(1)
            .ok_or_else(|| error(FailureKind::Budget, "instance counter exhausted"))?;
        Ok(Slot {
            _instance: instance,
            run,
            _charge: charge,
            frame,
            poisoned,
            id: self.stats.instances_created,
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub fn invoke(
        &mut self,
        admission: CallAdmission,
        identity: &CallIdentity,
        input: f64,
        budget: CallBudget,
        ledger: &mut Ledger,
        cancel: Cancellation,
        meter: ChargeHook,
        mut authorize: impl FnMut(&CallIdentity, AuthorizationStage) -> Result<(), ()>,
        execution_credit: Box<dyn Send>,
        output_credit: Box<dyn Send>,
    ) -> Result<SyncOutput, SyncError> {
        let total = web_clock_ms();
        let previous = self.idle.take();
        let Some(_claim) = cancel.claim() else {
            return Err(ledger.annotate(
                error(
                    FailureKind::Protocol,
                    "call cancellation token already bound",
                ),
                0,
            ));
        };
        let window = admission.web_window(budget.wall);
        let certificate = self.prepared.certificate();
        let spec = &certificate.section().library.functions[0];
        let normalized = spec.inputs[0]
            .constraints
            .validate_value(ScalarType::Number, &ScalarValue::Number(input));
        let failure = if self.unknown_completion {
            Some(error(
                FailureKind::Unavailable,
                "previous completion is unknown; runtime retired",
            ))
        } else if !self.scope.accepts(identity)
            || identity.binding_digest() != certificate.binding_digest()
        {
            Some(error(
                FailureKind::Identity,
                "complete invocation scope differs",
            ))
        } else if authorize(identity, AuthorizationStage::BeforeExecution).is_err() {
            Some(error(
                FailureKind::Permission,
                "authorization before execution",
            ))
        } else if !input.is_finite() || normalized.is_err() {
            Some(error(FailureKind::Input, "Number input violates contract"))
        } else if budget.gas == 0
            || budget.gas > MAX_EXECUTION_UNITS
            || budget.gas > certificate.budget().execution_units
            || budget.wall.is_zero()
            || budget.wall > MAX_WALL
        {
            Some(error(FailureKind::Budget, "call exceeds certified budget"))
        } else if cancel.is_cancelled() {
            Some(error(FailureKind::Cancelled, "cancelled before execution"))
        } else if !cancel.is_active() {
            Some(error(FailureKind::Protocol, "consumed cancellation token"))
        } else if !total.is_finite() || !window.as_ref().is_ok_and(WebCallWindow::is_live) {
            Some(error(FailureKind::Deadline, "original admission expired"))
        } else if ledger.initialization_remaining < u64::from(certificate.initialization_units())
            || ledger.gas_remaining == 0
            || ledger.output_remaining < OUTPUT_BYTES
        {
            Some(error(FailureKind::Budget, "cumulative ledger exhausted"))
        } else {
            None
        };
        if let Some(failure) = failure {
            return Err(ledger.annotate(failure, 0));
        }
        let Ok(ScalarValue::Number(input)) = normalized else {
            return Err(ledger.annotate(
                error(FailureKind::Protocol, "input normalization failed"),
                0,
            ));
        };
        let window = window.expect("preflight validated original call window");
        let init = certificate.initialization_units();
        let output_constraints = spec.outputs[0].constraints.clone();
        let limit = budget.gas.min(ledger.gas_remaining);
        ledger.initialization_remaining -= u64::from(init);
        ledger.output_remaining -= OUTPUT_BYTES;
        ledger.gas_remaining -= limit;
        if !meter(SyncCharge::Initialize(init)) || !meter(SyncCharge::Output(OUTPUT_BYTES)) {
            return Err(ledger.annotate(
                error(FailureKind::Budget, "caller initialization/output budget"),
                0,
            ));
        }
        if cancel.is_cancelled() || !window.is_live() {
            let kind = if cancel.is_cancelled() {
                FailureKind::Cancelled
            } else {
                FailureKind::Deadline
            };
            return Err(ledger.annotate(
                error(
                    kind,
                    "invocation expired during initialization/output admission",
                ),
                0,
            ));
        }
        let at = web_clock_ms();
        let reused = previous.is_some() && self.mode == ReuseMode::QualifiedOneSlot;
        let slot = if reused {
            self.stats.instances_reused += 1;
            previous.expect("checked previous")
        } else {
            drop(previous);
            self.instantiate().map_err(|e| ledger.annotate(e, 0))?
        };
        let instantiate = if reused {
            Duration::ZERO
        } else {
            duration(at, web_clock_ms())
        };
        if slot.poisoned.get() || slot.frame.borrow().is_some() {
            return Err(
                ledger.annotate(error(FailureKind::Protocol, "unclean reusable instance"), 0)
            );
        }
        let frame = Frame {
            window,
            limit,
            used: 0,
            cancel,
            meter,
            failure: None,
        };
        if let Err(kind) = frame.gate() {
            return Err(ledger.annotate(error(kind, "invocation expired during instance setup"), 0));
        }
        *slot.frame.borrow_mut() = Some(frame);
        // Set before crossing into JS/WASM. A nonlocal/unknown exit cannot leave an idle Slot.
        self.unknown_completion = true;
        let started = web_clock_ms();
        let result = slot
            .run
            .call1(&JsValue::UNDEFINED, &JsValue::from_f64(input));
        let finished = web_clock_ms();
        let Some(frame) = slot.frame.borrow_mut().take() else {
            return Err(ledger.annotate(
                error(FailureKind::Protocol, "invocation frame disappeared"),
                0,
            ));
        };
        if frame.used > limit || slot.poisoned.get() {
            return Err(ledger.annotate(
                error(FailureKind::Protocol, "invalid invocation accounting"),
                0,
            ));
        }
        ledger.gas_remaining += limit - frame.used;
        let result = match result {
            Err(_) => Err(error(
                frame.failure.unwrap_or(FailureKind::Trap),
                "synchronous browser trap",
            )),
            Ok(value) => match value.as_f64().filter(|v| v.is_finite()) {
                None => Err(error(FailureKind::Protocol, "nonfinite numeric result")),
                Some(value) => {
                    if frame.used == 0 || frame.failure.is_some() {
                        Err(error(
                            FailureKind::Protocol,
                            "successful export omitted or suppressed instruction accounting",
                        ))
                    } else if output_constraints
                        .validate_value(ScalarType::Number, &ScalarValue::Number(value))
                        .is_err()
                    {
                        Err(error(
                            FailureKind::Protocol,
                            "Number output violates contract",
                        ))
                    } else if let Err(kind) = frame.gate() {
                        Err(error(kind, "late or cancelled synchronous return"))
                    } else if authorize(identity, AuthorizationStage::BeforeAcceptance).is_err() {
                        Err(error(
                            FailureKind::Permission,
                            "authorization before acceptance",
                        ))
                    } else if let Err(kind) = frame.gate() {
                        Err(error(kind, "expired during acceptance"))
                    } else if !frame.cancel.accept() {
                        Err(error(FailureKind::Cancelled, "cancel won acceptance race"))
                    } else {
                        Ok(if value == 0.0 { 0.0 } else { value })
                    }
                }
            },
        };
        let used = frame.used;
        drop(frame);
        drop(execution_credit);
        self.unknown_completion = false;
        let value = result.map_err(|failure| ledger.annotate(failure, used))?;
        let instance_id = slot.id;
        self.stats.calls_completed += 1;
        if self.mode == ReuseMode::QualifiedOneSlot {
            self.idle = Some(slot);
        } else {
            drop(slot);
        }
        Ok(SyncOutput {
            value,
            metrics: CallMetrics {
                instance_id,
                reused,
                instantiate,
                execution: duration(started, finished),
                total: duration(total, web_clock_ms()),
                initialization_units: init,
                initialization_remaining: ledger.initialization_remaining,
                gas_used: used,
                gas_remaining: ledger.gas_remaining,
                output_remaining_bytes: ledger.output_remaining,
            },
            _output_credit: output_credit,
        })
    }
}
