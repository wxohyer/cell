//! 蓝图节点检查器模式门面：定义 Field/FieldSpec 与基础字段解析，并聚合上下文库字段与候选值子模块。

//! Typed Blueprint Inspector fields and author intent conversion.
//! The frontend owns only widgets, focus and the frozen edit lease.
use crate::{BlueprintNode, author_commands::BlueprintEditKind};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Title,
    Enabled,
    X,
    Y,
    Width,
    Height,
    Arguments,
    FlowAdd,
    FlowRemove(u32),
    FlowCase(u32),
    FlowStart,
    FlowDefault,
    FlowCaseSensitive,
    MathExpression,
    Timeline,
    Value,
    PrintText,
    PrintScreen,
    PrintLog,
    PrintColor,
    PrintDuration,
    PrintKey,
    Symbol,
    ReceiverEvent,
    InputKey,
    InputModifier(InputModifier),
    HostOperation,
    HostVersion,
    ConversionType,
    Comparison,
    CollectionType,
    CollectionField,
    CollectionVariant,
    CollectionBody,
    CollectionCount,
    LibraryInput(crate::PortId),
    LibraryParameter(crate::FieldId),
    LibraryErrorMode,
    LibraryContext,
    LibraryDiagnostic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InputModifier {
    Command,
    Alt,
    Shift,
    Control,
}

impl Field {
    /// 这些签名字段直接验证作者输入，不从声明候选列表中选择。
    pub(crate) fn accepts_free_signature_value(self) -> bool {
        matches!(
            self,
            Self::CollectionCount | Self::FlowAdd | Self::MathExpression | Self::Timeline
        )
    }

    /// Presentation only. Advanced rows keep the same author command and identity.
    pub const fn is_advanced(self) -> bool {
        self.is_geometry()
            || matches!(
                self,
                Self::PrintKey | Self::HostVersion | Self::LibraryDiagnostic
            )
    }

    pub const fn is_geometry(self) -> bool {
        matches!(self, Self::X | Self::Y | Self::Width | Self::Height)
    }

    /// Stable row identity. Labels and author revisions are not row keys.
    pub fn key(self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::Title => "title",
            Self::Enabled => "enabled",
            Self::X => "position.x",
            Self::Y => "position.y",
            Self::Width => "size.width",
            Self::Height => "size.height",
            Self::Arguments => "format.arguments",
            Self::FlowAdd => "flow.add",
            Self::FlowRemove(key) => return Cow::Owned(format!("flow.remove.{key}")),
            Self::FlowCase(key) => return Cow::Owned(format!("flow.case.{key}")),
            Self::FlowStart => "flow.start_index",
            Self::FlowDefault => "flow.default",
            Self::FlowCaseSensitive => "flow.case_sensitive",
            Self::MathExpression => "math.expression",
            Self::Timeline => "timeline",
            Self::Value => "value",
            Self::PrintText => "print.text",
            Self::PrintScreen => "print.screen",
            Self::PrintLog => "print.log",
            Self::PrintColor => "print.color",
            Self::PrintDuration => "print.duration",
            Self::PrintKey => "print.key",
            Self::Symbol => "symbol",
            Self::ReceiverEvent => "receiver.event",
            Self::InputKey => "input.key",
            Self::InputModifier(modifier) => match modifier {
                InputModifier::Command => "input.modifier.command",
                InputModifier::Alt => "input.modifier.alt",
                InputModifier::Shift => "input.modifier.shift",
                InputModifier::Control => "input.modifier.control",
            },
            Self::HostOperation => "host.operation",
            Self::HostVersion => "host.version",
            Self::ConversionType => "conversion.type",
            Self::Comparison => "comparison",
            Self::CollectionType => "collection.type",
            Self::CollectionField => "collection.field",
            Self::CollectionVariant => "collection.variant",
            Self::CollectionBody => "collection.body",
            Self::CollectionCount => "collection.count",
            Self::LibraryInput(id) => return Cow::Owned(format!("library.input.{id}")),
            Self::LibraryParameter(id) => return Cow::Owned(format!("library.parameter.{id}")),
            Self::LibraryDiagnostic => "library.diagnostic",
            Self::LibraryErrorMode => "library.error_mode",
            Self::LibraryContext => "library.context",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldEditorKind {
    Action,
    Text,
    Integer,
    Decimal,
    NumericList,
    Color,
    Choice,
    Boolean,
    Reference,
    ReadOnly,
    AuthorValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldSpec {
    pub field: Field,
    pub key: Cow<'static, str>,
    pub label: Cow<'static, str>,
    pub editor: FieldEditorKind,
    pub value: String,
}

pub fn field_editor_kind(node: &BlueprintNode, field: Field) -> FieldEditorKind {
    if matches!(
        node.template,
        crate::NodeTemplate::FunctionEntry | crate::NodeTemplate::Return
    ) && !field.is_geometry()
    {
        return FieldEditorKind::ReadOnly;
    }
    use crate::NodeProperty as P;
    match field {
        Field::LibraryInput(_)
        | Field::LibraryParameter(_)
        | Field::LibraryDiagnostic
        | Field::LibraryErrorMode
        | Field::LibraryContext => FieldEditorKind::ReadOnly,
        Field::Symbol
        | Field::ReceiverEvent
        | Field::InputKey
        | Field::HostOperation
        | Field::HostVersion
        | Field::ConversionType
        | Field::Comparison
        | Field::CollectionType
        | Field::CollectionField
        | Field::CollectionVariant
        | Field::CollectionBody => FieldEditorKind::Reference,
        Field::Enabled | Field::PrintScreen | Field::PrintLog | Field::InputModifier(_) => {
            FieldEditorKind::Boolean
        }
        Field::PrintColor => FieldEditorKind::Color,
        Field::FlowAdd | Field::FlowRemove(_) => FieldEditorKind::Action,
        Field::FlowCase(_) | Field::MathExpression | Field::Timeline => FieldEditorKind::Text,
        Field::FlowDefault | Field::FlowCaseSensitive => FieldEditorKind::Boolean,
        Field::FlowStart | Field::Arguments | Field::CollectionCount => FieldEditorKind::Integer,
        Field::X | Field::Y | Field::Width | Field::Height | Field::PrintDuration => {
            FieldEditorKind::Decimal
        }
        Field::Value => match node.property {
            P::Boolean(_) => FieldEditorKind::Boolean,
            P::Integer(_) => FieldEditorKind::Integer,
            P::Float(_) | P::Duration(_) => FieldEditorKind::Decimal,
            P::Vector(_) => FieldEditorKind::NumericList,
            P::Color(_) => FieldEditorKind::Color,
            _ => FieldEditorKind::Text,
        },
        Field::Title | Field::PrintText | Field::PrintKey => FieldEditorKind::Text,
    }
}

pub fn fields(node: &BlueprintNode) -> Vec<FieldSpec> {
    field_values(node, None)
        .into_iter()
        .map(|(field, label, value)| FieldSpec {
            field,
            key: field.key(),
            label,
            editor: if field_editor_kind(node, field) == FieldEditorKind::Reference {
                FieldEditorKind::ReadOnly
            } else {
                field_editor_kind(node, field)
            },
            value,
        })
        .collect()
}

/// Read one ordinary field without formatting unrelated values.
pub fn field(node: &BlueprintNode, requested: Field) -> Option<FieldSpec> {
    field_values(node, Some(requested))
        .into_iter()
        .next()
        .map(|(field, label, value)| FieldSpec {
            field,
            key: field.key(),
            label,
            editor: match field_editor_kind(node, field) {
                FieldEditorKind::Reference => FieldEditorKind::ReadOnly,
                editor => editor,
            },
            value,
        })
}

/// Exact value effects for an unchanged field schema. None requires a structure refresh.
/// This describes domain fields, never storage or UI widget types.
pub fn value_effects(before: &BlueprintNode, after: &BlueprintNode) -> Option<Vec<Field>> {
    if before.id != after.id
        || before.template != after.template
        || before.dynamic_pins != after.dynamic_pins
        || before.format_text_arguments != after.format_text_arguments
    {
        return None;
    }
    let mut changed = Vec::new();
    if before.title != after.title {
        changed.push(Field::Title);
    }
    if before.enabled != after.enabled {
        changed.push(Field::Enabled);
    }
    if before.position.x.to_bits() != after.position.x.to_bits() {
        changed.push(Field::X);
    }
    if before.position.y.to_bits() != after.position.y.to_bits() {
        changed.push(Field::Y);
    }
    if before.size.x.to_bits() != after.size.x.to_bits() {
        changed.push(Field::Width);
    }
    if before.size.y.to_bits() != after.size.y.to_bits() {
        changed.push(Field::Height);
    }
    use crate::NodeProperty as P;
    match (&before.property, &after.property) {
        (P::LibraryCall(a), P::LibraryCall(b)) => {
            if a.import != b.import
                || a.function_id != b.function_id
                || a.error_mode != b.error_mode
                || a.context_target != b.context_target
            {
                return None;
            }
            for id in a.input_overrides.keys().chain(b.input_overrides.keys()) {
                if a.input_overrides.get(id) != b.input_overrides.get(id) {
                    let field = Field::LibraryInput(*id);
                    if !changed.contains(&field) {
                        changed.push(field);
                    }
                }
            }
            for id in a
                .parameter_overrides
                .keys()
                .chain(b.parameter_overrides.keys())
            {
                if a.parameter_overrides.get(id) != b.parameter_overrides.get(id) {
                    let field = Field::LibraryParameter(*id);
                    if !changed.contains(&field) {
                        changed.push(field);
                    }
                }
            }
        }
        (P::PrintString(a), P::PrintString(b)) => {
            if a.text != b.text {
                changed.push(Field::PrintText);
            }
            if a.print_to_screen != b.print_to_screen {
                changed.push(Field::PrintScreen);
            }
            if a.print_to_log != b.print_to_log {
                changed.push(Field::PrintLog);
            }
            if a.color != b.color {
                changed.push(Field::PrintColor);
            }
            if a.duration.to_bits() != b.duration.to_bits() {
                changed.push(Field::PrintDuration);
            }
            if a.key != b.key {
                changed.push(Field::PrintKey);
            }
        }
        (a, b) if std::mem::discriminant(a) == std::mem::discriminant(b) => {
            // Domain scalar fields have stable schemas; references/collections require
            // dependent choice/structure refresh rather than guessing their effects.
            match (a, b) {
                (P::Float(a), P::Float(b)) | (P::Duration(a), P::Duration(b)) => {
                    if a.to_bits() != b.to_bits() {
                        changed.push(Field::Value);
                    }
                }
                (P::Vector(a), P::Vector(b)) => {
                    if a.iter().zip(b).any(|(a, b)| a.to_bits() != b.to_bits()) {
                        changed.push(Field::Value);
                    }
                }
                (P::Color(a), P::Color(b)) => {
                    if a.iter().zip(b).any(|(a, b)| a.to_bits() != b.to_bits()) {
                        changed.push(Field::Value);
                    }
                }
                (P::Boolean(_), P::Boolean(_))
                | (P::Integer(_), P::Integer(_))
                | (P::Text(_), P::Text(_))
                | (P::Object(_), P::Object(_)) => {
                    if a != b {
                        changed.push(match before.template {
                            crate::NodeTemplate::MathExpression => Field::MathExpression,
                            crate::NodeTemplate::Timeline => Field::Timeline,
                            _ => Field::Value,
                        });
                    }
                }
                _ if a == b => {}
                _ => return None,
            }
        }
        _ => return None,
    }
    Some(changed)
}

fn field_values(
    node: &BlueprintNode,
    requested: Option<Field>,
) -> Vec<(Field, Cow<'static, str>, String)> {
    let mut result = Vec::new();
    macro_rules! row {
        ($field:expr, $label:expr, $value:expr $(,)?) => {
            if requested.is_none_or(|requested| requested == $field) {
                result.push(($field, Cow::Borrowed($label), $value));
            }
        };
    }
    row!(Field::Title, "名称", node.title.clone());
    row!(Field::Enabled, "启用", node.enabled.to_string());
    row!(Field::X, "位置 X", node.position.x.to_string());
    row!(Field::Y, "位置 Y", node.position.y.to_string());
    row!(Field::Width, "宽度", node.size.x.to_string());
    row!(Field::Height, "高度", node.size.y.to_string());
    if node.template == crate::NodeTemplate::FormatText {
        row!(
            Field::Arguments,
            "参数数量",
            node.format_text_arguments.to_string(),
        );
    }
    match &node.property {
        crate::NodeProperty::FlowOutputs(_) => flow_outputs::rows(node, requested, &mut result),
        crate::NodeProperty::LibraryCall(call) => {
            row!(
                Field::LibraryDiagnostic,
                "函数库合同",
                if call.is_unselected() {
                    "未选择函数库函数".into()
                } else {
                    format!("{}；需要当前作者上下文以查看输入和属性", call.function_id)
                },
            );
        }
        crate::NodeProperty::Collection(p) => {
            row!(
                Field::CollectionType,
                "受控类型",
                p.ty.map(|t| t.label().to_owned())
                    .unwrap_or_else(|| "未选择".into()),
            );
            match node.template {
                crate::NodeTemplate::StructGet | crate::NodeTemplate::StructSet => row!(
                    Field::CollectionField,
                    "字段",
                    p.field
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "未选择".into()),
                ),
                crate::NodeTemplate::EnumConst | crate::NodeTemplate::EnumIs => row!(
                    Field::CollectionVariant,
                    "枚举标签",
                    p.variant
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "未选择".into()),
                ),
                crate::NodeTemplate::ForEach => row!(
                    Field::CollectionBody,
                    "遍历函数或任务",
                    p.body
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "未选择".into()),
                ),
                crate::NodeTemplate::ArrayMake => {
                    row!(Field::CollectionCount, "元素数量", p.count.to_string())
                }
                _ => {}
            }
        }
        crate::NodeProperty::PublicInterface(p) => {
            row!(Field::Symbol, "公开接口", node.property.display_value());
            if node.template == crate::NodeTemplate::SubscribePublicSignal {
                row!(
                    Field::ReceiverEvent,
                    "接收事件",
                    p.event
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "未选择事件".into()),
                );
            }
        }
        crate::NodeProperty::Local(_)
        | crate::NodeProperty::Variable(_)
        | crate::NodeProperty::Event(_)
        | crate::NodeProperty::Parameter(_)
        | crate::NodeProperty::Binding(_)
        | crate::NodeProperty::Export(_) => {
            row!(Field::Symbol, "声明", node.property.display_value())
        }
        crate::NodeProperty::HostCall(call) => {
            row!(
                Field::HostOperation,
                "宿主操作",
                node.property.display_value(),
            );
            row!(Field::HostVersion, "签名版本", call.version.to_string());
        }
        crate::NodeProperty::Type(_) => row!(
            Field::ConversionType,
            "转换类型",
            node.property.display_value(),
        ),
        crate::NodeProperty::Comparison(_) => {
            row!(Field::Comparison, "比较", node.property.display_value())
        }
        crate::NodeProperty::None => {}
        crate::NodeProperty::PrintString(p) => {
            row!(Field::PrintText, "文本", p.text.clone());
            row!(
                Field::PrintScreen,
                "屏幕输出",
                p.print_to_screen.to_string()
            );
            row!(Field::PrintLog, "日志输出", p.print_to_log.to_string());
            row!(
                Field::PrintColor,
                "颜色",
                format_components(&p.color.rgba())
            );
            row!(Field::PrintDuration, "持续秒数", p.duration.to_string());
            row!(Field::PrintKey, "键", p.key.clone());
        }
        crate::NodeProperty::Text(source)
            if node.template == crate::NodeTemplate::MathExpression =>
        {
            row!(Field::MathExpression, "表达式", source.clone());
        }
        crate::NodeProperty::Text(source) if node.template == crate::NodeTemplate::Timeline => {
            row!(Field::Timeline, "时间轴", source.clone());
        }
        value if requested.is_none_or(|field| field == Field::Value) => {
            let value = match value {
                crate::NodeProperty::Color(v) => format_components(v),
                crate::NodeProperty::Vector(v) => format_components(v),
                crate::NodeProperty::Text(v) | crate::NodeProperty::Object(v) => v.clone(),
                crate::NodeProperty::Boolean(v) => v.to_string(),
                crate::NodeProperty::Float(v) | crate::NodeProperty::Duration(v) => v.to_string(),
                crate::NodeProperty::Integer(v) => v.to_string(),
                _ => value.display_value(),
            };
            row!(Field::Value, "值", value);
        }
        _ => {}
    }
    result
}

fn format_components(components: &[impl ToString]) -> String {
    components
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn parse_field(
    node: &BlueprintNode,
    field: Field,
    value: &str,
) -> Result<BlueprintEditKind, String> {
    use crate::NodeProperty as P;
    use cell_semantics::SemanticValue as V;
    let error = || "字段格式无效，未修改文档".to_owned();
    let number = |text: &str| {
        text.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(error)
    };
    let boolean = |text: &str| match text.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "是" => Ok(true),
        "false" | "0" | "否" => Ok(false),
        _ => Err(error()),
    };
    let components = |text: &str, count, color: bool| {
        let parts = text.split(',').map(number).collect::<Result<Vec<_>, _>>()?;
        if parts.len() != count || color && parts.iter().any(|value| !(0.0..=1.0).contains(value)) {
            return Err(error());
        }
        Ok(V::List(parts.into_iter().map(V::Number).collect()))
    };
    let (name, value) = match field {
        Field::FlowAdd
        | Field::FlowRemove(_)
        | Field::FlowCase(_)
        | Field::FlowStart
        | Field::FlowDefault
        | Field::FlowCaseSensitive => {
            return flow_outputs::edit(node, field, value);
        }
        Field::LibraryInput(_)
        | Field::LibraryParameter(_)
        | Field::LibraryErrorMode
        | Field::LibraryContext => {
            return Err("函数库字段需要当前图与节点的完整作者上下文".into());
        }
        Field::LibraryDiagnostic => return Err("函数库合同信息为只读".into()),
        Field::InputModifier(_) => return Err("修饰键字段需要当前事件的完整作者上下文".into()),
        Field::Symbol
        | Field::ReceiverEvent
        | Field::InputKey
        | Field::HostOperation
        | Field::HostVersion
        | Field::ConversionType
        | Field::Comparison
        | Field::CollectionType
        | Field::CollectionField
        | Field::CollectionVariant
        | Field::CollectionBody => return Err("请选择当前声明或签名；不接受文本 UUID".into()),
        Field::Title => {
            if value.trim().is_empty() {
                return Err("名称不能为空".into());
            }
            ("blueprint.title", V::Text(value.into()))
        }
        Field::CollectionCount => {
            let count = value.trim().parse::<i64>().map_err(|_| error())?;
            if !(0..=256).contains(&count) {
                return Err(error());
            }
            ("blueprint.collection_count", V::Integer(count))
        }
        Field::Enabled => ("blueprint.enabled", V::Bool(boolean(value)?)),
        Field::X | Field::Y => {
            let mut position = node.position;
            let v = number(value)? as f32;
            if !v.is_finite() {
                return Err(error());
            }
            if field == Field::X {
                position.x = v;
            } else {
                position.y = v;
            }
            return Ok(BlueprintEditKind::Move {
                node: node.id,
                position,
            });
        }
        Field::Width | Field::Height => {
            let name = if field == Field::Width {
                "blueprint.width"
            } else {
                "blueprint.height"
            };
            let axis = usize::from(field == Field::Height);
            let mut size = [node.size.x, node.size.y];
            crate::project_adapter::resize_node(&mut size, axis, &V::Number(number(value)?))
                .map_err(|_| "宽高必须大于 0，且不超过 10000000".to_owned())?;
            (name, V::Number(f64::from(size[axis])))
        }
        Field::Arguments => {
            let count = number(value)?;
            if count.fract() != 0. || !(1. ..=8.).contains(&count) {
                return Err("参数数量应为 1 至 8 的整数".into());
            }
            ("blueprint.arguments", V::Number(count))
        }
        Field::MathExpression => {
            blueprint_definition::MathExpression::parse(value)?;
            ("blueprint.math_expression", V::Text(value.into()))
        }
        Field::Timeline => {
            blueprint_definition::TimelineDefinition::parse(value)?;
            ("blueprint.timeline", V::Text(value.into()))
        }
        Field::Value => (
            "blueprint.value",
            match &node.property {
                P::Float(_) => V::Number(number(value)?),
                P::Integer(_) => V::Integer(value.trim().parse().map_err(|_| error())?),
                P::Text(_) | P::Object(_) => V::Text(value.into()),
                P::Boolean(_) => V::Bool(boolean(value)?),
                P::Duration(_) => {
                    let v = number(value)?;
                    if v < 0. {
                        return Err(error());
                    }
                    V::Number(v)
                }
                P::Color(_) => components(value, 4, true)?,
                P::Vector(_) => components(value, 3, false)?,
                _ => return Err(error()),
            },
        ),
        Field::PrintText => ("blueprint.value", V::Text(value.into())),
        Field::PrintScreen => ("blueprint.print_to_screen", V::Bool(boolean(value)?)),
        Field::PrintLog => ("blueprint.print_to_log", V::Bool(boolean(value)?)),
        Field::PrintKey => ("blueprint.key", V::Text(value.into())),
        Field::PrintDuration => {
            let v = number(value)?;
            if v < 0. {
                return Err(error());
            }
            ("blueprint.duration", V::Number(v))
        }
        Field::PrintColor => {
            let color = value.trim().to_ascii_lowercase();
            let value = if crate::PrintStringColor::from_legacy_name(&color).is_some() {
                V::Text(color)
            } else {
                components(value, 4, true)?
            };
            ("blueprint.text_color", value)
        }
    };
    Ok(BlueprintEditKind::SetProperty {
        node: node.id,
        name: name.into(),
        value,
    })
}

mod flow_outputs;
mod choices_and_values;
mod context_and_library;

pub use choices_and_values::{choices, field_value, parse_typed_field};
#[cfg(test)]
pub(crate) use choices_and_values::ScopedSymbolKind;
pub(crate) use choices_and_values::{
    SymbolChoiceFamily, current_scoped_symbol_matches, current_signature_choices,
    signature_choices, symbol_choice_family,
};
pub use context_and_library::{
    InspectorContext, LibraryAuthorField, LibraryBindingContext, ReferenceChoice,
    author_field_edit_with_context, field_with_context, fields_with_context,
    library_author_field_with_context, parse_field_with_context, reset_field_with_context,
};
use context_and_library::{
    ChoiceContext, choice_context_valid, choice_port_ref, context_valid, library_choice_context,
    library_context, library_context_choices,
};
#[cfg(test)]
use context_and_library::{LibraryField, library_row};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod bytes_field_tests;
