//! Typed Blueprint Inspector fields and author intent conversion.
//! The frontend owns only widgets, focus and the frozen edit lease.
use crate::{BlueprintNode, author_commands::BlueprintEditKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    Enabled,
    X,
    Y,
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
}

impl Field {
    /// Presentation only. Advanced rows keep the same author command and identity.
    pub const fn is_advanced(self) -> bool {
        matches!(self, Self::X | Self::Y | Self::PrintKey | Self::HostVersion)
    }

    /// Stable row identity. Labels and author revisions are not row keys.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Enabled => "enabled",
            Self::X => "position.x",
            Self::Y => "position.y",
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
        }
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldSpec {
    pub field: Field,
    pub key: &'static str,
    pub label: &'static str,
    pub editor: FieldEditorKind,
    pub value: String,
}

pub fn field_editor_kind(node: &BlueprintNode, field: Field) -> FieldEditorKind {
    use crate::NodeProperty as P;
    match field {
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
        Field::PrintColor => FieldEditorKind::Choice,
        Field::Arguments | Field::CollectionCount => FieldEditorKind::Integer,
        Field::X | Field::Y | Field::PrintDuration => FieldEditorKind::Decimal,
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
    field_values(node)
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

fn field_values(node: &BlueprintNode) -> Vec<(Field, &'static str, String)> {
    let mut result = vec![
        (Field::Title, "名称", node.title.clone()),
        (Field::Enabled, "启用", node.enabled.to_string()),
        (Field::X, "位置 X", node.position.x.to_string()),
        (Field::Y, "位置 Y", node.position.y.to_string()),
    ];
    if node.template == crate::NodeTemplate::FormatText {
        result.push((
            Field::Arguments,
            "参数数量",
            node.format_text_arguments.to_string(),
        ));
    }
    match &node.property {
        crate::NodeProperty::Collection(p) => {
            result.push((
                Field::CollectionType,
                "受控类型",
                p.ty.map(|t| t.label().to_owned())
                    .unwrap_or_else(|| "未选择".into()),
            ));
            match node.template {
                crate::NodeTemplate::StructGet | crate::NodeTemplate::StructSet => result.push((
                    Field::CollectionField,
                    "字段",
                    p.field
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "未选择".into()),
                )),
                crate::NodeTemplate::EnumConst | crate::NodeTemplate::EnumIs => result.push((
                    Field::CollectionVariant,
                    "枚举标签",
                    p.variant
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "未选择".into()),
                )),
                crate::NodeTemplate::ForEach => result.push((
                    Field::CollectionBody,
                    "遍历函数或任务",
                    p.body
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "未选择".into()),
                )),
                crate::NodeTemplate::ArrayMake => {
                    result.push((Field::CollectionCount, "元素数量", p.count.to_string()))
                }
                _ => {}
            }
        }
        crate::NodeProperty::PublicInterface(p) => {
            result.push((Field::Symbol, "公开接口", node.property.display_value()));
            if node.template == crate::NodeTemplate::SubscribePublicSignal {
                result.push((
                    Field::ReceiverEvent,
                    "接收事件",
                    p.event
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "未选择事件".into()),
                ));
            }
        }
        crate::NodeProperty::Local(_)
        | crate::NodeProperty::Variable(_)
        | crate::NodeProperty::Event(_)
        | crate::NodeProperty::Parameter(_)
        | crate::NodeProperty::Binding(_)
        | crate::NodeProperty::Export(_) => {
            result.push((Field::Symbol, "声明", node.property.display_value()))
        }
        crate::NodeProperty::HostCall(call) => {
            result.push((
                Field::HostOperation,
                "宿主操作",
                node.property.display_value(),
            ));
            result.push((Field::HostVersion, "签名版本", call.version.to_string()));
        }
        crate::NodeProperty::Type(_) => result.push((
            Field::ConversionType,
            "转换类型",
            node.property.display_value(),
        )),
        crate::NodeProperty::Comparison(_) => {
            result.push((Field::Comparison, "比较", node.property.display_value()))
        }
        crate::NodeProperty::None => {}
        crate::NodeProperty::PrintString(p) => result.extend([
            (Field::PrintText, "文本", p.text.clone()),
            (
                Field::PrintScreen,
                "屏幕输出",
                p.print_to_screen.to_string(),
            ),
            (Field::PrintLog, "日志输出", p.print_to_log.to_string()),
            (Field::PrintColor, "颜色", format!("{:?}", p.color)),
            (Field::PrintDuration, "持续秒数", p.duration.to_string()),
            (Field::PrintKey, "键", p.key.clone()),
        ]),
        value => {
            let value = match value {
                crate::NodeProperty::Color(v) => v
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                crate::NodeProperty::Vector(v) => v
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                crate::NodeProperty::Text(v) | crate::NodeProperty::Object(v) => v.clone(),
                crate::NodeProperty::Boolean(v) => v.to_string(),
                crate::NodeProperty::Float(v) | crate::NodeProperty::Duration(v) => v.to_string(),
                crate::NodeProperty::Integer(v) => v.to_string(),
                _ => value.display_value(),
            };
            result.push((Field::Value, "值", value));
        }
    }
    result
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
    let (name, value) = match field {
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
                P::Vector(_) | P::Color(_) => {
                    let parts = value
                        .split(',')
                        .map(number)
                        .collect::<Result<Vec<_>, _>>()?;
                    let color = matches!(node.property, P::Color(_));
                    if parts.len() != if color { 4 } else { 3 }
                        || color && parts.iter().any(|v| !(0. ..=1.).contains(v))
                    {
                        return Err(error());
                    }
                    V::List(parts.into_iter().map(V::Number).collect())
                }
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
            if !matches!(color.as_str(), "cyan" | "yellow" | "red" | "white") {
                return Err("颜色使用 Cyan、Yellow、Red 或 White".into());
            }
            ("blueprint.text_color", V::Text(color))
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
    fn all_node_families_have_unique_stable_inspector_row_keys() {
        for template in NodeTemplate::ALL {
            let node = node(template);
            let specs = fields(&node);
            let keys = specs.iter().map(|spec| spec.key).collect::<BTreeSet<_>>();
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
}
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceChoice {
    pub label: String,
    pub value: cell_semantics::SemanticValue,
}
fn context_valid(ctx: &InspectorContext) -> bool {
    matches!(ctx.graph,crate::GraphTarget::Definition{definition,graph} if definition==ctx.definition.id&&ctx.definition.graph(graph).is_some())
}
fn port_ref(
    ctx: &InspectorContext,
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
pub fn fields_with_context(node: &BlueprintNode, ctx: &InspectorContext) -> Vec<FieldSpec> {
    let mut result = fields(node);
    for field in &mut result {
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
            continue;
        }
        if field.editor == FieldEditorKind::Reference {
            if !context_valid(ctx) {
                field.editor = FieldEditorKind::ReadOnly;
            } else if let Some(value) = field_value(node, field.field, ctx) {
                if let Some(choice) = choices(node, field.field, ctx)
                    .iter()
                    .find(|c| c.value == value)
                {
                    field.value = choice.label.clone();
                }
            }
        }
    }
    result
}
pub fn choices(node: &BlueprintNode, field: Field, ctx: &InspectorContext) -> Vec<ReferenceChoice> {
    use crate::{NodeProperty as P, NodeTemplate as T};
    use cell_semantics::SemanticValue as V;
    if !context_valid(ctx) {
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
        Field::ReceiverEvent => {
            if let P::PublicInterface(ref p) = node.property {
                if let Some(import) = d.imports.iter().find(|i| Some(i.id) == p.import) {
                    result.extend(
                        d.events
                            .iter()
                            .filter(|e| {
                                e.parameters.len() == import.signature.inputs.len()
                                    && e.parameters.iter().zip(&import.signature.inputs).all(
                                        |(a, b)| a.name == b.name && a.data_type == b.data_type,
                                    )
                            })
                            .map(|e| ReferenceChoice {
                                label: e.name.clone(),
                                value: member("events", &e.id),
                            }),
                    );
                }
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
                }
            } else if field == Field::CollectionBody {
                if let Some(ty) = p.ty {
                    if let Ok(crate::TypeDeclaration {
                        body: crate::TypeDeclarationKind::Array { element, .. },
                        ..
                    }) = d.type_declaration(ty)
                    {
                        let element = match (ty, *element) {
                            (
                                crate::PinType::ImportedType { import, .. },
                                crate::PinType::NamedType(type_id),
                            ) => crate::PinType::ImportedType { import, type_id },
                            _ => *element,
                        };
                        result.extend(
                            d.interfaces
                                .iter()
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
                }
            } else if let Some(ty) = p.ty {
                if let Ok(declaration) = d.type_declaration(ty) {
                    let (asset, definition) = match ty {
                        crate::PinType::ImportedType { import, .. } => {
                            let Some(source) = d
                                .imports
                                .iter()
                                .find(|i| i.id == import)
                                .and_then(|i| i.signature.declaration_source)
                            else {
                                return result;
                            };
                            (source.asset, source.definition)
                        }
                        _ => (ctx.document, d.id),
                    };
                    match (&declaration.body, field) {
                        (crate::TypeDeclarationKind::Struct { fields }, Field::CollectionField) => {
                            result.extend(fields.iter().map(|f| ReferenceChoice {
                                label: f.name.clone(),
                                value: V::Reference(Box::new(crate::type_authoring::member_ref(
                                    asset,
                                    definition,
                                    declaration.id,
                                    "fields",
                                    f.id,
                                ))),
                            }))
                        }
                        (
                            crate::TypeDeclarationKind::Enum { variants },
                            Field::CollectionVariant,
                        ) => result.extend(variants.iter().map(|v| ReferenceChoice {
                            label: v.name.clone(),
                            value: V::Reference(Box::new(crate::type_authoring::member_ref(
                                asset,
                                definition,
                                declaration.id,
                                "variants",
                                v.id,
                            ))),
                        })),
                        _ => {}
                    }
                }
            }
        }
        Field::Symbol => match node.property {
            P::PublicInterface(_) => result.extend(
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
            P::Local(_) => {
                if let crate::GraphTarget::Definition { definition, graph } = ctx.graph {
                    if let Some(g) = d.graphs.iter().find(|g| g.id == graph) {
                        result.extend(g.locals.iter().map(|v| ReferenceChoice {
                            label: v.name.clone(),
                            value: V::Reference(Box::new(crate::local_authoring::local_ref(
                                ctx.document,
                                definition,
                                graph,
                                v.id,
                            ))),
                        }));
                    }
                }
            }
            P::Variable(_) => result.extend(d.variables.iter().map(|v| ReferenceChoice {
                label: v.name.clone(),
                value: member("variables", &v.id),
            })),
            P::Binding(_) => result.extend(d.bindings.iter().map(|v| ReferenceChoice {
                label: v.name.clone(),
                value: member("bindings", &v.id),
            })),
            P::Event(_) => result.extend(d.events.iter().map(|v| ReferenceChoice {
                label: v.name.clone(),
                value: member("events", &v.id),
            })),
            P::Export(_) => result.extend(
                d.interfaces
                    .iter()
                    .filter(|v| match node.template {
                        T::CallFunction => {
                            v.kind == crate::InterfaceKind::Function
                                || v.kind == crate::InterfaceKind::Command
                        }
                        T::CallTask => v.kind == crate::InterfaceKind::Task,
                        T::Return => {
                            v.graph
                                == match ctx.graph {
                                    crate::GraphTarget::Definition { graph, .. } => Some(graph),
                                    _ => None,
                                }
                        }
                        _ => false,
                    })
                    .map(|v| ReferenceChoice {
                        label: v.name.clone(),
                        value: member("interfaces", &v.id),
                    }),
            ),
            P::Parameter(_) => {
                let crate::GraphTarget::Definition { graph, .. } = ctx.graph else {
                    return result;
                };
                for h in d.handlers.iter().filter(|h| h.graph == graph) {
                    if let Some(event) = d.events.iter().find(|e| e.id == h.event) {
                        for p in &event.parameters {
                            result.push(ReferenceChoice {
                                label: format!("{} / {}", event.name, p.name),
                                value: port_ref(ctx, "events", event.id, p.id),
                            });
                        }
                    }
                }
                for export in d.interfaces.iter().filter(|e| e.graph == Some(graph)) {
                    for p in &export.inputs {
                        result.push(ReferenceChoice {
                            label: format!("{} / {}", export.name, p.name),
                            value: port_ref(ctx, "interfaces", export.id, p.id),
                        });
                    }
                }
            }
            _ => {}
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
        Field::Symbol => {
            if let P::Local(local) = node.property {
                return Some(
                    local
                        .and_then(|id| {
                            if let crate::GraphTarget::Definition { definition, graph } = ctx.graph
                            {
                                Some(V::Reference(Box::new(crate::local_authoring::local_ref(
                                    ctx.document,
                                    definition,
                                    graph,
                                    id,
                                ))))
                            } else {
                                None
                            }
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
