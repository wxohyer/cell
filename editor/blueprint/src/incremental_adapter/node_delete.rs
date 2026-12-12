//! 蓝图增量适配器节点删除门面：定义删除补丁结构与请求目标解析辅助，并拆分补丁校验、规划覆盖与执行 Diff 子模块。

//! LocalNodeDelete1: one deletion closure over the accepted persistent roots.
//! No full graph, attachment, second history or alternate SDK path is materialized.
use super::*;
use blueprint_definition::{EventHandlerDeclaration, EventId, HandlerId, SignatureShape};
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

fn delete_map_bytes<T: Serialize>(
    id: PresentationId,
    before: Option<&T>,
    after: Option<&T>,
    count: usize,
) -> Result<i128, ProjectCommandError> {
    let value = |v: &T| pretty_record_contribution(v, 18) as i128;
    Ok(match (before, after) {
        (Some(a), Some(b)) => value(b) - value(a),
        (Some(a), None) => {
            -value(a)
                - i128::from(node_budget::compact_count(&id)?)
                - if count == 1 { 38 } else { 22 }
        }
        (None, Some(b)) => {
            value(b)
                + i128::from(node_budget::compact_count(&id)?)
                + if count == 0 { 38 } else { 22 }
        }
        _ => 0,
    })
}

fn delete_geometry(position: &[f32; 2], size: &[f32; 2]) -> bool {
    position
        .iter()
        .chain(size)
        .all(|v| v.is_finite() && v.abs() <= 10_000_000.)
        && size.iter().all(|v| *v > 0.)
}

#[path = "node_delete/apply_and_diffs.rs"]
mod apply_and_diffs;
#[path = "node_delete/patch_validation.rs"]
mod patch_validation;
#[path = "node_delete/plan_and_coverage.rs"]
mod plan_and_coverage;

pub(crate) use patch_validation::{decode, validate_persisted};

#[cfg(test)]
#[path = "node_delete_tests.rs"]
mod tests;
