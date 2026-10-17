//! One-slot Native reuse for the formal stateless numeric ABI. No legacy ABI reset.
//! Static qualification and metering have one authority: `sync_policy`.
pub use crate::sync_execution::*;
use crate::sync_execution::{MAX_FUEL, MAX_WALL, business_error, error};
use crate::sync_policy::{CertifiedSyncModule, MAX_EXECUTION_UNITS, OUTPUT_BYTES};
use cell_blueprint_function::{ScalarConstraints, ScalarType, ScalarValue};
use std::{
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};
use wasmtime::{
    Caller, Engine, Instance, InstancePre, Linker, Module, Store, StoreLimits, StoreLimitsBuilder,
    TypedFunc,
};

struct Frame {
    limit: u32,
    used: u32,
    deadline: Instant,
    cancel: Cancellation,
    meter: ChargeHook,
    failure: Option<FailureKind>,
    business_index: Option<u32>,
}
#[derive(Debug)]
struct BusinessTrap(u32);
impl fmt::Display for BusinessTrap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("private declared-business signal")
    }
}
impl std::error::Error for BusinessTrap {}
impl Frame {
    fn gate(&self) -> Result<(), FailureKind> {
        if self.cancel.is_cancelled() {
            Err(FailureKind::Cancelled)
        } else if Instant::now() >= self.deadline {
            Err(FailureKind::Deadline)
        } else {
            Ok(())
        }
    }
    fn charge(&mut self) -> Result<(), wasmtime::Error> {
        let fault = self
            .gate()
            .err()
            .or_else(|| (self.used >= self.limit).then_some(FailureKind::Budget));
        if let Some(kind) = fault {
            self.failure = Some(kind);
            return Err(wasmtime::format_err!("stateless invocation gate"));
        }
        if !(self.meter)(SyncCharge::Execution(1)) {
            self.failure = Some(FailureKind::Budget);
            return Err(wasmtime::format_err!("caller execution budget"));
        }
        self.used += 1;
        if let Err(kind) = self.gate() {
            self.failure = Some(kind);
            return Err(wasmtime::format_err!("expired during charge"));
        }
        Ok(())
    }
    fn signal(&mut self, index: i32, catalog_count: u32) -> Result<(), wasmtime::Error> {
        let fatal = self.failure.or_else(|| self.gate().err());
        if let Some(kind) = fatal {
            self.failure = Some(kind);
            return Err(wasmtime::format_err!("fatal invocation gate"));
        }
        if self.used == 0
            || index < 0
            || index as u32 >= catalog_count
            || self.business_index.is_some()
        {
            self.failure = Some(FailureKind::Protocol);
            return Err(wasmtime::format_err!("invalid declared-business signal"));
        }
        let index = index as u32;
        self.business_index = Some(index);
        Err(wasmtime::Error::new(BusinessTrap(index)))
    }
}
struct State {
    frame: Option<Frame>,
    limits: StoreLimits,
}
struct Slot {
    store: Store<State>,
    _instance: Instance,
    run: TypedFunc<f64, f64>,
    id: u64,
}

fn engine_config() -> wasmtime::Config {
    let mut config = wasmtime::Config::new();
    // The certified policy uses only MVP control/direct calls/i32 plus f64.
    // charge and fail are ordinary function imports, requiring no proposal.
    // Do not inherit engine defaults (including GC without a configured collector)
    // or the broader Task profile features; static qualification remains authoritative.
    config
        .wasm_features(wasmtime::WasmFeatures::all(), false)
        .wasm_features(wasmtime::WasmFeatures::FLOATS, true)
        .consume_fuel(true);
    config
}

/// Compiled immutable code prepared before a Run. Holds no owner or invocation authority.
pub struct PreparedSyncCode {
    engine: Engine,
    instance_pre: InstancePre<State>,
    binding: String,
    certificate_gas: u32,
    initialization_units: u32,
    input_constraints: ScalarConstraints,
    output_constraints: ScalarConstraints,
    business_catalog_count: Option<u32>,
}
impl PreparedSyncCode {
    /// Compilation is preparation work; an external supervisor must bound it.
    /// The certificate is constructed only by the shared formal static policy validator.
    pub fn compile(cert: &CertifiedSyncModule) -> Result<Self, SyncError> {
        let engine = Engine::new(&engine_config())
            .map_err(|e| error(FailureKind::Unavailable, e.to_string()))?;
        let module = Module::new(&engine, cert.derived_bytes())
            .map_err(|e| error(FailureKind::Unavailable, e.to_string()))?;
        let entry = &cert.section().entries[0];
        let spec = cert
            .section()
            .library
            .functions
            .iter()
            .find(|f| f.id == entry.function_id)
            .ok_or_else(|| error(FailureKind::Protocol, "certified callable absent"))?;
        let business_catalog_count = if cert.supports_business_errors() {
            let count = u32::try_from(cert.business_errors().len())
                .map_err(|_| error(FailureKind::Protocol, "error catalog count"))?;
            if count == 0 {
                return Err(error(FailureKind::Protocol, "empty business catalog"));
            }
            Some(count)
        } else {
            None
        };
        let mut linker = Linker::new(&engine);
        linker
            .func_wrap("cell_sync", "charge", |mut caller: Caller<'_, State>| {
                caller
                    .data_mut()
                    .frame
                    .as_mut()
                    .ok_or_else(|| wasmtime::format_err!("no active invocation"))?
                    .charge()
            })
            .map_err(|e| error(FailureKind::Unavailable, e.to_string()))?;
        if let Some(count) = business_catalog_count {
            linker
                .func_wrap(
                    "cell_sync_business",
                    "fail",
                    move |mut caller: Caller<'_, State>, index: i32| {
                        caller
                            .data_mut()
                            .frame
                            .as_mut()
                            .ok_or_else(|| wasmtime::format_err!("no active business frame"))?
                            .signal(index, count)
                    },
                )
                .map_err(|e| error(FailureKind::Unavailable, e.to_string()))?;
        }
        // Resolve and type-check only store-independent host functions during preparation.
        // InstancePre creates no Store or guest instance and executes no guest code.
        let instance_pre = linker
            .instantiate_pre(&module)
            .map_err(|e| error(FailureKind::Protocol, e.to_string()))?;
        Ok(Self {
            engine,
            instance_pre,
            binding: cert.binding_digest().into(),
            certificate_gas: cert.budget().execution_units,
            initialization_units: cert.initialization_units(),
            input_constraints: spec.inputs[0].constraints.clone(),
            output_constraints: spec.outputs[0].constraints.clone(),
            business_catalog_count,
        })
    }
    pub fn binding_digest(&self) -> &str {
        &self.binding
    }
}
/// An exact prepared certificate bound to one Run/Owner/Instance/source/grant scope.
/// Fresh is the default mode; application routing is unchanged by this optional executor.
pub struct NativeSyncRuntime {
    prepared: Arc<PreparedSyncCode>,
    scope: CallScope,
    mode: ReuseMode,
    idle: Option<Slot>,
    stats: Statistics,
}
impl NativeSyncRuntime {
    /// Pure binding after running-time identities exist. Does not compile or instantiate.
    pub fn from_prepared(
        prepared: Arc<PreparedSyncCode>,
        identity: CallIdentity,
        mode: ReuseMode,
    ) -> Result<Self, SyncError> {
        if identity.binding != prepared.binding {
            return Err(error(FailureKind::Identity, "certificate binding differs"));
        }
        Ok(Self {
            prepared,
            scope: identity.reuse_scope(),
            mode,
            idle: None,
            stats: Statistics::default(),
        })
    }
    /// Convenience for standalone callers. Applications compile PreparedSyncCode before Run.
    pub fn compile(
        cert: &CertifiedSyncModule,
        identity: CallIdentity,
        mode: ReuseMode,
    ) -> Result<Self, SyncError> {
        Self::from_prepared(Arc::new(PreparedSyncCode::compile(cert)?), identity, mode)
    }
    pub fn statistics(&self) -> Statistics {
        let mut s = self.stats;
        s.idle_instances = usize::from(self.idle.is_some());
        // Public snapshots occur outside invoke's exclusive mutable borrow. Every created
        // instance except the one idle Slot has retired, including unwinding/unknown exits.
        s.instances_discarded = s.instances_created.saturating_sub(s.idle_instances as u64);
        s
    }
    /// Disabling reuse retires the idle instance immediately. Re-enabling starts from a new one.
    pub fn set_reuse_mode(&mut self, mode: ReuseMode) {
        if mode != self.mode {
            self.retire_idle();
            self.mode = mode;
        }
    }
    /// Called by the owning application on Stop, owner retirement, or grant revocation.
    pub fn retire_idle(&mut self) {
        drop(self.idle.take());
    }
    fn instantiate(&mut self) -> Result<Slot, SyncError> {
        let mut store = Store::new(
            &self.prepared.engine,
            State {
                frame: None,
                limits: StoreLimitsBuilder::new()
                    .instances(1)
                    .memories(0)
                    .tables(0)
                    .build(),
            },
        );
        store.limiter(|state| &mut state.limits);
        // Qualification rejects start, memory/table/global and every hidden state section.
        // No guest export executes while there is no active frame.
        let instance = self
            .prepared
            .instance_pre
            .instantiate(&mut store)
            .map_err(|e| error(FailureKind::Protocol, e.to_string()))?;
        let run = instance
            .get_typed_func::<f64, f64>(&mut store, "run")
            .map_err(|e| error(FailureKind::Protocol, e.to_string()))?;
        self.stats.instances_created += 1;
        Ok(Slot {
            store,
            _instance: instance,
            run,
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
        let total = Instant::now();
        // Take first: every early error/panic drops the previous idle instance. Only a fully
        // accepted, cleaned synchronous return can put a Slot back into this executor.
        let previous = self.idle.take();
        let Some(_cancellation_claim) = cancel.claim() else {
            return Err(ledger.annotate(
                error(
                    FailureKind::Protocol,
                    "cancellation token is already bound to another invocation",
                ),
                0,
            ));
        };
        let validated_input = self
            .prepared
            .input_constraints
            .validate_value(ScalarType::Number, &ScalarValue::Number(input));
        let failure = if !self.scope.accepts(identity) {
            Some(error(
                FailureKind::Identity,
                "complete invocation identity differs",
            ))
        } else if authorize(identity, AuthorizationStage::BeforeExecution).is_err() {
            Some(error(
                FailureKind::Permission,
                "authorization denied before execution",
            ))
        } else if !input.is_finite() || validated_input.is_err() {
            Some(error(FailureKind::Input, "finite scalar input required"))
        } else if budget.gas == 0
            || budget.gas > MAX_EXECUTION_UNITS
            || budget.gas > self.prepared.certificate_gas
            || budget.engine_fuel == 0
            || budget.engine_fuel > MAX_FUEL
            || budget.wall.is_zero()
            || budget.wall > MAX_WALL
        {
            Some(error(FailureKind::Budget, "call exceeds certified budget"))
        } else if cancel.is_cancelled() {
            Some(error(FailureKind::Cancelled, "cancelled before execution"))
        } else if !cancel.is_active() {
            Some(error(
                FailureKind::Protocol,
                "cancellation token was already consumed",
            ))
        } else if Instant::now() >= admission.at + budget.wall {
            Some(error(FailureKind::Deadline, "original admission expired"))
        } else if ledger.initialization_remaining < u64::from(self.prepared.initialization_units)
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
        let Ok(ScalarValue::Number(input)) = validated_input else {
            return Err(ledger.annotate(
                error(FailureKind::Protocol, "numeric input normalization failed"),
                0,
            ));
        };
        let limit = budget.gas.min(ledger.gas_remaining);
        // Reserve before guest entry. An unwinding/unknown completion consumes this full
        // reservation. Known terminal work refunds only the proven unused semantic units.
        ledger.initialization_remaining -= u64::from(self.prepared.initialization_units);
        ledger.gas_remaining -= limit;
        ledger.output_remaining -= OUTPUT_BYTES;
        if !meter(SyncCharge::Initialize(self.prepared.initialization_units))
            || !meter(SyncCharge::Output(OUTPUT_BYTES))
        {
            return Err(ledger.annotate(
                error(
                    FailureKind::Budget,
                    "caller initialization or output budget",
                ),
                0,
            ));
        }
        // A caller budget/credit hook may consume time or retire this invocation.
        // Do not construct an instance or enter its export after that original gate closed.
        if cancel.is_cancelled() || admission.elapsed() >= budget.wall {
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
        let instantiate_at = Instant::now();
        let reused = previous.is_some() && self.mode == ReuseMode::QualifiedOneSlot;
        let mut slot = if reused {
            self.stats.instances_reused += 1;
            previous.expect("checked previous")
        } else {
            drop(previous);
            match self.instantiate() {
                Ok(slot) => slot,
                Err(e) => return Err(ledger.annotate(e, 0)),
            }
        };
        let instantiate = if reused {
            Duration::ZERO
        } else {
            instantiate_at.elapsed()
        };
        if slot.store.data().frame.is_some() {
            return Err(ledger.annotate(error(FailureKind::Protocol, "dirty invocation frame"), 0));
        }
        if let Err(e) = slot.store.set_fuel(budget.engine_fuel) {
            return Err(ledger.annotate(error(FailureKind::Protocol, e.to_string()), 0));
        }
        let frame = Frame {
            limit,
            used: 0,
            deadline: admission.at + budget.wall,
            cancel,
            meter,
            failure: None,
            business_index: None,
        };
        if let Err(kind) = frame.gate() {
            return Err(ledger.annotate(error(kind, "invocation expired during instance setup"), 0));
        }
        slot.store.data_mut().frame = Some(frame);
        let started = Instant::now();
        let result = slot.run.call(&mut slot.store, input);
        let execution = started.elapsed();
        let Some(frame) = slot.store.data_mut().frame.take() else {
            return Err(
                ledger.annotate(error(FailureKind::Protocol, "missing invocation frame"), 0)
            );
        };
        if frame.used > limit {
            return Err(ledger.annotate(
                error(FailureKind::Protocol, "invalid semantic accounting"),
                0,
            ));
        }
        ledger.gas_remaining += limit - frame.used;
        let terminal = match result {
            Ok(value) => {
                if frame.used == 0 || frame.failure.is_some() || frame.business_index.is_some() {
                    Err(error(
                        FailureKind::Protocol,
                        "successful export omitted or suppressed instruction accounting",
                    ))
                } else if let Err(kind) = frame.gate() {
                    Err(error(kind, "late or cancelled synchronous return"))
                } else if !value.is_finite()
                    || self
                        .prepared
                        .output_constraints
                        .validate_value(ScalarType::Number, &ScalarValue::Number(value))
                        .is_err()
                {
                    Err(error(FailureKind::Protocol, "nonfinite numeric result"))
                } else if authorize(identity, AuthorizationStage::BeforeAcceptance).is_err() {
                    Err(error(
                        FailureKind::Permission,
                        "authorization denied before acceptance",
                    ))
                } else if let Err(kind) = frame.gate() {
                    Err(error(kind, "expired during acceptance"))
                } else if !frame.cancel.accept() {
                    Err(error(FailureKind::Cancelled, "cancel won acceptance race"))
                } else {
                    Ok(if value == 0.0 { 0.0 } else { value })
                }
            }
            Err(engine_error) => {
                if let Some(kind) = frame.failure {
                    Err(error(kind, engine_error.to_string()))
                } else if let Some(index) = frame.business_index {
                    if engine_error
                        .downcast_ref::<BusinessTrap>()
                        .map(|signal| signal.0)
                        != Some(index)
                        || !self
                            .prepared
                            .business_catalog_count
                            .is_some_and(|count| index < count)
                    {
                        Err(error(
                            FailureKind::Protocol,
                            "business signal and typed trap differ",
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
                        Err(business_error(index))
                    }
                } else {
                    let kind = {
                        if matches!(
                            engine_error.downcast_ref::<wasmtime::Trap>(),
                            Some(wasmtime::Trap::OutOfFuel)
                        ) {
                            FailureKind::Fuel
                        } else {
                            FailureKind::Trap
                        }
                    };
                    Err(error(kind, engine_error.to_string()))
                }
            }
        };
        // All call-specific data and execution credit retire before the Slot can become idle.
        let used = frame.used;
        drop(frame);
        drop(execution_credit);
        match terminal {
            Err(failure) => Err(ledger.annotate(failure, used)),
            Ok(value) => {
                let instance_id = slot.id;
                self.stats.calls_completed += 1;
                if let Err(e) = slot.store.set_fuel(0) {
                    return Err(ledger.annotate(error(FailureKind::Protocol, e.to_string()), used));
                }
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
                        execution,
                        total: total.elapsed(),
                        initialization_units: self.prepared.initialization_units,
                        initialization_remaining: ledger.initialization_remaining,
                        gas_used: used,
                        gas_remaining: ledger.gas_remaining,
                        output_remaining_bytes: ledger.output_remaining,
                    },
                    _output_credit: output_credit,
                })
            }
        }
    }
}

#[cfg(test)]
mod engine_tests {
    use super::*;
    use wasm_encoder::*;

    #[test]
    fn native_engine_feature_closure_accepts_sync_shapes_and_rejects_gc() {
        // Tests the actual backend Config independently of certificate qualification.
        // The formal policy/derived-byte audit remains the only module admission gate.
        let engine = Engine::new(&engine_config()).unwrap();
        let mut types = TypeSection::new();
        types.ty().function([], []);
        types.ty().function([ValType::I32], []);
        types.ty().function([ValType::F64], [ValType::F64]);
        let mut imports = ImportSection::new();
        imports.import("cell_sync", "charge", EntityType::Function(0));
        imports.import("cell_sync_business", "fail", EntityType::Function(1));
        let mut functions = FunctionSection::new();
        functions.function(2);
        let mut exports = ExportSection::new();
        exports.export("run", ExportKind::Func, 2);
        let mut function = Function::new([(1, ValType::I32)]);
        for instruction in [
            Instruction::I32Const(1),
            Instruction::LocalSet(1),
            Instruction::Block(BlockType::Empty),
            Instruction::Loop(BlockType::Empty),
            Instruction::Call(0),
            Instruction::LocalGet(1),
            Instruction::I32Eqz,
            Instruction::BrIf(1),
            Instruction::I32Const(0),
            Instruction::LocalSet(1),
            Instruction::Br(0),
            Instruction::End,
            Instruction::End,
            Instruction::LocalGet(0),
            Instruction::F64Const(Ieee64::new(0.0f64.to_bits())),
            Instruction::F64Lt,
            Instruction::If(BlockType::Empty),
            Instruction::I32Const(0),
            Instruction::Call(1),
            Instruction::End,
            Instruction::LocalGet(0),
            Instruction::End,
        ] {
            function.instruction(&instruction);
        }
        let mut code = CodeSection::new();
        code.function(&function);
        let mut module = wasm_encoder::Module::new();
        module
            .section(&types)
            .section(&imports)
            .section(&functions)
            .section(&exports)
            .section(&code);
        assert!(wasmtime::Module::new(&engine, module.finish()).is_ok());

        let mut gc_types = TypeSection::new();
        gc_types.ty().struct_(std::iter::empty::<FieldType>());
        let mut gc_module = wasm_encoder::Module::new();
        gc_module.section(&gc_types);
        let gc_bytes = gc_module.finish();
        wasmparser::Validator::new()
            .validate_all(&gc_bytes)
            .unwrap();
        assert!(wasmtime::Module::new(&engine, gc_bytes).is_err());
    }
}
