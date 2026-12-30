//! Checked input-deterministic scalar functions for bounded numerical consumers.
//! No Plot, UI node, viewport, project or presentation dependency.
use crate::*;
use blueprint_definition::function_library::{
    CallableDeterminism, CallableEffect, CallableKind, ImplementationRef, QueryEpoch,
};
use blueprint_definition::{ExportId, FunctionPurity, PortId};
use std::{collections::BTreeMap, sync::Arc};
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
    if program.locals.get(&entry.graph).is_some_and(|locals| {
        locals.values().any(|l| {
            !matches!(
                l.data_type,
                ValueType::Float | ValueType::Int | ValueType::Bool
            )
        })
    }) {
        return Err(fail(
            "numeric function locals must be scalar numbers or booleans".into(),
            None,
        ));
    }
    stack.push(function);
    let mut max_child_height = 0usize;
    for node in graph.nodes.values() {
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
                let child_height =
                    validate_closure(program, *export, stack, memo_height, nodes)?;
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
