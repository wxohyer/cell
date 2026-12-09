//! 预付前按作者协议预测引脚数，批序列可逐步更新同一份数值摘要。
use super::*;
use super::flow_outputs::Edit;
use super::raw_signature_projection::field;
use blueprint_definition::{MAX_FLOW_OUTPUTS, SignatureShape};

/// 只保存与形状有关的标量。预检和批量预测不分配名称，也不构造作者候选。
#[derive(Clone, Copy)]
pub(crate) enum LocalSignatureSummary {
    FlowOutputs {
        template: NodeTemplate,
        outputs: usize,
        has_default: bool,
    },
    MathExpression {
        shape: SignatureShape,
    },
    Timeline {
        shape: SignatureShape,
    },
}

impl LocalSignatureSummary {
    pub(crate) fn from_source(
        template: NodeTemplate,
        source: blueprint_definition::NodePropertyRef<'_>,
    ) -> Option<Self> {
        match source {
            blueprint_definition::NodePropertyRef::FlowOutputs(layout) => Some(Self::FlowOutputs {
                template,
                outputs: layout.outputs.len(),
                has_default: layout.has_default,
            }),
            blueprint_definition::NodePropertyRef::Text(expr)
                if template == NodeTemplate::MathExpression =>
            {
                let shape = blueprint_definition::math_expression_shape_upper(expr).ok()?;
                Some(Self::MathExpression { shape })
            }
            blueprint_definition::NodePropertyRef::Text(source)
                if template == NodeTemplate::Timeline =>
            {
                let shape = blueprint_definition::timeline_shape_upper(source).ok()?;
                Some(Self::Timeline { shape })
            }
            _ => None,
        }
    }

    pub(crate) fn shape(self) -> Result<SignatureShape, ProjectCommandError> {
        match self {
            Self::FlowOutputs {
                template,
                outputs,
                has_default,
            } => blueprint_definition::flow_output_shape(template, outputs, has_default)
                .map_err(|e| failure(e.to_string())),
            Self::MathExpression { shape } | Self::Timeline { shape } => Ok(shape),
        }
    }

    pub(crate) fn project_typed(
        self,
        name: &str,
        value: &SemanticValue,
    ) -> Result<Self, ProjectCommandError> {
        self.project(name, SignatureArgument::Typed(value))
    }

    fn project(
        self,
        name: &str,
        value: SignatureArgument<'_>,
    ) -> Result<Self, ProjectCommandError> {
        if signature_preserving_property(name) {
            return Ok(self);
        }
        match self {
            Self::FlowOutputs {
                template,
                mut outputs,
                mut has_default,
            } => {
                if name != "blueprint.flow_outputs" {
                    return Err(failure("该字段不属于流程节点"));
                }
                match Edit::parse(template, value)? {
                    Edit::Add if outputs < MAX_FLOW_OUTPUTS => outputs += 1,
                    Edit::Remove(_) if outputs > usize::from(!template.is_flow_switch()) => {
                        outputs -= 1;
                    }
                    Edit::HasDefault(enabled) => has_default = enabled,
                    Edit::Rename(_, _) | Edit::StartIndex(_) | Edit::CaseSensitive(_) => {}
                    _ => return Err(failure("输出引脚数量超出允许范围")),
                }
                Ok(Self::FlowOutputs {
                    template,
                    outputs,
                    has_default,
                })
            }
            Self::MathExpression { .. } => {
                if name != "blueprint.math_expression" {
                    return Err(failure("该字段不属于数学表达式节点"));
                }
                let expr = value
                    .text()
                    .ok_or_else(|| failure("数学表达式必须为文本"))?;
                let shape = blueprint_definition::math_expression_shape_upper(expr)
                    .map_err(|e| failure(e.to_string()))?;
                Ok(Self::MathExpression { shape })
            }
            Self::Timeline { .. } => {
                if name != "blueprint.timeline" {
                    return Err(failure("该字段不属于时间轴节点"));
                }
                let source = value
                    .text()
                    .ok_or_else(|| failure("时间轴定义必须为文本"))?;
                let shape = blueprint_definition::timeline_shape_upper(source)
                    .map_err(|e| failure(e.to_string()))?;
                Ok(Self::Timeline { shape })
            }
        }
    }
}

pub(crate) fn local_wire_shapes(
    template: NodeTemplate,
    node: &serde_json::Value,
    name: &str,
    value: &serde_json::Value,
) -> Result<Option<(SignatureShape, SignatureShape)>, ProjectCommandError> {
    if template == NodeTemplate::MathExpression {
        let property = field(node, "property", 4).ok_or_else(|| failure("数学表达式节点缺少属性"))?;
        if field(property, "kind", 0).and_then(|kind| kind.as_str()) != Some("text") {
            return Err(failure("数学表达式节点属性类型无效"));
        }
        let source = field(property, "value", 1)
            .and_then(|v| v.as_str())
            .ok_or_else(|| failure("数学表达式内容缺失"))?;
        let before = LocalSignatureSummary::MathExpression {
            shape: blueprint_definition::math_expression_shape_upper(source)
                .map_err(|e| failure(e.to_string()))?,
        };
        let after = before.project(name, SignatureArgument::Wire(value))?;
        return Ok(Some((before.shape()?, after.shape()?)));
    }
    if template == NodeTemplate::Timeline {
        let property = field(node, "property", 4).ok_or_else(|| failure("时间轴节点缺少属性"))?;
        if field(property, "kind", 0).and_then(|kind| kind.as_str()) != Some("text") {
            return Err(failure("时间轴节点属性类型无效"));
        }
        let source = field(property, "value", 1)
            .and_then(|v| v.as_str())
            .ok_or_else(|| failure("时间轴定义缺失"))?;
        let before = LocalSignatureSummary::Timeline {
            shape: blueprint_definition::timeline_shape_upper(source)
                .map_err(|e| failure(e.to_string()))?,
        };
        let after = before.project(name, SignatureArgument::Wire(value))?;
        return Ok(Some((before.shape()?, after.shape()?)));
    }
    if !template.has_editable_flow_outputs() {
        return Ok(None);
    }
    let property = field(node, "property", 4).ok_or_else(|| failure("流程节点缺少属性"))?;
    if field(property, "kind", 0).and_then(|kind| kind.as_str()) != Some("flow_outputs") {
        return Err(failure("需要可编辑的执行输出"));
    }
    let payload = field(property, "value", 1).ok_or_else(|| failure("流程节点缺少布局"))?;
    let before = LocalSignatureSummary::FlowOutputs {
        template,
        outputs: field(payload, "outputs", 2)
            .and_then(|v| v.as_array())
            .ok_or_else(|| failure("输出列表缺失"))?
            .len(),
        has_default: field(payload, "has_default", 1)
            .and_then(|v| v.as_bool())
            .ok_or_else(|| failure("默认输出设置缺失"))?,
    };
    let after = before.project(name, SignatureArgument::Wire(value))?;
    Ok(Some((before.shape()?, after.shape()?)))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use blueprint_definition::{FlowOutput, FlowOutputLayout};
    use crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes;

    #[test]
    fn signature_quotes_borrow_case_labels_before_reservation() {
        let template = NodeTemplate::SwitchOnString;
        let mut layout = FlowOutputLayout::for_template(template);
        layout.outputs = (0..200).map(|key| FlowOutput {
            key,
            label: format!("{key}-{}", "x".repeat(500)),
        }).collect();
        let property = NodeProperty::FlowOutputs(layout);
        let raw = serde_json::json!({ "property": &property });
        let field = "blueprint.flow_outputs";
        let value = SemanticValue::Object(std::collections::BTreeMap::from([(
            "flow.action".parse().unwrap(),
            SemanticValue::Text("add".into()),
        )]));
        let wire_value = serde_json::to_value(&value).unwrap();
        let compact = serde_json::json!([
            null, null, null, null,
            ["flow_outputs", [0, true, raw["property"]["value"]["outputs"]]]
        ]);
        let ((typed, wire, compact), bytes, _) = measured_peak_bytes(|| {
            let before = LocalSignatureSummary::from_source(template, property.borrowed_source())
                .unwrap();
            let typed = before.project_typed(field, &value).unwrap().shape().unwrap();
            let shape = |node| {
                local_wire_shapes(template, node, field, &wire_value)
                    .unwrap()
                    .unwrap()
                    .1
            };
            (typed, shape(&raw), shape(&compact))
        });
        assert_eq!(typed, wire);
        assert_eq!(typed, compact);
        assert_eq!(bytes, 0);
    }

    #[test]
    fn math_expression_signature_preflight_is_zero_alloc_and_preserves_matching_wires() {
        let template = NodeTemplate::MathExpression;
        let property = NodeProperty::Text("a + b".into());
        let raw = serde_json::json!({ "property": &property });
        let field = "blueprint.math_expression";
        let value = SemanticValue::Text("(1 + a) * sin(c) + b".into());
        let wire_value = serde_json::to_value(&value).unwrap();
        let compact = serde_json::json!([
            null, null, null, null,
            ["text", "a + b"]
        ]);
        let ((typed, wire, compact_shape), bytes, _) = measured_peak_bytes(|| {
            let before =
                LocalSignatureSummary::from_source(template, property.borrowed_source()).unwrap();
            let typed = before.project_typed(field, &value).unwrap().shape().unwrap();
            let shape = |node| {
                local_wire_shapes(template, node, field, &wire_value)
                    .unwrap()
                    .unwrap()
                    .1
            };
            (typed, shape(&raw), shape(&compact))
        });
        assert_eq!(typed, wire);
        assert_eq!(typed, compact_shape);
        assert_eq!(bytes, 0);

        // 验证编辑表达式时保留同名同类型引脚与连线，并自动清理被移除的引脚连线。
        let mut graph = BlueprintEditor::new();
        let val_a = graph.add_node(NodeTemplate::Float, math::Vec2::ZERO);
        let val_b = graph.add_node(NodeTemplate::Float, math::Vec2::new(0., 120.));
        let math_node = graph.add_node(NodeTemplate::MathExpression, math::Vec2::new(260., 0.));
        graph.connect(val_a, 0, math_node, 0).unwrap();
        graph.connect(val_b, 0, math_node, 1).unwrap();
        let a_pin_id = graph.node(math_node).unwrap().pin_id(0).unwrap();
        let result_pin_id = graph.node(math_node).unwrap().pin_id(2).unwrap();
        let mut ids = cell_id::SequenceIdGenerator::new(2400);
        edit_graph_math_expression(
            &mut graph,
            math_node,
            &SemanticValue::Text("sin(a) + c".into()),
            &mut |_| Ok(cell_id::IdGeneratorExt::generate(&mut ids)),
        )
        .unwrap();
        let updated = graph.node(math_node).unwrap();
        assert_eq!(updated.pin(0).unwrap().id, "a");
        assert_eq!(updated.pin_id(0).unwrap(), a_pin_id);
        assert_eq!(updated.pin(1).unwrap().id, "c");
        assert_eq!(updated.pin(2).unwrap().id, "result");
        assert_eq!(updated.pin_id(2).unwrap(), result_pin_id);
        assert_eq!(graph.connections.len(), 1);
        assert_eq!(graph.connections[0].from_node, val_a);
    }

    #[test]
    fn timeline_signature_preflight_is_zero_alloc_and_preserves_matching_wires() {
        let template = NodeTemplate::Timeline;
        let initial = blueprint_definition::DEFAULT_TIMELINE;
        let property = NodeProperty::Text(initial.into());
        let raw = serde_json::json!({ "property": &property });
        let field = "blueprint.timeline";
        let next_source = blueprint_definition::TimelineDefinition {
            length: 5.0,
            use_last_keyframe: false,
            auto_play: false,
            looping: true,
            ignore_time_dilation: false,
            tracks: vec![
                blueprint_definition::TimelineTrack::new_float("track_0", "Alpha", 5.0),
                blueprint_definition::TimelineTrack::new_vector("track_1", "Offset", 5.0),
                blueprint_definition::TimelineTrack {
                    id: "track_2".into(),
                    name: "Hit".into(),
                    kind: blueprint_definition::TimelineTrackKind::Event {
                        keys: vec![blueprint_definition::TimelineEventKey { time: 2.5 }],
                    },
                },
            ],
        }
        .encode();
        let value = SemanticValue::Text(next_source.clone());
        let wire_value = serde_json::to_value(&value).unwrap();
        let compact = serde_json::json!([
            null, null, null, null,
            ["text", initial]
        ]);
        let ((typed, wire, compact_shape), bytes, _) = measured_peak_bytes(|| {
            let before =
                LocalSignatureSummary::from_source(template, property.borrowed_source()).unwrap();
            let typed = before.project_typed(field, &value).unwrap().shape().unwrap();
            let shape = |node| {
                local_wire_shapes(template, node, field, &wire_value)
                    .unwrap()
                    .unwrap()
                    .1
            };
            (typed, shape(&raw), shape(&compact))
        });
        assert_eq!(typed, wire);
        assert_eq!(typed, compact_shape);
        assert_eq!(typed.inputs, 7);
        assert_eq!(
            typed.outputs,
            3 + blueprint_definition::MAX_TIMELINE_TRACKS as u64
        );
        assert_eq!(bytes, 0);

        // 验证重命名与增删轨道时保留同 track.id 的引脚身份和连线
        let mut graph = BlueprintEditor::new();
        let begin = graph.add_node(NodeTemplate::BeginPlay, math::Vec2::ZERO);
        let timeline = graph.add_node(NodeTemplate::Timeline, math::Vec2::new(260., 0.));
        let print = graph.add_node(NodeTemplate::PrintString, math::Vec2::new(560., 0.));
        graph.connect(begin, 0, timeline, 0).unwrap();
        graph.connect(timeline, 10, print, 1).unwrap();
        let track0_pin_id = graph.node(timeline).unwrap().pin_id(10).unwrap();
        let mut ids = cell_id::SequenceIdGenerator::new(2500);
        edit_graph_timeline(
            &mut graph,
            timeline,
            &SemanticValue::Text(next_source.into()),
            &mut |_| Ok(cell_id::IdGeneratorExt::generate(&mut ids)),
        )
        .unwrap();
        let updated = graph.node(timeline).unwrap();
        assert_eq!(updated.pin_count(), 13);
        assert_eq!(updated.pin(10).unwrap().id, "track_0");
        assert_eq!(updated.pin(10).unwrap().label, "Alpha");
        assert_eq!(updated.pin_id(10).unwrap(), track0_pin_id);
        assert_eq!(updated.pin(11).unwrap().id, "track_1");
        assert_eq!(updated.pin(11).unwrap().data_type, PinType::Vector);
        assert_eq!(updated.pin(12).unwrap().id, "track_2");
        assert_eq!(updated.pin(12).unwrap().data_type, PinType::Flow);
        assert_eq!(graph.connections.len(), 2);
    }
}
