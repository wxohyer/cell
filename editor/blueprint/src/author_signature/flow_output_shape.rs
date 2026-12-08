//! 预付前按作者协议预测引脚数，批序列可逐步更新同一份数值摘要。
use super::*;
use super::flow_outputs::Edit;
use super::raw_signature_projection::field;
use blueprint_definition::{MAX_FLOW_OUTPUTS, SignatureShape};

/// 只保存与形状有关的标量。预检和批量预测不分配名称，也不构造作者候选。
#[derive(Clone, Copy)]
pub(crate) struct LocalSignatureSummary {
    template: NodeTemplate,
    outputs: usize,
    has_default: bool,
}

impl LocalSignatureSummary {
    pub(crate) fn from_source(
        template: NodeTemplate,
        source: blueprint_definition::NodePropertyRef<'_>,
    ) -> Option<Self> {
        let blueprint_definition::NodePropertyRef::FlowOutputs(layout) = source else {
            return None;
        };
        Some(Self {
            template,
            outputs: layout.outputs.len(),
            has_default: layout.has_default,
        })
    }

    pub(crate) fn shape(self) -> Result<SignatureShape, ProjectCommandError> {
        blueprint_definition::flow_output_shape(self.template, self.outputs, self.has_default)
            .map_err(|e| failure(e.to_string()))
    }

    pub(crate) fn project_typed(
        self,
        name: &str,
        value: &SemanticValue,
    ) -> Result<Self, ProjectCommandError> {
        self.project(name, SignatureArgument::Typed(value))
    }

    fn project(
        mut self,
        name: &str,
        value: SignatureArgument<'_>,
    ) -> Result<Self, ProjectCommandError> {
        if signature_preserving_property(name) {
            return Ok(self);
        }
        if name != "blueprint.flow_outputs" {
            return Err(failure("该字段不属于流程节点"));
        }
        match Edit::parse(self.template, value)? {
            Edit::Add if self.outputs < MAX_FLOW_OUTPUTS => self.outputs += 1,
            Edit::Remove(_) if self.outputs > usize::from(!self.template.is_flow_switch()) => {
                self.outputs -= 1;
            }
            Edit::HasDefault(enabled) => self.has_default = enabled,
            Edit::Rename(_, _) | Edit::StartIndex(_) | Edit::CaseSensitive(_) => {}
            _ => return Err(failure("输出引脚数量超出允许范围")),
        }
        Ok(self)
    }
}

pub(crate) fn local_wire_shapes(
    template: NodeTemplate,
    node: &serde_json::Value,
    name: &str,
    value: &serde_json::Value,
) -> Result<Option<(SignatureShape, SignatureShape)>, ProjectCommandError> {
    if !template.has_editable_flow_outputs() {
        return Ok(None);
    }
    let property = field(node, "property", 4).ok_or_else(|| failure("流程节点缺少属性"))?;
    if field(property, "kind", 0).and_then(|kind| kind.as_str()) != Some("flow_outputs") {
        return Err(failure("需要可编辑的执行输出"));
    }
    let payload = field(property, "value", 1).ok_or_else(|| failure("流程节点缺少布局"))?;
    let before = LocalSignatureSummary {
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
}
