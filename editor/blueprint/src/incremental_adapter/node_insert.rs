//! Standalone current-protocol node insertion. Only stable identities enter wire;
//! current order is the stable NodeId link root, including after canonical reopen.
use super::ordered_members::MemberStatus;
use super::*;

#[derive(Clone)]
struct IdentitySlot<T> {
    owner: T,
    live: bool,
}
#[derive(Clone)]
struct PinIdentitySlot {
    owner: NodeKey,
    live: bool,
    index: usize,
}
const _: () = {
    assert!(std::mem::size_of::<PinIdentitySlot>() >= std::mem::size_of::<IdentitySlot<NodeKey>>());
};
/// Extra shallow Pin-value bytes relative to the pre-B2 owner/live inventory.
/// Used explicitly in cold allocation preflight; actual map owner queries use
/// PinIdentitySlot directly on every real Pin mutation.
pub(super) fn pin_position_slot_growth() -> u64 {
    (std::mem::size_of::<PinIdentitySlot>() - std::mem::size_of::<IdentitySlot<NodeKey>>()) as u64
}
/// One new cold Pin identity, using the owning slot and persistent map layout.
pub(super) fn pin_identity_entry_upper() -> Result<u64, ProjectCommandError> {
    node_budget::map::<BlueprintPinId, PinIdentitySlot>(1)
}
type ParameterConsumers = PersistentAuthorMap<NodeId, ()>;
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ParameterConsumerSummary {
    pub(super) count: u64,
    pub(super) height: usize,
    pub(super) native: u64,
    pub(super) lookup_work: u64,
}
/// One current reference-role consumer can own at most one outer port row and
/// one nested NodeId entry. Cold callers multiply actual source NodeData count.
pub(super) fn parameter_consumer_entry_upper() -> Result<u64, ProjectCommandError> {
    node_budget::sum(&[
        node_budget::map::<(GraphId, crate::PortId), ParameterConsumers>(1)?,
        node_budget::map::<NodeId, ()>(1)?,
    ])
}
pub(super) fn parameter_consumer_cold_paths_upper(
    nodes: usize,
) -> Result<blueprint_definition::author_collections::CollectionAllocationUpper, ProjectCommandError>
{
    wire_state::map_operations_at::<(GraphId, crate::PortId), ParameterConsumers>(
        0, 0, nodes, 0, 0,
    )?
    .checked_add(wire_state::map_operations_at::<NodeId, ()>(
        0, 0, nodes, 0, 0,
    )?)
    .map_err(|_| invalid("cold parameter consumer COW upper overflow"))
}
fn parameter_reference_role(node: &NodeData) -> Option<crate::PortId> {
    match &node.property {
        NodeProperty::Parameter(Some(port)) => Some(*port),
        _ => None,
    }
}
/// 当前NodeData的派生数字；不包含presentation或任何业务节点名称。
/// cold与所有record替换共用payload入口，Move可复用同一正文metrics。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NodeRecordMetrics {
    pub(super) native: u32,
    pub(super) compact_bytes: std::num::NonZeroU32,
    pub(super) projection: NodeBodyProjection,
    pin_id_bytes: u32,
    pin_label_bytes: u32,
    static_declaration_bytes: u32,
}
/// Actual semantic body only. Geometry always comes from the current image.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct NodeBodyProjection {
    pub(super) body_native: u32,
    pub(super) body_compact: u32,
    pub(super) geometry_native: u32,
    pub(super) label_compact: u32,
    pub(super) title_value_compact: u32,
    pub(super) enabled_value_compact: u32,
    pub(super) state_enabled_compact: u32,
    pub(super) row_work: u32,
    pub(super) row_temporary: u32,
    pub(super) eligibility_work: u32,
    pub(super) eligibility_temporary: u32,
}
impl NodeBodyProjection {
    pub(super) fn checked(
        m: crate::node_row_source::NodeRowMetrics,
    ) -> Result<Self, ProjectCommandError> {
        let n = |value| {
            u32::try_from(value).map_err(|_| invalid("node body metric exceeds document bound"))
        };
        Ok(Self {
            body_native: n(m.body_native_bytes)?,
            body_compact: n(m.body_compact_bytes)?,
            geometry_native: n(m
                .native_bytes
                .checked_sub(m.body_native_bytes)
                .ok_or_else(|| invalid("row geometry metric underflow"))?)?,
            label_compact: n(m.label_compact_bytes)?,
            title_value_compact: n(m.title_value_compact_bytes)?,
            enabled_value_compact: n(m.enabled_value_compact_bytes)?,
            state_enabled_compact: n(m.state_enabled_compact_bytes)?,
            row_work: n(m.work_units)?,
            row_temporary: n(m.temporary_bytes)?,
            eligibility_work: n(m.eligibility_work_units)?,
            eligibility_temporary: n(m.eligibility_temporary_bytes)?,
        })
    }
}
impl NodeRecordMetrics {
    fn checked(
        native: u64,
        compact_bytes: std::num::NonZeroU32,
    ) -> Result<Self, ProjectCommandError> {
        // The typed-root limit follows the shared Project Cold Resident cap.
        // Canonical bodies remain bounded at 32 MiB. Keep the checked u32 conversion.
        Ok(Self {
            native: u32::try_from(native).map_err(|_| {
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "node native fee exceeds representable root bound",
                )
            })?,
            compact_bytes,
            projection: NodeBodyProjection::default(),
            pin_id_bytes: 0,
            pin_label_bytes: 0,
            static_declaration_bytes: 0,
        })
    }
}

const _: () = {
    assert!(
        std::mem::size_of::<NodeRecordMetrics>()
            == 2 * std::mem::size_of::<u32>()
                + std::mem::size_of::<NodeBodyProjection>()
                + 3 * std::mem::size_of::<u32>()
    );
    assert!(std::mem::align_of::<NodeRecordMetrics>() <= std::mem::align_of::<u64>());
};
#[derive(Clone, Default)]
pub(super) struct NodeIndexes {
    pub(super) declaration_users: Option<Arc<super::definition_node_users::NodeUsers>>,
    nodes: PersistentAuthorMap<NodeId, IdentitySlot<GraphId>>,
    pins: PersistentAuthorMap<BlueprintPinId, PinIdentitySlot>,
    references: PersistentAuthorMap<NodeKey, usize>,
    parameter_consumers: PersistentAuthorMap<(GraphId, crate::PortId), ParameterConsumers>,
    parameter_consumers_nested_native: u64,
    max_parameter_consumer_height: usize,
    max_parameter_consumer_len: usize,
    function_graphs: PersistentAuthorMap<GraphId, bool>,
    presentations: PersistentAuthorMap<GraphId, usize>,
    insertions: PersistentAuthorMap<NodeKey, db::BlobId>,
    live_nodes: usize,
    live_pins: usize,
    pub(super) max_node_pins: usize,
    work: CollectionEditStats,
    payloads: PersistentAuthorMap<NodeKey, NodeRecordMetrics>,
    payload_native: u64,
    pin_id_bytes: u64,
    pin_label_bytes: u64,
    static_declaration_bytes: u64,
}
impl NodeIndexes {
    pub(super) fn known_nodes(&self) -> impl Iterator<Item = (NodeId, GraphId, bool)> {
        self.nodes
            .iter()
            .map(|(id, slot)| (*id, slot.owner, slot.live))
    }
    pub(super) fn known_pins(
        &self,
    ) -> impl Iterator<Item = (BlueprintPinId, GraphId, NodeId, bool, usize)> {
        self.pins
            .iter()
            .map(|(id, slot)| (*id, slot.owner.0, slot.owner.1, slot.live, slot.index))
    }
    pub(super) fn accepted_insert_proofs(
        &self,
    ) -> impl Iterator<Item = (GraphId, NodeId, db::BlobId)> {
        self.insertions
            .iter()
            .map(|(key, digest)| (key.0, key.1, *digest))
    }
    /// A role change is sourced exclusively from actual old/new NodeProperty,
    /// not the template name or payload-declared counters. All Working mutation
    /// paths reach this through replaced_using_metrics, including cold and undo.
    fn replace_parameter_reference_role(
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
    pub(super) fn visit_parameter_consumers(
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
    pub(super) fn parameter_consumer_summary(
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
            native: node_budget::map::<NodeId, ()>(count)?,
            lookup_work,
        })
    }
    pub(super) fn parameter_consumer_paths_upper(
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
    pub(super) fn attachment_references(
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
    pub(super) fn cold(definition: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        Self::cold_for(definition, false)
    }
    pub(super) fn cold_for(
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
    fn reference(&mut self, key: NodeKey) -> Result<(), ProjectCommandError> {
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
    pub(super) fn replaced(
        &self,
        key: NodeKey,
        old: Option<&NodeData>,
        new: Option<&NodeData>,
        restore: bool,
    ) -> Result<Self, ProjectCommandError> {
        self.replaced_using_metrics(key, old, new, restore, None)
    }
    pub(super) fn replaced_using_metrics(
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
    fn payload(&mut self, key: NodeKey, node: &NodeData) -> Result<(), ProjectCommandError> {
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
    fn install_payload(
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
    pub(super) fn set_projection(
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
    pub(super) fn record_metrics(&self, key: NodeKey) -> Option<NodeRecordMetrics> {
        self.payloads.get(&key).copied()
    }
    pub(super) fn wire_references(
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
    pub(super) fn edit_work(&self) -> CollectionEditStats {
        self.work
    }
    pub(super) fn reference_count(&self, key: NodeKey) -> usize {
        self.references.get(&key).copied().unwrap_or(0)
    }
    pub(super) fn has_known_node(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some()
    }
    pub(super) fn known_pins_len(&self) -> usize {
        self.pins.len()
    }
    pub(super) fn has_known_row(&self, raw: cell_id::CellId) -> bool {
        self.nodes.get(&NodeId::from_raw(raw)).is_some()
            || self.pins.get(&BlueprintPinId::from_raw(raw)).is_some()
    }
    pub(super) fn has_known_pin(&self, pin: BlueprintPinId) -> bool {
        self.pins.get(&pin).is_some()
    }
    pub(super) fn live_pin_position(&self, key: NodeKey, pin: BlueprintPinId) -> Option<usize> {
        let slot = self.pins.get(&pin)?;
        (slot.live && slot.owner == key).then_some(slot.index)
    }
    pub(super) fn reference_paths_upper(
        &self,
        updates: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        wire_state::map_edit_upper(&self.references, updates)
    }
    pub(super) fn presentation_count(&self, graph: GraphId) -> Option<usize> {
        self.presentations.get(&graph).copied()
    }
    pub(super) fn add_empty_graph(&mut self, graph: GraphId) -> Result<(), ProjectCommandError> {
        if self.presentations.get(&graph).is_some() || self.function_graphs.get(&graph).is_some() {
            return Err(invalid("graph indexes already exist"));
        }
        self.presentations = self.presentations.inserted(graph, 0).0;
        self.function_graphs = self.function_graphs.inserted(graph, false).0;
        Ok(())
    }
    pub(super) fn set_function_entry(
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
    pub(super) fn is_function_graph(&self, graph: GraphId) -> bool {
        self.function_graphs.get(&graph).copied().unwrap_or(false)
    }
    pub(super) fn group_pin_references<'a>(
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
    pub(super) fn live_count(&self) -> usize {
        self.live_nodes
    }
    pub(super) fn live_pin_count(&self) -> usize {
        self.live_pins
    }
    pub(super) fn known_count(&self) -> usize {
        self.nodes.len()
    }
    pub(super) fn identity_lookup_height(&self) -> usize {
        self.nodes.height().max(self.pins.height())
    }
    pub(super) fn pin_shape_identity_paths_upper(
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

    pub(super) fn delete_identity_paths_upper(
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
    pub(super) fn node_payload(&self, key: NodeKey) -> Option<u64> {
        self.payloads.get(&key).map(|fee| u64::from(fee.native))
    }
    pub(super) fn node_compact_bytes(&self, key: NodeKey) -> Option<usize> {
        self.payloads
            .get(&key)
            .map(|metrics| metrics.compact_bytes.get() as usize)
    }
    #[cfg(test)]
    pub(super) fn payload_fee(&self, key: NodeKey) -> Option<NodeRecordMetrics> {
        self.payloads.get(&key).copied()
    }
    #[cfg(test)]
    pub(super) fn shares_payload_root(&self, other: &Self) -> bool {
        self.payloads.shares_root(&other.payloads)
    }
    pub(super) fn pin_text_totals(&self) -> (u64, u64, u64) {
        (
            self.pin_id_bytes,
            self.pin_label_bytes,
            self.static_declaration_bytes,
        )
    }
    pub(super) fn payload_native(&self) -> u64 {
        self.payload_native
    }
    pub(super) fn retained_native(&self) -> Result<u64, ProjectCommandError> {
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
    pub(super) fn insertion_paths_upper(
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
    pub(super) fn payload_path_upper(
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
    pub(super) fn existing_field_paths_upper(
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
    pub(super) fn presentation_path_upper(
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
    pub(super) fn update_presentation(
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
    fn bind_insert(&mut self, key: NodeKey, digest: db::BlobId) -> Result<(), ProjectCommandError> {
        let (root, work) = self.insertions.inserted(key, digest);
        self.insertions = root;
        self.work = self
            .work
            .checked_add(work)
            .map_err(|_| invalid("insert binding index work overflow"))?;
        Ok(())
    }
    pub(super) fn work(&self) -> CollectionEditStats {
        self.work
    }
    // Existing full topology transitions already validate the complete before/after
    // closure. Rebuild their current indexes, retaining resident retired identities.
    pub(super) fn retain_known_from(&mut self, previous: &Self) -> Result<(), ProjectCommandError> {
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

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NodeCreateBirth {
    pub(crate) command_id: cell_project::ProjectCommandId,
    pub(crate) source_cursor: cell_project::ProjectEditCursor,
}
impl NodeCreateBirth {
    pub(crate) fn from_context(context: &cell_project::ProjectDomainPrepareContext) -> Self {
        Self {
            command_id: context.command_id(),
            source_cursor: context.source_cursor(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NodeInsert {
    schema_version: u32,
    asset: AssetId,
    graph: SemanticRef,
    node_insert: InsertImage,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InsertImage {
    birth: NodeCreateBirth,
    request: SemanticActionRequest,
    node: NodeData,
    presentation: Option<NodePresentation>,
    before_count: usize,
    previous: Option<NodeId>,
}
impl NodeInsert {
    fn target(&self) -> Result<GraphTarget, ProjectCommandError> {
        let (owner, target) = parse_graph_target(&self.graph)
            .ok_or_else(|| invalid("insert requires complete graph Ref"))?;
        if owner != self.asset.into_raw() {
            return Err(invalid("insert owner differs"));
        }
        Ok(target)
    }
    fn validate(&self, asset: AssetId) -> Result<(), ProjectCommandError> {
        if self.schema_version != 1 || self.asset != asset || json_len(self) > MAX_MOVE_DELTA_BYTES
        {
            return Err(invalid("insert identity/version/budget differs"));
        }
        let request = &self.node_insert.request;
        if request.target != self.graph
            || !matches!(
                request.operation.as_str(),
                "blueprint.node_create" | "blueprint.library_call_create"
            )
            || request.expected_revision.is_none()
            || request.dry_run
        {
            return Err(invalid("insert request binding differs"));
        }
        self.target()?;
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let node = &self.node_insert.node;
        if node.id != crate::project_adapter::confirmed_create_id(request, &self.node_insert.birth)?
        {
            return Err(invalid("insert deterministic birth differs"));
        }
        // Source-independent codec validation never authorizes a default or SDK
        // body. Both accepted transition and cold replay reconstruct it below
        // against the owning retained imports and the same semantic plan.
        node.validate().map_err(|e| invalid(e.to_string()))?;
        if self.node_insert.before_count >= DefinitionLimits::default().nodes
            || (self.node_insert.before_count == 0) != self.node_insert.previous.is_none()
            || self.node_insert.previous == Some(node.id)
        {
            return Err(invalid("insert stable order anchor differs"));
        }
        Ok(())
    }
}
/// Only the standalone Project Adapter calls this decoder. Embedded/Library
/// generic validation rejects node_insert instead of expanding their capabilities.
pub(crate) fn validate_persisted(
    asset: AssetId,
    delta: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    if json_len(delta) > MAX_MOVE_DELTA_BYTES {
        return Err(invalid("insert delta exceeds budget"));
    }
    let insert: NodeInsert =
        serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
    insert.validate(asset)
}

impl Working {
    pub(super) fn existing_member_paths_upper(
        &self,
        key: NodeKey,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let members = self
            .node_tables
            .get(&key.0)
            .ok_or_else(|| invalid("field graph missing"))?;
        let member = members
            .replace_upper(&key.1)
            .map_err(|_| invalid("field member path missing"))?;
        let graph = self
            .node_tables
            .replace_value_upper(&key.0)
            .map_err(|_| invalid("field graph path missing"))?;
        member
            .checked_add(graph)
            .map_err(|_| invalid("field member paths overflow"))
    }

    pub(super) fn common_field_paths_upper(
        &self,
        key: NodeKey,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let upper = self
            .indexes()
            .payload_path_upper(key)?
            .checked_add(self.existing_member_paths_upper(key)?)
            .map_err(|_| invalid("public record paths overflow"))?;
        let insert = if self.changed_nodes.get(&key).is_some() {
            self.changed_nodes.replace_value_upper(&key)
        } else {
            self.changed_nodes.insert_value_upper()
        }
        .map_err(|_| invalid("public dirty path invalid"))?;
        let remove = self
            .changed_nodes
            .remove_upper(&key)
            .map_err(|_| invalid("public dirty removal invalid"))?;
        upper
            .checked_add(
                if insert.staged_shallow_bytes >= remove.staged_shallow_bytes {
                    insert
                } else {
                    remove
                },
            )
            .map_err(|_| invalid("public dirty path overflow"))
    }
    pub(super) fn sequence_scalar_paths_upper(
        &self,
        graph: GraphId,
        prior: usize,
    ) -> Result<u64, ProjectCommandError> {
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("sequence scalar graph missing"))?;
        let grown = |height: usize, len: usize| {
            height
                .checked_add(prior)
                .zip(len.checked_add(prior))
                .ok_or_else(|| invalid("sequence scalar path growth overflow"))
        };
        let (height, len) = grown(members.lookup_height(), members.slot_count())?;
        let member = wire_state::map_operations_at::<
            NodeId,
            ordered_members::Slot<NodeId, NodeImage>,
        >(height, len, 0, 1, 0)?;
        let graph = self
            .node_tables
            .replace_value_upper(&graph)
            .map_err(|_| invalid("sequence scalar owner path missing"))?;
        let payloads = &self.indexes().payloads;
        let (height, len) = grown(payloads.height(), payloads.len())?;
        // Normally a public-field edit substitutes its cached metric. A
        // missing projection can first refresh the payload and then install
        // the projection on that same metric key.
        let metric =
            wire_state::map_operations_at::<NodeKey, NodeRecordMetrics>(height, len, 0, 2, 0)?;
        let (height, len) = grown(self.changed_nodes.height(), self.changed_nodes.len())?;
        let insert = wire_state::map_operations_at::<NodeKey, ()>(height, len, 1, 0, 0)?;
        let remove = wire_state::map_operations_at::<NodeKey, ()>(height, len, 0, 0, 1)?;
        node_budget::sum(&[
            member.retained_shallow_bytes,
            graph.retained_shallow_bytes,
            metric.retained_shallow_bytes,
            insert
                .retained_shallow_bytes
                .max(remove.retained_shallow_bytes),
            node_budget::caller_arc_shallow::<NodeImage>()?,
            node_budget::caller_arc_shallow::<NodeData>()?,
            node_budget::caller_arc_shallow::<Working>()?,
        ])
    }
    pub(super) fn sequence_insert_paths_upper(
        &self,
        graph: GraphId,
        prior_steps: usize,
        prior_pins: usize,
        pins: usize,
        presentation: bool,
        parameter: Option<PortId>,
        reverse: bool,
    ) -> Result<u64, ProjectCommandError> {
        fn extent(
            height: usize,
            len: usize,
            growth: usize,
        ) -> Result<(usize, usize), ProjectCommandError> {
            height
                .checked_add(growth)
                .zip(len.checked_add(growth))
                .ok_or_else(|| invalid("sequence insertion path growth overflow"))
        }
        fn paths<K, V>(
            map: &PersistentAuthorMap<K, V>,
            growth: usize,
            inserts: usize,
            replaces: usize,
            removes: usize,
        ) -> Result<u64, ProjectCommandError> {
            let (height, len) = extent(map.height(), map.len(), growth)?;
            Ok(
                wire_state::map_operations_at::<K, V>(height, len, inserts, replaces, removes)?
                    .retained_shallow_bytes,
            )
        }
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("sequence insertion graph missing"))?;
        let (height, len) = extent(members.lookup_height(), members.slot_count(), prior_steps)?;
        let birth = usize::from(!reverse);
        let retirement = usize::from(reverse);
        // A valid NodeInsert addresses the tail. It mutates its own slot
        // and at most the immediately preceding live slot.
        let member = wire_state::map_operations_at::<
            NodeId,
            ordered_members::Slot<NodeId, NodeImage>,
        >(height, len, birth, 1 + retirement, 0)?
        .retained_shallow_bytes;
        let indexes = self.indexes();
        let graph_path = self
            .node_tables
            .replace_value_upper(&graph)
            .map_err(|_| invalid("sequence insertion owner path missing"))?
            .retained_shallow_bytes;
        let presentation = if presentation {
            indexes
                .presentation_path_upper(graph)?
                .retained_shallow_bytes
        } else {
            0
        };
        let parameter = if let Some(port) = parameter {
            let inner = indexes.parameter_consumers.get(&(graph, port));
            let (height, len) = extent(
                inner.map_or(0, |m| m.height()),
                inner.map_or(0, |m| m.len()),
                prior_steps,
            )?;
            let inner =
                wire_state::map_operations_at::<NodeId, ()>(height, len, birth, 0, retirement)?
                    .retained_shallow_bytes;
            let outer = paths(&indexes.parameter_consumers, prior_steps, 1, 0, retirement)?;
            node_budget::sum(&[inner, outer])?
        } else {
            0
        };
        // Reverse keeps the previously retained node body, payload metric
        // and retired identities. Only their live membership changes.
        node_budget::sum(&[
            member,
            graph_path,
            paths(&indexes.nodes, prior_steps, birth, retirement, 0)?,
            paths(
                &indexes.pins,
                prior_pins,
                birth * pins,
                retirement * pins,
                0,
            )?,
            paths(&indexes.payloads, prior_steps, birth, birth, 0)?,
            paths(&indexes.insertions, prior_steps, 1, 0, 0)?,
            paths(&self.changed_nodes, prior_steps, 1, 0, 0)?.max(paths(
                &self.changed_nodes,
                prior_steps,
                0,
                0,
                1,
            )?),
            presentation,
            parameter,
            node_budget::caller_arc_shallow::<Working>()?,
            if reverse {
                0
            } else {
                node_budget::caller_arc_shallow::<NodeImage>()?
            },
        ])
    }

    pub(super) fn node_insert_paths_upper(
        &self,
        graph: GraphId,
        pins: usize,
        presentation: bool,
        key: Option<NodeId>,
        reverse: bool,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("allocation graph missing"))?;
        let complete = key.map(|node| (graph, node));
        let mut upper =
            self.indexes()
                .insertion_paths_upper(graph, pins, presentation, complete, reverse)?;
        let member = if reverse {
            members.retire_upper(&key.ok_or_else(|| invalid("inverse allocation node missing"))?)
        } else if let Some(node) =
            key.filter(|id| matches!(members.status(id), MemberStatus::Retired))
        {
            members.restore_upper(&node)
        } else {
            members.append_upper()
        }
        .map_err(|_| invalid("member allocation query invalid"))?;
        upper = upper
            .checked_add(member)
            .map_err(|_| invalid("member allocation overflow"))?;
        upper = upper
            .checked_add(
                self.node_tables
                    .replace_value_upper(&graph)
                    .map_err(|_| invalid("graph allocation query invalid"))?,
            )
            .map_err(|_| invalid("graph allocation overflow"))?;
        let changed = if let Some(node) = key {
            let key = (graph, node);
            // Before wire parsing, either outcome can be legal across canonical
            // rebasing. Bound both actual cached-tree operations, not a fake tree.
            let insertion = if self.changed_nodes.get(&key).is_some() {
                self.changed_nodes.replace_value_upper(&key)
            } else {
                self.changed_nodes.insert_value_upper()
            }
            .map_err(|_| invalid("changed insert allocation query invalid"))?;
            let removal = self
                .changed_nodes
                .remove_upper(&key)
                .map_err(|_| invalid("changed remove allocation query invalid"))?;
            if insertion.staged_shallow_bytes >= removal.staged_shallow_bytes {
                insertion
            } else {
                removal
            }
        } else {
            self.changed_nodes
                .insert_value_upper()
                .map_err(|_| invalid("changed allocation query invalid"))?
        };
        upper
            .checked_add(changed)
            .map_err(|_| invalid("changed allocation sum overflow"))
    }
    pub(super) fn prepare_node_insert(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_node_insert_capture(asset, revision, request, context, None)
    }
    pub(super) fn prepare_node_insert_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        mut candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !self.indexed_definition() {
            return Ok(None);
        }
        if context.asset() != asset {
            return Err(invalid("create context asset differs"));
        }
        let birth = NodeCreateBirth::from_context(context);
        let (owner, target) = parse_graph_target(&request.target)
            .ok_or_else(|| invalid("create requires complete graph Ref"))?;
        let GraphTarget::Definition { definition, graph } = target;
        if owner != asset.into_raw()
            || asset != self.base.asset
            || definition != self.base.document.definition().id
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return Err(invalid("create request owner/author baseline differs"));
        }
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("author revision exhausted"))?;
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("create graph missing"))?;
        let function_graph = *self
            .indexes()
            .function_graphs
            .get(&graph)
            .expect("cold graph metadata");
        let Some((node, presentation)) = crate::project_adapter::planned_create_for_definition(
            self.schema_source(),
            &self.base.registry,
            request,
            function_graph,
            &birth,
        )?
        else {
            return Ok(None);
        };
        // Prepare is always fresh. Only replay of this exact accepted patch can
        // restore a retired collection slot and its retained exact value.
        if !matches!(members.status(&node.id), MemberStatus::Missing)
            || self.indexes().nodes.get(&node.id).is_some()
        {
            return Err(invalid("create request identity already known"));
        }
        let delta = NodeInsert {
            schema_version: 1,
            asset,
            graph: request.target.clone(),
            node_insert: InsertImage {
                birth,
                request: request.clone(),
                node,
                presentation,
                before_count: members.len(),
                previous: members.tail(),
            },
        };
        delta.validate(asset)?;
        capture_definition_candidate(candidate, self.apply_node_insert(&delta, false)?);
        let (diff, reverse_diff) = self.node_insert_diffs(&delta, revision)?;
        if json_len(&diff) + json_len(&reverse_diff) > MAX_MOVE_DIFF_BYTES {
            return Err(invalid("insert paired diff exceeds budget"));
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
    fn node_insert_diffs(
        &self,
        delta: &NodeInsert,
        revision: u64,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let target = delta.target()?;
        let image = &delta.node_insert;
        let editor = self.editor(&NodeImage {
            node: Arc::new(image.node.clone()),
            presentation: image.presentation.clone(),
        });
        let snapshot = BlueprintSemanticAdapter::new_for_graph(
            delta.asset.into_raw(),
            target,
            revision + 1,
            &editor,
            &self.base.registry,
        )
        .author_node_family_snapshot(self.schema_source(), &image.node)
        .expect("created author node family");
        let empty = cell_semantics::SemanticSnapshot::new(snapshot.domain.clone(), revision);
        let mut forward = cell_semantics::diff_complete_snapshots(&empty, &snapshot)
            .map_err(|e| invalid(e.to_string()))?;
        let mut reverse = cell_semantics::diff_complete_snapshots(&snapshot, &empty)
            .map_err(|e| invalid(e.to_string()))?;
        // 正反 Diff 各追加固定四项，按需预留，避免几百条历史累计保留翻倍空槽。
        forward.changes.reserve_exact(4);
        reverse.changes.reserve_exact(4);
        let node_ref = node_semantic_ref(delta.asset.into_raw(), target, image.node.id);
        let anchor = serde_json::json!({"previous":image.previous,"next":null});
        for (property, value) in [
            ("behavior.node_record", json(&image.node)?),
            ("behavior.node_presentation", json(&image.presentation)?),
            ("behavior.node_order_anchor", anchor),
        ] {
            let value = SemanticValue::Text(value.to_string());
            forward.changes.push(SemanticChange::PropertyChanged {
                target: node_ref.clone(),
                property: name(property),
                before: None,
                after: Some(value.clone()),
            });
            reverse.changes.insert(
                0,
                SemanticChange::PropertyChanged {
                    target: node_ref.clone(),
                    property: name(property),
                    before: Some(value),
                    after: None,
                },
            );
        }
        forward.changes.push(SemanticChange::PropertyChanged {
            target: delta.graph.clone(),
            property: name("blueprint.node_count"),
            before: Some(SemanticValue::Integer(image.before_count as i64)),
            after: Some(SemanticValue::Integer(image.before_count as i64 + 1)),
        });
        reverse.changes.push(SemanticChange::PropertyChanged {
            target: delta.graph.clone(),
            property: name("blueprint.node_count"),
            before: Some(SemanticValue::Integer(image.before_count as i64 + 1)),
            after: Some(SemanticValue::Integer(image.before_count as i64)),
        });
        Ok((forward, reverse))
    }
    pub(super) fn apply_node_insert(
        &self,
        delta: &NodeInsert,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if !self.indexed_definition() {
            return Err(invalid("node insert only supports standalone programs"));
        }
        delta.validate(self.base.asset)?;
        let GraphTarget::Definition { definition, graph } = delta.target()?;
        if definition != self.base.document.definition().id {
            return Err(invalid("insert definition differs"));
        }
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("insert graph missing"))?;
        let image = &delta.node_insert;
        let key = (graph, image.node.id);
        let planned = crate::project_adapter::planned_create_for_definition(
            self.schema_source(),
            &self.base.registry,
            &image.request,
            *self
                .indexes()
                .function_graphs
                .get(&graph)
                .expect("cold graph metadata"),
            &image.birth,
        )?
        .ok_or_else(|| invalid("insert cannot change owning import metadata"))?;
        if !exact_json_eq(&planned.0, &image.node)
            || !exact_json_eq(&planned.1, &image.presentation)
        {
            return Err(invalid("insert node differs from owning rules"));
        }
        if image.node.template.has_dynamic_signature()
            && (image.node.template != NodeTemplate::BeginPlay
                || !image.node.dynamic_pins.is_empty())
        {
            let signature =
                blueprint_definition::node_signature(self.schema_source(), graph, &image.node, &[])
                    .map_err(|e| invalid(e.to_string()))?;
            if signature != image.node.dynamic_pins {
                return Err(invalid("created node signature NeedsRebind"));
            }
        }
        self.check_node_raw_domain(&image.node)?;
        let expected_image = NodeImage {
            node: Arc::new(image.node.clone()),
            presentation: image.presentation.clone(),
        };
        let tail = members.tail();
        let digest =
            db::BlobId::for_bytes(&serde_json::to_vec(delta).map_err(|e| invalid(e.to_string()))?);
        if self
            .indexes()
            .insertions
            .get(&key)
            .is_some_and(|known| *known != digest)
        {
            return Err(invalid("insert differs from the retained accepted patch"));
        }
        let mut indexes = self.indexes().clone();
        let (members, work) = if reverse {
            if members.len() != image.before_count + 1
                || tail != Some(image.node.id)
                || members.previous(&key.1) != Some(&image.previous)
                || members.get(&image.node.id) != Some(&expected_image)
                || self.indexes().references.get(&key).copied().unwrap_or(0) != 0
            {
                return Err(invalid(
                    "insert inverse current value/order/references differ",
                ));
            }
            indexes = indexes.replaced(key, Some(&image.node), None, false)?;
            members
                .retire_exact(&image.node.id, &expected_image, MemberBudget::UNRESTRICTED)
                .map_err(|_| invalid("insert inverse member differs"))?
        } else {
            if members.len() != image.before_count || tail != image.previous {
                return Err(invalid("insert current stable anchor differs"));
            }
            let restore = matches!(members.status(&image.node.id), MemberStatus::Retired);
            if restore
                && (self.indexes().insertions.get(&key) != Some(&digest)
                    || members.previous(&key.1) != Some(&image.previous))
            {
                return Err(invalid(
                    "retired insert has no exact accepted patch/order proof",
                ));
            }
            indexes = indexes.replaced(key, None, Some(&image.node), restore)?;
            indexes.set_projection(
                key,
                super::node_projection_metrics::measure_body(
                    self.base.asset,
                    self.schema_source(),
                    key.0,
                    &image.node,
                    &self.base.registry,
                    indexes
                        .node_compact_bytes(key)
                        .ok_or_else(|| invalid("insert record metric missing"))?
                        as u64,
                    self.base
                        .environment
                        .as_ref()
                        .ok_or_else(|| invalid("insert row environment missing"))?
                        .row_schema(),
                    self.signature_metrics
                        .as_ref()
                        .ok_or_else(|| invalid("insert cache lookup missing"))?,
                    |_| Ok(()),
                )?,
            )?;
            match members.status(&image.node.id) {
                MemberStatus::Missing => members.append_new(
                    image.node.id,
                    Arc::new(expected_image.clone()),
                    MemberBudget::UNRESTRICTED,
                ),
                MemberStatus::Retired => members.restore_exact(
                    &image.node.id,
                    Arc::new(expected_image.clone()),
                    MemberBudget::UNRESTRICTED,
                ),
                _ => return Err(invalid("insert node already live")),
            }
            .map_err(|_| invalid("insert member freshness/exact restoration differs"))?
        };
        indexes.bind_insert(key, digest)?;
        let text = node_text(&image.node);
        let text_bytes = if reverse {
            self.text_bytes.checked_sub(text)
        } else {
            self.text_bytes.checked_add(text)
        }
        .filter(|n| *n <= DefinitionLimits::default().text_bytes)
        .ok_or_else(|| invalid("insert text budget exceeded"))?;
        // Exact pretty expansion of the local node and optional map entry at
        // the standalone codec's fixed indentation; independent of all other
        // members and stable after canonical Save/cold reconstruction.
        let body = serde_json::to_string_pretty(&image.node).map_err(|e| invalid(e.to_string()))?;
        let mut contribution = body.len()
            + body.bytes().filter(|b| *b == b'\n').count() * 16
            + if image.before_count == 0 { 32 } else { 18 };
        if let Some(presentation) = &image.presentation {
            let before_presentations = self
                .indexes()
                .presentations
                .get(&graph)
                .copied()
                .expect("cold presentation count")
                .checked_sub(usize::from(reverse))
                .ok_or_else(|| invalid("inverse presentation count differs"))?;
            let body =
                serde_json::to_string_pretty(presentation).map_err(|e| invalid(e.to_string()))?;
            let key = serde_json::to_string(&image.node.id).map_err(|e| invalid(e.to_string()))?;
            contribution = contribution
                .checked_add(
                    body.len()
                        + body.bytes().filter(|b| *b == b'\n').count() * 18
                        + key.len()
                        + if before_presentations == 0 { 38 } else { 22 },
                )
                .ok_or_else(|| invalid("insert byte contribution overflow"))?;
        }
        indexes.update_presentation(
            graph,
            reverse && image.presentation.is_some(),
            !reverse && image.presentation.is_some(),
        )?;
        let encoded_upper_bound = if reverse {
            self.encoded_upper_bound.checked_sub(contribution)
        } else {
            self.encoded_upper_bound.checked_add(contribution)
        }
        .filter(|n| *n <= MAX_BODY_BYTES)
        .ok_or_else(|| invalid("insert document byte budget exceeded"))?;
        let (node_tables, graph_work) = self.node_tables.inserted(graph, members);
        let changed = if reverse {
            self.base_image(key).is_some()
        } else {
            self.base_image(key) != Some(&expected_image)
        };
        let (changed_nodes, changed_work) = if changed {
            self.changed_nodes.inserted(key, ())
        } else {
            self.changed_nodes.removed(&key)
        };
        let index_work = indexes.work();
        let mut state = Self {
            node_tables,
            node_indexes: Some(indexes),
            changed_nodes,
            text_bytes,
            encoded_upper_bound,
            collection_edit_stats: work
                .checked_add(graph_work)
                .and_then(|w| w.checked_add(changed_work))
                .and_then(|w| w.checked_add(index_work))
                .map_err(|_| invalid("insert collection work overflow"))?,
            ..self.clone()
        };
        state.refresh_retained_native()?;
        Ok(state)
    }
}

#[cfg(test)]
#[path = "node_insert_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
mod payload_fee_tests {
    use super::*;
    #[test]
    fn packed_payload_fee_is_layout_bounded_and_checked() {
        assert_eq!(
            std::mem::size_of::<NodeRecordMetrics>(),
            2 * std::mem::size_of::<u32>()
                + std::mem::size_of::<NodeBodyProjection>()
                + 3 * std::mem::size_of::<u32>()
        );
        assert!(std::mem::align_of::<NodeRecordMetrics>() <= std::mem::align_of::<u64>());
        assert_eq!(
            NodeRecordMetrics::checked(u32::MAX as u64, std::num::NonZeroU32::new(1).unwrap())
                .unwrap()
                .native,
            u32::MAX
        );
        assert_eq!(
            NodeRecordMetrics::checked(u32::MAX as u64 + 1, std::num::NonZeroU32::new(1).unwrap())
                .unwrap_err()
                .code,
            ProjectErrorCode::BudgetExceeded
        );
    }
}

#[cfg(test)]
mod pin_position_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn pin_positions_follow_real_changes_retirement_and_restore_with_owner_sizes() {
        let mut ids = SequenceIdGenerator::new(903_000_000);
        let graph: GraphId = ids.generate();
        let mut node = NodeData::new(ids.generate(), NodeTemplate::Add);
        let key = (graph, node.id);
        let empty = NodeIndexes::default();
        let first = empty.replaced(key, None, Some(&node), false).unwrap();
        for (index, pin) in node.pins.iter().enumerate() {
            assert_eq!(first.live_pin_position(key, *pin), Some(index));
        }
        let old = node.clone();
        node.pins.reverse();
        let changed = first.replaced(key, Some(&old), Some(&node), false).unwrap();
        for (index, pin) in node.pins.iter().enumerate() {
            assert_eq!(changed.live_pin_position(key, *pin), Some(index));
        }
        let retired = changed.replaced(key, Some(&node), None, false).unwrap();
        for pin in &node.pins {
            assert!(retired.live_pin_position(key, *pin).is_none());
        }
        let restored = retired.replaced(key, None, Some(&node), true).unwrap();
        for (index, pin) in node.pins.iter().enumerate() {
            assert_eq!(restored.live_pin_position(key, *pin), Some(index));
        }
        let other_graph: GraphId = ids.generate();
        assert!(
            restored
                .live_pin_position((other_graph, node.id), node.pins[0])
                .is_none()
        );
        assert_eq!(
            pin_position_slot_growth() as usize,
            std::mem::size_of::<PinIdentitySlot>() - std::mem::size_of::<IdentitySlot<NodeKey>>()
        );
        let upper = empty.insertion_paths_upper(graph, node.pins.len(), false, None, false);
        // This lower-level identity root has no graph tail; it must not pretend
        // a known-present graph update is valid merely to obtain a cheaper fee.
        assert!(upper.is_err());
        let pin_upper = empty.pins.insert_values_upper(node.pins.len()).unwrap();
        let mut pin_map = empty.pins.clone();
        let mut observed = CollectionEditStats::default();
        for (index, pin) in node.pins.iter().enumerate() {
            let (root, work) = pin_map.inserted(
                *pin,
                PinIdentitySlot {
                    owner: key,
                    live: true,
                    index,
                },
            );
            pin_map = root;
            observed = observed.checked_add(work).unwrap();
        }
        assert!(pin_upper.branch_allocations >= observed.branch_nodes_created);
        assert!(pin_upper.owned_value_allocations >= observed.payload_entries_replaced);
        println!(
            "PIN_POSITION_LAYOUT usize={} old_slot={} new_slot={} growth={} owner_insert_bytes={}",
            std::mem::size_of::<usize>(),
            std::mem::size_of::<IdentitySlot<NodeKey>>(),
            std::mem::size_of::<PinIdentitySlot>(),
            pin_position_slot_growth(),
            pin_upper.staged_shallow_bytes
        );
    }
}

#[cfg(test)]
#[path = "generic_record_metrics_tests.rs"]
mod generic_record_metrics_tests;

#[cfg(test)]
mod parameter_consumer_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn consumers(index: &NodeIndexes, graph: GraphId, port: crate::PortId) -> Vec<NodeId> {
        let mut found = Vec::new();
        index
            .visit_parameter_consumers(graph, port, |node| {
                found.push(node);
                Ok(())
            })
            .unwrap();
        assert_eq!(
            index.parameter_consumer_summary(graph, port).unwrap().count,
            found.len() as u64
        );
        found
    }

    #[test]
    fn parameter_reference_role_index_follows_cold_fast_change_retirement_and_inverse() {
        let mut ids = SequenceIdGenerator::new(97_640_000);
        let asset = ids.generate();
        let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
        let graph = document.main_graph;
        let first_port = ids.generate();
        let second_port = ids.generate();
        let definition = document.attachment.inline_definition_mut().unwrap();
        definition.events[0].host_event = None;
        definition.handlers[0].host_event = "behavior.custom".into();
        definition.events[0].parameters = [(first_port, "first"), (second_port, "second")]
            .into_iter()
            .map(|(id, label)| crate::PortDeclaration {
                id,
                name: label.into(),
                data_type: PinType::Number,
            })
            .collect();
        let entry_id = definition.handlers[0].entry;
        let mut entry = definition
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|node| node.id == entry_id)
            .unwrap()
            .clone();
        entry.dynamic_pins =
            blueprint_definition::node_signature(definition, graph, &entry, &[]).unwrap();
        while entry.pins.len() < entry.dynamic_pins.len() {
            entry.pins.push(ids.generate());
        }
        *definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|node| node.id == entry_id)
            .unwrap() = entry;
        let mut parameter = NodeData::new(ids.generate(), NodeTemplate::EventParameter);
        parameter.property = NodeProperty::Parameter(Some(first_port));
        parameter.dynamic_pins =
            blueprint_definition::node_signature(definition, graph, &parameter, &[]).unwrap();
        while parameter.pins.len() < parameter.dynamic_pins.len() {
            parameter.pins.push(ids.generate());
        }
        definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .push_node(parameter.clone(), [500., 50.]);
        // Build the cold index from an actually valid owning definition, rather
        // than inventing a template-based consumer list.
        let encoded = encode_program(&document).unwrap();
        let decoded = decode_program(&encoded).unwrap();
        let cold = NodeIndexes::cold(decoded.attachment.inline_definition().unwrap()).unwrap();
        assert_eq!(consumers(&cold, graph, first_port), vec![parameter.id]);
        assert!(consumers(&cold, graph, second_port).is_empty());
        let foreign_graph = ids.generate();
        assert!(consumers(&cold, foreign_graph, first_port).is_empty());

        let key = (graph, parameter.id);
        let mut changed = parameter.clone();
        changed.property = NodeProperty::Parameter(Some(second_port));
        changed.dynamic_pins = blueprint_definition::node_signature(
            decoded.attachment.inline_definition().unwrap(),
            graph,
            &changed,
            &[],
        )
        .unwrap();
        assert_eq!(
            changed.pins, parameter.pins,
            "this must exercise the same-id/pins fast branch"
        );
        let upper = cold.parameter_consumer_paths_upper(2).unwrap();
        let moved = cold
            .replaced(key, Some(&parameter), Some(&changed), false)
            .unwrap();
        assert!(consumers(&moved, graph, first_port).is_empty());
        assert_eq!(consumers(&moved, graph, second_port), vec![parameter.id]);
        let mut role_only = cold.clone();
        role_only.work = Default::default();
        role_only
            .replace_parameter_reference_role(key, Some(first_port), Some(second_port))
            .unwrap();
        assert!(upper.branch_allocations >= role_only.edit_work().branch_nodes_created);
        assert!(upper.owned_value_allocations >= role_only.edit_work().payload_entries_replaced);
        assert_eq!(
            consumers(&cold, graph, first_port),
            vec![parameter.id],
            "old immutable root remains intact"
        );

        let mut unbound = changed.clone();
        unbound.property = NodeProperty::Parameter(None);
        unbound.dynamic_pins = blueprint_definition::node_signature(
            decoded.attachment.inline_definition().unwrap(),
            graph,
            &unbound,
            &[],
        )
        .unwrap();
        let no_role = moved
            .replaced(key, Some(&changed), Some(&unbound), false)
            .unwrap();
        assert!(consumers(&no_role, graph, second_port).is_empty());
        let rebound = no_role
            .replaced(key, Some(&unbound), Some(&changed), false)
            .unwrap();
        assert_eq!(consumers(&rebound, graph, second_port), vec![parameter.id]);
        let deleted = rebound.replaced(key, Some(&changed), None, false).unwrap();
        assert!(consumers(&deleted, graph, second_port).is_empty());
        let restored = deleted.replaced(key, None, Some(&changed), true).unwrap();
        assert_eq!(consumers(&restored, graph, second_port), vec![parameter.id]);
        assert!(
            deleted.replaced(key, None, Some(&changed), false).is_err(),
            "known retired identity cannot become a fresh consumer"
        );
        let fresh = NodeIndexes::default()
            .replaced(key, None, Some(&changed), false)
            .unwrap();
        assert_eq!(consumers(&fresh, graph, second_port), vec![parameter.id]);
    }
}
