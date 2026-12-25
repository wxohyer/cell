//! 实际节点语义定义来源；计量与registry emit共用这份借用声明。
//! NodeTemplate枚举仅属于默认语义provider，费用算法只处理实际字符串/容器。
use crate::semantics::{BlueprintNodeDefinition, BlueprintPortDefinition, NodeIntent};
use crate::*;
use cell_project::{ProjectCommandError, ProjectDomainPreparationBudget, ProjectErrorCode};
use std::mem::size_of;
#[derive(Clone, Copy)]
pub(crate) struct NodeDefinitionSource<'a> {
    pub template: NodeTemplate,
    pub kind: &'a str,
    pub intent: NodeIntent,
    pub category: NodeCategory,
    pub label: &'a str,
    pub description: &'a str,
    pub aliases: &'a [&'a str],
    pub ports: &'a [PinDefinition],
}
pub(crate) fn definition_source(template: NodeTemplate) -> NodeDefinitionSource<'static> {
    let (intent, aliases): (NodeIntent, &[&str]) = match template {
        NodeTemplate::BeginPlay => (NodeIntent::Trigger, &["开始", "程序启动"]),
        NodeTemplate::InputEvent => (NodeIntent::Trigger, &["键盘", "鼠标", "keyboard", "mouse"]),
        NodeTemplate::FunctionEntry => (NodeIntent::Trigger, &[]),
        NodeTemplate::LibraryCall => (NodeIntent::Transform, &[]),
        NodeTemplate::Branch => (NodeIntent::Decide, &["如果", "判断", "二选一"]),
        NodeTemplate::SwitchOnInt => (NodeIntent::Decide, &["整数分支", "整数选择"]),
        NodeTemplate::SwitchOnString => (NodeIntent::Decide, &["字符串分支", "字符串选择"]),
        NodeTemplate::DoN => (NodeIntent::ControlFlow, &["限次执行", "执行 N 次", "do n"]),
        NodeTemplate::DoOnce => (NodeIntent::ControlFlow, &["执行一次", "单次执行", "do once"]),
        NodeTemplate::FlipFlop => (NodeIntent::ControlFlow, &["交替执行", "轮流执行", "flip flop"]),
        NodeTemplate::ForLoop => (NodeIntent::ControlFlow, &["计数循环", "区间循环", "for loop"]),
        NodeTemplate::ForLoopWithBreak => (
            NodeIntent::ControlFlow,
            &["可中断循环", "带中断的循环", "for loop with break"],
        ),
        NodeTemplate::Gate => (NodeIntent::ControlFlow, &["门控", "开关门"]),
        NodeTemplate::MultiGate => (NodeIntent::ControlFlow, &["多路门", "多路执行", "multi gate"]),
        NodeTemplate::Sequence => (NodeIntent::ControlFlow, &["顺序执行", "依次执行"]),
        NodeTemplate::WhileLoop => (NodeIntent::ControlFlow, &["条件循环", "当条件成立", "while loop"]),
        NodeTemplate::Boolean => (NodeIntent::Provide, &["真假", "开关"]),
        NodeTemplate::Integer => (NodeIntent::Provide, &["整数", "计数"]),
        NodeTemplate::Float => (NodeIntent::Provide, &["小数", "数值"]),
        NodeTemplate::String => (NodeIntent::Provide, &["字符串", "字符"]),
        NodeTemplate::Text => (NodeIntent::Provide, &["文字", "本地化文本"]),
        NodeTemplate::Name => (NodeIntent::Provide, &["名称", "标识"]),
        NodeTemplate::Color => (NodeIntent::Provide, &["颜色", "RGBA"]),
        NodeTemplate::Vector => (NodeIntent::Provide, &["坐标", "方向"]),
        NodeTemplate::Object => (NodeIntent::Provide, &["对象", "引用"]),
        NodeTemplate::Add => (NodeIntent::Transform, &["相加", "求和"]),
        NodeTemplate::Multiply => (NodeIntent::Transform, &["相乘", "乘法"]),
        NodeTemplate::MathExpression => (
            NodeIntent::Transform,
            &[
                "数学表达式",
                "公式",
                "表达式",
                "math expression",
                "LaTeX",
                "二次函数",
            ],
        ),
        NodeTemplate::PrintString => (
            NodeIntent::Communicate,
            &[
                "显示文字",
                "输出日志",
                "通知",
                "打印",
                "打印字符串",
                "输出文本",
            ],
        ),
        NodeTemplate::Delay => (NodeIntent::Wait, &["等待", "稍后继续"]),
        NodeTemplate::FormatText => (NodeIntent::Transform, &["格式化文字", "填入文本"]),
        NodeTemplate::Append => (NodeIntent::Transform, &["拼接", "连接文字"]),
        NodeTemplate::Timeline => (NodeIntent::Transform, &["时间轴", "曲线", "关键帧"]),
        NodeTemplate::ArrayMake => (NodeIntent::Transform, &[]),
        NodeTemplate::ArrayGet => (NodeIntent::Transform, &[]),
        NodeTemplate::ArraySet => (NodeIntent::Transform, &[]),
        NodeTemplate::StructMake => (NodeIntent::Transform, &[]),
        NodeTemplate::StructGet => (NodeIntent::Transform, &[]),
        NodeTemplate::StructSet => (NodeIntent::Transform, &[]),
        NodeTemplate::EnumConst => (NodeIntent::Transform, &[]),
        NodeTemplate::EnumIs => (NodeIntent::Transform, &[]),
        NodeTemplate::ForEach => (NodeIntent::Transform, &[]),
        NodeTemplate::GetLocal => (NodeIntent::Provide, &[]),
        NodeTemplate::SetLocal => (NodeIntent::Transform, &[]),
        NodeTemplate::GetVariable => (NodeIntent::Provide, &[]),
        NodeTemplate::SetVariable => (NodeIntent::Transform, &[]),
        NodeTemplate::SelfValue => (NodeIntent::Provide, &[]),
        NodeTemplate::OwnerValue => (NodeIntent::Provide, &[]),
        NodeTemplate::EventParameter => (NodeIntent::Provide, &[]),
        NodeTemplate::Convert => (NodeIntent::Transform, &[]),
        NodeTemplate::Compare => (NodeIntent::Transform, &[]),
        NodeTemplate::Subtract => (NodeIntent::Transform, &[]),
        NodeTemplate::Divide => (NodeIntent::Transform, &[]),
        NodeTemplate::Not => (NodeIntent::Transform, &[]),
        NodeTemplate::And => (NodeIntent::Transform, &["逻辑与", "且", "and", "&&"]),
        NodeTemplate::Or => (NodeIntent::Transform, &["逻辑或", "或", "or", "||"]),
        NodeTemplate::NearlyEqual => (NodeIntent::Transform, &["近似相等", "容差", "nearly_equal", "approx"]),
        NodeTemplate::Clamp => (NodeIntent::Transform, &["钳制", "限幅", "clamp"]),
        NodeTemplate::Select => (NodeIntent::Transform, &["条件选择", "三元", "select", "ternary"]),
        NodeTemplate::SelectInt => (NodeIntent::Transform, &["索引选择", "多选", "select_int"]),
        NodeTemplate::EmitEvent => (NodeIntent::Transform, &[]),
        NodeTemplate::WaitEvent => (NodeIntent::Wait, &[]),
        NodeTemplate::Yield => (NodeIntent::Wait, &[]),
        NodeTemplate::GetBinding => (NodeIntent::Provide, &[]),
        NodeTemplate::HostQuery => (NodeIntent::Transform, &[]),
        NodeTemplate::HostCommand => (NodeIntent::Transform, &[]),
        NodeTemplate::HostTask => (NodeIntent::Wait, &[]),
        NodeTemplate::CallFunction => (NodeIntent::Transform, &[]),
        NodeTemplate::CallTask => (NodeIntent::Wait, &[]),
        NodeTemplate::Return => (NodeIntent::Transform, &[]),
        NodeTemplate::PublicCall => (NodeIntent::Transform, &[]),
        NodeTemplate::GetPublicProperty => (NodeIntent::Transform, &[]),
        NodeTemplate::SetPublicProperty => (NodeIntent::Transform, &[]),
        NodeTemplate::SubscribePublicSignal => (NodeIntent::Transform, &[]),
    };
    let kind = crate::action_schema_source::blueprint_node_kind(template);
    NodeDefinitionSource {
        template,
        kind,
        intent,
        category: template.category(),
        label: template.title(),
        description: template.description(),
        aliases,
        ports: template.pins(),
    }
}
fn error() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        "node definition source cost overflow",
    )
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b).ok_or_else(error)
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b).ok_or_else(error)
}
fn text(n: usize) -> Result<u64, ProjectCommandError> {
    add(mul(n as u64, 2)?, 32)
}
fn vector<T>(n: usize) -> Result<u64, ProjectCommandError> {
    add(mul(n as u64, 4 * size_of::<T>() as u64)?, 128)
}
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NodeRegistryMetrics {
    pub definitions: u64,
    pub native_bytes: u64,
    pub metadata_work: u64,
    pub constructor_work: u64,
    pub max_static_pins: u64,
    pub static_pin_bytes: u64,
}
impl NodeDefinitionSource<'_> {
    pub(crate) fn owned_native(&self) -> Result<u64, ProjectCommandError> {
        let mut bytes = add(
            size_of::<BlueprintNodeDefinition>() as u64,
            add(
                vector::<String>(self.aliases.len())?,
                vector::<BlueprintPortDefinition>(self.ports.len())?,
            )?,
        )?;
        for value in [self.kind, self.label, self.description] {
            bytes = add(bytes, text(value.len())?)?;
        }
        for alias in self.aliases {
            bytes = add(bytes, text(alias.len())?)?;
        }
        for port in self.ports {
            bytes = add(bytes, add(text(port.id.len())?, text(port.label.len())?)?)?;
        }
        Ok(bytes)
    }
    pub(crate) fn materialize(&self) -> BlueprintNodeDefinition {
        BlueprintNodeDefinition {
            template: self.template,
            kind: self.kind.parse().expect("code-owned semantic kind"),
            intent: self.intent,
            category: self.category,
            label: self.label.to_owned(),
            description: self.description.to_owned(),
            aliases: self.aliases.iter().map(|s| (*s).to_owned()).collect(),
            ports: self
                .ports
                .iter()
                .map(|p| BlueprintPortDefinition {
                    key: p.id.to_string(),
                    label: p.label.to_string(),
                    data_type: p.data_type,
                    direction: p.direction,
                })
                .collect(),
        }
    }
}
pub(crate) fn prepare_registry(
    budget: &mut dyn ProjectDomainPreparationBudget,
) -> Result<(Vec<BlueprintNodeDefinition>, NodeRegistryMetrics), ProjectCommandError> {
    let mut metrics = NodeRegistryMetrics::default();
    // One immutable semantic provider supplies both passes. Only lengths and
    // inline descriptor metadata are read before owning construction.
    for template in NodeTemplate::ALL {
        budget.reserve(1, 0, 0)?;
        let source = definition_source(template);
        let metadata = add(
            6,
            add(
                source.aliases.len() as u64,
                mul(source.ports.len() as u64, 2)?,
            )?,
        )?;
        budget.reserve(metadata, 0, 0)?;
        let native = source.owned_native()?;
        metrics.definitions = add(metrics.definitions, 1)?;
        metrics.native_bytes = add(metrics.native_bytes, native)?;
        metrics.metadata_work = add(metrics.metadata_work, add(1, metadata)?)?;
        metrics.constructor_work = add(metrics.constructor_work, native)?;
        metrics.max_static_pins = metrics.max_static_pins.max(source.ports.len() as u64);
        for port in source.ports {
            metrics.static_pin_bytes = add(
                metrics.static_pin_bytes,
                add(port.id.len() as u64, port.label.len() as u64)?,
            )?;
        }
    }
    let outer = add(
        mul(
            metrics.definitions,
            4 * size_of::<BlueprintNodeDefinition>() as u64,
        )?,
        128,
    )?;
    metrics.native_bytes = add(metrics.native_bytes, outer)?;
    metrics.constructor_work = add(metrics.constructor_work, outer)?;
    // Lock all real payloads and Vec backing before with_capacity or to_owned.
    budget.reserve(
        metrics.constructor_work,
        metrics.native_bytes,
        metrics.native_bytes,
    )?;
    let capacity = usize::try_from(metrics.definitions).map_err(|_| error())?;
    let mut definitions = Vec::with_capacity(capacity);
    for template in NodeTemplate::ALL {
        definitions.push(definition_source(template).materialize());
    }
    Ok((definitions, metrics))
}
