//! NodeIndexes 的节点/引脚增量变更、查询与度量更新方法实现。

use super::*;

impl NodeIndexes {
    pub(in super::super) fn set_projection(
        &mut self,
        key: NodeKey,
        projection: NodeBodyProjection,
    ) -> Result<(), ProjectCommandError> {
        let mut metric = *self
            .payloads
            .get(&key)
            .ok_or_else(|| invalid("projection source record missing"))?;
        if metric.projection == projection {
            return Ok(());
        }
        metric.projection = projection;
        let (root, work) = self.payloads.inserted(key, metric);
        self.payloads = root;
        self.work = self
            .work
            .checked_add(work)
            .map_err(|_| invalid("projection index work overflow"))?;
        Ok(())
    }
    pub(in super::super) fn record_metrics(&self, key: NodeKey) -> Option<NodeRecordMetrics> {
        self.payloads.get(&key).copied()
    }
    pub(in super::super) fn wire_references(
        &self,
        graph: GraphId,
        removed: &[&ConnectionData],
        inserted: Option<&ConnectionData>,
        routes: &[WireRoute],
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        let mut next = self.clone();
        next.work = CollectionEditStats::default();
        let mut adjust = |edge: &ConnectionData, adding: bool| -> Result<(), ProjectCommandError> {
            for node in [edge.from_node, edge.to_node] {
                let key = (graph, node);
                let old = next.references.get(&key).copied().unwrap_or(0);
                let count = if adding {
                    old.checked_add(1)
                } else {
                    old.checked_sub(1)
                }
                .ok_or_else(|| invalid("wire node reference count overflow"))?;
                let (root, work) = if count == 0 {
                    next.references.removed(&key)
                } else {
                    next.references.inserted(key, count)
                };
                next.references = root;
                next.work = next
                    .work
                    .checked_add(work)
                    .map_err(|_| invalid("wire references work overflow"))?;
            }
            Ok(())
        };
        for edge in removed {
            adjust(edge, reverse)?;
        }
        for route in routes {
            adjust(&route.connection, reverse)?;
        }
        if let Some(edge) = inserted {
            adjust(edge, !reverse)?;
        }
        Ok(next)
    }
    pub(in super::super) fn edit_work(&self) -> CollectionEditStats {
        self.work
    }
    pub(in super::super) fn reference_count(&self, key: NodeKey) -> usize {
        self.references.get(&key).copied().unwrap_or(0)
    }
    pub(in super::super) fn has_known_node(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some()
    }
    pub(in super::super) fn known_pins_len(&self) -> usize {
        self.pins.len()
    }
    pub(in super::super) fn has_known_row(&self, raw: cell_id::CellId) -> bool {
        self.nodes.get(&NodeId::from_raw(raw)).is_some()
            || self.pins.get(&BlueprintPinId::from_raw(raw)).is_some()
    }
    pub(in super::super) fn has_known_pin(&self, pin: BlueprintPinId) -> bool {
        self.pins.get(&pin).is_some()
    }
    pub(in super::super) fn live_pin_position(&self, key: NodeKey, pin: BlueprintPinId) -> Option<usize> {
        let slot = self.pins.get(&pin)?;
        (slot.live && slot.owner == key).then_some(slot.index)
    }
    pub(in super::super) fn reference_paths_upper(
        &self,
        updates: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        wire_state::map_edit_upper(&self.references, updates)
    }
    pub(in super::super) fn presentation_count(&self, graph: GraphId) -> Option<usize> {
        self.presentations.get(&graph).copied()
    }
    pub(in super::super) fn add_empty_graph(&mut self, graph: GraphId) -> Result<(), ProjectCommandError> {
        if self.presentations.get(&graph).is_some() || self.function_graphs.get(&graph).is_some() {
            return Err(invalid("graph indexes already exist"));
        }
        self.presentations = self.presentations.inserted(graph, 0).0;
        self.function_graphs = self.function_graphs.inserted(graph, false).0;
        Ok(())
    }
    pub(in super::super) fn set_function_entry(
        &mut self,
        graph: GraphId,
        present: bool,
    ) -> Result<(), ProjectCommandError> {
        if self.function_graphs.get(&graph) != Some(&!present) {
            return Err(invalid("function entry inventory differs"));
        }
        self.function_graphs = self.function_graphs.inserted(graph, present).0;
        Ok(())
    }
    pub(in super::super) fn is_function_graph(&self, graph: GraphId) -> bool {
        self.function_graphs.get(&graph).copied().unwrap_or(false)
    }
    pub(in super::super) fn group_pin_references<'a>(
        &self,
        graph: GraphId,
        rows: impl IntoIterator<
            Item = (
                Option<&'a [blueprint_definition::GroupPin]>,
                Option<&'a [blueprint_definition::GroupPin]>,
            ),
        >,
    ) -> Result<Self, ProjectCommandError> {
        let mut next = self.clone();
        next.work = CollectionEditStats::default();
        for (before, after) in rows {
            for (pins, adding) in [(before.unwrap_or(&[]), false), (after.unwrap_or(&[]), true)] {
                for pin in pins {
                    let key = (graph, pin.node);
                    let old = next.references.get(&key).copied().unwrap_or(0);
                    let count = if adding {
                        old.checked_add(1)
                    } else {
                        old.checked_sub(1)
                    }
                    .ok_or_else(|| invalid("group Pin node reference count overflow"))?;
                    let (root, work) = if count == 0 {
                        next.references.removed(&key)
                    } else {
                        next.references.inserted(key, count)
                    };
                    next.references = root;
                    next.work = next
                        .work
                        .checked_add(work)
                        .map_err(|_| invalid("group Pin reference work overflow"))?;
                }
            }
        }
        Ok(next)
    }
    pub(in super::super) fn live_count(&self) -> usize {
        self.live_nodes
    }
    pub(in super::super) fn live_pin_count(&self) -> usize {
        self.live_pins
    }
    pub(in super::super) fn known_count(&self) -> usize {
        self.nodes.len()
    }
    pub(in super::super) fn identity_lookup_height(&self) -> usize {
        self.nodes.height().max(self.pins.height())
    }
    pub(in super::super) fn pin_shape_identity_paths_upper(
        &self,
        graph: GraphId,
        old_pins: usize,
        new_pins: usize,
        pins_changed: bool,
        presentation_changed: bool,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        // A successful replacement preserves the live Node ID. With new Pin
        // identities it retires the exact old slots and puts the new slots,
        // which can be fresh or already known. Both record metric updates
        // overwrite the current key and never grow that tree.
        let mut paths =
            wire_state::map_operations_upper(&self.nodes, 0, usize::from(pins_changed) * 2, 0)?;
        for part in [
            wire_state::map_operations_upper(
                &self.pins,
                if pins_changed { new_pins } else { 0 },
                if pins_changed { old_pins } else { 0 },
                0,
            )?,
            wire_state::map_operations_upper(&self.payloads, 0, 2, 0)?,
            if presentation_changed {
                self.presentation_path_upper(graph)?
            } else {
                Default::default()
            },
            self.parameter_consumer_paths_upper(2)?,
        ] {
            paths = paths
                .checked_add(part)
                .map_err(|_| invalid("PinShape identity paths overflow"))?;
        }
        Ok(paths)
    }

    pub(in super::super) fn delete_identity_paths_upper(
        &self,
        nodes: usize,
        pins: usize,
        presentations: usize,
        parameter_roles: usize,
        reverse: bool,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let mut upper = wire_state::map_operations_upper(
            &self.nodes,
            if reverse { nodes } else { 0 },
            nodes,
            0,
        )?;
        for part in [
            wire_state::map_operations_upper(&self.pins, if reverse { pins } else { 0 }, pins, 0)?,
            wire_state::map_operations_upper(&self.presentations, 0, presentations, 0)?,
            // Cold restoration installs raw payload metrics then the measured
            // projection. Retained metrics may already match and share a slot.
            wire_state::map_operations_upper(
                &self.payloads,
                if reverse { nodes } else { 0 },
                if reverse {
                    nodes
                        .checked_mul(2)
                        .ok_or_else(|| invalid("restore payload count overflow"))?
                } else {
                    0
                },
                0,
            )?,
            self.parameter_consumer_paths_upper(parameter_roles)?,
        ] {
            upper = upper
                .checked_add(part)
                .map_err(|_| invalid("delete identity paths overflow"))?;
        }
        Ok(upper)
    }
    pub(in super::super) fn node_payload(&self, key: NodeKey) -> Option<u64> {
        self.payloads.get(&key).map(|fee| u64::from(fee.native))
    }
    pub(in super::super) fn node_compact_bytes(&self, key: NodeKey) -> Option<usize> {
        self.payloads
            .get(&key)
            .map(|metrics| metrics.compact_bytes.get() as usize)
    }
    #[cfg(test)]
    pub(in super::super) fn payload_fee(&self, key: NodeKey) -> Option<NodeRecordMetrics> {
        self.payloads.get(&key).copied()
    }
    #[cfg(test)]
    pub(in super::super) fn shares_payload_root(&self, other: &Self) -> bool {
        self.payloads.shares_root(&other.payloads)
    }
    pub(in super::super) fn pin_text_totals(&self) -> (u64, u64, u64) {
        (
            self.pin_id_bytes,
            self.pin_label_bytes,
            self.static_declaration_bytes,
        )
    }
    pub(in super::super) fn payload_native(&self) -> u64 {
        self.payload_native
    }
    pub(in super::super) fn retained_native(&self) -> Result<u64, ProjectCommandError> {
        node_budget::sum(&[
            self.payload_native,
            self.declaration_users
                .as_ref()
                .map(|r| r.retained())
                .transpose()?
                .unwrap_or(0),
            node_budget::map::<NodeId, IdentitySlot<GraphId>>(self.nodes.len())?,
            node_budget::map::<BlueprintPinId, PinIdentitySlot>(self.pins.len())?,
            node_budget::map::<NodeKey, usize>(self.references.len())?,
            node_budget::map::<(GraphId, crate::PortId), ParameterConsumers>(
                self.parameter_consumers.len(),
            )?,
            self.parameter_consumers_nested_native,
            node_budget::map::<GraphId, bool>(self.function_graphs.len())?,
            node_budget::map::<GraphId, usize>(self.presentations.len())?,
            node_budget::map::<NodeKey, db::BlobId>(self.insertions.len())?,
            node_budget::map::<NodeKey, NodeRecordMetrics>(self.payloads.len())?,
        ])
    }
    pub(in super::super) fn insertion_paths_upper(
        &self,
        graph: GraphId,
        pins: usize,
        presentation: bool,
        key: Option<NodeKey>,
        reverse: bool,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        use blueprint_definition::author_collections::CollectionAllocationUpper as Upper;
        let mut upper = Upper::default();
        let mut add = |part: Result<
            Upper,
            blueprint_definition::author_collections::CollectionError,
        >|
         -> Result<(), ProjectCommandError> {
            upper = upper
                .checked_add(part.map_err(|_| invalid("identity allocation query invalid"))?)
                .map_err(|_| invalid("identity allocation sum overflow"))?;
            Ok(())
        };
        if reverse {
            let key = key.ok_or_else(|| invalid("inverse identity key missing"))?;
            add(self.nodes.replace_value_upper(&key.1))?;
            // Retired IDs retain their existing per-Pin owner slots. All Pins
            // of this node are current and cannot move to another graph.
            for _ in 0..pins {
                add(self.pins.insert_value_upper())?;
            }
            if self.insertions.get(&key).is_some() {
                add(self.insertions.replace_value_upper(&key))?;
            } else {
                add(self.insertions.insert_value_upper())?;
            }
        } else {
            add(self.nodes.insert_value_upper())?;
            add(self.pins.insert_values_upper(pins))?;
            add(self.payloads.insert_value_upper())?;
            if let Some(key) = key.filter(|key| self.insertions.get(key).is_some()) {
                add(self.insertions.replace_value_upper(&key))?;
            } else {
                add(self.insertions.insert_value_upper())?;
            }
        }
        if presentation {
            add(self.presentations.replace_value_upper(&graph))?;
        }
        upper
            .checked_add(self.parameter_consumer_paths_upper(2)?)
            .map_err(|_| invalid("identity plus parameter consumer paths overflow"))
    }
    pub(in super::super) fn payload_path_upper(
        &self,
        key: NodeKey,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        self.payloads
            .replace_value_upper(&key)
            .map_err(|_| invalid("payload path source missing"))
    }
    pub(in super::super) fn existing_field_paths_upper(
        &self,
        pins: usize,
    ) -> Result<u64, ProjectCommandError> {
        let known = self.nodes.len().max(self.pins.len()).max(1) as u64;
        let log = 64 - (known + 1).leading_zeros() as u64;
        let height = log
            .checked_mul(2)
            .and_then(|n| n.checked_add(2))
            .ok_or_else(|| invalid("identity path height overflow"))?;
        let ordinary = (pins as u64)
            .checked_add(12)
            .and_then(|n| n.checked_mul(height))
            .and_then(|n| n.checked_mul(256))
            .ok_or_else(|| invalid("identity path bound overflow"))?;
        ordinary
            .checked_add(self.parameter_consumer_paths_upper(2)?.staged_shallow_bytes)
            .ok_or_else(|| invalid("identity and consumer path bound overflow"))
    }
    pub(in super::super) fn presentation_path_upper(
        &self,
        graph: GraphId,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        // update_presentation first requires this graph's existing count, even
        // for a node with no prior presentation. The map key never gets added.
        self.presentations
            .replace_value_upper(&graph)
            .map_err(|_| invalid("move graph presentation path missing"))
    }
    pub(in super::super) fn update_presentation(
        &mut self,
        graph: GraphId,
        old: bool,
        new: bool,
    ) -> Result<(), ProjectCommandError> {
        if old == new {
            return Ok(());
        }
        let count = self
            .presentations
            .get(&graph)
            .copied()
            .ok_or_else(|| invalid("graph presentation index missing"))?;
        let count = count
            .checked_sub(usize::from(old))
            .and_then(|n| n.checked_add(usize::from(new)))
            .ok_or_else(|| invalid("presentation count overflow"))?;
        let (root, work) = self.presentations.inserted(graph, count);
        self.presentations = root;
        self.work = self
            .work
            .checked_add(work)
            .map_err(|_| invalid("presentation index work overflow"))?;
        Ok(())
    }
    pub(super) fn bind_insert(&mut self, key: NodeKey, digest: db::BlobId) -> Result<(), ProjectCommandError> {
        let (root, work) = self.insertions.inserted(key, digest);
        self.insertions = root;
        self.work = self
            .work
            .checked_add(work)
            .map_err(|_| invalid("insert binding index work overflow"))?;
        Ok(())
    }
    pub(in super::super) fn work(&self) -> CollectionEditStats {
        self.work
    }
    // Existing full topology transitions already validate the complete before/after
    // closure. Rebuild their current indexes, retaining resident retired identities.
    pub(in super::super) fn retain_known_from(&mut self, previous: &Self) -> Result<(), ProjectCommandError> {
        for (id, slot) in previous.nodes.iter() {
            if let Some(current) = self.nodes.get(id) {
                if current.owner != slot.owner {
                    return Err(invalid("node identity changed owning graph"));
                }
            } else {
                self.nodes = self
                    .nodes
                    .inserted(
                        *id,
                        IdentitySlot {
                            owner: slot.owner,
                            live: false,
                        },
                    )
                    .0;
            }
        }
        for (id, slot) in previous.pins.iter() {
            if let Some(current) = self.pins.get(id) {
                if current.owner != slot.owner {
                    return Err(invalid("Pin identity changed owning node"));
                }
            } else {
                self.pins = self
                    .pins
                    .inserted(
                        *id,
                        PinIdentitySlot {
                            owner: slot.owner,
                            live: false,
                            index: slot.index,
                        },
                    )
                    .0;
            }
        }
        for (key, digest) in previous.insertions.iter() {
            self.insertions = self.insertions.inserted(*key, *digest).0;
        }
        Ok(())
    }
}

