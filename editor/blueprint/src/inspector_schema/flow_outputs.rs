//! 检查器使用相同的作者命令编辑输出；行键跟随分支身份，不随排序或命名改变。
use super::{BlueprintEditKind, BlueprintNode, Field};
use crate::{NodeProperty, NodeTemplate};
use cell_semantics::SemanticValue as V;
use std::borrow::Cow;

pub(super) fn rows(
    node: &BlueprintNode,
    requested: Option<Field>,
    result: &mut Vec<(Field, Cow<'static, str>, String)>,
) {
    let NodeProperty::FlowOutputs(layout) = &node.property else {
        return;
    };
    macro_rules! row {
        ($field:expr, $label:expr, $value:expr) => {
            if requested.is_none_or(|requested| requested == $field) {
                result.push(($field, $label.into(), $value));
            }
        };
    }

    if node.template == NodeTemplate::SwitchOnInt {
        row!(Field::FlowStart, "起始整数", layout.start_index.to_string());
    }
    if node.template.is_flow_switch() {
        row!(Field::FlowDefault, "默认输出", layout.has_default.to_string());
    }
    if node.template == NodeTemplate::SwitchOnString {
        row!(
            Field::FlowCaseSensitive,
            "区分大小写",
            layout.case_sensitive.to_string()
        );
    }
    if requested.is_none()
        || matches!(requested, Some(Field::FlowCase(_) | Field::FlowRemove(_)))
    {
        for (index, output) in layout.outputs.iter().enumerate() {
            if node.template == NodeTemplate::SwitchOnString {
                row!(
                    Field::FlowCase(output.key),
                    format!("分支 {} 名称", index + 1),
                    output.label.clone()
                );
            }
            if node.template.is_flow_switch() || layout.outputs.len() > 1 {
                row!(
                    Field::FlowRemove(output.key),
                    format!("输出 {}", layout.pin_label(node.template, index).unwrap_or_default()),
                    String::new()
                );
            }
        }
    }
    if layout.outputs.len() < blueprint_definition::MAX_FLOW_OUTPUTS {
        row!(Field::FlowAdd, "执行输出", String::new());
    }
}

pub(super) fn edit(
    node: &BlueprintNode,
    field: Field,
    text: &str,
) -> Result<BlueprintEditKind, String> {
    let (action, key, value) = match field {
        Field::FlowAdd if text == "activate" => ("add", None, None),
        Field::FlowRemove(key) if text == "activate" => ("remove", Some(key), None),
        Field::FlowCase(key) => ("rename", Some(key), Some(V::Text(text.into()))),
        Field::FlowDefault => (
            "has_default",
            None,
            Some(V::Bool(text.parse().map_err(|_| "需要布尔值")?)),
        ),
        Field::FlowCaseSensitive => (
            "case_sensitive",
            None,
            Some(V::Bool(text.parse().map_err(|_| "需要布尔值")?)),
        ),
        Field::FlowStart => (
            "start_index",
            None,
            Some(V::Integer(text.trim().parse().map_err(|_| "需要有效整数")?)),
        ),
        _ => return Err("需要明确的引脚操作".into()),
    };
    let mut args = std::collections::BTreeMap::from([
        ("flow.action".parse().unwrap(), V::Text(action.into())),
    ]);
    if let Some(key) = key {
        args.insert("flow.key".parse().unwrap(), V::Integer(i64::from(key)));
    }
    if let Some(value) = value {
        args.insert("flow.value".parse().unwrap(), value);
    }
    let value = V::Object(args);
    crate::author_signature::validate_flow_edit(node, &value).map_err(|e| e.to_string())?;
    Ok(BlueprintEditKind::SetProperty {
        node: node.id,
        name: "blueprint.flow_outputs".into(),
        value,
    })
}
