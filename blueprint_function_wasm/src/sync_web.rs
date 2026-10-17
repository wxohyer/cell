//! Browser preparation and actual synchronous Number execution. No Worker or
//! Promise is returned from evaluation; compile() alone is asynchronous preparation.
use crate::sync_execution::*;
use crate::sync_execution::{MAX_WALL, error, web_clock_ms};
use crate::sync_policy::{CertifiedSyncModule, MAX_EXECUTION_UNITS, OUTPUT_BYTES};
use cell_blueprint_function::{ScalarType, ScalarValue};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};
use wasm_bindgen::{JsCast, prelude::*};

pub struct PreparedSyncCode {
    module: js_sys::WebAssembly::Module,
    certificate: CertifiedSyncModule,
}
impl PreparedSyncCode {
    pub async fn compile(certificate: &CertifiedSyncModule) -> Result<Self, SyncError> {
        let bytes = js_sys::Uint8Array::from(certificate.derived_bytes());
        let value =
            wasm_bindgen_futures::JsFuture::from(js_sys::WebAssembly::compile(bytes.as_ref()))
                .await
                .map_err(|_| error(FailureKind::Unavailable, "browser compile failed"))?;
        let module = value.dyn_into().map_err(|_| {
            error(
                FailureKind::Protocol,
                "browser compile returned a foreign type",
            )
        })?;
        Ok(Self {
            module,
            certificate: certificate.clone(),
        })
    }
    pub(crate) fn module(&self) -> &js_sys::WebAssembly::Module {
        &self.module
    }
    pub(crate) fn certificate(&self) -> &CertifiedSyncModule {
        &self.certificate
    }
    pub fn binding_digest(&self) -> &str {
        self.certificate.binding_digest()
    }
}
pub struct WebSyncRuntime {
    prepared: Arc<PreparedSyncCode>,
    identity: CallScope,
    next_instance: u64,
}
impl WebSyncRuntime {
    pub fn from_prepared(
        prepared: Arc<PreparedSyncCode>,
        identity: CallIdentity,
        _mode: ReuseMode,
    ) -> Result<Self, SyncError> {
        if identity.binding_digest() != prepared.binding_digest() {
            return Err(error(FailureKind::Identity, "prepared binding differs"));
        }
        Ok(Self {
            prepared,
            identity: identity.reuse_scope(),
            next_instance: 0,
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
        let _claim = cancel.claim().ok_or_else(|| {
            ledger.annotate(
                error(FailureKind::Protocol, "call token already claimed"),
                0,
            )
        })?;
        let start = web_clock_ms();
        let certificate = &self.prepared.certificate;
        let spec = &certificate.section().library.functions[0];
        if !self.identity.accepts(identity)
            || identity.binding_digest() != certificate.binding_digest()
        {
            return Err(ledger.annotate(error(FailureKind::Identity, "complete scope differs"), 0));
        }
        if authorize(identity, AuthorizationStage::BeforeExecution).is_err() {
            return Err(ledger.annotate(
                error(FailureKind::Permission, "authorization before execution"),
                0,
            ));
        }
        if cancel.is_cancelled() || !cancel.is_active() {
            return Err(ledger.annotate(
                error(FailureKind::Cancelled, "cancelled or reused call token"),
                0,
            ));
        }
        if !input.is_finite()
            || spec.inputs[0]
                .constraints
                .validate_value(ScalarType::Number, &ScalarValue::Number(input))
                .is_err()
        {
            return Err(ledger.annotate(error(FailureKind::Input, "invalid Number input"), 0));
        }
        if budget.gas == 0
            || budget.gas > certificate.budget().execution_units
            || budget.gas > MAX_EXECUTION_UNITS
            || budget.wall.is_zero()
            || budget.wall > MAX_WALL
        {
            return Err(ledger.annotate(
                error(FailureKind::Budget, "call exceeds certified budget"),
                0,
            ));
        }
        let elapsed = admission.elapsed();
        if elapsed >= budget.wall || !start.is_finite() {
            return Err(ledger.annotate(
                error(FailureKind::Deadline, "original admission expired"),
                0,
            ));
        }
        // Validation already elapsed from the original admission. Keep that
        // absolute anchor rather than subtracting the same setup a second time.
        let deadline = admission
            .deadline_ms(budget.wall)
            .map_err(|failure| ledger.annotate(failure, 0))?;
        let init = certificate.initialization_units();
        if ledger.initialization_remaining < u64::from(init)
            || ledger.gas_remaining == 0
            || ledger.output_remaining < OUTPUT_BYTES
        {
            return Err(
                ledger.annotate(error(FailureKind::Budget, "cumulative ledger exhausted"), 0)
            );
        }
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
        let used = Rc::new(Cell::new(0u32));
        let failure = Rc::new(Cell::new(None));
        let used_in = used.clone();
        let failed_in = failure.clone();
        let cancel_in = cancel.clone();
        let charge = Closure::wrap(Box::new(move || -> Result<(), JsValue> {
            let now = web_clock_ms();
            let reason = if cancel_in.is_cancelled() {
                Some(FailureKind::Cancelled)
            } else if !now.is_finite() || now >= deadline {
                Some(FailureKind::Deadline)
            } else if used_in.get() >= limit {
                Some(FailureKind::Budget)
            } else if !meter(SyncCharge::Execution(1)) {
                Some(FailureKind::Budget)
            } else {
                None
            };
            if let Some(reason) = reason {
                failed_in.set(Some(reason));
                return Err(JsValue::from_str("cell.sync-number bounded call ended"));
            }
            used_in.set(used_in.get() + 1);
            Ok(())
        }) as Box<dyn FnMut() -> Result<(), JsValue>>);
        let imports = js_sys::Object::new();
        let namespace = js_sys::Object::new();
        js_sys::Reflect::set(&namespace, &JsValue::from_str("charge"), charge.as_ref()).map_err(
            |_| {
                ledger.annotate(
                    error(FailureKind::Protocol, "charge import construction"),
                    0,
                )
            },
        )?;
        js_sys::Reflect::set(&imports, &JsValue::from_str("cell_sync"), &namespace).map_err(
            |_| {
                ledger.annotate(
                    error(FailureKind::Protocol, "charge namespace construction"),
                    0,
                )
            },
        )?;
        let instantiated = web_clock_ms();
        let instance = js_sys::WebAssembly::Instance::new(&self.prepared.module, &imports)
            .map_err(|_| ledger.annotate(error(FailureKind::Trap, "instance construction"), 0))?;
        self.next_instance = self.next_instance.checked_add(1).ok_or_else(|| {
            ledger.annotate(error(FailureKind::Budget, "instance counter exhausted"), 0)
        })?;
        let run = js_sys::Reflect::get(&instance.exports(), &JsValue::from_str("run"))
            .ok()
            .and_then(|v| v.dyn_into::<js_sys::Function>().ok())
            .ok_or_else(|| {
                ledger.annotate(
                    error(FailureKind::Protocol, "certified run export disappeared"),
                    0,
                )
            })?;
        let execution_start = web_clock_ms();
        let result = run.call1(
            &JsValue::UNDEFINED,
            &JsValue::from_f64(if input == 0.0 { 0.0 } else { input }),
        );
        let finished = web_clock_ms();
        let consumed = used.get();
        ledger.gas_remaining += limit - consumed;
        let result = match result {
            Err(_) => Err(error(
                failure.get().unwrap_or(FailureKind::Trap),
                "synchronous browser trap",
            )),
            Ok(value) => {
                if let Some(value) = value.as_f64().filter(|value| value.is_finite()) {
                    if spec.outputs[0]
                        .constraints
                        .validate_value(ScalarType::Number, &ScalarValue::Number(value))
                        .is_err()
                    {
                        Err(error(
                            FailureKind::Protocol,
                            "Number output violates contract",
                        ))
                    } else if cancel.is_cancelled() {
                        Err(error(FailureKind::Cancelled, "cancelled before acceptance"))
                    } else if !finished.is_finite() || finished >= deadline {
                        Err(error(FailureKind::Deadline, "late synchronous result"))
                    } else if authorize(identity, AuthorizationStage::BeforeAcceptance).is_err() {
                        Err(error(
                            FailureKind::Permission,
                            "authorization before acceptance",
                        ))
                    } else if !web_clock_ms().is_finite() || web_clock_ms() >= deadline {
                        Err(error(FailureKind::Deadline, "expired during acceptance"))
                    } else if !cancel.accept() {
                        Err(error(FailureKind::Cancelled, "cancel won acceptance race"))
                    } else {
                        Ok(if value == 0.0 { 0.0 } else { value })
                    }
                } else {
                    Err(error(
                        FailureKind::Protocol,
                        "result is not a finite Number",
                    ))
                }
            }
        };
        // Drop every Instance/function/Host closure and execution guard before returning.
        drop(run);
        drop(instance);
        drop(imports);
        drop(namespace);
        drop(charge);
        drop(execution_credit);
        let value = result.map_err(|failure| ledger.annotate(failure, consumed))?;
        let duration = |a: f64, b: f64| {
            Duration::try_from_secs_f64(((b - a) / 1000.0).max(0.0)).unwrap_or(Duration::MAX)
        };
        Ok(SyncOutput {
            value,
            metrics: CallMetrics {
                instance_id: self.next_instance,
                reused: false,
                instantiate: duration(instantiated, execution_start),
                execution: duration(execution_start, finished),
                total: duration(start, finished),
                initialization_units: init,
                initialization_remaining: ledger.initialization_remaining,
                gas_used: consumed,
                gas_remaining: ledger.gas_remaining,
                output_remaining_bytes: ledger.output_remaining,
            },
            _output_credit: output_credit,
        })
    }
}
