//! Shared local wire removal/restore kernel. It has no request, editor or
//! persistence authority; callers validate their own complete semantic closure.
use super::*;
use wire_state::{EdgeKey, GraphWireState};
fn required_nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RemovedRun {
    #[serde(deserialize_with = "required_nullable")]
    pub(super) left: Option<EdgeKey>,
    #[serde(deserialize_with = "required_nullable")]
    pub(super) right: Option<EdgeKey>,
    pub(super) edges: Vec<ConnectionData>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WireRemoval {
    pub(super) before_edge_count: usize,
    pub(super) before_route_count: usize,
    pub(super) runs: Vec<RemovedRun>,
    pub(super) routes: Vec<WireRoute>,
}
pub(super) fn plan_removal(
    wires: &GraphWireState,
    keys: &BTreeSet<EdgeKey>,
) -> Result<WireRemoval, ProjectCommandError> {
    let mut runs = Vec::new();
    let mut routes = BTreeMap::new();
    for key in keys {
        let link = wires
            .edges
            .get(key)
            .ok_or_else(|| invalid("wire adjacency edge missing"))?;
        if let Some(id) = wires.edge_route.get(key) {
            routes.insert(
                *id,
                wires
                    .routes
                    .get(id)
                    .ok_or_else(|| invalid("wire reverse route missing"))?
                    .clone(),
            );
        }
        if link.previous.is_some_and(|p| keys.contains(&p)) {
            continue;
        }
        let mut cursor = Some(*key);
        let mut edges = Vec::new();
        let right;
        loop {
            let current = cursor.ok_or_else(|| invalid("wire run cursor missing"))?;
            let link = wires
                .edges
                .get(&current)
                .ok_or_else(|| invalid("wire run edge missing"))?;
            edges.push(link.edge.clone());
            cursor = link.next;
            if cursor.is_none_or(|next| !keys.contains(&next)) {
                right = cursor;
                break;
            }
            if edges.len() > keys.len() {
                return Err(invalid("wire chain cycle"));
            }
        }
        runs.push(RemovedRun {
            left: link.previous,
            right,
            edges,
        });
    }
    runs.sort_by_key(|r| EdgeKey::from(&r.edges[0]));

    Ok(WireRemoval {
        before_edge_count: wires.edges.len(),
        before_route_count: wires.routes.len(),
        runs,
        routes: routes.into_values().collect(),
    })
}
pub(super) fn remove(
    wires: &mut GraphWireState,
    runs: &[RemovedRun],
    routes: &[WireRoute],
) -> Result<(), ProjectCommandError> {
    for route in routes {
        wires.remove_route(route)?;
    }
    for edge in runs.iter().flat_map(|r| &r.edges) {
        wires.remove_edge(EdgeKey::from(edge))?;
    }
    Ok(())
}
pub(super) fn restore_edges(
    wires: &mut GraphWireState,
    runs: &[RemovedRun],
) -> Result<(), ProjectCommandError> {
    for run in runs {
        let mut previous = run.left;
        for edge in &run.edges {
            wires.insert_between(edge, previous, run.right)?;
            previous = Some(EdgeKey::from(edge));
        }
    }
    Ok(())
}
pub(super) fn affected_keys(runs: &[RemovedRun]) -> BTreeSet<EdgeKey> {
    let mut keys = BTreeSet::new();
    for run in runs {
        keys.extend(run.edges.iter().map(EdgeKey::from));
        keys.extend(run.left);
        keys.extend(run.right);
    }
    keys
}
fn wire_compact<T: ?Sized + Serialize>(value: &T) -> Result<String, ProjectCommandError> {
    let text = serde_json::to_string(value).map_err(|e| invalid(e.to_string()))?;
    #[cfg(test)]
    node_budget::record_json_output_work(text.len() as u64);
    Ok(text)
}
#[derive(Serialize)]
struct OrderAnchor {
    previous: Option<EdgeKey>,
    next: Option<EdgeKey>,
}
pub(super) fn records_diff(
    asset: AssetId,
    target: GraphTarget,
    keys: &BTreeSet<EdgeKey>,
    routes: &[WireRoute],
    before: &GraphWireState,
    after: &GraphWireState,
    reverse: bool,
) -> Result<SemanticDiff, ProjectCommandError> {
    let (old, new) = if reverse {
        (after, before)
    } else {
        (before, after)
    };
    let mut changes = Vec::new();
    let mut records = BTreeMap::new();
    for key in keys.iter().copied() {
        let a = old.edges.get(&key);
        let b = new.edges.get(&key);
        let edge = a
            .or(b)
            .ok_or_else(|| invalid("wire diff edge missing"))?
            .edge
            .clone();
        if a.is_some() != b.is_some() {
            let relation = cell_semantics::SemanticRelation {
                kind: name("blueprint.connected_to"),
                source: pin_semantic_ref(asset.into_raw(), target, key.from_node, key.from_pin),
                target: pin_semantic_ref(asset.into_raw(), target, key.to_node, key.to_pin),
                label: None,
            };
            changes.push(if a.is_some() {
                SemanticChange::RelationRemoved { relation }
            } else {
                SemanticChange::RelationAdded { relation }
            });
        }
        let reference =
            crate::graph_address::connection_record_semantic_ref(asset.into_raw(), target, &edge);
        let mut add = |field: &str, a: Option<String>, b: Option<String>| {
            if a == b {
                return;
            }
            let sort = (
                wire_compact(&reference).expect("typed Ref"),
                field.to_string(),
            );
            records.insert(
                sort,
                SemanticChange::PropertyChanged {
                    target: reference.clone(),
                    property: name(field),
                    before: a.map(SemanticValue::Text),
                    after: b.map(SemanticValue::Text),
                },
            );
        };
        if a.is_some() != b.is_some() {
            add(
                "behavior.connection_record",
                a.map(|l| wire_compact(&l.edge).unwrap()),
                b.map(|l| wire_compact(&l.edge).unwrap()),
            );
        }
        let anchor = |l: &wire_state::EdgeLink| {
            wire_compact(&OrderAnchor {
                previous: l.previous,
                next: l.next,
            })
            .unwrap()
        };
        add(
            "behavior.connection_order_anchor",
            a.map(anchor),
            b.map(anchor),
        );
    }
    // Relations removed before additions regardless of EdgeKey tuple ordering.
    changes.sort_by_key(|change| matches!(change, SemanticChange::RelationAdded { .. }));
    for route in routes {
        let reference = crate::graph_address::wire_route_record_semantic_ref(
            asset.into_raw(),
            target,
            route.id,
        );
        let a = old.routes.get(&route.id).map(|r| wire_compact(r).unwrap());
        let b = new.routes.get(&route.id).map(|r| wire_compact(r).unwrap());
        records.insert(
            (
                wire_compact(&reference).unwrap(),
                "behavior.wire_route_record".into(),
            ),
            SemanticChange::PropertyChanged {
                target: reference,
                property: name("behavior.wire_route_record"),
                before: a.map(SemanticValue::Text),
                after: b.map(SemanticValue::Text),
            },
        );
    }
    changes.extend(records.into_values());
    if old.edges.len() != new.edges.len() {
        changes.push(SemanticChange::PropertyChanged {
            target: graph_semantic_ref(asset.into_raw(), target),
            property: name("blueprint.connection_count"),
            before: Some(SemanticValue::Integer(old.edges.len() as i64)),
            after: Some(SemanticValue::Integer(new.edges.len() as i64)),
        });
    }
    Ok(SemanticDiff { changes })
}

fn wire_pretty<T: ?Sized + Serialize>(value: &T) -> Result<String, ProjectCommandError> {
    let text = serde_json::to_string_pretty(value).map_err(|e| invalid(e.to_string()))?;
    #[cfg(test)]
    node_budget::record_json_output_work(text.len() as u64);
    Ok(text)
}
pub(super) fn removal_byte_change(
    before_edge_count: usize,
    before_route_count: usize,
    runs: &[RemovedRun],
    routes: &[WireRoute],
) -> Result<i128, ProjectCommandError> {
    let mut removed = 0usize;
    let mut bytes = 0i128;
    for edge in runs.iter().flat_map(|r| &r.edges) {
        let text = wire_pretty(edge).map_err(|e| invalid(e.to_string()))?;
        bytes -= (text.len() + text.bytes().filter(|b| *b == b'\n').count() * 16 + 18) as i128;
        removed += 1;
    }
    if removed > 0 && removed == before_edge_count {
        bytes -= 14;
    }
    for route in routes {
        let text = wire_pretty(route).map_err(|e| invalid(e.to_string()))?;
        let key = wire_compact(&route.id).map_err(|e| invalid(e.to_string()))?;
        bytes -= (text.len() + text.bytes().filter(|b| *b == b'\n').count() * 18 + key.len() + 22)
            as i128;
    }
    if !routes.is_empty() && routes.len() == before_route_count {
        bytes -= 16;
    }
    Ok(bytes)
}
