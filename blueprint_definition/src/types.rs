use crate::{BindingId, EventId, ExportId, HostOperation, PortId, VariableId};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Purity describes observable effects, not the presence of internal control flow.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FunctionPurity {
    Pure,
    #[default]
    Impure,
}

/// Definitions have no inheritance; visibility has exactly these two scopes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceVisibility {
    #[default]
    Public,
    Private,
}

impl NodeTemplate {
    pub fn has_external_effect(self) -> bool {
        matches!(
            self,
            Self::SetVariable
                | Self::DoN
                | Self::DoOnce
                | Self::FlipFlop
                | Self::Gate
                | Self::MultiGate
                | Self::Timeline
                | Self::PrintString
                | Self::EmitEvent
                | Self::HostCommand
                | Self::HostTask
                | Self::PublicCall
                | Self::SetPublicProperty
                | Self::SubscribePublicSignal
                // Template-only callers cannot resolve a library contract.
                // Use node_semantics for the actual per-node classification.
                | Self::LibraryCall
        )
    }
}

static BEGIN_PLAY_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "then",
    "继续",
    PinType::Flow,
    PinDirection::Output,
)];
static INPUT_EVENT_PINS: [PinDefinition; 3] = [
    PinDefinition::new("pressed", "Pressed", PinType::Flow, PinDirection::Output),
    PinDefinition::new("released", "Released", PinType::Flow, PinDirection::Output),
    PinDefinition::new("key", "Key", PinType::Name, PinDirection::Output),
];
static BRANCH_PINS: [PinDefinition; 4] = [
    PinDefinition::new("exec", "", PinType::Flow, PinDirection::Input),
    PinDefinition::new("condition", "条件", PinType::Boolean, PinDirection::Input),
    PinDefinition::new("true", "True", PinType::Flow, PinDirection::Output),
    PinDefinition::new("false", "False", PinType::Flow, PinDirection::Output),
];
static FLOAT_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Number,
    PinDirection::Output,
)];
static BOOLEAN_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Boolean,
    PinDirection::Output,
)];
static INTEGER_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Integer,
    PinDirection::Output,
)];
static STRING_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::String,
    PinDirection::Output,
)];
static TEXT_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Text,
    PinDirection::Output,
)];
static NAME_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Name,
    PinDirection::Output,
)];
static COLOR_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Color,
    PinDirection::Output,
)];
static VECTOR_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Vector,
    PinDirection::Output,
)];
static OBJECT_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "value",
    "值",
    PinType::Object,
    PinDirection::Output,
)];
static MATH_PINS: [PinDefinition; 3] = [
    PinDefinition::new("a", "A", PinType::Number, PinDirection::Input),
    PinDefinition::new("b", "B", PinType::Number, PinDirection::Input),
    PinDefinition::new("result", "结果", PinType::Number, PinDirection::Output),
];
static MATH_EXPRESSION_PINS: [PinDefinition; 3] = [
    PinDefinition::new("a", "a", PinType::Number, PinDirection::Input),
    PinDefinition::new("b", "b", PinType::Number, PinDirection::Input),
    PinDefinition::new("result", "y", PinType::Number, PinDirection::Output),
];
static PRINT_PINS: [PinDefinition; 8] = [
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
static DELAY_PINS: [PinDefinition; 3] = [
    PinDefinition::new("exec", "执行", PinType::Flow, PinDirection::Input),
    PinDefinition::new("duration", "时长", PinType::Number, PinDirection::Input),
    PinDefinition::new("completed", "完成", PinType::Flow, PinDirection::Output),
];
static FORMAT_TEXT_PINS: [PinDefinition; 10] = [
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
pub(crate) static TIMELINE_FIXED_INPUT_PINS: [PinDefinition; 7] = [
    PinDefinition::new("play", "Play", PinType::Flow, PinDirection::Input),
    PinDefinition::new("play_from_start", "Play from Start", PinType::Flow, PinDirection::Input),
    PinDefinition::new("stop", "Stop", PinType::Flow, PinDirection::Input),
    PinDefinition::new("reverse", "Reverse", PinType::Flow, PinDirection::Input),
    PinDefinition::new("reverse_from_end", "Reverse from End", PinType::Flow, PinDirection::Input),
    PinDefinition::new("set_new_time", "Set New Time", PinType::Flow, PinDirection::Input),
    PinDefinition::new("new_time", "New Time", PinType::Number, PinDirection::Input),
];
pub(crate) static TIMELINE_FIXED_OUTPUT_PINS: [PinDefinition; 3] = [
    PinDefinition::new("update", "Update", PinType::Flow, PinDirection::Output),
    PinDefinition::new("finished", "Finished", PinType::Flow, PinDirection::Output),
    PinDefinition::new("direction", "Direction", PinType::Name, PinDirection::Output),
];
static TIMELINE_PINS: [PinDefinition; 11] = [
    PinDefinition::new("play", "Play", PinType::Flow, PinDirection::Input),
    PinDefinition::new("play_from_start", "Play from Start", PinType::Flow, PinDirection::Input),
    PinDefinition::new("stop", "Stop", PinType::Flow, PinDirection::Input),
    PinDefinition::new("reverse", "Reverse", PinType::Flow, PinDirection::Input),
    PinDefinition::new("reverse_from_end", "Reverse from End", PinType::Flow, PinDirection::Input),
    PinDefinition::new("set_new_time", "Set New Time", PinType::Flow, PinDirection::Input),
    PinDefinition::new("new_time", "New Time", PinType::Number, PinDirection::Input),
    PinDefinition::new("update", "Update", PinType::Flow, PinDirection::Output),
    PinDefinition::new("finished", "Finished", PinType::Flow, PinDirection::Output),
    PinDefinition::new("direction", "Direction", PinType::Name, PinDirection::Output),
    PinDefinition::new("track_0", "NewTrack_0", PinType::Number, PinDirection::Output),
];
static APPEND_PINS: [PinDefinition; 3] = [
    PinDefinition::new("a", "A", PinType::String, PinDirection::Input),
    PinDefinition::new("b", "B", PinType::String, PinDirection::Input),
    PinDefinition::new("out", "Return Value", PinType::String, PinDirection::Output),
];

static COMPARE_PINS: [PinDefinition; 3] = [
    PinDefinition::new("a", "A", PinType::Any, PinDirection::Input),
    PinDefinition::new("b", "B", PinType::Any, PinDirection::Input),
    PinDefinition::new("result", "结果", PinType::Boolean, PinDirection::Output),
];
static NOT_PINS: [PinDefinition; 2] = [
    PinDefinition::new("value", "值", PinType::Boolean, PinDirection::Input),
    PinDefinition::new("out", "结果", PinType::Boolean, PinDirection::Output),
];
static LOGIC_BINARY_PINS: [PinDefinition; 3] = [
    PinDefinition::new("a", "A", PinType::Boolean, PinDirection::Input),
    PinDefinition::new("b", "B", PinType::Boolean, PinDirection::Input),
    PinDefinition::new("result", "结果", PinType::Boolean, PinDirection::Output),
];
static NEARLY_EQUAL_PINS: [PinDefinition; 4] = [
    PinDefinition::new("a", "A", PinType::Number, PinDirection::Input),
    PinDefinition::new("b", "B", PinType::Number, PinDirection::Input),
    PinDefinition::new("tolerance", "容差", PinType::Number, PinDirection::Input),
    PinDefinition::new("result", "结果", PinType::Boolean, PinDirection::Output),
];
static CLAMP_PINS: [PinDefinition; 4] = [
    PinDefinition::new("value", "值", PinType::Number, PinDirection::Input),
    PinDefinition::new("min", "下限", PinType::Number, PinDirection::Input),
    PinDefinition::new("max", "上限", PinType::Number, PinDirection::Input),
    PinDefinition::new("result", "结果", PinType::Number, PinDirection::Output),
];
static SELECT_PINS: [PinDefinition; 4] = [
    PinDefinition::new("condition", "条件", PinType::Boolean, PinDirection::Input),
    PinDefinition::new("true_value", "为真", PinType::Any, PinDirection::Input),
    PinDefinition::new("false_value", "为假", PinType::Any, PinDirection::Input),
    PinDefinition::new("result", "结果", PinType::Any, PinDirection::Output),
];
static SELECT_INT_PINS: [PinDefinition; 7] = [
    PinDefinition::new("index", "索引", PinType::Integer, PinDirection::Input),
    PinDefinition::new("option_0", "选项 0", PinType::Any, PinDirection::Input),
    PinDefinition::new("option_1", "选项 1", PinType::Any, PinDirection::Input),
    PinDefinition::new("option_2", "选项 2", PinType::Any, PinDirection::Input),
    PinDefinition::new("option_3", "选项 3", PinType::Any, PinDirection::Input),
    PinDefinition::new("default", "默认", PinType::Any, PinDirection::Input),
    PinDefinition::new("result", "结果", PinType::Any, PinDirection::Output),
];
static HANDLE_PINS: [PinDefinition; 1] = [PinDefinition::new(
    "out",
    "实例",
    PinType::Handle,
    PinDirection::Output,
)];
static YIELD_PINS: [PinDefinition; 2] = [
    PinDefinition::new("exec", "执行", PinType::Flow, PinDirection::Input),
    PinDefinition::new("then", "继续", PinType::Flow, PinDirection::Output),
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
    InputEvent,
    FunctionEntry,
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
    ArrayMake,
    ArrayGet,
    ArraySet,
    StructMake,
    StructGet,
    StructSet,
    EnumConst,
    EnumIs,
    ForEach,
    GetVariable,
    GetLocal,
    SetLocal,
    SetVariable,
    SelfValue,
    OwnerValue,
    EventParameter,
    Convert,
    Compare,
    Subtract,
    Divide,
    Not,
    EmitEvent,
    WaitEvent,
    Yield,
    GetBinding,
    HostQuery,
    HostCommand,
    HostTask,
    LibraryCall,
    CallFunction,
    CallTask,
    Return,
    PublicCall,
    GetPublicProperty,
    SetPublicProperty,
    SubscribePublicSignal,
    SwitchOnInt,
    SwitchOnString,
    DoN,
    DoOnce,
    FlipFlop,
    ForLoop,
    ForLoopWithBreak,
    Gate,
    MultiGate,
    Sequence,
    WhileLoop,
    Timeline,
    MathExpression,
    And,
    Or,
    NearlyEqual,
    Clamp,
    Select,
    SelectInt,
}

impl NodeTemplate {
    pub const BASIC_ALL: [Self; 36] = [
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
        Self::SwitchOnInt,
        Self::SwitchOnString,
        Self::DoN,
        Self::DoOnce,
        Self::FlipFlop,
        Self::ForLoop,
        Self::ForLoopWithBreak,
        Self::Gate,
        Self::MultiGate,
        Self::Sequence,
        Self::WhileLoop,
        Self::Timeline,
        Self::MathExpression,
        Self::And,
        Self::Or,
        Self::NearlyEqual,
        Self::Clamp,
        Self::Select,
        Self::SelectInt,
    ];

    pub const ALL: [Self; 74] = [
        Self::BeginPlay,
        Self::InputEvent,
        Self::FunctionEntry,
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
        Self::ArrayMake,
        Self::ArrayGet,
        Self::ArraySet,
        Self::StructMake,
        Self::StructGet,
        Self::StructSet,
        Self::EnumConst,
        Self::EnumIs,
        Self::ForEach,
        Self::GetVariable,
        Self::GetLocal,
        Self::SetLocal,
        Self::SetVariable,
        Self::SelfValue,
        Self::OwnerValue,
        Self::EventParameter,
        Self::Convert,
        Self::Compare,
        Self::Subtract,
        Self::Divide,
        Self::Not,
        Self::EmitEvent,
        Self::WaitEvent,
        Self::Yield,
        Self::GetBinding,
        Self::HostQuery,
        Self::HostCommand,
        Self::HostTask,
        Self::LibraryCall,
        Self::CallFunction,
        Self::CallTask,
        Self::Return,
        Self::PublicCall,
        Self::GetPublicProperty,
        Self::SetPublicProperty,
        Self::SubscribePublicSignal,
        Self::SwitchOnInt,
        Self::SwitchOnString,
        Self::DoN,
        Self::DoOnce,
        Self::FlipFlop,
        Self::ForLoop,
        Self::ForLoopWithBreak,
        Self::Gate,
        Self::MultiGate,
        Self::Sequence,
        Self::WhileLoop,
        Self::Timeline,
        Self::MathExpression,
        Self::And,
        Self::Or,
        Self::NearlyEqual,
        Self::Clamp,
        Self::Select,
        Self::SelectInt,
    ];
    pub fn requires_definition_context(self) -> bool {
        !Self::BASIC_ALL.contains(&self)
    }
    pub const fn is_event_entry(self) -> bool {
        matches!(self, Self::BeginPlay | Self::InputEvent)
    }
    pub fn has_dynamic_signature(self) -> bool {
        matches!(
            self,
            Self::BeginPlay
                | Self::Timeline
                | Self::MathExpression
                | Self::SwitchOnInt
                | Self::SwitchOnString
                | Self::MultiGate
                | Self::Sequence
                | Self::FunctionEntry
                | Self::GetVariable
                | Self::ArrayMake
                | Self::ArrayGet
                | Self::ArraySet
                | Self::StructMake
                | Self::StructGet
                | Self::StructSet
                | Self::EnumConst
                | Self::EnumIs
                | Self::ForEach
                | Self::GetLocal
                | Self::SetLocal
                | Self::SetVariable
                | Self::EventParameter
                | Self::GetBinding
                | Self::EmitEvent
                | Self::WaitEvent
                | Self::HostQuery
                | Self::HostCommand
                | Self::HostTask
                | Self::LibraryCall
                | Self::CallFunction
                | Self::CallTask
                | Self::Return
                | Self::Convert
                | Self::PublicCall
                | Self::GetPublicProperty
                | Self::SetPublicProperty
                | Self::SubscribePublicSignal
        )
    }
    pub const fn title(self) -> &'static str {
        match self {
            Self::BeginPlay => "Event BeginPlay",
            Self::InputEvent => "InputEvent",
            Self::FunctionEntry => "函数入口",
            Self::Branch => "分支",
            Self::SwitchOnInt => "Switch on Int",
            Self::SwitchOnString => "Switch on String",
            Self::DoN => "DoN",
            Self::DoOnce => "DoOnce",
            Self::FlipFlop => "FlipFlop",
            Self::ForLoop => "ForLoop",
            Self::ForLoopWithBreak => "ForLoopWithBreak",
            Self::Gate => "Gate",
            Self::MultiGate => "MultiGate",
            Self::Sequence => "Sequence",
            Self::WhileLoop => "WhileLoop",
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
            Self::Timeline => "Timeline",
            Self::MathExpression => "Math Expression",
            Self::Append => "Append",
            Self::GetVariable => "读取变量",
            Self::ArrayMake => "创建数组",
            Self::ArrayGet => "读取数组元素",
            Self::ArraySet => "设置数组元素",
            Self::StructMake => "创建结构",
            Self::StructGet => "读取结构字段",
            Self::StructSet => "设置结构字段",
            Self::EnumConst => "枚举常量",
            Self::EnumIs => "比较枚举",
            Self::ForEach => "遍历数组",
            Self::GetLocal => "读取局部变量",
            Self::SetLocal => "设置局部变量",
            Self::SetVariable => "写入变量",
            Self::SelfValue => "当前实例",
            Self::OwnerValue => "所属宿主",
            Self::EventParameter => "事件参数",
            Self::Convert => "类型转换",
            Self::Compare => "比较",
            Self::Subtract => "减法",
            Self::Divide => "除法",
            Self::Not => "逻辑非",
            Self::And => "逻辑与",
            Self::Or => "逻辑或",
            Self::NearlyEqual => "近似相等",
            Self::Clamp => "范围钳制",
            Self::Select => "条件选择",
            Self::SelectInt => "按索引选择",
            Self::EmitEvent => "发出事件",
            Self::WaitEvent => "等待事件",
            Self::Yield => "让出执行",
            Self::GetBinding => "读取绑定",
            Self::HostQuery => "宿主查询",
            Self::HostCommand => "宿主命令",
            Self::HostTask => "宿主任务",
            Self::LibraryCall => "函数库调用",
            Self::CallFunction => "调用函数",
            Self::CallTask => "调用任务",
            Self::Return => "返回",
            Self::PublicCall => "调用公开接口",
            Self::GetPublicProperty => "读取公开属性",
            Self::SetPublicProperty => "写入公开属性",
            Self::SubscribePublicSignal => "订阅公开信号",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::BeginPlay => "蓝图开始运行时触发",
            Self::InputEvent => "键盘、鼠标或触控板手势开始、结束时触发",
            Self::FunctionEntry => "函数调用入口；输出当前调用的输入参数",
            Self::Branch => "根据布尔值选择执行路径",
            Self::SwitchOnInt => "按整数值选择对应的执行引脚",
            Self::SwitchOnString => "按字符串匹配自定义分支",
            Self::DoN => "最多放行 N 次，重置后重新计数",
            Self::DoOnce => "仅放行一次，重置后可再次触发",
            Self::FlipFlop => "在每次触发时交替执行 A 和 B",
            Self::ForLoop => "按首尾索引依次执行循环体，包含末尾索引",
            Self::ForLoopWithBreak => "依次执行循环体，可从 Break 引脚提前结束",
            Self::Gate => "按门的当前开关状态放行执行",
            Self::MultiGate => "每次触发按顺序或随机选取一个尚未使用的输出",
            Self::Sequence => "从上到下依次触发所有执行输出",
            Self::WhileLoop => "每次先检查条件，条件为真时执行循环体",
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
            Self::Timeline => "UE 风格时间轴：支持多轨道曲线与事件，双击节点在底部面板打开时间轴编辑器",
            Self::MathExpression => "输入 y=ax^2+bx+c 等公式，左侧为输出，右侧变量自动生成输入引脚",
            Self::Append => "串接两个字符串",
            Self::GetVariable => "读取变量；引用声明与注册的类型签名",
            Self::ArrayMake => "受控命名类型与稳定成员；从声明选择，不使用任意脚本",
            Self::ArrayGet => "受控命名类型与稳定成员；从声明选择，不使用任意脚本",
            Self::ArraySet => "受控命名类型与稳定成员；从声明选择，不使用任意脚本",
            Self::StructMake => "受控命名类型与稳定成员；从声明选择，不使用任意脚本",
            Self::StructGet => "受控命名类型与稳定成员；从声明选择，不使用任意脚本",
            Self::StructSet => "受控命名类型与稳定成员；从声明选择，不使用任意脚本",
            Self::EnumConst => "受控命名类型与稳定成员；从声明选择，不使用任意脚本",
            Self::EnumIs => "受控命名类型与稳定成员；从声明选择，不使用任意脚本",
            Self::ForEach => "受控命名类型与稳定成员；从声明选择，不使用任意脚本",
            Self::GetLocal => "读取当前图调用帧的局部变量",
            Self::SetLocal => "修改当前调用帧局部变量，不修改实例或作者状态",
            Self::SetVariable => "写入变量；引用声明与注册的类型签名",
            Self::SelfValue => "当前实例；引用声明与注册的类型签名",
            Self::OwnerValue => "所属宿主；引用声明与注册的类型签名",
            Self::EventParameter => "事件参数；引用声明与注册的类型签名",
            Self::Convert => "类型转换；引用声明与注册的类型签名",
            Self::Compare => "比较；引用声明与注册的类型签名",
            Self::Subtract => "减法；引用声明与注册的类型签名",
            Self::Divide => "除法；引用声明与注册的类型签名",
            Self::Not => "逻辑非；引用声明与注册的类型签名",
            Self::And => "对两个布尔值求逻辑与（短路求值）",
            Self::Or => "对两个布尔值求逻辑或（短路求值）",
            Self::NearlyEqual => "判断两个数值之差的绝对值是否在容差范围内（默认容差 1e-4）",
            Self::Clamp => "将数值限制在 [min, max] 区间内",
            Self::Select => "纯数据条件选择：根据布尔条件短路返回 true_value 或 false_value，无需执行流分支",
            Self::SelectInt => "纯数据整数索引选择：按 index (0..=3) 短路返回对应选项，越界或未连线时返回 default",
            Self::EmitEvent => "发出事件；引用声明与注册的类型签名",
            Self::WaitEvent => "等待事件；引用声明与注册的类型签名",
            Self::Yield => "让出执行；引用声明与注册的类型签名",
            Self::GetBinding => "读取绑定；引用声明与注册的类型签名",
            Self::HostQuery => "宿主查询；引用声明与注册的类型签名",
            Self::HostCommand => "宿主命令；引用声明与注册的类型签名",
            Self::HostTask => "宿主任务；引用声明与注册的类型签名",
            Self::LibraryCall => "调用精确锁定的 Rust 或 WASM 函数；签名来自受控函数库",
            Self::CallFunction => "调用函数；引用声明与注册的类型签名",
            Self::CallTask => "调用任务；引用声明与注册的类型签名",
            Self::Return => "返回；引用声明与注册的类型签名",
            Self::PublicCall
            | Self::GetPublicProperty
            | Self::SetPublicProperty
            | Self::SubscribePublicSignal => "经授权冻结的公开接口；完整资源、定义、接口和端口身份",
        }
    }

    pub const fn category(self) -> NodeCategory {
        match self {
            Self::BeginPlay
            | Self::InputEvent
            | Self::EventParameter
            | Self::EmitEvent
            | Self::WaitEvent
            | Self::SubscribePublicSignal => NodeCategory::Events,
            Self::Timeline
            | Self::ForEach
            | Self::FunctionEntry
            | Self::Branch
            | Self::SwitchOnInt
            | Self::SwitchOnString
            | Self::DoN
            | Self::DoOnce
            | Self::FlipFlop
            | Self::ForLoop
            | Self::ForLoopWithBreak
            | Self::Gate
            | Self::MultiGate
            | Self::Sequence
            | Self::WhileLoop
            | Self::SetVariable
            | Self::SetLocal
            | Self::Yield
            | Self::CallFunction
            | Self::CallTask
            | Self::Return
            | Self::PublicCall
            | Self::SetPublicProperty => NodeCategory::Flow,
            Self::ArrayMake
            | Self::ArrayGet
            | Self::ArraySet
            | Self::StructMake
            | Self::StructGet
            | Self::StructSet
            | Self::EnumConst
            | Self::EnumIs
            | Self::Boolean
            | Self::Integer
            | Self::Float
            | Self::String
            | Self::Text
            | Self::Name
            | Self::Color
            | Self::Vector
            | Self::Object
            | Self::GetVariable
            | Self::GetLocal
            | Self::SelfValue
            | Self::OwnerValue
            | Self::GetBinding
            | Self::GetPublicProperty => NodeCategory::Data,
            Self::Add
            | Self::Multiply
            | Self::Subtract
            | Self::Divide
            | Self::Not
            | Self::And
            | Self::Or
            | Self::NearlyEqual
            | Self::Clamp
            | Self::Compare
            | Self::Convert
            | Self::MathExpression => NodeCategory::Math,
            Self::Select | Self::SelectInt => NodeCategory::Flow,
            Self::PrintString
            | Self::Delay
            | Self::FormatText
            | Self::Append
            | Self::HostQuery
            | Self::HostCommand
            | Self::LibraryCall
            | Self::HostTask => NodeCategory::Utilities,
        }
    }

    pub const fn default_size_array(self) -> [f32; 2] {
        match self {
            Self::BeginPlay => [200.0, 80.0],
            Self::InputEvent => [200.0, 126.0],
            Self::Branch => [220.0, 166.0],
            Self::Gate | Self::MultiGate => [250.0, 216.0],
            Self::ForLoopWithBreak => [250.0, 190.0],
            Self::ForLoop | Self::DoOnce | Self::DoN => [230.0, 164.0],
            Self::Boolean
            | Self::Integer
            | Self::Float
            | Self::String
            | Self::Text
            | Self::Name
            | Self::Color
            | Self::Vector
            | Self::Object => [200.0, 118.0],
            Self::Add | Self::Multiply | Self::Subtract | Self::Divide => [210.0, 92.0],
            Self::PrintString => [240.0, 246.0],
            Self::Delay => [210.0, 142.0],
            Self::FormatText => [230.0, 170.0],
            Self::Timeline => [260.0, 256.0],
            Self::MathExpression => [284.0, 180.0],
            Self::Append => [210.0, 142.0],
            _ => [240.0, 152.0],
        }
    }

    pub fn pins(self) -> &'static [PinDefinition] {
        match self {
            Self::BeginPlay | Self::FunctionEntry => &BEGIN_PLAY_PINS,
            Self::InputEvent => &INPUT_EVENT_PINS,
            Self::Branch => &BRANCH_PINS,
            Self::SwitchOnInt => crate::flow_control::SWITCH_ON_INT_PINS,
            Self::SwitchOnString => crate::flow_control::SWITCH_ON_STRING_PINS,
            Self::DoN => crate::flow_control::DO_N_PINS,
            Self::DoOnce => crate::flow_control::DO_ONCE_PINS,
            Self::FlipFlop => crate::flow_control::FLIP_FLOP_PINS,
            Self::ForLoop => crate::flow_control::FOR_LOOP_PINS,
            Self::ForLoopWithBreak => crate::flow_control::FOR_LOOP_WITH_BREAK_PINS,
            Self::Gate => crate::flow_control::GATE_PINS,
            Self::MultiGate => crate::flow_control::MULTI_GATE_PINS,
            Self::Sequence => crate::flow_control::SEQUENCE_PINS,
            Self::WhileLoop => crate::flow_control::WHILE_LOOP_PINS,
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
            Self::Timeline => &TIMELINE_PINS,
            Self::MathExpression => &MATH_EXPRESSION_PINS,
            Self::Append => &APPEND_PINS,
            Self::Subtract | Self::Divide => &MATH_PINS,
            Self::Compare => &COMPARE_PINS,
            Self::Not => &NOT_PINS,
            Self::And | Self::Or => &LOGIC_BINARY_PINS,
            Self::NearlyEqual => &NEARLY_EQUAL_PINS,
            Self::Clamp => &CLAMP_PINS,
            Self::Select => &SELECT_PINS,
            Self::SelectInt => &SELECT_INT_PINS,
            Self::SelfValue | Self::OwnerValue => &HANDLE_PINS,
            Self::Yield => &YIELD_PINS,
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinDirection {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinType {
    NamedType(crate::TypeId),
    ImportedType {
        import: crate::ImportId,
        type_id: crate::TypeId,
    },
    LibraryType {
        import: crate::LibraryImportId,
        type_id: crate::TypeId,
    },
    ImportedLibraryType {
        import: crate::ImportId,
        library: crate::LibraryImportId,
        type_id: crate::TypeId,
    },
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
    Handle,
    Resource,
    /// Runtime-owned opaque buffer; never author-persisted as a value.
    Bytes,
    Any,
}

impl PinType {
    pub const fn label(self) -> &'static str {
        match self {
            Self::NamedType(_) => "命名类型",
            Self::ImportedType { .. } => "导入类型",
            Self::LibraryType { .. } => "库类型",
            Self::ImportedLibraryType { .. } => "公开库类型",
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
            Self::Handle => "运行句柄",
            Self::Resource => "冻结资源",
            Self::Bytes => "字节流",
            Self::Any => "任意",
        }
    }

    /// Canonical lowercase wire type name shared across MCP catalogs, schemas, and pin outputs.
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::NamedType(_) => "named_type",
            Self::ImportedType { .. } => "imported_type",
            Self::LibraryType { .. } => "library_type",
            Self::ImportedLibraryType { .. } => "imported_library_type",
            Self::Flow => "flow",
            Self::Boolean => "boolean",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::String => "string",
            Self::Text => "text",
            Self::Color => "color",
            Self::Name => "name",
            Self::Vector => "vector",
            Self::Object => "object",
            Self::Handle => "handle",
            Self::Resource => "resource",
            Self::Bytes => "bytes",
            Self::Any => "any",
        }
    }

    /// Map a localized `label()` or legacy Debug name to its canonical `wire_name()`.
    pub fn wire_name_from_str(raw: &str) -> Option<&'static str> {
        Some(match raw {
            "命名类型" | "NamedType" | "named_type" => "named_type",
            "导入类型" | "ImportedType" | "imported_type" => "imported_type",
            "库类型" | "LibraryType" | "library_type" => "library_type",
            "公开库类型" | "ImportedLibraryType" | "imported_library_type" => "imported_library_type",
            "执行" | "Flow" | "flow" => "flow",
            "布尔" | "Boolean" | "Bool" | "bool" | "boolean" => "boolean",
            "整数" | "Integer" | "Int" | "int" | "integer" => "integer",
            "浮点" | "Number" | "Float" | "float" | "number" => "number",
            "字符串" | "String" | "string" => "string",
            "文本" | "Text" | "text" => "text",
            "颜色" | "Color" | "color" => "color",
            "名称" | "Name" | "name" => "name",
            "向量" | "Vector" | "vector" => "vector",
            "对象" | "Object" | "object" => "object",
            "运行句柄" | "Handle" | "handle" => "handle",
            "冻结资源" | "Resource" | "resource" => "resource",
            "字节流" | "Bytes" | "bytes" => "bytes",
            "任意" | "Any" | "any" => "any",
            _ => return None,
        })
    }

    pub fn accepts(self, other: Self) -> bool {
        // Execution and opaque Bytes wires require exact types; Any is no authority bypass.
        if matches!(self, Self::Flow | Self::Bytes) || matches!(other, Self::Flow | Self::Bytes) {
            return self == other;
        }
        if matches!(
            self,
            Self::NamedType(_)
                | Self::ImportedType { .. }
                | Self::LibraryType { .. }
                | Self::ImportedLibraryType { .. }
        ) || matches!(
            other,
            Self::NamedType(_)
                | Self::ImportedType { .. }
                | Self::LibraryType { .. }
                | Self::ImportedLibraryType { .. }
        ) {
            return self == other;
        }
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

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinDefinition {
    pub id: Cow<'static, str>,
    pub label: Cow<'static, str>,
    pub data_type: PinType,
    pub direction: PinDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<PortId>,
}

impl PinDefinition {
    pub const fn new(
        id: &'static str,
        label: &'static str,
        data_type: PinType,
        direction: PinDirection,
    ) -> Self {
        Self {
            id: Cow::Borrowed(id),
            label: Cow::Borrowed(label),
            data_type,
            direction,
            port: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "snake_case",
    tag = "kind",
    content = "value",
    deny_unknown_fields
)]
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
    Variable(Option<VariableId>),
    Local(Option<crate::LocalVariableId>),
    Collection(CollectionProperty),
    Event(Option<EventId>),
    Parameter(Option<PortId>),
    Binding(Option<BindingId>),
    Export(Option<ExportId>),
    Type(PinType),
    Comparison(CompareMode),
    HostCall(HostCallProperty),
    LibraryCall(crate::LibraryCallProperty),
    PublicInterface(crate::PublicInterfaceProperty),
    None,
    FlowOutputs(crate::FlowOutputLayout),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionProperty {
    pub ty: Option<PinType>,
    pub field: Option<crate::FieldId>,
    pub variant: Option<crate::VariantId>,
    pub body: Option<crate::ExportId>,
    pub count: u32,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintStringColor {
    Cyan,
    Yellow,
    Red,
    White,
    // Named colors keep their original JSON strings. Custom colors use an RGBA array.
    #[serde(untagged)]
    Rgba(#[serde(deserialize_with = "deserialize_print_string_rgba")] [f32; 4]),
}

fn deserialize_print_string_rgba<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<[f32; 4], D::Error> {
    let rgba = <[f64; 4]>::deserialize(deserializer)?;
    if rgba.iter().any(|value| !(0.0..=1.0).contains(value)) {
        return Err(serde::de::Error::custom(
            "expected RGBA components from 0 to 1",
        ));
    }
    Ok(rgba.map(|value| value as f32))
}

impl PartialEq for PrintStringColor {
    fn eq(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
            && self.rgba().map(f32::to_bits) == other.rgba().map(f32::to_bits)
    }
}

impl Eq for PrintStringColor {}

impl PrintStringColor {
    pub const fn rgba(self) -> [f32; 4] {
        match self {
            Self::Cyan => [0.0, 0.66, 1.0, 1.0],
            Self::Yellow => [1.0, 0.82, 0.2, 1.0],
            Self::Red => [1.0, 0.22, 0.25, 1.0],
            Self::White => [1.0, 1.0, 1.0, 1.0],
            Self::Rgba(value) => value,
        }
    }

    pub fn has_valid_rgba(self) -> bool {
        self.rgba()
            .into_iter()
            .all(|value| (0.0..=1.0).contains(&value))
    }

    pub const fn legacy_name(self) -> Option<&'static str> {
        match self {
            Self::Cyan => Some("cyan"),
            Self::Yellow => Some("yellow"),
            Self::Red => Some("red"),
            Self::White => Some("white"),
            Self::Rgba(_) => None,
        }
    }

    pub fn from_legacy_name(value: &str) -> Option<Self> {
        match value {
            "cyan" => Some(Self::Cyan),
            "yellow" => Some(Self::Yellow),
            "red" => Some(Self::Red),
            "white" => Some(Self::White),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Cyan => "青色",
            Self::Yellow => "黄色",
            Self::Red => "红色",
            Self::White => "白色",
            Self::Rgba(_) => "自定义",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Cyan => Self::Yellow,
            Self::Yellow => Self::Red,
            Self::Red => Self::White,
            Self::White | Self::Rgba(_) => Self::Cyan,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
        crate::default_source::default_print_string_source().to_owned()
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
            Self::FlowOutputs(layout) => {
                let count = layout.outputs.len() + usize::from(layout.has_default);
                format!("{count} 个输出")
            }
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
            Self::Collection(p) => {
                p.ty.map(|t| t.label().to_owned())
                    .unwrap_or_else(|| "未选择受控类型".into())
            }
            Self::Local(id) => id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "未选择局部变量".into()),
            Self::Variable(id) => id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "未选择变量".into()),
            Self::Event(id) => id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "未选择事件".into()),
            Self::Parameter(id) => id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "未选择参数".into()),
            Self::Binding(id) => id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "未选择绑定".into()),
            Self::Export(id) => id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "未选择接口".into()),
            Self::Type(ty) => ty.label().into(),
            Self::Comparison(mode) => format!("{mode:?}"),
            Self::HostCall(call) => call
                .operation
                .map(|op| format!("{} v{}", op.identifier(), call.version))
                .unwrap_or_else(|| "未选择宿主操作".into()),
            Self::LibraryCall(call) => {
                if call.is_unselected() {
                    "未选择函数库函数".into()
                } else {
                    call.function_id.clone()
                }
            }
            Self::PublicInterface(p) => p
                .import
                .map(|id| id.to_string())
                .unwrap_or_else(|| "未选择公开接口".into()),
            Self::None => "—".into(),
        }
    }

    pub fn for_template(template: NodeTemplate) -> Self {
        crate::default_source::default_property_source(template).to_owned()
    }
}

/// Dynamic pin inventory, shared by author DTOs and editor projections.
pub fn node_pin(
    template: NodeTemplate,
    arguments: usize,
    index: usize,
) -> Option<&'static PinDefinition> {
    if template == NodeTemplate::FormatText {
        if index == 0 {
            Some(&FORMAT_TEXT_PINS[0])
        } else if index <= arguments {
            FORMAT_TEXT_PINS.get(index)
        } else if index == arguments + 1 {
            Some(&FORMAT_TEXT_PINS[9])
        } else {
            None
        }
    } else {
        template.pins().get(index)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareMode {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostCallProperty {
    pub operation: Option<HostOperation>,
    pub version: u32,
}
impl Default for HostCallProperty {
    fn default() -> Self {
        crate::default_source::default_host_call_source().to_owned()
    }
}
