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
}

impl Field {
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
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldEditorKind {
    Text,
    Integer,
    Decimal,
    NumericList,
    Choice,
    Boolean,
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
        Field::Enabled | Field::PrintScreen | Field::PrintLog => FieldEditorKind::Boolean,
        Field::PrintColor => FieldEditorKind::Choice,
        Field::Arguments => FieldEditorKind::Integer,
        Field::X | Field::Y | Field::PrintDuration => FieldEditorKind::Decimal,
        Field::Value => match node.property {
            P::Boolean(_) => FieldEditorKind::Boolean,
            P::Integer(_) => FieldEditorKind::Integer,
            P::Float(_) | P::Duration(_) => FieldEditorKind::Decimal,
            P::Vector(_) | P::Color(_) => FieldEditorKind::NumericList,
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
            editor: field_editor_kind(node, field),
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
        Field::Title => {
            if value.trim().is_empty() {
                return Err("名称不能为空".into());
            }
            ("blueprint.title", V::Text(value.into()))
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
