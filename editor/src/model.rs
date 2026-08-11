use std::collections::HashSet;

use blueprint::{Graph, Node, NodeKind as RuntimeNodeKind, Value};
use math::{Rect, Vec2};

pub type NodeId = u64;

const BEGIN_PLAY_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "then",
    "执行",
    PinType::Flow,
    PinDirection::Output,
)];
const BRANCH_PINS: [PinDefinition; 4] = [
    PinDefinition::new("exec", "执行", PinType::Flow, PinDirection::Input),
    PinDefinition::new("condition", "条件", PinType::Boolean, PinDirection::Input),
    PinDefinition::new("true", "True", PinType::Flow, PinDirection::Output),
    PinDefinition::new("false", "False", PinType::Flow, PinDirection::Output),
];
const FLOAT_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Number,
    PinDirection::Output,
)];
const MATH_PINS: [PinDefinition; 3] = [
    PinDefinition::new("a", "A", PinType::Number, PinDirection::Input),
    PinDefinition::new("b", "B", PinType::Number, PinDirection::Input),
    PinDefinition::new("result", "结果", PinType::Number, PinDirection::Output),
];
const PRINT_PINS: [PinDefinition; 3] = [
    PinDefinition::new("exec", "执行", PinType::Flow, PinDirection::Input),
    PinDefinition::new("value", "内容", PinType::String, PinDirection::Input),
    PinDefinition::new("then", "然后", PinType::Flow, PinDirection::Output),
];
const DELAY_PINS: [PinDefinition; 3] = [
    PinDefinition::new("exec", "执行", PinType::Flow, PinDirection::Input),
    PinDefinition::new("duration", "时长", PinType::Number, PinDirection::Input),
    PinDefinition::new("completed", "完成", PinType::Flow, PinDirection::Output),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeCategory {
    Events,
    Flow,
    Data,
    Math,
    Utilities,
}

impl NodeCategory {
    pub const ALL: [Self; 5] = [
        Self::Events,
        Self::Flow,
        Self::Data,
        Self::Math,
        Self::Utilities,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Events => "事件",
            Self::Flow => "流程控制",
            Self::Data => "数据",
            Self::Math => "数学",
            Self::Utilities => "工具",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeTemplate {
    BeginPlay,
    Branch,
    Float,
    Add,
    Multiply,
    PrintString,
    Delay,
}

impl NodeTemplate {
    pub const ALL: [Self; 7] = [
        Self::BeginPlay,
        Self::Branch,
        Self::Float,
        Self::Add,
        Self::Multiply,
        Self::PrintString,
        Self::Delay,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::BeginPlay => "事件 BeginPlay",
            Self::Branch => "分支",
            Self::Float => "浮点常量",
            Self::Add => "浮点 + 浮点",
            Self::Multiply => "浮点 × 浮点",
            Self::PrintString => "打印字符串",
            Self::Delay => "延迟",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::BeginPlay => "蓝图开始运行时触发",
            Self::Branch => "根据布尔值选择执行路径",
            Self::Float => "提供一个浮点数值",
            Self::Add => "将两个数值相加",
            Self::Multiply => "将两个数值相乘",
            Self::PrintString => "向运行日志写入一条消息",
            Self::Delay => "等待指定秒数后继续执行",
        }
    }

    pub const fn category(self) -> NodeCategory {
        match self {
            Self::BeginPlay => NodeCategory::Events,
            Self::Branch => NodeCategory::Flow,
            Self::Float => NodeCategory::Data,
            Self::Add | Self::Multiply => NodeCategory::Math,
            Self::PrintString | Self::Delay => NodeCategory::Utilities,
        }
    }

    pub const fn default_size(self) -> Vec2 {
        match self {
            Self::BeginPlay => Vec2::new(210.0, 112.0),
            Self::Branch => Vec2::new(220.0, 166.0),
            Self::Float => Vec2::new(200.0, 118.0),
            Self::Add | Self::Multiply => Vec2::new(210.0, 152.0),
            Self::PrintString => Vec2::new(230.0, 154.0),
            Self::Delay => Vec2::new(210.0, 142.0),
        }
    }

    pub fn pins(self) -> &'static [PinDefinition] {
        match self {
            Self::BeginPlay => &BEGIN_PLAY_PINS,
            Self::Branch => &BRANCH_PINS,
            Self::Float => &FLOAT_PINS,
            Self::Add | Self::Multiply => &MATH_PINS,
            Self::PrintString => &PRINT_PINS,
            Self::Delay => &DELAY_PINS,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PinDirection {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PinType {
    Flow,
    Boolean,
    Number,
    String,
    Any,
}

impl PinType {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Flow => "执行",
            Self::Boolean => "布尔",
            Self::Number => "浮点",
            Self::String => "字符串",
            Self::Any => "任意",
        }
    }

    pub fn accepts(self, other: Self) -> bool {
        self == other
            || matches!(self, Self::Any)
            || matches!(other, Self::Any)
            || matches!((self, other), (Self::String, Self::Number | Self::Boolean))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PinDefinition {
    pub id: &'static str,
    pub label: &'static str,
    pub data_type: PinType,
    pub direction: PinDirection,
}

impl PinDefinition {
    pub const fn new(
        id: &'static str,
        label: &'static str,
        data_type: PinType,
        direction: PinDirection,
    ) -> Self {
        Self {
            id,
            label,
            data_type,
            direction,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeProperty {
    Float(f64),
    Text(String),
    Boolean(bool),
    Duration(f64),
    None,
}

impl NodeProperty {
    pub fn display_value(&self) -> String {
        match self {
            Self::Float(value) => format!("{value:.1}"),
            Self::Text(value) => value.clone(),
            Self::Boolean(value) => value.to_string(),
            Self::Duration(value) => format!("{value:.2} s"),
            Self::None => "—".into(),
        }
    }

    fn for_template(template: NodeTemplate) -> Self {
        match template {
            NodeTemplate::Float => Self::Float(1.0),
            NodeTemplate::PrintString => Self::Text("Hello Cell".into()),
            NodeTemplate::Branch => Self::Boolean(true),
            NodeTemplate::Delay => Self::Duration(0.2),
            _ => Self::None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BlueprintNode {
    pub id: NodeId,
    pub template: NodeTemplate,
    pub title: String,
    pub position: Vec2,
    pub size: Vec2,
    pub enabled: bool,
    pub property: NodeProperty,
}

impl BlueprintNode {
    pub fn new(id: NodeId, template: NodeTemplate, position: Vec2) -> Self {
        Self {
            id,
            template,
            title: template.title().to_string(),
            position,
            size: template.default_size(),
            enabled: true,
            property: NodeProperty::for_template(template),
        }
    }

    pub fn rect(&self) -> Rect {
        Rect::from_min_max(self.position, self.position + self.size)
    }

    pub fn pin(&self, pin_index: usize) -> Option<&'static PinDefinition> {
        self.template.pins().get(pin_index)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlueprintConnection {
    pub from_node: NodeId,
    pub from_pin: usize,
    pub to_node: NodeId,
    pub to_pin: usize,
    pub data_type: PinType,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasView {
    pub origin: Vec2,
    pub zoom: f32,
    pub min_zoom: f32,
    pub max_zoom: f32,
}

impl Default for CanvasView {
    fn default() -> Self {
        Self {
            origin: Vec2::new(-35.0, -20.0),
            zoom: 0.85,
            min_zoom: 0.25,
            max_zoom: 2.5,
        }
    }
}

impl CanvasView {
    pub fn canvas_to_screen(self, point: Vec2, viewport_min: Vec2) -> Vec2 {
        viewport_min + (point - self.origin) * self.zoom
    }

    pub fn screen_to_canvas(self, point: Vec2, viewport_min: Vec2) -> Vec2 {
        self.origin + (point - viewport_min) / self.zoom
    }

    pub fn pan_screen(&mut self, delta: Vec2) {
        if delta.x.is_finite() && delta.y.is_finite() {
            self.origin -= delta / self.zoom.max(0.001);
        }
    }

    pub fn zoom_at(&mut self, screen: Vec2, viewport_min: Vec2, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let anchor = self.screen_to_canvas(screen, viewport_min);
        let next = (self.zoom * factor).clamp(self.min_zoom, self.max_zoom);
        if (next - self.zoom).abs() <= f32::EPSILON {
            return;
        }
        self.zoom = next;
        self.origin = anchor - (screen - viewport_min) / next;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RunState {
    Idle,
    Running,
    Completed(String),
    Stopped,
    Failed(String),
}

impl RunState {
    pub fn label(&self) -> &str {
        match self {
            Self::Idle => "就绪",
            Self::Running => "运行中",
            Self::Completed(message) | Self::Failed(message) => message,
            Self::Stopped => "已终止",
        }
    }

    pub const fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConnectionError {
    NodeNotFound,
    PinNotFound,
    DirectionMismatch,
    TypeMismatch { from: PinType, to: PinType },
    SameNode,
}

#[derive(Clone, Debug)]
pub struct CompiledBlueprint {
    pub graph: Graph,
    pub entry: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CompileError {
    NoExecutableNode,
    MultipleBeginPlay,
    InvalidProperty(NodeId),
    InvalidConnection(String),
    InvalidControlFlow(String),
}

#[derive(Clone, Debug)]
pub struct BlueprintEditor {
    pub view: CanvasView,
    pub nodes: Vec<BlueprintNode>,
    pub connections: Vec<BlueprintConnection>,
    pub selected_node: Option<NodeId>,
    pub run_state: RunState,
    next_node_id: NodeId,
}

impl Default for BlueprintEditor {
    fn default() -> Self {
        let mut editor = Self::new();
        let event = editor.add_node(NodeTemplate::BeginPlay, Vec2::new(100.0, 150.0));
        let lhs = editor.add_node(NodeTemplate::Float, Vec2::new(80.0, 390.0));
        let rhs = editor.add_node(NodeTemplate::Float, Vec2::new(80.0, 570.0));
        let add = editor.add_node(NodeTemplate::Add, Vec2::new(380.0, 450.0));
        let print = editor.add_node(NodeTemplate::PrintString, Vec2::new(610.0, 230.0));
        editor.node_mut(rhs).unwrap().property = NodeProperty::Float(2.0);

        editor.connect(event, 0, print, 0).unwrap();
        editor.connect(lhs, 0, add, 0).unwrap();
        editor.connect(rhs, 0, add, 1).unwrap();
        editor.connect(add, 2, print, 1).unwrap();
        editor.selected_node = Some(add);
        editor
    }
}

impl BlueprintEditor {
    pub fn new() -> Self {
        Self {
            view: CanvasView::default(),
            nodes: Vec::new(),
            connections: Vec::new(),
            selected_node: None,
            run_state: RunState::Idle,
            next_node_id: 1,
        }
    }

    pub fn add_node(&mut self, template: NodeTemplate, position: Vec2) -> NodeId {
        let id = self.next_node_id;
        self.next_node_id += 1;
        self.nodes.push(BlueprintNode::new(id, template, position));
        self.selected_node = Some(id);
        id
    }

    pub fn node(&self, id: NodeId) -> Option<&BlueprintNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut BlueprintNode> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    pub fn selected_node(&self) -> Option<&BlueprintNode> {
        self.selected_node.and_then(|id| self.node(id))
    }

    pub fn select_at(&mut self, canvas_position: Vec2) -> Option<NodeId> {
        let selected = self
            .nodes
            .iter()
            .rev()
            .find(|node| {
                let rect = node.rect();
                canvas_position.x >= rect.min.x
                    && canvas_position.x <= rect.max.x
                    && canvas_position.y >= rect.min.y
                    && canvas_position.y <= rect.max.y
            })
            .map(|node| node.id);
        self.selected_node = selected;
        selected
    }

    pub fn move_node(&mut self, id: NodeId, position: Vec2) -> bool {
        let Some(node) = self.node_mut(id) else {
            return false;
        };
        if !position.x.is_finite() || !position.y.is_finite() {
            return false;
        }
        node.position = position;
        true
    }

    pub fn connect(
        &mut self,
        from_node: NodeId,
        from_pin: usize,
        to_node: NodeId,
        to_pin: usize,
    ) -> Result<(), ConnectionError> {
        if from_node == to_node {
            return Err(ConnectionError::SameNode);
        }
        let from = self.node(from_node).ok_or(ConnectionError::NodeNotFound)?;
        let to = self.node(to_node).ok_or(ConnectionError::NodeNotFound)?;
        let from_pin_def = from.pin(from_pin).ok_or(ConnectionError::PinNotFound)?;
        let to_pin_def = to.pin(to_pin).ok_or(ConnectionError::PinNotFound)?;
        if from_pin_def.direction != PinDirection::Output
            || to_pin_def.direction != PinDirection::Input
        {
            return Err(ConnectionError::DirectionMismatch);
        }
        if !to_pin_def.data_type.accepts(from_pin_def.data_type) {
            return Err(ConnectionError::TypeMismatch {
                from: from_pin_def.data_type,
                to: to_pin_def.data_type,
            });
        }

        self.connections
            .retain(|connection| !(connection.to_node == to_node && connection.to_pin == to_pin));
        self.connections.push(BlueprintConnection {
            from_node,
            from_pin,
            to_node,
            to_pin,
            data_type: from_pin_def.data_type,
        });
        Ok(())
    }

    pub fn begin_run(&mut self) {
        self.run_state = RunState::Running;
    }

    pub fn complete_run(&mut self, message: impl Into<String>) {
        self.run_state = RunState::Completed(message.into());
    }

    pub fn fail_run(&mut self, message: impl Into<String>) {
        self.run_state = RunState::Failed(message.into());
    }

    pub fn stop_run(&mut self) {
        self.run_state = RunState::Stopped;
    }

    /// Compile data dependencies and execution-pin connections into the
    /// blueprint runtime IR. BeginPlay is the sole entry point; Branch selects
    /// one execution output and Delay resumes through `completed`.
    pub fn compile_runtime_graph(&self) -> Result<CompiledBlueprint, CompileError> {
        let mut graph = Graph::new();
        let mut entries = Vec::new();

        for node in self.nodes.iter().filter(|node| node.enabled) {
            let runtime_id = runtime_node_id(node.id);
            let runtime_kind = match node.template {
                NodeTemplate::BeginPlay => RuntimeNodeKind::BeginPlay,
                NodeTemplate::Branch => RuntimeNodeKind::Branch,
                NodeTemplate::Delay => RuntimeNodeKind::Delay,
                NodeTemplate::Float => match node.property {
                    NodeProperty::Float(value) => RuntimeNodeKind::Const {
                        value: Value::Float(value),
                    },
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::Add => RuntimeNodeKind::Add,
                NodeTemplate::Multiply => RuntimeNodeKind::Mul,
                NodeTemplate::PrintString => RuntimeNodeKind::ConsoleLog {
                    prefix: Some("Blueprint: ".into()),
                },
            };
            let mut runtime_node = Node::new(&runtime_id, runtime_kind);
            runtime_node.label = Some(node.title.clone());
            graph.add_node(runtime_node);

            let default_value = match (&node.template, &node.property) {
                (NodeTemplate::PrintString, NodeProperty::Text(value)) => {
                    Some(("in", Value::Str(value.clone())))
                }
                (NodeTemplate::Branch, NodeProperty::Boolean(value)) => {
                    Some(("condition", Value::Bool(*value)))
                }
                (NodeTemplate::Delay, NodeProperty::Duration(value))
                    if value.is_finite() && *value >= 0.0 =>
                {
                    Some(("duration", Value::Float(*value)))
                }
                (NodeTemplate::PrintString | NodeTemplate::Branch | NodeTemplate::Delay, _) => {
                    return Err(CompileError::InvalidProperty(node.id));
                }
                _ => None,
            };
            if let Some((input_pin, value)) = default_value {
                let default_id = format!("{runtime_id}_default");
                graph.add_node(Node::new(&default_id, RuntimeNodeKind::Const { value }));
                graph
                    .connect(&default_id, "out", &runtime_id, input_pin)
                    .map_err(CompileError::InvalidConnection)?;
            }
            if node.template == NodeTemplate::BeginPlay {
                entries.push(runtime_id);
            }
        }

        for connection in self
            .connections
            .iter()
            .filter(|connection| connection.data_type != PinType::Flow)
        {
            let Some(from_node) = self.node(connection.from_node) else {
                continue;
            };
            let Some(to_node) = self.node(connection.to_node) else {
                continue;
            };
            if !from_node.enabled || !to_node.enabled {
                continue;
            }
            let Some(from_pin) = runtime_output_pin(from_node.template, connection.from_pin) else {
                continue;
            };
            let Some(to_pin) = runtime_input_pin(to_node.template, connection.to_pin) else {
                continue;
            };
            graph
                .connect(
                    &runtime_node_id(connection.from_node),
                    from_pin,
                    &runtime_node_id(connection.to_node),
                    to_pin,
                )
                .map_err(CompileError::InvalidConnection)?;
        }

        let entry = match entries.as_slice() {
            [] => return Err(CompileError::NoExecutableNode),
            [entry] => entry.clone(),
            _ => return Err(CompileError::MultipleBeginPlay),
        };

        let mut connected_outputs = HashSet::new();
        for connection in self
            .connections
            .iter()
            .filter(|connection| connection.data_type == PinType::Flow)
        {
            let from_node = self.node(connection.from_node).ok_or_else(|| {
                CompileError::InvalidControlFlow(format!(
                    "source node {} not found",
                    connection.from_node
                ))
            })?;
            let to_node = self.node(connection.to_node).ok_or_else(|| {
                CompileError::InvalidControlFlow(format!(
                    "target node {} not found",
                    connection.to_node
                ))
            })?;
            if !from_node.enabled || !to_node.enabled {
                continue;
            }
            let from_pin = runtime_execution_output_pin(from_node.template, connection.from_pin)
                .ok_or_else(|| {
                    CompileError::InvalidControlFlow(format!(
                        "invalid execution output on node {}",
                        from_node.id
                    ))
                })?;
            if runtime_execution_input_pin(to_node.template, connection.to_pin).is_none() {
                return Err(CompileError::InvalidControlFlow(format!(
                    "invalid execution input on node {}",
                    to_node.id
                )));
            }
            if !connected_outputs.insert((connection.from_node, connection.from_pin)) {
                return Err(CompileError::InvalidControlFlow(format!(
                    "execution output {}.{} has multiple targets",
                    from_node.id, from_pin
                )));
            }
            graph
                .connect_execution(
                    &runtime_node_id(connection.from_node),
                    from_pin,
                    &runtime_node_id(connection.to_node),
                )
                .map_err(CompileError::InvalidControlFlow)?;
        }

        validate_control_flow(&graph, &entry)?;
        Ok(CompiledBlueprint { graph, entry })
    }
}

fn validate_control_flow(graph: &Graph, entry: &str) -> Result<(), CompileError> {
    fn visit(
        graph: &Graph,
        node_id: &str,
        visiting: &mut HashSet<String>,
        visited: &mut HashSet<String>,
    ) -> Result<(), CompileError> {
        if visited.contains(node_id) {
            return Ok(());
        }
        if !visiting.insert(node_id.to_string()) {
            return Err(CompileError::InvalidControlFlow(format!(
                "execution cycle reaches {node_id}"
            )));
        }
        let node = graph
            .nodes
            .get(node_id)
            .ok_or_else(|| CompileError::InvalidControlFlow(format!("node {node_id} not found")))?;
        let required_outputs: &[&str] = match node.kind {
            RuntimeNodeKind::BeginPlay => &["then"],
            RuntimeNodeKind::Branch => &["true", "false"],
            RuntimeNodeKind::Delay => &["completed"],
            RuntimeNodeKind::ConsoleLog { .. } => &[],
            _ => {
                return Err(CompileError::InvalidControlFlow(format!(
                    "node {node_id} cannot be reached by an execution wire"
                )));
            }
        };
        for pin in required_outputs {
            let next = node.execution_outputs.get(*pin).ok_or_else(|| {
                CompileError::InvalidControlFlow(format!(
                    "required execution output {node_id}.{pin} is not connected"
                ))
            })?;
            visit(graph, next, visiting, visited)?;
        }
        for next in node.execution_outputs.values() {
            visit(graph, next, visiting, visited)?;
        }
        visiting.remove(node_id);
        visited.insert(node_id.to_string());
        Ok(())
    }

    visit(graph, entry, &mut HashSet::new(), &mut HashSet::new())
}

fn runtime_node_id(id: NodeId) -> String {
    format!("editor_{id}")
}

fn runtime_output_pin(template: NodeTemplate, pin: usize) -> Option<&'static str> {
    match (template, pin) {
        (NodeTemplate::Float, 0) => Some("out"),
        (NodeTemplate::Add, 2) => Some("sum"),
        (NodeTemplate::Multiply, 2) => Some("prod"),
        _ => None,
    }
}

fn runtime_input_pin(template: NodeTemplate, pin: usize) -> Option<&'static str> {
    match (template, pin) {
        (NodeTemplate::Add | NodeTemplate::Multiply, 0) => Some("lhs"),
        (NodeTemplate::Add | NodeTemplate::Multiply, 1) => Some("rhs"),
        (NodeTemplate::PrintString, 1) => Some("in"),
        (NodeTemplate::Branch, 1) => Some("condition"),
        (NodeTemplate::Delay, 1) => Some("duration"),
        _ => None,
    }
}

fn runtime_execution_output_pin(template: NodeTemplate, pin: usize) -> Option<&'static str> {
    match (template, pin) {
        (NodeTemplate::BeginPlay, 0) | (NodeTemplate::PrintString, 2) => Some("then"),
        (NodeTemplate::Branch, 2) => Some("true"),
        (NodeTemplate::Branch, 3) => Some("false"),
        (NodeTemplate::Delay, 2) => Some("completed"),
        _ => None,
    }
}

fn runtime_execution_input_pin(template: NodeTemplate, pin: usize) -> Option<&'static str> {
    match (template, pin) {
        (NodeTemplate::Branch | NodeTemplate::PrintString | NodeTemplate::Delay, 0) => Some("exec"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_pointer_anchor_stable() {
        let mut view = CanvasView::default();
        let viewport = Vec2::new(220.0, 52.0);
        let pointer = Vec2::new(650.0, 400.0);
        let before = view.screen_to_canvas(pointer, viewport);
        view.zoom_at(pointer, viewport, 1.5);
        let after = view.screen_to_canvas(pointer, viewport);
        assert!((before.x - after.x).abs() < 0.001);
        assert!((before.y - after.y).abs() < 0.001);
    }

    #[test]
    fn select_and_move_node() {
        let mut editor = BlueprintEditor::new();
        let id = editor.add_node(NodeTemplate::Add, Vec2::new(20.0, 30.0));
        assert_eq!(editor.select_at(Vec2::new(40.0, 50.0)), Some(id));
        assert!(editor.move_node(id, Vec2::new(100.0, 120.0)));
        assert_eq!(editor.node(id).unwrap().position, Vec2::new(100.0, 120.0));
    }

    #[test]
    fn connection_rules_reject_incompatible_types() {
        let mut editor = BlueprintEditor::new();
        let float = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
        let branch = editor.add_node(NodeTemplate::Branch, Vec2::new(300.0, 0.0));
        let error = editor.connect(float, 0, branch, 1).unwrap_err();
        assert_eq!(
            error,
            ConnectionError::TypeMismatch {
                from: PinType::Number,
                to: PinType::Boolean,
            }
        );
    }

    #[test]
    fn default_graph_contains_typed_connections() {
        let editor = BlueprintEditor::default();
        assert_eq!(editor.nodes.len(), 5);
        assert_eq!(editor.connections.len(), 4);
        assert!(editor.selected_node().is_some());
    }

    #[test]
    fn default_editor_graph_compiles_and_executes_current_values() {
        use std::time::Duration;

        use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus};

        let editor = BlueprintEditor::default();
        let compiled = editor.compile_runtime_graph().unwrap();
        let mut context = ExecutionContext::default();
        let mut execution = FlowExecution::new(&compiled.entry);
        let status = Executor::new(&compiled.graph)
            .advance_flow(&mut execution, &mut context, Duration::ZERO)
            .unwrap();
        assert_eq!(status, FlowStatus::Complete(Value::Float(3.0)));
        assert_eq!(context.console_messages, vec!["Blueprint: 3"]);
    }

    #[test]
    fn branch_condition_selects_only_one_execution_path() {
        use std::time::Duration;

        use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus};

        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let branch = editor.add_node(NodeTemplate::Branch, Vec2::ZERO);
        let true_print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        let false_print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        editor.node_mut(branch).unwrap().property = NodeProperty::Boolean(false);
        editor.node_mut(true_print).unwrap().property = NodeProperty::Text("true".into());
        editor.node_mut(false_print).unwrap().property = NodeProperty::Text("false".into());
        editor.connect(begin, 0, branch, 0).unwrap();
        editor.connect(branch, 2, true_print, 0).unwrap();
        editor.connect(branch, 3, false_print, 0).unwrap();

        let compiled = editor.compile_runtime_graph().unwrap();
        let mut context = ExecutionContext::default();
        let mut execution = FlowExecution::new(&compiled.entry);
        let status = Executor::new(&compiled.graph)
            .advance_flow(&mut execution, &mut context, Duration::ZERO)
            .unwrap();

        assert_eq!(status, FlowStatus::Complete(Value::Str("false".into())));
        assert_eq!(context.console_messages, vec!["Blueprint: false"]);
        assert_eq!(
            context.flow_trace,
            vec![
                runtime_node_id(begin),
                runtime_node_id(branch),
                runtime_node_id(false_print)
            ]
        );
    }

    #[test]
    fn delay_resumes_through_completed_pin_after_elapsed_duration() {
        use std::time::Duration;

        use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus};

        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let delay = editor.add_node(NodeTemplate::Delay, Vec2::ZERO);
        let print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        editor.node_mut(delay).unwrap().property = NodeProperty::Duration(0.5);
        editor.node_mut(print).unwrap().property = NodeProperty::Text("continued".into());
        editor.connect(begin, 0, delay, 0).unwrap();
        editor.connect(delay, 2, print, 0).unwrap();

        let compiled = editor.compile_runtime_graph().unwrap();
        let mut context = ExecutionContext::default();
        let mut execution = FlowExecution::new(&compiled.entry);
        let mut executor = Executor::new(&compiled.graph);
        assert_eq!(
            executor
                .advance_flow(&mut execution, &mut context, Duration::ZERO)
                .unwrap(),
            FlowStatus::Delayed(Duration::from_millis(500))
        );
        assert!(context.console_messages.is_empty());
        assert!(matches!(
            executor
                .advance_flow(&mut execution, &mut context, Duration::from_millis(499))
                .unwrap(),
            FlowStatus::Delayed(_)
        ));
        assert_eq!(
            executor
                .advance_flow(&mut execution, &mut context, Duration::from_millis(1))
                .unwrap(),
            FlowStatus::Complete(Value::Str("continued".into()))
        );
        assert_eq!(context.console_messages, vec!["Blueprint: continued"]);
    }

    #[test]
    fn compile_rejects_incomplete_branch_control_flow() {
        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let branch = editor.add_node(NodeTemplate::Branch, Vec2::ZERO);
        let print = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        editor.connect(begin, 0, branch, 0).unwrap();
        editor.connect(branch, 2, print, 0).unwrap();

        let error = editor.compile_runtime_graph().unwrap_err();
        assert!(matches!(error, CompileError::InvalidControlFlow(_)));
    }
}
