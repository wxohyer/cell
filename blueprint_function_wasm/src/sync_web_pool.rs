//! Certificate-gated synchronous browser instances. Preparation alone is asynchronous.
//! One actual Instance may be retained only after a fully accepted, cleaned call.
use crate::sync_execution::*;
use crate::sync_execution::{MAX_WALL, business_error, error, web_clock_ms};
use crate::sync_policy::{CertifiedSyncModule, MAX_EXECUTION_UNITS, OUTPUT_BYTES};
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
    business_signal: Option<BusinessSignal>,
}
struct BusinessSignal {
    index: u32,
    token: JsValue,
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
    fn signal(&mut self, index: i32, catalog_count: usize) -> Result<(), JsValue> {
        if let Some(kind) = self.failure.or_else(|| self.gate().err()) {
            self.failure = Some(kind);
            return Err(JsValue::from_str("fatal invocation gate"));
        }
        if self.used == 0
            || index < 0
            || index as usize >= catalog_count
            || self.business_signal.is_some()
        {
            self.failure = Some(FailureKind::Protocol);
            return Err(JsValue::from_str("invalid declared-business signal"));
        }
        // Only this private object identity can classify the thrown value as Business.
        let token: JsValue = js_sys::Object::new().into();
        self.business_signal = Some(BusinessSignal {
            index: index as u32,
            token: token.clone(),
        });
        Err(token)
    }
}
/// One authority-free set of host imports. It creates no guest Instance or Frame.
/// Ownership moves out of Prepared before any invocation can attach its Frame.
pub(crate) struct UnboundHostBindings {
    imports: js_sys::Object,
    charge: Closure<dyn FnMut() -> Result<(), JsValue>>,
    fail: Option<Closure<dyn FnMut(i32) -> Result<(), JsValue>>>,
    frame: Rc<RefCell<Option<Frame>>>,
    poisoned: Rc<Cell<bool>>,
}
impl UnboundHostBindings {
    pub(crate) fn new(certificate: &CertifiedSyncModule) -> Result<Self, SyncError> {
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
        let fail = if certificate.supports_business_errors() {
            let count = certificate.business_errors().len();
            if count == 0 {
                return Err(error(FailureKind::Protocol, "empty business catalog"));
            }
            let callback_frame = frame.clone();
            let callback_poison = poisoned.clone();
            let fail = Closure::wrap(Box::new(move |index: i32| -> Result<(), JsValue> {
                let Ok(mut frame) = callback_frame.try_borrow_mut() else {
                    callback_poison.set(true);
                    return Err(JsValue::from_str("reentrant business signal"));
                };
                let Some(frame) = frame.as_mut() else {
                    callback_poison.set(true);
                    return Err(JsValue::from_str("missing business frame"));
                };
                frame.signal(index, count)
            }) as Box<dyn FnMut(i32) -> Result<(), JsValue>>);
            let namespace = js_sys::Object::new();
            js_sys::Reflect::set(&namespace, &JsValue::from_str("fail"), fail.as_ref())
                .map_err(|_| error(FailureKind::Protocol, "business import construction"))?;
            js_sys::Reflect::set(
                &imports,
                &JsValue::from_str("cell_sync_business"),
                &namespace,
            )
            .map_err(|_| error(FailureKind::Protocol, "business namespace construction"))?;
            Some(fail)
        } else {
            None
        };
        Ok(Self {
            imports,
            charge,
            fail,
            frame,
            poisoned,
        })
    }
    pub(crate) fn imports(&self) -> &js_sys::Object {
        &self.imports
    }
    pub(crate) fn validate_unbound(&self) -> Result<(), SyncError> {
        let frame = self
            .frame
            .try_borrow()
            .map_err(|_| error(FailureKind::Protocol, "borrowed unbound host frame"))?;
        if self.poisoned.get() || frame.is_some() {
            return Err(error(
                FailureKind::Protocol,
                "unclean unbound host bindings",
            ));
        }
        Ok(())
    }
}

struct Slot {
    _instance: js_sys::WebAssembly::Instance,
    run: js_sys::Function,
    _charge: Closure<dyn FnMut() -> Result<(), JsValue>>,
    _fail: Option<Closure<dyn FnMut(i32) -> Result<(), JsValue>>>,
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
        // Only a genuinely absent seed takes the original inside-call factory path.
        // A borrowed/poisoned/dirty seed fails this call; it is never put back.
        let bindings = match self.prepared.take_unbound_host_bindings()? {
            Some(bindings) => bindings,
            None => UnboundHostBindings::new(self.prepared.certificate())?,
        };
        bindings.validate_unbound()?;
        // Certificate admits no guest state/start and only its profile's exact internal imports.
        let instance =
            js_sys::WebAssembly::Instance::new(self.prepared.module(), bindings.imports())
                .map_err(|_| {
                    error(
                        FailureKind::Protocol,
                        "certified instance construction failed",
                    )
                })?;
        if bindings.poisoned.get() {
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
            _charge: bindings.charge,
            _fail: bindings.fail,
            frame: bindings.frame,
            poisoned: bindings.poisoned,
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
        let failure_timing = |mut failure: SyncError,
                              stage: &'static str,
                              at: Option<f64>,
                              instantiate: Option<Duration>,
                              guest: Option<(f64, f64)>| {
            if matches!(failure.kind, FailureKind::Deadline | FailureKind::Budget) {
                let elapsed = admission.elapsed();
                let us = |value: Option<Duration>| {
                    value
                        .filter(|v| *v != Duration::MAX)
                        .map(|v| v.as_micros().to_string())
                        .unwrap_or_else(|| "null".into())
                };
                failure.message = format!(
                    "{}; host_timing={{stage:{stage},wall_us:{},admission_elapsed_us:{},sdk_pre_instance_us:{},instance_us:{},guest_us:{}}}",
                    failure.message.chars().take(256).collect::<String>(),
                    budget.wall.as_micros(),
                    us(Some(elapsed)),
                    us(at.map(|at| duration(total, at))),
                    us(instantiate),
                    us(guest.map(|(start, end)| duration(start, end))),
                );
            }
            failure
        };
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
            return Err(ledger.annotate(failure_timing(failure, "preflight", None, None, None), 0));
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
        if !meter(SyncCharge::Initialize(init)) {
            return Err(ledger.annotate(
                failure_timing(
                    error(FailureKind::Budget, "caller initialization/output budget"),
                    "caller_initialize",
                    None,
                    None,
                    None,
                ),
                0,
            ));
        }
        if !meter(SyncCharge::Output(OUTPUT_BYTES)) {
            return Err(ledger.annotate(
                failure_timing(
                    error(FailureKind::Budget, "caller initialization/output budget"),
                    "caller_output",
                    None,
                    None,
                    None,
                ),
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
                failure_timing(
                    error(
                        kind,
                        "invocation expired during initialization/output admission",
                    ),
                    "after_initialize_output",
                    None,
                    None,
                    None,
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
            business_signal: None,
        };
        if let Err(kind) = frame.gate() {
            let failure = error(kind, "invocation expired during instance setup");
            return Err(ledger.annotate(
                failure_timing(failure, "instance_setup", Some(at), Some(instantiate), None),
                0,
            ));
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
        let failure_stage = if frame.failure.is_some() {
            "guest_frame_failure"
        } else if frame.business_signal.is_some() {
            "business_return"
        } else {
            "number_return"
        };
        let result = match result {
            Err(thrown) => {
                if let Some(kind) = frame.failure {
                    Err(error(kind, "fatal synchronous invocation"))
                } else if let Some(signal) = &frame.business_signal {
                    if !js_sys::Object::is(&thrown, &signal.token)
                        || !self.prepared.certificate().supports_business_errors()
                        || signal.index as usize
                            >= self.prepared.certificate().business_errors().len()
                    {
                        Err(error(
                            FailureKind::Protocol,
                            "business signal and thrown identity differ",
                        ))
                    } else if let Err(kind) = frame.gate() {
                        Err(error(kind, "expired business signal"))
                    } else if authorize(identity, AuthorizationStage::BeforeAcceptance).is_err() {
                        Err(error(
                            FailureKind::Permission,
                            "business authorization denied",
                        ))
                    } else if let Err(kind) = frame.gate() {
                        Err(error(kind, "expired during business acceptance"))
                    } else if !frame.cancel.accept() {
                        Err(error(
                            FailureKind::Cancelled,
                            "cancel won business acceptance race",
                        ))
                    } else {
                        Err(business_error(signal.index))
                    }
                } else {
                    Err(error(FailureKind::Trap, "synchronous browser trap"))
                }
            }
            Ok(value) => match value.as_f64().filter(|v| v.is_finite()) {
                None => Err(error(FailureKind::Protocol, "nonfinite numeric result")),
                Some(value) => {
                    if frame.used == 0 || frame.failure.is_some() || frame.business_signal.is_some()
                    {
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
        let value = result.map_err(|failure| {
            ledger.annotate(
                failure_timing(
                    failure,
                    failure_stage,
                    Some(at),
                    Some(instantiate),
                    Some((started, finished)),
                ),
                used,
            )
        })?;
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
