use crate::program::HostOperation;
use blueprint_definition::{BindingId, EventId, ExportId, VariableId};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::value::{Value, ValueType};

mod flow_returns;
pub use flow_returns::{implicit_exits_before, literal_loop_nonempty, nodes_with_implicit_exit};

pub type NodeId = String;

/// 节点类型定义。
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    GetLocal {
        variable: blueprint_definition::LocalVariableId,
        ty: ValueType,
    },
    SetLocal {
        variable: blueprint_definition::LocalVariableId,
        ty: ValueType,
    },

    ArrayMake {
        ty: crate::TypeKey,
        element: ValueType,
        count: u32,
    },
    ArrayGet {
        ty: crate::TypeKey,
        element: ValueType,
    },
    ArraySet {
        ty: crate::TypeKey,
        element: ValueType,
    },
    StructMake {
        ty: crate::TypeKey,
        fields: BTreeMap<blueprint_definition::FieldId, ValueType>,
    },
    StructGet {
        ty: crate::TypeKey,
        field: blueprint_definition::FieldId,
        field_type: ValueType,
    },
    StructSet {
        ty: crate::TypeKey,
        field: blueprint_definition::FieldId,
        field_type: ValueType,
    },
    EnumConst {
        ty: crate::TypeKey,
        variant: blueprint_definition::VariantId,
    },
    EnumIs {
        ty: crate::TypeKey,
        variant: blueprint_definition::VariantId,
    },
    ForEach {
        ty: crate::TypeKey,
        body: crate::EntryKey,
    },

    FlowControl(crate::FlowControl),
    BeginPlay,
    Branch,
    Delay,
    Input {
        name: String,
        ty: ValueType,
    },
    Const {
        value: Value,
    },
    Add,
    Mul,
    Subtract,
    Divide,
    Equal,
    Compare {
        mode: blueprint_definition::CompareMode,
    },
    Less,
    Not,
    Cast {
        ty: ValueType,
    },
    GetVariable {
        variable: VariableId,
        ty: ValueType,
    },
    SetVariable {
        variable: VariableId,
        ty: ValueType,
    },
    SelfValue,
    OwnerValue,
    GetBinding {
        binding: BindingId,
        ty: ValueType,
    },
    LibraryFunction {
        call: std::sync::Arc<crate::CompiledLibraryCall>,
    },
    LibraryTask {
        call: std::sync::Arc<crate::CompiledLibraryCall>,
    },
    HostQuery {
        operation: HostOperation,
        inputs: BTreeMap<String, ValueType>,
        outputs: BTreeMap<String, ValueType>,
    },
    HostCommand {
        operation: HostOperation,
        inputs: BTreeMap<String, ValueType>,
        outputs: BTreeMap<String, ValueType>,
    },
    HostTask {
        operation: HostOperation,
        inputs: BTreeMap<String, ValueType>,
        outputs: BTreeMap<String, ValueType>,
    },
    EmitEvent {
        event: EventId,
        inputs: BTreeMap<String, ValueType>,
    },
    WaitEvent {
        event: EventId,
        outputs: BTreeMap<String, ValueType>,
    },
    Yield,
    CallFunction {
        export: ExportId,
        purity: blueprint_definition::FunctionPurity,
        inputs: BTreeMap<String, ValueType>,
        outputs: BTreeMap<String, ValueType>,
    },
    CallTask {
        export: ExportId,
        inputs: BTreeMap<String, ValueType>,
        outputs: BTreeMap<String, ValueType>,
    },
    PublicCall {
        import: blueprint_definition::ImportId,
        inputs: BTreeMap<String, ValueType>,
        outputs: BTreeMap<String, ValueType>,
    },
    GetPublicProperty {
        import: blueprint_definition::ImportId,
        port: blueprint_definition::PortId,
        ty: ValueType,
    },
    SubscribePublicSignal {
        import: blueprint_definition::ImportId,
        event: EventId,
    },
    Return {
        outputs: BTreeMap<String, ValueType>,
    },
    Conditional,
    Loop,
    Event {
        name: String,
        ty: ValueType,
    },
    AsyncWait {
        key: String,
        ty: ValueType,
    },
    ConsoleLog {
        prefix: Option<String>,
    },
    PrintString,
    And,
    Or,
    NearlyEqual,
    Clamp,
    Select,
    SelectInt,
    FormatText {
        arguments: usize,
    },
    Append,
    Timeline(std::sync::Arc<blueprint_definition::TimelineDefinition>),
    MathExpression(std::sync::Arc<blueprint_definition::MathExpression>),
    SubGraph {
        graph: Arc<Graph>,
        entry: NodeId,
        output_pin: String,
        output_ty: ValueType,
        input_map: HashMap<String, String>,
    },
    Output {
        name: String,
        expected: ValueType,
    },
}

/// Node definition stored in a graph.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub label: Option<String>,
    pub kind: NodeKind,
    /// 输入 pin -> (来源节点, 来源 pin)
    pub inputs: HashMap<String, (NodeId, String)>,
    pub input_types: HashMap<String, ValueType>,
    pub output_types: HashMap<String, ValueType>,
    pub outputs: Vec<String>,
    /// 执行输出 pin -> 后继节点。
    pub execution_outputs: HashMap<String, NodeId>,
    /// 特殊执行入口；主入口无需单独记录。
    pub execution_input_pins: HashMap<String, String>,
}

impl Node {
    pub fn new(id: impl Into<String>, kind: NodeKind) -> Self {
        let mut input_types = HashMap::new();
        let mut output_types = HashMap::new();
        let outputs: Vec<String> = match &kind {
            NodeKind::ArrayMake { ty, element, count } => {
                for index in 0..(*count).min(256) {
                    input_types.insert(format!("item{index}"), element.clone());
                }
                output_types.insert("out".into(), ValueType::Typed(ty.clone()));
                vec!["out".into()]
            }
            NodeKind::ArrayGet { ty, element } => {
                input_types.insert("array".into(), ValueType::Typed(ty.clone()));
                input_types.insert("index".into(), ValueType::Int);
                output_types.insert("out".into(), element.clone());
                vec!["out".into()]
            }
            NodeKind::ArraySet { ty, element } => {
                input_types.insert("array".into(), ValueType::Typed(ty.clone()));
                input_types.insert("index".into(), ValueType::Int);
                input_types.insert("value".into(), element.clone());
                output_types.insert("out".into(), ValueType::Typed(ty.clone()));
                vec!["out".into()]
            }
            NodeKind::StructMake { ty, fields } => {
                for (field, field_type) in fields.iter().take(256) {
                    input_types.insert(field.to_string(), field_type.clone());
                }
                output_types.insert("out".into(), ValueType::Typed(ty.clone()));
                vec!["out".into()]
            }
            NodeKind::StructGet { ty, field_type, .. } => {
                input_types.insert("struct".into(), ValueType::Typed(ty.clone()));
                output_types.insert("out".into(), field_type.clone());
                vec!["out".into()]
            }
            NodeKind::StructSet { ty, field_type, .. } => {
                input_types.insert("struct".into(), ValueType::Typed(ty.clone()));
                input_types.insert("value".into(), field_type.clone());
                output_types.insert("out".into(), ValueType::Typed(ty.clone()));
                vec!["out".into()]
            }
            NodeKind::EnumConst { ty, .. } => {
                output_types.insert("out".into(), ValueType::Typed(ty.clone()));
                vec!["out".into()]
            }
            NodeKind::EnumIs { ty, .. } => {
                input_types.insert("in".into(), ValueType::Typed(ty.clone()));
                output_types.insert("out".into(), ValueType::Bool);
                vec!["out".into()]
            }
            NodeKind::ForEach { ty, .. } => {
                input_types.insert("array".into(), ValueType::Typed(ty.clone()));
                output_types.insert("count".into(), ValueType::Int);
                vec!["count".into()]
            }

            NodeKind::FlowControl(flow) => {
                for (pin, ty) in flow.data_inputs() {
                    input_types.insert((*pin).into(), ty.clone());
                }
                for (pin, ty) in flow.data_outputs() {
                    output_types.insert((*pin).into(), ty.clone());
                }
                flow.data_outputs().iter().map(|(pin, _)| (*pin).into()).collect()
            }
            NodeKind::BeginPlay => vec![],
            NodeKind::Branch => {
                input_types.insert("condition".into(), ValueType::Bool);
                vec![]
            }
            NodeKind::Delay => {
                input_types.insert("duration".into(), ValueType::Float);
                vec![]
            }
            NodeKind::Input { ty, .. } => {
                output_types.insert("out".into(), ty.clone());
                vec!["out".into()]
            }
            NodeKind::Const { value } => {
                output_types.insert("out".into(), value.value_type());
                vec!["out".into()]
            }
            NodeKind::Add => {
                input_types.insert("lhs".into(), ValueType::Any);
                input_types.insert("rhs".into(), ValueType::Any);
                output_types.insert("sum".into(), ValueType::Any);
                vec!["sum".into()]
            }
            NodeKind::Mul => {
                input_types.insert("lhs".into(), ValueType::Any);
                input_types.insert("rhs".into(), ValueType::Any);
                output_types.insert("prod".into(), ValueType::Any);
                vec!["prod".into()]
            }
            NodeKind::Subtract
            | NodeKind::Divide
            | NodeKind::Equal
            | NodeKind::Less
            | NodeKind::Compare { .. } => {
                input_types.insert("lhs".into(), ValueType::Any);
                input_types.insert("rhs".into(), ValueType::Any);
                output_types.insert(
                    "out".into(),
                    if matches!(
                        kind,
                        NodeKind::Equal | NodeKind::Less | NodeKind::Compare { .. }
                    ) {
                        ValueType::Bool
                    } else {
                        ValueType::Any
                    },
                );
                vec!["out".into()]
            }
            NodeKind::Not => {
                input_types.insert("in".into(), ValueType::Bool);
                output_types.insert("out".into(), ValueType::Bool);
                vec!["out".into()]
            }
            NodeKind::And | NodeKind::Or => {
                input_types.insert("lhs".into(), ValueType::Bool);
                input_types.insert("rhs".into(), ValueType::Bool);
                output_types.insert("out".into(), ValueType::Bool);
                vec!["out".into()]
            }
            NodeKind::NearlyEqual => {
                input_types.insert("lhs".into(), ValueType::Any);
                input_types.insert("rhs".into(), ValueType::Any);
                input_types.insert("tolerance".into(), ValueType::Any);
                output_types.insert("out".into(), ValueType::Bool);
                vec!["out".into()]
            }
            NodeKind::Clamp => {
                input_types.insert("value".into(), ValueType::Any);
                input_types.insert("min".into(), ValueType::Any);
                input_types.insert("max".into(), ValueType::Any);
                output_types.insert("out".into(), ValueType::Float);
                vec!["out".into()]
            }
            NodeKind::Select => {
                input_types.insert("condition".into(), ValueType::Bool);
                input_types.insert("true_value".into(), ValueType::Any);
                input_types.insert("false_value".into(), ValueType::Any);
                output_types.insert("out".into(), ValueType::Any);
                vec!["out".into()]
            }
            NodeKind::SelectInt => {
                input_types.insert("index".into(), ValueType::Int);
                input_types.insert("option_0".into(), ValueType::Any);
                input_types.insert("option_1".into(), ValueType::Any);
                input_types.insert("option_2".into(), ValueType::Any);
                input_types.insert("option_3".into(), ValueType::Any);
                input_types.insert("default".into(), ValueType::Any);
                output_types.insert("out".into(), ValueType::Any);
                vec!["out".into()]
            }
            NodeKind::Cast { ty } => {
                input_types.insert("in".into(), ValueType::Any);
                output_types.insert("out".into(), ty.clone());
                vec!["out".into()]
            }
            NodeKind::GetPublicProperty { port, ty, .. } => {
                input_types.insert("target".into(), ValueType::Handle);
                output_types.insert(port.to_string(), ty.clone());
                vec![port.to_string()]
            }
            NodeKind::SubscribePublicSignal { .. } => {
                input_types.insert("target".into(), ValueType::Handle);
                vec![]
            }
            NodeKind::GetVariable { ty, .. }
            | NodeKind::GetBinding { ty, .. }
            | NodeKind::GetLocal { ty, .. } => {
                output_types.insert("out".into(), ty.clone());
                vec!["out".into()]
            }
            NodeKind::SetVariable { ty, .. } | NodeKind::SetLocal { ty, .. } => {
                input_types.insert("value".into(), ty.clone());
                output_types.insert("out".into(), ty.clone());
                vec!["out".into()]
            }
            NodeKind::SelfValue | NodeKind::OwnerValue => {
                output_types.insert("out".into(), ValueType::Handle);
                vec!["out".into()]
            }
            NodeKind::LibraryFunction { call } | NodeKind::LibraryTask { call } => {
                input_types.extend(call.input_types());
                output_types.extend(call.output_types());
                output_types.extend(call.error_output_types());
                output_types.keys().cloned().collect()
            }
            NodeKind::HostQuery {
                inputs, outputs, ..
            }
            | NodeKind::HostCommand {
                inputs, outputs, ..
            }
            | NodeKind::HostTask {
                inputs, outputs, ..
            }
            | NodeKind::CallFunction {
                inputs, outputs, ..
            }
            | NodeKind::PublicCall {
                inputs, outputs, ..
            }
            | NodeKind::CallTask {
                inputs, outputs, ..
            } => {
                input_types.extend(inputs.iter().map(|(name, ty)| (name.clone(), ty.clone())));
                output_types.extend(outputs.iter().map(|(name, ty)| (name.clone(), ty.clone())));
                outputs.keys().cloned().collect()
            }
            NodeKind::EmitEvent { inputs, .. } | NodeKind::Return { outputs: inputs } => {
                input_types.extend(inputs.iter().map(|(name, ty)| (name.clone(), ty.clone())));
                vec![]
            }
            NodeKind::WaitEvent { outputs, .. } => {
                output_types.extend(outputs.iter().map(|(name, ty)| (name.clone(), ty.clone())));
                outputs.keys().cloned().collect()
            }
            NodeKind::Yield => vec![],
            NodeKind::Conditional => {
                input_types.insert("condition".into(), ValueType::Bool);
                input_types.insert("true".into(), ValueType::Any);
                input_types.insert("false".into(), ValueType::Any);
                output_types.insert("out".into(), ValueType::Any);
                vec!["out".into()]
            }
            NodeKind::Loop => {
                input_types.insert("count".into(), ValueType::Int);
                input_types.insert("body".into(), ValueType::Any);
                output_types.insert("out".into(), ValueType::Any);
                vec!["out".into()]
            }
            NodeKind::Event { ty, .. } => {
                output_types.insert("out".into(), ty.clone());
                vec!["out".into()]
            }
            NodeKind::AsyncWait { ty, .. } => {
                output_types.insert("out".into(), ty.clone());
                vec!["out".into()]
            }
            NodeKind::ConsoleLog { .. } => {
                input_types.insert("in".into(), ValueType::Any);
                output_types.insert("out".into(), ValueType::Any);
                vec!["out".into()]
            }
            NodeKind::PrintString => {
                input_types.insert("in".into(), ValueType::Str);
                input_types.insert("print_to_screen".into(), ValueType::Bool);
                input_types.insert("print_to_log".into(), ValueType::Bool);
                input_types.insert("text_color".into(), ValueType::Color);
                input_types.insert("duration".into(), ValueType::Float);
                input_types.insert("key".into(), ValueType::Name);
                output_types.insert("out".into(), ValueType::Str);
                vec!["out".into()]
            }
            NodeKind::FormatText { arguments } => {
                input_types.insert("format".into(), ValueType::Str);
                for index in 0..*arguments {
                    input_types.insert(format!("arg{index}"), ValueType::Str);
                }
                output_types.insert("out".into(), ValueType::Str);
                vec!["out".into()]
            }
            NodeKind::Timeline(def) => {
                input_types.insert("new_time".into(), ValueType::Float);
                output_types.insert("direction".into(), ValueType::Name);
                let mut outs = vec!["direction".to_string()];
                for track in &def.tracks {
                    let ty = match &track.kind {
                        blueprint_definition::TimelineTrackKind::Float { .. } => ValueType::Float,
                        blueprint_definition::TimelineTrackKind::Vector { .. } => ValueType::Vector,
                        blueprint_definition::TimelineTrackKind::Color { .. } => ValueType::Color,
                        blueprint_definition::TimelineTrackKind::Event { .. } => continue,
                    };
                    output_types.insert(track.id.clone(), ty);
                    outs.push(track.id.clone());
                }
                outs
            }
            NodeKind::MathExpression(expr) => {
                for input in expr.inputs() {
                    let ty = match input.data_type {
                        blueprint_definition::MathExprType::Number => ValueType::Float,
                        blueprint_definition::MathExprType::Boolean => ValueType::Bool,
                        blueprint_definition::MathExprType::Vector => ValueType::Vector,
                    };
                    input_types.insert(input.name.clone(), ty);
                }
                let out_ty = match expr.output_type() {
                    blueprint_definition::MathExprType::Number => ValueType::Float,
                    blueprint_definition::MathExprType::Boolean => ValueType::Bool,
                    blueprint_definition::MathExprType::Vector => ValueType::Vector,
                };
                output_types.insert(
                    blueprint_definition::MATH_EXPRESSION_OUTPUT_PIN_ID.into(),
                    out_ty,
                );
                vec![blueprint_definition::MATH_EXPRESSION_OUTPUT_PIN_ID.into()]
            }
            NodeKind::Append => {
                input_types.insert("a".into(), ValueType::Str);
                input_types.insert("b".into(), ValueType::Str);
                output_types.insert("out".into(), ValueType::Str);
                vec!["out".into()]
            }
            NodeKind::SubGraph {
                output_pin,
                output_ty,
                input_map,
                ..
            } => {
                for local_pin in input_map.keys() {
                    input_types.insert(local_pin.clone(), ValueType::Any);
                }
                output_types.insert(output_pin.clone(), output_ty.clone());
                vec![output_pin.clone()]
            }
            NodeKind::Output { expected, .. } => {
                input_types.insert("in".into(), expected.clone());
                vec![]
            }
        };

        Self {
            id: id.into(),
            label: None,
            kind,
            inputs: HashMap::new(),
            input_types,
            output_types,
            outputs,
            execution_outputs: HashMap::new(),
            execution_input_pins: HashMap::new(),
        }
    }

    pub fn input_type(&self, pin: &str) -> ValueType {
        self.input_types.get(pin).unwrap_or(&ValueType::Any).clone()
    }

    pub fn output_type(&self, pin: &str) -> ValueType {
        self.output_types
            .get(pin)
            .unwrap_or(&ValueType::Any)
            .clone()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub nodes: HashMap<NodeId, Node>,
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, node: Node) {
        self.nodes.insert(node.id.clone(), node);
    }

    pub fn connect(
        &mut self,
        from_node: &str,
        from_pin: &str,
        to_node: &str,
        to_pin: &str,
    ) -> Result<(), String> {
        let from = self
            .nodes
            .get(from_node)
            .ok_or_else(|| format!("from node {} not found", from_node))?;
        let to = self
            .nodes
            .get(to_node)
            .ok_or_else(|| format!("to node {} not found", to_node))?;
        let from_ty = from
            .output_types
            .get(from_pin)
            .ok_or_else(|| format!("output pin {from_node}.{from_pin} not found"))?
            .clone();
        let to_ty = to
            .input_types
            .get(to_pin)
            .ok_or_else(|| format!("input pin {to_node}.{to_pin} not found"))?
            .clone();
        if !from.outputs.iter().any(|output| output == from_pin) {
            return Err(format!("unsupported value output {from_node}.{from_pin}"));
        }
        if !to_ty.can_cast_from(&from_ty) {
            return Err(format!(
                "type mismatch: {}.{} ({:?}) -> {}.{} ({:?})",
                from_node, from_pin, from_ty, to_node, to_pin, to_ty
            ));
        }

        if let Some(n) = self.nodes.get_mut(to_node) {
            n.inputs
                .insert(to_pin.into(), (from_node.into(), from_pin.into()));
        }
        Ok(())
    }

    /// Validates public graph data without recursive traversal. Query/editor
    /// validation is not a prerequisite for safely executing a hand-built graph.
    pub fn validate(&self) -> Result<(), String> {
        let mut pending = HashMap::new();
        let mut downstream: HashMap<&str, Vec<&str>> = HashMap::new();
        for (id, node) in &self.nodes {
            if id != &node.id {
                return Err(format!("node map key differs from id {id}"));
            }
            pending.insert(
                id.as_str(),
                node.inputs
                    .values()
                    .filter(|(source, _)| {
                        self.nodes
                            .get(source)
                            .is_some_and(|node| !node.kind.is_effect())
                    })
                    .count(),
            );
            for (pin, (source, output)) in &node.inputs {
                let from = self
                    .nodes
                    .get(source)
                    .ok_or_else(|| format!("node not found: {source}"))?;
                let from_ty = from
                    .output_types
                    .get(output)
                    .ok_or_else(|| format!("output pin {source}.{output} not found"))?;
                let to_ty = node
                    .input_types
                    .get(pin)
                    .ok_or_else(|| format!("input pin {id}.{pin} not found"))?;
                if !to_ty.can_cast_from(from_ty) || !from.outputs.contains(output) {
                    return Err(format!(
                        "invalid data connection {source}.{output} -> {id}.{pin}"
                    ));
                }
                if !from.kind.is_effect() {
                    downstream.entry(source).or_default().push(id);
                }
            }
            if let NodeKind::FlowControl(flow) = &node.kind {
                flow.validate()?;
                if node.input_types.len() != flow.data_inputs().len()
                    || node.output_types.len() != flow.data_outputs().len()
                    || node.outputs.len() != flow.data_outputs().len()
                    || flow.data_outputs().iter().any(|(pin, _)| !node.outputs.iter().any(|s| s == *pin))
                    || flow.data_inputs().iter()
                        .any(|(key, ty)| node.input_types.get(*key) != Some(ty))
                    || flow.data_outputs().iter()
                        .any(|(key, ty)| node.output_types.get(*key) != Some(ty))
                {
                    return Err(format!("invalid flow control data signature: {id}"));
                }
            }
            for (out, input) in &node.execution_input_pins {
                let target = node.execution_outputs.get(out).and_then(|id| self.nodes.get(id));
                if !target.is_some_and(|target| target.kind.has_control_input(input)) {
                    return Err(format!("invalid execution input {id}.{out} -> {input}"));
                }
            }
            for (pin, target) in &node.execution_outputs {
                if !node.kind.has_execution_output(pin)
                    || !self
                        .nodes
                        .get(target)
                        .is_some_and(|target| target.kind.has_execution_input())
                {
                    return Err(format!(
                        "invalid execution connection {id}.{pin} -> {target}"
                    ));
                }
            }
        }
        let mut ready: Vec<_> = pending
            .iter()
            .filter_map(|(id, count)| (*count == 0).then_some(*id))
            .collect();
        let mut visited = 0;
        while let Some(id) = ready.pop() {
            visited += 1;
            if let Some(targets) = downstream.get(id) {
                for target in targets {
                    let count = pending.get_mut(target).expect("validated target");
                    *count -= 1;
                    if *count == 0 {
                        ready.push(*target);
                    }
                }
            }
        }
        if visited != self.nodes.len() {
            return Err("data graph contains a cycle".into());
        }
        Ok(())
    }

    /// Connects one execution output to the execution input of another node.
    pub fn connect_execution(
        &mut self,
        from_node: &str,
        from_pin: &str,
        to_node: &str,
    ) -> Result<(), String> {
        self.connect_execution_pin(from_node, from_pin, to_node, "exec")
    }

    /// 连接到指定执行入口，覆盖旧连线时同步替换目标入口。
    pub fn connect_execution_pin(
        &mut self,
        from_node: &str,
        from_pin: &str,
        to_node: &str,
        to_pin: &str,
    ) -> Result<(), String> {
        let from = self
            .nodes
            .get(from_node)
            .ok_or_else(|| format!("from node {} not found", from_node))?;
        let to = self
            .nodes
            .get(to_node)
            .ok_or_else(|| format!("to node {} not found", to_node))?;
        if !from.kind.has_execution_output(from_pin) {
            return Err(format!(
                "execution output {}.{} not found",
                from_node, from_pin
            ));
        }
        if !to.kind.has_execution_input() {
            return Err(format!("node {} has no execution input", to_node));
        }
        if to_pin != "exec" && !to.kind.has_control_input(to_pin) {
            return Err(format!("execution input {to_node}.{to_pin} not found"));
        }
        let source = self.nodes.get_mut(from_node).expect("validated execution source");
        if to_pin == "exec" {
            source.execution_input_pins.remove(from_pin);
        } else {
            source.execution_input_pins.insert(from_pin.into(), to_pin.into());
        }
        source.execution_outputs
            .insert(from_pin.into(), to_node.into());
        Ok(())
    }
}

impl NodeKind {
    /// Internal Branch/Return/SetLocal are control and frame state, not external effects.
    pub fn has_external_effect(&self) -> bool {
        if let Self::FlowControl(flow) = self {
            return flow.stateful();
        }
        if let Self::LibraryFunction { call } | Self::LibraryTask { call } = self {
            return call.is_write();
        }
        matches!(
            self,
            Self::SetVariable { .. }
                | Self::ConsoleLog { .. }
                | Self::PrintString
                | Self::Timeline(_)
                | Self::HostCommand { .. }
                | Self::HostTask { .. }
                | Self::EmitEvent { .. }
                | Self::PublicCall { .. }
                | Self::SubscribePublicSignal { .. }
        )
    }

    pub fn can_suspend(&self) -> bool {
        if matches!(self, Self::LibraryTask { .. }) {
            return true;
        }
        matches!(
            self,
            Self::Delay
                | Self::Timeline(_)
                | Self::WaitEvent { .. }
                | Self::HostTask { .. }
                | Self::CallTask { .. }
                | Self::PublicCall { .. }
                | Self::AsyncWait { .. }
        )
    }

    pub fn is_effect(&self) -> bool {
        self.has_execution_input() || matches!(self, Self::Output { .. })
    }

    pub(crate) fn has_control_input(&self, pin: &str) -> bool {
        match self {
            Self::FlowControl(flow) => flow.has_control_input(pin),
            Self::Timeline(_) => matches!(
                pin,
                "play" | "play_from_start" | "stop" | "reverse" | "reverse_from_end" | "set_new_time"
            ),
            _ => false,
        }
    }

    pub fn has_execution_input(&self) -> bool {
        if let Self::LibraryFunction { call } = self {
            return call.is_write()
                || call.error_mode() == blueprint_definition::LibraryErrorMode::CaptureBusiness;
        }
        if matches!(self, Self::LibraryTask { .. }) {
            return true;
        }
        matches!(
            self,
            Self::FlowControl(_)
                | Self::Timeline(_)
                | Self::Branch
                | Self::ForEach { .. }
                | Self::Delay
                | Self::ConsoleLog { .. }
                | Self::PrintString
                | Self::SetLocal { .. }
                | Self::SetVariable { .. }
                | Self::HostCommand { .. }
                | Self::HostTask { .. }
                | Self::EmitEvent { .. }
                | Self::WaitEvent { .. }
                | Self::Yield
                | Self::CallFunction {
                    purity: blueprint_definition::FunctionPurity::Impure,
                    ..
                }
                | Self::CallTask { .. }
                | Self::PublicCall { .. }
                | Self::SubscribePublicSignal { .. }
                | Self::Return { .. }
        )
    }

    pub fn has_execution_output(&self, pin: &str) -> bool {
        match self {
            Self::FlowControl(flow) => flow.has_output(pin),
            Self::Timeline(def) => {
                pin == "update" || pin == "finished" || def.has_event_track(pin)
            }
            Self::LibraryFunction { call } => {
                (call.is_write()
                    || call.error_mode() == blueprint_definition::LibraryErrorMode::CaptureBusiness)
                    && pin == "then"
                    || call.error_mode() == blueprint_definition::LibraryErrorMode::CaptureBusiness
                        && pin == "failed"
            }
            Self::LibraryTask { call } => {
                pin == "completed"
                    || pin == "failed"
                        && call.error_mode()
                            == blueprint_definition::LibraryErrorMode::CaptureBusiness
            }
            Self::BeginPlay | Self::ConsoleLog { .. } | Self::PrintString => pin == "then",
            Self::Branch => matches!(pin, "true" | "false"),
            Self::Delay
            | Self::ForEach { .. }
            | Self::HostTask { .. }
            | Self::WaitEvent { .. }
            | Self::CallTask { .. }
            | Self::PublicCall { .. } => pin == "completed",
            Self::SetVariable { .. }
            | Self::SetLocal { .. }
            | Self::HostCommand { .. }
            | Self::EmitEvent { .. }
            | Self::Yield
            | Self::CallFunction {
                purity: blueprint_definition::FunctionPurity::Impure,
                ..
            }
            | Self::SubscribePublicSignal { .. } => pin == "then",
            _ => false,
        }
    }
}
