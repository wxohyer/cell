//! NodeIndexes 的冷启动构建、替换重建、参数消费者统计与载荷索引构建实现。

use super::*;

impl NodeIndexes {
    pub(in super::super) fn known_nodes(&self) -> impl Iterator<Item = (NodeId, GraphId, bool)> {
        self.nodes
            .iter()
            .map(|(id, slot)| (*id, slot.owner, slot.live))
    }
    pub(in super::super) fn known_pins(
        &self,
    ) -> impl Iterator<Item = (BlueprintPinId, GraphId, NodeId, bool, usize)> {
        self.pins
            .iter()
            .map(|(id, slot)| (*id, slot.owner.0, slot.owner.1, slot.live, slot.index))
    }
    pub(in super::super) fn accepted_insert_proofs(
        &self,
    ) -> impl Iterator<Item = (GraphId, NodeId, db::BlobId)> {
        self.insertions
            .iter()
            .map(|(key, digest)| (key.0, key.1, *digest))
    }
    /// A role change is sourced exclusively from actual old/new NodeProperty,
    /// not the template name or payload-declared counters. All Working mutation
    /// paths reach this through replaced_using_metrics, including cold and undo.
    pub(super) fn replace_parameter_reference_role(
        &mut self,
        key: NodeKey,
        before: Option<crate::PortId>,
        after: Option<crate::PortId>,
    ) -> Result<(), ProjectCommandError> {
        if before == after {
            return Ok(());
        }
        for (port, adding) in [(before, false), (after, true)] {
            let Some(port) = port else {
                continue;
            };
            let index_key = (key.0, port);
            let old = self
                .parameter_consumers
                .get(&index_key)
                .cloned()
                .unwrap_or_default();
            if old.get(&key.1).is_some() == adding {
                return Err(invalid("current parameter consumer identity differs"));
            }
            let (members, a) = if adding {
                old.inserted(key.1, ())
            } else {
                old.removed(&key.1)
            };
            self.max_parameter_consumer_height =
                self.max_parameter_consumer_height.max(members.height());
            self.max_parameter_consumer_len = self.max_parameter_consumer_len.max(members.len());
            self.parameter_consumers_nested_native = self
                .parameter_consumers_nested_native
                .checked_sub(node_budget::map::<NodeId, ()>(old.len())?)
                .and_then(|n| n.checked_add(node_budget::map::<NodeId, ()>(members.len()).ok()?))
                .ok_or_else(|| invalid("parameter consumer native overflow"))?;
            let (root, b) = if members.is_empty() {
                self.parameter_consumers.removed(&index_key)
            } else {
                self.parameter_consumers.inserted(index_key, members)
            };
            self.parameter_consumers = root;
            self.work = self
                .work
                .checked_add(a)
                .and_then(|w| w.checked_add(b))
                .map_err(|_| invalid("parameter consumer COW work overflow"))?;
        }
        Ok(())
    }
    pub(in super::super) fn visit_parameter_consumers(
        &self,
        graph: GraphId,
        port: crate::PortId,
        mut visit: impl FnMut(NodeId) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        let Some(nodes) = self.parameter_consumers.get(&(graph, port)) else {
            return Ok(());
        };
        nodes.try_visit_borrowed(|node, _| {
            if self
                .nodes
                .get(node)
                .is_none_or(|identity| !identity.live || identity.owner != graph)
            {
                return Err(invalid(
                    "current parameter consumer owner/live identity differs",
                ));
            }
            visit(*node)
        })
    }
    pub(in super::super) fn parameter_consumer_summary(
        &self,
        graph: GraphId,
        port: crate::PortId,
    ) -> Result<ParameterConsumerSummary, ProjectCommandError> {
        let nodes = self.parameter_consumers.get(&(graph, port));
        let count = nodes.map_or(0, |nodes| nodes.len());
        let height = nodes.map_or(0, |nodes| nodes.height());
        let steps = self
            .parameter_consumers
            .height()
            .checked_add(height)
            .and_then(|n| n.checked_add(self.nodes.height()))
            .and_then(|n| n.checked_add(8))
            .ok_or_else(|| invalid("parameter consumer lookup height overflow"))?;
        let lookup_work = (count as u64)
            .checked_add(1)
            .and_then(|n| n.checked_mul(steps as u64))
            .and_then(|n| n.checked_mul(256))
            .ok_or_else(|| invalid("parameter consumer lookup upper overflow"))?;
        Ok(ParameterConsumerSummary {
            count: count as u64,
            height,
            lookup_work,
        })
    }
    pub(in super::super) fn parameter_consumer_paths_upper(
        &self,
        updates: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        wire_state::map_edit_upper(&self.parameter_consumers, updates)?
            .checked_add(wire_state::map_operations_at::<NodeId, ()>(
                self.max_parameter_consumer_height,
                self.max_parameter_consumer_len,
                updates,
                0,
                updates,
            )?)
            .map_err(|_| invalid("parameter consumer path upper overflow"))
    }
    /// Exact auxiliary owner-reference count edits, shared by local deletion.
    pub(in super::super) fn attachment_references(
        &self,
        graph: GraphId,
        before: impl IntoIterator<Item = NodeId>,
        after: impl IntoIterator<Item = NodeId>,
    ) -> Result<Self, ProjectCommandError> {
        let mut next = self.clone();
        next.work = Default::default();
        let mut adjust = |id: NodeId, adding: bool| -> Result<(), ProjectCommandError> {
            let key = (graph, id);
            let count = next.references.get(&key).copied().unwrap_or(0);
            let count = if adding {
                count.checked_add(1)
            } else {
                count.checked_sub(1)
            }
            .ok_or_else(|| invalid("auxiliary reference count differs"))?;
            let (root, work) = next.references.inserted(key, count);
            next.references = root;
            next.work = next
                .work
                .checked_add(work)
                .map_err(|_| invalid("auxiliary reference work overflow"))?;
            Ok(())
        };
        for id in before {
            adjust(id, false)?;
        }
        for id in after {
            adjust(id, true)?;
        }
        Ok(next)
    }
    #[cfg(test)]
    pub(in super::super) fn cold(definition: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        Self::cold_for(definition, false)
    }
    pub(in super::super) fn cold_for(
        definition: &BlueprintDefinition,
        indexed_inline: bool,
    ) -> Result<Self, ProjectCommandError> {
        let mut result = Self {
            declaration_users: indexed_inline
                .then(|| Arc::new(super::definition_node_users::NodeUsers::new(definition))),
            ..Self::default()
        };
        for graph in &definition.graphs {
            result.function_graphs = result
                .function_graphs
                .inserted(
                    graph.id,
                    graph
                        .data
                        .nodes
                        .iter()
                        .any(|n| n.template == NodeTemplate::FunctionEntry),
                )
                .0;
            for node in &graph.data.nodes {
                result = result.replaced((graph.id, node.id), None, Some(node), false)?;
            }
            result.presentations = result
                .presentations
                .inserted(graph.id, graph.data.presentation.nodes.len())
                .0;
            for edge in &graph.data.connections {
                result.reference((graph.id, edge.from_node))?;
                result.reference((graph.id, edge.to_node))?;
            }
            for route in graph.data.presentation.routes.values() {
                result.reference((graph.id, route.connection.from_node))?;
                result.reference((graph.id, route.connection.to_node))?;
            }
            for comment in graph.data.presentation.comments.values() {
                for node in &comment.members {
                    result.reference((graph.id, *node))?;
                }
            }
            for group in graph.data.presentation.groups.values() {
                for node in &group.members {
                    result.reference((graph.id, *node))?;
                }
            }
            for pins in graph.data.presentation.group_pins.values() {
                for pin in pins {
                    result.reference((graph.id, pin.node))?;
                }
            }
        }
        for handler in &definition.handlers {
            result.reference((handler.graph, handler.entry))?;
        }
        for event in &definition.events {
            if let (Some(graph), Some(entry)) = (definition.main_event_graph, event.entry) {
                result.reference((graph, entry))?;
            }
        }
        Ok(result)
    }
    pub(super) fn reference(&mut self, key: NodeKey) -> Result<(), ProjectCommandError> {
        let count = self
            .references
            .get(&key)
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| invalid("node reference count overflow"))?;
        self.references = self.references.inserted(key, count).0;
        Ok(())
    }
    pub(in super::super) fn replaced(
        &self,
        key: NodeKey,
        old: Option<&NodeData>,
        new: Option<&NodeData>,
        restore: bool,
    ) -> Result<Self, ProjectCommandError> {
        self.replaced_using_metrics(key, old, new, restore, None)
    }
    pub(in super::super) fn replaced_using_metrics(
        &self,
        key: NodeKey,
        old: Option<&NodeData>,
        new: Option<&NodeData>,
        restore: bool,
        record_metrics: Option<NodeRecordMetrics>,
    ) -> Result<Self, ProjectCommandError> {
        let mut next = self.clone();
        if let Some(row) = new {
            next.max_node_pins = next.max_node_pins.max(row.pins.len());
        }
        if let Some(users) = &mut next.declaration_users
            && record_metrics.is_none()
            && !old.zip(new).is_some_and(|(a, b)| std::ptr::eq(a, b))
        {
            fn possible(n: &NodeData) -> bool {
                n.dynamic_pins
                    .iter()
                    .any(|p| matches!(p.data_type, PinType::LibraryType { .. }))
                    || matches!(
                        &n.property,
                        NodeProperty::Type(PinType::LibraryType { .. })
                            | NodeProperty::Collection(blueprint_definition::CollectionProperty {
                                ty: Some(PinType::LibraryType { .. }),
                                ..
                            })
                    )
                    || matches!(&n.property,NodeProperty::LibraryCall(call) if !call.input_overrides.is_empty()||!call.parameter_overrides.is_empty())
            }
            if old.is_some_and(possible) || new.is_some_and(possible) {
                Arc::make_mut(users).update_nominal(key, old, new)?;
            }
        }
        let overrides = |n: Option<&NodeData>| {
            n.is_some_and(|node|matches!(&node.property,NodeProperty::LibraryCall(c) if !c.input_overrides.is_empty()||!c.parameter_overrides.is_empty()))
        };
        if let Some(users) = &mut next.declaration_users
            && record_metrics.is_none()
            && !old.zip(new).is_some_and(|(a, b)| std::ptr::eq(a, b))
            && (overrides(old) || overrides(new))
        {
            Arc::make_mut(users).update_overrides(old, new)?;
        }
        if let Some(users) = &mut next.declaration_users {
            // Common label/geometry edits preserve this source path and never
            // allocate a new owner or a map branch.
            if users.changed(key, old, new) {
                Arc::make_mut(users).update(key, old, new)?;
            }
        }

        next.work = CollectionEditStats::default();
        macro_rules! put {
            ($field:ident,$key:expr,$value:expr) => {{
                let (root, work) = next.$field.inserted($key, $value);
                next.$field = root;
                next.work = next
                    .work
                    .checked_add(work)
                    .map_err(|_| invalid("identity index work overflow"))?;
            }};
        }
        if old.is_some_and(|o| new.is_some_and(|n| o.id == n.id && o.pins == n.pins)) {
            if !self
                .nodes
                .get(&key.1)
                .is_some_and(|s| s.live && s.owner == key.0)
            {
                return Err(invalid("current node identity index differs"));
            }
            next.replace_parameter_reference_role(
                key,
                old.and_then(parameter_reference_role),
                new.and_then(parameter_reference_role),
            )?;
            if let (Some(old), Some(new)) = (old, new) {
                if !std::ptr::eq(old, new) {
                    if let Some(metric) = record_metrics {
                        next.install_payload(key, metric)?;
                    } else {
                        next.payload(key, new)?;
                    }
                }
            }
            return Ok(next);
        }
        if let Some(old) = old {
            if old.id != key.1
                || !self
                    .nodes
                    .get(&key.1)
                    .is_some_and(|s| s.live && s.owner == key.0)
            {
                return Err(invalid("current node identity index differs"));
            }
            for (index, pin) in old.pins.iter().enumerate() {
                if !self
                    .pins
                    .get(pin)
                    .is_some_and(|s| s.live && s.owner == key && s.index == index)
                {
                    return Err(invalid("current Pin identity index differs"));
                }
                put!(
                    pins,
                    *pin,
                    PinIdentitySlot {
                        owner: key,
                        live: false,
                        index,
                    }
                );
            }
            put!(
                nodes,
                key.1,
                IdentitySlot {
                    owner: key.0,
                    live: false
                }
            );
            next.live_nodes = next
                .live_nodes
                .checked_sub(1)
                .ok_or_else(|| invalid("node count underflow"))?;
            next.live_pins = next
                .live_pins
                .checked_sub(old.pins.len())
                .ok_or_else(|| invalid("Pin count underflow"))?;
        }
        if let Some(new) = new {
            if new.id != key.1 {
                return Err(invalid("replacement node identity differs"));
            }
            if let Some(slot) = next.nodes.get(&key.1) {
                if slot.live || slot.owner != key.0 || (old.is_none() && !restore) {
                    return Err(invalid("fresh node identity already known"));
                }
            }
            let mut seen = BTreeSet::new();
            for (index, pin) in new.pins.iter().enumerate() {
                if !seen.insert(*pin) {
                    return Err(invalid("node duplicates a Pin identity"));
                }
                if let Some(slot) = next.pins.get(pin) {
                    if slot.live || slot.owner != key || (old.is_none() && !restore) {
                        return Err(invalid("fresh Pin identity already known"));
                    }
                }
                put!(
                    pins,
                    *pin,
                    PinIdentitySlot {
                        owner: key,
                        live: true,
                        index,
                    }
                );
            }
            put!(
                nodes,
                key.1,
                IdentitySlot {
                    owner: key.0,
                    live: true
                }
            );
            next.live_nodes = next
                .live_nodes
                .checked_add(1)
                .filter(|n| *n <= DefinitionLimits::default().nodes)
                .ok_or_else(|| invalid("definition node budget exceeded"))?;
            next.live_pins = next
                .live_pins
                .checked_add(new.pins.len())
                .filter(|n| *n <= DefinitionLimits::default().ports)
                .ok_or_else(|| invalid("definition Pin budget exceeded"))?;
        }
        next.replace_parameter_reference_role(
            key,
            old.and_then(parameter_reference_role),
            new.and_then(parameter_reference_role),
        )?;
        if let Some(new) = new {
            if let Some(metric) = record_metrics {
                next.install_payload(key, metric)?;
            } else {
                next.payload(key, new)?;
            }
        }
        Ok(next)
    }
    pub(super) fn payload(&mut self, key: NodeKey, node: &NodeData) -> Result<(), ProjectCommandError> {
        let native = node_budget::native(node, true)?
            .checked_add(std::mem::size_of::<NodeImage>() as u64 + 64)
            .ok_or_else(|| invalid("node payload native overflow"))?;
        let mut fee = NodeRecordMetrics::checked(native, node_budget::compact_node_bytes(node)?)?;
        let mut id_bytes = 0u64;
        let mut label_bytes = 0u64;
        for index in 0..node.pin_count() {
            let pin = node
                .pin(index)
                .ok_or_else(|| invalid("actual Pin text source missing"))?;
            id_bytes = id_bytes
                .checked_add(pin.id.len() as u64)
                .ok_or_else(|| invalid("Pin id text overflow"))?;
            label_bytes = label_bytes
                .checked_add(if pin.label.is_empty() {
                    pin.id.len()
                } else {
                    pin.label.len()
                } as u64)
                .ok_or_else(|| invalid("Pin label text overflow"))?;
        }
        let static_bytes = node.template.pins().iter().try_fold(0u64, |sum, p| {
            sum.checked_add((p.id.len() + p.label.len()) as u64)
                .ok_or_else(|| invalid("static Pin text overflow"))
        })?;
        fee.pin_id_bytes = u32::try_from(id_bytes).map_err(|_| invalid("Pin text metric width"))?;
        fee.pin_label_bytes =
            u32::try_from(label_bytes).map_err(|_| invalid("Pin text metric width"))?;
        fee.static_declaration_bytes =
            u32::try_from(static_bytes).map_err(|_| invalid("Pin text metric width"))?;
        // This is an operation-local raw-record update. Its caller still
        // measures the actual new row and calls set_projection before installing
        // a Working root. Keep the previous projection until that measurement;
        // clearing it to a placeholder would rewrite an otherwise identical
        // metrics slot twice and destroy unchanged-payload Arc sharing.
        if let Some(previous) = self.payloads.get(&key) {
            fee.projection = previous.projection;
        }
        self.install_payload(key, fee)
    }
    pub(super) fn install_payload(
        &mut self,
        key: NodeKey,
        fee: NodeRecordMetrics,
    ) -> Result<(), ProjectCommandError> {
        if self.payloads.get(&key) == Some(&fee) {
            return Ok(());
        }
        let old = self.payloads.get(&key);
        self.pin_id_bytes = self
            .pin_id_bytes
            .checked_sub(old.map_or(0, |m| u64::from(m.pin_id_bytes)))
            .and_then(|n| n.checked_add(u64::from(fee.pin_id_bytes)))
            .ok_or_else(|| invalid("Pin text cache overflow"))?;
        self.pin_label_bytes = self
            .pin_label_bytes
            .checked_sub(old.map_or(0, |m| u64::from(m.pin_label_bytes)))
            .and_then(|n| n.checked_add(u64::from(fee.pin_label_bytes)))
            .ok_or_else(|| invalid("Pin text cache overflow"))?;
        self.static_declaration_bytes = self
            .static_declaration_bytes
            .checked_sub(old.map_or(0, |m| u64::from(m.static_declaration_bytes)))
            .and_then(|n| n.checked_add(u64::from(fee.static_declaration_bytes)))
            .ok_or_else(|| invalid("Pin text cache overflow"))?;
        self.payload_native = self
            .payload_native
            .checked_sub(
                self.payloads
                    .get(&key)
                    .map_or(0, |fee| u64::from(fee.native)),
            )
            .and_then(|n| n.checked_add(u64::from(fee.native)))
            .ok_or_else(|| invalid("node payload cache overflow"))?;
        let (root, work) = self.payloads.inserted(key, fee);
        self.payloads = root;
        self.work = self
            .work
            .checked_add(work)
            .map_err(|_| invalid("payload index work overflow"))?;
        Ok(())
    }
}
