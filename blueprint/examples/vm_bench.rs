//! 蓝图执行器微基准（零外部依赖，支持 `--release` 精确对比旧图求值器与新寄存器字节码 VM）。
//!
//! 运行方式：
//! `cargo run --locked --release -p blueprint --example vm_bench`

use blueprint::*;
use blueprint_definition::{
    CompareMode, FunctionPurity, GraphId, LocalVariableId, MathExpression, PortId, VariableId,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

struct BenchHost {
    vars: BTreeMap<VariableId, Value>,
}

impl Host for BenchHost {
    fn operation_spec(&self, _operation: HostOperation) -> Option<HostOperationSpec> {
        None
    }
    fn state_epoch(&self, _scope: &InvocationScope) -> u64 {
        0
    }
    fn query(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _operation: HostOperation,
        _arguments: HostValues,
    ) -> Result<HostValues, String> {
        Err("基准宿主未启用 HostQuery".into())
    }
    fn command(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _operation: HostOperation,
        _arguments: HostValues,
    ) -> Result<HostValues, String> {
        Err("基准宿主未启用 HostCommand".into())
    }
    fn begin_task(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _operation: HostOperation,
        _arguments: HostValues,
    ) -> Result<HostTaskHandle, String> {
        Err("基准宿主未启用 HostTask".into())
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
        Ok(())
    }
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
    }
}

fn dummy_scope() -> InvocationScope {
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

fn dummy_owner() -> SourceOwner {
    let mut ids = SystemIdGenerator;
    SourceOwner {
        project: ids.generate::<OwnerId>().into_raw(),
        resource: ids.generate::<OwnerId>().into_raw(),
        definition: ids.generate(),
    }
}

fn run_to_completion(
    prepared: &Arc<PreparedProgram>,
    entry: EntryKey,
    args: NamedValues,
    limits: ExecutionLimits,
    host: &mut BenchHost,
    legacy: bool,
) -> (NamedValues, u32) {
    let scope = dummy_scope();
    let mut vm = if legacy {
        ProgramInvocation::new_prepared_legacy_for_bench(
            prepared.clone(),
            entry,
            scope,
            args,
            limits,
        )
    } else {
        ProgramInvocation::new_prepared(prepared.clone(), entry, scope, args, limits)
    }
    .expect("invocation init");
    let mut total_steps = 0u32;
    loop {
        let res = vm.step(host, 50_000);
        total_steps = total_steps.saturating_add(res.steps_consumed);
        match res.state {
            InvocationState::Completed(out) => return (out, total_steps),
            InvocationState::Yielded | InvocationState::Ready => continue,
            other => panic!("unexpected bench state: {other:?}"),
        }
    }
}

/// 基准 1：ForLoop(0..999) + 局部变量累加 `sum = sum + index * 3`
fn build_for_loop_sum() -> (Arc<PreparedProgram>, EntryKey, PortId, PortId) {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(dummy_owner());
    let graph_id: GraphId = ids.generate();
    let export = ids.generate();
    let n_port: PortId = ids.generate();
    let out_port: PortId = ids.generate();
    let sum_local: LocalVariableId = ids.generate();

    program.locals.insert(
        graph_id,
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

    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "n_in",
        NodeKind::Input {
            name: n_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "c0",
        NodeKind::Const {
            value: Value::Int(0),
        },
    ));
    graph.add_node(Node::new(
        "c3",
        NodeKind::Const {
            value: Value::Int(3),
        },
    ));
    graph.add_node(Node::new(
        "loop",
        NodeKind::FlowControl(FlowControl::ForLoop),
    ));
    graph.add_node(Node::new(
        "get_sum",
        NodeKind::GetLocal {
            variable: sum_local,
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new("mul", NodeKind::Mul));
    graph.add_node(Node::new("add", NodeKind::Add));
    graph.add_node(Node::new(
        "set_sum",
        NodeKind::SetLocal {
            variable: sum_local,
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "get_sum_end",
        NodeKind::GetLocal {
            variable: sum_local,
            ty: ValueType::Int,
        },
    ));
    graph.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));

    graph.connect("c0", "out", "loop", "first_index").unwrap();
    graph.connect("n_in", "out", "loop", "last_index").unwrap();
    graph.connect("loop", "index", "mul", "lhs").unwrap();
    graph.connect("c3", "out", "mul", "rhs").unwrap();
    graph.connect("get_sum", "out", "add", "lhs").unwrap();
    graph.connect("mul", "prod", "add", "rhs").unwrap();
    graph.connect("add", "sum", "set_sum", "value").unwrap();
    graph
        .connect("get_sum_end", "out", "ret", &out_port.to_string())
        .unwrap();

    graph.connect_execution("begin", "then", "loop").unwrap();
    graph
        .connect_execution("loop", "loop_body", "set_sum")
        .unwrap();
    graph.connect_execution("loop", "completed", "ret").unwrap();

    program.graphs.insert(graph_id, Arc::new(graph));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![EntryPort {
                id: n_port,
                name: "n".into(),
                ty: ValueType::Int,
            }],
            outputs: vec![EntryPort {
                id: out_port,
                name: "sum".into(),
                ty: ValueType::Int,
            }],
        },
    );
    program
        .function_purities
        .insert(export, FunctionPurity::Pure);

    (
        PreparedProgram::prepare(Arc::new(program)).unwrap(),
        entry,
        n_port,
        out_port,
    )
}

/// 基准 2：MathExpression 复杂三角 + 多项式求值（模拟函数绘图单次调用）
fn build_math_expr_eval() -> (
    Arc<PreparedProgram>,
    EntryKey,
    PortId,
    PortId,
    PortId,
    PortId,
    PortId,
) {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(dummy_owner());
    let graph_id: GraphId = ids.generate();
    let export = ids.generate();
    let x_port: PortId = ids.generate();
    let a_port: PortId = ids.generate();
    let b_port: PortId = ids.generate();
    let c_port: PortId = ids.generate();
    let y_port: PortId = ids.generate();

    let expr =
        MathExpression::parse("sin(x) * a + x**2 * b - cos(x * c) + clamp(x, -1, 1)").unwrap();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    for (name, id) in [("x", x_port), ("a", a_port), ("b", b_port), ("c", c_port)] {
        graph.add_node(Node::new(
            name,
            NodeKind::Input {
                name: id.to_string(),
                ty: ValueType::Float,
            },
        ));
    }
    graph.add_node(Node::new("math", NodeKind::MathExpression(Arc::new(expr))));
    graph.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
        },
    ));
    for name in ["x", "a", "b", "c"] {
        graph.connect(name, "out", "math", name).unwrap();
    }
    graph
        .connect("math", "result", "ret", &y_port.to_string())
        .unwrap();
    graph.connect_execution("begin", "then", "ret").unwrap();

    program.graphs.insert(graph_id, Arc::new(graph));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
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
                EntryPort {
                    id: c_port,
                    name: "c".into(),
                    ty: ValueType::Float,
                },
            ],
            outputs: vec![EntryPort {
                id: y_port,
                name: "y".into(),
                ty: ValueType::Float,
            }],
        },
    );
    program
        .function_purities
        .insert(export, FunctionPurity::Pure);

    (
        PreparedProgram::prepare(Arc::new(program)).unwrap(),
        entry,
        x_port,
        a_port,
        b_port,
        c_port,
        y_port,
    )
}

/// 基准 3：菱形 Pure DAG + 短路 Select / Compare / Clamp + Branch
fn build_diamond_pure_dag() -> (Arc<PreparedProgram>, EntryKey, PortId, PortId) {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(dummy_owner());
    let graph_id: GraphId = ids.generate();
    let export = ids.generate();
    let x_port: PortId = ids.generate();
    let y_port: PortId = ids.generate();
    let acc_local: LocalVariableId = ids.generate();

    program.locals.insert(
        graph_id,
        BTreeMap::from([(
            acc_local,
            CompiledLocalVariable {
                id: acc_local,
                name: "acc".into(),
                data_type: ValueType::Float,
                default: Value::Float(0.0),
            },
        )]),
    );

    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "x",
        NodeKind::Input {
            name: x_port.to_string(),
            ty: ValueType::Float,
        },
    ));
    graph.add_node(Node::new(
        "c0",
        NodeKind::Const {
            value: Value::Int(0),
        },
    ));
    graph.add_node(Node::new(
        "c99",
        NodeKind::Const {
            value: Value::Int(99),
        },
    ));
    graph.add_node(Node::new(
        "c_two",
        NodeKind::Const {
            value: Value::Float(2.0),
        },
    ));
    graph.add_node(Node::new(
        "c_half",
        NodeKind::Const {
            value: Value::Float(0.5),
        },
    ));
    graph.add_node(Node::new(
        "c_thr",
        NodeKind::Const {
            value: Value::Float(50.0),
        },
    ));
    graph.add_node(Node::new(
        "c_lo",
        NodeKind::Const {
            value: Value::Float(-100.0),
        },
    ));
    graph.add_node(Node::new(
        "c_hi",
        NodeKind::Const {
            value: Value::Float(100.0),
        },
    ));
    graph.add_node(Node::new(
        "loop",
        NodeKind::FlowControl(FlowControl::ForLoop),
    ));
    graph.add_node(Node::new(
        "get_acc",
        NodeKind::GetLocal {
            variable: acc_local,
            ty: ValueType::Float,
        },
    ));
    graph.add_node(Node::new("base", NodeKind::Add)); // acc + x
    graph.add_node(Node::new("mul2", NodeKind::Mul)); // base * 2
    graph.add_node(Node::new("mul_half", NodeKind::Mul)); // base * 0.5
    graph.add_node(Node::new(
        "cmp",
        NodeKind::Compare {
            mode: CompareMode::Greater,
        },
    ));
    graph.add_node(Node::new("sel", NodeKind::Select));
    graph.add_node(Node::new("clamp", NodeKind::Clamp));
    graph.add_node(Node::new(
        "set_acc",
        NodeKind::SetLocal {
            variable: acc_local,
            ty: ValueType::Float,
        },
    ));
    graph.add_node(Node::new(
        "get_acc_end",
        NodeKind::GetLocal {
            variable: acc_local,
            ty: ValueType::Float,
        },
    ));
    graph.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
        },
    ));

    graph.connect("c0", "out", "loop", "first_index").unwrap();
    graph.connect("c99", "out", "loop", "last_index").unwrap();
    graph.connect("get_acc", "out", "base", "lhs").unwrap();
    graph.connect("x", "out", "base", "rhs").unwrap();
    graph.connect("base", "sum", "mul2", "lhs").unwrap();
    graph.connect("c_two", "out", "mul2", "rhs").unwrap();
    graph.connect("base", "sum", "mul_half", "lhs").unwrap();
    graph.connect("c_half", "out", "mul_half", "rhs").unwrap();
    graph.connect("base", "sum", "cmp", "lhs").unwrap();
    graph.connect("c_thr", "out", "cmp", "rhs").unwrap();
    graph.connect("cmp", "out", "sel", "condition").unwrap();
    graph
        .connect("mul_half", "prod", "sel", "true_value")
        .unwrap();
    graph.connect("mul2", "prod", "sel", "false_value").unwrap();
    graph.connect("sel", "out", "clamp", "value").unwrap();
    graph.connect("c_lo", "out", "clamp", "min").unwrap();
    graph.connect("c_hi", "out", "clamp", "max").unwrap();
    graph.connect("clamp", "out", "set_acc", "value").unwrap();
    graph
        .connect("get_acc_end", "out", "ret", &y_port.to_string())
        .unwrap();

    graph.connect_execution("begin", "then", "loop").unwrap();
    graph
        .connect_execution("loop", "loop_body", "set_acc")
        .unwrap();
    graph.connect_execution("loop", "completed", "ret").unwrap();

    program.graphs.insert(graph_id, Arc::new(graph));
    let entry = EntryKey::Function(export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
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
    program
        .function_purities
        .insert(export, FunctionPurity::Pure);

    (
        PreparedProgram::prepare(Arc::new(program)).unwrap(),
        entry,
        x_port,
        y_port,
    )
}

/// 基准 4：循环内高频 CallFunction 调用（200 次调用子函数）
fn build_fn_call_loop() -> (Arc<PreparedProgram>, EntryKey, PortId, PortId) {
    let mut ids = SystemIdGenerator;
    let mut program = CompiledProgram::new(dummy_owner());
    let callee_gid: GraphId = ids.generate();
    let callee_export = ids.generate();
    let callee_in: PortId = ids.generate();
    let callee_out: PortId = ids.generate();

    let mut callee = Graph::new();
    callee.add_node(Node::new("begin", NodeKind::BeginPlay));
    callee.add_node(Node::new(
        "in_a",
        NodeKind::Input {
            name: callee_in.to_string(),
            ty: ValueType::Int,
        },
    ));
    callee.add_node(Node::new(
        "c2",
        NodeKind::Const {
            value: Value::Int(2),
        },
    ));
    callee.add_node(Node::new(
        "c1",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    callee.add_node(Node::new("mul", NodeKind::Mul));
    callee.add_node(Node::new("add", NodeKind::Add));
    callee.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(callee_out.to_string(), ValueType::Int)]),
        },
    ));
    callee.connect("in_a", "out", "mul", "lhs").unwrap();
    callee.connect("c2", "out", "mul", "rhs").unwrap();
    callee.connect("mul", "prod", "add", "lhs").unwrap();
    callee.connect("c1", "out", "add", "rhs").unwrap();
    callee
        .connect("add", "sum", "ret", &callee_out.to_string())
        .unwrap();
    callee.connect_execution("begin", "then", "ret").unwrap();

    program.graphs.insert(callee_gid, Arc::new(callee));
    program.entries.insert(
        EntryKey::Function(callee_export),
        CompiledEntry {
            graph: callee_gid,
            node: "begin".into(),
            inputs: vec![EntryPort {
                id: callee_in,
                name: "a".into(),
                ty: ValueType::Int,
            }],
            outputs: vec![EntryPort {
                id: callee_out,
                name: "r".into(),
                ty: ValueType::Int,
            }],
        },
    );
    program
        .function_purities
        .insert(callee_export, FunctionPurity::Pure);

    // 调用方蓝图
    let caller_gid: GraphId = ids.generate();
    let caller_export = ids.generate();
    let n_port: PortId = ids.generate();
    let out_port: PortId = ids.generate();
    let acc_local: LocalVariableId = ids.generate();
    program.locals.insert(
        caller_gid,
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

    let mut caller = Graph::new();
    caller.add_node(Node::new("begin", NodeKind::BeginPlay));
    caller.add_node(Node::new(
        "n",
        NodeKind::Input {
            name: n_port.to_string(),
            ty: ValueType::Int,
        },
    ));
    caller.add_node(Node::new(
        "c0",
        NodeKind::Const {
            value: Value::Int(0),
        },
    ));
    caller.add_node(Node::new(
        "loop",
        NodeKind::FlowControl(FlowControl::ForLoop),
    ));
    caller.add_node(Node::new(
        "get_acc",
        NodeKind::GetLocal {
            variable: acc_local,
            ty: ValueType::Int,
        },
    ));
    caller.add_node(Node::new(
        "call",
        NodeKind::CallFunction {
            export: callee_export,
            purity: FunctionPurity::Pure,
            inputs: BTreeMap::from([(callee_in.to_string(), ValueType::Int)]),
            outputs: BTreeMap::from([(callee_out.to_string(), ValueType::Int)]),
        },
    ));
    caller.add_node(Node::new("add", NodeKind::Add));
    caller.add_node(Node::new(
        "set_acc",
        NodeKind::SetLocal {
            variable: acc_local,
            ty: ValueType::Int,
        },
    ));
    caller.add_node(Node::new(
        "get_end",
        NodeKind::GetLocal {
            variable: acc_local,
            ty: ValueType::Int,
        },
    ));
    caller.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(out_port.to_string(), ValueType::Int)]),
        },
    ));

    caller.connect("c0", "out", "loop", "first_index").unwrap();
    caller.connect("n", "out", "loop", "last_index").unwrap();
    caller
        .connect("loop", "index", "call", &callee_in.to_string())
        .unwrap();
    caller.connect("get_acc", "out", "add", "lhs").unwrap();
    caller
        .connect("call", &callee_out.to_string(), "add", "rhs")
        .unwrap();
    caller.connect("add", "sum", "set_acc", "value").unwrap();
    caller
        .connect("get_end", "out", "ret", &out_port.to_string())
        .unwrap();

    caller.connect_execution("begin", "then", "loop").unwrap();
    caller
        .connect_execution("loop", "loop_body", "set_acc")
        .unwrap();
    caller
        .connect_execution("loop", "completed", "ret")
        .unwrap();

    program.graphs.insert(caller_gid, Arc::new(caller));
    let entry = EntryKey::Function(caller_export);
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: caller_gid,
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
        .insert(caller_export, FunctionPurity::Pure);

    (
        PreparedProgram::prepare(Arc::new(program)).unwrap(),
        entry,
        n_port,
        out_port,
    )
}

fn measure(
    host: &mut BenchHost,
    iters: usize,
    mut f: impl FnMut(&mut BenchHost) -> u32,
) -> (f64, u32) {
    for _ in 0..iters.clamp(2, 10) {
        black_box(f(host));
    }
    let start = Instant::now();
    let mut last_steps = 0;
    for _ in 0..iters {
        last_steps = black_box(f(host));
    }
    let elapsed = start.elapsed();
    (elapsed.as_secs_f64() * 1e6 / iters as f64, last_steps)
}

fn bench_compare(
    host: &mut BenchHost,
    name: &str,
    legacy_iters: usize,
    fast_iters: usize,
    legacy_fn: impl FnMut(&mut BenchHost) -> u32,
    fast_fn: impl FnMut(&mut BenchHost) -> u32,
) {
    let (legacy_us, _) = measure(host, legacy_iters, legacy_fn);
    let (fast_us, fast_steps) = measure(host, fast_iters, fast_fn);
    let speedup = legacy_us / fast_us.max(1e-6);
    println!(
        "{name:<28} | legacy={legacy_us:>10.2} us | fast={fast_us:>9.2} us | speedup={speedup:>6.1}x | steps={fast_steps}"
    );
}

fn main() {
    let mut host = BenchHost {
        vars: BTreeMap::new(),
    };
    let limits = ExecutionLimits::default();

    println!("=== Cell Blueprint Executor Benchmark (Legacy vs Register VM / Unboxed f64) ===");
    println!(
        "size_of::<Value>() = {} bytes",
        std::mem::size_of::<Value>()
    );

    // 1. ForLoop 累加 1000 次
    {
        let (prepared, entry, n_port, out_port) = build_for_loop_sum();
        bench_compare(
            &mut host,
            "1. for_loop_sum(1000)",
            20,
            100,
            |h| {
                let args = BTreeMap::from([(n_port, Value::Int(999))]);
                let (out, steps) = run_to_completion(&prepared, entry, args, limits, h, true);
                assert_eq!(out[&out_port], Value::Int(1_498_500));
                steps
            },
            |h| {
                let args = BTreeMap::from([(n_port, Value::Int(999))]);
                let (out, steps) = run_to_completion(&prepared, entry, args, limits, h, false);
                assert_eq!(out[&out_port], Value::Int(1_498_500));
                steps
            },
        );
    }

    // 2. MathExpression 连续 1000 次调用（逐点建 VM vs 同公式无装箱批处理核）
    {
        let (prepared, entry, x_port, a_port, b_port, c_port, y_port) = build_math_expr_eval();
        let (legacy_math_us, _) = measure(&mut host, 10, |h| {
            let mut sum_steps = 0;
            let mut checksum = 0.0f64;
            for i in 0..1000 {
                let x = (i as f64) * 0.01 - 5.0;
                let args = BTreeMap::from([
                    (x_port, Value::Float(x)),
                    (a_port, Value::Float(1.5)),
                    (b_port, Value::Float(0.25)),
                    (c_port, Value::Float(2.0)),
                ]);
                let (out, steps) = run_to_completion(&prepared, entry, args, limits, h, true);
                if let Value::Float(y) = out[&y_port] {
                    checksum += y;
                }
                sum_steps += steps;
            }
            black_box(checksum);
            sum_steps
        });
        let (fast_single_us, single_steps) = measure(&mut host, 10, |h| {
            let mut sum_steps = 0;
            let mut checksum = 0.0f64;
            for i in 0..1000 {
                let x = (i as f64) * 0.01 - 5.0;
                let args = BTreeMap::from([
                    (x_port, Value::Float(x)),
                    (a_port, Value::Float(1.5)),
                    (b_port, Value::Float(0.25)),
                    (c_port, Value::Float(2.0)),
                ]);
                let (out, steps) = run_to_completion(&prepared, entry, args, limits, h, false);
                if let Value::Float(y) = out[&y_port] {
                    checksum += y;
                }
                sum_steps += steps;
            }
            black_box(checksum);
            sum_steps
        });
        println!(
            "{:<28} | legacy={:>10.2} us | fast={:>9.2} us | speedup={:>6.1}x | steps={}",
            "2. math_expr_eval(x1000)",
            legacy_math_us,
            fast_single_us,
            legacy_math_us / fast_single_us.max(1e-6),
            single_steps
        );

        let EntryKey::Function(export) = entry else {
            unreachable!()
        };
        let selector = NumericFunctionSelector {
            function: export,
            x: x_port,
            y: y_port,
            valid: None,
        };
        let checked = checked_numeric_function(prepared.clone(), selector).unwrap();
        let params = BTreeMap::from([
            (a_port, Value::Float(1.5)),
            (b_port, Value::Float(0.25)),
            (c_port, Value::Float(2.0)),
        ]);
        let xs_1000: Vec<f64> = (0..1000).map(|i| (i as f64) * 0.01 - 5.0).collect();
        let scope = dummy_scope();
        let (kernel_us, kernel_steps) = measure(&mut host, 200, |h| {
            let mut eval = NumericBatchEvaluator::try_new(&checked, &params, limits)
                .unwrap()
                .unwrap();
            let mut checksum = 0.0f64;
            match eval.eval_slice(&xs_1000, 0, h, &scope, 100_000, |s| {
                checksum += s.y;
            }) {
                NumericEvalSliceOutcome::Completed { steps_consumed } => {
                    black_box(checksum);
                    steps_consumed
                }
                other => panic!("unexpected numeric kernel outcome: {other:?}"),
            }
        });
        println!(
            "{:<28} | legacy={:>10.2} us | fast={:>9.2} us | speedup={:>6.1}x | steps={}",
            "2b. numeric_kernel(x1000)",
            legacy_math_us,
            kernel_us,
            legacy_math_us / kernel_us.max(1e-6),
            kernel_steps
        );
    }

    // 3. 菱形纯数据 DAG + Select/Clamp 循环 100 次
    {
        let (prepared, entry, x_port, y_port) = build_diamond_pure_dag();
        bench_compare(
            &mut host,
            "3. diamond_pure_dag(100)",
            30,
            100,
            |h| {
                let args = BTreeMap::from([(x_port, Value::Float(3.5))]);
                let (out, steps) = run_to_completion(&prepared, entry, args, limits, h, true);
                black_box(&out[&y_port]);
                steps
            },
            |h| {
                let args = BTreeMap::from([(x_port, Value::Float(3.5))]);
                let (out, steps) = run_to_completion(&prepared, entry, args, limits, h, false);
                black_box(&out[&y_port]);
                steps
            },
        );
    }

    // 4. 循环内高频 CallFunction 调用（200 次）
    {
        let (prepared, entry, n_port, out_port) = build_fn_call_loop();
        bench_compare(
            &mut host,
            "4. fn_call_loop(200)",
            20,
            100,
            |h| {
                let args = BTreeMap::from([(n_port, Value::Int(199))]);
                let (out, steps) = run_to_completion(&prepared, entry, args, limits, h, true);
                assert_eq!(out[&out_port], Value::Int(40_000));
                steps
            },
            |h| {
                let args = BTreeMap::from([(n_port, Value::Int(199))]);
                let (out, steps) = run_to_completion(&prepared, entry, args, limits, h, false);
                assert_eq!(out[&out_port], Value::Int(40_000));
                steps
            },
        );
    }

    // 5. 4096 点标准函数曲线批量采样（模拟 Plot 曲线实时拖拽，单次切片在 100k 步预算内完成）
    {
        let mut ids = SystemIdGenerator;
        let mut program = CompiledProgram::new(dummy_owner());
        let gid: GraphId = ids.generate();
        let export = ids.generate();
        let x_port: PortId = ids.generate();
        let a_port: PortId = ids.generate();
        let b_port: PortId = ids.generate();
        let y_port: PortId = ids.generate();
        let expr = Arc::new(MathExpression::parse("a * sin(x) + b * x").unwrap());
        let mut graph = Graph::new();
        graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        for (nid, pid) in [("x", x_port), ("a", a_port), ("b", b_port)] {
            graph.add_node(Node::new(
                nid,
                NodeKind::Input {
                    name: pid.to_string(),
                    ty: ValueType::Float,
                },
            ));
        }
        graph.add_node(Node::new("expr", NodeKind::MathExpression(expr)));
        graph.add_node(Node::new(
            "ret",
            NodeKind::Return {
                outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
            },
        ));
        graph.connect("x", "out", "expr", "x").unwrap();
        graph.connect("a", "out", "expr", "a").unwrap();
        graph.connect("b", "out", "expr", "b").unwrap();
        graph
            .connect("expr", "result", "ret", &y_port.to_string())
            .unwrap();
        graph.connect_execution("begin", "then", "ret").unwrap();
        program.graphs.insert(gid, Arc::new(graph));
        program.entries.insert(
            EntryKey::Function(export),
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
                outputs: vec![EntryPort {
                    id: y_port,
                    name: "y".into(),
                    ty: ValueType::Float,
                }],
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
            valid: None,
        };
        let checked = checked_numeric_function(prepared.clone(), selector).unwrap();
        let params = BTreeMap::from([(a_port, Value::Float(2.0)), (b_port, Value::Float(0.5))]);
        let xs_4096: Vec<f64> = (0..4096).map(|i| (i as f64) * 0.0025 - 5.0).collect();
        let scope = dummy_scope();
        bench_compare(
            &mut host,
            "5. numeric_batch_4096",
            3,
            100,
            |h| {
                let mut sum_steps = 0;
                let mut checksum = 0.0f64;
                for &x in &xs_4096 {
                    let args = BTreeMap::from([
                        (x_port, Value::Float(x)),
                        (a_port, Value::Float(2.0)),
                        (b_port, Value::Float(0.5)),
                    ]);
                    let (out, steps) = run_to_completion(
                        &prepared,
                        EntryKey::Function(export),
                        args,
                        limits,
                        h,
                        true,
                    );
                    if let Value::Float(y) = out[&y_port] {
                        checksum += y;
                    }
                    sum_steps += steps;
                }
                black_box(checksum);
                sum_steps
            },
            |h| {
                let mut eval = NumericBatchEvaluator::try_new(&checked, &params, limits)
                    .unwrap()
                    .unwrap();
                let mut checksum = 0.0f64;
                match eval.eval_slice(&xs_4096, 0, h, &scope, 100_000, |s| {
                    checksum += s.y;
                }) {
                    NumericEvalSliceOutcome::Completed { steps_consumed } => {
                        black_box(checksum);
                        steps_consumed
                    }
                    other => panic!("unexpected numeric_batch_4096 outcome: {other:?}"),
                }
            },
        );
    }
}
