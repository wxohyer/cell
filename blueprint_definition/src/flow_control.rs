//! 流程控制节点的引脚和动态输出合同。作者顺序决定执行顺序，key 保持已连线输出的身份。
use crate::PinType::{Boolean, Flow, Integer, String as StringPin};
use crate::{AuthorValue, DefinitionError, NodeTemplate, PinDefinition, PinDirection, PinType};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_FLOW_OUTPUTS: usize = 256;
pub const MAX_FLOW_CASE_BYTES: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowOutput {
    pub key: u32,
    pub label: String,
}

impl FlowOutput {
    pub fn role(&self, template: NodeTemplate) -> String {
        let prefix = if template.is_flow_switch() {
            "case"
        } else {
            "out"
        };
        format!("{prefix}_{}", self.key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowOutputLayout {
    pub start_index: i64,
    pub has_default: bool,
    pub outputs: Vec<FlowOutput>,
    /// 仅 Switch on String 使用；默认 false（忽略大小写），与 UE 5.5 行为一致。
    #[serde(default)]
    pub case_sensitive: bool,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct FlowOutputLayoutRef<'a> {
    pub start_index: i64,
    pub has_default: bool,
    pub outputs: &'a [FlowOutput],
    pub case_sensitive: bool,
}

static TWO_OUTPUTS: [FlowOutput; 2] = [
    FlowOutput {
        key: 0,
        label: String::new(),
    },
    FlowOutput {
        key: 1,
        label: String::new(),
    },
];

impl FlowOutputLayoutRef<'_> {
    pub fn for_template(template: NodeTemplate) -> Self {
        let switch = template.is_flow_switch();
        Self {
            start_index: 0,
            has_default: switch,
            outputs: if switch { &[] } else { &TWO_OUTPUTS },
            case_sensitive: false,
        }
    }

    pub fn to_owned(self) -> FlowOutputLayout {
        FlowOutputLayout {
            start_index: self.start_index,
            has_default: self.has_default,
            outputs: self.outputs.to_vec(),
            case_sensitive: self.case_sensitive,
        }
    }
}

impl FlowOutputLayout {
    pub fn for_template(template: NodeTemplate) -> Self {
        FlowOutputLayoutRef::for_template(template).to_owned()
    }

    pub fn borrowed(&self) -> FlowOutputLayoutRef<'_> {
        FlowOutputLayoutRef {
            start_index: self.start_index,
            has_default: self.has_default,
            outputs: &self.outputs,
            case_sensitive: self.case_sensitive,
        }
    }

    pub fn validate(&self, template: NodeTemplate) -> Result<(), DefinitionError> {
        let invalid = || DefinitionError::InvalidDeclaration("invalid flow control outputs".into());
        if !template.has_editable_flow_outputs()
            || self.outputs.len() > MAX_FLOW_OUTPUTS
            || (!template.is_flow_switch() && (self.outputs.is_empty() || self.has_default))
            || (template != NodeTemplate::SwitchOnInt && self.start_index != 0)
            || (template != NodeTemplate::SwitchOnString && self.case_sensitive)
            || self
                .start_index
                .checked_add(self.outputs.len().saturating_sub(1) as i64)
                .is_none()
        {
            return Err(invalid());
        }
        let mut keys = BTreeSet::new();
        let mut labels = BTreeSet::new();
        for output in &self.outputs {
            let valid_label = match template {
                NodeTemplate::SwitchOnString => {
                    let normalized = if self.case_sensitive {
                        output.label.clone()
                    } else {
                        output.label.to_lowercase()
                    };
                    output.label.len() <= MAX_FLOW_CASE_BYTES && labels.insert(normalized)
                }
                _ => output.label.is_empty(),
            };
            if !valid_label || !keys.insert(output.key) {
                return Err(invalid());
            }
        }
        Ok(())
    }

    pub fn pin_label(&self, template: NodeTemplate, ordinal: usize) -> Option<String> {
        let output = self.outputs.get(ordinal)?;
        Some(match template {
            NodeTemplate::SwitchOnInt => self
                .start_index
                .checked_add(i64::try_from(ordinal).ok()?)?
                .to_string(),
            NodeTemplate::SwitchOnString => output.label.clone(),
            NodeTemplate::MultiGate => format!("Out {ordinal}"),
            NodeTemplate::Sequence => format!("Then {ordinal}"),
            _ => return None,
        })
    }
}

impl NodeTemplate {
    pub const fn is_flow_switch(self) -> bool {
        matches!(self, Self::SwitchOnInt | Self::SwitchOnString)
    }

    pub const fn has_editable_flow_outputs(self) -> bool {
        self.is_flow_switch() || matches!(self, Self::MultiGate | Self::Sequence)
    }

    /// 未连接的数据输入使用的默认值。实例运行状态不会写回作者图。
    pub fn flow_input_default(self, key: &str) -> Option<AuthorValue> {
        Some(match (self, key) {
            (Self::SwitchOnString, "selection") => AuthorValue::String(String::new()),
            (Self::SwitchOnInt, "selection")
            | (Self::ForLoop | Self::ForLoopWithBreak, "first_index" | "last_index") => {
                AuthorValue::Integer(0)
            }
            (Self::DoN, "n") => AuthorValue::Integer(1),
            (Self::MultiGate, "start_index") => AuthorValue::Integer(-1),
            (Self::Gate, "start_closed") => AuthorValue::Boolean(true),
            (Self::DoOnce, "start_closed")
            | (Self::WhileLoop, "condition")
            | (Self::MultiGate, "is_random" | "loop") => AuthorValue::Boolean(false),
            _ => return None,
        })
    }
}

const fn input(id: &'static str, label: &'static str, ty: PinType) -> PinDefinition {
    PinDefinition::new(id, label, ty, PinDirection::Input)
}

const fn output(id: &'static str, label: &'static str, ty: PinType) -> PinDefinition {
    PinDefinition::new(id, label, ty, PinDirection::Output)
}

pub(crate) static SWITCH_ON_INT_PINS: &[PinDefinition] = &[
    input("exec", "", Flow),
    input("selection", "Selection", Integer),
    output("default", "Default", Flow),
];

pub(crate) static SWITCH_ON_STRING_PINS: &[PinDefinition] = &[
    input("exec", "", Flow),
    input("selection", "Selection", StringPin),
    output("default", "Default", Flow),
];

pub(crate) static DO_N_PINS: &[PinDefinition] = &[
    input("exec", "Enter", Flow),
    input("reset", "Reset", Flow),
    input("n", "N", Integer),
    output("exit", "Exit", Flow),
    output("counter", "Counter", Integer),
];

pub(crate) static DO_ONCE_PINS: &[PinDefinition] = &[
    input("exec", "", Flow),
    input("reset", "Reset", Flow),
    input("start_closed", "Start Closed", Boolean),
    output("completed", "Completed", Flow),
];

pub(crate) static FLIP_FLOP_PINS: &[PinDefinition] = &[
    input("exec", "", Flow),
    output("a", "A", Flow),
    output("b", "B", Flow),
    output("is_a", "Is A", Boolean),
];

pub(crate) static FOR_LOOP_PINS: &[PinDefinition] = &[
    input("exec", "", Flow),
    input("first_index", "First Index", Integer),
    input("last_index", "Last Index", Integer),
    output("loop_body", "Loop Body", Flow),
    output("index", "Index", Integer),
    output("completed", "Completed", Flow),
];

pub(crate) static FOR_LOOP_WITH_BREAK_PINS: &[PinDefinition] = &[
    input("exec", "", Flow),
    input("break", "Break", Flow),
    input("first_index", "First Index", Integer),
    input("last_index", "Last Index", Integer),
    output("loop_body", "Loop Body", Flow),
    output("index", "Index", Integer),
    output("completed", "Completed", Flow),
];

pub(crate) static GATE_PINS: &[PinDefinition] = &[
    input("exec", "Enter", Flow),
    input("open", "Open", Flow),
    input("close", "Close", Flow),
    input("toggle", "Toggle", Flow),
    input("start_closed", "Start Closed", Boolean),
    output("exit", "Exit", Flow),
];

pub(crate) static MULTI_GATE_PINS: &[PinDefinition] = &[
    input("exec", "", Flow),
    input("reset", "Reset", Flow),
    input("is_random", "Is Random", Boolean),
    input("loop", "Loop", Boolean),
    input("start_index", "Start Index", Integer),
    output("out_0", "Out 0", Flow),
    output("out_1", "Out 1", Flow),
];

pub(crate) static SEQUENCE_PINS: &[PinDefinition] = &[
    input("exec", "", Flow),
    output("out_0", "Then 0", Flow),
    output("out_1", "Then 1", Flow),
];

pub(crate) static WHILE_LOOP_PINS: &[PinDefinition] = &[
    input("exec", "", Flow),
    input("condition", "Condition", Boolean),
    output("loop_body", "Loop Body", Flow),
    output("completed", "Completed", Flow),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlueprintDefinition, GraphDefinition, NodeData, NodeProperty, node_signature};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn default_flow_inventory_matches_its_serialized_author_contract() {
        let mut ids = SequenceIdGenerator::new(620_000);
        let graph = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        definition.graphs.push(GraphDefinition {
            id: graph,
            name: "Flow".into(),
            locals: vec![],
            data: Default::default(),
        });
        for template in [
            NodeTemplate::SwitchOnInt,
            NodeTemplate::SwitchOnString,
            NodeTemplate::DoN,
            NodeTemplate::DoOnce,
            NodeTemplate::FlipFlop,
            NodeTemplate::ForLoop,
            NodeTemplate::ForLoopWithBreak,
            NodeTemplate::Gate,
            NodeTemplate::MultiGate,
            NodeTemplate::Sequence,
            NodeTemplate::WhileLoop,
        ] {
            let node = NodeData::new(ids.generate(), template);
            assert!(NodeTemplate::BASIC_ALL.contains(&template));
            assert_eq!(
                node.dynamic_pins,
                node_signature(&definition, graph, &node, &[]).unwrap()
            );
            let image = serde_json::to_value(&node).unwrap();
            let roundtrip: NodeData = serde_json::from_value(image).unwrap();
            assert_eq!(node, roundtrip);
            definition.graphs[0].data.push_node(roundtrip, [0., 0.]);
        }
        definition.validate(Default::default()).unwrap();
    }

    #[test]
    fn switch_matches_author_values_and_keeps_roles_across_ordinal_changes() {
        let mut ids = SequenceIdGenerator::new(620_100);
        let definition = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let mut node = NodeData::new(ids.generate(), NodeTemplate::SwitchOnInt);
        let mut layout = FlowOutputLayout::for_template(node.template);
        layout.start_index = -5;
        layout.has_default = false;
        layout.outputs = [9, 3, 81]
            .into_iter()
            .map(|key| FlowOutput {
                key,
                label: String::new(),
            })
            .collect();
        node.property = NodeProperty::FlowOutputs(layout.clone());
        let first = node_signature(&definition, graph, &node, &[]).unwrap();
        assert_eq!(first.len(), 5);
        assert_eq!((&*first[2].id, &*first[2].label), ("case_9", "-5"));
        let surviving_role = &first[4].id;
        layout.outputs.remove(1);
        node.property = NodeProperty::FlowOutputs(layout);
        let after = node_signature(&definition, graph, &node, &[]).unwrap();
        assert_eq!((&*after[3].id, &*after[3].label), ("case_81", "-4"));
        assert_eq!(&after[3].id, surviving_role);
    }

    #[test]
    fn invalid_output_layouts_reject_ambiguous_cases_and_integer_overflow() {
        let mut layout = FlowOutputLayout::for_template(NodeTemplate::SwitchOnString);
        layout.outputs = [0, 1]
            .into_iter()
            .map(|key| FlowOutput {
                key,
                label: "Run".into(),
            })
            .collect();
        assert!(layout.validate(NodeTemplate::SwitchOnString).is_err());
        // 默认不区分大小写时，"Run" 与 "run" 视为冲突；开启区分大小写后合法。
        layout.outputs[1].label = "run".into();
        assert!(layout.validate(NodeTemplate::SwitchOnString).is_err());
        layout.case_sensitive = true;
        assert!(layout.validate(NodeTemplate::SwitchOnString).is_ok());
        layout.outputs[1].key = 0;
        assert!(layout.validate(NodeTemplate::SwitchOnString).is_err());

        let mut layout = FlowOutputLayout::for_template(NodeTemplate::Sequence);
        layout.start_index = i64::MAX;
        assert!(layout.validate(NodeTemplate::SwitchOnInt).is_err());
        layout.outputs.pop();
        assert!(layout.validate(NodeTemplate::SwitchOnInt).is_ok());
    }
}
