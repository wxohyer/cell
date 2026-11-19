//! LocalNodeDelete1: one deletion closure over the accepted persistent roots.
//! No full graph, attachment, second history or alternate SDK path is materialized.
use super::*;
use blueprint_definition::{EventHandlerDeclaration, EventId, GroupPin, HandlerId, SignatureShape};
use node_indexes::AttachmentRef;
use wire_kernel::WireRemoval;
use wire_state::EdgeKey;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeleteNodeImage {
    pub(crate) node: NodeData,
    pub(crate) presentation: Option<NodePresentation>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NodeRun {
    pub(crate) left: Option<NodeId>,
    pub(crate) right: Option<NodeId>,
    pub(crate) nodes: Vec<DeleteNodeImage>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HandlerRun {
    pub(crate) left: Option<HandlerId>,
    pub(crate) right: Option<HandlerId>,
    pub(crate) handlers: Vec<EventHandlerDeclaration>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CommentChange {
    pub(crate) id: PresentationId,
    pub(crate) before: CommentBox,
    pub(crate) after: CommentBox,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GroupChange {
    pub(crate) id: PresentationId,
    pub(crate) before: CollapsedGroup,
    pub(crate) after: Option<CollapsedGroup>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EventEntryChange {
    pub(crate) id: EventId,
    pub(crate) before: EventDeclaration,
    pub(crate) after: EventDeclaration,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeletePatch {
    pub(crate) request: SemanticActionRequest,
    pub(crate) before_graph_nodes: usize,
    pub(crate) before_definition_pins: usize,
    pub(crate) before_handlers: usize,
    pub(crate) before_group_pin_entries: usize,
    pub(crate) node_runs: Vec<NodeRun>,
    pub(super) wires: WireRemoval,
    pub(crate) comments: Vec<CommentChange>,
    pub(crate) groups: Vec<GroupChange>,
    pub(super) group_pins: Vec<pin_shape::GroupPinChange>,
    pub(crate) events: Vec<EventEntryChange>,
    pub(crate) handler_runs: Vec<HandlerRun>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LocalNodeDelete {
    schema_version: u32,
    pub(crate) asset: AssetId,
    pub(crate) graph: SemanticRef,
    pub(crate) node_delete: DeletePatch,
}

/// This borrows the original request; duplicate selection references retain
/// their existing command meaning. Only the resulting plan is deduplicated.
pub(super) fn request_target(
    asset: AssetId,
    request: &SemanticActionRequest,
    visit: impl FnMut(NodeId) -> Result<(), ProjectCommandError>,
) -> Result<GraphTarget, ProjectCommandError> {
    // Only the prepared/replay path performs owning schema/size validation.
    // typed upper uses the separate borrowed scope visitor below.
    cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
    visit_request_targets(asset, request, visit)
}
pub(super) fn visit_request_targets(
    asset: AssetId,
    request: &SemanticActionRequest,
    mut visit: impl FnMut(NodeId) -> Result<(), ProjectCommandError>,
) -> Result<GraphTarget, ProjectCommandError> {
    if request.expected_revision.is_none() || request.dry_run {
        return Err(invalid(
            "delete request requires its original author revision",
        ));
    }
    match request.operation.as_str() {
        "blueprint.node_delete" => {
            let (owner, graph, id) = borrowed_node_ref(&request.target)
                .ok_or_else(|| invalid("delete requires complete node Ref"))?;
            if owner != asset.into_raw() {
                return Err(invalid("delete owner differs"));
            }
            visit(id)?;
            Ok(graph)
        }
        "blueprint.nodes_delete" => {
            let (owner, graph) = borrowed_graph_ref(&request.target)
                .ok_or_else(|| invalid("batch delete requires complete graph Ref"))?;
            if owner != asset.into_raw() {
                return Err(invalid("delete owner differs"));
            }
            let SemanticValue::List(values) = request
                .arguments
                .iter()
                .find(|(key, _)| key.as_str() == "blueprint.nodes")
                .map(|(_, value)| value)
                .ok_or_else(|| invalid("delete selection argument missing"))?
            else {
                return Err(invalid("delete selection must be Ref list"));
            };
            if values.is_empty() || values.len() > crate::fragment::MAX_FRAGMENT_NODES {
                return Err(invalid("delete selection must contain 1..=4096 nodes"));
            }
            for value in values {
                let SemanticValue::Reference(reference) = value else {
                    return Err(invalid("delete selection requires full Refs"));
                };
                let (actual, target, id) = borrowed_node_ref(reference)
                    .ok_or_else(|| invalid("delete selection contains incomplete Ref"))?;
                if actual != owner || target != graph {
                    return Err(invalid("delete selection scope differs"));
                }
                visit(id)?;
            }
            Ok(graph)
        }
        _ => Err(invalid("not a current node-delete request")),
    }
}
/// Deduplicate the borrowed request without allocating a selection before A.
/// The quadratic comparison work is included in the request upper bound.
pub(super) fn visit_unique_request_targets(
    asset: AssetId,
    request: &SemanticActionRequest,
    mut visit: impl FnMut(NodeId) -> Result<(), ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    let mut position = 0usize;
    visit_request_targets(asset, request, |id| {
        let mut earlier = false;
        let mut scan = 0usize;
        visit_request_targets(asset, request, |candidate| {
            earlier |= scan < position && candidate == id;
            scan += 1;
            Ok(())
        })?;
        position += 1;
        if !earlier {
            visit(id)?;
        }
        Ok(())
    })?;
    Ok(())
}
fn request_removes_node(
    asset: AssetId,
    request: &SemanticActionRequest,
    id: NodeId,
) -> Result<bool, ProjectCommandError> {
    let mut removed = false;
    visit_request_targets(asset, request, |candidate| {
        removed |= candidate == id;
        Ok(())
    })?;
    Ok(removed)
}
/// Complete canonical Ref inspection without reformatting SemanticPath/UUID or
/// creating the old parse_graph_path Vec. Invalid inputs never become writes.
fn borrowed_id(text: &str, prefix: &str) -> Option<cell_id::CellId> {
    let raw = text.strip_prefix(prefix)?;
    if raw.len() != 36 {
        return None;
    }
    let mut bytes = [0u8; 16];
    let mut digit = 0;
    for (index, value) in raw.bytes().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            if value != b'-' {
                return None;
            }
            continue;
        }
        let nibble = match value {
            b'0'..=b'9' => value - b'0',
            b'a'..=b'f' => value - b'a' + 10,
            _ => return None,
        };
        if digit % 2 == 0 {
            bytes[digit / 2] = nibble << 4;
        } else {
            bytes[digit / 2] |= nibble;
        }
        digit += 1;
    }
    cell_id::CellId::from_bytes(bytes).ok()
}
fn borrowed_graph_path(path: &str) -> Option<GraphTarget> {
    let mut parts = path.split('/');
    if parts.next() != Some("behavior") {
        return None;
    }
    let definition = DefinitionId::from_raw(borrowed_id(parts.next()?, "bpdefinition:")?);
    if parts.next() != Some("graphs") {
        return None;
    }
    let graph = GraphId::from_raw(borrowed_id(parts.next()?, "bpgraph:")?);
    if parts.next().is_some() {
        return None;
    }
    Some(GraphTarget::Definition { definition, graph })
}
fn borrowed_graph_ref(reference: &SemanticRef) -> Option<(cell_id::CellId, GraphTarget)> {
    if reference.kind.as_str() != "blueprint.graph" {
        return None;
    }
    let cell_semantics::SemanticIdentity::DocumentPath { document, path } = &reference.identity
    else {
        return None;
    };
    Some((*document, borrowed_graph_path(path.as_str())?))
}
fn borrowed_node_ref(reference: &SemanticRef) -> Option<(cell_id::CellId, GraphTarget, NodeId)> {
    if reference.kind.as_str() != "blueprint.node" {
        return None;
    }
    let cell_semantics::SemanticIdentity::DocumentPath { document, path } = &reference.identity
    else {
        return None;
    };
    let (graph, node) = path.as_str().rsplit_once("/nodes/")?;
    Some((
        *document,
        borrowed_graph_path(graph)?,
        NodeId::from_raw(borrowed_id(node, "bpnode:")?),
    ))
}
pub(super) fn borrowed_request_graph(
    asset: AssetId,
    request: &SemanticActionRequest,
) -> Result<GraphTarget, ProjectCommandError> {
    let (owner, graph) = match request.operation.as_str() {
        "blueprint.node_delete" => {
            borrowed_node_ref(&request.target).map(|(owner, graph, _)| (owner, graph))
        }
        "blueprint.nodes_delete" => borrowed_graph_ref(&request.target),
        _ => None,
    }
    .ok_or_else(|| invalid("delete fee complete target absent"))?;
    if owner != asset.into_raw() {
        return Err(invalid("delete fee owner differs"));
    }
    Ok(graph)
}
fn ordered_unique<K: Ord + Copy>(items: impl IntoIterator<Item = K>) -> bool {
    let mut previous = None;
    for id in items {
        if previous.is_some_and(|old| old >= id) {
            return false;
        }
        previous = Some(id);
    }
    true
}
impl LocalNodeDelete {
    pub(crate) fn target(&self) -> Result<GraphTarget, ProjectCommandError> {
        let (asset, graph) = parse_graph_target(&self.graph)
            .ok_or_else(|| invalid("delete graph Ref incomplete"))?;
        if asset != self.asset.into_raw() {
            return Err(invalid("delete graph owner differs"));
        }
        Ok(graph)
    }
    pub(crate) fn records(&self) -> &DeletePatch {
        &self.node_delete
    }
    pub(crate) fn removed_connections(&self) -> impl Iterator<Item = &ConnectionData> {
        self.node_delete
            .wires
            .runs
            .iter()
            .flat_map(|run| run.edges.iter())
    }
    pub(crate) fn removed_routes(&self) -> &[WireRoute] {
        &self.node_delete.wires.routes
    }
    pub(crate) fn group_pin_changes(
        &self,
    ) -> impl Iterator<Item = (PresentationId, Option<&[GroupPin]>, Option<&[GroupPin]>)> {
        self.node_delete
            .group_pins
            .iter()
            .map(|row| (row.group, row.before.as_deref(), row.after.as_deref()))
    }
    fn validate(&self, asset: AssetId) -> Result<(), ProjectCommandError> {
        if asset != self.asset || self.schema_version != 1 {
            return Err(invalid("LocalNodeDelete1 owner/version differs"));
        }
        let p = &self.node_delete;
        let mut requested = BTreeSet::new();
        if request_target(asset, &p.request, |id| {
            requested.insert(id);
            Ok(())
        })? != self.target()?
        {
            return Err(invalid("delete original request graph differs"));
        }
        let mut deleted = BTreeSet::new();
        let mut pins = BTreeSet::new();
        if !ordered_unique(
            p.node_runs
                .iter()
                .filter_map(|r| r.nodes.first().map(|n| n.node.id)),
        ) {
            return Err(invalid("delete node runs are not canonical"));
        }
        for run in &p.node_runs {
            if run.nodes.is_empty() {
                return Err(invalid("delete run empty"));
            }
            for image in &run.nodes {
                image.node.validate().map_err(|e| invalid(e.to_string()))?;
                if matches!(
                    image.node.template,
                    NodeTemplate::FunctionEntry | NodeTemplate::Return
                ) || !deleted.insert(image.node.id)
                    || image.node.pins.iter().any(|id| !pins.insert(*id))
                {
                    return Err(invalid("delete repeats or protects a node/Pin"));
                }
            }
        }
        if deleted != requested
            || deleted.is_empty()
            || p.node_runs.iter().any(|r| {
                r.left.is_some_and(|id| deleted.contains(&id))
                    || r.right.is_some_and(|id| deleted.contains(&id))
            })
            || p.before_graph_nodes < deleted.len()
            || p.before_definition_pins < pins.len()
        {
            return Err(invalid("delete actual selection/count/anchors differ"));
        }
        if !ordered_unique(p.comments.iter().map(|r| r.id))
            || !ordered_unique(p.groups.iter().map(|r| r.id))
            || !ordered_unique(p.group_pins.iter().map(|r| r.group))
            || !ordered_unique(p.events.iter().map(|r| r.id))
            || !ordered_unique(
                p.handler_runs
                    .iter()
                    .filter_map(|r| r.handlers.first().map(|h| h.id)),
            )
        {
            return Err(invalid("delete repeats or reorders attachment rows"));
        }
        for row in &p.comments {
            let mut after = row.before.clone();
            after.members.retain(|id| !deleted.contains(id));
            if row.id != row.before.id
                || !exact_json_eq(&after, &row.after)
                || exact_json_eq(&row.before, &row.after)
            {
                return Err(invalid("delete comment change differs"));
            }
        }
        let removed_groups: BTreeSet<_> = p
            .groups
            .iter()
            .filter(|r| r.after.is_none())
            .map(|r| r.id)
            .collect();
        for row in &p.groups {
            let mut after = row.before.clone();
            after.members.retain(|id| !deleted.contains(id));
            if after.parent.is_some_and(|id| removed_groups.contains(&id)) {
                after.parent = None;
            }
            let expected = (!after.members.is_empty()).then_some(after);
            if row.id != row.before.id
                || !exact_json_eq(&expected, &row.after)
                || exact_json_eq(&Some(row.before.clone()), &row.after)
            {
                return Err(invalid("delete group change differs"));
            }
        }
        for row in &p.group_pins {
            let before = row
                .before
                .as_ref()
                .ok_or_else(|| invalid("delete group Pin before must exist"))?;
            let after: Vec<_> = before
                .iter()
                .copied()
                .filter(|pin| !deleted.contains(&pin.node))
                .collect();
            let expected = if removed_groups.contains(&row.group) || after.is_empty() {
                None
            } else {
                Some(after)
            };
            if expected != row.after || row.before == row.after {
                return Err(invalid("delete group Pin change differs"));
            }
        }
        let removed_group_pins = p.group_pins.iter().try_fold(0usize, |sum, row| {
            let before = row.before.as_ref().map_or(0, Vec::len);
            let after = row.after.as_ref().map_or(0, Vec::len);
            before
                .checked_sub(after)
                .and_then(|n| sum.checked_add(n))
                .ok_or_else(|| invalid("delete group Pin count overflow"))
        })?;
        if p.before_group_pin_entries < removed_group_pins {
            return Err(invalid("delete group Pin before count differs"));
        }
        for row in &p.events {
            let mut after = row.before.clone();
            if !after.entry.is_some_and(|id| deleted.contains(&id)) {
                return Err(invalid("delete event entry is unrelated"));
            }
            after.entry = None;
            if row.id != row.before.id || !exact_json_eq(&after, &row.after) {
                return Err(invalid("delete event changed retained declaration"));
            }
        }
        let mut handlers = BTreeSet::new();
        for run in &p.handler_runs {
            if run.handlers.is_empty()
                || run
                    .handlers
                    .iter()
                    .any(|h| !handlers.insert(h.id) || !deleted.contains(&h.entry))
            {
                return Err(invalid("delete handler run differs"));
            }
        }
        if p.before_handlers < handlers.len()
            || p.handler_runs.iter().any(|r| {
                r.left.is_some_and(|id| handlers.contains(&id))
                    || r.right.is_some_and(|id| handlers.contains(&id))
            })
        {
            return Err(invalid("delete handler anchors/count differ"));
        }
        let mut edges = BTreeSet::new();
        for run in &p.wires.runs {
            if run.edges.is_empty() {
                return Err(invalid("delete wire run empty"));
            }
            for edge in &run.edges {
                if !edges.insert(EdgeKey::from(edge))
                    || (!deleted.contains(&edge.from_node) && !deleted.contains(&edge.to_node))
                {
                    return Err(invalid("delete wire closure repeats or is unrelated"));
                }
            }
        }
        if p.wires.before_edge_count < edges.len()
            || p.wires.before_route_count < p.wires.routes.len()
            || p.wires.runs.iter().any(|r| {
                r.left.is_some_and(|k| edges.contains(&k))
                    || r.right.is_some_and(|k| edges.contains(&k))
            })
            || !ordered_unique(p.wires.runs.iter().map(|r| EdgeKey::from(&r.edges[0])))
            || !ordered_unique(p.wires.routes.iter().map(|r| r.id))
            || p.wires
                .routes
                .iter()
                .any(|r| !edges.contains(&EdgeKey::from(&r.connection)))
        {
            return Err(invalid("delete wire count/order/route source differs"));
        }
        for row in &p.comments {
            if !delete_geometry(&row.before.position, &row.before.size)
                || row.before.color.iter().any(|v| !v.is_finite())
                || row.before.members.iter().collect::<BTreeSet<_>>().len()
                    != row.before.members.len()
                || row.before.title.len() > DefinitionLimits::default().text_bytes
            {
                return Err(invalid("delete comment source malformed"));
            }
        }
        for row in &p.groups {
            if !delete_geometry(&row.before.position, &row.before.size)
                || row.before.members.is_empty()
                || row.before.members.iter().collect::<BTreeSet<_>>().len()
                    != row.before.members.len()
                || row.before.parent == Some(row.id)
                || row.before.title.len() > DefinitionLimits::default().text_bytes
            {
                return Err(invalid("delete group source malformed"));
            }
        }
        for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
            if image
                .presentation
                .as_ref()
                .is_some_and(|p| !delete_geometry(&p.position, &p.size))
            {
                return Err(invalid("delete presentation malformed"));
            }
        }
        if node_budget::compact_count(self)? > MAX_MOVE_DELTA_BYTES as u64 {
            return Err(invalid("delete delta budget"));
        }
        Ok(())
    }
}
pub(crate) fn decode(
    asset: AssetId,
    raw: &serde_json::Value,
) -> Result<LocalNodeDelete, ProjectCommandError> {
    if !raw.is_object() {
        return Err(invalid("LocalNodeDelete1 must be an object"));
    }
    let delta: LocalNodeDelete =
        serde_json::from_value(raw.clone()).map_err(|e| invalid(e.to_string()))?;
    // Every nested typed record must use the unique serializer's object form;
    // this also rejects omitted nullable fields and struct-sequence alternatives.
    if serde_json::to_value(&delta).map_err(|e| invalid(e.to_string()))? != *raw {
        return Err(invalid(
            "LocalNodeDelete1 is not canonical typed object shape",
        ));
    }
    delta.validate(asset)?;
    Ok(delta)
}
pub(crate) fn validate_persisted(
    asset: AssetId,
    raw: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    decode(asset, raw).map(|_| ())
}

impl Working {
    pub(super) fn plan_node_delete(
        &self,
        request: &SemanticActionRequest,
    ) -> Result<LocalNodeDelete, ProjectCommandError> {
        let mut ids = BTreeSet::new();
        let target = request_target(self.base.asset, request, |id| {
            ids.insert(id);
            Ok(())
        })?;
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.base.document.definition().id {
            return Err(invalid("delete Definition differs"));
        }
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete graph absent"))?;
        for id in &ids {
            let image = members
                .get(id)
                .ok_or_else(|| invalid("delete target is not live"))?;
            if matches!(
                image.node.template,
                NodeTemplate::FunctionEntry | NodeTemplate::Return
            ) {
                return Err(invalid(
                    "function endpoints cannot be deleted independently",
                ));
            }
        }
        let mut node_runs = Vec::new();
        for id in &ids {
            let left = *members
                .previous(id)
                .ok_or_else(|| invalid("delete node order absent"))?;
            if left.is_some_and(|p| ids.contains(&p)) {
                continue;
            }
            let mut nodes = Vec::new();
            let mut cursor = Some(*id);
            while let Some(id) = cursor.filter(|id| ids.contains(id)) {
                let image = members
                    .get(&id)
                    .ok_or_else(|| invalid("delete node run stale"))?;
                nodes.push(DeleteNodeImage {
                    node: image.node.as_ref().clone(),
                    presentation: image.presentation.clone(),
                });
                cursor = *members
                    .next(&id)
                    .ok_or_else(|| invalid("delete node next absent"))?;
                if nodes.len() > ids.len() {
                    return Err(invalid("delete node order cycle"));
                }
            }
            node_runs.push(NodeRun {
                left,
                right: cursor,
                nodes,
            });
        }
        node_runs.sort_by_key(|r| r.nodes[0].node.id);
        let mut edges = BTreeSet::new();
        let mut comments = BTreeSet::new();
        let mut groups = BTreeSet::new();
        let mut group_pins = BTreeSet::new();
        let mut events = BTreeSet::new();
        let mut handlers = BTreeSet::new();
        let wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("delete wire source absent"))?
            .graph(graph);
        for id in &ids {
            for pin in &members.get(id).unwrap().node.pins {
                for table in [&wires.incoming, &wires.outgoing] {
                    if let Some(adj) = table.get(&(*id, *pin)) {
                        edges.extend(adj.edges.iter().map(|(key, _)| *key));
                    }
                }
            }
            if let Some(refs) = self.current_members.references.node_refs((graph, *id)) {
                for (r, _) in refs.iter() {
                    match r {
                        AttachmentRef::Comment(id) => {
                            comments.insert(*id);
                        }
                        AttachmentRef::Group(id) => {
                            groups.insert(*id);
                        }
                        AttachmentRef::GroupPin(id, _) => {
                            group_pins.insert(*id);
                        }
                        AttachmentRef::Handler(id) => {
                            handlers.insert(*id);
                        }
                        AttachmentRef::EventEntry(id) => {
                            events.insert(*id);
                        }
                    }
                }
            }
        }
        group_pins.extend(
            self.current_members
                .empty_group_pins(graph)
                .iter()
                .map(|(id, _)| *id),
        );
        let group_table = self
            .groups
            .get(&graph)
            .ok_or_else(|| invalid("delete current groups absent"))?;
        let removed_groups: BTreeSet<_> = groups
            .iter()
            .filter(|id| {
                group_table
                    .get(id)
                    .is_some_and(|g| g.members.iter().all(|id| ids.contains(id)))
            })
            .copied()
            .collect();
        for id in &removed_groups {
            if let Some(children) = self.current_members.references.group_children(graph, *id) {
                groups.extend(children.iter().map(|(id, _)| *id));
            }
            if self.current_members.group_pins(graph).get(id).is_some() {
                group_pins.insert(*id);
            }
        }
        let comments = comments
            .into_iter()
            .map(|id| {
                let before = self
                    .current_members
                    .comments(graph)
                    .get(&id)
                    .ok_or_else(|| invalid("delete comment locator stale"))?
                    .clone();
                let mut after = before.clone();
                after.members.retain(|id| !ids.contains(id));
                Ok(CommentChange { id, before, after })
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        let groups = groups
            .into_iter()
            .map(|id| {
                let before = group_table
                    .get(&id)
                    .ok_or_else(|| invalid("delete group locator stale"))?
                    .clone();
                let mut after = before.clone();
                after.members.retain(|id| !ids.contains(id));
                if after.parent.is_some_and(|id| removed_groups.contains(&id)) {
                    after.parent = None;
                }
                let after = (!after.members.is_empty()).then_some(after);
                Ok(GroupChange { id, before, after })
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        let group_pins = group_pins
            .into_iter()
            .map(|group| {
                let before = self
                    .current_members
                    .group_pins(graph)
                    .get(&group)
                    .ok_or_else(|| invalid("delete group Pin locator stale"))?
                    .clone();
                let after: Vec<_> = before
                    .iter()
                    .copied()
                    .filter(|pin| !ids.contains(&pin.node))
                    .collect();
                let after = if removed_groups.contains(&group) || after.is_empty() {
                    None
                } else {
                    Some(after)
                };
                Ok(pin_shape::GroupPinChange {
                    group,
                    before: Some(before),
                    after,
                })
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        let events = events
            .into_iter()
            .map(|id| {
                let before = self
                    .current_members
                    .event(id)
                    .ok_or_else(|| invalid("delete event locator stale"))?
                    .clone();
                let mut after = before.clone();
                after.entry = None;
                Ok(EventEntryChange { id, before, after })
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        let mut handler_runs = Vec::new();
        let hm = self.current_members.handler_members();
        for id in &handlers {
            let left = *hm
                .previous(id)
                .ok_or_else(|| invalid("delete handler order absent"))?;
            if left.is_some_and(|id| handlers.contains(&id)) {
                continue;
            }
            let mut values = Vec::new();
            let mut cursor = Some(*id);
            while let Some(id) = cursor.filter(|id| handlers.contains(id)) {
                let h = hm
                    .get(&id)
                    .ok_or_else(|| invalid("delete handler missing"))?;
                if h.graph != graph || !ids.contains(&h.entry) {
                    return Err(invalid("delete handler locator scope differs"));
                }
                values.push(h.clone());
                cursor = *hm
                    .next(&id)
                    .ok_or_else(|| invalid("delete handler next absent"))?;
                if values.len() > handlers.len() {
                    return Err(invalid("delete handler order cycle"));
                }
            }
            handler_runs.push(HandlerRun {
                left,
                right: cursor,
                handlers: values,
            });
        }
        handler_runs.sort_by_key(|r| r.handlers[0].id);
        let mut patch = DeletePatch {
            request: request.clone(),
            before_graph_nodes: members.len(),
            before_definition_pins: self.indexes().live_pin_count(),
            before_handlers: hm.len(),
            before_group_pin_entries: self.current_members.group_pin_count(graph),
            node_runs,
            wires: wire_kernel::plan_removal(wires, &edges)?,
            comments,
            groups,
            group_pins,
            events,
            handler_runs,
        };
        patch
            .comments
            .retain(|r| !exact_json_eq(&r.before, &r.after));
        patch
            .groups
            .retain(|r| !exact_json_eq(&Some(r.before.clone()), &r.after));
        patch.group_pins.retain(|r| r.before != r.after);
        let delta = LocalNodeDelete {
            schema_version: 1,
            asset: self.base.asset,
            graph: graph_semantic_ref(self.base.asset.into_raw(), target),
            node_delete: patch,
        };
        delta.validate(self.base.asset)?;
        Ok(delta)
    }

    pub(super) fn visit_event_parameter_consumers(
        &self,
        graph: GraphId,
        event: EventId,
        mut visit: impl FnMut(blueprint_definition::PortId, NodeId) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        let event = self
            .current_members
            .event(event)
            .ok_or_else(|| invalid("delete parameter event declaration absent"))?;
        for parameter in &event.parameters {
            self.indexes()
                .visit_parameter_consumers(graph, parameter.id, |id| visit(parameter.id, id))?;
        }
        Ok(())
    }

    /// Query the candidate's remaining handler sources using only the original
    /// borrowed selection. Event.entry never grants a Parameter source.
    fn delete_remaining_event_sources(
        &self,
        graph: GraphId,
        event: EventId,
        request: &SemanticActionRequest,
    ) -> Result<u64, ProjectCommandError> {
        let mut removed = 0u64;
        visit_unique_request_targets(self.base.asset, request, |id| {
            if let Some(refs) = self.current_members.references.node_refs((graph, id)) {
                refs.try_visit_borrowed(|reference, _| {
                    if let AttachmentRef::Handler(id) = reference {
                        let handler = self
                            .current_members
                            .handler(*id)
                            .ok_or_else(|| invalid("delete handler source locator stale"))?;
                        if handler.event == event {
                            removed = removed
                                .checked_add(1)
                                .ok_or_else(|| invalid("delete handler source count overflow"))?;
                        }
                    }
                    Ok(())
                })?;
            }
            Ok(())
        })?;
        self.current_members
            .graph_event_source_count(graph, event)
            .checked_sub(removed)
            .ok_or_else(|| invalid("delete handler source count differs"))
    }

    pub(super) fn visit_delete_request_parameter_consumers(
        &self,
        graph: GraphId,
        request: &SemanticActionRequest,
        mut visit: impl FnMut(
            blueprint_definition::PortId,
            NodeId,
            SignatureShape,
        ) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        visit_request_targets(self.base.asset, request, |node| {
            let Some(refs) = self.current_members.references.node_refs((graph, node)) else {
                return Ok(());
            };
            refs.try_visit_borrowed(|reference, _| {
                let AttachmentRef::Handler(handler) = reference else {
                    return Ok(());
                };
                let event = self
                    .current_members
                    .handler(*handler)
                    .ok_or_else(|| invalid("delete handler locator stale"))?
                    .event;
                self.visit_event_parameter_consumers(graph, event, |port, id| {
                    if request_removes_node(self.base.asset, request, id)? {
                        return Ok(());
                    }
                    // Shape validation borrows the recipe; no emitted Pin Vec
                    // is allocated during typed upper. Actual output validation
                    // below runs the original signature comparison after A.
                    let shape =
                        self.delete_candidate_parameter_shape(graph, port, id, |event| {
                            Ok(self.delete_remaining_event_sources(graph, event, request)? != 0)
                        })?;
                    visit(port, id, shape)
                })
            })
        })?;
        Ok(())
    }

    pub(super) fn delete_candidate_parameter_shape(
        &self,
        graph: GraphId,
        port: blueprint_definition::PortId,
        id: NodeId,
        mut event_remains: impl FnMut(EventId) -> Result<bool, ProjectCommandError>,
    ) -> Result<SignatureShape, ProjectCommandError> {
        let cache = self
            .signature_metrics
            .as_ref()
            .filter(|cache| cache.matches_base(&self.base))
            .ok_or_else(|| invalid("delete current signature source differs"))?;
        let image = self
            .node_tables
            .get(&graph)
            .and_then(|members| members.get(&id))
            .ok_or_else(|| invalid("delete parameter consumer locator stale"))?;
        let lookup = cache.with_current_source_visit(graph, id, Some(port), |visitor| {
            self.current_members
                .visit_parameter_event_sources(graph, port, |event| {
                    if event_remains(event.id)? {
                        visitor(event)?;
                    }
                    Ok(())
                })
        })?;
        lookup
            .shape(graph, image.node.as_ref().into())
            .map_err(|error| invalid(error.to_string()))
    }

    fn delete_lookup<'a>(
        &'a self,
        graph: GraphId,
        node: &NodeData,
        _patch: &DeletePatch,
    ) -> Result<signature_metrics::CurrentEntryLookup<'a>, ProjectCommandError> {
        self.current_node_signature_lookup(graph, node)
    }

    /// Before a replan or any exact-comparison serializer can clone source
    /// rows, prove that the prepaid incoming layout covers that whole source.
    /// Equality here is borrowed typed equality; canonical signed-zero/exact
    /// identity checks remain in the original planner and transition below.
    fn validate_delete_source_coverage(
        &self,
        delta: &LocalNodeDelete,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        let GraphTarget::Definition { graph, .. } = delta.target()?;
        let p = &delta.node_delete;
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete source member root absent"))?;
        let groups = self
            .groups
            .get(&graph)
            .ok_or_else(|| invalid("delete source group root absent"))?;
        let wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("delete source wire root absent"))?
            .graph(graph);
        let selected = |id: NodeId| {
            p.node_runs
                .iter()
                .flat_map(|run| &run.nodes)
                .any(|image| image.node.id == id)
        };
        let removed_group = |id: PresentationId| {
            groups
                .get(&id)
                .is_some_and(|group| group.members.iter().all(|node| selected(*node)))
        };
        let check_comment = |id: PresentationId| -> Result<(), ProjectCommandError> {
            let actual = self
                .current_members
                .comments(graph)
                .get(&id)
                .ok_or_else(|| invalid("delete source comment locator stale"))?;
            let row = p
                .comments
                .iter()
                .find(|row| row.id == id)
                .ok_or_else(|| invalid("delete source comment is not covered"))?;
            let expected = if reverse { &row.after } else { &row.before };
            if actual != expected {
                return Err(invalid("delete source comment layout differs"));
            }
            Ok(())
        };
        let check_group = |id: PresentationId| -> Result<(), ProjectCommandError> {
            let actual = groups.get(&id);
            let row = p
                .groups
                .iter()
                .find(|row| row.id == id)
                .ok_or_else(|| invalid("delete source group is not covered"))?;
            let expected = if reverse {
                row.after.as_ref()
            } else {
                Some(&row.before)
            };
            if actual != expected {
                return Err(invalid("delete source group layout differs"));
            }
            Ok(())
        };
        let check_pins = |id: PresentationId| -> Result<(), ProjectCommandError> {
            let actual = self.current_members.group_pins(graph).get(&id);
            let row = p
                .group_pins
                .iter()
                .find(|row| row.group == id)
                .ok_or_else(|| invalid("delete source group Pins are not covered"))?;
            let expected = if reverse {
                row.after.as_ref()
            } else {
                row.before.as_ref()
            };
            if actual != expected {
                return Err(invalid("delete source group Pin layout differs"));
            }
            Ok(())
        };
        // Even a current empty row omitted from incoming data would be cloned
        // by the inverse's final plan. Reject that omission without a DTO/set.
        self.current_members
            .empty_group_pins(graph)
            .try_visit_borrowed(|id, _| check_pins(*id))?;
        if reverse {
            // A valid current author cannot reference absent restored endpoints.
            // Check the actual index explicitly rather than assume an incoming
            // row list contains every current source that could join replan.
            for image in p.node_runs.iter().flat_map(|run| &run.nodes) {
                if members.get(&image.node.id).is_some()
                    || self
                        .current_members
                        .references
                        .node_refs((graph, image.node.id))
                        .is_some_and(|refs| !refs.is_empty())
                {
                    return Err(invalid(
                        "inverse source already references a restored endpoint",
                    ));
                }
            }
            // Current rows being replaced must match their paid after image.
            // Restored rows themselves are wholly represented by incoming DTOs.
            for row in &p.comments {
                check_comment(row.id)?;
            }
            for row in &p.groups {
                check_group(row.id)?;
                // The restored group's removal can also expose current child
                // rows to final replan. They must be represented by paid after
                // images, even for a zero-member source child.
                if row.before.members.iter().all(|node| selected(*node)) {
                    if let Some(children) = self
                        .current_members
                        .references
                        .group_children(graph, row.id)
                    {
                        children.try_visit_borrowed(|child, _| check_group(*child))?;
                    }
                    if self
                        .current_members
                        .group_pins(graph)
                        .get(&row.id)
                        .is_some()
                    {
                        check_pins(row.id)?;
                    }
                }
            }
            for row in &p.group_pins {
                check_pins(row.group)?;
            }
            for row in &p.events {
                if self.current_members.event(row.id) != Some(&row.after) {
                    return Err(invalid("inverse source event layout differs"));
                }
            }
            return Ok(());
        }
        visit_unique_request_targets(self.base.asset, &p.request, |id| {
            let actual = members
                .get(&id)
                .ok_or_else(|| invalid("delete source target absent"))?;
            let paid = p
                .node_runs
                .iter()
                .flat_map(|run| &run.nodes)
                .find(|image| image.node.id == id)
                .ok_or_else(|| invalid("delete source node is not covered"))?;
            if actual.node.as_ref() != &paid.node || actual.presentation != paid.presentation {
                return Err(invalid("delete source node layout differs"));
            }
            for pin in &actual.node.pins {
                for table in [&wires.incoming, &wires.outgoing] {
                    if let Some(adjacency) = table.get(&(id, *pin)) {
                        adjacency.edges.try_visit_borrowed(|key, _| {
                            let actual = wires
                                .edges
                                .get(key)
                                .ok_or_else(|| invalid("delete source edge locator stale"))?;
                            if !p
                                .wires
                                .runs
                                .iter()
                                .flat_map(|run| &run.edges)
                                .any(|edge| edge == &actual.edge)
                            {
                                return Err(invalid("delete source edge is not covered"));
                            }
                            if let Some(route) = wires.edge_route.get(key) {
                                let actual = wires
                                    .routes
                                    .get(route)
                                    .ok_or_else(|| invalid("delete source route locator stale"))?;
                                if !p.wires.routes.iter().any(|route| route == actual) {
                                    return Err(invalid("delete source route is not covered"));
                                }
                            }
                            Ok(())
                        })?;
                    }
                }
            }
            if let Some(refs) = self.current_members.references.node_refs((graph, id)) {
                refs.try_visit_borrowed(|reference, _| {
                    match reference {
                        AttachmentRef::Comment(id) => check_comment(*id)?,
                        AttachmentRef::Group(id) => {
                            check_group(*id)?;
                            if removed_group(*id) {
                                if let Some(children) =
                                    self.current_members.references.group_children(graph, *id)
                                {
                                    children.try_visit_borrowed(|child, _| check_group(*child))?;
                                }
                                if self.current_members.group_pins(graph).get(id).is_some() {
                                    check_pins(*id)?;
                                }
                            }
                        }
                        AttachmentRef::GroupPin(id, _) => check_pins(*id)?,
                        AttachmentRef::EventEntry(id) => {
                            let actual = self
                                .current_members
                                .event(*id)
                                .ok_or_else(|| invalid("delete source event locator stale"))?;
                            if !p
                                .events
                                .iter()
                                .any(|row| row.id == *id && &row.before == actual)
                            {
                                return Err(invalid("delete source event is not covered"));
                            }
                        }
                        AttachmentRef::Handler(id) => {
                            let actual = self
                                .current_members
                                .handler(*id)
                                .ok_or_else(|| invalid("delete source handler locator stale"))?;
                            if !p
                                .handler_runs
                                .iter()
                                .flat_map(|run| &run.handlers)
                                .any(|handler| handler == actual)
                            {
                                return Err(invalid("delete source handler is not covered"));
                            }
                        }
                    }
                    Ok(())
                })?;
            }
            Ok(())
        })
    }

    pub(super) fn apply_node_delete(
        &self,
        delta: &LocalNodeDelete,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        delta.validate(self.base.asset)?;
        if !self.indexed_definition() {
            return Err(invalid("local delete requires owning standalone Program"));
        }
        let target = delta.target()?;
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.base.document.definition().id {
            return Err(invalid("delete Definition differs"));
        }
        let p = &delta.node_delete;
        self.validate_delete_source_coverage(delta, reverse)?;
        if !reverse && !exact_json_eq(&self.plan_node_delete(&p.request)?, delta) {
            return Err(invalid("delete actual original closure differs"));
        }
        let removed_nodes = p.node_runs.iter().map(|r| r.nodes.len()).sum::<usize>();
        let removed_pins = p
            .node_runs
            .iter()
            .flat_map(|r| &r.nodes)
            .map(|n| n.node.pins.len())
            .sum::<usize>();
        let removed_handlers = p
            .handler_runs
            .iter()
            .map(|r| r.handlers.len())
            .sum::<usize>();
        let removed_group_pins = p
            .group_pins
            .iter()
            .map(|r| r.before.as_ref().map_or(0, Vec::len) - r.after.as_ref().map_or(0, Vec::len))
            .sum::<usize>();
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete current graph absent"))?;
        if members.len() != p.before_graph_nodes - if reverse { removed_nodes } else { 0 }
            || self.indexes().live_pin_count()
                != p.before_definition_pins - if reverse { removed_pins } else { 0 }
            || self.current_members.handlers_len()
                != p.before_handlers - if reverse { removed_handlers } else { 0 }
            || self.current_members.group_pin_count(graph)
                != p.before_group_pin_entries - if reverse { removed_group_pins } else { 0 }
        {
            return Err(invalid("delete current counts differ"));
        }
        let mut next = self.clone();
        let mut work = CollectionEditStats::default();
        macro_rules! add_work {
            ($w:expr) => {
                work = work
                    .checked_add($w)
                    .map_err(|_| invalid("delete COW work overflow"))?;
            };
        }
        let mut members = members.clone();
        let mut indexes = self.indexes().clone();
        // The original inverse inserts all endpoints before any restored relation.
        if reverse {
            for run in &p.node_runs {
                let mut left = run.left;
                for image in &run.nodes {
                    let expected = NodeImage {
                        node: Arc::new(image.node.clone()),
                        presentation: image.presentation.clone(),
                    };
                    let (root, w) = members
                        .insert_between(
                            image.node.id,
                            Arc::new(expected),
                            left,
                            run.right,
                            MemberBudget::UNRESTRICTED,
                        )
                        .map_err(|_| {
                            invalid("delete inverse live/retired value or stable anchors differ")
                        })?;
                    members = root;
                    add_work!(w);
                    self.check_node_raw_domain(&image.node)?;
                    indexes =
                        indexes.replaced((graph, image.node.id), None, Some(&image.node), true)?;
                    add_work!(indexes.edit_work());
                    indexes.update_presentation(graph, false, image.presentation.is_some())?;
                    add_work!(indexes.edit_work());
                    left = Some(image.node.id);
                }
            }
        }
        let old_wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("delete wire root absent"))?;
        let mut wires = old_wires.graph(graph).clone();
        wires.edit_stats = Default::default();
        let removed_edges = p.wires.runs.iter().map(|r| r.edges.len()).sum::<usize>();
        if wires.edges.len() != p.wires.before_edge_count - if reverse { removed_edges } else { 0 }
            || wires.routes.len()
                != p.wires.before_route_count - if reverse { p.wires.routes.len() } else { 0 }
        {
            return Err(invalid("delete current wire counts differ"));
        }
        if !reverse {
            wire_kernel::remove(&mut wires, &p.wires.runs, &p.wires.routes)?;
        }
        let edge_refs: Vec<_> = p.wires.runs.iter().flat_map(|r| r.edges.iter()).collect();
        indexes = indexes.wire_references(graph, &edge_refs, None, &p.wires.routes, reverse)?;
        add_work!(indexes.edit_work());
        indexes = indexes.group_pin_references(
            graph,
            p.group_pins.iter().map(|r| {
                if reverse {
                    (r.after.as_deref(), r.before.as_deref())
                } else {
                    (r.before.as_deref(), r.after.as_deref())
                }
            }),
        )?;
        add_work!(indexes.edit_work());
        let mut current = self.current_members.clone();
        let mut groups = self
            .groups
            .get(&graph)
            .ok_or_else(|| invalid("delete group root absent"))?
            .clone();
        for row in &p.groups {
            let (before, after) = if reverse {
                (row.after.as_ref(), Some(&row.before))
            } else {
                (Some(&row.before), row.after.as_ref())
            };
            if !exact_json_eq(&groups.get(&row.id), &before) {
                return Err(invalid("delete exact current group differs"));
            }
            if before.is_none()
                && (current.comments(graph).get(&row.id).is_some()
                    || wires.routes.get(&row.id).is_some())
            {
                return Err(invalid("restored group presentation identity collides"));
            }
            let (root, w) = match after {
                Some(value) => groups.inserted(row.id, value.clone()),
                None => groups.removed(&row.id),
            };
            groups = root;
            add_work!(w);
            let (root, w) = current.replace_group_metadata(graph, row.id, before, after)?;
            current = root;
            add_work!(w);
            indexes = indexes.attachment_references(
                graph,
                before.into_iter().flat_map(|g| g.members.iter().copied()),
                after.into_iter().flat_map(|g| g.members.iter().copied()),
            )?;
            add_work!(indexes.edit_work());
            let old = before.map_or(Ok(0), |g| {
                node_budget::native(g, true).and_then(|n| node_budget::sum(&[n, 512]))
            })?;
            let new = after.map_or(Ok(0), |g| {
                node_budget::native(g, true).and_then(|n| node_budget::sum(&[n, 512]))
            })?;
            next.aux_native = next
                .aux_native
                .checked_sub(old)
                .and_then(|n| n.checked_add(new))
                .ok_or_else(|| invalid("delete current group native overflow"))?;
        }
        let (group_tables, w) = self.groups.inserted(graph, groups);
        next.groups = group_tables;
        add_work!(w);
        for row in &p.comments {
            let (before, after) = if reverse {
                (&row.after, &row.before)
            } else {
                (&row.before, &row.after)
            };
            let (root, w) = current.replace_comment(graph, row.id, before, after)?;
            current = root;
            add_work!(w);
            indexes = indexes.attachment_references(
                graph,
                before.members.iter().copied(),
                after.members.iter().copied(),
            )?;
            add_work!(indexes.edit_work());
        }
        for row in &p.group_pins {
            let (before, after) = if reverse {
                (row.after.as_deref(), row.before.as_deref())
            } else {
                (row.before.as_deref(), row.after.as_deref())
            };
            let (root, w) =
                current.replace_group_pins_exact(graph, row.group, before, after, reverse)?;
            current = root;
            add_work!(w);
        }
        for row in &p.events {
            let (before, after) = if reverse {
                (&row.after, &row.before)
            } else {
                (&row.before, &row.after)
            };
            let (root, w) = current.replace_event(graph, row.id, before, after)?;
            current = root;
            add_work!(w);
            indexes = indexes.attachment_references(graph, before.entry, after.entry)?;
            add_work!(indexes.edit_work());
        }
        for run in &p.handler_runs {
            let mut left = run.left;
            for handler in &run.handlers {
                let (root, w) = if reverse {
                    current.restore_handler(handler.id, handler, left, run.right)
                } else {
                    current.retire_handler(handler.id, handler)
                }?;
                current = root;
                add_work!(w);
                indexes = indexes.attachment_references(
                    graph,
                    (!reverse).then_some(handler.entry),
                    reverse.then_some(handler.entry),
                )?;
                add_work!(indexes.edit_work());
                left = Some(handler.id);
            }
        }
        next.current_members = current;
        // All outgoing/incoming and auxiliary references were removed first.
        if !reverse {
            for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
                let expected = NodeImage {
                    node: Arc::new(image.node.clone()),
                    presentation: image.presentation.clone(),
                };
                if indexes.reference_count((graph, image.node.id)) != 0 {
                    return Err(invalid("delete still has live references"));
                }
                let (root, w) = members
                    .retire_exact(&image.node.id, &expected, MemberBudget::UNRESTRICTED)
                    .map_err(|_| invalid("delete current exact node differs"))?;
                members = root;
                add_work!(w);
                indexes =
                    indexes.replaced((graph, image.node.id), Some(&image.node), None, false)?;
                add_work!(indexes.edit_work());
                indexes.update_presentation(graph, image.presentation.is_some(), false)?;
                add_work!(indexes.edit_work());
            }
        }
        let (tables, w) = self.node_tables.inserted(graph, members);
        next.node_tables = tables;
        add_work!(w);
        next.node_indexes = Some(indexes);
        for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
            let key = (graph, image.node.id);
            let original = next.node_tables.get(&graph).and_then(|m| m.get(&key.1));
            let (dirty, w) = if original == next.base_image(key) {
                next.changed_nodes.removed(&key)
            } else {
                next.changed_nodes.inserted(key, ())
            };
            next.changed_nodes = dirty;
            add_work!(w);
            next.text_bytes = if reverse {
                next.text_bytes.checked_add(node_text(&image.node))
            } else {
                next.text_bytes.checked_sub(node_text(&image.node))
            }
            .filter(|n| *n <= DefinitionLimits::default().text_bytes)
            .ok_or_else(|| invalid("delete text budget"))?;
        }
        if reverse {
            for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
                let lookup = next.delete_lookup(graph, &image.node, p)?;
                lookup
                    .validate_node_signature(graph, &image.node)
                    .map_err(|e| invalid(e.to_string()))?;
                let projection = node_projection_metrics::measure_body_with_row_lookup(
                    delta.asset,
                    next.schema_source(),
                    graph,
                    &image.node,
                    &next.base.registry,
                    next.indexes()
                        .node_compact_bytes((graph, image.node.id))
                        .ok_or_else(|| invalid("delete restored record metric absent"))?
                        as u64,
                    next.base.environment.as_ref().unwrap().row_schema(),
                    lookup.row_lookup(&image.node.property)?,
                    |_| Ok(()),
                )?;
                let mut indexes = next.indexes().clone();
                indexes.set_projection((graph, image.node.id), projection)?;
                add_work!(indexes.edit_work());
                next.node_indexes = Some(indexes);
            }
            wire_kernel::restore_edges(&mut wires, &p.wires.runs)?;
            for run in &p.wires.runs {
                for edge in &run.edges {
                    let from = next
                        .node_tables
                        .get(&graph)
                        .and_then(|m| m.get(&edge.from_node))
                        .ok_or_else(|| invalid("delete restored wire source missing"))?;
                    let to = next
                        .node_tables
                        .get(&graph)
                        .and_then(|m| m.get(&edge.to_node))
                        .ok_or_else(|| invalid("delete restored wire target missing"))?;
                    let source = from
                        .node
                        .pin_index(edge.from_pin)
                        .and_then(|i| from.node.pin(i))
                        .ok_or_else(|| invalid("delete restored source Pin missing"))?;
                    let destination = to
                        .node
                        .pin_index(edge.to_pin)
                        .and_then(|i| to.node.pin(i))
                        .ok_or_else(|| invalid("delete restored target Pin missing"))?;
                    let ty = crate::wire_rules::validate_connection_shape(
                        from.node.id,
                        to.node.id,
                        source,
                        destination,
                    )
                    .map_err(|e| invalid(format!("delete restored wire shape {e:?}")))?;
                    if !next
                        .schema_source()
                        .pin_types_compatible(destination.data_type, ty)
                    {
                        return Err(invalid("delete restored wire provenance differs"));
                    }
                }
            }
            for route in &p.wires.routes {
                if next
                    .current_members
                    .comments(graph)
                    .get(&route.id)
                    .is_some()
                    || next.groups.get(&graph).unwrap().get(&route.id).is_some()
                {
                    return Err(invalid("delete restored route identity collides"));
                }
                wires.insert_route(route)?;
            }
        }
        if wires.route_points > DefinitionLimits::default().connections.saturating_mul(4)
            || next
                .current_members
                .fixed_presentation_text(graph)
                .checked_add(wires.presentation_text_bytes as u64)
                .is_none_or(|n| n > DefinitionLimits::default().text_bytes as u64)
        {
            return Err(invalid("delete restored presentation budget"));
        }
        let (roots, w) = old_wires.replacing(graph, wires.clone())?;
        next.wires = Some(roots);
        add_work!(w);
        add_work!(wires.edit_stats);
        let bytes = self.node_delete_bytes(delta, reverse)?;
        next.encoded_upper_bound = (self.encoded_upper_bound as i128)
            .checked_add(if reverse { -bytes } else { bytes })
            .filter(|n| *n >= 0 && *n <= MAX_BODY_BYTES as i128)
            .ok_or_else(|| invalid("delete canonical byte budget"))?
            as usize;
        next.collection_edit_stats = work;
        next.refresh_retained_native()?;
        next.validate_delete_attachments(delta)?;
        if reverse && !exact_json_eq(&next.plan_node_delete(&p.request)?, delta) {
            return Err(invalid(
                "delete inverse does not recover the original complete closure",
            ));
        }
        Ok(next)
    }

    /// Replanning cannot validate data that the next deletion would erase.
    /// Validate the affected output rows and their actual parent/peer closure
    /// against the same pure author rules used by the full canonical reader.
    fn validate_delete_attachments(
        &self,
        delta: &LocalNodeDelete,
    ) -> Result<(), ProjectCommandError> {
        use blueprint_definition::GraphPresentation;
        let GraphTarget::Definition { graph, .. } = delta.target()?;
        let p = &delta.node_delete;
        for handler in p.handler_runs.iter().flat_map(|run| &run.handlers) {
            self.visit_event_parameter_consumers(graph, handler.event, |_, id| {
                let image = self
                    .node_tables
                    .get(&graph)
                    .and_then(|members| members.get(&id))
                    .ok_or_else(|| invalid("delete output parameter consumer locator stale"))?;
                self.current_node_signature_lookup(graph, &image.node)?
                    .validate_node_signature(graph, &image.node)
                    .map_err(|error| invalid(error.to_string()))
            })?;
        }
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete output node root missing"))?;
        let groups = self
            .groups
            .get(&graph)
            .ok_or_else(|| invalid("delete output group root missing"))?;
        let limits = DefinitionLimits::default();
        if groups.len() > limits.nodes
            || self.current_members.group_pin_count(graph) > limits.connections
        {
            return Err(invalid("delete output attachment count budget"));
        }
        let mut affected = BTreeSet::new();
        for row in &p.comments {
            let value = self
                .current_members
                .comments(graph)
                .get(&row.id)
                .ok_or_else(|| invalid("delete output comment missing"))?;
            if !GraphPresentation::validate_comment_row(row.id, value, limits, |id| {
                members.get(&id).is_some()
            }) {
                return Err(invalid("delete output comment is not legal author data"));
            }
        }
        for row in &p.groups {
            if groups.get(&row.id).is_some() {
                affected.insert(row.id);
            }
        }
        for row in &p.group_pins {
            if let Some(pins) = self.current_members.group_pins(graph).get(&row.group) {
                if !GraphPresentation::validate_group_pin_row(
                    pins,
                    groups.get(&row.group),
                    limits.connections,
                    |node, pin| {
                        self.indexes()
                            .live_pin_position((graph, node), pin)
                            .is_some_and(|index| {
                                members
                                    .get(&node)
                                    .is_some_and(|image| image.node.pins.get(index) == Some(&pin))
                            })
                    },
                ) {
                    return Err(invalid(
                        "delete output group Pin member/identity/uniqueness differs",
                    ));
                }
                affected.insert(row.group);
            }
        }
        for id in &affected {
            let group = groups
                .get(id)
                .ok_or_else(|| invalid("delete output group absent"))?;
            if !GraphPresentation::validate_group_row(
                *id,
                group,
                limits,
                |id| members.get(&id).is_some(),
                |id| groups.get(&id),
            ) {
                return Err(invalid(
                    "delete output group parent/member chain is invalid",
                ));
            }
        }
        for id in affected {
            let group = groups
                .get(&id)
                .ok_or_else(|| invalid("delete output group absent"))?;
            for node in &group.members {
                if let Some(refs) = self.current_members.references.node_refs((graph, *node)) {
                    refs.try_visit_borrowed(|reference, _| {
                        if let AttachmentRef::Group(peer) = reference {
                            let other = groups
                                .get(peer)
                                .ok_or_else(|| invalid("delete output group peer locator stale"))?;
                            if !GraphPresentation::groups_overlap_compatible(
                                id,
                                group,
                                *peer,
                                other,
                                groups.len().saturating_add(1),
                                |id| groups.get(&id),
                            ) {
                                return Err(invalid(
                                    "delete output groups overlap without ancestry",
                                ));
                            }
                        }
                        Ok(())
                    })?;
                }
            }
        }
        for row in &p.events {
            let event = self
                .current_members
                .event(row.id)
                .ok_or_else(|| invalid("delete output event absent"))?;
            if let Some(entry) = event.entry {
                if self.current_members.main_event_graph() != Some(graph)
                    || !members
                        .get(&entry)
                        .is_some_and(|image| image.node.template == NodeTemplate::BeginPlay)
                {
                    return Err(invalid(
                        "delete output event entry identity/template differs",
                    ));
                }
            }
        }
        for handler in p.handler_runs.iter().flat_map(|run| &run.handlers) {
            if let Some(current) = self.current_members.handler(handler.id) {
                let event = self
                    .current_members
                    .event(current.event)
                    .ok_or_else(|| invalid("delete output handler event absent"))?;
                if current.graph != graph
                    || current.host_event.trim().is_empty()
                    || !members
                        .get(&current.entry)
                        .is_some_and(|image| image.node.template == NodeTemplate::BeginPlay)
                    || event.entry.is_some_and(|entry| entry != current.entry)
                    || event
                        .host_event
                        .as_ref()
                        .is_some_and(|host| *host != current.host_event)
                    || (current.host_event == "behavior.custom" && current.target.is_some())
                    || current.target.is_some_and(|id| {
                        self.signature_metrics.as_ref().is_none_or(|cache| {
                            blueprint_definition::SignatureLookup::binding(cache.as_ref(), id)
                                .is_none_or(|binding| binding.kind != BindingKind::LocalTarget)
                        })
                    })
                {
                    return Err(invalid("delete output handler provenance/entry differs"));
                }
                if let Document::Program(document) = &self.base.document {
                    behavior::validate_handler_host(
                        event,
                        current,
                        &document.attachment.slot,
                        &crate::StandaloneBehaviorHost,
                    )?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn prepare_node_delete(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_node_delete_capture(asset, revision, request, None)
    }
    pub(super) fn prepare_node_delete_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        mut candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !self.indexed_definition() {
            return Ok(None);
        }
        if asset != self.base.asset
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return Err(invalid("delete source/revision differs"));
        }
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("delete author revision exhausted"))?;
        let delta = self.plan_node_delete(request)?;
        let next = self.apply_node_delete(&delta, false)?;
        let (diff, reverse_diff) = self.node_delete_diffs(&delta, &next, revision)?;
        if node_budget::sum(&[
            node_budget::compact_count(&diff)?,
            node_budget::compact_count(&reverse_diff)?,
        ])? > MAX_MOVE_DIFF_BYTES as u64
        {
            return Err(invalid("delete paired Diff budget"));
        }
        capture_definition_candidate(candidate, next);
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }

    fn node_delete_bytes(
        &self,
        delta: &LocalNodeDelete,
        reverse: bool,
    ) -> Result<i128, ProjectCommandError> {
        let p = &delta.node_delete;
        let GraphTarget::Definition { graph, .. } = delta.target()?;
        let mut bytes = 0i128;
        let mut count = p.before_graph_nodes;
        let removed_presentations = p
            .node_runs
            .iter()
            .flat_map(|r| &r.nodes)
            .filter(|n| n.presentation.is_some())
            .count();
        let mut presentations = self
            .indexes()
            .presentation_count(graph)
            .ok_or_else(|| invalid("delete presentation count absent"))?
            .checked_add(if reverse { removed_presentations } else { 0 })
            .ok_or_else(|| invalid("delete presentation count overflow"))?;
        for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
            bytes -= pretty_record_contribution(&image.node, 16) as i128
                + if count == 1 { 32 } else { 18 };
            count -= 1;
            if let Some(pres) = &image.presentation {
                bytes -= pretty_record_contribution(pres, 18) as i128
                    + serde_json::to_string(&image.node.id).unwrap().len() as i128
                    + if presentations == 1 { 38 } else { 22 };
                presentations -= 1;
            }
        }
        for row in &p.comments {
            bytes += pretty_record_contribution(&row.after, 18) as i128
                - pretty_record_contribution(&row.before, 18) as i128;
        }
        let mut groups = self.groups.get(&graph).unwrap().len()
            + if reverse {
                p.groups.iter().filter(|r| r.after.is_none()).count()
            } else {
                0
            };
        for row in &p.groups {
            bytes += delete_map_bytes(row.id, Some(&row.before), row.after.as_ref(), groups);
            if row.after.is_none() {
                groups -= 1;
            }
        }
        let mut pins = self.current_members.group_pins(graph).len()
            + if reverse {
                p.group_pins.iter().filter(|r| r.after.is_none()).count()
            } else {
                0
            };
        for row in &p.group_pins {
            bytes += delete_map_bytes(row.group, row.before.as_ref(), row.after.as_ref(), pins);
            if row.after.is_none() {
                pins -= 1;
            }
        }
        for row in &p.events {
            bytes += pretty_record_contribution(&row.after, 10) as i128
                - pretty_record_contribution(&row.before, 10) as i128;
        }
        let mut handlers = p.before_handlers;
        for handler in p.handler_runs.iter().flat_map(|r| &r.handlers) {
            bytes -= pretty_record_contribution(handler, 10) as i128
                + if handlers == 1 { 20 } else { 12 };
            handlers -= 1;
        }
        bytes += wire_kernel::removal_byte_change(
            p.wires.before_edge_count,
            p.wires.before_route_count,
            &p.wires.runs,
            &p.wires.routes,
        )?;
        Ok(bytes)
    }

    fn node_delete_diffs(
        &self,
        delta: &LocalNodeDelete,
        next: &Working,
        revision: u64,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let target = delta.target()?;
        let GraphTarget::Definition { definition, graph } = target;
        let p = &delta.node_delete;
        let mut before = cell_semantics::SemanticSnapshot::new(name("cell.blueprint"), revision);
        for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
            let lookup = self.delete_lookup(graph, &image.node, p)?;
            let family = self.node_family_with_lookup(
                graph,
                &NodeImage {
                    node: Arc::new(image.node.clone()),
                    presentation: image.presentation.clone(),
                },
                revision,
                &lookup,
            )?;
            for mut row in family.nodes {
                // Wire relations have their one shared kernel below; added Pin rows
                // must not contain the same relation a second time on inverse.
                row.relations
                    .retain(|r| r.kind.as_str() != "blueprint.connected_to");
                before.nodes.push(row);
            }
        }
        for handler in p.handler_runs.iter().flat_map(|r| &r.handlers) {
            before.nodes.push(behavior::handler_snapshot_node(
                delta.asset.into_raw(),
                definition,
                handler,
            )?);
        }
        before.canonicalize();
        let after = cell_semantics::SemanticSnapshot::new(name("cell.blueprint"), revision + 1);
        let mut forward = cell_semantics::diff_complete_snapshots(&before, &after)
            .map_err(|e| invalid(e.to_string()))?;
        let mut backward = cell_semantics::diff_complete_snapshots(&after, &before)
            .map_err(|e| invalid(e.to_string()))?;
        let mut record =
            |reference: SemanticRef, field: &str, a: Option<String>, b: Option<String>| {
                if a == b {
                    return;
                }
                forward.changes.push(SemanticChange::PropertyChanged {
                    target: reference.clone(),
                    property: name(field),
                    before: a.clone().map(SemanticValue::Text),
                    after: b.clone().map(SemanticValue::Text),
                });
                backward.changes.push(SemanticChange::PropertyChanged {
                    target: reference,
                    property: name(field),
                    before: b.map(SemanticValue::Text),
                    after: a.map(SemanticValue::Text),
                });
            };
        let mut node_anchors = BTreeSet::new();
        for run in &p.node_runs {
            node_anchors.extend(run.left);
            node_anchors.extend(run.right);
            for image in &run.nodes {
                node_anchors.insert(image.node.id);
                let reference = node_semantic_ref(delta.asset.into_raw(), target, image.node.id);
                record(
                    reference.clone(),
                    "behavior.node_record",
                    Some(serde_json::to_string(&image.node).unwrap()),
                    None,
                );
                record(
                    reference,
                    "behavior.node_presentation",
                    Some(serde_json::to_string(&image.presentation).unwrap()),
                    None,
                );
            }
        }
        let nm = self.node_tables.get(&graph).unwrap();
        let na = next.node_tables.get(&graph).unwrap();
        for id in node_anchors {
            let anchor = |m: &NodeMembers| {
                m.get(&id).map(|_|serde_json::json!({"previous":m.previous(&id).unwrap(),"next":m.next(&id).unwrap()}).to_string())
            };
            record(
                node_semantic_ref(delta.asset.into_raw(), target, id),
                "behavior.node_order_anchor",
                anchor(nm),
                anchor(na),
            );
        }
        for row in &p.comments {
            record(
                crate::graph_address::comment_record_semantic_ref(
                    delta.asset.into_raw(),
                    target,
                    row.id,
                ),
                "behavior.comment_record",
                Some(serde_json::to_string(&row.before).unwrap()),
                Some(serde_json::to_string(&row.after).unwrap()),
            );
        }
        for row in &p.groups {
            record(
                crate::graph_address::group_record_semantic_ref(
                    delta.asset.into_raw(),
                    target,
                    row.id,
                ),
                "behavior.group_record",
                Some(serde_json::to_string(&row.before).unwrap()),
                row.after
                    .as_ref()
                    .map(|v| serde_json::to_string(v).unwrap()),
            );
        }
        for row in &p.group_pins {
            record(
                crate::graph_address::group_pins_record_semantic_ref(
                    delta.asset.into_raw(),
                    target,
                    row.group,
                ),
                "behavior.group_pins_record",
                row.before
                    .as_ref()
                    .map(|v| serde_json::to_string(v).unwrap()),
                row.after
                    .as_ref()
                    .map(|v| serde_json::to_string(v).unwrap()),
            );
        }
        for row in &p.events {
            let reference =
                behavior::member_ref(delta.asset.into_raw(), definition, "events", row.id);
            record(
                reference.clone(),
                "behavior.declaration",
                Some(serde_json::to_string(&row.before).unwrap()),
                Some(serde_json::to_string(&row.after).unwrap()),
            );
            record(
                reference,
                "behavior.event_record",
                Some(serde_json::to_string(&row.before).unwrap()),
                Some(serde_json::to_string(&row.after).unwrap()),
            );
        }
        let mut handler_anchors = BTreeSet::new();
        for run in &p.handler_runs {
            handler_anchors.extend(run.left);
            handler_anchors.extend(run.right);
            for handler in &run.handlers {
                handler_anchors.insert(handler.id);
                record(
                    behavior::member_ref(
                        delta.asset.into_raw(),
                        definition,
                        "handlers",
                        handler.id,
                    ),
                    "behavior.handler_record",
                    Some(serde_json::to_string(handler).unwrap()),
                    None,
                );
            }
        }
        let hm = self.current_members.handler_members();
        let ha = next.current_members.handler_members();
        for id in handler_anchors {
            let anchor = |m: &ordered_members::OrderedMembers<
                HandlerId,
                EventHandlerDeclaration,
            >| {
                m.get(&id).map(|_|serde_json::json!({"previous":m.previous(&id).unwrap(),"next":m.next(&id).unwrap()}).to_string())
            };
            record(
                behavior::member_ref(delta.asset.into_raw(), definition, "handlers", id),
                "behavior.handler_order_anchor",
                anchor(hm),
                anchor(ha),
            );
        }
        drop(record);
        let keys = wire_kernel::affected_keys(&p.wires.runs);
        let bw = self.wires.as_ref().unwrap().graph(graph);
        let aw = next.wires.as_ref().unwrap().graph(graph);
        forward.changes.extend(
            wire_kernel::records_diff(delta.asset, target, &keys, &p.wires.routes, bw, aw, false)?
                .changes,
        );
        backward.changes.extend(
            wire_kernel::records_diff(delta.asset, target, &keys, &p.wires.routes, bw, aw, true)?
                .changes,
        );
        for (out, a, b) in [
            (
                &mut forward,
                p.before_graph_nodes,
                nm.len() - p.node_runs.iter().map(|r| r.nodes.len()).sum::<usize>(),
            ),
            (&mut backward, na.len(), p.before_graph_nodes),
        ] {
            out.changes.push(SemanticChange::PropertyChanged {
                target: delta.graph.clone(),
                property: name("blueprint.node_count"),
                before: Some(SemanticValue::Integer(a as i64)),
                after: Some(SemanticValue::Integer(b as i64)),
            });
        }
        // Remove relations before their endpoint rows; inverse creates rows first.
        forward
            .changes
            .sort_by_key(|c| !matches!(c, SemanticChange::RelationRemoved { .. }));
        Ok((forward, backward))
    }
}

fn delete_map_bytes<T: Serialize>(
    id: PresentationId,
    before: Option<&T>,
    after: Option<&T>,
    count: usize,
) -> i128 {
    let value = |v: &T| pretty_record_contribution(v, 18) as i128;
    match (before, after) {
        (Some(a), Some(b)) => value(b) - value(a),
        (Some(a), None) => {
            -value(a)
                - serde_json::to_string(&id).unwrap().len() as i128
                - if count == 1 { 38 } else { 22 }
        }
        (None, Some(b)) => {
            value(b)
                + serde_json::to_string(&id).unwrap().len() as i128
                + if count == 0 { 38 } else { 22 }
        }
        _ => 0,
    }
}

fn delete_geometry(position: &[f32; 2], size: &[f32; 2]) -> bool {
    position
        .iter()
        .chain(size)
        .all(|v| v.is_finite() && v.abs() <= 10_000_000.)
        && size.iter().all(|v| *v > 0.)
}

#[cfg(test)]
#[path = "node_delete_tests.rs"]
mod tests;
