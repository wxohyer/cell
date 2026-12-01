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
    Value,
    PrintText,
    PrintScreen,
    PrintLog,
    PrintColor,
    PrintDuration,
    PrintKey,
    Symbol,
    ReceiverEvent,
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

impl Field {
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
            Self::Value => "value",
            Self::PrintText => "print.text",
            Self::PrintScreen => "print.screen",
            Self::PrintLog => "print.log",
            Self::PrintColor => "print.color",
            Self::PrintDuration => "print.duration",
            Self::PrintKey => "print.key",
            Self::Symbol => "symbol",
            Self::ReceiverEvent => "receiver.event",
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
        | Field::HostOperation
        | Field::HostVersion
        | Field::ConversionType
        | Field::Comparison
        | Field::CollectionType
        | Field::CollectionField
        | Field::CollectionVariant
        | Field::CollectionBody => FieldEditorKind::Reference,
        Field::Enabled | Field::PrintScreen | Field::PrintLog => FieldEditorKind::Boolean,
        Field::PrintColor => FieldEditorKind::Color,
        Field::Arguments | Field::CollectionCount => FieldEditorKind::Integer,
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
            label: label.into(),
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
            label: label.into(),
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
                        changed.push(Field::Value);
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
) -> Vec<(Field, &'static str, String)> {
    let mut result = Vec::new();
    macro_rules! row {
        ($field:expr, $label:expr, $value:expr $(,)?) => {
            if requested.is_none_or(|requested| requested == $field) {
                result.push(($field, $label, $value));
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
        Field::LibraryInput(_)
        | Field::LibraryParameter(_)
        | Field::LibraryErrorMode
        | Field::LibraryContext => {
            return Err("函数库字段需要当前图与节点的完整作者上下文".into());
        }
        Field::LibraryDiagnostic => return Err("函数库合同信息为只读".into()),
        Field::Symbol
        | Field::ReceiverEvent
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeTemplate;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_semantics::SemanticValue;
    use math::Vec2;
    use std::collections::BTreeSet;

    fn node(template: NodeTemplate) -> BlueprintNode {
        BlueprintNode::new(SystemIdGenerator.generate(), template, Vec2::ZERO)
    }

    #[test]
    fn library_context_labels_are_readable_unambiguous_and_preserve_exact_binding_values() {
        use crate::{BindingDeclaration, BindingKind};
        let cases = [
            (
                vec![
                    ("Slider", BindingKind::LocalTarget),
                    ("Slider", BindingKind::Resource),
                    ("Button", BindingKind::LocalTarget),
                ],
                vec!["未配置对象绑定", "Slider", "Button"],
            ),
            (
                vec![
                    ("foo", BindingKind::LocalTarget),
                    ("foo", BindingKind::LocalTarget),
                    ("foo · 1", BindingKind::LocalTarget),
                ],
                vec!["未配置对象绑定", "1. foo", "2. foo", "3. foo · 1"],
            ),
            (
                vec![
                    ("  A\n B  ", BindingKind::LocalTarget),
                    ("A\tB", BindingKind::LocalTarget),
                    ("1. A B", BindingKind::LocalTarget),
                ],
                vec!["未配置对象绑定", "1. A B", "2. A B", "3. 1. A B"],
            ),
            (
                vec![
                    (" 未配置对象绑定 ", BindingKind::LocalTarget),
                    ("Other", BindingKind::LocalTarget),
                ],
                vec!["未配置对象绑定", "1. 未配置对象绑定", "2. Other"],
            ),
            (
                vec![(" Bound \t Slider ", BindingKind::LocalTarget)],
                vec!["未配置对象绑定", "Bound Slider"],
            ),
        ];
        for (specifications, expected_labels) in cases {
            let declarations = specifications
                .into_iter()
                .map(|(name, kind)| BindingDeclaration {
                    id: SystemIdGenerator.generate(),
                    name: name.into(),
                    kind,
                })
                .collect::<Vec<_>>();
            let original = declarations.clone();
            let choices = library_context_choices(&declarations);
            assert_eq!(
                choices
                    .iter()
                    .map(|choice| choice.label.as_str())
                    .collect::<Vec<_>>(),
                expected_labels
            );
            assert_eq!(
                choices
                    .iter()
                    .map(|choice| choice.label.as_str())
                    .collect::<BTreeSet<_>>()
                    .len(),
                choices.len()
            );
            assert_eq!(choices[0].value, SemanticValue::Null);
            let expected_values = declarations
                .iter()
                .filter(|declaration| declaration.kind == BindingKind::LocalTarget)
                .map(|declaration| {
                    SemanticValue::Object(std::collections::BTreeMap::from([(
                        "library.binding".parse().unwrap(),
                        SemanticValue::Text(declaration.id.to_string()),
                    )]))
                })
                .collect::<Vec<_>>();
            assert_eq!(
                choices
                    .iter()
                    .skip(1)
                    .map(|choice| choice.value.clone())
                    .collect::<Vec<_>>(),
                expected_values
            );
            assert_eq!(declarations, original, "labels cannot mutate author data");
            for (choice, declaration) in choices.iter().skip(1).zip(
                declarations
                    .iter()
                    .filter(|d| d.kind == BindingKind::LocalTarget),
            ) {
                assert!(!choice.label.contains(&declaration.id.to_string()));
            }
        }
    }

    #[test]
    fn all_node_families_have_unique_stable_inspector_row_keys() {
        for template in NodeTemplate::ALL {
            let node = node(template);
            let specs = fields(&node);
            let keys = specs
                .iter()
                .map(|spec| spec.key.clone())
                .collect::<BTreeSet<_>>();
            assert_eq!(keys.len(), specs.len(), "{template:?}");
            assert!(specs.iter().all(|spec| spec.key == spec.field.key()));
        }
    }

    #[test]
    fn boolean_value_uses_checkbox_semantics_and_one_property_command() {
        let node = node(NodeTemplate::Boolean);
        assert_eq!(
            field_editor_kind(&node, Field::Value),
            FieldEditorKind::Boolean
        );
        assert!(fields(&node).iter().any(|spec| spec.field == Field::Value));
        assert!(matches!(
            parse_field(&node, Field::Value, "false"),
            Ok(BlueprintEditKind::SetProperty { node: id, name, value: SemanticValue::Bool(false) })
                if id == node.id && name == "blueprint.value"
        ));
        assert!(parse_field(&node, Field::Value, "maybe").is_err());
    }

    #[test]
    fn format_text_argument_count_has_bounded_integer_semantics() {
        let node = node(NodeTemplate::FormatText);
        assert_eq!(
            field_editor_kind(&node, Field::Arguments),
            FieldEditorKind::Integer
        );
        assert!(
            fields(&node)
                .iter()
                .any(|spec| spec.field == Field::Arguments)
        );
        assert!(matches!(
            parse_field(&node, Field::Arguments, "8"),
            Ok(BlueprintEditKind::SetProperty { node: id, name, value: SemanticValue::Number(8.0) })
                if id == node.id && name == "blueprint.arguments"
        ));
        for value in ["0", "9", "2.5", "NaN"] {
            assert!(
                parse_field(&node, Field::Arguments, value).is_err(),
                "{value}"
            );
        }
    }
}

#[derive(Clone, Debug)]
pub struct InspectorContext {
    pub document: cell_id::CellId,
    pub graph: crate::GraphTarget,
    pub definition: std::sync::Arc<crate::BlueprintDefinition>,
    pub host_specs: Vec<blueprint::HostOperationSpec>,
    /// Validated owning-host binding categories; absent metadata cannot grant Animator choices.
    pub library_bindings: Option<LibraryBindingContext>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryBindingContext {
    pub host_kind: blueprint_definition::LibraryHostKind,
    pub bindings: std::collections::BTreeMap<crate::BindingId, blueprint_definition::ObjectKind>,
    /// Exact imports whose owning resource contract was verified as UI.
    pub public_ui_imports: std::collections::BTreeSet<crate::ImportId>,
}
impl LibraryBindingContext {
    pub fn validate(&self, definition: &crate::BlueprintDefinition) -> Result<(), String> {
        let declared = definition
            .bindings
            .iter()
            .filter(|binding| binding.kind == crate::BindingKind::LocalTarget)
            .map(|binding| binding.id)
            .collect::<std::collections::BTreeSet<_>>();
        if self.public_ui_imports.len() > crate::DefinitionLimits::default().declarations
            || self.public_ui_imports.iter().any(|id| {
                !definition.imports.iter().any(|import| {
                    import.id == *id
                        && definition.bindings.iter().any(|binding| {
                            binding.id == import.binding
                                && binding.kind == crate::BindingKind::Resource
                        })
                })
            })
        {
            return Err("公开属性 UI import 投影不属于当前定义".into());
        }
        if self.bindings.len() > crate::DefinitionLimits::default().declarations
            || self.bindings.keys().any(|id| !declared.contains(id))
        {
            return Err("对象绑定类别投影不属于当前定义".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceChoice {
    pub label: String,
    pub value: cell_semantics::SemanticValue,
}

/// Labels are presentation only. Keep the original eligible declaration order
/// and exact BindingId value independently of normalized, potentially repeated names.
fn library_context_choices(bindings: &[crate::BindingDeclaration]) -> Vec<ReferenceChoice> {
    const UNCONFIGURED: &str = "未配置对象绑定";
    let eligible = bindings
        .iter()
        .filter(|binding| binding.kind == crate::BindingKind::LocalTarget)
        .map(|binding| {
            (
                binding,
                binding
                    .name
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .collect::<Vec<_>>();
    let mut names = std::collections::BTreeSet::new();
    let ambiguous = eligible
        .iter()
        .any(|(_, name)| name == UNCONFIGURED || !names.insert(name.as_str()));
    let mut result = Vec::with_capacity(eligible.len() + 1);
    result.push(ReferenceChoice {
        label: UNCONFIGURED.into(),
        value: cell_semantics::SemanticValue::Null,
    });
    result.extend(
        eligible
            .into_iter()
            .enumerate()
            .map(|(index, (binding, name))| ReferenceChoice {
                label: if ambiguous {
                    format!("{}. {}", index + 1, name)
                } else {
                    name
                },
                value: crate::function_library::context_value(binding.id),
            }),
    );
    result
}
#[derive(Clone, Copy)]
struct ChoiceContext<'a> {
    document: cell_id::CellId,
    graph: crate::GraphTarget,
    current: Option<&'a crate::BlueprintWorkingDefinition>,
    current_graph: Option<&'a crate::BlueprintWorkingGraph>,
    definition: &'a crate::BlueprintDefinition,
    host_specs: &'a [blueprint::HostOperationSpec],
    library_bindings: Option<&'a LibraryBindingContext>,
}
impl<'a> From<&'a InspectorContext> for ChoiceContext<'a> {
    fn from(ctx: &'a InspectorContext) -> Self {
        Self {
            document: ctx.document,
            graph: ctx.graph,
            current: None,
            current_graph: None,
            definition: &ctx.definition,
            host_specs: &ctx.host_specs,
            library_bindings: ctx.library_bindings.as_ref(),
        }
    }
}
impl ChoiceContext<'_> {
    fn variables(&self) -> impl Iterator<Item = &crate::VariableDeclaration> {
        self.current
            .into_iter()
            .flat_map(|c| c.variables_iter())
            .chain(
                self.current
                    .is_none()
                    .then_some(&self.definition.variables)
                    .into_iter()
                    .flatten(),
            )
    }
    fn interfaces(&self) -> impl Iterator<Item = &crate::InterfaceDeclaration> {
        self.current
            .into_iter()
            .flat_map(|c| c.interfaces_iter())
            .chain(
                self.current
                    .is_none()
                    .then_some(&self.definition.interfaces)
                    .into_iter()
                    .flatten(),
            )
    }
    fn bindings(&self) -> impl Iterator<Item = &crate::BindingDeclaration> {
        self.current
            .into_iter()
            .flat_map(|c| c.bindings_iter())
            .chain(
                self.current
                    .is_none()
                    .then_some(&self.definition.bindings)
                    .into_iter()
                    .flatten(),
            )
    }
    fn handlers(&self) -> impl Iterator<Item = &crate::EventHandlerDeclaration> {
        self.current.into_iter().flat_map(|c| c.handlers()).chain(
            self.current
                .is_none()
                .then_some(&self.definition.handlers)
                .into_iter()
                .flatten(),
        )
    }
    fn events(&self) -> impl Iterator<Item = &crate::EventDeclaration> {
        self.current.into_iter().flat_map(|c| c.events()).chain(
            self.current
                .is_none()
                .then_some(&self.definition.events)
                .into_iter()
                .flatten(),
        )
    }
}
fn choice_context_valid(ctx: &ChoiceContext<'_>) -> bool {
    let crate::GraphTarget::Definition { definition, graph } = ctx.graph;
    ctx.definition.id == definition
        && match ctx.current {
            Some(_) => ctx.current_graph.is_some_and(|g| g.target() == ctx.graph),
            None => ctx.definition.graph(graph).is_some(),
        }
}
fn context_valid(ctx: &InspectorContext) -> bool {
    choice_context_valid(&ctx.into())
}
fn choice_port_ref(
    ctx: &ChoiceContext<'_>,
    group: &str,
    owner: impl std::fmt::Display,
    port: crate::PortId,
) -> cell_semantics::SemanticValue {
    cell_semantics::SemanticValue::Reference(Box::new(cell_semantics::SemanticRef::document_path(
        "blueprint.interface_port".parse().unwrap(),
        ctx.document,
        cell_semantics::SemanticPath::new(format!(
            "behavior/{}/{group}/{owner}/ports/{port}",
            ctx.definition.id
        ))
        .unwrap(),
    )))
}
fn contextualize_field(node: &BlueprintNode, field: &mut FieldSpec, ctx: &InspectorContext) {
    if matches!(
        field.field,
        Field::Symbol
            | Field::ReceiverEvent
            | Field::HostOperation
            | Field::ConversionType
            | Field::Comparison
    ) {
        field.editor = FieldEditorKind::Reference;
    }
    if field.field == Field::HostVersion {
        field.editor = FieldEditorKind::ReadOnly;
        return;
    }
    if field.editor == FieldEditorKind::Reference {
        if !context_valid(ctx) {
            field.editor = FieldEditorKind::ReadOnly;
        } else if let Some(value) = field_value(node, field.field, ctx)
            && let Some(choice) = choices(node, field.field, ctx)
                .iter()
                .find(|c| c.value == value)
        {
            field.value = choice.label.clone();
        }
    }
}

/// Contextual single-field read. Dynamic SDK values use their typed descriptor directly.
pub fn field_with_context(
    node: &BlueprintNode,
    requested: Field,
    ctx: &InspectorContext,
) -> Option<FieldSpec> {
    match requested {
        Field::LibraryInput(_) | Field::LibraryParameter(_) => {
            let (_, import, _, _) = library_context(node, ctx).ok()?;
            library_row(
                requested,
                library_field(node, requested, ctx).ok()?,
                import,
                ctx,
            )
            .ok()
        }
        Field::LibraryDiagnostic | Field::LibraryErrorMode | Field::LibraryContext => {
            // These rows depend on the callable schema, so they only participate in Structure.
            None
        }
        _ => {
            let mut row = field(node, requested)?;
            contextualize_field(node, &mut row, ctx);
            Some(row)
        }
    }
}

pub fn fields_with_context(node: &BlueprintNode, ctx: &InspectorContext) -> Vec<FieldSpec> {
    let mut result = fields(node);
    for field in &mut result {
        contextualize_field(node, field, ctx);
    }
    if matches!(node.property, crate::NodeProperty::LibraryCall(_)) {
        match library_fields(node, ctx) {
            Ok((diagnostic, fields)) => {
                if let Some(row) = result
                    .iter_mut()
                    .find(|row| row.field == Field::LibraryDiagnostic)
                {
                    row.value = diagnostic;
                }
                result.extend(fields);
            }
            Err(error) => {
                if let Some(row) = result
                    .iter_mut()
                    .find(|row| row.field == Field::LibraryDiagnostic)
                {
                    row.value = error;
                }
            }
        }
    }
    result
}

type LibraryContextParts<'a> = (
    &'a blueprint_definition::LibraryCallProperty,
    &'a blueprint_definition::LibraryImport,
    &'a crate::function_library_contract::CallableSpec,
    &'a crate::function_library_contract::ExactCallableRef,
);

fn library_context<'a>(
    node: &BlueprintNode,
    ctx: &'a InspectorContext,
) -> Result<LibraryContextParts<'a>, String> {
    library_choice_context(node, &ctx.into())
}
fn library_choice_context<'a>(
    node: &BlueprintNode,
    ctx: &ChoiceContext<'a>,
) -> Result<LibraryContextParts<'a>, String> {
    if !choice_context_valid(ctx) {
        return Err("函数库字段上下文已失效或属于另一份定义".into());
    }
    let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
    let author = ctx
        .definition
        .graph(graph)
        .and_then(|graph| graph.nodes.iter().find(|author| author.id == node.id))
        .ok_or_else(|| "函数库节点不属于当前图".to_owned())?;
    if node.template != crate::NodeTemplate::LibraryCall
        || author.template != node.template
        || author.property != node.property
        || author.dynamic_pins != node.dynamic_pins
        || author.pins.len() != node.pin_count()
        || author
            .pins
            .iter()
            .enumerate()
            .any(|(index, id)| node.pin_id(index) != Some(*id))
    {
        return Err("函数库节点投影已过期，请从当前作者状态刷新".into());
    }
    let crate::NodeProperty::LibraryCall(property) = &author.property else {
        return Err("当前节点不是函数库调用".into());
    };
    let (import, spec, reference) = ctx
        .definition
        .library_callable(property)
        .map_err(|error| error.to_string())?;
    reference.validate().map_err(|error| error.to_string())?;
    if reference.identity.library != import.library.identity()
        || reference.identity.contract_version != spec.version
    {
        return Err("保留的函数库合同与精确引用身份不一致".into());
    }
    Ok((property, import, spec, reference))
}

struct LibraryField<'a> {
    name: &'a str,
    value_type: crate::function_library_contract::ScalarType,
    constraints: &'a crate::function_library_contract::ScalarConstraints,
    value: Option<&'a blueprint_definition::AuthorValue>,
    is_override: bool,
}

fn library_field<'a>(
    node: &BlueprintNode,
    field: Field,
    ctx: &'a InspectorContext,
) -> Result<LibraryField<'a>, String> {
    use crate::function_library_contract::{CallablePortRole, derive_parameter_id, derive_port_id};
    let (property, import, spec, _) = library_context(node, ctx)?;
    match field {
        Field::LibraryInput(id) => {
            let input = spec
                .inputs
                .iter()
                .find(|input| {
                    derive_port_id(
                        import.library.namespace,
                        &spec.id,
                        CallablePortRole::Input,
                        &input.key,
                    )
                    .ok()
                        == Some(id)
                })
                .ok_or_else(|| "输入 PortId 属于另一个函数、方向或旧合同".to_owned())?;
            Ok(LibraryField {
                name: &input.name,
                value_type: input.value_type,
                constraints: &input.constraints,
                value: property.input_overrides.get(&id).or(input.default.as_ref()),
                is_override: property.input_overrides.contains_key(&id),
            })
        }
        Field::LibraryParameter(id) => {
            let parameter = spec
                .parameters
                .iter()
                .find(|parameter| {
                    derive_parameter_id(import.library.namespace, &spec.id, &parameter.key).ok()
                        == Some(id)
                })
                .ok_or_else(|| "属性 FieldId 属于另一个函数或旧合同".to_owned())?;
            Ok(LibraryField {
                name: &parameter.name,
                value_type: parameter.value_type,
                constraints: &parameter.constraints,
                value: property
                    .parameter_overrides
                    .get(&id)
                    .or(parameter.default.as_ref()),
                is_override: property.parameter_overrides.contains_key(&id),
            })
        }
        _ => Err("当前字段不是函数库输入或属性".into()),
    }
}

fn library_fields(
    node: &BlueprintNode,
    ctx: &InspectorContext,
) -> Result<(String, Vec<FieldSpec>), String> {
    use crate::function_library_contract::{
        CallablePortRole, ImplementationRef, derive_parameter_id, derive_port_id,
    };
    let (property, import, spec, reference) = library_context(node, ctx)?;
    let source = match &reference.implementation {
        ImplementationRef::Builtin {
            implementation_release,
            ..
        } => format!("内置发行 {implementation_release}"),
        ImplementationRef::Wasm { package_digest, .. } => format!("WASM 包 {package_digest}"),
    };
    let diagnostic = format!(
        "{} @ {}；{} @ {}；{:?} / {:?}；{}；契约 {}。运行可用性由编译核验。",
        import.library.id,
        import.library.version,
        spec.id,
        spec.version,
        spec.effect,
        spec.call_kind,
        source,
        reference.identity.contract_digest
    );
    let mut rows = Vec::with_capacity(spec.inputs.len() + spec.parameters.len());
    if crate::library_error_authoring::capture_business_eligible(spec, reference) {
        rows.push(FieldSpec {
            field: Field::LibraryErrorMode,
            key: Field::LibraryErrorMode.key(),
            label: "业务错误".into(),
            editor: FieldEditorKind::Choice,
            value: crate::library_error_authoring::error_mode_name(property.error_mode).into(),
        });
    }
    if spec.host_context.is_some() {
        let public = spec.host_context
            == Some(crate::function_library_contract::HostContextSpec::UiPublicPropertyNumber);
        let label = property
            .context_target
            .and_then(|target| match target {
                blueprint_definition::LibraryContextTarget::Binding { binding } => ctx
                    .definition
                    .bindings
                    .iter()
                    .find(|candidate| candidate.id == binding)
                    .map(|candidate| candidate.name.clone()),
                blueprint_definition::LibraryContextTarget::PublicInterface { import } => ctx
                    .definition
                    .imports
                    .iter()
                    .find(|candidate| candidate.id == import)
                    .map(|candidate| candidate.name.clone()),
            })
            .unwrap_or_else(|| {
                if public {
                    "未配置公开属性".into()
                } else {
                    "未配置对象绑定".into()
                }
            });
        rows.push(FieldSpec {
            field: Field::LibraryContext,
            key: Field::LibraryContext.key(),
            label: if public {
                "公开 Number 属性".into()
            } else {
                "对象绑定".into()
            },
            editor: FieldEditorKind::Reference,
            value: label,
        });
    }
    let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
    let connected_inputs = ctx
        .definition
        .graph(graph)
        .unwrap()
        .connections
        .iter()
        .filter(|connection| connection.to_node == node.id)
        .map(|connection| connection.to_pin)
        .collect::<std::collections::BTreeSet<_>>();
    for input in &spec.inputs {
        let id = derive_port_id(
            import.library.namespace,
            &spec.id,
            CallablePortRole::Input,
            &input.key,
        )
        .map_err(|error| error.to_string())?;
        let field = Field::LibraryInput(id);
        let mut row = library_row(
            field,
            LibraryField {
                name: &input.name,
                value_type: input.value_type,
                constraints: &input.constraints,
                value: property.input_overrides.get(&id).or(input.default.as_ref()),
                is_override: property.input_overrides.contains_key(&id),
            },
            import,
            ctx,
        )?;
        if node
            .pins()
            .iter()
            .position(|pin| pin.port == Some(id))
            .and_then(|index| node.pin_id(index))
            .is_some_and(|pin| connected_inputs.contains(&pin))
        {
            // The override remains editable as the value used after disconnect.
            // Connections retain priority; no runtime value is copied into it.
            row.label = format!("{}（已连线）", row.label).into();
        }
        rows.push(row);
    }
    for parameter in &spec.parameters {
        let id = derive_parameter_id(import.library.namespace, &spec.id, &parameter.key)
            .map_err(|error| error.to_string())?;
        let field = Field::LibraryParameter(id);
        rows.push(library_row(
            field,
            LibraryField {
                name: &parameter.name,
                value_type: parameter.value_type,
                constraints: &parameter.constraints,
                value: property
                    .parameter_overrides
                    .get(&id)
                    .or(parameter.default.as_ref()),
                is_override: property.parameter_overrides.contains_key(&id),
            },
            import,
            ctx,
        )?);
    }
    Ok((diagnostic, rows))
}

fn validate_library_field(
    descriptor: &LibraryField<'_>,
    import: &blueprint_definition::LibraryImport,
    ctx: &InspectorContext,
) -> Result<(), String> {
    use crate::function_library_contract::*;
    if let Some(value) = descriptor.value {
        if descriptor.is_override {
            ctx.definition
                .validate_library_call_value(
                    import.id,
                    descriptor.value_type,
                    descriptor.constraints,
                    value,
                )
                .map_err(|e| e.to_string())?;
        } else {
            validate_library_author_field(
                value,
                library_field_pin_type(descriptor.value_type).map_err(|e| e.to_string())?,
                descriptor.value_type,
                descriptor.constraints,
                blueprint_definition::AuthorTypeContext::Library(&import.library.types),
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
fn library_row(
    field: Field,
    descriptor: LibraryField<'_>,
    import: &blueprint_definition::LibraryImport,
    ctx: &InspectorContext,
) -> Result<FieldSpec, String> {
    use crate::function_library_contract::ScalarType;
    use blueprint_definition::AuthorValue;
    validate_library_field(&descriptor, import, ctx)?;
    let editor = match descriptor.value_type {
        ScalarType::Boolean if descriptor.value.is_some() => FieldEditorKind::Boolean,
        ScalarType::Boolean => FieldEditorKind::Text,
        ScalarType::Integer => FieldEditorKind::Integer,
        ScalarType::Number | ScalarType::Number32 => FieldEditorKind::Decimal,
        ScalarType::String => FieldEditorKind::Text,
        ScalarType::Bytes => FieldEditorKind::ReadOnly,
        ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector => {
            FieldEditorKind::AuthorValue
        }
    };
    let value = match descriptor.value {
        Some(AuthorValue::Boolean(v)) => v.to_string(),
        Some(AuthorValue::Integer(v)) => v.to_string(),
        Some(AuthorValue::Number(v)) if descriptor.value_type == ScalarType::Number32 => {
            (*v as f32).to_string()
        }
        Some(AuthorValue::Number(v)) => v.to_string(),
        Some(AuthorValue::String(v)) => v.clone(),
        Some(AuthorValue::Array { items, .. }) => format!("列表 · {} 项", items.len()),
        Some(AuthorValue::Struct { fields, .. }) => format!("记录 · {} 个字段", fields.len()),
        Some(AuthorValue::Enum { .. }) => "枚举值".into(),
        Some(AuthorValue::Color(_)) => "颜色 · RGBA".into(),
        Some(AuthorValue::Vector(_)) => "向量 · XYZ".into(),
        None if descriptor.value_type == ScalarType::Bytes => "仅连线输入".into(),
        None if editor == FieldEditorKind::AuthorValue => "未设置".into(),
        None => String::new(),
        Some(_) => return Err("函数库字段类型不匹配".into()),
    };
    Ok(FieldSpec {
        field,
        key: field.key(),
        label: library_field_label(descriptor.name, descriptor.constraints).into(),
        editor,
        value,
    })
}

/// Owned, bounded display candidate; it carries author addresses, never a Run Source.
pub struct LibraryAuthorField {
    pub ty: crate::PinType,
    pub value: Option<blueprint_definition::AuthorValue>,
}
pub fn library_author_field_with_context(
    node: &BlueprintNode,
    field: Field,
    ctx: &InspectorContext,
) -> Result<LibraryAuthorField, String> {
    use crate::function_library_contract::*;
    use blueprint_definition::{AuthorValue, PinType};
    let (_, import, _, _) = library_context(node, ctx)?;
    let descriptor = library_field(node, field, ctx)?;
    if descriptor.value_type == ScalarType::Bytes {
        return Err("字节值只能由运行时连线提供".into());
    }
    validate_library_field(&descriptor, import, ctx)?;
    let ty = blueprint_definition::library_field_pin_type(import.id, descriptor.value_type);
    let value = descriptor
        .value
        .map(|value| -> Result<AuthorValue, String> {
            let mut value = value.clone(); // Whole borrowed shape/cost admitted above.
            if descriptor.is_override {
                ctx.definition
                    .normalize_library_call_value(
                        import.id,
                        descriptor.value_type,
                        descriptor.constraints,
                        &mut value,
                    )
                    .map_err(|e| e.to_string())?;
            } else {
                normalize_library_author_field(
                    &mut value,
                    library_field_pin_type(descriptor.value_type).map_err(|e| e.to_string())?,
                    descriptor.value_type,
                    descriptor.constraints,
                    blueprint_definition::AuthorTypeContext::Library(&import.library.types),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
                fn qualify(value: &mut AuthorValue, import: crate::LibraryImportId) {
                    match value {
                        AuthorValue::Array { ty, items } => {
                            if let PinType::NamedType(type_id) = *ty {
                                *ty = PinType::LibraryType { import, type_id };
                            }
                            for value in items {
                                qualify(value, import);
                            }
                        }
                        AuthorValue::Struct { ty, fields } => {
                            if let PinType::NamedType(type_id) = *ty {
                                *ty = PinType::LibraryType { import, type_id };
                            }
                            for value in fields.values_mut() {
                                qualify(value, import);
                            }
                        }
                        AuthorValue::Enum { ty, .. } => {
                            if let PinType::NamedType(type_id) = *ty {
                                *ty = PinType::LibraryType { import, type_id };
                            }
                        }
                        _ => {}
                    }
                }
                qualify(&mut value, import.id);
            }
            Ok(value)
        })
        .transpose()?;
    Ok(LibraryAuthorField { ty, value })
}
pub fn author_field_edit_with_context(
    node: &BlueprintNode,
    field: Field,
    value: &blueprint_definition::AuthorValue,
    ctx: &InspectorContext,
) -> Result<(BlueprintEditKind, blueprint_definition::AuthorValue), String> {
    let (_, import, _, _) = library_context(node, ctx)?;
    let descriptor = library_field(node, field, ctx)?;
    ctx.definition
        .validate_library_call_value(
            import.id,
            descriptor.value_type,
            descriptor.constraints,
            value,
        )
        .map_err(|e| e.to_string())?;
    let mut value = value.clone();
    ctx.definition
        .normalize_library_call_value(
            import.id,
            descriptor.value_type,
            descriptor.constraints,
            &mut value,
        )
        .map_err(|e| e.to_string())?;
    let edit = library_edit(
        node,
        field,
        crate::function_library::library_author_semantic(&value),
        ctx,
    )?;
    Ok((edit, value))
}

#[cfg(test)]
mod bytes_field_tests {
    use super::*;
    use crate::function_library_contract::{ScalarConstraints, ScalarType};
    fn row_context() -> (blueprint_definition::LibraryImport, InspectorContext) {
        let mut ids = cell_id::SequenceIdGenerator::new(84_500_000);
        let asset: db::AssetId = ids.generate();
        let body = crate::behavior::deterministic_initial_behavior::<
            cell_project::ProjectDomainAssetReference,
            crate::NoLocalTarget,
        >(asset.into_raw());
        let graph = crate::GraphTarget::Definition {
            definition: body.definition.id,
            graph: body.definition.graphs[0].id,
        };
        let library = serde_json::from_str(include_str!(
            "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
        ))
        .unwrap();
        let import = blueprint_definition::LibraryImport {
            reference_owner: None,
            id: ids.generate(),
            library,
            callables: vec![],
            package_source: None,
        };
        (
            import,
            InspectorContext {
                document: asset.into_raw(),
                graph,
                definition: std::sync::Arc::new(body.definition),
                host_specs: vec![],
                library_bindings: None,
            },
        )
    }
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    #[test]
    fn bytes_input_row_is_read_only_and_cannot_accept_a_persistent_scalar_default() {
        let field = Field::LibraryInput(SystemIdGenerator.generate());
        let constraints = ScalarConstraints::Bytes { max_bytes: 1024 };
        let (import, context) = row_context();
        let row = library_row(
            field,
            LibraryField {
                name: "输入数据",
                value_type: ScalarType::Bytes,
                constraints: &constraints,
                value: None,
                is_override: false,
            },
            &import,
            &context,
        )
        .unwrap();
        assert_eq!(row.editor, FieldEditorKind::ReadOnly);
        assert_eq!(row.value, "仅连线输入");
        assert!(row.label.contains("1024"));
        assert!(
            library_row(
                field,
                LibraryField {
                    name: "输入数据",
                    value_type: ScalarType::Bytes,
                    constraints: &constraints,
                    value: Some(&blueprint_definition::AuthorValue::String(
                        "forged bytes".into()
                    )),
                    is_override: false,
                },
                &import,
                &context,
            )
            .is_err()
        );
    }
}

fn library_field_label(
    name: &str,
    constraints: &crate::function_library_contract::ScalarConstraints,
) -> String {
    use crate::function_library_contract::ScalarConstraints;
    let bounds = match constraints {
        ScalarConstraints::None => Vec::new(),
        ScalarConstraints::Integer { min, max } => min
            .map(|value| format!("≥ {value}"))
            .into_iter()
            .chain(max.map(|value| format!("≤ {value}")))
            .collect(),
        ScalarConstraints::Number { min, max } => min
            .map(|value| format!("≥ {value}"))
            .into_iter()
            .chain(max.map(|value| format!("≤ {value}")))
            .collect(),
        ScalarConstraints::String { max_bytes } => vec![format!("UTF-8 ≤ {max_bytes} 字节")],
        ScalarConstraints::Bytes { max_bytes } => vec![format!("≤ {max_bytes} 字节")],
    };
    if bounds.is_empty() {
        name.into()
    } else {
        format!("{name}（{}）", bounds.join("，"))
    }
}

/// Shared GUI/headless author-intent conversion; it only validates a candidate
/// node property. Actual publication still uses the owning Project Command.
pub fn parse_field_with_context(
    node: &BlueprintNode,
    field: Field,
    text: &str,
    ctx: &InspectorContext,
) -> Result<BlueprintEditKind, String> {
    use crate::function_library_contract::ScalarType;
    use cell_semantics::SemanticValue as V;
    if !matches!(field, Field::LibraryInput(_) | Field::LibraryParameter(_)) {
        return parse_field(node, field, text);
    }
    let descriptor = library_field(node, field, ctx)?;
    let value = match descriptor.value_type {
        ScalarType::Boolean => match text.trim() {
            "true" => V::Bool(true),
            "false" => V::Bool(false),
            _ => return Err("布尔输入只接受 true 或 false；空值使用恢复默认操作".into()),
        },
        ScalarType::Integer => V::Integer(
            text.trim()
                .parse::<i64>()
                .map_err(|_| "请输入完整范围内的 64 位整数".to_owned())?,
        ),
        ScalarType::Number | ScalarType::Number32 => V::Number(
            text.trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| "请输入有限数值".to_owned())?,
        ),
        ScalarType::String => V::Text(text.into()),
        ScalarType::Bytes | ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector => {
            return Err("复合值请打开结构化值编辑器；字节值仅接受运行时连线".into());
        }
    };
    library_edit(node, field, value, ctx)
}

/// Null removes the selected override, preserving absence when the contract has
/// no default. It does not synthesize false, zero or an empty string.
pub fn reset_field_with_context(
    node: &BlueprintNode,
    field: Field,
    ctx: &InspectorContext,
) -> Result<BlueprintEditKind, String> {
    if field == Field::LibraryContext {
        return parse_typed_field(node, field, &cell_semantics::SemanticValue::Null, ctx);
    }
    library_field(node, field, ctx)?;
    library_edit(node, field, cell_semantics::SemanticValue::Null, ctx)
}

fn library_edit(
    node: &BlueprintNode,
    field: Field,
    value: cell_semantics::SemanticValue,
    ctx: &InspectorContext,
) -> Result<BlueprintEditKind, String> {
    let (name, id) = match field {
        Field::LibraryInput(id) => ("blueprint.library_input", id.to_string()),
        Field::LibraryParameter(id) => ("blueprint.library_parameter", id.to_string()),
        _ => return Err("当前字段不可作为函数库输入或属性编辑".into()),
    };
    let value = crate::function_library::override_value(id, value);
    let (call, _, _, _) = library_context(node, ctx)?;
    // The whole owner is already validated. This reducer checks only this field;
    // do not copy unrelated compound overrides into a throwaway preview.
    let mut candidate =
        crate::NodeProperty::LibraryCall(blueprint_definition::LibraryCallProperty {
            context_target: call.context_target,
            import: call.import,
            function_id: call.function_id.clone(),
            error_mode: call.error_mode,
            input_overrides: Default::default(),
            parameter_overrides: Default::default(),
        });
    crate::function_library::apply_override(&ctx.definition, &mut candidate, name, &value)
        .map_err(|error| error.to_string())?;
    Ok(BlueprintEditKind::SetProperty {
        node: node.id,
        name: name.into(),
        value,
    })
}

pub fn choices(node: &BlueprintNode, field: Field, ctx: &InspectorContext) -> Vec<ReferenceChoice> {
    choice_values(node, field, &ctx.into())
}
/// The owning author reducer borrows the same eligible choices as Inspector.
/// This grants no source/command permission and never clones a Definition.
pub(crate) fn signature_choices(
    node: &BlueprintNode,
    field: Field,
    document: cell_id::CellId,
    graph: crate::GraphTarget,
    definition: &crate::BlueprintDefinition,
    host_specs: &[blueprint::HostOperationSpec],
) -> Vec<ReferenceChoice> {
    choice_values(
        node,
        field,
        &ChoiceContext {
            document,
            graph,
            definition,
            host_specs,
            library_bindings: None,
            current: None,
            current_graph: None,
        },
    )
}
pub(crate) fn current_signature_choices(
    node: &BlueprintNode,
    field: Field,
    definition: &crate::BlueprintDefinition,
    host_specs: &[blueprint::HostOperationSpec],
    lease: &crate::BlueprintWorkingDefinition,
    graph: &crate::BlueprintWorkingGraph,
) -> Vec<ReferenceChoice> {
    choice_values(
        node,
        field,
        &ChoiceContext {
            document: lease.asset().into_raw(),
            graph: graph.target(),
            definition,
            host_specs,
            library_bindings: None,
            current: Some(lease),
            current_graph: Some(graph),
        },
    )
}

#[derive(Clone, Copy)]
pub(crate) enum SymbolChoiceFamily {
    Import,
    Parameter,
    Scoped(ScopedSymbolKind),
}

#[derive(Clone, Copy)]
pub(crate) enum ScopedSymbolKind {
    Local,
    Variable,
    Binding,
    Event,
    Export,
}

pub(crate) fn symbol_choice_family(property: &crate::NodeProperty) -> Option<SymbolChoiceFamily> {
    use crate::NodeProperty;
    Some(match property {
        NodeProperty::PublicInterface(_) => SymbolChoiceFamily::Import,
        NodeProperty::Parameter(_) => SymbolChoiceFamily::Parameter,
        NodeProperty::Local(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Local),
        NodeProperty::Variable(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Variable),
        NodeProperty::Binding(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Binding),
        NodeProperty::Event(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Event),
        NodeProperty::Export(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Export),
        _ => return None,
    })
}

impl ScopedSymbolKind {
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Local => ("blueprint.local", "locals"),
            Self::Variable => ("blueprint.variable", "variables"),
            Self::Binding => ("blueprint.binding", "bindings"),
            Self::Event => ("blueprint.event", "events"),
            Self::Export => ("blueprint.interface", "interfaces"),
        }
    }

    fn with_path<T>(
        self,
        target: crate::GraphTarget,
        id: &dyn std::fmt::Display,
        use_path: impl FnOnce(std::fmt::Arguments<'_>) -> T,
    ) -> T {
        let crate::GraphTarget::Definition { definition, graph } = target;
        let (_, group) = self.names();
        if matches!(self, Self::Local) {
            use_path(format_args!(
                "behavior/{definition}/graphs/{graph}/{group}/{id}"
            ))
        } else {
            use_path(format_args!("behavior/{definition}/{group}/{id}"))
        }
    }
}

fn scoped_symbols(
    kind: ScopedSymbolKind,
    template: crate::NodeTemplate,
    ctx: &ChoiceContext<'_>,
    mut accept: impl FnMut(&str, &dyn std::fmt::Display) -> bool,
) -> bool {
    use crate::NodeTemplate as T;
    let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
    match kind {
        ScopedSymbolKind::Local => ctx
            .current_graph
            .into_iter()
            .flat_map(|g| g.locals_iter())
            .chain(
                ctx.current
                    .is_none()
                    .then(|| ctx.definition.graphs.iter().find(|g| g.id == graph))
                    .flatten()
                    .into_iter()
                    .flat_map(|g| g.locals.iter()),
            )
            .any(|row| accept(&row.name, &row.id)),
        ScopedSymbolKind::Variable => ctx.variables().any(|row| accept(&row.name, &row.id)),
        ScopedSymbolKind::Binding => ctx.bindings().any(|row| accept(&row.name, &row.id)),
        ScopedSymbolKind::Event => ctx.events().any(|row| accept(&row.name, &row.id)),
        ScopedSymbolKind::Export => ctx
            .interfaces()
            .filter(|row| match template {
                T::CallFunction => matches!(
                    row.kind,
                    crate::InterfaceKind::Function | crate::InterfaceKind::Command
                ),
                T::CallTask => row.kind == crate::InterfaceKind::Task,
                T::Return => row.graph == Some(graph),
                _ => false,
            })
            .any(|row| accept(&row.name, &row.id)),
    }
}

/// Author confirmation walks the same eligible declarations as Inspector.
/// Compare the canonical full identity directly against the supplied bytes.
pub(crate) fn current_scoped_symbol_matches(
    kind: ScopedSymbolKind,
    template: crate::NodeTemplate,
    definition: &crate::BlueprintDefinition,
    lease: &crate::BlueprintWorkingDefinition,
    graph: &crate::BlueprintWorkingGraph,
    value: &cell_semantics::SemanticValue,
) -> bool {
    use cell_semantics::{SemanticIdentity, SemanticValue};
    use std::fmt;

    struct ExactPath<'a>(&'a str);
    impl fmt::Write for ExactPath<'_> {
        fn write_str(&mut self, expected: &str) -> fmt::Result {
            self.0 = self.0.strip_prefix(expected).ok_or(fmt::Error)?;
            Ok(())
        }
    }

    let ctx = ChoiceContext {
        document: lease.asset().into_raw(),
        graph: graph.target(),
        definition,
        host_specs: &[],
        library_bindings: None,
        current: Some(lease),
        current_graph: Some(graph),
    };
    if !choice_context_valid(&ctx) {
        return false;
    }
    let reference = match value {
        SemanticValue::Null => return true,
        SemanticValue::Reference(reference) => reference,
        _ => return false,
    };
    let SemanticIdentity::DocumentPath { document, path } = &reference.identity else {
        return false;
    };
    if *document != ctx.document || reference.kind.as_str() != kind.names().0 {
        return false;
    }
    scoped_symbols(kind, template, &ctx, |_, id| {
        let mut compare = ExactPath(path.as_str());
        kind.with_path(ctx.graph, id, |args| fmt::write(&mut compare, args))
            .is_ok()
            && compare.0.is_empty()
    })
}

fn choice_values(
    node: &BlueprintNode,
    field: Field,
    ctx: &ChoiceContext<'_>,
) -> Vec<ReferenceChoice> {
    use crate::{NodeProperty as P, NodeTemplate as T};
    use cell_semantics::SemanticValue as V;
    if !choice_context_valid(ctx) {
        return Vec::new();
    }
    let d = &ctx.definition;
    let member = |group: &str, id: &dyn std::fmt::Display| {
        V::Reference(Box::new(crate::behavior::member_ref(
            ctx.document,
            d.id,
            group,
            id,
        )))
    };
    let mut result = Vec::new();
    if matches!(
        field,
        Field::Symbol | Field::ReceiverEvent | Field::HostOperation
    ) {
        result.push(ReferenceChoice {
            label: "未绑定".into(),
            value: V::Null,
        });
    }
    match field {
        Field::LibraryContext => {
            if library_choice_context(node, ctx)
                .is_ok_and(|(_, _, spec, _)| spec.host_context.is_some())
            {
                let (_, _, spec, _) =
                    library_choice_context(node, ctx).expect("validated library context");
                let context = spec.host_context.expect("context callable");
                let Some(expected) = context.bound_object_kind() else {
                    result.push(ReferenceChoice {
                        label: "未配置公开属性".into(),
                        value: V::Null,
                    });
                    for (index, import) in d.imports.iter().enumerate() {
                        if !ctx
                            .library_bindings
                            .as_ref()
                            .is_some_and(|source| source.public_ui_imports.contains(&import.id))
                        {
                            continue;
                        }
                        let mut candidate = match &node.property {
                            P::LibraryCall(call) => call.clone(),
                            _ => continue,
                        };
                        candidate.context_target = Some(
                            blueprint_definition::LibraryContextTarget::PublicInterface {
                                import: import.id,
                            },
                        );
                        if d.validate_library_context_target(&candidate).is_ok() {
                            result.push(ReferenceChoice {
                                label: format!("{}. {}", index + 1, import.name),
                                value: crate::function_library::public_context_value(import.id),
                            });
                        }
                    }
                    return result;
                };
                let supported = expected != blueprint_definition::ObjectKind::Animator
                    || ctx.library_bindings.as_ref().is_some_and(|source| {
                        source.host_kind == blueprint_definition::LibraryHostKind::Scene
                    });
                let eligible = ctx
                    .bindings()
                    .filter(|binding| {
                        binding.kind == crate::BindingKind::LocalTarget
                            && supported
                            && ctx.library_bindings.as_ref().map_or(
                                expected == blueprint_definition::ObjectKind::UiWidget,
                                |source| source.bindings.get(&binding.id) == Some(&expected),
                            )
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                result.extend(library_context_choices(&eligible));
            }
        }
        Field::LibraryErrorMode => {
            if library_choice_context(node, ctx).is_ok_and(|(_, _, spec, reference)| {
                crate::library_error_authoring::capture_business_eligible(spec, reference)
            }) {
                result.extend([
                    ReferenceChoice {
                        label: "传播错误（默认）".into(),
                        value: V::Text("propagate".into()),
                    },
                    ReferenceChoice {
                        label: "捕获业务错误".into(),
                        value: V::Text("capture_business".into()),
                    },
                ]);
            }
        }
        Field::ReceiverEvent => {
            if let P::PublicInterface(ref p) = node.property
                && let Some(import) = d.imports.iter().find(|i| Some(i.id) == p.import)
            {
                result.extend(
                    ctx.events()
                        .filter(|e| {
                            e.parameters.len() == import.signature.inputs.len()
                                && e.parameters
                                    .iter()
                                    .zip(&import.signature.inputs)
                                    .all(|(a, b)| a.name == b.name && a.data_type == b.data_type)
                        })
                        .map(|e| ReferenceChoice {
                            label: e.name.clone(),
                            value: member("events", &e.id),
                        }),
                );
            }
        }
        Field::CollectionType
        | Field::CollectionField
        | Field::CollectionVariant
        | Field::CollectionBody => {
            result.push(ReferenceChoice {
                label: "未选择".into(),
                value: V::Null,
            });
            let P::Collection(p) = &node.property else {
                return result;
            };
            if field == Field::CollectionType {
                let accepts = |body: &crate::TypeDeclarationKind| match node.template {
                    T::ArrayMake | T::ArrayGet | T::ArraySet | T::ForEach => {
                        matches!(body, crate::TypeDeclarationKind::Array { .. })
                    }
                    T::StructMake | T::StructGet | T::StructSet => {
                        matches!(body, crate::TypeDeclarationKind::Struct { .. })
                    }
                    _ => matches!(body, crate::TypeDeclarationKind::Enum { .. }),
                };
                result.extend(d.types.iter().filter(|t| accepts(&t.body)).map(|t| {
                    ReferenceChoice {
                        label: t.name.clone(),
                        value: crate::public_interface::pin_type_semantic(
                            crate::PinType::NamedType(t.id),
                        ),
                    }
                }));
                for import in &d.library_imports {
                    result.extend(
                        import
                            .library
                            .types
                            .iter()
                            .filter(|t| accepts(&t.body))
                            .map(|t| ReferenceChoice {
                                label: format!("{} / {}", import.library.name, t.name),
                                value: crate::public_interface::pin_type_semantic(
                                    crate::PinType::LibraryType {
                                        import: import.id,
                                        type_id: t.id,
                                    },
                                ),
                            }),
                    );
                }
                for import in &d.imports {
                    result.extend(
                        import
                            .signature
                            .required_types
                            .iter()
                            .filter(|t| accepts(&t.body))
                            .map(|t| ReferenceChoice {
                                label: format!("{} / {}", import.name, t.name),
                                value: crate::public_interface::pin_type_semantic(
                                    crate::PinType::ImportedType {
                                        import: import.id,
                                        type_id: t.id,
                                    },
                                ),
                            }),
                    );
                    for library in &import.signature.required_library_types {
                        result.extend(
                            library
                                .library
                                .types
                                .iter()
                                .filter(|t| accepts(&t.body))
                                .map(|t| ReferenceChoice {
                                    label: format!(
                                        "{} / {} / {}",
                                        import.name, library.library.name, t.name
                                    ),
                                    value: crate::public_interface::pin_type_semantic(
                                        crate::PinType::ImportedLibraryType {
                                            import: import.id,
                                            library: library.id,
                                            type_id: t.id,
                                        },
                                    ),
                                }),
                        );
                    }
                }
            } else if field == Field::CollectionBody {
                if let Some(ty) = p.ty
                    && let Ok(crate::TypeDeclaration {
                        body: crate::TypeDeclarationKind::Array { element, .. },
                        ..
                    }) = d.type_declaration(ty)
                {
                    let element = blueprint_definition::qualify_child(*element, ty);
                    result.extend(
                        ctx.interfaces()
                            .filter(|e| {
                                matches!(
                                    e.kind,
                                    crate::InterfaceKind::Function | crate::InterfaceKind::Task
                                ) && e.inputs.len() == 2
                                    && e.outputs.is_empty()
                                    && e.inputs[0].name == "item"
                                    && e.inputs[0].data_type == element
                                    && e.inputs[1].name == "index"
                                    && e.inputs[1].data_type == crate::PinType::Integer
                            })
                            .map(|e| ReferenceChoice {
                                label: e.name.clone(),
                                value: member("interfaces", &e.id),
                            }),
                    );
                }
            } else if let Some(ty) = p.ty
                && let Ok(declaration) = d.type_declaration(ty)
            {
                match (&declaration.body, field) {
                    (crate::TypeDeclarationKind::Struct { fields }, Field::CollectionField) => {
                        result.extend(fields.iter().map(|f| {
                            ReferenceChoice {
                                label: f.name.clone(),
                                value: V::Reference(Box::new(
                                    crate::type_authoring::resolved_member_ref(
                                        ctx.document,
                                        d,
                                        ty,
                                        "fields",
                                        f.id,
                                    )
                                    .expect("validated selected declaration"),
                                )),
                            }
                        }))
                    }
                    (crate::TypeDeclarationKind::Enum { variants }, Field::CollectionVariant) => {
                        result.extend(variants.iter().map(|v| {
                            ReferenceChoice {
                                label: v.name.clone(),
                                value: V::Reference(Box::new(
                                    crate::type_authoring::resolved_member_ref(
                                        ctx.document,
                                        d,
                                        ty,
                                        "variants",
                                        v.id,
                                    )
                                    .expect("validated selected declaration"),
                                )),
                            }
                        }))
                    }
                    _ => {}
                }
            }
        }
        Field::Symbol => match symbol_choice_family(&node.property) {
            Some(SymbolChoiceFamily::Import) => result.extend(
                d.imports
                    .iter()
                    .filter(|i| match node.template {
                        T::PublicCall => matches!(
                            i.signature.kind,
                            crate::InterfaceKind::Command
                                | crate::InterfaceKind::Function
                                | crate::InterfaceKind::Task
                        ),
                        T::GetPublicProperty => i.signature.kind == crate::InterfaceKind::Property,
                        T::SetPublicProperty => {
                            i.signature.kind == crate::InterfaceKind::Property
                                && i.signature.inputs.len() == 1
                        }
                        T::SubscribePublicSignal => i.signature.kind == crate::InterfaceKind::Event,
                        _ => false,
                    })
                    .map(|i| ReferenceChoice {
                        label: i.name.clone(),
                        value: member("imports", &i.id),
                    }),
            ),
            Some(SymbolChoiceFamily::Scoped(kind)) => {
                scoped_symbols(kind, node.template, ctx, |label, id| {
                    let path = kind.with_path(ctx.graph, id, |args| args.to_string());
                    result.push(ReferenceChoice {
                        label: label.to_owned(),
                        value: V::Reference(Box::new(cell_semantics::SemanticRef::document_path(
                            kind.names().0.parse().expect("typed Symbol kind"),
                            ctx.document,
                            cell_semantics::SemanticPath::new(path).expect("typed Symbol path"),
                        ))),
                    });
                    false
                });
            }
            Some(SymbolChoiceFamily::Parameter) => {
                let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
                for h in ctx.handlers().filter(|h| h.graph == graph) {
                    if let Some(event) = ctx.events().find(|e| e.id == h.event) {
                        for p in &event.parameters {
                            result.push(ReferenceChoice {
                                label: format!("{} / {}", event.name, p.name),
                                value: choice_port_ref(ctx, "events", event.id, p.id),
                            });
                        }
                    }
                }
                for export in ctx.interfaces().filter(|e| e.graph == Some(graph)) {
                    for p in &export.inputs {
                        result.push(ReferenceChoice {
                            label: format!("{} / {}", export.name, p.name),
                            value: choice_port_ref(ctx, "interfaces", export.id, p.id),
                        });
                    }
                }
            }
            None => {}
        },
        Field::HostOperation => result.extend(
            ctx.host_specs
                .iter()
                .filter(|s| match node.template {
                    T::HostQuery => s.kind == crate::HostOperationKind::Query,
                    T::HostCommand => s.kind == crate::HostOperationKind::Command,
                    T::HostTask => s.kind == crate::HostOperationKind::Task,
                    _ => false,
                })
                .map(|s| ReferenceChoice {
                    label: format!("{} v{}", s.operation.identifier(), s.version),
                    value: V::Object(std::collections::BTreeMap::from([
                        (
                            "blueprint.host_operation".parse().unwrap(),
                            V::Text(s.operation.identifier().into()),
                        ),
                        (
                            "blueprint.host_version".parse().unwrap(),
                            V::Integer(s.version as i64),
                        ),
                    ])),
                }),
        ),
        Field::HostVersion => {}
        Field::ConversionType => result.extend(
            [
                crate::PinType::Boolean,
                crate::PinType::Integer,
                crate::PinType::Number,
                crate::PinType::String,
                crate::PinType::Text,
                crate::PinType::Name,
                crate::PinType::Color,
                crate::PinType::Vector,
                crate::PinType::Object,
                crate::PinType::Any,
            ]
            .into_iter()
            .map(|ty| ReferenceChoice {
                label: ty.label().into(),
                value: V::Text(crate::behavior::data_type_name(ty).into()),
            }),
        ),
        Field::Comparison => result.extend(
            [
                ("equal", "相等"),
                ("not_equal", "不等"),
                ("less", "小于"),
                ("less_equal", "小于等于"),
                ("greater", "大于"),
                ("greater_equal", "大于等于"),
            ]
            .into_iter()
            .map(|(v, label)| ReferenceChoice {
                label: label.into(),
                value: V::Text(v.into()),
            }),
        ),
        _ => {}
    }
    result
}
pub fn field_value(
    node: &BlueprintNode,
    field: Field,
    ctx: &InspectorContext,
) -> Option<cell_semantics::SemanticValue> {
    use crate::NodeProperty as P;
    use cell_semantics::SemanticValue as V;
    if !context_valid(ctx) {
        return None;
    }
    match field {
        Field::LibraryContext => library_context(node, ctx).ok().map(|(call, _, _, _)| {
            call.context_target
                .map(|target| match target {
                    blueprint_definition::LibraryContextTarget::Binding { binding } => {
                        crate::function_library::context_value(binding)
                    }
                    blueprint_definition::LibraryContextTarget::PublicInterface { import } => {
                        crate::function_library::public_context_value(import)
                    }
                })
                .unwrap_or(V::Null)
        }),
        Field::LibraryErrorMode => library_context(node, ctx).ok().map(|(call, _, _, _)| {
            V::Text(crate::library_error_authoring::error_mode_name(call.error_mode).into())
        }),
        Field::Symbol => {
            if let P::Local(local) = node.property {
                return Some(
                    local
                        .map(|id| {
                            let crate::GraphTarget::Definition { definition, graph } = ctx.graph;
                            V::Reference(Box::new(crate::local_authoring::local_ref(
                                ctx.document,
                                definition,
                                graph,
                                id,
                            )))
                        })
                        .unwrap_or(V::Null),
                );
            }
            let group_id:Option<(&str,String)>=match &node.property{P::PublicInterface(p) if p.import.is_some()=>Some(("imports",p.import.unwrap().to_string())),P::Variable(Some(id))=>Some(("variables",id.to_string())),P::Event(Some(id))=>Some(("events",id.to_string())),P::Binding(Some(id))=>Some(("bindings",id.to_string())),P::Export(Some(id))=>Some(("interfaces",id.to_string())),P::Parameter(Some(id))=>return choices(node,field,ctx).into_iter().find(|c|match &c.value{V::Reference(r)=>matches!(&r.identity,cell_semantics::SemanticIdentity::DocumentPath{path,..} if path.as_str().ends_with(&format!("/ports/{id}"))),_=>false}).map(|c|c.value),_=>None};
            Some(
                group_id
                    .map(|(group, id)| {
                        V::Reference(Box::new(crate::behavior::member_ref(
                            ctx.document,
                            ctx.definition.id,
                            group,
                            id,
                        )))
                    })
                    .unwrap_or(V::Null),
            )
        }
        Field::CollectionType
        | Field::CollectionField
        | Field::CollectionVariant
        | Field::CollectionBody => {
            let P::Collection(p) = &node.property else {
                return None;
            };
            if field == Field::CollectionType {
                return Some(
                    p.ty.map(crate::public_interface::pin_type_semantic)
                        .unwrap_or(V::Null),
                );
            }
            let id = match field {
                Field::CollectionField => p.field.map(|id| id.to_string()),
                Field::CollectionVariant => p.variant.map(|id| id.to_string()),
                _ => p.body.map(|id| id.to_string()),
            };
            Some(id.and_then(|id|choices(node,field,ctx).into_iter().find(|c|matches!(&c.value,V::Reference(r) if matches!(&r.identity,cell_semantics::SemanticIdentity::DocumentPath{path,..} if path.as_str().ends_with(&format!("/{id}"))))).map(|c|c.value)).unwrap_or(V::Null))
        }
        Field::CollectionCount => {
            if let P::Collection(p) = &node.property {
                Some(V::Integer(p.count as i64))
            } else {
                None
            }
        }
        Field::ReceiverEvent => {
            if let P::PublicInterface(p) = &node.property {
                Some(
                    p.event
                        .map(|id| {
                            V::Reference(Box::new(crate::behavior::member_ref(
                                ctx.document,
                                ctx.definition.id,
                                "events",
                                id,
                            )))
                        })
                        .unwrap_or(V::Null),
                )
            } else {
                None
            }
        }
        Field::HostOperation => {
            if let P::HostCall(call) = &node.property {
                Some(
                    call.operation
                        .map(|op| {
                            V::Object(std::collections::BTreeMap::from([
                                (
                                    "blueprint.host_operation".parse().unwrap(),
                                    V::Text(op.identifier().into()),
                                ),
                                (
                                    "blueprint.host_version".parse().unwrap(),
                                    V::Integer(call.version as i64),
                                ),
                            ]))
                        })
                        .unwrap_or(V::Null),
                )
            } else {
                None
            }
        }
        Field::HostVersion => {
            if let P::HostCall(call) = &node.property {
                Some(V::Integer(call.version as i64))
            } else {
                None
            }
        }
        Field::ConversionType => {
            if let P::Type(ty) = node.property {
                Some(V::Text(crate::behavior::data_type_name(ty).into()))
            } else {
                None
            }
        }
        Field::Comparison => {
            if let P::Comparison(mode) = node.property {
                Some(V::Text(serde_json::to_value(mode).ok()?.as_str()?.into()))
            } else {
                None
            }
        }
        _ => None,
    }
}
pub fn parse_typed_field(
    node: &BlueprintNode,
    field: Field,
    value: &cell_semantics::SemanticValue,
    ctx: &InspectorContext,
) -> Result<BlueprintEditKind, String> {
    if !choices(node, field, ctx).iter().any(|c| &c.value == value) {
        return Err("选项已失效或属于另一份定义".into());
    }
    if field == Field::LibraryContext {
        let (call, _, _, _) = library_context(node, ctx)?;
        let mut candidate =
            crate::NodeProperty::LibraryCall(blueprint_definition::LibraryCallProperty {
                import: call.import,
                function_id: call.function_id.clone(),
                error_mode: call.error_mode,
                context_target: call.context_target,
                input_overrides: Default::default(),
                parameter_overrides: Default::default(),
            });
        crate::function_library::apply_context(&ctx.definition, &mut candidate, value)
            .map_err(|error| error.to_string())?;
        return Ok(BlueprintEditKind::SetProperty {
            node: node.id,
            name: "blueprint.library_context".into(),
            value: value.clone(),
        });
    }
    if field == Field::LibraryErrorMode {
        // The preview uses the same actual topology and reducer as the Command.
        // Its candidate is discarded; the original Arc and lease remain unchanged.
        library_context(node, ctx)?;
        let mode = crate::library_error_authoring::parse_error_mode(value)
            .map_err(|error| error.to_string())?;
        let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
        let data = ctx.definition.graph(graph).ok_or("当前图已退休")?;
        let author = data
            .nodes
            .iter()
            .find(|author| author.id == node.id)
            .ok_or("当前节点已退休")?;
        crate::library_error_authoring::mode_candidate(
            &ctx.definition,
            graph,
            author,
            data.presentation.nodes.get(&node.id),
            mode,
            None,
        )
        .map_err(|error| error.to_string())?;
        return Ok(BlueprintEditKind::SetLibraryErrorMode {
            node: node.id,
            mode,
        });
    }
    let name = match field {
        Field::Symbol => "blueprint.symbol",
        Field::ReceiverEvent => "blueprint.receiver_event",
        Field::HostOperation => "blueprint.host_signature",
        Field::ConversionType => "blueprint.conversion_type",
        Field::Comparison => "blueprint.comparison",
        Field::CollectionType => "blueprint.collection_type",
        Field::CollectionField => "blueprint.collection_field",
        Field::CollectionVariant => "blueprint.collection_variant",
        Field::CollectionBody => "blueprint.collection_body",
        _ => return Err("字段不支持类型化选择".into()),
    };
    Ok(BlueprintEditKind::SetProperty {
        node: node.id,
        name: name.into(),
        value: value.clone(),
    })
}
