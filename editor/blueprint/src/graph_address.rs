//! One canonical semantic path boundary for complete explicitly scoped graphs.
use crate::{BlueprintPinId, ConnectionData, GraphTarget, NodeId, PresentationId};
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

/// Read-only author Diff witness; this is not a queryable canvas node or a write target.
pub fn connection_record_semantic_ref(
    document: CellId,
    graph: GraphTarget,
    edge: &ConnectionData,
) -> SemanticRef {
    reference(
        document,
        "blueprint.connection_record",
        format!(
            "{}/connections/{}/{}/{}/{}",
            graph.graph_path(),
            edge.from_node,
            edge.from_pin,
            edge.to_node,
            edge.to_pin
        ),
    )
}

/// Parse every typed identity and require the complete canonical Ref to match.
/// Callers must compare the returned document and graph to their owning scope.
pub fn parse_connection_record_target(
    record: &SemanticRef,
) -> Option<(CellId, GraphTarget, ConnectionData)> {
    let SemanticIdentity::DocumentPath { document, path } = &record.identity else {
        return None;
    };
    let (prefix, to_pin) = path.as_str().rsplit_once('/')?;
    let (prefix, to_node) = prefix.rsplit_once('/')?;
    let (prefix, from_pin) = prefix.rsplit_once('/')?;
    let (prefix, from_node) = prefix.rsplit_once('/')?;
    let graph = GraphTarget::parse_graph_path(prefix.strip_suffix("/connections")?)?;
    let edge = ConnectionData {
        from_node: from_node.parse().ok()?,
        from_pin: from_pin.parse().ok()?,
        to_node: to_node.parse().ok()?,
        to_pin: to_pin.parse().ok()?,
    };
    (connection_record_semantic_ref(*document, graph, &edge) == *record)
        .then_some((*document, graph, edge))
}

/// Read-only author Diff witness for one persisted presentation route.
pub fn wire_route_record_semantic_ref(
    document: CellId,
    graph: GraphTarget,
    route: PresentationId,
) -> SemanticRef {
    reference(
        document,
        "blueprint.wire_route_record",
        format!("{}/routes/{route}", graph.graph_path()),
    )
}

/// As with graph/node/pin parsers, the full returned owner is part of the target.
pub fn parse_wire_route_record_target(
    record: &SemanticRef,
) -> Option<(CellId, GraphTarget, PresentationId)> {
    let SemanticIdentity::DocumentPath { document, path } = &record.identity else {
        return None;
    };
    let (prefix, id) = path.as_str().rsplit_once('/')?;
    let graph = GraphTarget::parse_graph_path(prefix.strip_suffix("/routes")?)?;
    let route = id.parse().ok()?;
    (wire_route_record_semantic_ref(*document, graph, route) == *record)
        .then_some((*document, graph, route))
}

/// Read-only witness for one owning group interface row, never a second Pin.
pub fn group_pins_record_semantic_ref(
    document: CellId,
    graph: GraphTarget,
    group: PresentationId,
) -> SemanticRef {
    reference(
        document,
        "blueprint.group_pins_record",
        format!("{}/groups/{group}/pins", graph.graph_path()),
    )
}
/// Exact current author attachment records used by sparse structural Diff.
pub fn comment_record_semantic_ref(
    document: CellId,
    graph: GraphTarget,
    id: PresentationId,
) -> SemanticRef {
    reference(
        document,
        "blueprint.comment_record",
        format!("{}/comments/{id}", graph.graph_path()),
    )
}
pub fn group_record_semantic_ref(
    document: CellId,
    graph: GraphTarget,
    id: PresentationId,
) -> SemanticRef {
    reference(
        document,
        "blueprint.group_record",
        format!("{}/groups/{id}", graph.graph_path()),
    )
}
pub fn parse_group_pins_record_target(
    record: &SemanticRef,
) -> Option<(CellId, GraphTarget, PresentationId)> {
    let SemanticIdentity::DocumentPath { document, path } = &record.identity else {
        return None;
    };
    let prefix = path.as_str().strip_suffix("/pins")?;
    let (prefix, group) = prefix.rsplit_once("/groups/")?;
    let target = GraphTarget::parse_graph_path(prefix)?;
    let group = group.parse::<PresentationId>().ok()?;
    (group_pins_record_semantic_ref(*document, target, group) == *record)
        .then_some((*document, target, group))
}
#[cfg(test)]
mod record_tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};

    fn fixture() -> (CellId, GraphTarget, ConnectionData, PresentationId) {
        let mut ids = SequenceIdGenerator::new(0xabcdef);
        (
            ids.next_raw(),
            GraphTarget::Definition {
                definition: ids.generate(),
                graph: ids.generate(),
            },
            ConnectionData {
                from_node: ids.generate(),
                from_pin: ids.generate(),
                to_node: ids.generate(),
                to_pin: ids.generate(),
            },
            ids.generate(),
        )
    }

    fn path_of(record: &SemanticRef) -> &str {
        let SemanticIdentity::DocumentPath { path, .. } = &record.identity else {
            panic!("expected document path")
        };
        path.as_str()
    }

    #[test]
    fn author_record_paths_and_full_identity_are_canonical() {
        let (document, graph, edge, route) = fixture();
        let connection = connection_record_semantic_ref(document, graph, &edge);
        let routing = wire_route_record_semantic_ref(document, graph, route);
        assert_eq!(
            path_of(&connection),
            "behavior/bpdefinition:00000000-0000-0000-0000-000000abcdf0/graphs/bpgraph:00000000-0000-0000-0000-000000abcdf1/connections/bpnode:00000000-0000-0000-0000-000000abcdf2/bppin:00000000-0000-0000-0000-000000abcdf3/bpnode:00000000-0000-0000-0000-000000abcdf4/bppin:00000000-0000-0000-0000-000000abcdf5"
        );
        assert_eq!(
            path_of(&routing),
            "behavior/bpdefinition:00000000-0000-0000-0000-000000abcdf0/graphs/bpgraph:00000000-0000-0000-0000-000000abcdf1/routes/bppresentation:00000000-0000-0000-0000-000000abcdf6"
        );
        assert_eq!(
            parse_connection_record_target(&connection),
            Some((document, graph, edge.clone()))
        );
        assert_eq!(
            parse_wire_route_record_target(&routing),
            Some((document, graph, route))
        );
        // Other valid scopes retain their actual owner; none aliases this target.
        let mut ids = SequenceIdGenerator::new(400_000);
        let other_document = ids.next_raw();
        let other_graph = GraphTarget::Definition {
            definition: ids.generate(),
            graph: ids.generate(),
        };
        assert_ne!(
            connection,
            connection_record_semantic_ref(other_document, graph, &edge)
        );
        assert_ne!(
            connection,
            connection_record_semantic_ref(document, other_graph, &edge)
        );
        assert_ne!(
            routing,
            wire_route_record_semantic_ref(other_document, graph, route)
        );
        assert_ne!(
            routing,
            wire_route_record_semantic_ref(document, other_graph, route)
        );
        let GraphTarget::Definition {
            definition,
            graph: graph_id,
        } = graph;
        for scoped in [
            GraphTarget::Definition {
                definition: ids.generate(),
                graph: graph_id,
            },
            GraphTarget::Definition {
                definition,
                graph: ids.generate(),
            },
        ] {
            let foreign = connection_record_semantic_ref(document, scoped, &edge);
            assert_eq!(
                parse_connection_record_target(&foreign),
                Some((document, scoped, edge.clone()))
            );
            assert_ne!(connection, foreign);
            assert_ne!(
                routing,
                wire_route_record_semantic_ref(document, scoped, route)
            );
        }
        let other = parse_connection_record_target(&connection_record_semantic_ref(
            other_document,
            graph,
            &edge,
        ))
        .unwrap();
        assert_eq!(other.0, other_document);
        assert_ne!(other.0, document);
        for endpoint in 0..4 {
            let mut changed = edge.clone();
            match endpoint {
                0 => changed.from_node = ids.generate(),
                1 => changed.from_pin = ids.generate(),
                2 => changed.to_node = ids.generate(),
                _ => changed.to_pin = ids.generate(),
            }
            let changed_ref = connection_record_semantic_ref(document, graph, &changed);
            assert_ne!(connection, changed_ref);
            assert_eq!(
                parse_connection_record_target(&changed_ref),
                Some((document, graph, changed))
            );
        }
        assert_ne!(
            routing,
            wire_route_record_semantic_ref(document, graph, ids.generate())
        );
    }

    #[test]
    fn record_parsers_reject_foreign_identity_kind_and_noncanonical_paths() {
        let (document, graph, edge, route) = fixture();
        let connection = connection_record_semantic_ref(document, graph, &edge);
        let routing = wire_route_record_semantic_ref(document, graph, route);
        assert!(parse_connection_record_target(&routing).is_none());
        assert!(parse_wire_route_record_target(&connection).is_none());
        for record in [&connection, &routing] {
            let foreign = SemanticRef::persistent(record.kind.clone(), document);
            assert!(parse_connection_record_target(&foreign).is_none());
            assert!(parse_wire_route_record_target(&foreign).is_none());
        }
        let connection_path = path_of(&connection);
        let route_path = path_of(&routing);
        for path in [
            format!("{connection_path}/extra"),
            connection_path.rsplit_once('/').unwrap().0.to_owned(),
            connection_path.replace("/connections/", "/routes/"),
            connection_path.replacen("bpnode:", "bpgraph:", 1),
            connection_path.replacen("bppin:", "bpnode:", 1),
            connection_path.replacen("bpdefinition:", "bpgraph:", 1),
            connection_path.replacen("bpgraph:", "bpdefinition:", 1),
            connection_path.replace("abcdf3", "ABCDF3"),
            connection_path.replace(
                "00000000-0000-0000-0000-000000abcdf3",
                "00000000000000000000000000abcdf3",
            ),
        ] {
            let bad = reference(document, "blueprint.connection_record", path.clone());
            assert!(
                parse_connection_record_target(&bad).is_none(),
                "accepted {path}"
            );
        }
        for path in [
            format!("{route_path}/extra"),
            route_path.rsplit_once('/').unwrap().0.to_owned(),
            route_path.replace("/routes/", "/connections/"),
            route_path.replace("bppresentation:", "bppin:"),
            route_path.replace("abcdf6", "ABCDF6"),
            route_path.replace(
                "00000000-0000-0000-0000-000000abcdf6",
                "00000000000000000000000000abcdf6",
            ),
        ] {
            let bad = reference(document, "blueprint.wire_route_record", path.clone());
            assert!(
                parse_wire_route_record_target(&bad).is_none(),
                "accepted {path}"
            );
        }
        let foreign_kind = reference(document, "blueprint.node", connection_path.to_owned());
        assert!(parse_connection_record_target(&foreign_kind).is_none());
        let foreign_kind = reference(document, "blueprint.pin", route_path.to_owned());
        assert!(parse_wire_route_record_target(&foreign_kind).is_none());
    }
}
