//! 按稳定的分支键编辑输出列表，连线身份由通用签名更新器维护。
use super::*;
use blueprint_definition::{FlowOutput, FlowOutputLayout, MAX_FLOW_CASE_BYTES, MAX_FLOW_OUTPUTS};

pub(super) enum Edit<'a> {
    Add,
    Remove(u32),
    Rename(u32, &'a str),
    StartIndex(i64),
    HasDefault(bool),
    CaseSensitive(bool),
}

impl<'a> Edit<'a> {
    pub(super) fn parse(
        template: NodeTemplate,
        value: SignatureArgument<'a>,
    ) -> Result<Self, ProjectCommandError> {
        let action = value
            .field("flow.action")
            .and_then(SignatureArgument::text)
            .ok_or_else(|| failure("缺少执行输出操作"))?;
        let key = || {
            value.field("flow.key")
                .and_then(SignatureArgument::integer)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| failure("缺少有效的输出键"))
        };
        let field = value.field("flow.value");
        let (edit, fields) = match action {
            "add" => (Self::Add, 1),
            "remove" => (Self::Remove(key()?), 2),
            "rename" if template == NodeTemplate::SwitchOnString => {
                let label = field.and_then(SignatureArgument::text)
                    .filter(|text| text.len() <= MAX_FLOW_CASE_BYTES)
                    .ok_or_else(|| failure("无效的字符串分支名称"))?;
                (Self::Rename(key()?, label), 3)
            }
            "start_index" if template == NodeTemplate::SwitchOnInt => {
                let start = field.and_then(SignatureArgument::integer)
                    .ok_or_else(|| failure("起始值必须为整数"))?;
                (Self::StartIndex(start), 2)
            }
            "has_default" if template.is_flow_switch() => {
                let enabled = field.and_then(SignatureArgument::boolean)
                    .ok_or_else(|| failure("默认引脚开关必须为布尔值"))?;
                (Self::HasDefault(enabled), 2)
            }
            "case_sensitive" if template == NodeTemplate::SwitchOnString => {
                let enabled = field.and_then(SignatureArgument::boolean)
                    .ok_or_else(|| failure("大小写敏感开关必须为布尔值"))?;
                (Self::CaseSensitive(enabled), 2)
            }
            _ => return Err(failure("该节点不支持此引脚操作")),
        };
        if value.fields().is_none_or(|args| args.len() != fields) {
            return Err(failure("执行输出操作的参数不符"));
        }
        Ok(edit)
    }
}

pub(super) fn project(
    template: NodeTemplate,
    current: &NodeProperty,
    value: SignatureArgument<'_>,
) -> Result<NodeProperty, ProjectCommandError> {
    let NodeProperty::FlowOutputs(source) = current else {
        return Err(failure("该节点不支持编辑执行输出"));
    };
    let edit = Edit::parse(template, value)?;
    let mut layout = source.clone();
    let index = |key| {
        source.outputs.iter().position(|out| out.key == key)
            .ok_or_else(|| failure("输出引脚已不存在"))
    };
    match edit {
        Edit::Add => append(template, &mut layout)?,
        Edit::Remove(key) => {
            layout.outputs.remove(index(key)?);
        }
        Edit::Rename(key, label) => layout.outputs[index(key)?].label = label.into(),
        Edit::StartIndex(start) => layout.start_index = start,
        Edit::HasDefault(enabled) => layout.has_default = enabled,
        Edit::CaseSensitive(enabled) => layout.case_sensitive = enabled,
    }
    layout.validate(template).map_err(|e| failure(e.to_string()))?;
    Ok(NodeProperty::FlowOutputs(layout))
}

fn append(template: NodeTemplate, layout: &mut FlowOutputLayout) -> Result<(), ProjectCommandError> {
    if layout.outputs.len() >= MAX_FLOW_OUTPUTS {
        return Err(failure("输出引脚数量已达上限"));
    }
    let key = (0..=layout.outputs.len() as u32)
        .find(|key| layout.outputs.iter().all(|output| output.key != *key))
        .ok_or_else(|| failure("没有可用的输出键"))?;
    let label = if template == NodeTemplate::SwitchOnString {
        (0..=layout.outputs.len())
            .map(|n| format!("Case {n}"))
            .find(|label| layout.outputs.iter().all(|output| output.label != *label))
            .ok_or_else(|| failure("没有可用的分支名称"))?
    } else {
        String::new()
    };
    layout.outputs.push(FlowOutput { key, label });
    Ok(())
}

/// 独立图编辑会话与含声明的 Project 共用签名、引脚分配和连线清理规则。
pub(crate) fn edit_graph_outputs(
    editor: &mut BlueprintEditor,
    node: NodeId,
    value: &SemanticValue,
    fresh: &mut dyn FnMut(usize) -> Result<BlueprintPinId, ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    let mut data = editor.to_graph_data().map_err(|e| failure(e.to_string()))?;
    let original = data
        .nodes
        .iter()
        .find(|n| n.id == node)
        .ok_or_else(|| failure("找不到流程节点"))?;
    let property = project(
        original.template,
        &original.property,
        SignatureArgument::Typed(value),
    )?;
    let NodeProperty::FlowOutputs(layout) = &property else {
        return Err(failure("需要可编辑的执行输出"));
    };
    let expected = blueprint_definition::flow_output_signature(original.template, layout)
        .and_then(|recipe| recipe.emit())
        .map_err(|e| failure(e.to_string()))?;
    let (next, presentation) = configured_target(
        original,
        data.presentation.nodes.get(&node),
        property,
        expected,
        None,
        &|node, pin| {
            data.connections.iter().any(|edge| {
                (edge.from_node == node && edge.from_pin == pin)
                    || (edge.to_node == node && edge.to_pin == pin)
            })
        },
        fresh,
    )?;
    install_configured_node(&mut data, node, next, presentation);
    let mut next = BlueprintEditor::from_graph_data(&data).map_err(|e| failure(e.to_string()))?;
    next.view = editor.view;
    next.selected_node = editor.selected_node;
    *editor = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspector_schema::{Field, parse_field};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn deleting_a_middle_case_keeps_the_last_wire_on_its_original_pin() {
        let mut graph = BlueprintEditor::new();
        let switch = graph.add_node(NodeTemplate::SwitchOnInt, math::Vec2::ZERO);
        let print = graph.add_node(NodeTemplate::PrintString, math::Vec2::new(300., 0.));
        let mut ids = SequenceIdGenerator::new(1240);
        let mut apply = |graph: &mut BlueprintEditor, field, value| {
            let edit = parse_field(graph.node(switch).unwrap(), field, value).unwrap();
            let crate::BlueprintEditKind::SetProperty { value, .. } = edit else {
                panic!("需要属性命令");
            };
            edit_graph_outputs(graph, switch, &value, &mut |_| Ok(ids.generate())).unwrap();
        };
        for _ in 0..3 {
            apply(&mut graph, Field::FlowAdd, "activate");
        }
        let output = |graph: &BlueprintEditor, role: &str| {
            let node = graph.node(switch).unwrap();
            let index = (0..node.pin_count())
                .find(|&i| node.pin(i).unwrap().id == role)
                .unwrap();
            (index, node.pin_id(index).unwrap())
        };
        let (last, id) = output(&graph, "case_2");
        graph.connect(switch, last, print, 0).unwrap();
        apply(&mut graph, Field::FlowRemove(1), "activate");
        let (last, surviving_id) = output(&graph, "case_2");
        assert_eq!(surviving_id, id);
        assert_eq!(graph.node(switch).unwrap().pin(last).unwrap().label, "1");
        assert_eq!(graph.connections[0].from_pin, last);
        apply(&mut graph, Field::FlowRemove(2), "activate");
        assert!(graph.connections.is_empty());
        apply(&mut graph, Field::FlowAdd, "activate");
        apply(&mut graph, Field::FlowAdd, "activate");
        assert_ne!(output(&graph, "case_2").1, id);
    }
}
