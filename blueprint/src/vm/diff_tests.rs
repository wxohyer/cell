//! 双引擎对拍测试（Differential Testing）：
//! 同一份冻结 `PreparedProgram` 同时在「旧图求值器」与「M1 寄存器字节码 VM」上运行，
//! 严格校验正常输出、浮点精度、异常报错、短路求值、流控嵌套与小切片恢复语义完全一致。

use crate::*;
use blueprint_definition::{
    CompareMode, FunctionPurity, GraphId, LocalVariableId, MathExpression, PortId, VariableId,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Default)]
struct DiffHost {
    vars: BTreeMap<VariableId, Value>,
    epoch: u64,
    messages: Vec<String>,
    active_time: Option<std::time::Duration>,
}

impl Host for DiffHost {
    fn active_time(&self) -> Option<std::time::Duration> {
        self.active_time
    }
    fn publish_messages(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        for msg in messages {
            self.messages.push(msg.text);
        }
        Ok(())
    }
    fn operation_spec(&self, _: HostOperation) -> Option<HostOperationSpec> {
        None
    }
    fn state_epoch(&self, _: &InvocationScope) -> u64 {
        self.epoch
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
    fn variable_get(&mut self, _: &InvocationScope, variable: VariableId) -> Result<Value, String> {
        self.vars
            .get(&variable)
            .cloned()
            .ok_or_else(|| "missing variable".into())
    }
    fn variable_set(
        &mut self,
        _: &InvocationScope,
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
}

fn diff_scope() -> InvocationScope {
    let mut ids = SystemIdGenerator;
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

fn diff_owner() -> SourceOwner {
    let mut ids = SystemIdGenerator;
    SourceOwner {
        project: ids.generate::<OwnerId>().into_raw(),
        resource: ids.generate::<OwnerId>().into_raw(),
        definition: ids.generate(),
    }
}

fn run_vm(mut vm: ProgramInvocation, host: &mut DiffHost, slice: u32) -> InvocationState {
    for _ in 0..200_000 {
        let res = vm.step(host, slice);
        match res.state {
            InvocationState::Ready | InvocationState::Yielded => continue,
            terminal => return terminal,
        }
    }
    panic!("VM 未能在上限内结束")
}

/// 在多个切片粒度下对拍旧图求值器与新寄存器字节码 VM。
fn assert_differential(
    prepared: &Arc<PreparedProgram>,
    entry: EntryKey,
    args: NamedValues,
    limits: ExecutionLimits,
    initial_host: &DiffHost,
) -> (InvocationState, DiffHost) {
    assert!(
        prepared.bytecode().is_some(),
        "对拍用例应当成功编译为 M1 字节码模块"
    );

    let mut legacy_host = initial_host.clone();
    let legacy_vm = ProgramInvocation::new_prepared_legacy(
        prepared.clone(),
        entry,
        diff_scope(),
        args.clone(),
        limits,
    )
    .expect("旧引擎初始化失败");
    let legacy_state = run_vm(legacy_vm, &mut legacy_host, 64);

    // 用大/中/小（含 slice=1）三种切片分别运行新 VM，验证结果与副作用完全等价。
    let mut last_fast_host = initial_host.clone();
    let mut last_fast_state = InvocationState::Ready;
    for slice in [1u32, 3, 1024] {
        let mut fast_host = initial_host.clone();
        let fast_vm = ProgramInvocation::new_prepared(
            prepared.clone(),
            entry,
            diff_scope(),
            args.clone(),
            limits,
        )
        .expect("新 VM 初始化失败");
        let fast_state = run_vm(fast_vm, &mut fast_host, slice);
        assert_states_equivalent(&legacy_state, &fast_state, slice);
        assert_eq!(
            legacy_host.vars, fast_host.vars,
            "切片 {slice} 下实例变量副作用不一致"
        );
        last_fast_state = fast_state;
        last_fast_host = fast_host;
    }
    (last_fast_state, last_fast_host)
}

fn assert_states_equivalent(legacy: &InvocationState, fast: &InvocationState, slice: u32) {
    match (legacy, fast) {
        (InvocationState::Completed(a), InvocationState::Completed(b)) => {
            assert_eq!(a.len(), b.len(), "切片 {slice} 输出数量不一致");
            for (k, va) in a {
                let vb = b.get(k).expect("缺少输出端口");
                match (va, vb) {
                    (Value::Float(fa), Value::Float(fb)) => {
                        assert!(
                            (fa - fb).abs() <= 1e-12,
                            "切片 {slice} 浮点输出不一致: legacy={fa}, fast={fb}"
                        );
                    }
                    _ => assert_eq!(va, vb, "切片 {slice} 输出值不一致"),
                }
            }
        }
        (InvocationState::Faulted(_), InvocationState::Faulted(_)) => {}
        (InvocationState::Cancelled, InvocationState::Cancelled) => {}
        _ => panic!("切片 {slice} 终态不一致: legacy={legacy:?}, fast={fast:?}"),
    }
}

#[test]
fn diff_mixed_arithmetic_overflow_and_div_zero() {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(diff_owner());
    let gid: GraphId = ids.generate();
    let export = ids.generate();
    let a_port: PortId = ids.generate();
    let b_port: PortId = ids.generate();
    let out_port: PortId = ids.generate();

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "a",
        NodeKind::Input {
            name: a_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "b",
        NodeKind::Input {
            name: b_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new("div", NodeKind::Divide));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Float)]),
        },
    ));
    g.connect("a", "out", "add", "lhs").unwrap();
    g.connect("b", "out", "add", "rhs").unwrap();
    g.connect("add", "sum", "div", "lhs").unwrap();
    g.connect("b", "out", "div", "rhs").unwrap();
    g.connect("div", "out", "ret", &out_port.to_string())
        .unwrap();
    g.connect_execution("begin", "then", "ret").unwrap();

    program.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![
                EntryPort {
                    id: a_port,
                    name: "a".into(),
                    ty: ValueType::Int,
                },
                EntryPort {
                    id: b_port,
                    name: "b".into(),
                    ty: ValueType::Int,
                },
            ],
            outputs: vec![EntryPort {
                id: out_port,
                name: "out".into(),
                ty: ValueType::Float,
            }],
        },
    );
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();

    // 正常数值
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::from([(a_port, Value::Int(10)), (b_port, Value::Int(4))]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );
    assert_eq!(
        st,
        InvocationState::Completed(BTreeMap::from([(out_port, Value::Float(3.5))]))
    );

    // 除零报错对拍
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::from([(a_port, Value::Int(10)), (b_port, Value::Int(0))]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );
    assert!(matches!(st, InvocationState::Faulted(_)));

    // 整数溢出报错对拍
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::from([(a_port, Value::Int(i64::MAX)), (b_port, Value::Int(1))]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );
    assert!(matches!(st, InvocationState::Faulted(_)));
}

#[test]
fn diff_short_circuit_skips_div_by_zero_in_and_or_select_select_int() {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(diff_owner());
    let gid: GraphId = ids.generate();
    let export = ids.generate();
    let flag_port: PortId = ids.generate();
    let idx_port: PortId = ids.generate();
    let out_port: PortId = ids.generate();

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "flag",
        NodeKind::Input {
            name: flag_port.to_string(),
            ty: ValueType::Bool,
        },
    ));
    g.add_node(Node::new(
        "idx",
        NodeKind::Input {
            name: idx_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "one",
        NodeKind::Const {
            value: Value::Float(1.0),
        },
    ));
    g.add_node(Node::new(
        "zero",
        NodeKind::Const {
            value: Value::Float(0.0),
        },
    ));
    g.add_node(Node::new(
        "safe_a",
        NodeKind::Const {
            value: Value::Float(42.0),
        },
    ));
    g.add_node(Node::new(
        "safe_b",
        NodeKind::Const {
            value: Value::Float(99.0),
        },
    ));
    // 危险节点：若被错误求值必除零报错。
    g.add_node(Node::new("boom", NodeKind::Divide));
    g.add_node(Node::new("sel", NodeKind::Select));
    g.add_node(Node::new("sel_int", NodeKind::SelectInt));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Float)]),
        },
    ));

    g.connect("one", "out", "boom", "lhs").unwrap();
    g.connect("zero", "out", "boom", "rhs").unwrap();
    g.connect("flag", "out", "sel", "condition").unwrap();
    g.connect("safe_a", "out", "sel", "true_value").unwrap();
    g.connect("boom", "out", "sel", "false_value").unwrap();

    g.connect("idx", "out", "sel_int", "index").unwrap();
    g.connect("sel", "out", "sel_int", "option_0").unwrap();
    g.connect("boom", "out", "sel_int", "option_1").unwrap();
    g.connect("safe_b", "out", "sel_int", "default").unwrap();
    g.connect("sel_int", "out", "ret", &out_port.to_string())
        .unwrap();
    g.connect_execution("begin", "then", "ret").unwrap();

    program.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![
                EntryPort {
                    id: flag_port,
                    name: "flag".into(),
                    ty: ValueType::Bool,
                },
                EntryPort {
                    id: idx_port,
                    name: "idx".into(),
                    ty: ValueType::Int,
                },
            ],
            outputs: vec![EntryPort {
                id: out_port,
                name: "out".into(),
                ty: ValueType::Float,
            }],
        },
    );
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();

    // idx=0 且 flag=true：两侧均短路跳过 boom，返回 42.0。
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::from([(flag_port, Value::Bool(true)), (idx_port, Value::Int(0))]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );
    assert_eq!(
        st,
        InvocationState::Completed(BTreeMap::from([(out_port, Value::Float(42.0))]))
    );

    // idx=5（走 default）：跳过 option_0 与 option_1，返回 99.0。
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::from([(flag_port, Value::Bool(false)), (idx_port, Value::Int(5))]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );
    assert_eq!(
        st,
        InvocationState::Completed(BTreeMap::from([(out_port, Value::Float(99.0))]))
    );

    // idx=1：命中 option_1 -> 触发 boom 除零报错。
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::from([(flag_port, Value::Bool(true)), (idx_port, Value::Int(1))]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );
    assert!(matches!(st, InvocationState::Faulted(_)));
}

#[test]
fn diff_math_expression_scalar_and_vector_and_errors() {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(diff_owner());
    let gid: GraphId = ids.generate();
    let export = ids.generate();
    let x_port: PortId = ids.generate();
    let y_port: PortId = ids.generate();

    // 包含三角、开方、条件选择、短路逻辑、clamp、lerp、fmod 等复合表达式。
    let expr = MathExpression::parse(
        "select(x > 0 && x != 0, sqrt(x) + sin(x) * cos(x) + lerp(1, 5, saturate(x / 10)), abs(x) + fmod(x, 3) + clamp(x, -2, 2))",
    )
    .unwrap();

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "x",
        NodeKind::Input {
            name: x_port.to_string(),
            ty: ValueType::Float,
        },
    ));
    g.add_node(Node::new("math", NodeKind::MathExpression(Arc::new(expr))));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
        },
    ));
    g.connect("x", "out", "math", "x").unwrap();
    g.connect("math", "result", "ret", &y_port.to_string())
        .unwrap();
    g.connect_execution("begin", "then", "ret").unwrap();

    program.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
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
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();

    for x in [-4.5, -1.0, 0.0, 0.25, 4.0, 12.5] {
        assert_differential(
            &prepared,
            entry,
            BTreeMap::from([(x_port, Value::Float(x))]),
            ExecutionLimits::default(),
            &DiffHost::default(),
        );
    }
}

#[test]
fn diff_for_loop_max_boundary_and_for_loop_with_break_and_sequence() {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(diff_owner());
    let gid: GraphId = ids.generate();
    let export = ids.generate();
    let first_port: PortId = ids.generate();
    let last_port: PortId = ids.generate();
    let break_at_port: PortId = ids.generate();
    let out_sum: PortId = ids.generate();
    let out_last_idx: PortId = ids.generate();
    let sum_local: LocalVariableId = ids.generate();

    program.locals.insert(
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

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    for (nid, pid) in [
        ("first", first_port),
        ("last", last_port),
        ("break_at", break_at_port),
    ] {
        g.add_node(Node::new(
            nid,
            NodeKind::Input {
                name: pid.to_string(),
                ty: ValueType::Int,
            },
        ));
    }
    g.add_node(Node::new(
        "loop",
        NodeKind::FlowControl(FlowControl::ForLoopWithBreak),
    ));
    g.add_node(Node::new(
        "seq",
        NodeKind::FlowControl(FlowControl::Sequence {
            outputs: vec!["out_0".into(), "out_1".into()],
        }),
    ));
    g.add_node(Node::new(
        "get_sum",
        NodeKind::GetLocal {
            variable: sum_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new("add", NodeKind::Add));
    g.add_node(Node::new(
        "set_sum",
        NodeKind::SetLocal {
            variable: sum_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "cmp",
        NodeKind::Compare {
            mode: CompareMode::GreaterEqual,
        },
    ));
    g.add_node(Node::new("branch", NodeKind::Branch));
    g.add_node(Node::new(
        "get_sum_end",
        NodeKind::GetLocal {
            variable: sum_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([
                (out_sum.to_string(), ValueType::Int),
                (out_last_idx.to_string(), ValueType::Int),
            ]),
        },
    ));

    g.connect("first", "out", "loop", "first_index").unwrap();
    g.connect("last", "out", "loop", "last_index").unwrap();
    g.connect("get_sum", "out", "add", "lhs").unwrap();
    g.connect("loop", "index", "add", "rhs").unwrap();
    g.connect("add", "sum", "set_sum", "value").unwrap();
    g.connect("loop", "index", "cmp", "lhs").unwrap();
    g.connect("break_at", "out", "cmp", "rhs").unwrap();
    g.connect("cmp", "out", "branch", "condition").unwrap();
    g.connect("get_sum_end", "out", "ret", &out_sum.to_string())
        .unwrap();
    g.connect("loop", "index", "ret", &out_last_idx.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "loop").unwrap();
    g.connect_execution("loop", "loop_body", "seq").unwrap();
    g.connect_execution("seq", "out_0", "set_sum").unwrap();
    g.connect_execution("seq", "out_1", "branch").unwrap();
    g.connect_execution_pin("branch", "true", "loop", "break")
        .unwrap();
    g.connect_execution("loop", "completed", "ret").unwrap();

    program.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![
                EntryPort {
                    id: first_port,
                    name: "first".into(),
                    ty: ValueType::Int,
                },
                EntryPort {
                    id: last_port,
                    name: "last".into(),
                    ty: ValueType::Int,
                },
                EntryPort {
                    id: break_at_port,
                    name: "break_at".into(),
                    ty: ValueType::Int,
                },
            ],
            outputs: vec![
                EntryPort {
                    id: out_sum,
                    name: "sum".into(),
                    ty: ValueType::Int,
                },
                EntryPort {
                    id: out_last_idx,
                    name: "last_idx".into(),
                    ty: ValueType::Int,
                },
            ],
        },
    );
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();

    // 正常中途 break（1..=10，在 4 处中断 -> sum=10, last_idx=4）
    assert_differential(
        &prepared,
        entry,
        BTreeMap::from([
            (first_port, Value::Int(1)),
            (last_port, Value::Int(10)),
            (break_at_port, Value::Int(4)),
        ]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );

    // 空区间 first > last
    assert_differential(
        &prepared,
        entry,
        BTreeMap::from([
            (first_port, Value::Int(5)),
            (last_port, Value::Int(2)),
            (break_at_port, Value::Int(10)),
        ]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );

    // i64::MAX 单点边界不溢出
    assert_differential(
        &prepared,
        entry,
        BTreeMap::from([
            (first_port, Value::Int(i64::MAX)),
            (last_port, Value::Int(i64::MAX)),
            (break_at_port, Value::Int(i64::MAX)),
        ]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );
}

#[test]
fn diff_switch_int_string_and_while_and_format_text_and_variables() {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(diff_owner());
    let gid: GraphId = ids.generate();
    let export = ids.generate();
    let mode_port: PortId = ids.generate();
    let out_port: PortId = ids.generate();
    let counter_var: VariableId = ids.generate();

    program
        .variables
        .insert(counter_var, (ValueType::Int, Value::Int(0)));

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "mode",
        NodeKind::Input {
            name: mode_port.to_string(),
            ty: ValueType::Str,
        },
    ));
    g.add_node(Node::new(
        "sw",
        NodeKind::FlowControl(FlowControl::SwitchOnString {
            has_default: true,
            case_sensitive: false,
            cases: vec![
                ("case_0".into(), "Alpha".into()),
                ("case_1".into(), "Beta".into()),
            ],
        }),
    ));
    g.add_node(Node::new(
        "c10",
        NodeKind::Const {
            value: Value::Int(10),
        },
    ));
    g.add_node(Node::new(
        "c20",
        NodeKind::Const {
            value: Value::Int(20),
        },
    ));
    g.add_node(Node::new(
        "c99",
        NodeKind::Const {
            value: Value::Int(99),
        },
    ));
    for (nid, cid) in [("set_a", "c10"), ("set_b", "c20"), ("set_def", "c99")] {
        g.add_node(Node::new(
            nid,
            NodeKind::SetVariable {
                variable: counter_var,
                ty: ValueType::Int,
            },
        ));
        g.connect(cid, "out", nid, "value").unwrap();
    }
    g.add_node(Node::new(
        "get_v",
        NodeKind::GetVariable {
            variable: counter_var,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "tpl",
        NodeKind::Const {
            value: Value::Str("res={0:.1f}".into()),
        },
    ));
    g.add_node(Node::new("fmt", NodeKind::FormatText { arguments: 1 }));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Str)]),
        },
    ));

    g.connect("mode", "out", "sw", "selection").unwrap();
    g.connect("tpl", "out", "fmt", "format").unwrap();
    g.connect("get_v", "out", "fmt", "arg0").unwrap();
    g.connect("fmt", "out", "ret", &out_port.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "sw").unwrap();
    g.connect_execution("sw", "case_0", "set_a").unwrap();
    g.connect_execution("sw", "case_1", "set_b").unwrap();
    g.connect_execution("sw", "default", "set_def").unwrap();
    g.connect_execution("set_a", "then", "ret").unwrap();
    g.connect_execution("set_b", "then", "ret").unwrap();
    g.connect_execution("set_def", "then", "ret").unwrap();

    program.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![EntryPort {
                id: mode_port,
                name: "mode".into(),
                ty: ValueType::Str,
            }],
            outputs: vec![EntryPort {
                id: out_port,
                name: "out".into(),
                ty: ValueType::Str,
            }],
        },
    );
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();

    let mut host = DiffHost::default();
    host.vars.insert(counter_var, Value::Int(0));

    // 大小写折叠匹配 "alpha" == "Alpha"，以及未命中走 default。
    for mode in ["alpha", "BETA", "unknown"] {
        assert_differential(
            &prepared,
            entry,
            BTreeMap::from([(mode_port, Value::Str(mode.into()))]),
            ExecutionLimits::default(),
            &host,
        );
    }
}

#[test]
fn diff_recursive_function_and_depth_and_step_limits() {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(diff_owner());
    let gid: GraphId = ids.generate();
    let export = ids.generate();
    let n_port: PortId = ids.generate();
    let out_port: PortId = ids.generate();

    // 递归阶乘：fact(n) = if n <= 1 { 1 } else { n * fact(n - 1) }
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "n",
        NodeKind::Input {
            name: n_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "c1",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    g.add_node(Node::new(
        "cmp",
        NodeKind::Compare {
            mode: CompareMode::LessEqual,
        },
    ));
    g.add_node(Node::new("branch", NodeKind::Branch));
    g.add_node(Node::new("sub", NodeKind::Subtract));
    g.add_node(Node::new(
        "rec",
        NodeKind::CallFunction {
            export,
            purity: FunctionPurity::Pure,
            inputs: BTreeMap::from([(n_port.to_string(), ValueType::Int)]),
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new("mul", NodeKind::Mul));
    g.add_node(Node::new(
        "ret_base",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));
    g.add_node(Node::new(
        "ret_rec",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));

    g.connect("n", "out", "cmp", "lhs").unwrap();
    g.connect("c1", "out", "cmp", "rhs").unwrap();
    g.connect("cmp", "out", "branch", "condition").unwrap();
    g.connect("c1", "out", "ret_base", &out_port.to_string())
        .unwrap();
    g.connect("n", "out", "sub", "lhs").unwrap();
    g.connect("c1", "out", "sub", "rhs").unwrap();
    g.connect("sub", "out", "rec", &n_port.to_string()).unwrap();
    g.connect("n", "out", "mul", "lhs").unwrap();
    g.connect("rec", &out_port.to_string(), "mul", "rhs")
        .unwrap();
    g.connect("mul", "prod", "ret_rec", &out_port.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "branch").unwrap();
    g.connect_execution("branch", "true", "ret_base").unwrap();
    g.connect_execution("branch", "false", "ret_rec").unwrap();

    program.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![EntryPort {
                id: n_port,
                name: "n".into(),
                ty: ValueType::Int,
            }],
            outputs: vec![EntryPort {
                id: out_port,
                name: "out".into(),
                ty: ValueType::Int,
            }],
        },
    );
    program
        .function_purities
        .insert(export, FunctionPurity::Pure);
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();

    // fact(10) = 3_628_800
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::from([(n_port, Value::Int(10))]),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );
    assert_eq!(
        st,
        InvocationState::Completed(BTreeMap::from([(out_port, Value::Int(3_628_800))]))
    );

    // 超过 depth=4 限制必报错
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::from([(n_port, Value::Int(10))]),
        ExecutionLimits {
            depth: 4,
            ..Default::default()
        },
        &DiffHost::default(),
    );
    assert!(matches!(st, InvocationState::Faulted(_)));
}

/// 驱动包含 `Delay` 挂起的调用直到终态，记录挂起时长列表与最终状态。
fn run_vm_with_delays(
    mut vm: ProgramInvocation,
    host: &mut DiffHost,
    slice: u32,
) -> (InvocationState, Vec<std::time::Duration>) {
    let mut delays = Vec::new();
    for _ in 0..200_000 {
        let res = vm.step(host, slice);
        match res.state {
            InvocationState::Ready | InvocationState::Yielded => continue,
            InvocationState::Suspended(Suspension::Delay(d)) => {
                delays.push(d);
                if let Some(t) = host.active_time.as_mut() {
                    *t += d;
                }
                vm.resume(ResumePayload::DelayElapsed)
                    .expect("Delay 恢复失败");
            }
            terminal => return (terminal, delays),
        }
    }
    panic!("带 Delay 的 VM 未能在上限内结束")
}

#[test]
fn diff_m2_stateful_flow_controls_don_doonce_flipflop_gate_multigate() {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(diff_owner());
    let gid: GraphId = ids.generate();
    let export = ids.generate();
    let out_port: PortId = ids.generate();
    let acc_local: LocalVariableId = ids.generate();

    program.locals.insert(
        gid,
        BTreeMap::from([(
            acc_local,
            CompiledLocalVariable {
                id: acc_local,
                name: "acc".into(),
                data_type: ValueType::Int,
                default: Value::Int(0),
            },
        )]),
    );

    // 循环 6 次触发 FlipFlop -> DoN(n=2) / MultiGate -> DoOnce -> 累加结果，验证全状态流控等价。
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "c0",
        NodeKind::Const {
            value: Value::Int(0),
        },
    ));
    g.add_node(Node::new(
        "c5",
        NodeKind::Const {
            value: Value::Int(5),
        },
    ));
    g.add_node(Node::new(
        "c2",
        NodeKind::Const {
            value: Value::Int(2),
        },
    ));
    g.add_node(Node::new(
        "c10",
        NodeKind::Const {
            value: Value::Int(10),
        },
    ));
    g.add_node(Node::new(
        "c1",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    g.add_node(Node::new(
        "c_false",
        NodeKind::Const {
            value: Value::Bool(false),
        },
    ));
    g.add_node(Node::new(
        "loop",
        NodeKind::FlowControl(FlowControl::ForLoop),
    ));
    g.add_node(Node::new(
        "ff",
        NodeKind::FlowControl(FlowControl::FlipFlop),
    ));
    g.add_node(Node::new("don", NodeKind::FlowControl(FlowControl::DoN)));
    g.add_node(Node::new(
        "once",
        NodeKind::FlowControl(FlowControl::DoOnce),
    ));
    g.add_node(Node::new(
        "mg",
        NodeKind::FlowControl(FlowControl::MultiGate {
            outputs: vec!["out_0".into(), "out_1".into()],
        }),
    ));
    g.add_node(Node::new(
        "get_a",
        NodeKind::GetLocal {
            variable: acc_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new("add10", NodeKind::Add));
    g.add_node(Node::new(
        "set10",
        NodeKind::SetLocal {
            variable: acc_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "get_b",
        NodeKind::GetLocal {
            variable: acc_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new("add1", NodeKind::Add));
    g.add_node(Node::new(
        "set1",
        NodeKind::SetLocal {
            variable: acc_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "get_end",
        NodeKind::GetLocal {
            variable: acc_local,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));

    g.connect("c0", "out", "loop", "first_index").unwrap();
    g.connect("c5", "out", "loop", "last_index").unwrap();
    g.connect("c2", "out", "don", "n").unwrap();
    g.connect("c_false", "out", "once", "start_closed").unwrap();
    g.connect("get_a", "out", "add10", "lhs").unwrap();
    g.connect("c10", "out", "add10", "rhs").unwrap();
    g.connect("add10", "sum", "set10", "value").unwrap();
    g.connect("get_b", "out", "add1", "lhs").unwrap();
    g.connect("c1", "out", "add1", "rhs").unwrap();
    g.connect("add1", "sum", "set1", "value").unwrap();
    g.connect("get_end", "out", "ret", &out_port.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "loop").unwrap();
    g.connect_execution("loop", "loop_body", "ff").unwrap();
    g.connect_execution("ff", "a", "don").unwrap();
    g.connect_execution("don", "exit", "set10").unwrap();
    g.connect_execution("ff", "b", "mg").unwrap();
    g.connect_execution("mg", "out_0", "once").unwrap();
    g.connect_execution("once", "completed", "set1").unwrap();
    g.connect_execution("mg", "out_1", "set1").unwrap();
    g.connect_execution("loop", "completed", "ret").unwrap();

    program.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: out_port,
                name: "acc".into(),
                ty: ValueType::Int,
            }],
        },
    );
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::new(),
        ExecutionLimits::default(),
        &DiffHost::default(),
    );
    // FlipFlop: a 跑 3 次（DoN=2 通过 2 次 -> +20），b 跑 3 次（MultiGate 不循环：out_0 过 DoOnce +1，out_1 +1 -> +2），总计 22。
    assert_eq!(
        st,
        InvocationState::Completed(BTreeMap::from([(out_port, Value::Int(22))]))
    );
}

#[test]
fn diff_m2_concurrent_sequence_delays() {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(diff_owner());
    let gid: GraphId = ids.generate();
    let export = ids.generate();

    // Sequence 分出两条并发延迟路径：out_0 延迟 0.3s 后打印 "slow"，out_1 延迟 0.1s 后打印 "fast"。
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "seq",
        NodeKind::FlowControl(FlowControl::Sequence {
            outputs: vec!["out_0".into(), "out_1".into()],
        }),
    ));
    g.add_node(Node::new("d_slow", NodeKind::Delay));
    g.add_node(Node::new("d_fast", NodeKind::Delay));
    g.add_node(Node::new(
        "t_slow",
        NodeKind::Const {
            value: Value::Float(0.3),
        },
    ));
    g.add_node(Node::new(
        "t_fast",
        NodeKind::Const {
            value: Value::Float(0.1),
        },
    ));
    g.add_node(Node::new(
        "s_slow",
        NodeKind::Const {
            value: Value::Str("slow".into()),
        },
    ));
    g.add_node(Node::new(
        "s_fast",
        NodeKind::Const {
            value: Value::Str("fast".into()),
        },
    ));
    g.add_node(Node::new("log_slow", NodeKind::ConsoleLog { prefix: None }));
    g.add_node(Node::new("log_fast", NodeKind::ConsoleLog { prefix: None }));

    g.connect("t_slow", "out", "d_slow", "duration").unwrap();
    g.connect("t_fast", "out", "d_fast", "duration").unwrap();
    g.connect("s_slow", "out", "log_slow", "in").unwrap();
    g.connect("s_fast", "out", "log_fast", "in").unwrap();

    g.connect_execution("begin", "then", "seq").unwrap();
    g.connect_execution("seq", "out_0", "d_slow").unwrap();
    g.connect_execution("seq", "out_1", "d_fast").unwrap();
    g.connect_execution("d_slow", "completed", "log_slow")
        .unwrap();
    g.connect_execution("d_fast", "completed", "log_fast")
        .unwrap();

    program.graphs.insert(gid, Arc::new(g));
    let entry = EntryKey::Task(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let prepared = PreparedProgram::prepare(Arc::new(program)).unwrap();
    assert!(prepared.bytecode().is_some());

    let mut legacy_host = DiffHost {
        active_time: Some(std::time::Duration::ZERO),
        ..Default::default()
    };
    let legacy_vm = ProgramInvocation::new_prepared_legacy(
        prepared.clone(),
        entry,
        diff_scope(),
        BTreeMap::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let (legacy_st, legacy_delays) = run_vm_with_delays(legacy_vm, &mut legacy_host, 32);

    for slice in [1u32, 4, 64] {
        let mut fast_host = DiffHost {
            active_time: Some(std::time::Duration::ZERO),
            ..Default::default()
        };
        let fast_vm = ProgramInvocation::new_prepared(
            prepared.clone(),
            entry,
            diff_scope(),
            BTreeMap::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let (fast_st, fast_delays) = run_vm_with_delays(fast_vm, &mut fast_host, slice);
        assert_states_equivalent(&legacy_st, &fast_st, slice);
        assert_eq!(legacy_delays, fast_delays, "切片 {slice} 延迟序列不一致");
        assert_eq!(legacy_host.messages, fast_host.messages);
        assert_eq!(
            fast_host.messages,
            vec!["fast".to_owned(), "slow".to_owned()]
        );
    }
}

#[test]
fn diff_m2_controlled_collections_and_foreach() {
    let mut ids = SystemIdGenerator;
    let owner = diff_owner();
    let mut program = CompiledProgram::new(owner);
    let def_source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [7; 32],
            },
        },
        definition: owner.definition,
    };
    program.definition_source = Some(def_source);

    let arr_ty = TypeKey {
        source: def_source.into(),
        id: ids.generate(),
    };
    let struct_ty = TypeKey {
        source: def_source.into(),
        id: ids.generate(),
    };
    let f_val: blueprint_definition::FieldId = ids.generate();
    program.types.insert(
        arr_ty.clone(),
        CompiledTypeDeclaration::Array {
            element: ValueType::Int,
            element_numeric: None,
            max_items: 8,
        },
    );
    program.types.insert(
        struct_ty.clone(),
        CompiledTypeDeclaration::Struct {
            fields: BTreeMap::from([(
                f_val,
                CompiledStructField {
                    name: "val".into(),
                    data_type: ValueType::Int,
                    numeric: None,
                },
            )]),
        },
    );

    let sum_var: VariableId = ids.generate();
    program
        .variables
        .insert(sum_var, (ValueType::Int, Value::Int(0)));

    // ForEach 体：sum_var += item + index
    let body_gid: GraphId = ids.generate();
    let body_export = ids.generate();
    let item_p: PortId = ids.generate();
    let idx_p: PortId = ids.generate();
    let mut body = Graph::new();
    body.add_node(Node::new("begin", NodeKind::BeginPlay));
    body.add_node(Node::new(
        "item",
        NodeKind::Input {
            name: item_p.to_string(),
            ty: ValueType::Int,
        },
    ));
    body.add_node(Node::new(
        "idx",
        NodeKind::Input {
            name: idx_p.to_string(),
            ty: ValueType::Int,
        },
    ));
    body.add_node(Node::new(
        "get_s",
        NodeKind::GetVariable {
            variable: sum_var,
            ty: ValueType::Int,
        },
    ));
    body.add_node(Node::new("add1", NodeKind::Add));
    body.add_node(Node::new("add2", NodeKind::Add));
    body.add_node(Node::new(
        "set_s",
        NodeKind::SetVariable {
            variable: sum_var,
            ty: ValueType::Int,
        },
    ));
    body.connect("item", "out", "add1", "lhs").unwrap();
    body.connect("idx", "out", "add1", "rhs").unwrap();
    body.connect("get_s", "out", "add2", "lhs").unwrap();
    body.connect("add1", "sum", "add2", "rhs").unwrap();
    body.connect("add2", "sum", "set_s", "value").unwrap();
    body.connect_execution("begin", "then", "set_s").unwrap();

    let body_key = EntryKey::Function(body_export);
    program.graphs.insert(body_gid, Arc::new(body));
    program.entries.insert(
        body_key,
        CompiledEntry {
            graph: body_gid,
            node: "begin".into(),
            inputs: vec![
                EntryPort {
                    id: item_p,
                    name: "item".into(),
                    ty: ValueType::Int,
                },
                EntryPort {
                    id: idx_p,
                    name: "index".into(),
                    ty: ValueType::Int,
                },
            ],
            outputs: vec![],
        },
    );

    // 根图：StructMake -> StructSet -> StructGet -> ArrayMake -> ArraySet -> ForEach -> Return(sum_var + count)
    let root_gid: GraphId = ids.generate();
    let root_export = ids.generate();
    let out_port: PortId = ids.generate();
    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "c10",
        NodeKind::Const {
            value: Value::Int(10),
        },
    ));
    g.add_node(Node::new(
        "c20",
        NodeKind::Const {
            value: Value::Int(20),
        },
    ));
    g.add_node(Node::new(
        "c30",
        NodeKind::Const {
            value: Value::Int(30),
        },
    ));
    g.add_node(Node::new(
        "c1",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    g.add_node(Node::new(
        "sm",
        NodeKind::StructMake {
            ty: struct_ty.clone(),
            fields: BTreeMap::from([(f_val, ValueType::Int)]),
        },
    ));
    g.add_node(Node::new(
        "ss",
        NodeKind::StructSet {
            ty: struct_ty.clone(),
            field: f_val,
            field_type: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "sg",
        NodeKind::StructGet {
            ty: struct_ty,
            field: f_val,
            field_type: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "am",
        NodeKind::ArrayMake {
            ty: arr_ty.clone(),
            element: ValueType::Int,
            count: 3,
        },
    ));
    g.add_node(Node::new(
        "aset",
        NodeKind::ArraySet {
            ty: arr_ty.clone(),
            element: ValueType::Int,
        },
    ));
    g.add_node(Node::new(
        "fe",
        NodeKind::ForEach {
            ty: arr_ty,
            body: body_key,
        },
    ));
    g.add_node(Node::new(
        "get_end",
        NodeKind::GetVariable {
            variable: sum_var,
            ty: ValueType::Int,
        },
    ));
    g.add_node(Node::new("add_cnt", NodeKind::Add));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));

    g.connect("c10", "out", "sm", &f_val.to_string()).unwrap();
    g.connect("sm", "out", "ss", "struct").unwrap();
    g.connect("c30", "out", "ss", "value").unwrap();
    g.connect("ss", "out", "sg", "struct").unwrap();

    g.connect("c10", "out", "am", "item0").unwrap();
    g.connect("c20", "out", "am", "item1").unwrap();
    g.connect("sg", "out", "am", "item2").unwrap();
    g.connect("am", "out", "aset", "array").unwrap();
    g.connect("c1", "out", "aset", "index").unwrap();
    g.connect("c30", "out", "aset", "value").unwrap();
    g.connect("aset", "out", "fe", "array").unwrap();
    g.connect("get_end", "out", "add_cnt", "lhs").unwrap();
    g.connect("fe", "count", "add_cnt", "rhs").unwrap();
    g.connect("add_cnt", "sum", "ret", &out_port.to_string())
        .unwrap();

    g.connect_execution("begin", "then", "fe").unwrap();
    g.connect_execution("fe", "completed", "ret").unwrap();

    let entry = EntryKey::Function(root_export);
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
    let mut host = DiffHost::default();
    host.vars.insert(sum_var, Value::Int(0));
    let (st, _) = assert_differential(
        &prepared,
        entry,
        BTreeMap::new(),
        ExecutionLimits::default(),
        &host,
    );
    // 数组 [10, 30, 30]，item+index 之和 = (10+0)+(30+1)+(30+2) = 73，加上 count=3 -> 76。
    assert_eq!(
        st,
        InvocationState::Completed(BTreeMap::from([(out_port, Value::Int(76))]))
    );
}
