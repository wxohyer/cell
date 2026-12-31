//! Checked input-deterministic scalar functions for bounded numerical consumers.
//! No Plot, UI node, viewport, project or presentation dependency.
use crate::*;
use blueprint_definition::function_library::{
    CallableDeterminism, CallableEffect, CallableKind, ImplementationRef, QueryEpoch,
};
use blueprint_definition::{ExportId, FunctionPurity, PortId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumericFunctionSelector {
    pub function: ExportId,
    pub x: PortId,
    pub y: PortId,
    pub valid: Option<PortId>,
}
#[derive(Clone, Debug)]
pub struct NumericFunctionError {
    pub message: String,
    pub source: Option<SourceLocation>,
}
impl std::fmt::Display for NumericFunctionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for NumericFunctionError {}
/// Constructible only by the complete signature/call-closure validator below.
#[derive(Clone)]
pub struct CheckedNumericFunction {
    prepared: Arc<PreparedProgram>,
    selector: NumericFunctionSelector,
    parameters: Vec<PortId>,
}
impl std::fmt::Debug for CheckedNumericFunction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckedNumericFunction")
            .field("selector", &self.selector)
            .field("parameters", &self.parameters)
            .finish()
    }
}
impl CheckedNumericFunction {
    pub fn prepared(&self) -> &Arc<PreparedProgram> {
        &self.prepared
    }
    pub fn selector(&self) -> &NumericFunctionSelector {
        &self.selector
    }
    pub fn parameters(&self) -> &[PortId] {
        &self.parameters
    }
    pub fn validate_parameters(&self, parameters: &NamedValues) -> Result<(), String> {
        if parameters.len() != self.parameters.len()
            || self
                .parameters
                .iter()
                .any(|p| !matches!(parameters.get(p),Some(Value::Float(v)) if v.is_finite()))
        {
            return Err(
                "numeric function requires an exact finite Number parameter snapshot".into(),
            );
        }
        Ok(())
    }
}

/// 数值批量求值单点标量结果（零 `Value` 装箱）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumericScalarSample {
    pub x: f64,
    pub y: f64,
    pub valid: bool,
}

/// 单次切片批量求值推进结果。
#[derive(Debug)]
pub enum NumericEvalSliceOutcome {
    /// 当前切片步数用尽，仍有待求值样本或停在样本内部，下个 tick 续跑。
    Yielded { steps_consumed: u32 },
    /// 全部样本求值完成。
    Completed { steps_consumed: u32 },
    /// 发生运行期错误（除零、非有限浮点、预算耗尽或内建函数库错误）。
    Faulted {
        message: String,
        source: Option<SourceLocation>,
        library_error: Option<LibraryCallError>,
        steps_consumed: u32,
    },
}

/// 可跨样本零分配复用的无装箱标量字节码求值器。
///
/// 由 `cell_runtime::NumericBatch` 与微基准共用，直接驱动 `PreparedProgram` 中已编译的
/// 不可变字节码块，避免为每个采样点重建 `ProgramInvocation` 与 `BTreeMap`。
pub struct NumericBatchEvaluator {
    inner: crate::vm::numeric_kernel::NumericKernel,
}

impl NumericBatchEvaluator {
    /// 尝试基于已通过闭包校验的 `CheckedNumericFunction` 构造可复用的标量字节码批处理求值器。
    ///
    /// 返回 `Ok(None)` 表示该程序未启用字节码通道，调用方应回退到逐点 `ProgramInvocation`。
    pub fn try_new(
        checked: &CheckedNumericFunction,
        parameters: &NamedValues,
        limits: ExecutionLimits,
    ) -> Result<Option<Self>, String> {
        crate::vm::numeric_kernel::NumericKernel::try_new(checked, parameters, limits)
            .map(|opt| opt.map(|inner| Self { inner }))
    }

    /// 当前求值器累计占用的私有逻辑字节数。
    pub fn retained_bytes(&self) -> usize {
        self.inner.retained_bytes()
    }

    /// 按 `slice_steps` 上限推进一个批量采样切片，每完成一个样本立即回调 `on_sample`。
    pub fn eval_slice<F: FnMut(NumericScalarSample)>(
        &mut self,
        xs: &[f64],
        start_index: usize,
        host: &mut dyn Host,
        scope: &InvocationScope,
        slice_steps: u32,
        on_sample: F,
    ) -> NumericEvalSliceOutcome {
        self.inner
            .eval_slice(xs, start_index, host, scope, slice_steps, on_sample)
    }
}
pub fn checked_numeric_function(
    prepared: Arc<PreparedProgram>,
    selector: NumericFunctionSelector,
) -> Result<CheckedNumericFunction, NumericFunctionError> {
    let program = prepared.program();
    let err = |message: &str| NumericFunctionError {
        message: message.into(),
        source: None,
    };
    let entry = program
        .entries
        .get(&EntryKey::Function(selector.function))
        .ok_or_else(|| err("numeric function export is absent"))?;
    if entry.inputs.len() > 32
        || !entry.inputs.iter().all(|p| p.ty == ValueType::Float)
        || !entry.inputs.iter().any(|p| p.id == selector.x)
    {
        return Err(err(
            "numeric function inputs must be Number and include the selected x PortId (at most 32 inputs)",
        ));
    }
    if !entry
        .outputs
        .iter()
        .any(|p| p.id == selector.y && p.ty == ValueType::Float)
        || selector.valid.is_some_and(|v| {
            !entry
                .outputs
                .iter()
                .any(|p| p.id == v && p.ty == ValueType::Bool)
        })
        || entry.outputs.len() != 1 + usize::from(selector.valid.is_some())
    {
        return Err(err(
            "numeric function must return exactly y:Number and optional valid:Boolean",
        ));
    }
    let mut stack = Vec::new();
    let mut memo_height = BTreeMap::new();
    let mut nodes = 0usize;
    validate_closure(
        program,
        selector.function,
        &mut stack,
        &mut memo_height,
        &mut nodes,
    )?;
    let parameters = entry
        .inputs
        .iter()
        .filter(|p| p.id != selector.x)
        .map(|p| p.id)
        .collect();
    Ok(CheckedNumericFunction {
        prepared,
        selector,
        parameters,
    })
}
fn validate_closure(
    program: &CompiledProgram,
    function: ExportId,
    stack: &mut Vec<ExportId>,
    memo_height: &mut BTreeMap<ExportId, usize>,
    nodes: &mut usize,
) -> Result<usize, NumericFunctionError> {
    let fail =
        |message: String, source: Option<SourceLocation>| NumericFunctionError { message, source };
    // 记录每个已验证函数的最大子树调用高度，避免 DAG 中先经短路径访问后再经长路径调用时漏检总深度 > 64。
    if let Some(&height) = memo_height.get(&function) {
        if stack.len().saturating_add(height) > 64 {
            return Err(fail(
                "numeric function recursion or call depth limit".into(),
                None,
            ));
        }
        return Ok(height);
    }
    if stack.contains(&function) || stack.len() >= 64 {
        return Err(fail(
            "numeric function recursion or call depth limit".into(),
            None,
        ));
    }
    if program.function_purity(function) != FunctionPurity::Pure {
        return Err(fail("numeric function must be declared Pure".into(), None));
    }
    let entry = program
        .entries
        .get(&EntryKey::Function(function))
        .ok_or_else(|| fail("numeric callee entry missing".into(), None))?;
    let graph = program
        .graphs
        .get(&entry.graph)
        .ok_or_else(|| fail("numeric graph missing".into(), None))?;
    // 只校验从 entry 节点可达的节点：多函数共用一张图时，图中其他函数的
    // 节点（包括调用本函数的节点）不应让本函数被误判递归或不纯。
    // 可达性沿执行边（execution_outputs）与数据边（inputs 的来源节点）传播：
    // 纯节点由可达执行节点的数据输入拉入。收集后按节点 id 排序遍历，
    // 保证校验顺序与 HashMap 迭代顺序无关（确定性）。
    let reachable = {
        let mut visited: BTreeSet<&str> = BTreeSet::new();
        let mut pending: Vec<&str> = vec![entry.node.as_str()];
        while let Some(id) = pending.pop() {
            if !visited.insert(id) {
                continue;
            }
            let node = graph
                .nodes
                .get(id)
                .ok_or_else(|| fail(format!("numeric reachable node missing: {id}"), None))?;
            pending.extend(node.execution_outputs.values().map(String::as_str));
            pending.extend(node.inputs.values().map(|(source, _)| source.as_str()));
        }
        visited
    };
    // locals 同样只查可达 GetLocal/SetLocal 实际引用的声明，避免共用图里
    // 其他函数的非标量 local 误拒本函数。
    if let Some(locals) = program.locals.get(&entry.graph) {
        let referenced_non_scalar = reachable.iter().any(|id| {
            let variable = match &graph.nodes[*id].kind {
                NodeKind::GetLocal { variable, .. } | NodeKind::SetLocal { variable, .. } => {
                    Some(variable)
                }
                _ => None,
            };
            variable.and_then(|v| locals.get(v)).is_some_and(|l| {
                !matches!(
                    l.data_type,
                    ValueType::Float | ValueType::Int | ValueType::Bool
                )
            })
        });
        if referenced_non_scalar {
            return Err(fail(
                "numeric function locals must be scalar numbers or booleans".into(),
                None,
            ));
        }
    }
    stack.push(function);
    let mut max_child_height = 0usize;
    for node in reachable.iter().map(|id| &graph.nodes[*id]) {
        // Count the expression tree as well as the Blueprint node. Evaluation
        // still charges each operation through the ordinary VM step budget.
        let weight = match &node.kind {
            NodeKind::MathExpression(expr) => 1 + expr.node_count(),
            _ => 1,
        };
        *nodes = nodes.saturating_add(weight);
        if *nodes > 4096 {
            return Err(fail(
                "numeric function closure exceeds node budget".into(),
                None,
            ));
        }
        let accepted = match &node.kind {
            NodeKind::Input { ty, .. }
            | NodeKind::GetLocal { ty, .. }
            | NodeKind::SetLocal { ty, .. }
            | NodeKind::Cast { ty } => {
                matches!(ty, ValueType::Float | ValueType::Int | ValueType::Bool)
            }
            NodeKind::Const { value } => {
                matches!(value,Value::Float(v) if v.is_finite())
                    || matches!(value, Value::Int(_) | Value::Bool(_))
            }
            NodeKind::MathExpression(expr) => {
                use blueprint_definition::MathExprType::{Boolean, Number};
                matches!(expr.output_type(), Number | Boolean)
                    && expr
                        .inputs()
                        .iter()
                        .all(|p| matches!(p.data_type, Number | Boolean))
            }
            NodeKind::BeginPlay
            | NodeKind::Add
            | NodeKind::Mul
            | NodeKind::Subtract
            | NodeKind::Divide
            | NodeKind::Equal
            | NodeKind::Less
            | NodeKind::Compare { .. }
            | NodeKind::Not
            | NodeKind::And
            | NodeKind::Or
            | NodeKind::NearlyEqual
            | NodeKind::Clamp
            | NodeKind::Select
            | NodeKind::SelectInt
            | NodeKind::Branch => true,
            NodeKind::Return { outputs } => outputs
                .values()
                .all(|t| matches!(t, ValueType::Float | ValueType::Int | ValueType::Bool)),
            NodeKind::CallFunction { export, .. } => {
                let child_height = validate_closure(program, *export, stack, memo_height, nodes)?;
                max_child_height = max_child_height.max(child_height);
                true
            }
            NodeKind::LibraryFunction { call } => {
                let s = call.spec();
                s.effect == CallableEffect::Compute
                    && s.call_kind == CallableKind::Function
                    && s.determinism == CallableDeterminism::InputDeterministic
                    && s.query_epoch == QueryEpoch::None
                    && s.host_context.is_none()
                    && s.capabilities.is_empty()
                    && call.inputs().keys().all(|id| {
                        matches!(
                            call.input_value_type(id),
                            Some(ValueType::Float | ValueType::Int | ValueType::Bool)
                        )
                    })
                    && call.outputs().keys().all(|id| {
                        matches!(
                            call.output_value_type(id),
                            Some(ValueType::Float | ValueType::Int | ValueType::Bool)
                        )
                    })
                    && matches!(
                        call.reference().implementation,
                        ImplementationRef::Builtin { .. }
                    )
                    && call.error_mode() != blueprint_definition::LibraryErrorMode::CaptureBusiness
            }
            _ => false,
        };
        if !accepted {
            let hint = match &node.kind {
                NodeKind::GetVariable { .. } | NodeKind::SetVariable { .. } => {
                    "; pass dynamic parameters as function inputs and map them via ui.plot_curve_create parameters instead of reading/writing blueprint variables"
                }
                _ => {
                    " (only pure scalar inputs, locals, constants, math expressions, scalar arithmetic/compare/branch, and pure numeric function calls are allowed)"
                }
            };
            return Err(fail(
                format!(
                    "node {} is not eligible for deterministic numeric sampling{hint}",
                    node.id
                ),
                program
                    .sources
                    .nodes
                    .get(&(entry.graph, node.id.clone()))
                    .cloned(),
            ));
        }
    }
    stack.pop();
    let height = max_child_height.saturating_add(1);
    memo_height.insert(function, height);
    Ok(height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CompiledEntry, EntryPort, Graph, Node};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    /// 构造独立 Graph 的纯函数 DAG 调用链（无任何共享 Graph、无循环），
    /// 分别验证 depth=64 通过、depth=65 即使短路径先访问共享中段节点也精确因深度超限被拒绝，且结果与遍历顺序无关。
    fn build_independent_dag_program(
        depth: usize,
        short_first: bool,
    ) -> (CompiledProgram, ExportId) {
        let mut ids = SystemIdGenerator;
        let owner = crate::SourceOwner {
            project: ids.generate::<crate::OwnerId>().into_raw(),
            resource: ids.generate::<crate::OwnerId>().into_raw(),
            definition: ids.generate(),
        };
        let mut p = CompiledProgram::new(owner);
        let x_port: PortId = ids.generate();
        let y_port: PortId = ids.generate();
        let fns: Vec<ExportId> = (0..depth).map(|_| ids.generate()).collect();
        let mid = depth / 2;

        for i in 0..depth {
            let gid: blueprint_definition::GraphId = ids.generate();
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
            if i + 1 == depth {
                g.connect("x", "out", "ret", &y_port.to_string()).unwrap();
            } else if i == 0 {
                let (short_name, long_name) = if short_first {
                    ("a_call_short", "z_call_long")
                } else {
                    ("z_call_short", "a_call_long")
                };
                g.add_node(Node::new(
                    short_name,
                    NodeKind::CallFunction {
                        export: fns[mid],
                        purity: FunctionPurity::Pure,
                        inputs: BTreeMap::from([(x_port.to_string(), ValueType::Float)]),
                        outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
                    },
                ));
                g.add_node(Node::new(
                    long_name,
                    NodeKind::CallFunction {
                        export: fns[1],
                        purity: FunctionPurity::Pure,
                        inputs: BTreeMap::from([(x_port.to_string(), ValueType::Float)]),
                        outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
                    },
                ));
                g.add_node(Node::new("add", NodeKind::Add));
                g.connect("x", "out", short_name, &x_port.to_string())
                    .unwrap();
                g.connect("x", "out", long_name, &x_port.to_string())
                    .unwrap();
                g.connect(short_name, &y_port.to_string(), "add", "lhs")
                    .unwrap();
                g.connect(long_name, &y_port.to_string(), "add", "rhs")
                    .unwrap();
                g.connect("add", "sum", "ret", &y_port.to_string()).unwrap();
            } else {
                g.add_node(Node::new(
                    "call",
                    NodeKind::CallFunction {
                        export: fns[i + 1],
                        purity: FunctionPurity::Pure,
                        inputs: BTreeMap::from([(x_port.to_string(), ValueType::Float)]),
                        outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
                    },
                ));
                g.connect("x", "out", "call", &x_port.to_string()).unwrap();
                g.connect("call", &y_port.to_string(), "ret", &y_port.to_string())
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
        (p, fns[0])
    }

    #[test]
    fn numeric_closure_dfs_depth_64_ok_and_65_rejected_order_independent() {
        // 64 层独立图共享 DAG 必须通过（短路径先访问不误报、也不超限）
        let (p64, root64) = build_independent_dag_program(64, true);
        let mut stack = Vec::new();
        let mut memo = BTreeMap::new();
        let mut nodes = 0;
        let h = validate_closure(&p64, root64, &mut stack, &mut memo, &mut nodes)
            .expect("64-deep independent DAG must pass");
        assert_eq!(h, 64);

        // 65 层独立图共享 DAG：无论先走短路径还是先走长路径，都必须精确因深度超限被拒绝
        for short_first in [true, false] {
            let (p65, root65) = build_independent_dag_program(65, short_first);
            let mut stack = Vec::new();
            let mut memo = BTreeMap::new();
            let mut nodes = 0;
            let err = validate_closure(&p65, root65, &mut stack, &mut memo, &mut nodes)
                .expect_err("65-deep independent DAG must fail depth limit");
            assert_eq!(
                err.message, "numeric function recursion or call depth limit",
                "short_first={short_first}"
            );
        }
    }
    /// 构造多函数共用同一张图的纯函数 DAG 调用链：66 个 entry 共用一张图、
    /// 靠各自的 begin 节点区分（合法形状）。图中还放一个不可达的不纯节点与
    /// 一个不可达的自调用节点，校验不得因它们误拒（整图扫描时代的假阳性来源）。
    fn build_shared_graph_dag_program(
        depth: usize,
        short_first: bool,
    ) -> (CompiledProgram, ExportId) {
        let mut ids = SystemIdGenerator;
        let owner = crate::SourceOwner {
            project: ids.generate::<crate::OwnerId>().into_raw(),
            resource: ids.generate::<crate::OwnerId>().into_raw(),
            definition: ids.generate(),
        };
        let mut p = CompiledProgram::new(owner);
        let x_port: PortId = ids.generate();
        let y_port: PortId = ids.generate();
        let fns: Vec<ExportId> = (0..depth).map(|_| ids.generate()).collect();
        let mid = depth / 2;
        let gid: blueprint_definition::GraphId = ids.generate();
        let mut g = Graph::new();
        g.add_node(Node::new(
            "x",
            NodeKind::Input {
                name: x_port.to_string(),
                ty: ValueType::Float,
            },
        ));
        // 不可达的不纯节点与自调用节点：整图扫描会误拒，可达性遍历必须忽略。
        g.add_node(Node::new("unreachable_delay", NodeKind::Delay));
        g.add_node(Node::new(
            "unreachable_self_call",
            NodeKind::CallFunction {
                export: fns[0],
                purity: FunctionPurity::Pure,
                inputs: BTreeMap::from([(x_port.to_string(), ValueType::Float)]),
                outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
            },
        ));
        let call_kind = |export: ExportId| NodeKind::CallFunction {
            export,
            purity: FunctionPurity::Pure,
            inputs: BTreeMap::from([(x_port.to_string(), ValueType::Float)]),
            outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
        };
        for i in 0..depth {
            let begin = format!("begin{i}");
            let ret = format!("ret{i}");
            g.add_node(Node::new(&begin, NodeKind::BeginPlay));
            g.add_node(Node::new(
                &ret,
                NodeKind::Return {
                    outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
                },
            ));
            if i + 1 == depth {
                g.connect("x", "out", &ret, &y_port.to_string()).unwrap();
            } else if i == 0 {
                let (short_name, long_name) = if short_first {
                    ("a_call_short", "z_call_long")
                } else {
                    ("z_call_short", "a_call_long")
                };
                g.add_node(Node::new(short_name, call_kind(fns[mid])));
                g.add_node(Node::new(long_name, call_kind(fns[1])));
                g.add_node(Node::new("add0", NodeKind::Add));
                g.connect("x", "out", short_name, &x_port.to_string())
                    .unwrap();
                g.connect("x", "out", long_name, &x_port.to_string())
                    .unwrap();
                g.connect(short_name, &y_port.to_string(), "add0", "lhs")
                    .unwrap();
                g.connect(long_name, &y_port.to_string(), "add0", "rhs")
                    .unwrap();
                g.connect("add0", "sum", &ret, &y_port.to_string()).unwrap();
            } else {
                let call = format!("call{i}");
                g.add_node(Node::new(&call, call_kind(fns[i + 1])));
                g.connect("x", "out", &call, &x_port.to_string()).unwrap();
                g.connect(&call, &y_port.to_string(), &ret, &y_port.to_string())
                    .unwrap();
            }
            g.connect_execution(&begin, "then", &ret).unwrap();
            p.entries.insert(
                EntryKey::Function(fns[i]),
                CompiledEntry {
                    graph: gid,
                    node: begin,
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
        p.graphs.insert(gid, Arc::new(g));
        (p, fns[0])
    }

    #[test]
    fn numeric_closure_shared_graph_reachability_and_depth_boundary() {
        // 共用图浅链（深度 4）：不得因图中其他函数的节点/不可达不纯节点误拒。
        let (p4, root4) = build_shared_graph_dag_program(4, true);
        let mut stack = Vec::new();
        let mut memo = BTreeMap::new();
        let mut nodes = 0;
        let h = validate_closure(&p4, root4, &mut stack, &mut memo, &mut nodes)
            .expect("4-deep shared-graph DAG must pass (no whole-graph false rejection)");
        assert_eq!(h, 4);

        // 共用图深度恰好 64：边界通过。
        let (p64, root64) = build_shared_graph_dag_program(64, true);
        let mut stack = Vec::new();
        let mut memo = BTreeMap::new();
        let mut nodes = 0;
        let h = validate_closure(&p64, root64, &mut stack, &mut memo, &mut nodes)
            .expect("64-deep shared-graph DAG must pass");
        assert_eq!(h, 64);

        // 共用图深度 65：无论短/长路径谁先访问，都必须精确因深度超限被拒绝
        // （共用图是唯一能造出 >64 深度的形状，graphs<=64 不在此层拦截）。
        for short_first in [true, false] {
            let (p65, root65) = build_shared_graph_dag_program(65, short_first);
            let mut stack = Vec::new();
            let mut memo = BTreeMap::new();
            let mut nodes = 0;
            let err = validate_closure(&p65, root65, &mut stack, &mut memo, &mut nodes)
                .expect_err("65-deep shared-graph DAG must fail depth limit");
            assert_eq!(
                err.message, "numeric function recursion or call depth limit",
                "short_first={short_first}"
            );
        }
    }
}
