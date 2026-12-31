//! 蓝图执行器全量双引擎 / 三引擎对拍测试套件。
//!
//! 系统性对比：
//! - 旧图求值器（`ProgramInvocation::new_prepared_legacy`）
//! - 寄存器字节码 VM（`FastVm` / `exec_fast`）
//! - 无装箱数值批处理内核（`NumericBatchEvaluator` / `UnboxedF64Plan`）
//!
//! 覆盖范围：
//! 1. `Timeline` 60Hz 采样、事件轨、反向/定位/停止及与 `Sequence + Delay` 并发交错；
//! 2. `HostQuery`/`HostCommand`/`HostTask`、`EmitEvent`/`WaitEvent`、`CallTask`、`PrintString` 及跨切片 `host.state_epoch` 变更回滚；
//! 3. `GetPublicProperty`/`SubscribePublicSignal`/`PublicCall` 与 `synchronous`/`public_synchronous` 边界；
//! 4. 未执行 Effect 输出禁读、纯函数分支限制、`SelfValue`/`OwnerValue`/`GetBinding`、`EnumConst`/`EnumIs` 与数组越界；
//! 5. 外部函数库 `LibraryFunction`/`LibraryTask` 正常返回与 `CaptureBusiness` 业务错误捕获；
//! 6. 100 组确定性随机数值程序三引擎对拍（Legacy vs FastVm vs NumericBatchEvaluator，共 1600 点）；
//! 7. 100 组确定性随机控制流与状态机程序双引擎对拍（含多切片 `1 / 3 / 1000`）。

use crate::program::{
    CompiledEntry, CompiledProgram, EffectCallId, EntryKey, EntryPort, ExecutionLimits, Host,
    HostOperation, HostOperationKind, HostOperationSpec, HostParameter, HostTaskHandle, HostValues,
    InstanceHandle, InvocationScope, InvocationState, NamedValues, OwnerHandle, ResumePayload,
    RunId, RuntimeHandle, RuntimeMessage, SourceOwner, Suspension,
};
use crate::{
    CompiledLibraryCall, CompiledLocalVariable, CompiledTypeDeclaration, FlowControl, Graph,
    LibraryCallError, LibraryCallErrorKind, Node, NodeKind, NumericBatchEvaluator,
    NumericEvalSliceOutcome, NumericFunctionSelector, NumericScalarSample, PreparedProgram,
    ProgramInvocation, TypeKey, TypeSource, Value, ValueType, checked_numeric_function,
};
use blueprint_definition::function_library::{
    CallableDeterminism, CallableEffect, CallableErrorSpec, CallableIdentity, CallableKind,
    CallablePortSpec, CallableSpec, CallableStateModel, ExactCallableRef,
    FUNCTION_LIBRARY_SCHEMA_ID, ImplementationRef, LibrarySpec, LibraryTarget, QueryEpoch,
    ScalarConstraints, ScalarType,
};
use blueprint_definition::{
    BindingId, CompareMode, EventId, FunctionPurity, GraphId, ImportId, LibraryErrorMode,
    LocalVariableId, MathExpression, PortId, TimelineDefinition, TimelineEventKey,
    TimelineFloatKey, TimelineTrack, TimelineTrackKind, VariableId, VariantId,
};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

/// 全功能确定性对拍宿主：记录全部副作用日志以严格比对旧引擎与新字节码 VM 的行为轨迹。
#[derive(Clone, Debug, Default)]
struct FullDiffHost {
    vars: BTreeMap<VariableId, Value>,
    bindings: BTreeMap<BindingId, Value>,
    public_props: BTreeMap<ImportId, Value>,
    specs: Vec<HostOperationSpec>,
    epoch: u64,
    /// 若为 `Some(n)`，第 `n` 次 `query` 后自动递增 `epoch`，用于测试跨切片纯求值回滚。
    bump_epoch_after_query: Option<usize>,
    query_count: usize,
    command_log: Vec<(HostOperation, HostValues)>,
    event_log: Vec<(EventId, InstanceHandle, NamedValues)>,
    sub_log: Vec<(ImportId, EventId)>,
    messages: Vec<(String, String, [f32; 4], Duration, Option<String>)>,
    public_call_sync: bool,
    next_ticket_raw: u64,
    /// 外部函数库回调模式：`0=正常`、`1=业务错误`、`2=非业务致命错误`。
    library_mode: u8,
}

impl FullDiffHost {
    fn next_ticket(&mut self, scope: &InvocationScope) -> HostTaskHandle {
        self.next_ticket_raw += 1;
        let mut id_gen = SequenceIdGenerator::new((900_000 + self.next_ticket_raw).into());
        HostTaskHandle {
            instance: scope.instance,
            task: id_gen.generate(),
            generation: 1,
        }
    }
}

impl Host for FullDiffHost {
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        self.specs
            .iter()
            .find(|s| s.operation == operation)
            .cloned()
    }

    fn state_epoch(&self, _scope: &InvocationScope) -> u64 {
        self.epoch
    }

    fn query(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String> {
        self.query_count += 1;
        let cur = self.epoch as i64;
        let bonus = match arguments.get("add") {
            Some(Value::Int(v)) => *v,
            _ => 0,
        };
        if self.bump_epoch_after_query == Some(self.query_count) {
            self.epoch += 1;
        }
        Ok(BTreeMap::from([(
            "out".into(),
            Value::Int(cur * 10 + bonus),
        )]))
    }

    fn command(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String> {
        self.command_log.push((operation, arguments.clone()));
        self.epoch += 1;
        let v = match arguments.get("value") {
            Some(Value::Int(i)) => *i + 1,
            _ => self.command_log.len() as i64,
        };
        Ok(BTreeMap::from([("out".into(), Value::Int(v))]))
    }

    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        _call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostTaskHandle, String> {
        self.command_log.push((operation, arguments));
        Ok(self.next_ticket(scope))
    }

    fn variable_get(
        &mut self,
        _scope: &InvocationScope,
        variable: VariableId,
    ) -> Result<Value, String> {
        self.vars
            .get(&variable)
            .cloned()
            .ok_or_else(|| "missing variable".into())
    }

    fn variable_set(
        &mut self,
        _scope: &InvocationScope,
        variable: VariableId,
        value: Value,
    ) -> Result<(), String> {
        self.vars.insert(variable, value);
        self.epoch += 1;
        Ok(())
    }

    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
    }

    fn owner_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Owner(scope.owner)))
    }

    fn binding_get(
        &mut self,
        _scope: &InvocationScope,
        binding: BindingId,
    ) -> Result<Value, String> {
        self.bindings
            .get(&binding)
            .cloned()
            .ok_or_else(|| "missing binding".into())
    }

    fn emit_event(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        event: EventId,
        target: InstanceHandle,
        arguments: NamedValues,
    ) -> Result<(), String> {
        self.event_log.push((event, target, arguments));
        self.epoch += 1;
        Ok(())
    }

    fn publish_messages(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        for m in messages {
            let chan = match m.channel {
                crate::RuntimeMessageChannel::Console => "console",
                crate::RuntimeMessageChannel::Screen => "screen",
            };
            self.messages
                .push((chan.into(), m.text, m.color, m.duration, m.key));
        }
        Ok(())
    }

    fn get_public_property(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        import: ImportId,
        _target: RuntimeHandle,
    ) -> Result<Value, String> {
        self.public_props
            .get(&import)
            .cloned()
            .ok_or_else(|| "missing public property".into())
    }

    fn subscribe_public_signal(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        import: ImportId,
        _target: RuntimeHandle,
        event: EventId,
    ) -> Result<(), String> {
        self.sub_log.push((import, event));
        self.epoch += 1;
        Ok(())
    }

    fn public_call_is_synchronous(
        &self,
        _scope: &InvocationScope,
        _import: ImportId,
        _target: RuntimeHandle,
    ) -> Result<bool, String> {
        Ok(self.public_call_sync)
    }

    fn begin_public_call(
        &mut self,
        scope: &InvocationScope,
        _call: &EffectCallId,
        _import: ImportId,
        _target: RuntimeHandle,
        _arguments: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        Ok(self.next_ticket(scope))
    }

    fn begin_synchronous_public_call(
        &mut self,
        scope: &InvocationScope,
        _call: &EffectCallId,
        _import: ImportId,
        _target: RuntimeHandle,
        _arguments: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        Ok(self.next_ticket(scope))
    }

    fn library_function(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
    ) -> Result<NamedValues, LibraryCallError> {
        match self.library_mode {
            1 => Err(LibraryCallError::new(
                LibraryCallErrorKind::Business,
                "diff.library.rejected",
                "business rejected",
            )),
            2 => Err(LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "test.library.fatal",
                "fatal host error",
            )),
            _ => {
                let input = match arguments.values().next() {
                    Some(Value::Int(v)) => *v,
                    _ => 0,
                };
                let mut out = BTreeMap::new();
                for (pid, spec) in binding.outputs() {
                    let val = if spec.key == "first" {
                        input + 10
                    } else {
                        input * 3
                    };
                    out.insert(*pid, Value::Int(val));
                }
                Ok(out)
            }
        }
    }

    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &CompiledLibraryCall,
        _arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        Ok(self.next_ticket(scope))
    }
}

fn fixed_scope() -> InvocationScope {
    let mut ids = SequenceIdGenerator::new(700_000);
    let run: RunId = ids.generate();
    let owner = OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let instance = InstanceHandle {
        owner,
        instance: ids.generate(),
        generation: 1,
    };
    InvocationScope {
        run,
        owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    }
}

fn fixed_owner() -> SourceOwner {
    let mut ids = SequenceIdGenerator::new(710_000);
    SourceOwner {
        project: ids.generate::<crate::OwnerId>().into_raw(),
        resource: ids.generate::<crate::OwnerId>().into_raw(),
        definition: ids.generate(),
    }
}

fn values_equiv(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => {
            if x.is_nan() && y.is_nan() {
                true
            } else {
                (x - y).abs() <= 1e-11 || x.to_bits() == y.to_bits()
            }
        }
        (Value::Vector(x), Value::Vector(y)) => x
            .iter()
            .zip(y.iter())
            .all(|(l, r)| (l - r).abs() <= 1e-11 || l.to_bits() == r.to_bits()),
        _ => a == b,
    }
}

fn assert_states_match(legacy: &InvocationState, fast: &InvocationState, ctx: &str) {
    match (legacy, fast) {
        (InvocationState::Completed(l), InvocationState::Completed(f)) => {
            assert_eq!(l.len(), f.len(), "{ctx}: 输出数量不一致");
            for (k, lv) in l {
                let fv = f
                    .get(k)
                    .unwrap_or_else(|| panic!("{ctx}: 缺少输出端口 {k:?}"));
                assert!(
                    values_equiv(lv, fv),
                    "{ctx}: 输出端口 {k:?} 不一致: legacy={lv:?}, fast={fv:?}"
                );
            }
        }
        (InvocationState::Faulted(_), InvocationState::Faulted(_)) => {}
        (InvocationState::Cancelled, InvocationState::Cancelled) => {}
        (l, f) => panic!("{ctx}: 状态不一致: legacy={l:?}, fast={f:?}"),
    }
}

fn assert_hosts_match(legacy: &FullDiffHost, fast: &FullDiffHost, ctx: &str) {
    assert_eq!(legacy.vars, fast.vars, "{ctx}: 实例变量结果不一致");
    assert_eq!(
        legacy.command_log, fast.command_log,
        "{ctx}: HostCommand 轨迹不一致"
    );
    assert_eq!(
        legacy.event_log, fast.event_log,
        "{ctx}: EmitEvent 轨迹不一致"
    );
    assert_eq!(
        legacy.sub_log, fast.sub_log,
        "{ctx}: SubscribePublicSignal 轨迹不一致"
    );
    assert_eq!(
        legacy.messages, fast.messages,
        "{ctx}: RuntimeMessage 轨迹不一致"
    );
}

/// 驱动 VM 执行至结束，自动推进所有 Delay 挂起并记录精确延时序列。
fn drive_with_delays(
    mut vm: ProgramInvocation,
    host: &mut FullDiffHost,
    slice: u32,
) -> (InvocationState, Vec<Duration>) {
    let mut delays = Vec::new();
    for _ in 0..200_000 {
        let res = vm.step(host, slice);
        match res.state {
            InvocationState::Yielded | InvocationState::Ready => continue,
            InvocationState::Suspended(Suspension::Delay(d)) => {
                delays.push(d);
                vm.resume(ResumePayload::DelayElapsed).unwrap();
            }
            other => return (other, delays),
        }
    }
    panic!("VM 未在 200_000 轮内结束 (slice={slice})");
}

fn assert_full_diff(
    prepared: &Arc<PreparedProgram>,
    entry: EntryKey,
    args: NamedValues,
    limits: ExecutionLimits,
    init_host: &FullDiffHost,
    slices: &[u32],
    ctx: &str,
) -> (InvocationState, FullDiffHost, Vec<Duration>) {
    assert!(
        prepared.bytecode().is_some(),
        "{ctx}: 预期程序应编译为字节码 VM"
    );
    let mut last = None;
    for &slice in slices {
        let scope = fixed_scope();
        let mut l_host = init_host.clone();
        let mut f_host = init_host.clone();
        let l_vm = ProgramInvocation::new_prepared_legacy(
            prepared.clone(),
            entry,
            scope,
            args.clone(),
            limits,
        )
        .unwrap();
        let f_vm =
            ProgramInvocation::new_prepared(prepared.clone(), entry, scope, args.clone(), limits)
                .unwrap();
        let (l_st, l_delays) = drive_with_delays(l_vm, &mut l_host, slice);
        let (f_st, f_delays) = drive_with_delays(f_vm, &mut f_host, slice);
        let label = format!("{ctx} [slice={slice}]");
        assert_states_match(&l_st, &f_st, &label);
        assert_eq!(l_delays, f_delays, "{label}: Delay 序列不一致");
        assert_hosts_match(&l_host, &f_host, &label);
        last = Some((f_st, f_host, f_delays));
    }
    last.unwrap()
}

// ============================================================================
// 1. Timeline 60Hz 完整对拍（PlayFromStart + Reverse + SetNewTime + 并发 Delay）
// ============================================================================

#[test]
fn full_diff_timeline_60hz_play_reverse_set_time_and_concurrent_delay() {
    let mut ids = SequenceIdGenerator::new(720_000);
    let mut program = CompiledProgram::new(fixed_owner());
    let gid: GraphId = ids.generate();
    let export = ids.generate();
    let out_port: PortId = ids.generate();

    let def = Arc::new(TimelineDefinition {
        length: 0.05,
        use_last_keyframe: false,
        auto_play: false,
        looping: false,
        ignore_time_dilation: false,
        tracks: vec![
            TimelineTrack {
                id: "curve".into(),
                name: "Curve".into(),
                kind: TimelineTrackKind::Float {
                    keys: vec![
                        TimelineFloatKey::linear(0.0, 10.0),
                        TimelineFloatKey::linear(0.05, 60.0),
                    ],
                },
            },
            TimelineTrack {
                id: "ev_start".into(),
                name: "Start".into(),
                kind: TimelineTrackKind::Event {
                    keys: vec![TimelineEventKey { time: 0.0 }],
                },
            },
            TimelineTrack {
                id: "ev_end".into(),
                name: "End".into(),
                kind: TimelineTrackKind::Event {
                    keys: vec![TimelineEventKey { time: 0.05 }],
                },
            },
        ],
    });

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "seq",
        NodeKind::FlowControl(FlowControl::Sequence {
            outputs: vec!["out_0".into(), "out_1".into()],
        }),
    ));
    g.add_node(Node::new("tl", NodeKind::Timeline(def)));
    g.add_node(Node::new(
        "log_upd",
        NodeKind::ConsoleLog {
            prefix: Some("upd:".into()),
        },
    ));
    g.add_node(Node::new(
        "c_ev_s",
        NodeKind::Const {
            value: Value::Str("ev_start".into()),
        },
    ));
    g.add_node(Node::new("log_ev_s", NodeKind::ConsoleLog { prefix: None }));
    g.add_node(Node::new(
        "c_ev_e",
        NodeKind::Const {
            value: Value::Str("ev_end".into()),
        },
    ));
    g.add_node(Node::new("log_ev_e", NodeKind::ConsoleLog { prefix: None }));
    g.add_node(Node::new(
        "c_fin",
        NodeKind::Const {
            value: Value::Str("finished".into()),
        },
    ));
    g.add_node(Node::new("log_fin", NodeKind::ConsoleLog { prefix: None }));
    // 第二支路：并发延迟 0.02s 后打印 side
    g.add_node(Node::new(
        "d_val",
        NodeKind::Const {
            value: Value::Float(0.02),
        },
    ));
    g.add_node(Node::new("delay", NodeKind::Delay));
    g.add_node(Node::new(
        "c_side",
        NodeKind::Const {
            value: Value::Str("side_delay".into()),
        },
    ));
    g.add_node(Node::new("log_side", NodeKind::ConsoleLog { prefix: None }));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Float)]),
        },
    ));

    g.connect("tl", "curve", "log_upd", "in").unwrap();
    g.connect("c_ev_s", "out", "log_ev_s", "in").unwrap();
    g.connect("c_ev_e", "out", "log_ev_e", "in").unwrap();
    g.connect("c_fin", "out", "log_fin", "in").unwrap();
    g.connect("d_val", "out", "delay", "duration").unwrap();
    g.connect("c_side", "out", "log_side", "in").unwrap();
    g.connect("tl", "curve", "ret", &out_port.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "seq").unwrap();
    g.connect_execution_pin("seq", "out_0", "tl", "play_from_start")
        .unwrap();
    g.connect_execution("seq", "out_1", "delay").unwrap();
    g.connect_execution("tl", "update", "log_upd").unwrap();
    g.connect_execution("tl", "ev_start", "log_ev_s").unwrap();
    g.connect_execution("tl", "ev_end", "log_ev_e").unwrap();
    g.connect_execution("tl", "finished", "log_fin").unwrap();
    g.connect_execution("log_fin", "then", "ret").unwrap();
    g.connect_execution("delay", "completed", "log_side")
        .unwrap();

    let entry = EntryKey::Task(export);
    program.graphs.insert(gid, Arc::new(g));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: out_port,
                name: "final_curve".into(),
                ty: ValueType::Float,
            }],
        },
    );

    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();
    let (st, host, delays) = assert_full_diff(
        &prepared,
        entry,
        BTreeMap::new(),
        ExecutionLimits::default(),
        &FullDiffHost::default(),
        &[1, 2, 5, 1000],
        "timeline_60hz_concurrent_delay",
    );
    assert!(matches!(st, InvocationState::Completed(_)));
    assert!(!delays.is_empty());
    assert!(host.messages.iter().any(|(_, t, ..)| t == "ev_start"));
    assert!(host.messages.iter().any(|(_, t, ..)| t == "ev_end"));
    assert!(host.messages.iter().any(|(_, t, ..)| t == "side_delay"));
    assert!(host.messages.iter().any(|(_, t, ..)| t == "finished"));
}

// ============================================================================
// 2. HostQuery/Command/Task + Emit/WaitEvent + CallTask + PrintString + Epoch 回滚对拍
// ============================================================================

#[test]
fn full_diff_host_ops_events_call_task_print_string_and_epoch_rollback() {
    let mut ids = SequenceIdGenerator::new(730_000);
    let mut program = CompiledProgram::new(fixed_owner());

    let query_spec = HostOperationSpec {
        operation: HostOperation::UiGetValue,
        version: 1,
        kind: HostOperationKind::Query,
        inputs: vec![HostParameter {
            name: "add".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
        outputs: vec![HostParameter {
            name: "out".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
    };
    let cmd_spec = HostOperationSpec {
        operation: HostOperation::UiSetText,
        version: 1,
        kind: HostOperationKind::Command,
        inputs: vec![HostParameter {
            name: "value".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
        outputs: vec![HostParameter {
            name: "out".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
    };
    let task_spec = HostOperationSpec {
        operation: HostOperation::UiCreate,
        version: 1,
        kind: HostOperationKind::Task,
        inputs: vec![HostParameter {
            name: "value".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
        outputs: vec![HostParameter {
            name: "out".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
    };
    program
        .required_specs
        .extend([query_spec.clone(), cmd_spec.clone(), task_spec.clone()]);

    let ev_id: EventId = ids.generate();
    let ev_port: PortId = ids.generate();
    program.event_schemas.insert(
        ev_id,
        vec![EntryPort {
            id: ev_port,
            name: "payload".into(),
            ty: ValueType::Int,
        }],
    );

    // 可挂起子任务：HostTask -> Return(out + 100)
    let child_gid: GraphId = ids.generate();
    let child_export = ids.generate();
    let cin_port: PortId = ids.generate();
    let cout_port: PortId = ids.generate();
    let mut cg = Graph::new();
    cg.add_node(Node::new("begin", NodeKind::BeginPlay));
    cg.add_node(Node::new(
        "cin",
        NodeKind::Input {
            name: cin_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    cg.add_node(Node::new(
        "htask",
        NodeKind::HostTask {
            operation: HostOperation::UiCreate,
            inputs: BTreeMap::from([("value".into(), ValueType::Int)]),
            outputs: BTreeMap::from([("out".into(), ValueType::Int)]),
        },
    ));
    cg.add_node(Node::new(
        "c100",
        NodeKind::Const {
            value: Value::Int(100),
        },
    ));
    cg.add_node(Node::new("add", NodeKind::Add));
    cg.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(cout_port.to_string(), ValueType::Int)]),
        },
    ));
    cg.connect("cin", "out", "htask", "value").unwrap();
    cg.connect("htask", "out", "add", "lhs").unwrap();
    cg.connect("c100", "out", "add", "rhs").unwrap();
    cg.connect("add", "sum", "ret", &cout_port.to_string())
        .unwrap();
    cg.connect_execution("begin", "then", "htask").unwrap();
    cg.connect_execution("htask", "completed", "ret").unwrap();

    let child_key = EntryKey::Task(child_export);
    program.graphs.insert(child_gid, Arc::new(cg));
    program.entries.insert(
        child_key,
        CompiledEntry {
            graph: child_gid,
            node: "begin".into(),
            inputs: vec![EntryPort {
                id: cin_port,
                name: "x".into(),
                ty: ValueType::Int,
            }],
            outputs: vec![EntryPort {
                id: cout_port,
                name: "y".into(),
                ty: ValueType::Int,
            }],
        },
    );

    // 主任务：HostQuery -> HostCommand -> EmitEvent -> PrintString -> CallTask -> WaitEvent -> Return
    let root_gid: GraphId = ids.generate();
    let root_export = ids.generate();
    let out_port: PortId = ids.generate();
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "c5",
        NodeKind::Const {
            value: Value::Int(5),
        },
    ));
    g.add_node(Node::new(
        "q",
        NodeKind::HostQuery {
            operation: HostOperation::UiGetValue,
            inputs: BTreeMap::from([("add".into(), ValueType::Int)]),
            outputs: BTreeMap::from([("out".into(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new(
        "cmd",
        NodeKind::HostCommand {
            operation: HostOperation::UiSetText,
            inputs: BTreeMap::from([("value".into(), ValueType::Int)]),
            outputs: BTreeMap::from([("out".into(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new(
        "emit",
        NodeKind::EmitEvent {
            event: ev_id,
            inputs: BTreeMap::from([(ev_port.to_string(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new("ps", NodeKind::PrintString));
    g.add_node(Node::new(
        "ps_scr",
        NodeKind::Const {
            value: Value::Bool(true),
        },
    ));
    g.add_node(Node::new(
        "ps_log",
        NodeKind::Const {
            value: Value::Bool(true),
        },
    ));
    g.add_node(Node::new(
        "ps_col",
        NodeKind::Const {
            value: Value::Color([1.0, 0.5, 0.25, 1.0]),
        },
    ));
    g.add_node(Node::new(
        "ps_dur",
        NodeKind::Const {
            value: Value::Float(1.5),
        },
    ));
    g.add_node(Node::new(
        "ps_key",
        NodeKind::Const {
            value: Value::Name("hud".into()),
        },
    ));
    g.add_node(Node::new(
        "call_t",
        NodeKind::CallTask {
            export: child_export,
            inputs: BTreeMap::from([(cin_port.to_string(), ValueType::Int)]),
            outputs: BTreeMap::from([(cout_port.to_string(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new(
        "wait",
        NodeKind::WaitEvent {
            event: ev_id,
            outputs: BTreeMap::from([(ev_port.to_string(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new("sum", NodeKind::Add));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));

    g.connect("c5", "out", "q", "add").unwrap();
    g.connect("q", "out", "cmd", "value").unwrap();
    g.connect("cmd", "out", "emit", &ev_port.to_string())
        .unwrap();
    g.connect("cmd", "out", "ps", "in").unwrap();
    g.connect("ps_scr", "out", "ps", "print_to_screen").unwrap();
    g.connect("ps_log", "out", "ps", "print_to_log").unwrap();
    g.connect("ps_col", "out", "ps", "text_color").unwrap();
    g.connect("ps_dur", "out", "ps", "duration").unwrap();
    g.connect("ps_key", "out", "ps", "key").unwrap();
    g.connect("cmd", "out", "call_t", &cin_port.to_string())
        .unwrap();
    g.connect("call_t", &cout_port.to_string(), "sum", "lhs")
        .unwrap();
    g.connect("wait", &ev_port.to_string(), "sum", "rhs")
        .unwrap();
    g.connect("sum", "sum", "ret", &out_port.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "cmd").unwrap();
    g.connect_execution("cmd", "then", "emit").unwrap();
    g.connect_execution("emit", "then", "ps").unwrap();
    g.connect_execution("ps", "then", "call_t").unwrap();
    g.connect_execution("call_t", "completed", "wait").unwrap();
    g.connect_execution("wait", "completed", "ret").unwrap();

    let entry = EntryKey::Task(root_export);
    program.graphs.insert(root_gid, Arc::new(g));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: root_gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: out_port,
                name: "out".into(),
                ty: ValueType::Int,
            }],
        },
    );
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();

    let init_host = FullDiffHost {
        specs: vec![query_spec, cmd_spec, task_spec],
        epoch: 3,
        ..Default::default()
    };

    for slice in [1u32, 2, 5, 1000] {
        let scope = fixed_scope();
        let mut l_host = init_host.clone();
        let mut f_host = init_host.clone();
        let mut l_vm = ProgramInvocation::new_prepared_legacy(
            prepared.clone(),
            entry,
            scope,
            BTreeMap::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut f_vm = ProgramInvocation::new_prepared(
            prepared.clone(),
            entry,
            scope,
            BTreeMap::new(),
            ExecutionLimits::default(),
        )
        .unwrap();

        let drive_async =
            |vm: &mut ProgramInvocation, host: &mut FullDiffHost| -> InvocationState {
                for _ in 0..10_000 {
                    let r = vm.step(host, slice);
                    match r.state {
                        InvocationState::Ready | InvocationState::Yielded => continue,
                        InvocationState::Suspended(Suspension::HostTask { ticket }) => {
                            // 先传错误票据，验证两边均报错且保留原挂起态！
                            let wrong_ticket = HostTaskHandle {
                                instance: scope.instance,
                                task: SystemIdGenerator.generate(),
                                generation: 99,
                            };
                            assert!(
                                vm.resume(ResumePayload::HostTask {
                                    ticket: wrong_ticket,
                                    result: Ok(BTreeMap::from([("out".into(), Value::Int(1))])),
                                })
                                .is_err()
                            );
                            vm.resume(ResumePayload::HostTask {
                                ticket,
                                result: Ok(BTreeMap::from([("out".into(), Value::Int(77))])),
                            })
                            .unwrap();
                        }
                        InvocationState::Suspended(Suspension::WaitEvent { event, target }) => {
                            assert_eq!(event, ev_id);
                            // 先传错误事件 ID，验证两边均报错且保留原挂起态！
                            assert!(
                                vm.resume(ResumePayload::Event {
                                    event: SystemIdGenerator.generate(),
                                    target,
                                    values: BTreeMap::new(),
                                })
                                .is_err()
                            );
                            vm.resume(ResumePayload::Event {
                                event,
                                target,
                                values: BTreeMap::from([(ev_port, Value::Int(23))]),
                            })
                            .unwrap();
                        }
                        other => return other,
                    }
                }
                panic!("async drive did not finish");
            };

        let l_st = drive_async(&mut l_vm, &mut l_host);
        let f_st = drive_async(&mut f_vm, &mut f_host);
        let label = format!("host_events_calltask_print [slice={slice}]");
        assert_states_match(&l_st, &f_st, &label);
        assert_hosts_match(&l_host, &f_host, &label);
        // 77 + 100 + 23 = 200
        assert_eq!(
            f_st,
            InvocationState::Completed(BTreeMap::from([(out_port, Value::Int(200))]))
        );
    }

    // 额外测试跨切片 host.state_epoch 变更回滚（slice=1）：
    // 第一次 HostQuery 返回 epoch=3 -> 30，随后 epoch 增至 4，下切片必须回滚重算读到 epoch=4 -> 40！
    {
        let mut ep_prog = CompiledProgram::new(fixed_owner());
        let q_spec = init_host.specs[0].clone();
        ep_prog.required_specs.push(q_spec.clone());
        let egid: GraphId = ids.generate();
        let eexp = ids.generate();
        let eout: PortId = ids.generate();
        let mut eg = Graph::new();
        eg.add_node(Node::new("begin", NodeKind::BeginPlay));
        eg.add_node(Node::new(
            "c0",
            NodeKind::Const {
                value: Value::Int(0),
            },
        ));
        eg.add_node(Node::new(
            "q",
            NodeKind::HostQuery {
                operation: HostOperation::UiGetValue,
                inputs: BTreeMap::from([("add".into(), ValueType::Int)]),
                outputs: BTreeMap::from([("out".into(), ValueType::Int)]),
            },
        ));
        eg.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(eout.to_string(), ValueType::Int)]),
            },
        ));
        eg.connect("c0", "out", "q", "add").unwrap();
        eg.connect("q", "out", "ret", &eout.to_string()).unwrap();
        eg.connect_execution("begin", "then", "ret").unwrap();
        let ekey = EntryKey::Function(eexp);
        ep_prog.graphs.insert(egid, Arc::new(eg));
        ep_prog.entries.insert(
            ekey,
            CompiledEntry {
                graph: egid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: eout,
                    name: "out".into(),
                    ty: ValueType::Int,
                }],
            },
        );
        let ep_prep = PreparedProgram::prepare(Arc::new(ep_prog)).unwrap();
        let ep_host = FullDiffHost {
            specs: vec![q_spec],
            epoch: 3,
            bump_epoch_after_query: Some(1),
            ..Default::default()
        };
        let (st, _, _) = assert_full_diff(
            &ep_prep,
            ekey,
            BTreeMap::new(),
            ExecutionLimits::default(),
            &ep_host,
            &[1],
            "cross_slice_epoch_rollback",
        );
        assert_eq!(
            st,
            InvocationState::Completed(BTreeMap::from([(eout, Value::Int(40))]))
        );
    }
}

// ============================================================================
// 3. Public Interface + Synchronous / PublicSynchronous 边界对拍
// ============================================================================

#[test]
fn full_diff_public_interface_and_synchronous_boundaries() {
    let mut ids = SequenceIdGenerator::new(740_000);
    let mut program = CompiledProgram::new(fixed_owner());
    let import_prop: ImportId = ids.generate();
    let import_sig: ImportId = ids.generate();
    let import_call: ImportId = ids.generate();
    let ev_id: EventId = ids.generate();
    let call_in_port: PortId = ids.generate();
    let call_out_port: PortId = ids.generate();
    let out_port: PortId = ids.generate();

    program.event_schemas.insert(ev_id, vec![]);
    let gid: GraphId = ids.generate();
    let export = ids.generate();

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new("self_n", NodeKind::SelfValue));
    let prop_port: PortId = ids.generate();
    let owner = fixed_owner();
    let resource = crate::FrozenResourceRef {
        project: owner.project,
        resource: owner.resource,
        kind: crate::ResourceKind::Scene,
        version: crate::ResourceVersion::Published {
            revision: ids.next_raw(),
        },
    };
    let make_import = |ids: &mut SequenceIdGenerator,
                       kind: blueprint_definition::InterfaceKind,
                       inputs: Vec<blueprint_definition::PortDeclaration>,
                       outputs: Vec<blueprint_definition::PortDeclaration>| {
        crate::CompiledInterfaceImport {
            resource,
            signature: blueprint_definition::PublicInterfaceSignature {
                declaration_source: None,
                required_types: vec![],
                required_import_types: vec![],
                required_library_types: vec![],
                qualified: blueprint_definition::QualifiedInterface {
                    project: owner.project,
                    owner_asset: owner.resource,
                    definition: owner.definition,
                    export: ids.generate(),
                },
                kind,
                inputs,
                outputs,
            },
        }
    };
    program.imports.insert(
        import_prop,
        make_import(
            &mut ids,
            blueprint_definition::InterfaceKind::Property,
            vec![],
            vec![blueprint_definition::PortDeclaration {
                id: prop_port,
                name: "val".into(),
                data_type: blueprint_definition::PinType::Integer,
            }],
        ),
    );
    program.imports.insert(
        import_sig,
        make_import(
            &mut ids,
            blueprint_definition::InterfaceKind::Event,
            vec![],
            vec![],
        ),
    );
    program.imports.insert(
        import_call,
        make_import(
            &mut ids,
            blueprint_definition::InterfaceKind::Task,
            vec![blueprint_definition::PortDeclaration {
                id: call_in_port,
                name: "in".into(),
                data_type: blueprint_definition::PinType::Integer,
            }],
            vec![blueprint_definition::PortDeclaration {
                id: call_out_port,
                name: "out".into(),
                data_type: blueprint_definition::PinType::Integer,
            }],
        ),
    );

    g.add_node(Node::new(
        "gprop",
        NodeKind::GetPublicProperty {
            import: import_prop,
            port: prop_port,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "sub",
        NodeKind::SubscribePublicSignal {
            import: import_sig,
            event: ev_id,
        },
    ));
    g.add_node(Node::new(
        "pcall",
        NodeKind::PublicCall {
            import: import_call,
            inputs: BTreeMap::from([
                ("target".into(), ValueType::Handle),
                (call_in_port.to_string(), ValueType::Int),
            ]),
            outputs: BTreeMap::from([(call_out_port.to_string(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));

    g.connect("self_n", "out", "gprop", "target").unwrap();
    g.connect("self_n", "out", "sub", "target").unwrap();
    g.connect("self_n", "out", "pcall", "target").unwrap();
    g.connect(
        "gprop",
        &prop_port.to_string(),
        "pcall",
        &call_in_port.to_string(),
    )
    .unwrap();
    g.connect("gprop", &prop_port.to_string(), "add", "lhs")
        .unwrap();
    g.connect("pcall", &call_out_port.to_string(), "add", "rhs")
        .unwrap();
    g.connect("add", "sum", "ret", &out_port.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "sub").unwrap();
    g.connect_execution("sub", "then", "pcall").unwrap();
    g.connect_execution("pcall", "completed", "ret").unwrap();

    let entry = EntryKey::Task(export);
    program.graphs.insert(gid, Arc::new(g));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: out_port,
                name: "out".into(),
                ty: ValueType::Int,
            }],
        },
    );
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();

    for sync_call in [false, true] {
        let mut init_host = FullDiffHost {
            public_call_sync: sync_call,
            ..Default::default()
        };
        init_host.public_props.insert(import_prop, Value::Int(12));
        for slice in [1u32, 4, 1000] {
            let scope = fixed_scope();
            let mut l_host = init_host.clone();
            let mut f_host = init_host.clone();
            let mut l_vm = ProgramInvocation::new_prepared_legacy(
                prepared.clone(),
                entry,
                scope,
                BTreeMap::new(),
                ExecutionLimits::default(),
            )
            .unwrap();
            let mut f_vm = ProgramInvocation::new_prepared(
                prepared.clone(),
                entry,
                scope,
                BTreeMap::new(),
                ExecutionLimits::default(),
            )
            .unwrap();

            let run_pub = |vm: &mut ProgramInvocation, host: &mut FullDiffHost| {
                for _ in 0..10_000 {
                    let r = vm.step(host, slice);
                    match r.state {
                        InvocationState::Ready | InvocationState::Yielded => continue,
                        InvocationState::Suspended(Suspension::HostTask { ticket }) => {
                            vm.resume(ResumePayload::HostTask {
                                ticket,
                                result: Ok(BTreeMap::from([(
                                    call_out_port.to_string(),
                                    Value::Int(30),
                                )])),
                            })
                            .unwrap();
                        }
                        other => return other,
                    }
                }
                panic!("public call did not finish");
            };
            let l_st = run_pub(&mut l_vm, &mut l_host);
            let f_st = run_pub(&mut f_vm, &mut f_host);
            let label = format!("public_interface sync={sync_call} slice={slice}");
            assert_states_match(&l_st, &f_st, &label);
            assert_hosts_match(&l_host, &f_host, &label);
            assert_eq!(
                f_st,
                InvocationState::Completed(BTreeMap::from([(out_port, Value::Int(42))]))
            );
        }
    }

    // 同步模式前置拦截对拍：synchronous 模式下 Delay 必须在求值上游 HostQuery 前就拒绝！
    {
        let mut sync_prog = CompiledProgram::new(fixed_owner());
        let q_spec = HostOperationSpec {
            operation: HostOperation::UiGetValue,
            version: 1,
            kind: HostOperationKind::Query,
            inputs: vec![],
            outputs: vec![HostParameter {
                name: "out".into(),
                ty: ValueType::Int,
                object_kind: None,
            }],
        };
        sync_prog.required_specs.push(q_spec.clone());
        let sgid: GraphId = ids.generate();
        let sexp = ids.generate();
        let mut sg = Graph::new();
        sg.add_node(Node::new("begin", NodeKind::BeginPlay));
        sg.add_node(Node::new(
            "q",
            NodeKind::HostQuery {
                operation: HostOperation::UiGetValue,
                inputs: Default::default(),
                outputs: BTreeMap::from([("out".into(), ValueType::Int)]),
            },
        ));
        sg.add_node(Node::new("delay", NodeKind::Delay));
        sg.connect("q", "out", "delay", "duration").unwrap();
        sg.connect_execution("begin", "then", "delay").unwrap();
        let skey = EntryKey::Task(sexp);
        sync_prog.graphs.insert(sgid, Arc::new(sg));
        sync_prog.entries.insert(
            skey,
            CompiledEntry {
                graph: sgid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        let sprep = PreparedProgram::prepare(Arc::new(sync_prog)).unwrap();
        let mut f_host = FullDiffHost {
            specs: vec![q_spec],
            ..Default::default()
        };
        let mut f_vm = ProgramInvocation::new_synchronous_prepared(
            sprep,
            skey,
            fixed_scope(),
            BTreeMap::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let r = f_vm.step(&mut f_host, 100);
        assert!(matches!(r.state, InvocationState::Faulted(_)));
        assert_eq!(
            f_host.query_count, 0,
            "synchronous 模式必须在求值上游 HostQuery 前拦截异步 Delay"
        );
    }
}

// ============================================================================
// 4. 未执行 Effect 输出禁读、纯函数分支限制、Binding/Self/Owner、Enum 与数组越界对拍
// ============================================================================

#[test]
fn full_diff_purity_unexecuted_effect_read_bindings_and_enum_bounds() {
    let mut ids = SequenceIdGenerator::new(750_000);
    let owner = fixed_owner();
    let def_source = crate::DefinitionSourceKey {
        resource: crate::FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: crate::ResourceKind::Scene,
            version: crate::ResourceVersion::Published {
                revision: ids.next_raw(),
            },
        },
        definition: owner.definition,
    };
    let enum_ty = TypeKey {
        source: TypeSource::Definition(def_source),
        id: ids.generate(),
    };
    let var_a: VariantId = ids.generate();
    let var_b: VariantId = ids.generate();
    let arr_ty = TypeKey {
        source: TypeSource::Definition(def_source),
        id: ids.generate(),
    };
    let binding_id: BindingId = ids.generate();

    // (a) 未执行 Effect 输出禁读：Branch 走 false 分支跳过 set_local，随后 Return 读取 set_local.out -> 双引擎均报错
    {
        let mut p = CompiledProgram::new(owner);
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let out_p: PortId = ids.generate();
        let loc_id: LocalVariableId = ids.generate();
        p.locals.insert(
            gid,
            BTreeMap::from([(
                loc_id,
                CompiledLocalVariable {
                    id: loc_id,
                    name: "v".into(),
                    data_type: ValueType::Int,
                    default: Value::Int(0),
                },
            )]),
        );
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "cond",
            NodeKind::Const {
                value: Value::Bool(false),
            },
        ));
        g.add_node(Node::new("br", NodeKind::Branch));
        g.add_node(Node::new(
            "c9",
            NodeKind::Const {
                value: Value::Int(9),
            },
        ));
        g.add_node(Node::new(
            "set",
            NodeKind::SetLocal {
                variable: loc_id,
                ty: ValueType::Int,
            },
        ));
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_p.to_string(), ValueType::Int)]),
            },
        ));
        g.connect("cond", "out", "br", "condition").unwrap();
        g.connect("c9", "out", "set", "value").unwrap();
        g.connect("set", "out", "ret", &out_p.to_string()).unwrap();
        g.connect_execution("begin", "then", "br").unwrap();
        g.connect_execution("br", "true", "set").unwrap();
        g.connect_execution("set", "then", "ret").unwrap();
        g.connect_execution("br", "false", "ret").unwrap();

        let entry = EntryKey::Function(exp);
        p.graphs.insert(gid, Arc::new(g));
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_p,
                    name: "out".into(),
                    ty: ValueType::Int,
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        let (st, _, _) = assert_full_diff(
            &prep,
            entry,
            BTreeMap::new(),
            ExecutionLimits::default(),
            &FullDiffHost::default(),
            &[1, 100],
            "unexecuted_effect_output_read",
        );
        assert!(matches!(st, InvocationState::Faulted(_)));
    }

    // (b) 同步 Function 入口中死分支含 Delay（不触发 -> 成功）vs 活分支含 Delay（触发 -> 双引擎均报错）
    for take_suspend in [false, true] {
        let mut p = CompiledProgram::new(owner);
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let out_p: PortId = ids.generate();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "cond",
            NodeKind::Const {
                value: Value::Bool(take_suspend),
            },
        ));
        g.add_node(Node::new("br", NodeKind::Branch));
        g.add_node(Node::new(
            "d_dur",
            NodeKind::Const {
                value: Value::Float(0.1),
            },
        ));
        g.add_node(Node::new("delay", NodeKind::Delay));
        g.add_node(Node::new(
            "c7",
            NodeKind::Const {
                value: Value::Int(7),
            },
        ));
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_p.to_string(), ValueType::Int)]),
            },
        ));
        g.connect("cond", "out", "br", "condition").unwrap();
        g.connect("d_dur", "out", "delay", "duration").unwrap();
        g.connect("c7", "out", "ret", &out_p.to_string()).unwrap();
        g.connect_execution("begin", "then", "br").unwrap();
        g.connect_execution("br", "true", "delay").unwrap();
        g.connect_execution("delay", "completed", "ret").unwrap();
        g.connect_execution("br", "false", "ret").unwrap();

        let entry = EntryKey::Function(exp);
        p.graphs.insert(gid, Arc::new(g));
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_p,
                    name: "out".into(),
                    ty: ValueType::Int,
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        let (st, _, _) = assert_full_diff(
            &prep,
            entry,
            BTreeMap::new(),
            ExecutionLimits::default(),
            &FullDiffHost::default(),
            &[1, 100],
            &format!("function_branch_delay_{take_suspend}"),
        );
        if take_suspend {
            assert!(matches!(st, InvocationState::Faulted(_)));
        } else {
            assert_eq!(
                st,
                InvocationState::Completed(BTreeMap::from([(out_p, Value::Int(7))]))
            );
        }
    }

    // (c) SelfValue / OwnerValue / GetBinding + EnumConst / EnumIs + 数组越界故障对拍
    for oob in [false, true] {
        let mut p = CompiledProgram::new(owner);
        p.definition_source = Some(def_source);
        p.types.insert(
            enum_ty.clone(),
            CompiledTypeDeclaration::Enum {
                variants: BTreeMap::from([(var_a, "Alpha".into()), (var_b, "Beta".into())]),
            },
        );
        p.types.insert(
            arr_ty.clone(),
            CompiledTypeDeclaration::Array {
                element: ValueType::Int,
                max_items: 4,
                element_numeric: None,
            },
        );
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let out_p: PortId = ids.generate();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new("s_val", NodeKind::SelfValue));
        g.add_node(Node::new("o_val", NodeKind::OwnerValue));
        g.add_node(Node::new(
            "bind",
            NodeKind::GetBinding {
                binding: binding_id,
                ty: ValueType::Int,
            },
        ));
        g.add_node(Node::new(
            "ec",
            NodeKind::EnumConst {
                ty: enum_ty.clone(),
                variant: var_a,
            },
        ));
        g.add_node(Node::new(
            "eis",
            NodeKind::EnumIs {
                ty: enum_ty.clone(),
                variant: var_a,
            },
        ));
        g.add_node(Node::new(
            "amake",
            NodeKind::ArrayMake {
                ty: arr_ty.clone(),
                element: ValueType::Int,
                count: 2,
            },
        ));
        g.add_node(Node::new(
            "c100",
            NodeKind::Const {
                value: Value::Int(100),
            },
        ));
        g.add_node(Node::new(
            "idx",
            NodeKind::Const {
                value: Value::Int(if oob { 5 } else { 1 }),
            },
        ));
        g.add_node(Node::new(
            "aget",
            NodeKind::ArrayGet {
                ty: arr_ty.clone(),
                element: ValueType::Int,
            },
        ));
        g.add_node(Node::new("sel", NodeKind::Select));
        g.add_node(Node::new("eq", NodeKind::Equal));
        g.add_node(Node::new("ret_add", NodeKind::Add));
        g.add_node(Node::new(
            "c1",
            NodeKind::Const {
                value: Value::Int(1),
            },
        ));
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_p.to_string(), ValueType::Int)]),
            },
        ));

        g.connect("ec", "out", "eis", "in").unwrap();
        g.connect("bind", "out", "amake", "item0").unwrap();
        g.connect("c100", "out", "amake", "item1").unwrap();
        g.connect("amake", "out", "aget", "array").unwrap();
        g.connect("idx", "out", "aget", "index").unwrap();
        g.connect("s_val", "out", "eq", "lhs").unwrap();
        g.connect("o_val", "out", "eq", "rhs").unwrap();
        g.connect("eis", "out", "sel", "condition").unwrap();
        g.connect("aget", "out", "sel", "true_value").unwrap();
        g.connect("c1", "out", "sel", "false_value").unwrap();
        g.connect("sel", "out", "ret_add", "lhs").unwrap();
        g.connect("bind", "out", "ret_add", "rhs").unwrap();
        g.connect("ret_add", "sum", "ret", &out_p.to_string())
            .unwrap();
        g.connect_execution("begin", "then", "ret").unwrap();

        let entry = EntryKey::Function(exp);
        p.graphs.insert(gid, Arc::new(g));
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_p,
                    name: "out".into(),
                    ty: ValueType::Int,
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        let mut h = FullDiffHost::default();
        h.bindings.insert(binding_id, Value::Int(25));
        let (st, _, _) = assert_full_diff(
            &prep,
            entry,
            BTreeMap::new(),
            ExecutionLimits::default(),
            &h,
            &[1, 100],
            &format!("binding_enum_array_oob_{oob}"),
        );
        if oob {
            assert!(matches!(st, InvocationState::Faulted(_)));
        } else {
            assert_eq!(
                st,
                InvocationState::Completed(BTreeMap::from([(out_p, Value::Int(125))]))
            );
        }
    }
}

// ============================================================================
// 5. 外部函数库 LibraryFunction / LibraryTask + CaptureBusiness 对拍
// ============================================================================

fn build_test_library_call(kind: CallableKind, capture: bool) -> Arc<CompiledLibraryCall> {
    let field = |key: &str| CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type: ScalarType::Integer,
        default: None,
        constraints: ScalarConstraints::None,
    };
    let mut ids = SequenceIdGenerator::new(760_000);
    let lib = LibrarySpec {
        types: Default::default(),
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "diff.library".into(),
        namespace: ids.next_raw(),
        version: "1.0.0".into(),
        name: "diff".into(),
        description: String::new(),
        functions: vec![CallableSpec {
            id: "calc".into(),
            version: "1.0.0".into(),
            name: "calc".into(),
            category: "diff".into(),
            description: String::new(),
            effect: CallableEffect::Compute,
            call_kind: kind,
            determinism: CallableDeterminism::InputDeterministic,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            host_context: None,
            inputs: vec![field("input")],
            parameters: vec![],
            outputs: vec![field("first"), field("second")],
            capabilities: vec![],
            errors: vec![CallableErrorSpec {
                code: "diff.library.rejected".into(),
                name: "rejected".into(),
                description: String::new(),
                retryable: false,
            }],
        }],
    };
    let digest = format!("sha256:{}", "b".repeat(64));
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: lib.identity(),
            function_id: "calc".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "diff-1".into(),
            targets: vec![LibraryTarget::Native],
        },
    };
    let mut call = CompiledLibraryCall::new(reference, &lib, &digest, Default::default()).unwrap();
    if capture {
        call = call
            .with_error_mode(LibraryErrorMode::CaptureBusiness)
            .unwrap();
    }
    Arc::new(call)
}

#[test]
fn full_diff_library_function_task_and_capture_business() {
    let mut ids = SequenceIdGenerator::new(761_000);
    // (a) LibraryFunction（纯计算内置函数）：测试 0=正常返回、1=业务错误 Fault、2=协议错误 Fault
    let fn_call = build_test_library_call(CallableKind::Function, false);
    let in_pin = fn_call.inputs().keys().next().unwrap().to_string();
    let first_pin = fn_call
        .outputs()
        .iter()
        .find(|(_, p)| p.key == "first")
        .unwrap()
        .0
        .to_string();
    let second_pin = fn_call
        .outputs()
        .iter()
        .find(|(_, p)| p.key == "second")
        .unwrap()
        .0
        .to_string();
    let code_pin = blueprint_definition::library_error_port_id("code")
        .unwrap()
        .to_string();

    let mut p = CompiledProgram::new(fixed_owner());
    p.required_library_calls.push(fn_call.clone());
    let gid: GraphId = ids.generate();
    let exp = ids.generate();
    let out_p: PortId = ids.generate();
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "c7",
        NodeKind::Const {
            value: Value::Int(7),
        },
    ));
    g.add_node(Node::new(
        "lib",
        NodeKind::LibraryFunction {
            call: fn_call.clone(),
        },
    ));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new(
        "ret_ok",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_p.to_string(), ValueType::Int)]),
        },
    ));

    g.connect("c7", "out", "lib", &in_pin).unwrap();
    g.connect("lib", &first_pin, "add", "lhs").unwrap();
    g.connect("lib", &second_pin, "add", "rhs").unwrap();
    g.connect("add", "sum", "ret_ok", &out_p.to_string())
        .unwrap();
    g.connect_execution("begin", "then", "ret_ok").unwrap();

    let entry = EntryKey::Task(exp);
    p.graphs.insert(gid, Arc::new(g));
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: out_p,
                name: "out".into(),
                ty: ValueType::Int,
            }],
        },
    );
    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();

    for mode in [0u8, 1, 2] {
        let host = FullDiffHost {
            library_mode: mode,
            ..Default::default()
        };
        let (st, _, _) = assert_full_diff(
            &prep,
            entry,
            BTreeMap::new(),
            ExecutionLimits::default(),
            &host,
            &[1, 3, 100],
            &format!("library_fn_mode_{mode}"),
        );
        match mode {
            // (7 + 10) + (7 * 3) = 17 + 21 = 38
            0 => assert_eq!(
                st,
                InvocationState::Completed(BTreeMap::from([(out_p, Value::Int(38))]))
            ),
            _ => assert!(matches!(st, InvocationState::Faulted(_))),
        }
    }

    // (b) LibraryTask + CaptureBusiness：挂起后分别测试正常恢复与业务错误恢复
    let task_call = build_test_library_call(CallableKind::Task, true);
    let t_in_pin = task_call.inputs().keys().next().unwrap().to_string();
    let t_first_pin = task_call
        .outputs()
        .iter()
        .find(|(_, p)| p.key == "first")
        .unwrap()
        .0
        .to_string();
    let t_second_pin = task_call
        .outputs()
        .iter()
        .find(|(_, p)| p.key == "second")
        .unwrap()
        .0
        .to_string();
    let mut tp = CompiledProgram::new(fixed_owner());
    tp.required_library_calls.push(task_call.clone());
    let tgid: GraphId = ids.generate();
    let texp = ids.generate();
    let tout: PortId = ids.generate();
    let mut tg = Graph::new();
    tg.add_node(Node::new("begin", NodeKind::BeginPlay));
    tg.add_node(Node::new(
        "c3",
        NodeKind::Const {
            value: Value::Int(3),
        },
    ));
    tg.add_node(Node::new(
        "lt",
        NodeKind::LibraryTask {
            call: task_call.clone(),
        },
    ));
    tg.add_node(Node::new("add", NodeKind::Add));
    tg.add_node(Node::new(
        "ret_ok",
        NodeKind::Return {
            outputs: BTreeMap::from([(tout.to_string(), ValueType::Int)]),
        },
    ));
    tg.add_node(Node::new("log_err", NodeKind::ConsoleLog { prefix: None }));
    tg.add_node(Node::new(
        "c_err",
        NodeKind::Const {
            value: Value::Int(-55),
        },
    ));
    tg.add_node(Node::new(
        "ret_err",
        NodeKind::Return {
            outputs: BTreeMap::from([(tout.to_string(), ValueType::Int)]),
        },
    ));
    tg.connect("c3", "out", "lt", &t_in_pin).unwrap();
    tg.connect("lt", &t_first_pin, "add", "lhs").unwrap();
    tg.connect("lt", &t_second_pin, "add", "rhs").unwrap();
    tg.connect("add", "sum", "ret_ok", &tout.to_string())
        .unwrap();
    tg.connect("lt", &code_pin, "log_err", "in").unwrap();
    tg.connect("c_err", "out", "ret_err", &tout.to_string())
        .unwrap();
    tg.connect_execution("begin", "then", "lt").unwrap();
    tg.connect_execution("lt", "completed", "ret_ok").unwrap();
    tg.connect_execution("lt", "failed", "log_err").unwrap();
    tg.connect_execution("log_err", "then", "ret_err").unwrap();

    let tentry = EntryKey::Task(texp);
    tp.graphs.insert(tgid, Arc::new(tg));
    tp.entries.insert(
        tentry,
        CompiledEntry {
            graph: tgid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: tout,
                name: "out".into(),
                ty: ValueType::Int,
            }],
        },
    );
    let tprep = PreparedProgram::prepare(Arc::new(tp)).unwrap();

    for resume_business_err in [false, true] {
        for slice in [1u32, 4, 100] {
            let scope = fixed_scope();
            let mut l_host = FullDiffHost::default();
            let mut f_host = FullDiffHost::default();
            let mut l_vm = ProgramInvocation::new_prepared_legacy(
                tprep.clone(),
                tentry,
                scope,
                BTreeMap::new(),
                ExecutionLimits::default(),
            )
            .unwrap();
            let mut f_vm = ProgramInvocation::new_prepared(
                tprep.clone(),
                tentry,
                scope,
                BTreeMap::new(),
                ExecutionLimits::default(),
            )
            .unwrap();

            let run_lt = |vm: &mut ProgramInvocation, host: &mut FullDiffHost| {
                for _ in 0..10_000 {
                    let r = vm.step(host, slice);
                    match r.state {
                        InvocationState::Ready | InvocationState::Yielded => continue,
                        InvocationState::Suspended(Suspension::HostTask { ticket }) => {
                            let result = if resume_business_err {
                                Err(LibraryCallError::new(
                                    LibraryCallErrorKind::Business,
                                    "diff.library.rejected",
                                    "async rejected",
                                ))
                            } else {
                                Ok(BTreeMap::from([
                                    (t_first_pin.clone(), Value::Int(11)),
                                    (t_second_pin.clone(), Value::Int(22)),
                                ]))
                            };
                            vm.resume(ResumePayload::LibraryTask { ticket, result })
                                .unwrap();
                        }
                        other => return other,
                    }
                }
                panic!("library task did not finish");
            };

            let l_st = run_lt(&mut l_vm, &mut l_host);
            let f_st = run_lt(&mut f_vm, &mut f_host);
            let label = format!("library_task err={resume_business_err} slice={slice}");
            assert_states_match(&l_st, &f_st, &label);
            assert_hosts_match(&l_host, &f_host, &label);
            let expected = if resume_business_err { -55 } else { 33 };
            assert_eq!(
                f_st,
                InvocationState::Completed(BTreeMap::from([(tout, Value::Int(expected))]))
            );
        }
    }
}

// ============================================================================
// 6. 100 组确定性随机数值程序三引擎对拍（Legacy vs FastVm vs NumericBatchEvaluator）
// ============================================================================

struct XorShift64(u64);
impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper
    }
    fn f64_small(&mut self) -> f64 {
        // 生成 [-4.0, 4.0] 的干净十进制小数，便于稳定复现
        let raw = (self.next_u64() % 81) as i64 - 40;
        (raw as f64) * 0.1
    }
}

fn random_math_formula(rng: &mut XorShift64) -> String {
    let terms = [
        "sin(x) * a",
        "cos(x * b)",
        "x**2 * a",
        "x**1 * b",
        "abs(x - a)",
        "clamp(x, -1.5, 1.5)",
        "min(x, a) + max(x, b)",
        "sqrt(abs(x) + 0.25)",
        "atan(x * a)",
        "floor(x) + frac(a)",
        "lerp(a, b, saturate(x))",
        "(x + a) / (abs(x) + 1.0)",
    ];
    let n = 2 + rng.range(3);
    let mut expr = terms[rng.range(terms.len())].to_owned();
    for _ in 1..n {
        let op = match rng.range(3) {
            0 => " + ",
            1 => " - ",
            _ => " + 0.25 * ",
        };
        expr.push_str(op);
        expr.push_str(terms[rng.range(terms.len())]);
    }
    expr
}

#[test]
fn full_diff_fuzz_100_random_numeric_programs_three_way() {
    let mut rng = XorShift64(0xC311_2026_F022_0001);
    let mut ids = SequenceIdGenerator::new(770_000);
    let xs: Vec<f64> = vec![
        -3.5, -2.0, -1.25, -0.5, -0.1, -0.0, 0.0, 0.1, 0.5, 1.0, 1.5, 2.0, 2.75, 3.25, 4.0, 5.0,
    ];

    let mut total_three_way_samples = 0usize;

    for case in 0..100 {
        let owner = fixed_owner();
        let mut program = CompiledProgram::new(owner);
        let gid: GraphId = ids.generate();
        let export = ids.generate();
        let x_port: PortId = ids.generate();
        let a_port: PortId = ids.generate();
        let b_port: PortId = ids.generate();
        let y_port: PortId = ids.generate();
        let has_valid = rng.range(2) == 1;
        let valid_port = has_valid.then(|| ids.generate::<PortId>());

        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        for (nid, pid) in [("x", x_port), ("a", a_port), ("b", b_port)] {
            g.add_node(Node::new(
                nid,
                NodeKind::Input {
                    name: pid.to_string(),
                    ty: ValueType::Float,
                },
            ));
        }

        // 50% 生成直线型纯 f64 公式（命中 UnboxedF64Plan），50% 加入 Branch / Select / 局部变量 / 子函数（命中通用 NumericKernel）
        let use_branch = case % 2 == 1;
        let formula = random_math_formula(&mut rng);
        let math_expr = Arc::new(MathExpression::parse(&formula).unwrap());
        g.add_node(Node::new("math", NodeKind::MathExpression(math_expr)));
        g.connect("x", "out", "math", "x").unwrap();
        if g.nodes["math"].input_types.contains_key("a") {
            g.connect("a", "out", "math", "a").unwrap();
        }
        if g.nodes["math"].input_types.contains_key("b") {
            g.connect("b", "out", "math", "b").unwrap();
        }

        // 可选 valid 输出：x >= threshold
        let threshold = rng.f64_small();
        if valid_port.is_some() {
            g.add_node(Node::new(
                "thresh",
                NodeKind::Const {
                    value: Value::Float(threshold),
                },
            ));
            g.add_node(Node::new(
                "vcmp",
                NodeKind::Compare {
                    mode: CompareMode::GreaterEqual,
                },
            ));
            g.connect("x", "out", "vcmp", "lhs").unwrap();
            g.connect("thresh", "out", "vcmp", "rhs").unwrap();
        }

        let mut ret_outputs = BTreeMap::from([(y_port.to_string(), ValueType::Float)]);
        if let Some(vp) = valid_port {
            ret_outputs.insert(vp.to_string(), ValueType::Bool);
        }

        if !use_branch {
            // 直线型纯 f64 算术链（确保命中 UnboxedF64Plan）
            g.add_node(Node::new(
                "c_scale",
                NodeKind::Const {
                    value: Value::Float(rng.f64_small() + 0.5),
                },
            ));
            g.add_node(Node::new("mul", NodeKind::Mul));
            g.add_node(Node::new("add", NodeKind::Add));
            g.add_node(Node::new(
                "ret",
                NodeKind::Return {
                    outputs: ret_outputs,
                },
            ));
            g.connect("math", "result", "mul", "lhs").unwrap();
            g.connect("c_scale", "out", "mul", "rhs").unwrap();
            g.connect("mul", "prod", "add", "lhs").unwrap();
            g.connect("b", "out", "add", "rhs").unwrap();
            g.connect("add", "sum", "ret", &y_port.to_string()).unwrap();
            if let Some(vp) = valid_port {
                g.connect("vcmp", "out", "ret", &vp.to_string()).unwrap();
            }
            g.connect_execution("begin", "then", "ret").unwrap();
        } else {
            // 带 Branch + SetLocal + GetLocal + Select 的复杂标量函数
            let loc: LocalVariableId = ids.generate();
            program.locals.insert(
                gid,
                BTreeMap::from([(
                    loc,
                    CompiledLocalVariable {
                        id: loc,
                        name: "tmp".into(),
                        data_type: ValueType::Float,
                        default: Value::Float(0.0),
                    },
                )]),
            );
            g.add_node(Node::new(
                "c0",
                NodeKind::Const {
                    value: Value::Float(0.0),
                },
            ));
            g.add_node(Node::new(
                "cmp_br",
                NodeKind::Compare {
                    mode: CompareMode::Greater,
                },
            ));
            g.add_node(Node::new("br", NodeKind::Branch));
            g.add_node(Node::new(
                "set_pos",
                NodeKind::SetLocal {
                    variable: loc,
                    ty: ValueType::Float,
                },
            ));
            g.add_node(Node::new("sub_neg", NodeKind::Subtract));
            g.add_node(Node::new(
                "set_neg",
                NodeKind::SetLocal {
                    variable: loc,
                    ty: ValueType::Float,
                },
            ));
            g.add_node(Node::new(
                "get_fin",
                NodeKind::GetLocal {
                    variable: loc,
                    ty: ValueType::Float,
                },
            ));
            g.add_node(Node::new(
                "ret",
                NodeKind::Return {
                    outputs: ret_outputs,
                },
            ));

            g.connect("x", "out", "cmp_br", "lhs").unwrap();
            g.connect("c0", "out", "cmp_br", "rhs").unwrap();
            g.connect("cmp_br", "out", "br", "condition").unwrap();
            g.connect("math", "result", "set_pos", "value").unwrap();
            g.connect("a", "out", "sub_neg", "lhs").unwrap();
            g.connect("math", "result", "sub_neg", "rhs").unwrap();
            g.connect("sub_neg", "out", "set_neg", "value").unwrap();
            g.connect("get_fin", "out", "ret", &y_port.to_string())
                .unwrap();
            if let Some(vp) = valid_port {
                g.connect("vcmp", "out", "ret", &vp.to_string()).unwrap();
            }
            g.connect_execution("begin", "then", "br").unwrap();
            g.connect_execution("br", "true", "set_pos").unwrap();
            g.connect_execution("set_pos", "then", "ret").unwrap();
            g.connect_execution("br", "false", "set_neg").unwrap();
            g.connect_execution("set_neg", "then", "ret").unwrap();
        }

        let mut out_ports = vec![EntryPort {
            id: y_port,
            name: "y".into(),
            ty: ValueType::Float,
        }];
        if let Some(vp) = valid_port {
            out_ports.push(EntryPort {
                id: vp,
                name: "valid".into(),
                ty: ValueType::Bool,
            });
        }
        let entry = EntryKey::Function(export);
        program.graphs.insert(gid, Arc::new(g));
        program.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![
                    EntryPort {
                        id: x_port,
                        name: "x".into(),
                        ty: ValueType::Float,
                    },
                    EntryPort {
                        id: a_port,
                        name: "a".into(),
                        ty: ValueType::Float,
                    },
                    EntryPort {
                        id: b_port,
                        name: "b".into(),
                        ty: ValueType::Float,
                    },
                ],
                outputs: out_ports,
            },
        );
        program
            .function_purities
            .insert(export, FunctionPurity::Pure);

        let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();
        let selector = NumericFunctionSelector {
            function: export,
            x: x_port,
            y: y_port,
            valid: valid_port,
        };
        let checked = checked_numeric_function(prepared.clone(), selector.clone()).unwrap();

        let params = BTreeMap::from([
            (a_port, Value::Float(rng.f64_small() + 0.3)),
            (b_port, Value::Float(rng.f64_small() - 0.2)),
        ]);

        // 1. Legacy 与 FastVm 逐点对拍
        let mut ref_samples = Vec::with_capacity(xs.len());
        for &x in &xs {
            let mut args = params.clone();
            args.insert(x_port, Value::Float(x));
            let (st, _, _) = assert_full_diff(
                &prepared,
                entry,
                args,
                ExecutionLimits::default(),
                &FullDiffHost::default(),
                &[1, 1000],
                &format!("fuzz_num[{case}] x={x} formula={formula}"),
            );
            let InvocationState::Completed(out) = st else {
                panic!("fuzz_num[{case}] x={x} 预期完成: {st:?}");
            };
            let Value::Float(y) = out[&y_port] else {
                panic!("y must be float");
            };
            let valid = match valid_port {
                None => true,
                Some(vp) => match out[&vp] {
                    Value::Bool(v) => v,
                    _ => panic!("valid must be bool"),
                },
            };
            ref_samples.push(NumericScalarSample { x, y, valid });
        }

        // 2. 与 NumericBatchEvaluator（含 UnboxedF64Plan 与通用内核）在多切片下三方对拍
        for slice in [1u32, 7, 1000] {
            let mut eval =
                NumericBatchEvaluator::try_new(&checked, &params, ExecutionLimits::default())
                    .unwrap()
                    .unwrap();
            let mut host = FullDiffHost::default();
            let scope = fixed_scope();
            let mut got = Vec::with_capacity(xs.len());
            loop {
                match eval.eval_slice(&xs, got.len(), &mut host, &scope, slice, |s| {
                    got.push(s);
                }) {
                    NumericEvalSliceOutcome::Yielded { steps_consumed } => {
                        assert!(steps_consumed <= slice);
                    }
                    NumericEvalSliceOutcome::Completed { steps_consumed } => {
                        assert!(steps_consumed <= slice);
                        break;
                    }
                    NumericEvalSliceOutcome::Faulted { message, .. } => {
                        panic!("fuzz_num[{case}] slice={slice} 批处理意外报错: {message}");
                    }
                }
            }
            assert_eq!(got.len(), ref_samples.len());
            for (g_s, r_s) in got.iter().zip(ref_samples.iter()) {
                assert_eq!(g_s.x.to_bits(), r_s.x.to_bits());
                assert_eq!(g_s.valid, r_s.valid);
                assert!(
                    (g_s.y - r_s.y).abs() <= 1e-11 || g_s.y.to_bits() == r_s.y.to_bits(),
                    "fuzz_num[{case}] slice={slice} x={}: kernel={}, ref={}",
                    g_s.x,
                    g_s.y,
                    r_s.y
                );
            }
        }
        total_three_way_samples += xs.len();
    }

    assert_eq!(total_three_way_samples, 1600);
}

// ============================================================================
// 7. 100 组确定性随机控制流与状态机程序双引擎对拍（Legacy vs FastVm）
// ============================================================================

#[test]
fn full_diff_fuzz_100_random_control_flow_and_state_programs() {
    let mut rng = XorShift64(0xC311_2026_C7F1_0099);
    let mut ids = SequenceIdGenerator::new(790_000);

    let cmd_spec = HostOperationSpec {
        operation: HostOperation::UiSetText,
        version: 1,
        kind: HostOperationKind::Command,
        inputs: vec![HostParameter {
            name: "value".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
        outputs: vec![HostParameter {
            name: "out".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
    };
    let query_spec = HostOperationSpec {
        operation: HostOperation::UiGetValue,
        version: 1,
        kind: HostOperationKind::Query,
        inputs: vec![HostParameter {
            name: "add".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
        outputs: vec![HostParameter {
            name: "out".into(),
            ty: ValueType::Int,
            object_kind: None,
        }],
    };

    for case in 0..100 {
        let mut p = CompiledProgram::new(fixed_owner());
        p.required_specs
            .extend([cmd_spec.clone(), query_spec.clone()]);
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let out_p: PortId = ids.generate();
        let acc_loc: LocalVariableId = ids.generate();
        let v_var: VariableId = ids.generate();

        p.locals.insert(
            gid,
            BTreeMap::from([(
                acc_loc,
                CompiledLocalVariable {
                    id: acc_loc,
                    name: "acc".into(),
                    data_type: ValueType::Int,
                    default: Value::Int(rng.range(10) as i64),
                },
            )]),
        );
        p.variables.insert(v_var, (ValueType::Int, Value::Int(1)));

        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        let mut prev_node = "begin".to_owned();
        let mut prev_pin = "then".to_owned();

        // 随机拼装 3~6 段控制流片段（ForLoop / ForLoopWithBreak / SwitchOnInt / FlipFlop / DoN / Gate / Sequence+Delay / HostCommand / Variable）
        let stages = 3 + rng.range(4);
        for st_idx in 0..stages {
            let tag = format!("s{st_idx}");
            match rng.range(7) {
                0 => {
                    // 平坦 ForLoop：acc += index * k + 1
                    let bound = (1 + rng.range(6)) as i64;
                    let k = (1 + rng.range(4)) as i64;
                    g.add_node(Node::new(
                        format!("{tag}_c0"),
                        NodeKind::Const {
                            value: Value::Int(0),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_cn"),
                        NodeKind::Const {
                            value: Value::Int(bound),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_ck"),
                        NodeKind::Const {
                            value: Value::Int(k),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_loop"),
                        NodeKind::FlowControl(FlowControl::ForLoop),
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_get"),
                        NodeKind::GetLocal {
                            variable: acc_loc,
                            ty: ValueType::Int,
                        },
                    ));
                    g.add_node(Node::new(format!("{tag}_mul"), NodeKind::Mul));
                    g.add_node(Node::new(format!("{tag}_add"), NodeKind::Add));
                    g.add_node(Node::new(
                        format!("{tag}_set"),
                        NodeKind::SetLocal {
                            variable: acc_loc,
                            ty: ValueType::Int,
                        },
                    ));
                    g.connect(
                        &format!("{tag}_c0"),
                        "out",
                        &format!("{tag}_loop"),
                        "first_index",
                    )
                    .unwrap();
                    g.connect(
                        &format!("{tag}_cn"),
                        "out",
                        &format!("{tag}_loop"),
                        "last_index",
                    )
                    .unwrap();
                    g.connect(
                        &format!("{tag}_loop"),
                        "index",
                        &format!("{tag}_mul"),
                        "lhs",
                    )
                    .unwrap();
                    g.connect(&format!("{tag}_ck"), "out", &format!("{tag}_mul"), "rhs")
                        .unwrap();
                    g.connect(&format!("{tag}_get"), "out", &format!("{tag}_add"), "lhs")
                        .unwrap();
                    g.connect(&format!("{tag}_mul"), "prod", &format!("{tag}_add"), "rhs")
                        .unwrap();
                    g.connect(&format!("{tag}_add"), "sum", &format!("{tag}_set"), "value")
                        .unwrap();
                    g.connect_execution(&prev_node, &prev_pin, &format!("{tag}_loop"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_loop"), "loop_body", &format!("{tag}_set"))
                        .unwrap();
                    prev_node = format!("{tag}_loop");
                    prev_pin = "completed".into();
                }
                1 => {
                    // ForLoopWithBreak：index >= brk 时中断并更新 var
                    let bound = (4 + rng.range(5)) as i64;
                    let brk = (1 + rng.range(4)) as i64;
                    g.add_node(Node::new(
                        format!("{tag}_c0"),
                        NodeKind::Const {
                            value: Value::Int(0),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_cn"),
                        NodeKind::Const {
                            value: Value::Int(bound),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_cb"),
                        NodeKind::Const {
                            value: Value::Int(brk),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_loop"),
                        NodeKind::FlowControl(FlowControl::ForLoopWithBreak),
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_cmp"),
                        NodeKind::Compare {
                            mode: CompareMode::GreaterEqual,
                        },
                    ));
                    g.add_node(Node::new(format!("{tag}_br"), NodeKind::Branch));
                    g.add_node(Node::new(
                        format!("{tag}_get"),
                        NodeKind::GetLocal {
                            variable: acc_loc,
                            ty: ValueType::Int,
                        },
                    ));
                    g.add_node(Node::new(format!("{tag}_add"), NodeKind::Add));
                    g.add_node(Node::new(
                        format!("{tag}_set"),
                        NodeKind::SetLocal {
                            variable: acc_loc,
                            ty: ValueType::Int,
                        },
                    ));
                    g.connect(
                        &format!("{tag}_c0"),
                        "out",
                        &format!("{tag}_loop"),
                        "first_index",
                    )
                    .unwrap();
                    g.connect(
                        &format!("{tag}_cn"),
                        "out",
                        &format!("{tag}_loop"),
                        "last_index",
                    )
                    .unwrap();
                    g.connect(
                        &format!("{tag}_loop"),
                        "index",
                        &format!("{tag}_cmp"),
                        "lhs",
                    )
                    .unwrap();
                    g.connect(&format!("{tag}_cb"), "out", &format!("{tag}_cmp"), "rhs")
                        .unwrap();
                    g.connect(
                        &format!("{tag}_cmp"),
                        "out",
                        &format!("{tag}_br"),
                        "condition",
                    )
                    .unwrap();
                    g.connect(&format!("{tag}_get"), "out", &format!("{tag}_add"), "lhs")
                        .unwrap();
                    g.connect(
                        &format!("{tag}_loop"),
                        "index",
                        &format!("{tag}_add"),
                        "rhs",
                    )
                    .unwrap();
                    g.connect(&format!("{tag}_add"), "sum", &format!("{tag}_set"), "value")
                        .unwrap();
                    g.connect_execution(&prev_node, &prev_pin, &format!("{tag}_loop"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_loop"), "loop_body", &format!("{tag}_br"))
                        .unwrap();
                    g.connect_execution_pin(
                        &format!("{tag}_br"),
                        "true",
                        &format!("{tag}_loop"),
                        "break",
                    )
                    .unwrap();
                    g.connect_execution(&format!("{tag}_br"), "false", &format!("{tag}_set"))
                        .unwrap();
                    prev_node = format!("{tag}_loop");
                    prev_pin = "completed".into();
                }
                2 => {
                    // ForLoop + FlipFlop + DoN 组合状态流控
                    g.add_node(Node::new(
                        format!("{tag}_c0"),
                        NodeKind::Const {
                            value: Value::Int(0),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_c3"),
                        NodeKind::Const {
                            value: Value::Int(3),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_c2"),
                        NodeKind::Const {
                            value: Value::Int(2),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_loop"),
                        NodeKind::FlowControl(FlowControl::ForLoop),
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_ff"),
                        NodeKind::FlowControl(FlowControl::FlipFlop),
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_don"),
                        NodeKind::FlowControl(FlowControl::DoN),
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_log"),
                        NodeKind::ConsoleLog {
                            prefix: Some(format!("{tag}:")),
                        },
                    ));
                    g.connect(
                        &format!("{tag}_c0"),
                        "out",
                        &format!("{tag}_loop"),
                        "first_index",
                    )
                    .unwrap();
                    g.connect(
                        &format!("{tag}_c3"),
                        "out",
                        &format!("{tag}_loop"),
                        "last_index",
                    )
                    .unwrap();
                    g.connect(&format!("{tag}_c2"), "out", &format!("{tag}_don"), "n")
                        .unwrap();
                    g.connect(
                        &format!("{tag}_don"),
                        "counter",
                        &format!("{tag}_log"),
                        "in",
                    )
                    .unwrap();
                    g.connect_execution(&prev_node, &prev_pin, &format!("{tag}_loop"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_loop"), "loop_body", &format!("{tag}_ff"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_ff"), "a", &format!("{tag}_don"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_don"), "exit", &format!("{tag}_log"))
                        .unwrap();
                    prev_node = format!("{tag}_loop");
                    prev_pin = "completed".into();
                }
                3 => {
                    // SwitchOnInt：按 acc % 3 分流修改局部变量或发 HostCommand
                    g.add_node(Node::new(
                        format!("{tag}_get"),
                        NodeKind::GetLocal {
                            variable: acc_loc,
                            ty: ValueType::Int,
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_sw"),
                        NodeKind::FlowControl(FlowControl::SwitchOnInt {
                            start_index: 0,
                            cases: vec!["case_0".into(), "case_1".into(), "case_2".into()],
                            has_default: true,
                        }),
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_cmd"),
                        NodeKind::HostCommand {
                            operation: HostOperation::UiSetText,
                            inputs: BTreeMap::from([("value".into(), ValueType::Int)]),
                            outputs: BTreeMap::from([("out".into(), ValueType::Int)]),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_setv"),
                        NodeKind::SetVariable {
                            variable: v_var,
                            ty: ValueType::Int,
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_seq_join"),
                        NodeKind::FlowControl(FlowControl::Sequence {
                            outputs: vec!["out_0".into()],
                        }),
                    ));
                    g.connect(
                        &format!("{tag}_get"),
                        "out",
                        &format!("{tag}_sw"),
                        "selection",
                    )
                    .unwrap();
                    g.connect(&format!("{tag}_get"), "out", &format!("{tag}_cmd"), "value")
                        .unwrap();
                    g.connect(
                        &format!("{tag}_get"),
                        "out",
                        &format!("{tag}_setv"),
                        "value",
                    )
                    .unwrap();
                    g.connect_execution(&prev_node, &prev_pin, &format!("{tag}_sw"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_sw"), "case_0", &format!("{tag}_cmd"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_cmd"), "then", &format!("{tag}_seq_join"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_sw"), "case_1", &format!("{tag}_setv"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_setv"), "then", &format!("{tag}_seq_join"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_sw"), "case_2", &format!("{tag}_seq_join"))
                        .unwrap();
                    g.connect_execution(
                        &format!("{tag}_sw"),
                        "default",
                        &format!("{tag}_seq_join"),
                    )
                    .unwrap();
                    prev_node = format!("{tag}_seq_join");
                    prev_pin = "out_0".into();
                }
                4 => {
                    // HostQuery + SetLocal
                    g.add_node(Node::new(
                        format!("{tag}_get"),
                        NodeKind::GetLocal {
                            variable: acc_loc,
                            ty: ValueType::Int,
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_q"),
                        NodeKind::HostQuery {
                            operation: HostOperation::UiGetValue,
                            inputs: BTreeMap::from([("add".into(), ValueType::Int)]),
                            outputs: BTreeMap::from([("out".into(), ValueType::Int)]),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_set"),
                        NodeKind::SetLocal {
                            variable: acc_loc,
                            ty: ValueType::Int,
                        },
                    ));
                    g.connect(&format!("{tag}_get"), "out", &format!("{tag}_q"), "add")
                        .unwrap();
                    g.connect(&format!("{tag}_q"), "out", &format!("{tag}_set"), "value")
                        .unwrap();
                    g.connect_execution(&prev_node, &prev_pin, &format!("{tag}_set"))
                        .unwrap();
                    prev_node = format!("{tag}_set");
                    prev_pin = "then".into();
                }
                5 => {
                    // Sequence + 并发 Delay（一条支路快、一条支路慢）+ ConsoleLog
                    let d1 = 0.05 * ((1 + rng.range(3)) as f64);
                    let d2 = 0.05 * ((1 + rng.range(3)) as f64);
                    g.add_node(Node::new(
                        format!("{tag}_seq"),
                        NodeKind::FlowControl(FlowControl::Sequence {
                            outputs: vec!["out_0".into(), "out_1".into()],
                        }),
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_d1v"),
                        NodeKind::Const {
                            value: Value::Float(d1),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_d2v"),
                        NodeKind::Const {
                            value: Value::Float(d2),
                        },
                    ));
                    g.add_node(Node::new(format!("{tag}_d1"), NodeKind::Delay));
                    g.add_node(Node::new(format!("{tag}_d2"), NodeKind::Delay));
                    g.add_node(Node::new(
                        format!("{tag}_m1"),
                        NodeKind::Const {
                            value: Value::Str(format!("{tag}_a")),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_m2"),
                        NodeKind::Const {
                            value: Value::Str(format!("{tag}_b")),
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_l1"),
                        NodeKind::ConsoleLog { prefix: None },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_l2"),
                        NodeKind::ConsoleLog { prefix: None },
                    ));
                    g.connect(
                        &format!("{tag}_d1v"),
                        "out",
                        &format!("{tag}_d1"),
                        "duration",
                    )
                    .unwrap();
                    g.connect(
                        &format!("{tag}_d2v"),
                        "out",
                        &format!("{tag}_d2"),
                        "duration",
                    )
                    .unwrap();
                    g.connect(&format!("{tag}_m1"), "out", &format!("{tag}_l1"), "in")
                        .unwrap();
                    g.connect(&format!("{tag}_m2"), "out", &format!("{tag}_l2"), "in")
                        .unwrap();
                    g.connect_execution(&prev_node, &prev_pin, &format!("{tag}_seq"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_seq"), "out_0", &format!("{tag}_d1"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_d1"), "completed", &format!("{tag}_l1"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_seq"), "out_1", &format!("{tag}_d2"))
                        .unwrap();
                    g.connect_execution(&format!("{tag}_d2"), "completed", &format!("{tag}_l2"))
                        .unwrap();
                    prev_node = format!("{tag}_l2");
                    prev_pin = "then".into();
                }
                _ => {
                    // GetVariable + SetVariable + Gate(toggle)
                    g.add_node(Node::new(
                        format!("{tag}_gv"),
                        NodeKind::GetVariable {
                            variable: v_var,
                            ty: ValueType::Int,
                        },
                    ));
                    g.add_node(Node::new(
                        format!("{tag}_gl"),
                        NodeKind::GetLocal {
                            variable: acc_loc,
                            ty: ValueType::Int,
                        },
                    ));
                    g.add_node(Node::new(format!("{tag}_add"), NodeKind::Add));
                    g.add_node(Node::new(
                        format!("{tag}_sv"),
                        NodeKind::SetVariable {
                            variable: v_var,
                            ty: ValueType::Int,
                        },
                    ));
                    g.connect(&format!("{tag}_gv"), "out", &format!("{tag}_add"), "lhs")
                        .unwrap();
                    g.connect(&format!("{tag}_gl"), "out", &format!("{tag}_add"), "rhs")
                        .unwrap();
                    g.connect(&format!("{tag}_add"), "sum", &format!("{tag}_sv"), "value")
                        .unwrap();
                    g.connect_execution(&prev_node, &prev_pin, &format!("{tag}_sv"))
                        .unwrap();
                    prev_node = format!("{tag}_sv");
                    prev_pin = "then".into();
                }
            }
        }

        // 收尾：Return(acc + var)
        g.add_node(Node::new(
            "end_gl",
            NodeKind::GetLocal {
                variable: acc_loc,
                ty: ValueType::Int,
            },
        ));
        g.add_node(Node::new(
            "end_gv",
            NodeKind::GetVariable {
                variable: v_var,
                ty: ValueType::Int,
            },
        ));
        g.add_node(Node::new("end_add", NodeKind::Add));
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_p.to_string(), ValueType::Int)]),
            },
        ));
        g.connect("end_gl", "out", "end_add", "lhs").unwrap();
        g.connect("end_gv", "out", "end_add", "rhs").unwrap();
        g.connect("end_add", "sum", "ret", &out_p.to_string())
            .unwrap();
        g.connect_execution(&prev_node, &prev_pin, "ret").unwrap();

        let entry = EntryKey::Task(exp);
        p.graphs.insert(gid, Arc::new(g));
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_p,
                    name: "out".into(),
                    ty: ValueType::Int,
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        let mut init_host = FullDiffHost {
            specs: vec![cmd_spec.clone(), query_spec.clone()],
            epoch: (case % 5) as u64,
            ..Default::default()
        };
        init_host.vars.insert(v_var, Value::Int(1));

        assert_full_diff(
            &prep,
            entry,
            BTreeMap::new(),
            ExecutionLimits::default(),
            &init_host,
            &[1, 3, 1000],
            &format!("fuzz_cfg[{case}]"),
        );
    }
}

// ============================================================================
// 8. P0/P1 收口专项对拍测试
// ============================================================================

#[test]
fn full_diff_p0_empty_for_loop_and_break_max_bounds() {
    let mut ids = SequenceIdGenerator::new(810_000);
    for with_break in [false, true] {
        let mut p = CompiledProgram::new(fixed_owner());
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "c0",
            NodeKind::Const {
                value: Value::Int(0),
            },
        ));
        g.add_node(Node::new(
            "cmax",
            NodeKind::Const {
                value: Value::Int(i64::MAX),
            },
        ));
        g.add_node(Node::new(
            "loop",
            NodeKind::FlowControl(if with_break {
                FlowControl::ForLoopWithBreak
            } else {
                FlowControl::ForLoop
            }),
        ));
        // 刻意不连 loop_body，验证空体大区间在有限步数下立即触发步数耗尽而非卡死。
        g.connect("c0", "out", "loop", "first_index").unwrap();
        g.connect("cmax", "out", "loop", "last_index").unwrap();
        g.connect_execution("begin", "then", "loop").unwrap();

        let entry = EntryKey::Task(exp);
        p.graphs.insert(gid, Arc::new(g));
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        let limits = ExecutionLimits {
            steps: 64,
            ..Default::default()
        };
        let (st, _, _) = assert_full_diff(
            &prep,
            entry,
            BTreeMap::new(),
            limits,
            &FullDiffHost::default(),
            &[1, 16, 1000],
            &format!("empty_for_max_with_break_{with_break}"),
        );
        assert!(
            matches!(st, InvocationState::Faulted(ref m) if m.contains("step budget")),
            "空体大区间必须按步数预算终止，实际={st:?}"
        );
    }
}

#[test]
fn full_diff_p0_flat_for_loop_completed_join_node() {
    let mut ids = SequenceIdGenerator::new(820_000);
    let mut p = CompiledProgram::new(fixed_owner());
    let gid: GraphId = ids.generate();
    let exp = ids.generate();
    let out_p: PortId = ids.generate();
    let acc_loc: LocalVariableId = ids.generate();
    p.locals.insert(
        gid,
        BTreeMap::from([(
            acc_loc,
            CompiledLocalVariable {
                id: acc_loc,
                name: "acc".into(),
                data_type: ValueType::Int,
                default: Value::Int(0),
            },
        )]),
    );
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "c0",
        NodeKind::Const {
            value: Value::Int(0),
        },
    ));
    g.add_node(Node::new(
        "c3",
        NodeKind::Const {
            value: Value::Int(3),
        },
    ));
    g.add_node(Node::new(
        "c1",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    g.add_node(Node::new(
        "loop",
        NodeKind::FlowControl(FlowControl::ForLoop),
    ));
    g.add_node(Node::new(
        "get",
        NodeKind::GetLocal {
            variable: acc_loc,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new("add", NodeKind::Add));
    // `shared_inc` 同时被 `loop_body` 与 `completed` 指向（汇合节点），不能误判为平坦循环体！
    g.add_node(Node::new(
        "shared_inc",
        NodeKind::SetLocal {
            variable: acc_loc,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "log",
        NodeKind::ConsoleLog {
            prefix: Some("join:".into()),
        },
    ));
    g.add_node(Node::new(
        "get_end",
        NodeKind::GetLocal {
            variable: acc_loc,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_p.to_string(), ValueType::Int)]),
        },
    ));
    g.connect("c0", "out", "loop", "first_index").unwrap();
    g.connect("c3", "out", "loop", "last_index").unwrap();
    g.connect("get", "out", "add", "lhs").unwrap();
    g.connect("c1", "out", "add", "rhs").unwrap();
    g.connect("add", "sum", "shared_inc", "value").unwrap();
    g.connect("shared_inc", "out", "log", "in").unwrap();
    g.connect("get_end", "out", "ret", &out_p.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "loop").unwrap();
    g.connect_execution("loop", "loop_body", "shared_inc")
        .unwrap();
    g.connect_execution("loop", "completed", "shared_inc")
        .unwrap();
    g.connect_execution("shared_inc", "then", "log").unwrap();

    // 再用外层 Sequence 在循环结束后返回最终值
    g.add_node(Node::new(
        "seq",
        NodeKind::FlowControl(FlowControl::Sequence {
            outputs: vec!["out_0".into(), "out_1".into()],
        }),
    ));
    g.connect_execution("begin", "then", "seq").unwrap();
    g.connect_execution("seq", "out_0", "loop").unwrap();
    g.connect_execution("seq", "out_1", "ret").unwrap();

    let entry = EntryKey::Task(exp);
    p.graphs.insert(gid, Arc::new(g));
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: out_p,
                name: "out".into(),
                ty: ValueType::Int,
            }],
        },
    );
    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    let (st, host, _) = assert_full_diff(
        &prep,
        entry,
        BTreeMap::new(),
        ExecutionLimits::default(),
        &FullDiffHost::default(),
        &[1, 3, 1000],
        "flat_for_completed_join",
    );
    // 4 次循环体 + 1 次 completed 汇合 = 5
    assert_eq!(
        st,
        InvocationState::Completed(BTreeMap::from([(out_p, Value::Int(5))]))
    );
    assert_eq!(host.messages.len(), 5);
}

#[test]
fn full_diff_p0_explicit_cast_color_to_str_and_bool_to_int() {
    let mut ids = SequenceIdGenerator::new(830_000);
    let mut p = CompiledProgram::new(fixed_owner());
    let gid: GraphId = ids.generate();
    let exp = ids.generate();
    let str_out: PortId = ids.generate();
    let int_out: PortId = ids.generate();

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "col",
        NodeKind::Const {
            value: Value::Color([1.0, 0.25, 0.5, 1.0]),
        },
    ));
    g.add_node(Node::new("cast_str", NodeKind::Cast { ty: ValueType::Str }));
    g.add_node(Node::new(
        "flag",
        NodeKind::Const {
            value: Value::Bool(true),
        },
    ));
    g.add_node(Node::new("cast_int", NodeKind::Cast { ty: ValueType::Int }));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([
                (str_out.to_string(), ValueType::Str),
                (int_out.to_string(), ValueType::Int),
            ]),
        },
    ));
    g.connect("col", "out", "cast_str", "in").unwrap();
    g.connect("flag", "out", "cast_int", "in").unwrap();
    g.connect("cast_str", "out", "ret", &str_out.to_string())
        .unwrap();
    g.connect("cast_int", "out", "ret", &int_out.to_string())
        .unwrap();
    g.connect_execution("begin", "then", "ret").unwrap();

    let entry = EntryKey::Function(exp);
    p.graphs.insert(gid, Arc::new(g));
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![
                EntryPort {
                    id: str_out,
                    name: "s".into(),
                    ty: ValueType::Str,
                },
                EntryPort {
                    id: int_out,
                    name: "i".into(),
                    ty: ValueType::Int,
                },
            ],
        },
    );
    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    let (st, _, _) = assert_full_diff(
        &prep,
        entry,
        BTreeMap::new(),
        ExecutionLimits::default(),
        &FullDiffHost::default(),
        &[1, 100],
        "explicit_cast_color_str_bool_int",
    );
    assert_eq!(
        st,
        InvocationState::Completed(BTreeMap::from([
            (str_out, Value::Str("(1.000, 0.250, 0.500, 1.000)".into())),
            (int_out, Value::Int(1)),
        ]))
    );
}

#[test]
fn full_diff_p0_mid_loop_cancel_and_safe_point_interrupt() {
    struct InterruptHost {
        safe_after: usize,
        checks: std::cell::Cell<usize>,
    }
    impl Host for InterruptHost {
        fn operation_spec(&self, _: HostOperation) -> Option<HostOperationSpec> {
            None
        }
        fn state_epoch(&self, _: &InvocationScope) -> u64 {
            0
        }
        fn safe_point_required(&self) -> bool {
            let n = self.checks.get() + 1;
            self.checks.set(n);
            n >= self.safe_after
        }
        fn query(
            &mut self,
            _: &InvocationScope,
            _: &EffectCallId,
            _: HostOperation,
            _: HostValues,
        ) -> Result<HostValues, String> {
            Err("unused".into())
        }
        fn command(
            &mut self,
            _: &InvocationScope,
            _: &EffectCallId,
            _: HostOperation,
            _: HostValues,
        ) -> Result<HostValues, String> {
            Err("unused".into())
        }
        fn begin_task(
            &mut self,
            _: &InvocationScope,
            _: &EffectCallId,
            _: HostOperation,
            _: HostValues,
        ) -> Result<HostTaskHandle, String> {
            Err("unused".into())
        }
        fn variable_get(&mut self, _: &InvocationScope, _: VariableId) -> Result<Value, String> {
            Err("unused".into())
        }
        fn variable_set(
            &mut self,
            _: &InvocationScope,
            _: VariableId,
            _: Value,
        ) -> Result<(), String> {
            Err("unused".into())
        }
        fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
            Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
        }
    }

    let mut ids = SequenceIdGenerator::new(840_000);
    let mut p = CompiledProgram::new(fixed_owner());
    let gid: GraphId = ids.generate();
    let exp = ids.generate();
    let loc: LocalVariableId = ids.generate();
    p.locals.insert(
        gid,
        BTreeMap::from([(
            loc,
            CompiledLocalVariable {
                id: loc,
                name: "s".into(),
                data_type: ValueType::Int,
                default: Value::Int(0),
            },
        )]),
    );
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "c0",
        NodeKind::Const {
            value: Value::Int(0),
        },
    ));
    g.add_node(Node::new(
        "c5000",
        NodeKind::Const {
            value: Value::Int(5000),
        },
    ));
    g.add_node(Node::new(
        "loop",
        NodeKind::FlowControl(FlowControl::ForLoop),
    ));
    g.add_node(Node::new(
        "gl",
        NodeKind::GetLocal {
            variable: loc,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new(
        "sl",
        NodeKind::SetLocal {
            variable: loc,
            ty: ValueType::Int,
        },
    ));
    g.connect("c0", "out", "loop", "first_index").unwrap();
    g.connect("c5000", "out", "loop", "last_index").unwrap();
    g.connect("gl", "out", "add", "lhs").unwrap();
    g.connect("loop", "index", "add", "rhs").unwrap();
    g.connect("add", "sum", "sl", "value").unwrap();
    g.connect_execution("begin", "then", "loop").unwrap();
    g.connect_execution("loop", "loop_body", "sl").unwrap();

    let entry = EntryKey::Task(exp);
    p.graphs.insert(gid, Arc::new(g));
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();

    // 1. 大切片中途触发 safe_point_required 必须立刻 Yielded，不吃光 50_000 步
    let mut sp_host = InterruptHost {
        safe_after: 10,
        checks: std::cell::Cell::new(0),
    };
    let mut vm = ProgramInvocation::new_prepared(
        prep.clone(),
        entry,
        fixed_scope(),
        BTreeMap::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let res = vm.step(&mut sp_host, 50_000);
    assert!(matches!(res.state, InvocationState::Yielded));
    assert!(res.steps_consumed < 500, "安全点必须在循环回边尽快中断");

    // 2. 取消后立即返回 Cancelled
    let mut dummy = FullDiffHost::default();
    vm.cancel(&mut dummy);
    assert!(matches!(vm.state(), InvocationState::Cancelled));
    let after_cancel = vm.step(&mut dummy, 100);
    assert!(matches!(after_cancel.state, InvocationState::Cancelled));
}

#[test]
fn full_diff_p0_nearly_eq_negative_tol_and_neg_zero_const() {
    let mut ids = SequenceIdGenerator::new(850_000);
    let mut p = CompiledProgram::new(fixed_owner());
    let gid: GraphId = ids.generate();
    let exp = ids.generate();
    let x_port: PortId = ids.generate();
    let y_port: PortId = ids.generate();
    let valid_port: PortId = ids.generate();

    // 测试：(1) 常量池同时存在 +0.0 与 -0.0 不混淆符号位（1.0 / (-0.0) 或 atan2(-0.0, -1.0) = -pi）；
    //       (2) NearlyEqual 负容差 -1.0 必须钳制为 0.0（而非 abs() = 1.0），所以 NearlyEqual(0.0, 0.5, -1.0) == false！
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "x",
        NodeKind::Input {
            name: x_port.to_string(),
            ty: ValueType::Float,
        },
    ));
    g.add_node(Node::new(
        "pos0",
        NodeKind::Const {
            value: Value::Float(0.0),
        },
    ));
    g.add_node(Node::new(
        "neg0",
        NodeKind::Const {
            value: Value::Float(-0.0),
        },
    ));
    g.add_node(Node::new(
        "neg_tol",
        NodeKind::Const {
            value: Value::Float(-1.0),
        },
    ));
    g.add_node(Node::new("neq", NodeKind::NearlyEqual));
    g.add_node(Node::new(
        "sign_expr",
        NodeKind::MathExpression(Arc::new(MathExpression::parse("atan2(z, -1)").unwrap())),
    ));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([
                (y_port.to_string(), ValueType::Float),
                (valid_port.to_string(), ValueType::Bool),
            ]),
        },
    ));

    g.connect("pos0", "out", "neq", "lhs").unwrap();
    g.connect("x", "out", "neq", "rhs").unwrap();
    g.connect("neg_tol", "out", "neq", "tolerance").unwrap();
    g.connect("neg0", "out", "sign_expr", "z").unwrap();
    g.connect("sign_expr", "result", "ret", &y_port.to_string())
        .unwrap();
    g.connect("neq", "out", "ret", &valid_port.to_string())
        .unwrap();
    g.connect_execution("begin", "then", "ret").unwrap();

    let entry = EntryKey::Function(exp);
    p.graphs.insert(gid, Arc::new(g));
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![EntryPort {
                id: x_port,
                name: "x".into(),
                ty: ValueType::Float,
            }],
            outputs: vec![
                EntryPort {
                    id: y_port,
                    name: "y".into(),
                    ty: ValueType::Float,
                },
                EntryPort {
                    id: valid_port,
                    name: "valid".into(),
                    ty: ValueType::Bool,
                },
            ],
        },
    );
    p.function_purities.insert(exp, FunctionPurity::Pure);

    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    let selector = NumericFunctionSelector {
        function: exp,
        x: x_port,
        y: y_port,
        valid: Some(valid_port),
    };
    let checked = checked_numeric_function(prep.clone(), selector).unwrap();

    // 1. Legacy vs FastVm 对拍
    for (x, expect_valid) in [(0.5, false), (0.0, true)] {
        let (st, _, _) = assert_full_diff(
            &prep,
            entry,
            BTreeMap::from([(x_port, Value::Float(x))]),
            ExecutionLimits::default(),
            &FullDiffHost::default(),
            &[1, 100],
            &format!("neg_tol_and_neg_zero_x_{x}"),
        );
        let InvocationState::Completed(out) = st else {
            panic!("expected completion");
        };
        assert_eq!(out[&valid_port], Value::Bool(expect_valid));
        let Value::Float(angle) = out[&y_port] else {
            panic!("expected float");
        };
        assert!(
            angle < -3.14,
            "-0.0 符号位必须保留，atan2(-0.0, -1.0) 应为 -pi，实际={angle}"
        );
    }

    // 2. NumericBatchEvaluator（UnboxedF64Plan）三方对拍 + 非有限输入 x=NaN 校验
    let mut eval =
        NumericBatchEvaluator::try_new(&checked, &BTreeMap::new(), ExecutionLimits::default())
            .unwrap()
            .unwrap();
    let mut got = Vec::new();
    let res = eval.eval_slice(
        &[0.5, 0.0],
        0,
        &mut FullDiffHost::default(),
        &fixed_scope(),
        1000,
        |s| got.push(s),
    );
    assert!(matches!(res, NumericEvalSliceOutcome::Completed { .. }));
    assert_eq!(got.len(), 2);
    assert!(!got[0].valid, "负容差 -1.0 必须钳 0，0.5 不应近似等于 0.0");
    assert!(got[1].valid);
    assert!(got[0].y < -3.14);

    // 非有限 x 在通用内核入口必须报错
    let mut eval_nan =
        NumericBatchEvaluator::try_new(&checked, &BTreeMap::new(), ExecutionLimits::default())
            .unwrap()
            .unwrap();
    let nan_res = eval_nan.eval_slice(
        &[f64::NAN],
        0,
        &mut FullDiffHost::default(),
        &fixed_scope(),
        1,
        |_| {},
    );
    assert!(matches!(nan_res, NumericEvalSliceOutcome::Faulted { .. }));
}

#[test]
fn full_diff_astra_for_loop_with_dangling_switch_and_format_text_edge() {
    let mut ids = SystemIdGenerator;
    let owner = fixed_owner();
    let gid: GraphId = ids.generate();
    let exp = ids.generate();
    let sum_local: LocalVariableId = ids.generate();
    let out_sum: PortId = ids.generate();
    let out_fmt: PortId = ids.generate();

    // 构造 ForLoop(0..4) + 循环体内 SwitchOnInt（case 1/default 故意不连接），
    // 验证 Switch 未连接分支不会提前终止外层 ForLoop，且 FormatText(1e308, {:.2f}) 不溢出成 inf。
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new("c0", NodeKind::Const { value: Value::Int(0) }));
    g.add_node(Node::new("c4", NodeKind::Const { value: Value::Int(4) }));
    g.add_node(Node::new("c10", NodeKind::Const { value: Value::Int(10) }));
    g.add_node(Node::new(
        "for_n",
        NodeKind::FlowControl(FlowControl::ForLoop),
    ));
    g.add_node(Node::new(
        "sw",
        NodeKind::FlowControl(FlowControl::SwitchOnInt {
            start_index: 0,
            cases: vec!["case_0".into(), "case_1".into(), "case_2".into()],
            has_default: true,
        }),
    ));
    g.add_node(Node::new(
        "get_s",
        NodeKind::GetLocal {
            variable: sum_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new("add_s", NodeKind::Add));
    g.add_node(Node::new(
        "set_s",
        NodeKind::SetLocal {
            variable: sum_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "get_s_end",
        NodeKind::GetLocal {
            variable: sum_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "tpl",
        NodeKind::Const {
            value: Value::Str("{0:.2f}".into()),
        },
    ));
    g.add_node(Node::new(
        "big",
        NodeKind::Const {
            value: Value::Float(1e308),
        },
    ));
    g.add_node(Node::new("fmt", NodeKind::FormatText { arguments: 1 }));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([
                (out_sum.to_string(), ValueType::Int),
                (out_fmt.to_string(), ValueType::Str),
            ]),
        },
    ));

    g.connect("c0", "out", "for_n", "first_index").unwrap();
    g.connect("c4", "out", "for_n", "last_index").unwrap();
    g.connect("for_n", "index", "sw", "selection").unwrap();
    g.connect("get_s", "out", "add_s", "lhs").unwrap();
    g.connect("c10", "out", "add_s", "rhs").unwrap();
    g.connect("add_s", "sum", "set_s", "value").unwrap();
    g.connect("tpl", "out", "fmt", "format").unwrap();
    g.connect("big", "out", "fmt", "arg0").unwrap();
    g.connect("get_s_end", "out", "ret", &out_sum.to_string())
        .unwrap();
    g.connect("fmt", "out", "ret", &out_fmt.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "for_n").unwrap();
    g.connect_execution("for_n", "loop_body", "sw").unwrap();
    // 仅连接 case_0 和 case_2；case_1 与 default 悬空。
    g.connect_execution("sw", "case_0", "set_s").unwrap();
    g.connect_execution("sw", "case_2", "set_s").unwrap();
    g.connect_execution("for_n", "completed", "ret").unwrap();

    let mut p = CompiledProgram::new(owner);
    p.graphs.insert(gid, Arc::new(g));
    p.locals.insert(
        gid,
        BTreeMap::from([(
            sum_local,
            CompiledLocalVariable {
                id: sum_local,
                name: "sum".into(),
                data_type: ValueType::Int,
                default: Value::Int(0),
            },
        )]),
    );
    let entry = EntryKey::Function(exp);
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![
                EntryPort {
                    id: out_sum,
                    name: "sum".into(),
                    ty: ValueType::Int,
                },
                EntryPort {
                    id: out_fmt,
                    name: "fmt".into(),
                    ty: ValueType::Str,
                },
            ],
        },
    );
    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    let (st, _, _) = assert_full_diff(
        &prep,
        entry,
        BTreeMap::new(),
        ExecutionLimits::default(),
        &FullDiffHost::default(),
        &[1, 3, 100],
        "for_loop_dangling_switch_and_format_1e308",
    );
    let InvocationState::Completed(out) = st else {
        panic!("expected completion, got {st:?}");
    };
    assert_eq!(out[&out_sum], Value::Int(20));
    let Value::Str(formatted) = &out[&out_fmt] else {
        panic!("expected formatted string");
    };
    assert!(
        !formatted.contains("inf"),
        "FormatText 对 1e308 缩放舍入不应溢出为 inf: {formatted}"
    );
}

#[test]
fn astra_numeric_closure_dfs_depth_64_independent_graphs_passes() {
    // 64 个独立 Graph 构成的共享 DAG（在 DefinitionLimits.graphs=64 上限内）：
    // f[0] 先经短路径调 f[32]，再经长路径 f[1]->...->f[63]，总深度恰好 64，必须成功通过校验并编译出字节码。
    // （depth=65 独立图深度拒绝对拍见 `numeric_function::tests::numeric_closure_dfs_depth_64_ok_and_65_rejected_order_independent`）
    let mut ids = SystemIdGenerator;
    let owner = fixed_owner();
    let mut p = CompiledProgram::new(owner);
    let x_port: PortId = ids.generate();
    let y_port: PortId = ids.generate();

    let fns: Vec<blueprint_definition::ExportId> = (0..64).map(|_| ids.generate()).collect();
    for i in 0..64 {
        let gid: GraphId = ids.generate();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "x",
            NodeKind::Input {
                name: x_port.to_string(),
                ty: ValueType::Float,
            },
        ));
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
            },
        ));
        if i == 63 {
            g.connect("x", "out", "ret", &y_port.to_string()).unwrap();
        } else if i == 0 {
            g.add_node(Node::new(
                "a_short",
                NodeKind::CallFunction {
                    export: fns[32],
                    purity: FunctionPurity::Pure,
                    inputs: BTreeMap::from([(x_port.to_string(), ValueType::Float)]),
                    outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
                },
            ));
            g.add_node(Node::new(
                "z_long",
                NodeKind::CallFunction {
                    export: fns[1],
                    purity: FunctionPurity::Pure,
                    inputs: BTreeMap::from([(x_port.to_string(), ValueType::Float)]),
                    outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
                },
            ));
            g.add_node(Node::new("add0", NodeKind::Add));
            g.connect("x", "out", "a_short", &x_port.to_string()).unwrap();
            g.connect("x", "out", "z_long", &x_port.to_string()).unwrap();
            g.connect("a_short", &y_port.to_string(), "add0", "lhs").unwrap();
            g.connect("z_long", &y_port.to_string(), "add0", "rhs").unwrap();
            g.connect("add0", "sum", "ret", &y_port.to_string()).unwrap();
        } else {
            g.add_node(Node::new(
                "c",
                NodeKind::CallFunction {
                    export: fns[i + 1],
                    purity: FunctionPurity::Pure,
                    inputs: BTreeMap::from([(x_port.to_string(), ValueType::Float)]),
                    outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
                },
            ));
            g.connect("x", "out", "c", &x_port.to_string()).unwrap();
            g.connect("c", &y_port.to_string(), "ret", &y_port.to_string())
                .unwrap();
        }
        g.connect_execution("begin", "then", "ret").unwrap();
        p.graphs.insert(gid, Arc::new(g));
        p.entries.insert(
            EntryKey::Function(fns[i]),
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![EntryPort {
                    id: x_port,
                    name: "x".into(),
                    ty: ValueType::Float,
                }],
                outputs: vec![EntryPort {
                    id: y_port,
                    name: "y".into(),
                    ty: ValueType::Float,
                }],
            },
        );
        p.function_purities.insert(fns[i], FunctionPurity::Pure);
    }

    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    assert!(
        prep.bytecode().is_some(),
        "64 层独立图 DAG 应成功通过字节码编译与验证"
    );
    let checked = checked_numeric_function(
        prep,
        NumericFunctionSelector {
            function: fns[0],
            x: x_port,
            y: y_port,
            valid: None,
        },
    )
    .expect("64 层独立图共享 DAG 必须通过校验");
    assert_eq!(checked.selector().function, fns[0]);
}

#[test]
fn round3_less_big_int_precision_and_lazy_format_text_diff() {
    let mut ids = SystemIdGenerator;
    let owner = fixed_owner();
    let gid: GraphId = ids.generate();
    let exp = ids.generate();
    let out_less: PortId = ids.generate();
    let out_cmp: PortId = ids.generate();
    let out_fmt: PortId = ids.generate();

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "a",
        NodeKind::Const {
            value: Value::Int(1i64 << 53),
        },
    ));
    g.add_node(Node::new(
        "b",
        NodeKind::Const {
            value: Value::Int((1i64 << 53) + 1),
        },
    ));
    g.add_node(Node::new("less", NodeKind::Less));
    g.add_node(Node::new(
        "cmp",
        NodeKind::Compare {
            mode: CompareMode::Less,
        },
    ));
    g.add_node(Node::new(
        "tpl",
        NodeKind::Const {
            value: Value::Str("used={0}".into()),
        },
    ));
    g.add_node(Node::new(
        "used_arg",
        NodeKind::Const {
            value: Value::Str("ok".into()),
        },
    ));
    g.add_node(Node::new(
        "unused_big",
        NodeKind::Const {
            value: Value::Str("X".repeat(2048)),
        },
    ));
    g.add_node(Node::new("fmt", NodeKind::FormatText { arguments: 2 }));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([
                (out_less.to_string(), ValueType::Bool),
                (out_cmp.to_string(), ValueType::Bool),
                (out_fmt.to_string(), ValueType::Str),
            ]),
        },
    ));

    g.connect("a", "out", "less", "lhs").unwrap();
    g.connect("b", "out", "less", "rhs").unwrap();
    g.connect("a", "out", "cmp", "lhs").unwrap();
    g.connect("b", "out", "cmp", "rhs").unwrap();
    g.connect("tpl", "out", "fmt", "format").unwrap();
    g.connect("used_arg", "out", "fmt", "arg0").unwrap();
    g.connect("unused_big", "out", "fmt", "arg1").unwrap();
    g.connect("less", "out", "ret", &out_less.to_string()).unwrap();
    g.connect("cmp", "out", "ret", &out_cmp.to_string()).unwrap();
    g.connect("fmt", "out", "ret", &out_fmt.to_string()).unwrap();
    g.connect_execution("begin", "then", "ret").unwrap();

    let mut p = CompiledProgram::new(owner);
    p.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Function(exp);
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![
                EntryPort {
                    id: out_less,
                    name: "less".into(),
                    ty: ValueType::Bool,
                },
                EntryPort {
                    id: out_cmp,
                    name: "cmp".into(),
                    ty: ValueType::Bool,
                },
                EntryPort {
                    id: out_fmt,
                    name: "fmt".into(),
                    ty: ValueType::Str,
                },
            ],
        },
    );
    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    assert!(prep.bytecode().is_some(), "预期命中字节码 VM");
    let (st, _, _) = assert_full_diff(
        &prep,
        entry,
        BTreeMap::new(),
        ExecutionLimits::default(),
        &FullDiffHost::default(),
        &[1, 100],
        "round3_less_big_int_and_lazy_format",
    );
    let InvocationState::Completed(out) = st else {
        panic!("expected completion, got {st:?}");
    };
    assert_eq!(out[&out_less], Value::Bool(true));
    assert_eq!(out[&out_cmp], Value::Bool(true));
    assert_eq!(out[&out_fmt], Value::Str("used=ok".into()));
}

#[test]
fn round3_eval_math_expr_fault_settles_executed_debt_and_resume_is_transactional() {
    let mut ids = SystemIdGenerator;
    let owner = fixed_owner();

    // 1. 向量 MathExpression（走 EvalMathExpr）在 slice_steps=1 下超切片执行后除零报错，
    // 已执行的动态步数必须结算到 steps_consumed，不得在进入 Faulted 后丢失。
    {
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let out_port: PortId = ids.generate();
        let expr = blueprint_definition::MathExpression::parse(
            "length(vector(a, a, a) + vector(1, 2, 3) + vector(4, 5, 6) + vector(7, 8, 9)) / 0.0",
        )
        .unwrap();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "va",
            NodeKind::Const {
                value: Value::Float(1.0),
            },
        ));
        g.add_node(Node::new("me", NodeKind::MathExpression(Arc::new(expr))));
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_port.to_string(), ValueType::Float)]),
            },
        ));
        g.connect("va", "out", "me", "a").unwrap();
        g.connect("me", "result", "ret", &out_port.to_string())
            .unwrap();
        g.connect_execution("begin", "then", "ret").unwrap();

        let mut p = CompiledProgram::new(owner);
        p.graphs.insert(gid, Arc::new(g));
        let entry = EntryKey::Function(exp);
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_port,
                    name: "y".into(),
                    ty: ValueType::Float,
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        assert!(prep.bytecode().is_some());
        let mut host = FullDiffHost::default();
        let mut vm = ProgramInvocation::new_prepared(
            prep,
            entry,
            fixed_scope(),
            BTreeMap::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut total_consumed = 0u32;
        let final_state = loop {
            let r = vm.step(&mut host, 1);
            total_consumed += r.steps_consumed;
            if matches!(r.state, InvocationState::Faulted(_)) {
                break r.state;
            }
            assert!(
                !matches!(r.state, InvocationState::Completed(_)),
                "除零必须 Fault"
            );
        };
        assert!(matches!(final_state, InvocationState::Faulted(_)));
        // 含基本块 + 向量加法/length/除零求值步数，故障终态结算后必明显大于单次 slice=1。
        assert!(
            total_consumed >= 4,
            "EvalMathExpr 故障终态应完整结算已执行超额步数，实际 total_consumed={total_consumed}"
        );
    }

    // 2. HostTask 双输出挂起恢复：第二输出类型错误时事务回滚，保持挂起态，合法重试可准确完成。
    {
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let out_a: PortId = ids.generate();
        let out_b: PortId = ids.generate();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "ht",
            NodeKind::HostTask {
                operation: HostOperation::UiCreate,
                inputs: BTreeMap::new(),
                outputs: BTreeMap::from([
                    ("a".into(), ValueType::Int),
                    ("b".into(), ValueType::Int),
                ]),
            },
        ));
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([
                    (out_a.to_string(), ValueType::Int),
                    (out_b.to_string(), ValueType::Int),
                ]),
            },
        ));
        g.connect("ht", "a", "ret", &out_a.to_string()).unwrap();
        g.connect("ht", "b", "ret", &out_b.to_string()).unwrap();
        g.connect_execution("begin", "then", "ht").unwrap();
        g.connect_execution("ht", "completed", "ret").unwrap();

        let task_spec = HostOperationSpec {
            operation: HostOperation::UiCreate,
            kind: HostOperationKind::Task,
            version: 1,
            inputs: vec![],
            outputs: vec![
                HostParameter {
                    name: "a".into(),
                    ty: ValueType::Int,
                    object_kind: None,
                },
                HostParameter {
                    name: "b".into(),
                    ty: ValueType::Int,
                    object_kind: None,
                },
            ],
        };
        let mut p = CompiledProgram::new(owner);
        p.required_specs.push(task_spec.clone());
        p.graphs.insert(gid, Arc::new(g));
        let entry = EntryKey::Task(exp);
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![
                    EntryPort {
                        id: out_a,
                        name: "a".into(),
                        ty: ValueType::Int,
                    },
                    EntryPort {
                        id: out_b,
                        name: "b".into(),
                        ty: ValueType::Int,
                    },
                ],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        assert!(prep.bytecode().is_some());
        let mut host = FullDiffHost::default();
        host.specs.push(task_spec);
        let mut vm = ProgramInvocation::new_prepared(
            prep,
            entry,
            fixed_scope(),
            BTreeMap::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let r1 = vm.step(&mut host, 100);
        let InvocationState::Suspended(Suspension::HostTask { ticket, .. }) = r1.state else {
            panic!("expected HostTask suspension, got {:?}", r1.state);
        };
        // 首次提交非法 payload（第二输出类型不匹配），应失败且保持挂起态不污染状态
        let bad = vm.resume(ResumePayload::HostTask {
            ticket,
            result: Ok(BTreeMap::from([
                ("a".into(), Value::Int(42)),
                ("b".into(), Value::Str("not-an-int".into())),
            ])),
        });
        assert!(bad.is_err(), "非法第二输出必须被拒绝");
        assert!(matches!(
            vm.state(),
            InvocationState::Suspended(Suspension::HostTask { .. })
        ));
        // 重试提交合法 payload，应顺利完成并输出精确值
        vm.resume(ResumePayload::HostTask {
            ticket,
            result: Ok(BTreeMap::from([
                ("a".into(), Value::Int(42)),
                ("b".into(), Value::Int(99)),
            ])),
        })
        .expect("合法重试必须成功");
        let r2 = vm.step(&mut host, 100);
        let InvocationState::Completed(out) = r2.state else {
            panic!("expected completion, got {:?}", r2.state);
        };
        assert_eq!(out[&out_a], Value::Int(42));
        assert_eq!(out[&out_b], Value::Int(99));
    }
}

#[test]
fn round3_debug_watch_rejects_unwritten_pure_reg_and_invalid_input_pin() {
    let mut ids = SystemIdGenerator;
    let owner = fixed_owner();
    let gid: GraphId = ids.generate();
    let exp = ids.generate();
    let in_port: PortId = ids.generate();
    let out_port: PortId = ids.generate();

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "in_x",
        NodeKind::Input {
            name: in_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "c1",
        NodeKind::Const {
            value: Value::Int(7),
        },
    ));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));
    g.connect("in_x", "out", "add", "lhs").unwrap();
    g.connect("c1", "out", "add", "rhs").unwrap();
    g.connect("add", "sum", "ret", &out_port.to_string())
        .unwrap();
    g.connect_execution("begin", "then", "ret").unwrap();

    let mut p = CompiledProgram::new(owner);
    p.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Function(exp);
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![EntryPort {
                id: in_port,
                name: "x".into(),
                ty: ValueType::Int,
            }],
            outputs: vec![EntryPort {
                id: out_port,
                name: "y".into(),
                ty: ValueType::Int,
            }],
        },
    );
    let bp_begin = crate::SourceLocation {
        owner,
        graph: gid,
        node: Some(ids.generate()),
        pin: None,
        port: None,
    };
    let in_x_src = crate::SourceLocation {
        owner,
        graph: gid,
        node: Some(ids.generate()),
        pin: None,
        port: None,
    };
    let mut pin_in_out = in_x_src.clone();
    pin_in_out.pin = Some(ids.generate());
    let add_src = crate::SourceLocation {
        owner,
        graph: gid,
        node: Some(ids.generate()),
        pin: None,
        port: None,
    };
    let mut pin_add_sum = add_src.clone();
    pin_add_sum.pin = Some(ids.generate());

    p.sources
        .nodes
        .insert((gid, "begin".into()), bp_begin.clone());
    p.sources
        .debug_sources
        .insert((gid, "begin".into()), crate::DebugSourceKind::Authored);
    p.sources.nodes.insert((gid, "in_x".into()), in_x_src);
    p.sources.nodes.insert((gid, "add".into()), add_src);
    p.sources
        .pins
        .insert((gid, "in_x".into(), "out".into()), pin_in_out.clone());
    p.sources
        .pins
        .insert((gid, "add".into(), "sum".into()), pin_add_sum.clone());

    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    assert!(prep.bytecode().is_some());
    let mut host = FullDiffHost::default();
    let mut vm = ProgramInvocation::new_prepared(
        prep.clone(),
        entry,
        fixed_scope(),
        BTreeMap::from([(in_port, Value::Int(10))]),
        ExecutionLimits::default(),
    )
    .unwrap();
    vm.set_debug_policy(crate::DebugPolicy {
        breakpoints: vec![bp_begin],
        granularity: crate::DebugGranularity::Node,
        ..Default::default()
    })
    .unwrap();
    let step1 = vm.step(&mut host, 100);
    let InvocationState::DebugPaused(pause) = step1.state else {
        panic!("expected DebugPaused at begin, got {:?}", step1.state);
    };
    let fid = pause.cursor.frame;

    // 1. 合法的 Input.out 引脚在入帧后可读为 Cached(10)
    let ok_in = vm
        .debug_watch(pause.generation, fid, &pin_in_out, Default::default())
        .unwrap();
    assert_eq!(ok_in.state, crate::DebugPinState::Cached);
    assert_eq!(ok_in.value, Some(Value::Int(10)));

    // 2. 尚未求值的纯节点 `add.sum` 必须返回 NotEvaluated，不得把初始寄存器误报为 Cached
    let unw = vm
        .debug_watch(pause.generation, fid, &pin_add_sum, Default::default())
        .unwrap();
    assert_eq!(unw.state, crate::DebugPinState::NotEvaluated);

    // 3. 白盒验证 FastVm::read_debug_pin 对 Input 节点不存在的输出引脚返回 Unavailable
    let module = prep.bytecode().unwrap().clone();
    let mut fast = crate::vm::FastVm::new(
        prep,
        module,
        entry,
        fixed_scope(),
        BTreeMap::from([(in_port, Value::Int(10))]),
        ExecutionLimits::default(),
        crate::run_support::RunBudget::with_limits(ExecutionLimits::default()),
        0,
    )
    .unwrap();
    fast.enable_debug_tracking();
    let fast_fid = fast.collect_debug_frames(None)[0].frame;
    let (val, st) = fast
        .read_debug_pin(fast_fid, gid, "in_x", "nonexistent_pin", false, None)
        .unwrap();
    assert_eq!(val, None);
    assert_eq!(st, crate::DebugPinState::Unavailable);
}

#[test]
fn round3_timeline_extreme_time_rejects_non_advancing_precision() {
    let mut ids = SystemIdGenerator;
    let owner = fixed_owner();
    let gid: GraphId = ids.generate();
    let exp = ids.generate();

    // 构造 length = 2^50 秒的 Timeline，从 2^49 秒开始播放：f64 ULP > 1/60s，推进后 next_time == prev，
    // 必须显式报错拒绝而非无限重复调度。
    let def = Arc::new(blueprint_definition::TimelineDefinition {
        length: (1u64 << 50) as f64,
        looping: false,
        auto_play: false,
        use_last_keyframe: false,
        ignore_time_dilation: false,
        tracks: vec![],
    });
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "seq",
        NodeKind::FlowControl(FlowControl::Sequence {
            outputs: vec!["out_0".into(), "out_1".into()],
        }),
    ));
    g.add_node(Node::new(
        "t_hi",
        NodeKind::Const {
            value: Value::Float((1u64 << 49) as f64),
        },
    ));
    g.add_node(Node::new("tl", NodeKind::Timeline(def)));
    g.connect("t_hi", "out", "tl", "new_time").unwrap();
    g.connect_execution("begin", "then", "seq").unwrap();
    g.connect_execution_pin("seq", "out_0", "tl", "set_new_time")
        .unwrap();
    g.connect_execution_pin("seq", "out_1", "tl", "play")
        .unwrap();

    let mut p = CompiledProgram::new(owner);
    p.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Task(exp);
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    assert!(prep.bytecode().is_some());
    let mut host = FullDiffHost::default();
    let mut vm = ProgramInvocation::new_prepared(
        prep,
        entry,
        fixed_scope(),
        BTreeMap::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut saw_precision_fault = false;
    for _ in 0..8 {
        let r = vm.step(&mut host, 100);
        match r.state {
            InvocationState::Suspended(Suspension::Delay(_)) => {
                vm.resume(ResumePayload::DelayElapsed).unwrap();
            }
            InvocationState::Faulted(msg) => {
                assert!(
                    msg.contains("extreme time precision"),
                    "unexpected fault message: {msg}"
                );
                saw_precision_fault = true;
                break;
            }
            _ => {}
        }
    }
    assert!(
        saw_precision_fault,
        "极大时间 Timeline 无法前进时必须显式报错"
    );
}

#[test]
fn batch1_pure_call_without_effect_slot_demand_region_and_impure_never_replays() {
    let mut ids = SystemIdGenerator;
    let owner = fixed_owner();
    let gid_callee: GraphId = ids.generate();
    let gid_main: GraphId = ids.generate();
    let exp_pure = ids.generate();
    let exp_impure = ids.generate();
    let exp_main = ids.generate();
    let var_id: VariableId = ids.generate();

    // 被调函数：读变量后返回（分别以 Pure 与 Impure 两个导出入口注册）。
    let mut g_callee = Graph::new();
    g_callee.add_node(Node::new("b", NodeKind::BeginPlay));
    g_callee.add_node(Node::new(
        "gv",
        NodeKind::GetVariable {
            variable: var_id,
            ty: ValueType::Int,
        },
    ));
    let out_p: PortId = ids.generate();
    g_callee.add_node(Node::new(
        "r",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_p.to_string(), ValueType::Int)]),
        },
    ));
    g_callee.connect("gv", "out", "r", &out_p.to_string()).unwrap();
    g_callee.connect_execution("b", "then", "r").unwrap();

    // 主图：先串联无 effect_slot 的不纯 CallFunction 验证提交后绝不落在 DemandRegion，再在 Return 序言内调用纯函数。
    let mut g_main = Graph::new();
    g_main.add_node(Node::new("begin", NodeKind::BeginPlay));
    g_main.add_node(Node::new(
        "call_impure",
        NodeKind::CallFunction {
            export: exp_impure,
            purity: FunctionPurity::Impure,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::from([(out_p.to_string(), ValueType::Int)]),
        },
    ));
    g_main.add_node(Node::new(
        "call_pure",
        NodeKind::CallFunction {
            export: exp_pure,
            purity: FunctionPurity::Pure,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::from([(out_p.to_string(), ValueType::Int)]),
        },
    ));
    let main_out: PortId = ids.generate();
    g_main.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(main_out.to_string(), ValueType::Int)]),
        },
    ));
    g_main
        .connect("call_pure", &out_p.to_string(), "ret", &main_out.to_string())
        .unwrap();
    g_main
        .connect_execution("begin", "then", "call_impure")
        .unwrap();
    g_main
        .connect_execution("call_impure", "then", "ret")
        .unwrap();

    let mut p = CompiledProgram::new(owner);
    p.graphs.insert(gid_callee, Arc::new(g_callee));
    p.graphs.insert(gid_main, Arc::new(g_main));
    p.function_purities.insert(exp_pure, FunctionPurity::Pure);
    p.function_purities
        .insert(exp_impure, FunctionPurity::Impure);
    let main_entry = EntryKey::Function(exp_main);
    for exp in [exp_pure, exp_impure] {
        p.entries.insert(
            EntryKey::Function(exp),
            CompiledEntry {
                graph: gid_callee,
                node: "b".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_p,
                    name: "v".into(),
                    ty: ValueType::Int,
                }],
            },
        );
    }
    p.entries.insert(
        main_entry,
        CompiledEntry {
            graph: gid_main,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: main_out,
                name: "out".into(),
                ty: ValueType::Int,
            }],
        },
    );

    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    let bc = prep.bytecode().expect("必须编译为字节码");
    let main_chunk_idx = bc.chunk_index(main_entry).unwrap();
    let main_chunk = bc.chunk(main_chunk_idx);

    // 定位两条 CallFn 指令：第 1 条为无 effect_slot 的不纯调用，第 2 条为 Return 序言内的纯调用。
    let call_pcs: Vec<u32> = main_chunk
        .code
        .iter()
        .enumerate()
        .filter(|(_, ins)| ins.op == crate::vm::opcode::Opcode::CallFn)
        .map(|(pc, _)| pc as u32)
        .collect();
    assert_eq!(call_pcs.len(), 2);
    let impure_call_pc = call_pcs[0];
    let pure_call_pc = call_pcs[1];

    // 不纯调用执行前允许回滚纯序言，进入子帧后父帧 pc == impure_call_pc + 1 必须严格在 DemandRegion 之外，绝不重放。
    assert!(
        main_chunk.demand_region_start(impure_call_pc).is_some(),
        "不纯 CallFunction 执行前应允许回滚纯输入序言"
    );
    assert!(
        main_chunk.demand_region_start(impure_call_pc + 1).is_none(),
        "不纯 CallFunction 提交后（call_pc + 1）不得落在 DemandRegion 内"
    );
    // 纯调用在 Return 序言内，子帧执行期父帧 pc == pure_call_pc + 1 必须仍在 DemandRegion 内，支持 epoch 回滚重算。
    assert!(
        main_chunk.demand_region_start(pure_call_pc + 1).is_some(),
        "纯 CallFunction 子帧挂起期父帧 pc == call_pc + 1 必须在 DemandRegion 内"
    );
}

#[test]
fn batch1_timeline_sampling_failure_leaves_persistent_flow_state_unchanged() {
    #[derive(Default)]
    struct PersistentFlowHost {
        inner: FullDiffHost,
        states: BTreeMap<(GraphId, String), crate::FlowNodeState>,
    }

    impl Host for PersistentFlowHost {
        fn variable_get(
            &mut self,
            scope: &InvocationScope,
            variable: VariableId,
        ) -> Result<Value, String> {
            self.inner.variable_get(scope, variable)
        }
        fn variable_set(
            &mut self,
            scope: &InvocationScope,
            variable: VariableId,
            value: Value,
        ) -> Result<(), String> {
            self.inner.variable_set(scope, variable, value)
        }
        fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
            self.inner.self_value(scope)
        }
        fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
            self.inner.operation_spec(operation)
        }
        fn state_epoch(&self, scope: &InvocationScope) -> u64 {
            self.inner.state_epoch(scope)
        }
        fn query(
            &mut self,
            scope: &InvocationScope,
            call: &EffectCallId,
            operation: HostOperation,
            arguments: HostValues,
        ) -> Result<HostValues, String> {
            self.inner.query(scope, call, operation, arguments)
        }
        fn command(
            &mut self,
            scope: &InvocationScope,
            call: &EffectCallId,
            operation: HostOperation,
            arguments: HostValues,
        ) -> Result<HostValues, String> {
            self.inner.command(scope, call, operation, arguments)
        }
        fn begin_task(
            &mut self,
            scope: &InvocationScope,
            call: &EffectCallId,
            operation: HostOperation,
            arguments: HostValues,
        ) -> Result<HostTaskHandle, String> {
            self.inner.begin_task(scope, call, operation, arguments)
        }
        fn flow_state(
            &mut self,
            _scope: &InvocationScope,
            graph: GraphId,
            node_id: &str,
        ) -> Result<Option<&mut crate::FlowNodeState>, String> {
            Ok(Some(
                self.states.entry((graph, node_id.to_owned())).or_default(),
            ))
        }
    }

    let mut ids = SystemIdGenerator;
    let owner = fixed_owner();
    let gid: GraphId = ids.generate();
    let exp = ids.generate();

    // 构造含非有限值（f64::INFINITY）的 Float 轨道，触发采样报错。
    let def = Arc::new(TimelineDefinition {
        length: 1.0,
        use_last_keyframe: false,
        auto_play: false,
        looping: false,
        ignore_time_dilation: false,
        tracks: vec![TimelineTrack {
            id: "bad".into(),
            name: "Bad".into(),
            kind: TimelineTrackKind::Float {
                keys: vec![
                    TimelineFloatKey::linear(0.0, f64::INFINITY),
                    TimelineFloatKey::linear(1.0, 1.0),
                ],
            },
        }],
    });
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new("tl", NodeKind::Timeline(def)));
    g.add_node(Node::new("print", NodeKind::PrintString));
    g.connect("tl", "bad", "print", "in").unwrap();
    g.connect_execution("begin", "then", "tl").unwrap();
    g.connect_execution("tl", "update", "print").unwrap();

    let mut p = CompiledProgram::new(owner);
    p.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Task(exp);
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );

    let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
    assert!(prep.bytecode().is_some());
    let mut host = PersistentFlowHost::default();
    let mut vm = ProgramInvocation::new_prepared(
        prep,
        entry,
        fixed_scope(),
        BTreeMap::new(),
        ExecutionLimits::default(),
    )
    .unwrap();

    let res = vm.step(&mut host, 100);
    assert!(
        matches!(res.state, InvocationState::Faulted(_)),
        "非有限轨道采样必须 Fault，实际: {:?}",
        res.state
    );
    let saved = host.states.get(&(gid, "tl".to_owned())).unwrap();
    assert!(
        !saved.timeline_playing && saved.timeline_generation == 0 && saved.timeline_time() == 0.0,
        "Timeline 采样失败不得留下半提交持久播放状态: {saved:?}"
    );
}

#[test]
fn batch1_eval_math_expr_strict_budget_and_foreach_slice_1_diff() {
    let mut ids = SequenceIdGenerator::new(880_000);
    let owner = fixed_owner();

    // 1. EvalMathExpr 严格受全局预算上限约束，真实分批租借不超卖、不残留未结欠款。
    {
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let out_port: PortId = ids.generate();
        let expr = MathExpression::parse(
            "length(vector(1, 2, 3) + vector(4, 5, 6) + vector(7, 8, 9) + vector(10, 11, 12))",
        )
        .unwrap();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new("me", NodeKind::MathExpression(Arc::new(expr))));
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_port.to_string(), ValueType::Float)]),
            },
        ));
        g.connect("me", "result", "ret", &out_port.to_string())
            .unwrap();
        g.connect_execution("begin", "then", "ret").unwrap();

        let mut p = CompiledProgram::new(owner);
        p.graphs.insert(gid, Arc::new(g));
        let entry = EntryKey::Function(exp);
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_port,
                    name: "y".into(),
                    ty: ValueType::Float,
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        let mut host = FullDiffHost::default();
        let budget_cap = 5usize;
        let mut vm = ProgramInvocation::new_prepared(
            prep,
            entry,
            fixed_scope(),
            BTreeMap::new(),
            ExecutionLimits {
                steps: budget_cap as u64,
                ..ExecutionLimits::default()
            },
        )
        .unwrap();
        let mut total = 0u32;
        for _ in 0..16 {
            let r = vm.step(&mut host, 1);
            total += r.steps_consumed;
            if matches!(
                r.state,
                InvocationState::Faulted(_) | InvocationState::Completed(_)
            ) {
                break;
            }
        }
        assert!(
            (total as usize) <= budget_cap,
            "EvalMathExpr 真实租借消耗不得突破预算上限 {budget_cap}，实际 {total}"
        );
    }

    // 2. ForEach 在 slice_steps = 1 极小切片下不越界借全局步数，且与旧引擎对拍一致。
    {
        let gid_main: GraphId = ids.generate();
        let gid_body: GraphId = ids.generate();
        let exp_main = ids.generate();
        let exp_body = ids.generate();
        let def_source = crate::DefinitionSourceKey {
            resource: crate::FrozenResourceRef {
                project: owner.project,
                resource: owner.resource,
                kind: crate::ResourceKind::Scene,
                version: crate::ResourceVersion::Published {
                    revision: ids.next_raw(),
                },
            },
            definition: owner.definition,
        };
        let arr_ty = TypeKey {
            source: TypeSource::Definition(def_source),
            id: ids.generate(),
        };
        let sum_var: VariableId = ids.generate();
        let item_port: PortId = ids.generate();
        let idx_port: PortId = ids.generate();
        let out_port: PortId = ids.generate();

        let mut g_body = Graph::new();
        g_body.add_node(Node::new("b", NodeKind::BeginPlay));
        g_body.add_node(Node::new(
            "item_param",
            NodeKind::Input {
                name: item_port.to_string(),
                ty: ValueType::Int,
            },
        ));
        g_body.add_node(Node::new(
            "gv",
            NodeKind::GetVariable {
                variable: sum_var,
                ty: ValueType::Int,
            },
        ));
        g_body.add_node(Node::new("add", NodeKind::Add));
        g_body.add_node(Node::new(
            "sv",
            NodeKind::SetVariable {
                variable: sum_var,
                ty: ValueType::Int,
            },
        ));
        g_body.connect("gv", "out", "add", "lhs").unwrap();
        g_body.connect("item_param", "out", "add", "rhs").unwrap();
        g_body.connect("add", "sum", "sv", "value").unwrap();
        g_body.connect_execution("b", "then", "sv").unwrap();

        let mut g_main = Graph::new();
        g_main.add_node(Node::new("begin", NodeKind::BeginPlay));
        for (idx, val) in [10i64, 20, 30].into_iter().enumerate() {
            g_main.add_node(Node::new(
                format!("c{idx}"),
                NodeKind::Const {
                    value: Value::Int(val),
                },
            ));
        }
        g_main.add_node(Node::new(
            "mk",
            NodeKind::ArrayMake {
                ty: arr_ty.clone(),
                element: ValueType::Int,
                count: 3,
            },
        ));
        for idx in 0..3 {
            let src = format!("c{idx}");
            let pin = format!("item{idx}");
            g_main.connect(&src, "out", "mk", &pin).unwrap();
        }
        g_main.add_node(Node::new(
            "fe",
            NodeKind::ForEach {
                ty: arr_ty.clone(),
                body: EntryKey::Function(exp_body),
            },
        ));
        g_main.add_node(Node::new(
            "gv_end",
            NodeKind::GetVariable {
                variable: sum_var,
                ty: ValueType::Int,
            },
        ));
        g_main.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
            },
        ));
        g_main.connect("mk", "out", "fe", "array").unwrap();
        g_main
            .connect("gv_end", "out", "ret", &out_port.to_string())
            .unwrap();
        g_main.connect_execution("begin", "then", "fe").unwrap();
        g_main.connect_execution("fe", "completed", "ret").unwrap();

        let mut p = CompiledProgram::new(owner);
        p.definition_source = Some(def_source);
        p.types.insert(
            arr_ty,
            CompiledTypeDeclaration::Array {
                element: ValueType::Int,
                max_items: 8,
                element_numeric: None,
            },
        );
        p.graphs.insert(gid_main, Arc::new(g_main));
        p.graphs.insert(gid_body, Arc::new(g_body));
        let main_entry = EntryKey::Function(exp_main);
        p.entries.insert(
            EntryKey::Function(exp_body),
            CompiledEntry {
                graph: gid_body,
                node: "b".into(),
                inputs: vec![
                    EntryPort {
                        id: item_port,
                        name: "item".into(),
                        ty: ValueType::Int,
                    },
                    EntryPort {
                        id: idx_port,
                        name: "index".into(),
                        ty: ValueType::Int,
                    },
                ],
                outputs: vec![],
            },
        );
        p.entries.insert(
            main_entry,
            CompiledEntry {
                graph: gid_main,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_port,
                    name: "sum".into(),
                    ty: ValueType::Int,
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        assert!(prep.bytecode().is_some());
        let mut init_host = FullDiffHost::default();
        init_host.vars.insert(sum_var, Value::Int(0));
        let mut h_vm = init_host.clone();
        let mut h_leg = init_host;
        let mut vm = ProgramInvocation::new_prepared(
            prep.clone(),
            main_entry,
            fixed_scope(),
            BTreeMap::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut leg = ProgramInvocation::new_prepared_legacy(
            prep,
            main_entry,
            fixed_scope(),
            BTreeMap::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let s_vm = loop {
            let r = vm.step(&mut h_vm, 1);
            if !matches!(r.state, InvocationState::Yielded | InvocationState::Ready) {
                break r.state;
            }
        };
        let s_leg = loop {
            let r = leg.step(&mut h_leg, 1);
            if !matches!(r.state, InvocationState::Yielded | InvocationState::Ready) {
                break r.state;
            }
        };
        assert_eq!(s_vm, s_leg);
        assert_eq!(h_vm.vars.get(&sum_var), Some(&Value::Int(60)));
    }
}

#[test]
fn batch1_array_make_preflights_before_clone_and_format_text_dedups_aliased_string_reg() {
    let mut ids = SequenceIdGenerator::new(890_000);
    let owner = fixed_owner();

    // 1. ArrayMake 预算不足时必须在任何克隆/构造前拒绝（composite_copy_attempts == 0）。
    {
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let def_source = crate::DefinitionSourceKey {
            resource: crate::FrozenResourceRef {
                project: owner.project,
                resource: owner.resource,
                kind: crate::ResourceKind::Scene,
                version: crate::ResourceVersion::Published {
                    revision: ids.next_raw(),
                },
            },
            definition: owner.definition,
        };
        let arr_ty = TypeKey {
            source: TypeSource::Definition(def_source),
            id: ids.generate(),
        };
        let out_port: PortId = ids.generate();
        let big_str = "x".repeat(32 * 1024);
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "s",
            NodeKind::Const {
                value: Value::Str(big_str),
            },
        ));
        g.add_node(Node::new(
            "mk",
            NodeKind::ArrayMake {
                ty: arr_ty.clone(),
                element: ValueType::Str,
                count: 4,
            },
        ));
        for i in 0..4 {
            let pin = format!("item{i}");
            g.connect("s", "out", "mk", &pin).unwrap();
        }
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_port.to_string(), ValueType::Typed(arr_ty.clone()))]),
            },
        ));
        g.connect("mk", "out", "ret", &out_port.to_string()).unwrap();
        g.connect_execution("begin", "then", "ret").unwrap();

        let mut p = CompiledProgram::new(owner);
        p.definition_source = Some(def_source);
        p.types.insert(
            arr_ty.clone(),
            CompiledTypeDeclaration::Array {
                element: ValueType::Str,
                max_items: 8,
                element_numeric: None,
            },
        );
        p.graphs.insert(gid, Arc::new(g));
        let entry = EntryKey::Function(exp);
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_port,
                    name: "arr".into(),
                    ty: ValueType::Typed(arr_ty),
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        assert!(prep.bytecode().is_some());
        let mut host = FullDiffHost::default();
        // 给足够初始化与根帧保留字节，但严格小于 4 × 32 KiB 的数组构造预算。
        let mut vm = ProgramInvocation::new_prepared(
            prep,
            entry,
            fixed_scope(),
            BTreeMap::new(),
            ExecutionLimits {
                retained_bytes: 64 * 1024,
                ..ExecutionLimits::default()
            },
        )
        .unwrap();
        crate::controlled_value::reset_composite_copy_attempts();
        let res = vm.step(&mut host, 100);
        assert!(
            matches!(res.state, InvocationState::Faulted(_)),
            "ArrayMake 预算不足必须 Fault，实际: {:?}",
            res.state
        );
        assert_eq!(
            crate::controlled_value::composite_copy_attempts(),
            0,
            "ArrayMake 预算预检失败前不得触发任何元素复制"
        );
    }

    // 2. FormatText 同一大字符串寄存器被 16 个占位符别名引用时，直接零拷贝借用并去重，不放大临时内存。
    {
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let out_port: PortId = ids.generate();
        let padded_num = format!("{}1", " ".repeat(200_000));
        let template: String = (0..16).map(|i| format!("{{{i}:.0}}")).collect();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "tpl",
            NodeKind::Const {
                value: Value::Str(template),
            },
        ));
        g.add_node(Node::new(
            "big",
            NodeKind::Const {
                value: Value::Str(padded_num),
            },
        ));
        g.add_node(Node::new("fmt", NodeKind::FormatText { arguments: 16 }));
        g.connect("tpl", "out", "fmt", "format").unwrap();
        for i in 0..16 {
            let pin = format!("arg{i}");
            g.connect("big", "out", "fmt", &pin).unwrap();
        }
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_port.to_string(), ValueType::Str)]),
            },
        ));
        g.connect("fmt", "out", "ret", &out_port.to_string()).unwrap();
        g.connect_execution("begin", "then", "ret").unwrap();

        let mut p = CompiledProgram::new(owner);
        p.graphs.insert(gid, Arc::new(g));
        let entry = EntryKey::Function(exp);
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: out_port,
                    name: "text".into(),
                    ty: ValueType::Str,
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        assert!(prep.bytecode().is_some());
        let mut host = FullDiffHost::default();
        let mut vm = ProgramInvocation::new_prepared(
            prep,
            entry,
            fixed_scope(),
            BTreeMap::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let res = vm.step(&mut host, 100);
        match res.state {
            InvocationState::Completed(vals) => {
                assert_eq!(vals.get(&out_port), Some(&Value::Str("1".repeat(16))));
            }
            other => panic!("FormatText 别名引用大字符串寄存器应成功完成，实际: {other:?}"),
        }
    }
}

#[test]
fn batch2_debug_watch_and_snapshot_agree_on_untracked_temp_regs_and_print_string_channels() {
    let mut ids = SequenceIdGenerator::new(895_000);
    let owner = fixed_owner();

    // 1. 未开启写入追踪的帧（模拟中途动态附加）：入口参数可读 Cached，
    //    但未求值的临时寄存器在 Watch 与 Snapshot 中均不得误报 Cached。
    {
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let in_port: PortId = ids.generate();
        let out_port: PortId = ids.generate();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "in_x",
            NodeKind::Input {
                name: in_port.to_string(),
                ty: ValueType::Int,
            },
        ));
        g.add_node(Node::new("c1", NodeKind::Const { value: Value::Int(1) }));
        g.add_node(Node::new("add", NodeKind::Add));
        g.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
            },
        ));
        g.connect("in_x", "out", "add", "lhs").unwrap();
        g.connect("c1", "out", "add", "rhs").unwrap();
        g.connect("add", "sum", "ret", &out_port.to_string())
            .unwrap();
        g.connect_execution("begin", "then", "ret").unwrap();

        let mut p = CompiledProgram::new(owner);
        p.graphs.insert(gid, Arc::new(g));
        let entry = EntryKey::Function(exp);
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![EntryPort {
                    id: in_port,
                    name: "x".into(),
                    ty: ValueType::Int,
                }],
                outputs: vec![EntryPort {
                    id: out_port,
                    name: "out".into(),
                    ty: ValueType::Int,
                }],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        let module = prep.bytecode().expect("bytecode compiled").clone();
        let limits = ExecutionLimits::default();
        let budget = crate::run_support::RunBudget::with_limits(limits.clone());
        let mut fast = crate::vm::FastVm::new(
            prep,
            module,
            entry,
            fixed_scope(),
            BTreeMap::from([(in_port, Value::Int(42))]),
            limits,
            budget,
            0,
        )
        .unwrap();
        // 模拟已经步进过，中途动态附加调试（reg_written_tracked 保持 false）。
        fast.stepped = true;
        fast.enable_debug_tracking();
        let frames = fast.collect_debug_frames(None);
        assert_eq!(frames.len(), 1);
        // 入口参数槽可读 Cached。
        let (in_val, in_state) = fast
            .read_debug_pin(frames[0].frame, gid, "in_x", "out", false, None)
            .unwrap();
        assert_eq!(in_state, crate::DebugPinState::Cached);
        assert_eq!(in_val, Some(Value::Int(42)));
        // 未求值的纯临时引脚（ret 的输入绑定于临时寄存器）Watch 必须报 NotEvaluated，
        // 且 Snapshot temporaries 也不得暴露该未求值临时寄存器。
        let (_, ret_in_state) = fast
            .read_debug_pin(
                frames[0].frame,
                gid,
                "ret",
                &out_port.to_string(),
                true,
                None,
            )
            .unwrap();
        assert_eq!(
            ret_in_state,
            crate::DebugPinState::NotEvaluated,
            "未追踪帧的临时寄存器不得误报 Cached"
        );
        assert!(
            !frames[0]
                .temporaries
                .iter()
                .any(|(name, _, _)| name == &out_port.to_string()),
            "Snapshot 与 Watch 必须一致，不得暴露未求值临时寄存器"
        );
    }

    // 2. PrintString 屏幕与日志通道均关闭时，不得因大消息正文虚扣 2×len retained 预算而失败。
    {
        let gid: GraphId = ids.generate();
        let exp = ids.generate();
        let mut g = Graph::new();
        g.add_node(Node::new("begin", NodeKind::BeginPlay));
        g.add_node(Node::new(
            "msg",
            NodeKind::Const {
                value: Value::Str("M".repeat(24 * 1024)),
            },
        ));
        g.add_node(Node::new(
            "off",
            NodeKind::Const {
                value: Value::Bool(false),
            },
        ));
        g.add_node(Node::new(
            "col",
            NodeKind::Const {
                value: Value::Color([1.0, 1.0, 1.0, 1.0]),
            },
        ));
        g.add_node(Node::new(
            "dur",
            NodeKind::Const {
                value: Value::Float(1.0),
            },
        ));
        g.add_node(Node::new(
            "key",
            NodeKind::Const {
                value: Value::Name(String::new()),
            },
        ));
        g.add_node(Node::new("ps", NodeKind::PrintString));
        g.connect("msg", "out", "ps", "in").unwrap();
        g.connect("off", "out", "ps", "print_to_screen").unwrap();
        g.connect("off", "out", "ps", "print_to_log").unwrap();
        g.connect("col", "out", "ps", "text_color").unwrap();
        g.connect("dur", "out", "ps", "duration").unwrap();
        g.connect("key", "out", "ps", "key").unwrap();
        g.connect_execution("begin", "then", "ps").unwrap();

        let mut p = CompiledProgram::new(owner);
        p.graphs.insert(gid, Arc::new(g));
        let entry = EntryKey::Task(exp);
        p.entries.insert(
            entry,
            CompiledEntry {
                graph: gid,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        let prep = PreparedProgram::prepare(Arc::new(p)).unwrap();
        assert!(prep.bytecode().is_some());
        let mut host = FullDiffHost::default();
        // 预算足以初始化帧，但明显小于 2 × 24 KiB（若双关通道仍虚扣则会 Fault）。
        let mut vm = ProgramInvocation::new_prepared(
            prep,
            entry,
            fixed_scope(),
            BTreeMap::new(),
            ExecutionLimits {
                retained_bytes: 32 * 1024,
                ..ExecutionLimits::default()
            },
        )
        .unwrap();
        let res = vm.step(&mut host, 100);
        assert!(
            matches!(res.state, InvocationState::Completed(_)),
            "PrintString 双通道关闭时不应虚扣 2×len 预算，实际: {:?}",
            res.state
        );
        assert!(host.messages.is_empty());
    }
}
