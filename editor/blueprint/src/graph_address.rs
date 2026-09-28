//! One canonical semantic path boundary for legacy and explicitly scoped graphs.
use crate::{BlueprintPinId, GraphTarget, NodeId};
use cell_id::CellId;
use cell_semantics::{SemanticIdentity, SemanticName, SemanticPath, SemanticRef};

fn reference(document: CellId, kind: &str, path: String) -> SemanticRef {
    SemanticRef::document_path(
        SemanticName::new(kind).expect("built-in kind"),
        document,
        SemanticPath::new(path).expect("typed graph path"),
    )
}
pub fn graph_semantic_ref(document: CellId, graph: GraphTarget) -> SemanticRef {
    reference(document, "blueprint.graph", graph.graph_path())
}
pub fn node_semantic_ref(document: CellId, graph: GraphTarget, node: NodeId) -> SemanticRef {
    reference(document, "blueprint.node", graph.node_path(node))
}
pub fn pin_semantic_ref(
    document: CellId,
    graph: GraphTarget,
    node: NodeId,
    pin: BlueprintPinId,
) -> SemanticRef {
    reference(document, "blueprint.pin", graph.pin_path(node, pin))
}
pub fn parse_graph_target(reference: &SemanticRef) -> Option<(CellId, GraphTarget)> {
    let SemanticIdentity::DocumentPath { document, path } = &reference.identity else {
        return None;
    };
    let graph = GraphTarget::parse_graph_path(path.as_str())?;
    (graph_semantic_ref(*document, graph) == *reference).then_some((*document, graph))
}
pub fn parse_node_target(reference: &SemanticRef) -> Option<(CellId, GraphTarget, NodeId)> {
    let SemanticIdentity::DocumentPath { document, path } = &reference.identity else {
        return None;
    };
    let (graph, node) = GraphTarget::parse_node_path(path.as_str())?;
    (node_semantic_ref(*document, graph, node) == *reference).then_some((*document, graph, node))
}
pub fn parse_pin_target(
    reference: &SemanticRef,
) -> Option<(CellId, GraphTarget, NodeId, BlueprintPinId)> {
    let SemanticIdentity::DocumentPath { document, path } = &reference.identity else {
        return None;
    };
    let (graph, node, pin) = GraphTarget::parse_pin_path(path.as_str())?;
    (pin_semantic_ref(*document, graph, node, pin) == *reference)
        .then_some((*document, graph, node, pin))
}
