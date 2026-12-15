//! Non-blocking author guidance: do not reject legitimate external-event orchestration.
use super::{Arc, BlueprintEditor, NodeId};
use blueprint_editor::{NodeProperty, NodeTemplate, PinType};
use std::{collections::BTreeMap, sync::Weak};

#[derive(Default)]
pub(super) struct CachedAdvisory {
    document: Weak<BlueprintEditor>,
    selection: Option<NodeId>,
    warning: Option<&'static str>,
}

impl CachedAdvisory {
    pub(super) fn take_message(
        &mut self,
        document: Option<&Arc<BlueprintEditor>>,
        selection: Option<NodeId>,
    ) -> Option<&'static str> {
        let (Some(document), Some(id)) = (document, selection) else {
            *self = Self::default();
            return None;
        };
        let already_shown = self.selection == selection && self.warning.is_some();
        self.message(document, id).filter(|_| !already_shown)
    }

    fn message(
        &mut self,
        document: &Arc<BlueprintEditor>,
        selection: NodeId,
    ) -> Option<&'static str> {
        let version = Arc::downgrade(document);
        if self.selection != Some(selection) || !self.document.ptr_eq(&version) {
            self.selection = Some(selection);
            self.document = version;
            self.warning = direct_wait_before_emit(document, selection).then_some(
                "Sequence：前支等待的事件不能由后支唤醒。请用独立事件入口发送。",
            );
        }
        self.warning
    }
}

fn direct_wait_before_emit(document: &BlueprintEditor, selection: NodeId) -> bool {
    let Some(sequence) = document.node(selection) else { return false };
    if !sequence.enabled || sequence.template != NodeTemplate::Sequence {
        return false;
    }
    let NodeProperty::FlowOutputs(layout) = &sequence.property else { return false };
    // The runtime orders author roles, not wire insertion order or numeric role suffix.
    let mut targets: BTreeMap<&str, _> = BTreeMap::new();
    for edge in document.connections.iter().filter(|edge| {
        edge.from_node == selection && edge.data_type == PinType::Flow
    }) {
        let (Some(pin), Some(target)) = (sequence.pin(edge.from_pin), document.node(edge.to_node))
        else { continue };
        if !target.enabled || !matches!(target.template, NodeTemplate::WaitEvent | NodeTemplate::EmitEvent)
            || !target.pin(edge.to_pin).is_some_and(|p| p.id == "exec")
            || (0..target.pin_count()).any(|i| target.pin(i).is_some_and(|p| p.id == "target"))
        {
            continue;
        }
        if let NodeProperty::Event(Some(event)) = &target.property {
            targets.insert(pin.id.as_ref(), (target.template, *event));
        }
    }
    let mut waited = std::collections::BTreeSet::new();
    for output in &layout.outputs {
        let role = output.role(NodeTemplate::Sequence);
        match targets.get(role.as_str()) {
            Some((NodeTemplate::WaitEvent, event)) => { waited.insert(*event); }
            Some((NodeTemplate::EmitEvent, event)) if waited.contains(event) => return true,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::BlueprintConnection;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use math::Vec2;

    #[test]
    fn warning_matches_event_identity_and_author_order_not_edge_order() {
        let mut graph = BlueprintEditor::new();
        let sequence = graph.add_node(NodeTemplate::Sequence, Vec2::ZERO);
        let wait = graph.add_node(NodeTemplate::WaitEvent, Vec2::ZERO);
        let emit = graph.add_node(NodeTemplate::EmitEvent, Vec2::ZERO);
        let seq = graph.node(sequence).unwrap();
        let exec = seq.pins().into_iter().find(|pin| pin.id == "exec").unwrap();
        let first = (0..seq.pin_count()).find(|&i| seq.pin(i).unwrap().id == "out_0").unwrap();
        let second = (0..seq.pin_count()).find(|&i| seq.pin(i).unwrap().id == "out_1").unwrap();
        let event = SystemIdGenerator.generate();
        for id in [wait, emit] {
            let node = graph.node_mut(id).unwrap();
            node.property = NodeProperty::Event(Some(event));
            node.dynamic_pins = vec![exec.clone()];
        }
        let edge = |from_pin, to_node| BlueprintConnection {
            from_node: sequence, from_pin, to_node, to_pin: 0, data_type: PinType::Flow,
        };
        graph.connections = vec![edge(second, emit), edge(first, wait)];
        assert!(direct_wait_before_emit(&graph, sequence));
        let mut advisory = CachedAdvisory::default();
        let snapshot = Arc::new(graph.clone());
        assert!(
            advisory
                .take_message(Some(&snapshot), Some(sequence))
                .is_some()
        );
        assert!(
            advisory
                .take_message(Some(&snapshot), Some(sequence))
                .is_none()
        );
        assert!(advisory.take_message(Some(&snapshot), None).is_none());
        assert!(
            advisory
                .take_message(Some(&snapshot), Some(sequence))
                .is_some()
        );
        graph.connections.swap(0, 1);
        assert!(direct_wait_before_emit(&graph, sequence));
        graph.connections = vec![edge(first, emit), edge(second, wait)];
        assert!(!direct_wait_before_emit(&graph, sequence));
        graph.connections = vec![edge(second, emit), edge(first, wait)];
        graph.node_mut(emit).unwrap().property = NodeProperty::Event(Some(SystemIdGenerator.generate()));
        assert!(!direct_wait_before_emit(&graph, sequence));
    }
}
