use std::collections::HashSet;

use blueprint::{Graph, Node, NodeKind as RuntimeNodeKind, Value};
use math::{Rect, Vec2};
use serde::{Deserialize, Serialize};

cell_id::define_id!(pub struct BlueprintNodeId("bpnode"));
cell_id::define_id!(pub struct BlueprintPinId("bppin"));
pub type NodeId = BlueprintNodeId;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};

const BEGIN_PLAY_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "then",
    "",
    PinType::Flow,
    PinDirection::Output,
)];
const BRANCH_PINS: [PinDefinition; 4] = [
    PinDefinition::new("exec", "", PinType::Flow, PinDirection::Input),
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
const BOOLEAN_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Boolean,
    PinDirection::Output,
)];
const INTEGER_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Integer,
    PinDirection::Output,
)];
const STRING_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::String,
    PinDirection::Output,
)];
const TEXT_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Text,
    PinDirection::Output,
)];
const NAME_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Name,
    PinDirection::Output,
)];
const COLOR_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Color,
    PinDirection::Output,
)];
const VECTOR_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Vector,
    PinDirection::Output,
)];
const OBJECT_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Object,
    PinDirection::Output,
)];
const MATH_PINS: [PinDefinition; 3] = [
    PinDefinition::new("a", "A", PinType::Number, PinDirection::Input),
    PinDefinition::new("b", "B", PinType::Number, PinDirection::Input),
    PinDefinition::new("result", "结果", PinType::Number, PinDirection::Output),
];
const PRINT_PINS: [PinDefinition; 8] = [
    PinDefinition::new("exec", "", PinType::Flow, PinDirection::Input),
    PinDefinition::new("value", "In String", PinType::String, PinDirection::Input),
    PinDefinition::new(
        "print_to_screen",
        "Print to Screen",
        PinType::Boolean,
        PinDirection::Input,
    ),
    PinDefinition::new(
        "print_to_log",
        "Print to Log",
        PinType::Boolean,
        PinDirection::Input,
    ),
    PinDefinition::new(
        "text_color",
        "Text Color",
        PinType::Color,
        PinDirection::Input,
    ),
    PinDefinition::new("duration", "Duration", PinType::Number, PinDirection::Input),
    PinDefinition::new("key", "Key", PinType::Name, PinDirection::Input),
    PinDefinition::new("then", "", PinType::Flow, PinDirection::Output),
];
const DELAY_PINS: [PinDefinition; 3] = [
    PinDefinition::new("exec", "执行", PinType::Flow, PinDirection::Input),
    PinDefinition::new("duration", "时长", PinType::Number, PinDirection::Input),
    PinDefinition::new("completed", "完成", PinType::Flow, PinDirection::Output),
];
const FORMAT_TEXT_PINS: [PinDefinition; 10] = [
    PinDefinition::new("format", "Format", PinType::String, PinDirection::Input),
    PinDefinition::new("arg0", "{0}", PinType::String, PinDirection::Input),
    PinDefinition::new("arg1", "{1}", PinType::String, PinDirection::Input),
    PinDefinition::new("arg2", "{2}", PinType::String, PinDirection::Input),
    PinDefinition::new("arg3", "{3}", PinType::String, PinDirection::Input),
    PinDefinition::new("arg4", "{4}", PinType::String, PinDirection::Input),
    PinDefinition::new("arg5", "{5}", PinType::String, PinDirection::Input),
    PinDefinition::new("arg6", "{6}", PinType::String, PinDirection::Input),
    PinDefinition::new("arg7", "{7}", PinType::String, PinDirection::Input),
    PinDefinition::new("out", "Result", PinType::String, PinDirection::Output),
];
const APPEND_PINS: [PinDefinition; 3] = [
    PinDefinition::new("a", "A", PinType::String, PinDirection::Input),
    PinDefinition::new("b", "B", PinType::String, PinDirection::Input),
    PinDefinition::new("out", "Return Value", PinType::String, PinDirection::Output),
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeTemplate {
    BeginPlay,
    Branch,
    Boolean,
    Integer,
    Float,
    String,
    Text,
    Name,
    Color,
    Vector,
    Object,
    Add,
    Multiply,
    PrintString,
    Delay,
    FormatText,
    Append,
}

impl NodeTemplate {
    pub const ALL: [Self; 17] = [
        Self::BeginPlay,
        Self::Branch,
        Self::Boolean,
        Self::Integer,
        Self::Float,
        Self::String,
        Self::Text,
        Self::Name,
        Self::Color,
        Self::Vector,
        Self::Object,
        Self::Add,
        Self::Multiply,
        Self::PrintString,
        Self::Delay,
        Self::FormatText,
        Self::Append,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::BeginPlay => "Event BeginPlay",
            Self::Branch => "分支",
            Self::Boolean => "布尔常量",
            Self::Integer => "整数常量",
            Self::Float => "浮点常量",
            Self::String => "字符串常量",
            Self::Text => "文本常量",
            Self::Name => "名称常量",
            Self::Color => "颜色常量",
            Self::Vector => "向量常量",
            Self::Object => "对象引用",
            Self::Add => "浮点 + 浮点",
            Self::Multiply => "浮点 × 浮点",
            Self::PrintString => "Print String",
            Self::Delay => "延迟",
            Self::FormatText => "Format Text",
            Self::Append => "Append",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::BeginPlay => "蓝图开始运行时触发",
            Self::Branch => "根据布尔值选择执行路径",
            Self::Boolean => "提供 true 或 false",
            Self::Integer => "提供一个 64 位整数",
            Self::Float => "提供一个浮点数值",
            Self::String => "提供可拼接的字符串",
            Self::Text => "提供面向显示和本地化的文本",
            Self::Name => "提供轻量标识名称",
            Self::Color => "提供 RGBA 颜色",
            Self::Vector => "提供 XYZ 三维向量",
            Self::Object => "提供对象引用标识符",
            Self::Add => "将两个数值相加",
            Self::Multiply => "将两个数值相乘",
            Self::PrintString => "向屏幕和运行日志输出调试字符串",
            Self::Delay => "等待指定秒数后继续执行",
            Self::FormatText => "使用 {0}、{1}… 格式化文本",
            Self::Append => "串接两个字符串",
        }
    }

    pub const fn category(self) -> NodeCategory {
        match self {
            Self::BeginPlay => NodeCategory::Events,
            Self::Branch => NodeCategory::Flow,
            Self::Boolean
            | Self::Integer
            | Self::Float
            | Self::String
            | Self::Text
            | Self::Name
            | Self::Color
            | Self::Vector
            | Self::Object => NodeCategory::Data,
            Self::Add | Self::Multiply => NodeCategory::Math,
            Self::PrintString | Self::Delay | Self::FormatText | Self::Append => {
                NodeCategory::Utilities
            }
        }
    }

    pub const fn default_size(self) -> Vec2 {
        match self {
            Self::BeginPlay => Vec2::new(210.0, 112.0),
            Self::Branch => Vec2::new(220.0, 166.0),
            Self::Boolean
            | Self::Integer
            | Self::Float
            | Self::String
            | Self::Text
            | Self::Name
            | Self::Color
            | Self::Vector
            | Self::Object => Vec2::new(200.0, 118.0),
            Self::Add | Self::Multiply => Vec2::new(210.0, 152.0),
            Self::PrintString => Vec2::new(240.0, 250.0),
            Self::Delay => Vec2::new(210.0, 142.0),
            Self::FormatText => Vec2::new(230.0, 170.0),
            Self::Append => Vec2::new(210.0, 142.0),
        }
    }

    pub fn pins(self) -> &'static [PinDefinition] {
        match self {
            Self::BeginPlay => &BEGIN_PLAY_PINS,
            Self::Branch => &BRANCH_PINS,
            Self::Boolean => &BOOLEAN_PINS,
            Self::Integer => &INTEGER_PINS,
            Self::Float => &FLOAT_PINS,
            Self::String => &STRING_PINS,
            Self::Text => &TEXT_PINS,
            Self::Name => &NAME_PINS,
            Self::Color => &COLOR_PINS,
            Self::Vector => &VECTOR_PINS,
            Self::Object => &OBJECT_PINS,
            Self::Add | Self::Multiply => &MATH_PINS,
            Self::PrintString => &PRINT_PINS,
            Self::Delay => &DELAY_PINS,
            Self::FormatText => &FORMAT_TEXT_PINS,
            Self::Append => &APPEND_PINS,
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
    Integer,
    Number,
    String,
    Text,
    Color,
    Name,
    Vector,
    Object,
    Any,
}

impl PinType {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Flow => "执行",
            Self::Boolean => "布尔",
            Self::Integer => "整数",
            Self::Number => "浮点",
            Self::String => "字符串",
            Self::Text => "文本",
            Self::Color => "颜色",
            Self::Name => "名称",
            Self::Vector => "向量",
            Self::Object => "对象",
            Self::Any => "任意",
        }
    }

    pub fn accepts(self, other: Self) -> bool {
        self == other
            || matches!(self, Self::Any)
            || matches!(other, Self::Any)
            || matches!(
                (self, other),
                (
                    Self::String,
                    Self::Number
                        | Self::Integer
                        | Self::Boolean
                        | Self::Name
                        | Self::Text
                        | Self::Vector
                        | Self::Object
                ) | (Self::Text, Self::String)
                    | (Self::Number, Self::Integer)
                    | (Self::Integer, Self::Number)
            )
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum NodeProperty {
    Float(f64),
    Integer(i64),
    Text(String),
    Boolean(bool),
    Color([f32; 4]),
    Vector([f64; 3]),
    Object(String),
    Duration(f64),
    PrintString(PrintStringProperty),
    None,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintStringColor {
    Cyan,
    Yellow,
    Red,
    White,
}

impl PrintStringColor {
    pub const fn rgba(self) -> [f32; 4] {
        match self {
            Self::Cyan => [0.0, 0.66, 1.0, 1.0],
            Self::Yellow => [1.0, 0.82, 0.2, 1.0],
            Self::Red => [1.0, 0.22, 0.25, 1.0],
            Self::White => [1.0, 1.0, 1.0, 1.0],
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Cyan => "青色",
            Self::Yellow => "黄色",
            Self::Red => "红色",
            Self::White => "白色",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Cyan => Self::Yellow,
            Self::Yellow => Self::Red,
            Self::Red => Self::White,
            Self::White => Self::Cyan,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrintStringProperty {
    pub text: String,
    pub print_to_screen: bool,
    pub print_to_log: bool,
    pub color: PrintStringColor,
    pub duration: f64,
    pub key: String,
}

impl Default for PrintStringProperty {
    fn default() -> Self {
        Self {
            text: "Hello Cell".into(),
            print_to_screen: true,
            print_to_log: true,
            color: PrintStringColor::Cyan,
            duration: 2.0,
            key: String::new(),
        }
    }
}

impl PrintStringProperty {
    pub fn display_summary(&self) -> String {
        format!(
            "screen={} log={} duration={:.1}s color={} key={}",
            self.print_to_screen,
            self.print_to_log,
            self.duration,
            self.color.label(),
            if self.key.is_empty() {
                "None"
            } else {
                &self.key
            }
        )
    }
}

impl NodeProperty {
    pub fn display_value(&self) -> String {
        match self {
            Self::Float(value) => value.to_string(),
            Self::Integer(value) => value.to_string(),
            Self::Text(value) => value.clone(),
            Self::Boolean(value) => value.to_string(),
            Self::Color(value) => {
                format!(
                    "R {} G {} B {} A {}",
                    value[0], value[1], value[2], value[3]
                )
            }
            Self::Vector(value) => format!("X {} Y {} Z {}", value[0], value[1], value[2]),
            Self::Object(value) => value.clone(),
            Self::Duration(value) => format!("{value} s"),
            Self::PrintString(settings) => settings.text.clone(),
            Self::None => "—".into(),
        }
    }

    fn for_template(template: NodeTemplate) -> Self {
        match template {
            NodeTemplate::Boolean => Self::Boolean(true),
            NodeTemplate::Integer => Self::Integer(1),
            NodeTemplate::Float => Self::Float(1.0),
            NodeTemplate::String => Self::Text("Hello Cell".into()),
            NodeTemplate::Text => Self::Text("Hello Cell".into()),
            NodeTemplate::Name => Self::Text("None".into()),
            NodeTemplate::Color => Self::Color([1.0, 1.0, 1.0, 1.0]),
            NodeTemplate::Vector => Self::Vector([0.0, 0.0, 0.0]),
            NodeTemplate::Object => Self::Object("None".into()),
            NodeTemplate::PrintString => Self::PrintString(PrintStringProperty::default()),
            NodeTemplate::FormatText => Self::Text("Value: {0}".into()),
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
    pub format_text_arguments: usize,
    pub(crate) pin_ids: Vec<BlueprintPinId>,
}

impl BlueprintNode {
    pub fn new(id: NodeId, template: NodeTemplate, position: Vec2) -> Self {
        let mut node = Self {
            id,
            template,
            title: template.title().to_string(),
            position,
            size: template.default_size(),
            enabled: true,
            property: NodeProperty::for_template(template),
            format_text_arguments: 1,
            pin_ids: Vec::new(),
        };
        let ids = NamespacedIdGenerator::new(*id.as_raw());
        node.pin_ids = node
            .pins()
            .iter()
            .map(|pin| ids.derive(format!("pin/{}", pin.id)))
            .collect();
        node
    }

    pub fn pin_id(&self, index: usize) -> Option<BlueprintPinId> {
        self.pin_ids.get(index).copied()
    }
    pub fn pin_index(&self, id: BlueprintPinId) -> Option<usize> {
        self.pin_ids.iter().position(|candidate| *candidate == id)
    }

    pub fn rect(&self) -> Rect {
        Rect::from_min_max(self.position, self.position + self.size)
    }

    pub fn pin_count(&self) -> usize {
        if self.template == NodeTemplate::FormatText {
            self.format_text_arguments.min(8) + 2
        } else {
            self.template.pins().len()
        }
    }
    pub fn pins(&self) -> Vec<PinDefinition> {
        (0..self.pin_count())
            .filter_map(|index| self.pin(index))
            .copied()
            .collect()
    }
    pub fn pin(&self, pin_index: usize) -> Option<&'static PinDefinition> {
        if self.template == NodeTemplate::FormatText {
            if pin_index == 0 {
                Some(&FORMAT_TEXT_PINS[0])
            } else if pin_index <= self.format_text_arguments {
                FORMAT_TEXT_PINS.get(pin_index)
            } else if pin_index == self.format_text_arguments + 1 {
                Some(&FORMAT_TEXT_PINS[9])
            } else {
                None
            }
        } else {
            self.template.pins().get(pin_index)
        }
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
        }
    }

    pub(crate) fn from_document_parts(
        view: CanvasView,
        nodes: Vec<BlueprintNode>,
        connections: Vec<BlueprintConnection>,
    ) -> Self {
        Self {
            view,
            nodes,
            connections,
            selected_node: None,
            run_state: RunState::Idle,
        }
    }

    pub fn remove_node(&mut self, id: NodeId) -> Option<BlueprintNode> {
        let index = self.nodes.iter().position(|node| node.id == id)?;
        let node = self.nodes.remove(index);
        self.connections
            .retain(|connection| connection.from_node != id && connection.to_node != id);
        if self.selected_node == Some(id) {
            self.selected_node = None;
        }
        Some(node)
    }

    pub fn add_node(&mut self, template: NodeTemplate, position: Vec2) -> NodeId {
        let id = SystemIdGenerator.generate();
        self.nodes.push(BlueprintNode::new(id, template, position));
        self.selected_node = Some(id);
        id
    }
    pub fn add_format_text_argument(&mut self, id: NodeId) -> bool {
        let Some(node) = self.node_mut(id) else {
            return false;
        };
        if node.template != NodeTemplate::FormatText || node.format_text_arguments >= 8 {
            return false;
        }
        let output_index = node.format_text_arguments + 1;
        node.pin_ids
            .insert(output_index, SystemIdGenerator.generate());
        node.format_text_arguments += 1;
        node.size.y += 28.0;
        for connection in &mut self.connections {
            if connection.from_node == id && connection.from_pin == output_index {
                connection.from_pin += 1;
            }
        }
        true
    }

    /// Resize Format Text inputs while retaining surviving pin identities and the output pin.
    pub fn set_format_text_arguments(&mut self, id: NodeId, count: usize) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        if node.template != NodeTemplate::FormatText || !(1..=8).contains(&count) {
            return false;
        }
        let old = node.format_text_arguments;
        if count >= old {
            for _ in old..count {
                self.add_format_text_argument(id);
            }
            return true;
        }
        self.connections
            .retain(|edge| !(edge.to_node == id && edge.to_pin > count && edge.to_pin <= old));
        for edge in &mut self.connections {
            if edge.from_node == id && edge.from_pin == old + 1 {
                edge.from_pin = count + 1;
            }
        }
        let node = self.node_mut(id).expect("validated node");
        node.pin_ids.drain(count + 1..old + 1);
        node.format_text_arguments = count;
        node.size.y -= (old - count) as f32 * 28.;
        true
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

    /// Removes every connection attached to one pin, matching Unreal's
    /// Alt+left-click "Break All Connections" action.
    pub fn disconnect_pin(
        &mut self,
        node_id: NodeId,
        pin_index: usize,
    ) -> Result<usize, ConnectionError> {
        let pin = self
            .node(node_id)
            .ok_or(ConnectionError::NodeNotFound)?
            .pin(pin_index)
            .ok_or(ConnectionError::PinNotFound)?;
        let before = self.connections.len();
        match pin.direction {
            PinDirection::Input => self.connections.retain(|connection| {
                connection.to_node != node_id || connection.to_pin != pin_index
            }),
            PinDirection::Output => self.connections.retain(|connection| {
                connection.from_node != node_id || connection.from_pin != pin_index
            }),
        }
        Ok(before - self.connections.len())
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
                NodeTemplate::Integer => match node.property {
                    NodeProperty::Integer(value) => RuntimeNodeKind::Const {
                        value: Value::Int(value),
                    },
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::Boolean => match node.property {
                    NodeProperty::Boolean(value) => RuntimeNodeKind::Const {
                        value: Value::Bool(value),
                    },
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::String => match &node.property {
                    NodeProperty::Text(value) => RuntimeNodeKind::Const {
                        value: Value::Str(value.clone()),
                    },
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::Text => match &node.property {
                    NodeProperty::Text(value) => RuntimeNodeKind::Const {
                        value: Value::Text(value.clone()),
                    },
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::Name => match &node.property {
                    NodeProperty::Text(value) => RuntimeNodeKind::Const {
                        value: Value::Name(value.clone()),
                    },
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::Color => match node.property {
                    NodeProperty::Color(value) => RuntimeNodeKind::Const {
                        value: Value::Color(value),
                    },
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::Vector => match node.property {
                    NodeProperty::Vector(value) => RuntimeNodeKind::Const {
                        value: Value::Vector(value),
                    },
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::Object => match &node.property {
                    NodeProperty::Object(value) => RuntimeNodeKind::Const {
                        value: Value::Object(value.clone()),
                    },
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::Add => RuntimeNodeKind::Add,
                NodeTemplate::Multiply => RuntimeNodeKind::Mul,
                NodeTemplate::PrintString => match &node.property {
                    NodeProperty::PrintString(settings)
                        if blueprint::execution::checked_duration(settings.duration).is_ok() =>
                    {
                        RuntimeNodeKind::PrintString
                    }
                    _ => return Err(CompileError::InvalidProperty(node.id)),
                },
                NodeTemplate::FormatText => RuntimeNodeKind::FormatText {
                    arguments: node.format_text_arguments,
                },
                NodeTemplate::Append => RuntimeNodeKind::Append,
            };
            let mut runtime_node = Node::new(&runtime_id, runtime_kind);
            runtime_node.label = Some(node.title.clone());
            graph.add_node(runtime_node);

            let default_values = match (&node.template, &node.property) {
                (NodeTemplate::PrintString, NodeProperty::PrintString(settings)) => {
                    vec![
                        ("in", Value::Str(settings.text.clone())),
                        ("print_to_screen", Value::Bool(settings.print_to_screen)),
                        ("print_to_log", Value::Bool(settings.print_to_log)),
                        ("text_color", Value::Color(settings.color.rgba())),
                        ("duration", Value::Float(settings.duration)),
                        ("key", Value::Name(settings.key.clone())),
                    ]
                }
                (NodeTemplate::Branch, NodeProperty::Boolean(value)) => {
                    vec![("condition", Value::Bool(*value))]
                }
                (NodeTemplate::Delay, NodeProperty::Duration(value))
                    if blueprint::execution::checked_duration(*value).is_ok() =>
                {
                    vec![("duration", Value::Float(*value))]
                }
                (NodeTemplate::PrintString | NodeTemplate::Branch | NodeTemplate::Delay, _) => {
                    return Err(CompileError::InvalidProperty(node.id));
                }
                _ => Vec::new(),
            };
            for (input_pin, value) in default_values {
                let default_id = format!("{runtime_id}_{input_pin}_default");
                graph.add_node(Node::new(&default_id, RuntimeNodeKind::Const { value }));
                graph
                    .connect(&default_id, "out", &runtime_id, input_pin)
                    .map_err(CompileError::InvalidConnection)?;
            }
            if let (NodeTemplate::FormatText, NodeProperty::Text(format)) =
                (node.template, &node.property)
            {
                for (pin, value) in
                    std::iter::once(("format".to_string(), Value::Str(format.clone()))).chain(
                        (0..node.format_text_arguments)
                            .map(|index| (format!("arg{index}"), Value::Str(String::new()))),
                    )
                {
                    let id = format!("{runtime_id}_{pin}_default");
                    graph.add_node(Node::new(&id, RuntimeNodeKind::Const { value }));
                    graph
                        .connect(&id, "out", &runtime_id, &pin)
                        .map_err(CompileError::InvalidConnection)?;
                }
            }
            if node.template == NodeTemplate::Append {
                for pin in ["a", "b"] {
                    let id = format!("{runtime_id}_{pin}_default");
                    graph.add_node(Node::new(
                        &id,
                        RuntimeNodeKind::Const {
                            value: Value::Str(String::new()),
                        },
                    ));
                    graph
                        .connect(&id, "out", &runtime_id, pin)
                        .map_err(CompileError::InvalidConnection)?;
                }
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
            let Some(from_pin) = runtime_output_pin(from_node, connection.from_pin) else {
                continue;
            };
            let Some(to_pin) = runtime_input_pin(to_node, connection.to_pin) else {
                continue;
            };
            graph
                .connect(
                    &runtime_node_id(connection.from_node),
                    from_pin,
                    &runtime_node_id(connection.to_node),
                    &to_pin,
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

        graph.validate().map_err(CompileError::InvalidConnection)?;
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
            RuntimeNodeKind::ConsoleLog { .. } | RuntimeNodeKind::PrintString => &[],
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

fn runtime_output_pin(node: &BlueprintNode, pin: usize) -> Option<&'static str> {
    match (node.template, pin) {
        (
            NodeTemplate::Boolean
            | NodeTemplate::Integer
            | NodeTemplate::Float
            | NodeTemplate::String
            | NodeTemplate::Text
            | NodeTemplate::Name
            | NodeTemplate::Color
            | NodeTemplate::Vector
            | NodeTemplate::Object,
            0,
        ) => Some("out"),
        (NodeTemplate::Add, 2) => Some("sum"),
        (NodeTemplate::Multiply, 2) => Some("prod"),
        (NodeTemplate::FormatText, pin) if pin == node.format_text_arguments + 1 => Some("out"),
        (NodeTemplate::Append, 2) => Some("out"),
        _ => None,
    }
}

fn runtime_input_pin(node: &BlueprintNode, pin: usize) -> Option<String> {
    match (node.template, pin) {
        (NodeTemplate::Add | NodeTemplate::Multiply, 0) => Some("lhs".into()),
        (NodeTemplate::Add | NodeTemplate::Multiply, 1) => Some("rhs".into()),
        (NodeTemplate::PrintString, 1) => Some("in".into()),
        (NodeTemplate::PrintString, 2) => Some("print_to_screen".into()),
        (NodeTemplate::PrintString, 3) => Some("print_to_log".into()),
        (NodeTemplate::PrintString, 4) => Some("text_color".into()),
        (NodeTemplate::PrintString, 5) => Some("duration".into()),
        (NodeTemplate::PrintString, 6) => Some("key".into()),
        (NodeTemplate::Branch, 1) => Some("condition".into()),
        (NodeTemplate::Delay, 1) => Some("duration".into()),
        (NodeTemplate::Append, 0) => Some("a".into()),
        (NodeTemplate::Append, 1) => Some("b".into()),
        (NodeTemplate::FormatText, 0) => Some("format".into()),
        (NodeTemplate::FormatText, index) if (1..=node.format_text_arguments).contains(&index) => {
            Some(format!("arg{}", index - 1))
        }
        _ => None,
    }
}

fn runtime_execution_output_pin(template: NodeTemplate, pin: usize) -> Option<&'static str> {
    match (template, pin) {
        (NodeTemplate::BeginPlay, 0) | (NodeTemplate::PrintString, 7) => Some("then"),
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
    fn print_string_exposes_ue_typed_pins() {
        let pins = NodeTemplate::PrintString.pins();
        assert_eq!(pins.len(), 8);
        assert_eq!(
            pins.iter().map(|pin| pin.data_type).collect::<Vec<_>>(),
            vec![
                PinType::Flow,
                PinType::String,
                PinType::Boolean,
                PinType::Boolean,
                PinType::Color,
                PinType::Number,
                PinType::Name,
                PinType::Flow,
            ]
        );
        assert_eq!(pins[0].direction, PinDirection::Input);
        assert_eq!(pins[7].direction, PinDirection::Output);
    }

    #[test]
    fn basic_data_nodes_compile_to_their_runtime_values() {
        let mut editor = BlueprintEditor::default();
        let nodes = [
            (NodeTemplate::Boolean, blueprint::ValueType::Bool),
            (NodeTemplate::Integer, blueprint::ValueType::Int),
            (NodeTemplate::String, blueprint::ValueType::Str),
            (NodeTemplate::Text, blueprint::ValueType::Text),
            (NodeTemplate::Name, blueprint::ValueType::Name),
            (NodeTemplate::Color, blueprint::ValueType::Color),
            (NodeTemplate::Vector, blueprint::ValueType::Vector),
            (NodeTemplate::Object, blueprint::ValueType::Object),
        ]
        .map(|(template, ty)| (editor.add_node(template, Vec2::ZERO), ty));

        let compiled = editor.compile_runtime_graph().unwrap();
        for (id, ty) in nodes {
            assert_eq!(
                compiled
                    .graph
                    .nodes
                    .get(&runtime_node_id(id))
                    .unwrap()
                    .output_type("out"),
                ty
            );
        }
    }

    #[test]
    fn format_text_starts_with_one_argument_and_can_add_more() {
        let mut editor = BlueprintEditor::new();
        let format = editor.add_node(NodeTemplate::FormatText, Vec2::ZERO);
        let node = editor.node(format).unwrap();
        assert_eq!(node.pin_count(), 3);
        assert_eq!(node.pin(0).unwrap().id, "format");
        assert_eq!(node.pin(1).unwrap().id, "arg0");
        assert_eq!(node.pin(1).unwrap().label, "{0}");
        assert_eq!(node.pin(2).unwrap().id, "out");

        assert!(editor.add_format_text_argument(format));
        let node = editor.node(format).unwrap();
        assert_eq!(node.format_text_arguments, 2);
        assert_eq!(node.pin_count(), 4);
        assert_eq!(node.pin(3).unwrap().direction, PinDirection::Output);
        assert!(!editor.add_format_text_argument(NodeId::from_bytes([255; 16]).unwrap()));
    }

    #[test]
    fn format_and_append_compile_their_string_pin_names() {
        let mut editor = BlueprintEditor::default();
        let format_id = editor.add_node(NodeTemplate::FormatText, Vec2::ZERO);
        let append = editor.add_node(NodeTemplate::Append, Vec2::ZERO);
        editor.add_format_text_argument(format_id);
        editor.connect(format_id, 3, append, 0).unwrap();

        let compiled = editor.compile_runtime_graph().unwrap();
        let format = compiled
            .graph
            .nodes
            .get(&runtime_node_id(format_id))
            .unwrap();
        assert!(matches!(
            format.kind,
            RuntimeNodeKind::FormatText { arguments: 2 }
        ));
        assert!(format.inputs.contains_key("format"));
        assert!(format.inputs.contains_key("arg0"));
        assert!(format.inputs.contains_key("arg1"));
        let append = compiled.graph.nodes.get(&runtime_node_id(append)).unwrap();
        assert_eq!(
            append.inputs.get("a").unwrap().0,
            runtime_node_id(format_id)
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
    fn disconnect_pin_removes_all_links_from_output_pin() {
        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let first = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        let second = editor.add_node(NodeTemplate::PrintString, Vec2::ZERO);
        editor.connect(begin, 0, first, 0).unwrap();
        editor.connect(begin, 0, second, 0).unwrap();

        assert_eq!(editor.disconnect_pin(begin, 0), Ok(2));
        assert!(editor.connections.is_empty());
        assert_eq!(editor.disconnect_pin(begin, 0), Ok(0));
    }

    #[test]
    fn disconnect_pin_only_removes_selected_input_link() {
        let mut editor = BlueprintEditor::new();
        let first = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
        let second = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
        let add = editor.add_node(NodeTemplate::Add, Vec2::ZERO);
        editor.connect(first, 0, add, 0).unwrap();
        editor.connect(second, 0, add, 1).unwrap();

        assert_eq!(editor.disconnect_pin(add, 0), Ok(1));
        assert_eq!(editor.connections.len(), 1);
        assert_eq!(editor.connections[0].to_pin, 1);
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
        assert_eq!(status, FlowStatus::Complete(Value::Str("3".into())));
        assert_eq!(context.console_messages, vec!["3"]);
        assert_eq!(context.screen_messages[0].text, "3");
        let print = compiled
            .graph
            .nodes
            .values()
            .find(|node| matches!(&node.kind, RuntimeNodeKind::PrintString))
            .unwrap();
        assert_eq!(print.inputs.len(), 6);
        assert_eq!(
            print.input_type("print_to_screen"),
            blueprint::ValueType::Bool
        );
        assert_eq!(print.input_type("text_color"), blueprint::ValueType::Color);
        assert_eq!(print.input_type("duration"), blueprint::ValueType::Float);
        assert_eq!(print.input_type("key"), blueprint::ValueType::Name);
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
        if let NodeProperty::PrintString(settings) =
            &mut editor.node_mut(true_print).unwrap().property
        {
            settings.text = "true".into();
        }
        if let NodeProperty::PrintString(settings) =
            &mut editor.node_mut(false_print).unwrap().property
        {
            settings.text = "false".into();
        }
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
        assert_eq!(context.console_messages, vec!["false"]);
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
        if let NodeProperty::PrintString(settings) = &mut editor.node_mut(print).unwrap().property {
            settings.text = "continued".into();
        }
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
        assert_eq!(context.console_messages, vec!["continued"]);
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

    #[test]
    fn data_node_display_preserves_authored_numeric_precision() {
        assert_eq!(NodeProperty::Float(2.57).display_value(), "2.57");
        assert_eq!(NodeProperty::Duration(0.125).display_value(), "0.125 s");
        assert_eq!(
            NodeProperty::Vector([1.25, -2.5, 3.75]).display_value(),
            "X 1.25 Y -2.5 Z 3.75"
        );
        assert_eq!(
            NodeProperty::Color([0.1, 0.2, 0.3, 0.4]).display_value(),
            "R 0.1 G 0.2 B 0.3 A 0.4"
        );
    }
}
