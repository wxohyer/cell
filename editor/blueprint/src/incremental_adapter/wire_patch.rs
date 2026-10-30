//! Standalone local wire protocol. B2 exposes an internal kernel only; the
//! formal producer/descriptor switches together in B3.
use super::*;
use wire_state::{EdgeKey, GraphWireState};

#[cfg(test)]
std::thread_local! { static PLAN_ENUMERATED_EDGES:std::cell::Cell<usize> = const {std::cell::Cell::new(0)}; }
fn wire_compact<T: ?Sized + Serialize>(value: &T) -> Result<String, ProjectCommandError> {
    let text = serde_json::to_string(value).map_err(|e| invalid(e.to_string()))?;
    #[cfg(test)]
    node_budget::record_json_output_work(text.len() as u64);
    Ok(text)
}
fn wire_pretty<T: ?Sized + Serialize>(value: &T) -> Result<String, ProjectCommandError> {
    let text = serde_json::to_string_pretty(value).map_err(|e| invalid(e.to_string()))?;
    #[cfg(test)]
    node_budget::record_json_output_work(text.len() as u64);
    Ok(text)
}

fn required_nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PinWitness {
    reference: SemanticRef,
    direction: PinDirection,
    data_type: PinType,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RemovedRun {
    #[serde(deserialize_with = "required_nullable")]
    left: Option<EdgeKey>,
    #[serde(deserialize_with = "required_nullable")]
    right: Option<EdgeKey>,
    edges: Vec<ConnectionData>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InsertedEdge {
    edge: ConnectionData,
    #[serde(deserialize_with = "required_nullable")]
    previous: Option<EdgeKey>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WirePatch {
    request: SemanticActionRequest,
    source: PinWitness,
    #[serde(deserialize_with = "required_nullable")]
    target: Option<PinWitness>,
    before_edge_count: usize,
    before_route_count: usize,
    removed_runs: Vec<RemovedRun>,
    #[serde(deserialize_with = "required_nullable")]
    inserted: Option<InsertedEdge>,
    removed_routes: Vec<WireRoute>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WireDelta {
    schema_version: u32,
    asset: AssetId,
    graph: SemanticRef,
    wire_patch: WirePatch,
}
#[derive(Serialize)]
#[serde(deny_unknown_fields)]
struct OrderAnchor {
    previous: Option<EdgeKey>,
    next: Option<EdgeKey>,
}
impl WireDelta {
    fn target(&self) -> Result<GraphTarget, ProjectCommandError> {
        let (owner, target) = parse_graph_target(&self.graph)
            .ok_or_else(|| invalid("wire graph requires full Ref"))?;
        if owner != self.asset.into_raw() {
            return Err(invalid("wire graph owner differs"));
        }
        Ok(target)
    }
    fn exact(&self, other: &Self) -> bool {
        // This closed request accepts only a target Pin Reference or no args;
        // the sole author floats are route points, checked by bits explicitly.
        self == other
            && self
                .wire_patch
                .removed_routes
                .iter()
                .zip(&other.wire_patch.removed_routes)
                .all(|(a, b)| wire_state::route_exact(a, b))
    }
    pub(super) fn is_noop(&self) -> bool {
        self.wire_patch.removed_runs.is_empty() && self.wire_patch.inserted.is_none()
    }
    pub(super) fn validate_shape(&self) -> Result<(), ProjectCommandError> {
        if self.schema_version != 1 {
            return Err(invalid("wire protocol version differs"));
        }
        if node_budget::compact_count(self)? > MAX_MOVE_DELTA_BYTES as u64 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "wire delta exceeds 4MiB",
            ));
        }
        let target = self.target()?;
        let p = &self.wire_patch;
        if p.before_edge_count > DefinitionLimits::default().connections
            || p.before_route_count > p.before_edge_count
            || p.removed_routes.len() > p.before_route_count
            || p.removed_runs.len() > p.before_edge_count
        {
            return Err(invalid("wire counts exceed bounds"));
        }
        if p.request.target != p.source.reference
            || p.request.expected_revision.is_none()
            || p.request.dry_run
        {
            return Err(invalid("wire source request differs"));
        }
        let witness = |w: &PinWitness| -> Result<(), ProjectCommandError> {
            let (owner, graph, _, _) = parse_pin_target(&w.reference)
                .ok_or_else(|| invalid("wire witness requires full pin Ref"))?;
            if owner != self.asset.into_raw() || graph != target {
                return Err(invalid("wire witness scope differs"));
            }
            Ok(())
        };
        witness(&p.source)?;
        if let Some(w) = &p.target {
            witness(w)?;
        }
        match p.request.operation.as_str() {
            "blueprint.pin_connect" => {
                let Some(target) = &p.target else {
                    return Err(invalid("wire connect target missing"));
                };
                if p.request.arguments.len() != 1
                    || !matches!(p.request.arguments.iter().next(),Some((key,SemanticValue::Reference(reference))) if key.as_str()=="blueprint.target_pin" && reference.as_ref()==&target.reference)
                {
                    return Err(invalid("wire connect arguments differ"));
                }
            }
            "blueprint.pin_disconnect"
                if p.target.is_none() && p.request.arguments.is_empty() && p.inserted.is_none() => {
            }
            _ => return Err(invalid("wire operation or arguments differ")),
        }
        let mut all = BTreeSet::new();
        let mut last = None;
        for run in &p.removed_runs {
            let first = run
                .edges
                .first()
                .map(EdgeKey::from)
                .ok_or_else(|| invalid("empty removed run"))?;
            if last.is_some_and(|old| old >= first) {
                return Err(invalid("wire run ordering differs"));
            }
            last = Some(first);
            for edge in &run.edges {
                if !all.insert(EdgeKey::from(edge)) {
                    return Err(invalid("duplicate removed edge"));
                }
            }
        }
        if all.len() > p.before_edge_count
            || p.removed_runs.iter().any(|r| {
                r.left.is_some_and(|k| all.contains(&k))
                    || r.right.is_some_and(|k| all.contains(&k))
            })
        {
            return Err(invalid("wire run anchors must survive"));
        }
        let mut previous = None;
        for route in &p.removed_routes {
            if previous.is_some_and(|id| id >= route.id)
                || !all.contains(&EdgeKey::from(&route.connection))
                || route.points.len() > 256
                || route
                    .points
                    .iter()
                    .flatten()
                    .any(|v| !v.is_finite() || v.abs() > 10_000_000.)
                || route
                    .name
                    .as_ref()
                    .is_some_and(|s| s.len() > DefinitionLimits::default().text_bytes)
            {
                return Err(invalid("removed route payload differs"));
            }
            previous = Some(route.id);
        }
        Ok(())
    }
}
impl Working {
    fn resolve_wire_pin<'a>(
        &'a self,
        reference: &SemanticRef,
        target: GraphTarget,
    ) -> Result<(NodeId, BlueprintPinId, &'a PinDefinition), ProjectCommandError> {
        let (owner, scope, node, pin) =
            parse_pin_target(reference).ok_or_else(|| invalid("complete wire pin Ref required"))?;
        let GraphTarget::Definition { definition, graph } = scope;
        if owner != self.base.asset.into_raw()
            || scope != target
            || definition != self.base.document.definition().id
        {
            return Err(invalid("wire pin owner/Definition/graph differs"));
        }
        let node_data = &self
            .node_tables
            .get(&graph)
            .and_then(|members| members.get(&node))
            .ok_or_else(|| invalid("current wire node missing"))?
            .node;
        let pin_definition = self
            .indexes()
            .live_pin_position((graph, node), pin)
            .filter(|index| node_data.pins.get(*index) == Some(&pin))
            .and_then(|i| node_data.pin(i))
            .ok_or_else(|| invalid("current wire Pin missing"))?;
        Ok((node, pin, pin_definition))
    }
    pub(super) fn plan_wire(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<WireDelta>, ProjectCommandError> {
        if self.schema != PROGRAM_SCHEMA
            || !matches!(
                request.operation.as_str(),
                "blueprint.pin_connect" | "blueprint.pin_disconnect"
            )
        {
            return Ok(None);
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("wire owner or dry-run differs"));
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "wire author revision differs",
            ));
        }
        let (_, target, _, _) = parse_pin_target(&request.target)
            .ok_or_else(|| invalid("wire source full Pin Ref required"))?;
        let GraphTarget::Definition { graph, .. } = target;
        let (node, pin, source) = self.resolve_wire_pin(&request.target, target)?;
        let wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("standalone wire root missing"))?
            .graph(graph);
        let source_witness = PinWitness {
            reference: request.target.clone(),
            direction: source.direction,
            data_type: source.data_type,
        };
        let mut keys = BTreeSet::new();
        let mut new_edge = None;
        let mut target_witness = None;
        if request.operation.as_str() == "blueprint.pin_connect" {
            let Some((key, SemanticValue::Reference(reference))) = request.arguments.iter().next()
            else {
                return Err(invalid("wire target Pin argument required"));
            };
            if request.arguments.len() != 1 || key.as_str() != "blueprint.target_pin" {
                return Err(invalid("wire connect arguments differ"));
            }
            let (to_node, to_pin, destination) = self.resolve_wire_pin(reference, target)?;
            let source_type =
                crate::wire_rules::validate_connection_shape(node, to_node, source, destination)
                    .map_err(|e| invalid(format!("wire shape: {e:?}")))?;
            if !self
                .base
                .document
                .definition()
                .pin_types_compatible(destination.data_type, source_type)
            {
                return Err(invalid("wire owning type provenance differs"));
            }
            target_witness = Some(PinWitness {
                reference: reference.as_ref().clone(),
                direction: destination.direction,
                data_type: destination.data_type,
            });
            let edge = ConnectionData {
                from_node: node,
                from_pin: pin,
                to_node,
                to_pin,
            };
            if wires.edges.get(&EdgeKey::from(&edge)).is_none() {
                let adjacency = if source_type == PinType::Flow {
                    wires.outgoing.get(&(node, pin))
                } else {
                    wires.incoming.get(&(to_node, to_pin))
                };
                if let Some(adjacency) = adjacency {
                    keys.extend(adjacency.edges.iter().map(|(key, _)| *key));
                }
                new_edge = Some(edge);
            }
        } else {
            if !request.arguments.is_empty() {
                return Err(invalid("wire disconnect arguments differ"));
            }
            let adjacency = match source.direction {
                PinDirection::Output => wires.outgoing.get(&(node, pin)),
                PinDirection::Input => wires.incoming.get(&(node, pin)),
            };
            if let Some(adjacency) = adjacency {
                keys.extend(adjacency.edges.iter().map(|(key, _)| *key));
            }
        }
        #[cfg(test)]
        PLAN_ENUMERATED_EDGES.with(|n| n.set(n.get() + keys.len()));
        let mut runs = Vec::new();
        let mut routes = BTreeMap::new();
        for key in &keys {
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
        let mut tail = wires.tail;
        while let Some(key) = tail {
            if !keys.contains(&key) {
                break;
            }
            tail = wires
                .edges
                .get(&key)
                .ok_or_else(|| invalid("wire tail missing"))?
                .previous;
        }
        let delta = WireDelta {
            schema_version: 1,
            asset,
            graph: graph_semantic_ref(asset.into_raw(), target),
            wire_patch: WirePatch {
                request: request.clone(),
                source: source_witness,
                target: target_witness,
                before_edge_count: wires.edges.len(),
                before_route_count: wires.routes.len(),
                removed_runs: runs,
                inserted: new_edge.map(|edge| InsertedEdge {
                    edge,
                    previous: tail,
                }),
                removed_routes: routes.into_values().collect(),
            },
        };
        delta.validate_shape()?;
        Ok(Some(delta))
    }
    pub(super) fn apply_wire_patch(
        &self,
        delta: &WireDelta,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if self.schema != PROGRAM_SCHEMA || delta.asset != self.base.asset {
            return Err(invalid(
                "wire patch only supports owning standalone Program",
            ));
        }
        delta.validate_shape()?;
        let GraphTarget::Definition { definition, graph } = delta.target()?;
        if definition != self.base.document.definition().id {
            return Err(invalid("wire patch Definition differs"));
        }
        if self.node_tables.get(&graph).is_none() {
            return Err(invalid("wire patch current graph missing"));
        }
        let roots = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("wire roots missing"))?;
        let mut wires = roots.graph(graph).clone();
        wires.edit_stats = CollectionEditStats::default();
        let p = &delta.wire_patch;
        let removed = p.removed_runs.iter().map(|r| r.edges.len()).sum::<usize>();
        if !reverse {
            let expected = self
                .plan_wire(
                    delta.asset,
                    p.request.expected_revision.unwrap(),
                    &p.request,
                )?
                .ok_or_else(|| invalid("wire operation unavailable"))?;
            if !expected.exact(delta) {
                return Err(invalid("wire forward closure differs"));
            }
            if delta.is_noop() {
                return Ok(self.clone());
            }
            for route in &p.removed_routes {
                wires.remove_route(route)?;
            }
            for run in &p.removed_runs {
                for edge in &run.edges {
                    wires.remove_edge(EdgeKey::from(edge))?;
                }
            }
            if let Some(insert) = &p.inserted {
                wires.insert_between(&insert.edge, insert.previous, None)?;
            }
        } else {
            let after_edges = p
                .before_edge_count
                .checked_sub(removed)
                .and_then(|n| n.checked_add(usize::from(p.inserted.is_some())))
                .ok_or_else(|| invalid("wire inverse edge count overflow"))?;
            if wires.edges.len() != after_edges
                || wires.routes.len() != p.before_route_count - p.removed_routes.len()
            {
                return Err(invalid("wire inverse current counts differ"));
            }
            if let Some(insert) = &p.inserted {
                let key = EdgeKey::from(&insert.edge);
                if wires.tail != Some(key)
                    || wires.edges.get(&key).is_none_or(|l| {
                        l.previous != insert.previous || l.next.is_some() || l.edge != insert.edge
                    })
                {
                    return Err(invalid("wire inserted tail differs"));
                }
                wires.remove_edge(key)?;
            }
            for run in &p.removed_runs {
                let mut previous = run.left;
                for edge in &run.edges {
                    wires.insert_between(edge, previous, run.right)?;
                    previous = Some(EdgeKey::from(edge));
                }
            }
            for route in &p.removed_routes {
                let presentation = &self
                    .base
                    .document
                    .definition()
                    .graph(graph)
                    .ok_or_else(|| invalid("wire current graph missing"))?
                    .presentation;
                if presentation.comments.contains_key(&route.id)
                    || self
                        .groups
                        .get(&graph)
                        .is_some_and(|groups| groups.get(&route.id).is_some())
                {
                    return Err(invalid(
                        "restored route collides with current presentation identity",
                    ));
                }
                wires.insert_route(route)?;
            }
        }
        if wires.route_points > DefinitionLimits::default().connections.saturating_mul(4)
            || wires.presentation_text_bytes > DefinitionLimits::default().text_bytes
        {
            return Err(invalid("wire current route aggregate exceeds limits"));
        }
        let (next_roots, graph_work) = roots.replacing(graph, wires.clone())?;
        if next_roots.edge_count() > DefinitionLimits::default().connections {
            return Err(invalid("wire Definition connection budget exceeded"));
        }
        let mut next = self.clone();
        next.wires = Some(next_roots);
        next.node_indexes = Some(
            self.indexes().wire_references(
                graph,
                &p.removed_runs
                    .iter()
                    .flat_map(|r| r.edges.iter())
                    .collect::<Vec<_>>(),
                p.inserted.as_ref().map(|i| &i.edge),
                &p.removed_routes,
                reverse,
            )?,
        );
        next.collection_edit_stats = wires
            .edit_stats
            .checked_add(next.indexes().edit_work())
            .and_then(|work| work.checked_add(graph_work))
            .map_err(|_| invalid("wire work sum overflow"))?;
        let byte_change = wire_byte_change(delta)?;
        let candidate = (self.encoded_upper_bound as i128)
            .checked_add(if reverse { -byte_change } else { byte_change })
            .filter(|n| *n >= 0 && *n <= MAX_BODY_BYTES as i128)
            .ok_or_else(|| invalid("wire document size budget exceeded"))?;
        next.encoded_upper_bound = candidate as usize;
        next.refresh_retained_native()?;
        if reverse {
            let expected = next
                .plan_wire(
                    delta.asset,
                    p.request.expected_revision.unwrap(),
                    &p.request,
                )?
                .ok_or_else(|| invalid("restored wire operation unavailable"))?;
            if !expected.exact(delta) {
                return Err(invalid("wire inverse restored closure differs"));
            }
        }
        Ok(next)
    }
    pub(super) fn prepare_wire_patch(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        let Some(delta) = self.plan_wire(asset, revision, request)? else {
            return Ok(None);
        };
        let next = self.apply_wire_patch(&delta, false)?;
        let GraphTarget::Definition { graph, .. } = delta.target()?;
        let before = self.wires.as_ref().unwrap().graph(graph);
        let after = next.wires.as_ref().unwrap().graph(graph);
        let diff = wire_diff(&delta, before, after, false)?;
        let reverse_diff = wire_diff(&delta, before, after, true)?;
        if node_budget::sum(&[
            node_budget::compact_count(&diff)?,
            node_budget::compact_count(&reverse_diff)?,
        ])? > MAX_MOVE_DIFF_BYTES as u64
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "wire paired Diff exceeds 8MiB",
            ));
        }
        let value = if delta.is_noop() {
            serde_json::json!({"wire_noop":delta})
        } else {
            json(&delta)?
        };
        Ok(Some(ProjectDomainDeltaResult {
            delta: value,
            diff,
            reverse_diff,
        }))
    }
}
fn wire_diff(
    delta: &WireDelta,
    before: &GraphWireState,
    after: &GraphWireState,
    reverse: bool,
) -> Result<SemanticDiff, ProjectCommandError> {
    let target = delta.target()?;
    let p = &delta.wire_patch;
    let (old, new) = if reverse {
        (after, before)
    } else {
        (before, after)
    };
    let mut keys = BTreeSet::new();
    for run in &p.removed_runs {
        keys.extend(run.edges.iter().map(EdgeKey::from));
        keys.extend(run.left);
        keys.extend(run.right);
    }
    if let Some(i) = &p.inserted {
        keys.insert(EdgeKey::from(&i.edge));
        keys.extend(i.previous);
    }
    let mut changes = Vec::new();
    let mut records = BTreeMap::new();
    for key in keys {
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
                source: pin_semantic_ref(
                    delta.asset.into_raw(),
                    target,
                    key.from_node,
                    key.from_pin,
                ),
                target: pin_semantic_ref(delta.asset.into_raw(), target, key.to_node, key.to_pin),
                label: None,
            };
            changes.push(if a.is_some() {
                SemanticChange::RelationRemoved { relation }
            } else {
                SemanticChange::RelationAdded { relation }
            });
        }
        let reference = crate::graph_address::connection_record_semantic_ref(
            delta.asset.into_raw(),
            target,
            &edge,
        );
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
    for route in &p.removed_routes {
        let reference = crate::graph_address::wire_route_record_semantic_ref(
            delta.asset.into_raw(),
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
            target: delta.graph.clone(),
            property: name("blueprint.connection_count"),
            before: Some(SemanticValue::Integer(old.edges.len() as i64)),
            after: Some(SemanticValue::Integer(new.edges.len() as i64)),
        });
    }
    Ok(SemanticDiff { changes })
}
#[cfg(test)]
#[path = "wire_patch_tests.rs"]
pub(crate) mod tests;

// Standalone canonical indentation is fixed by the owning program codec. The
// exact local array/map difference remains stable after Save/cold reconstruction.
fn wire_byte_change(delta: &WireDelta) -> Result<i128, ProjectCommandError> {
    let p = &delta.wire_patch;
    let mut removed = 0usize;
    let mut bytes = 0i128;
    for edge in p.removed_runs.iter().flat_map(|r| &r.edges) {
        let text = wire_pretty(edge).map_err(|e| invalid(e.to_string()))?;
        bytes -= (text.len() + text.bytes().filter(|b| *b == b'\n').count() * 16 + 18) as i128;
        removed += 1;
    }
    if removed > 0 && removed == p.before_edge_count {
        bytes -= 14;
    }
    if let Some(insert) = &p.inserted {
        let text = wire_pretty(&insert.edge).map_err(|e| invalid(e.to_string()))?;
        bytes += (text.len()
            + text.bytes().filter(|b| *b == b'\n').count() * 16
            + if p.before_edge_count == removed {
                32
            } else {
                18
            }) as i128;
    }
    for route in &p.removed_routes {
        let text = wire_pretty(route).map_err(|e| invalid(e.to_string()))?;
        let key = wire_compact(&route.id).map_err(|e| invalid(e.to_string()))?;
        bytes -= (text.len() + text.bytes().filter(|b| *b == b'\n').count() * 18 + key.len() + 22)
            as i128;
    }
    if !p.removed_routes.is_empty() && p.removed_routes.len() == p.before_route_count {
        bytes -= 16;
    }
    Ok(bytes)
}

/// Allocation preflight is computed from cached degree/route bytes and actual
/// collection heights before enumerating the affected adjacency closure.
#[derive(Debug)]
pub(super) struct WireUpper {
    pub bound: cell_project::ProjectDomainTypedActionUpperBound,
    pub paths: blueprint_definition::author_collections::CollectionAllocationUpper,
    pub removed: usize,
    pub routes: usize,
    pub type_comparison_native: u64,
    pub route_work: u64,
}
struct WireCurrentShape {
    graph: GraphId,
    removed: usize,
    routes: usize,
    inserted: usize,
    route_native: u64,
    route_wire: u64,
    pin_ref_native: u64,
    type_native: u64,
}
#[derive(Clone, Copy)]
struct WireFeeRef<'a> {
    kind: &'a str,
    path: &'a str,
}
impl<'a> WireFeeRef<'a> {
    fn typed(reference: &'a SemanticRef) -> Option<Self> {
        let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &reference.identity
        else {
            return None;
        };
        Some(Self {
            kind: reference.kind.as_str(),
            path: path.as_str(),
        })
    }
    fn value(reference: &'a serde_json::Value) -> Option<Self> {
        let identity = reference.get("identity")?;
        (identity.get("identity")?.as_str()? == "document_path").then_some(Self {
            kind: reference.get("kind")?.as_str()?,
            path: identity.get("path")?.as_str()?,
        })
    }
    fn owned_upper(self) -> Result<u64, ProjectCommandError> {
        // Match the closed native-owner policy without calling SemanticPath's
        // serde(into=String), which would clone the path before reservation.
        node_budget::sum(&[
            std::mem::size_of::<SemanticRef>() as u64 + 32,
            2 * wire_struct_guard(),
            string_upper(self.kind.len() as u64)?,
            string_upper(self.path.len() as u64)?,
            string_upper("document_path".len() as u64)?,
            string_upper(36)?,
        ])
    }
}
#[derive(Clone, Copy)]
struct WireFeeRequest<'a> {
    operation: &'a str,
    source: WireFeeRef<'a>,
    target: Option<WireFeeRef<'a>>,
}
impl<'a> WireFeeRequest<'a> {
    fn typed(request: &'a SemanticActionRequest) -> Result<Self, ProjectCommandError> {
        let operation = request.operation.as_str();
        let source = WireFeeRef::typed(&request.target)
            .ok_or_else(|| invalid("wire fee source Ref shape"))?;
        let target = match operation {
            "blueprint.pin_connect" => {
                let Some((key, SemanticValue::Reference(reference))) =
                    request.arguments.iter().next()
                else {
                    return Err(invalid("wire fee connect target missing"));
                };
                if request.arguments.len() != 1 || key.as_str() != "blueprint.target_pin" {
                    return Err(invalid("wire fee connect argument shape"));
                }
                Some(
                    WireFeeRef::typed(reference)
                        .ok_or_else(|| invalid("wire fee target Ref shape"))?,
                )
            }
            "blueprint.pin_disconnect" if request.arguments.is_empty() => None,
            _ => return Err(invalid("wire fee request shape")),
        };
        Ok(Self {
            operation,
            source,
            target,
        })
    }
    fn value(request: &'a serde_json::Value) -> Result<Self, ProjectCommandError> {
        let operation = request
            .get("operation")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| invalid("wire fee operation missing"))?;
        let source = WireFeeRef::value(
            request
                .get("target")
                .ok_or_else(|| invalid("wire fee source missing"))?,
        )
        .ok_or_else(|| invalid("wire fee source Ref shape"))?;
        let arguments = request
            .get("arguments")
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| invalid("wire fee arguments missing"))?;
        let target = match operation {
            "blueprint.pin_connect" => {
                let value = arguments
                    .get("blueprint.target_pin")
                    .ok_or_else(|| invalid("wire fee target missing"))?;
                if arguments.len() != 1
                    || value.get("kind").and_then(serde_json::Value::as_str) != Some("reference")
                {
                    return Err(invalid("wire fee connect argument shape"));
                }
                Some(
                    WireFeeRef::value(
                        value
                            .get("value")
                            .ok_or_else(|| invalid("wire fee target value missing"))?,
                    )
                    .ok_or_else(|| invalid("wire fee target Ref shape"))?,
                )
            }
            "blueprint.pin_disconnect" if arguments.is_empty() => None,
            _ => return Err(invalid("wire fee request shape")),
        };
        Ok(Self {
            operation,
            source,
            target,
        })
    }
    fn owned_upper(self) -> Result<u64, ProjectCommandError> {
        let mut bytes = node_budget::sum(&[
            std::mem::size_of::<SemanticActionRequest>() as u64 + 32,
            wire_struct_guard(),
            self.source.owned_upper()?,
            string_upper(self.operation.len() as u64)?,
            string_upper("semreq:".len() as u64 + 36)?,
        ])?;
        if let Some(target) = self.target {
            bytes = node_budget::sum(&[
                bytes,
                btree_upper::<cell_semantics::SemanticName, SemanticValue>(1)?,
                string_upper("blueprint.target_pin".len() as u64)?,
                std::mem::size_of::<SemanticValue>() as u64 + wire_struct_guard(),
                string_upper("reference".len() as u64)?,
                target.owned_upper()?,
                64,
            ])?;
        }
        Ok(bytes)
    }
}
fn wire_struct_guard() -> u64 {
    (11 * 192 + 12 * std::mem::size_of::<usize>() + 256) as u64
}
fn fee_pin_path(path: &str) -> Option<(GraphId, NodeId, BlueprintPinId)> {
    let (node, pin) = path.rsplit_once("/pin/")?;
    let (graph, node) = node_budget::cost_key(node)?;
    Some((
        graph,
        node,
        BlueprintPinId::from_raw(node_budget::fee_id(pin, "bppin:")?),
    ))
}
#[cfg(test)]
fn fee_pin(reference: &SemanticRef) -> Option<(GraphId, NodeId, BlueprintPinId)> {
    fee_pin_path(WireFeeRef::typed(reference)?.path)
}

fn product(n: usize, unit: u64) -> Result<u64, ProjectCommandError> {
    (n as u64)
        .checked_mul(unit)
        .ok_or_else(|| invalid("wire allocation product overflow"))
}
fn string_upper(bytes: u64) -> Result<u64, ProjectCommandError> {
    bytes
        .checked_mul(2)
        .and_then(|n| n.checked_add(32))
        .ok_or_else(|| invalid("wire string allocation overflow"))
}
fn btree_upper<K, V>(count: usize) -> Result<u64, ProjectCommandError> {
    if count == 0 {
        return Ok(0);
    }
    let nodes = 1 + (count - 1) / 5;
    product(
        nodes,
        (11 * (std::mem::size_of::<K>() + std::mem::size_of::<V>())
            + 12 * std::mem::size_of::<usize>()
            + 256) as u64,
    )
}
impl Working {
    fn fee_pin_definition(&self, key: (GraphId, NodeId, BlueprintPinId)) -> Option<&PinDefinition> {
        let node = &self.node_tables.get(&key.0)?.get(&key.1)?.node;
        let index = self.indexes().live_pin_position((key.0, key.1), key.2)?;
        if node.pins.get(index) != Some(&key.2) {
            return None;
        }
        node.pin(index)
    }
    fn wire_current_shape(
        &self,
        request: WireFeeRequest<'_>,
        include_duplicate_adjacency: bool,
    ) -> Result<Option<WireCurrentShape>, ProjectCommandError> {
        if self.schema != PROGRAM_SCHEMA
            || !matches!(
                request.operation,
                "blueprint.pin_connect" | "blueprint.pin_disconnect"
            )
        {
            return Ok(None);
        }
        let source = fee_pin_path(request.source.path)
            .ok_or_else(|| invalid("wire fee source Pin missing"))?;
        let definition = self
            .fee_pin_definition(source)
            .ok_or_else(|| invalid("wire fee current Pin missing"))?;
        let roots = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("wire fee Program root missing"))?;
        let graph = roots.graph(source.0);
        let mut target_definition = None;
        let mut inserted = 0;
        let adjacency = if request.operation == "blueprint.pin_connect" {
            let reference = request
                .target
                .ok_or_else(|| invalid("wire fee connect target missing"))?;
            let target = fee_pin_path(reference.path)
                .ok_or_else(|| invalid("wire fee target Pin invalid"))?;
            if target.0 != source.0 {
                return Err(invalid("wire fee target graph differs"));
            }
            let target_pin = self
                .fee_pin_definition(target)
                .ok_or_else(|| invalid("wire fee target Pin retired/missing"))?;
            target_definition = Some(target_pin);
            let key = EdgeKey {
                from_node: source.1,
                from_pin: source.2,
                to_node: target.1,
                to_pin: target.2,
            };
            if graph.edges.get(&key).is_some() && !include_duplicate_adjacency {
                None
            } else {
                inserted = 1;
                if definition.data_type == PinType::Flow {
                    graph.outgoing.get(&(source.1, source.2))
                } else {
                    graph.incoming.get(&(target.1, target.2))
                }
            }
        } else {
            match definition.direction {
                PinDirection::Output => graph.outgoing.get(&(source.1, source.2)),
                PinDirection::Input => graph.incoming.get(&(source.1, source.2)),
            }
        };
        let removed = adjacency.map_or(0, |a| a.edges.len());
        let routes = adjacency.map_or(0, |a| a.route_count);
        let route_native = adjacency.map_or(0, |a| a.route_native_bytes);
        let route_wire = adjacency.map_or(0, |a| a.route_encoded_bytes as u64);
        let library = |ty: PinType| {
            matches!(
                ty,
                PinType::LibraryType { .. } | PinType::ImportedLibraryType { .. }
            )
        };
        let type_native = if library(definition.data_type)
            || target_definition.is_some_and(|p| library(p.data_type))
        {
            self.base.retained_native
        } else {
            0
        };
        Ok(Some(WireCurrentShape {
            graph: source.0,
            removed,
            routes,
            inserted,
            route_native,
            route_wire,
            type_native,
            pin_ref_native: request.source.owned_upper()?,
        }))
    }
    pub(super) fn wire_prepare_upper(
        &self,
        request: &SemanticActionRequest,
        wire: u64,
    ) -> Result<Option<WireUpper>, ProjectCommandError> {
        if self.schema != PROGRAM_SCHEMA
            || !matches!(
                request.operation.as_str(),
                "blueprint.pin_connect" | "blueprint.pin_disconnect"
            )
        {
            return Ok(None);
        }
        let view = WireFeeRequest::typed(request)?;
        let Some(shape) = self.wire_current_shape(view, false)? else {
            return Ok(None);
        };
        let mut upper = self.wire_upper_from_shape(
            shape.graph,
            shape.removed,
            shape.routes,
            shape.inserted,
            shape.route_native,
            shape.route_wire,
            view.owned_upper()?,
            wire,
            shape.pin_ref_native,
            shape.type_native,
            false,
            true,
        )?;
        if shape.removed == 0 && shape.inserted == 0 {
            let proof = self.wire_noop_proof_bytes_upper(request, view, shape.graph)?;
            // A verified no-op runs the whole preparation a second time. Both
            // returned proofs coexist for exact comparison; each serde_json Vec
            // is bounded by 2*output+128, independently of either prepare pass.
            let buffers = proof
                .checked_mul(4)
                .and_then(|n| n.checked_add(256))
                .ok_or_else(|| invalid("wire no-op comparison buffer overflow"))?;
            upper.bound.work_units = node_budget::sum(&[
                upper
                    .bound
                    .work_units
                    .checked_mul(2)
                    .ok_or_else(|| invalid("wire no-op work overflow"))?,
                buffers,
                proof
                    .checked_mul(3)
                    .ok_or_else(|| invalid("wire no-op compare work overflow"))?,
            ])?;
            upper.bound.staged_bytes = node_budget::sum(&[
                upper
                    .bound
                    .staged_bytes
                    .checked_mul(2)
                    .ok_or_else(|| invalid("wire no-op stage overflow"))?,
                buffers,
            ])?;
            upper.bound.resident_bytes = node_budget::sum(&[
                upper
                    .bound
                    .resident_bytes
                    .checked_mul(2)
                    .ok_or_else(|| invalid("wire no-op resident overflow"))?,
                buffers,
            ])?;
        }
        Ok(Some(upper))
    }
    /// Replay preflights both the frozen input and the actual current request
    /// closure. Reverse also bounds the candidate's restored adjacency by their
    /// union. No current closure is enumerated in this fee query.
    pub(super) fn wire_transition_upper(
        &self,
        delta: &WireDelta,
        reverse: bool,
    ) -> Result<WireUpper, ProjectCommandError> {
        let GraphTarget::Definition { graph, .. } = delta.target()?;
        let p = &delta.wire_patch;
        let removed = p.removed_runs.iter().try_fold(0usize, |n, r| {
            n.checked_add(r.edges.len())
                .ok_or_else(|| invalid("wire replay closure count overflow"))
        })?;
        let route_native = p.removed_routes.iter().try_fold(0u64, |n, r| {
            node_budget::sum(&[n, node_budget::native(r, true)?])
        })?;
        let route_wire = p.removed_routes.iter().try_fold(0u64, |n, r| {
            node_budget::sum(&[n, node_budget::compact_count(r)?])
        })?;
        // A forged small payload must still pay for the real request plan that
        // apply constructs before comparing the frozen closure. Reverse may
        // restore additional edges, so its planning universe is current+payload.
        let actual = self
            .wire_current_shape(WireFeeRequest::typed(&p.request)?, reverse)?
            .ok_or_else(|| invalid("wire replay request unavailable"))?;
        if actual.graph != graph {
            return Err(invalid("wire replay request graph differs"));
        }
        let (removed, routes, route_native, route_wire) = if reverse {
            (
                removed
                    .checked_add(actual.removed)
                    .ok_or_else(|| invalid("wire reverse planning degree overflow"))?,
                p.removed_routes
                    .len()
                    .checked_add(actual.routes)
                    .ok_or_else(|| invalid("wire reverse planning routes overflow"))?,
                node_budget::sum(&[route_native, actual.route_native])?,
                node_budget::sum(&[route_wire, actual.route_wire])?,
            )
        } else {
            (
                removed.max(actual.removed),
                p.removed_routes.len().max(actual.routes),
                route_native.max(actual.route_native),
                route_wire.max(actual.route_wire),
            )
        };
        self.wire_upper_from_shape(
            graph,
            removed,
            routes,
            usize::from(p.inserted.is_some()).max(actual.inserted),
            route_native,
            route_wire,
            node_budget::native(delta, true)?,
            node_budget::compact_count(delta)?,
            actual.pin_ref_native,
            actual.type_native,
            reverse,
            false,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn wire_upper_from_shape(
        &self,
        graph: GraphId,
        removed: usize,
        routes: usize,
        inserted: usize,
        route_native: u64,
        route_wire: u64,
        input_native: u64,
        wire: u64,
        pin_ref_native: u64,
        type_native: u64,
        reverse: bool,
        prepare: bool,
    ) -> Result<WireUpper, ProjectCommandError> {
        let roots = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("wire fee roots missing"))?;
        if self.node_tables.get(&graph).is_none() {
            return Err(invalid("wire fee current graph missing"));
        }
        let current = roots.graph(graph);
        let mut paths = current.patch_paths_upper(removed, routes, inserted, reverse)?;
        paths = paths
            .checked_add(roots.graph_path_upper(graph)?)
            .map_err(|_| invalid("wire graph path overflow"))?;
        let references = removed
            .checked_add(routes)
            .and_then(|n| n.checked_add(inserted))
            .and_then(|n| n.checked_mul(2))
            .ok_or_else(|| invalid("wire references count overflow"))?;
        paths = paths
            .checked_add(self.indexes().reference_paths_upper(references)?)
            .map_err(|_| invalid("wire reference paths overflow"))?;
        let edges = removed
            .checked_add(inserted)
            .ok_or_else(|| invalid("wire edge count overflow"))?;
        let anchors = removed
            .checked_mul(3)
            .and_then(|n| n.checked_add(inserted.checked_mul(2)?))
            .ok_or_else(|| invalid("wire anchor count overflow"))?;
        let records = edges
            .checked_add(anchors)
            .and_then(|n| n.checked_add(routes))
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| invalid("wire record count overflow"))?;
        // All canonical IDs have fixed encoded widths. A connection record has
        // six UUID path members versus four in a PinRef; twice its owning Ref
        // native bound covers both the longer path and record-kind spelling.
        let record_ref = pin_ref_native
            .checked_mul(2)
            .ok_or_else(|| invalid("wire record Ref overflow"))?;
        let exemplar = current
            .head
            .map(|k| current.edges.get(&k).unwrap().edge.clone())
            .unwrap_or_else(|| {
                let raw = graph.into_raw();
                ConnectionData {
                    from_node: NodeId::from_raw(raw),
                    from_pin: BlueprintPinId::from_raw(raw),
                    to_node: NodeId::from_raw(raw),
                    to_pin: BlueprintPinId::from_raw(raw),
                }
            });
        let edge_bytes = node_budget::compact_count(&exemplar)?;
        let key = EdgeKey::from(&exemplar);
        let anchor_bytes = node_budget::compact_count(&OrderAnchor {
            previous: Some(key),
            next: Some(key),
        })?;
        let max_static_record = edge_bytes.max(anchor_bytes);
        // Same closed Vec and BTree layout policies as the owning native visitor:
        // fourfold Vec growth; B=6, minimum five KV in each non-root BTree node.
        let struct_guard = wire_struct_guard();
        let semantic_value = (std::mem::size_of::<SemanticValue>() as u64) + struct_guard;
        let change = (std::mem::size_of::<SemanticChange>() as u64) + struct_guard;
        let record_unit = node_budget::sum(&[
            change,
            record_ref,
            string_upper("behavior.connection_order_anchor".len() as u64)?,
            2 * semantic_value,
            2 * string_upper(max_static_record)?,
            4 * std::mem::size_of::<SemanticChange>() as u64 + 128,
        ])?;
        let relation_unit = node_budget::sum(&[
            change,
            2 * record_ref,
            string_upper("blueprint.connected_to".len() as u64)?,
            4 * std::mem::size_of::<SemanticChange>() as u64 + 128,
        ])?;
        let record_strings = product(
            records,
            string_upper(
                wire.max(edge_bytes)
                    .checked_mul(2)
                    .ok_or_else(|| invalid("wire record sort key overflow"))?,
            )?,
        )?;
        let ordered_map = btree_upper::<(String, String), SemanticChange>(records)?;
        let closure_sets = node_budget::sum(&[
            btree_upper::<EdgeKey, ()>(removed)?,
            btree_upper::<PresentationId, WireRoute>(routes)?,
            product(
                removed,
                4 * (std::mem::size_of::<RemovedRun>() + std::mem::size_of::<ConnectionData>())
                    as u64
                    + 256,
            )?,
        ])?;
        // The two planning passes coexist during prepare's self-validation;
        // replay holds its parsed delta and one freshly planned closure. Route
        // payloads and their explicit compact-string author records are separate.
        let delta_payload = node_budget::sum(&[
            input_native,
            product(removed, edge_native_upper()? + anchor_native_upper()?)?,
            route_native,
            product(routes, 4 * std::mem::size_of::<WireRoute>() as u64 + 128)?,
        ])?;
        let diff = if prepare {
            node_budget::sum(&[
                product(records, record_unit)?,
                product(edges, relation_unit)?,
                route_wire
                    .checked_mul(4)
                    .ok_or_else(|| invalid("wire route author text overflow"))?,
                record_strings,
                ordered_map,
            ])?
            .checked_mul(2)
            .ok_or_else(|| invalid("wire paired Diff allocation overflow"))?
        } else {
            0
        };
        let shell = if prepare {
            cell_project::project_domain_delta_shell_upper_bound(
                "cell.blueprint",
                PROGRAM_SCHEMA,
                4096,
            )?
        } else {
            0
        };
        let deep = node_budget::sum(&[
            delta_payload
                .checked_mul(2)
                .ok_or_else(|| invalid("wire planned DTO allocation overflow"))?,
            route_native,
            closure_sets,
            // Route pretty serialization has at most three nested levels:
            // each added line uses at most six indentation bytes and newline.
            // Even counting one new line per compact byte, output <=8*compact.
            wire.checked_mul(8)
                .ok_or_else(|| invalid("wire local pretty scratch overflow"))?,
            type_native
                .checked_mul(2)
                .ok_or_else(|| invalid("wire type comparison allocation overflow"))?,
            diff,
            shell,
            std::mem::size_of::<Working>() as u64
                + std::mem::size_of::<GraphWireState>() as u64
                + 128,
        ])?;
        let stage = node_budget::sum(&[paths.staged_shallow_bytes, deep])?;
        let resident = node_budget::sum(&[paths.retained_shallow_bytes, deep])?;
        // These are actual route call-graph passes, independent of allocation:
        // prepare: delta shape count x3, remove compact x1, record compact x2,
        // local pretty <=8W, paired Diff Text escaping <=4W+4 per route.
        // replay: shape count x2, insert/remove compact x1, pretty <=8W.
        // Native passes separately cover clones, exact point/name comparisons,
        // shape coordinate checks and final JSON Value construction.
        let route_work = node_budget::sum(&[
            route_wire
                .checked_mul(if prepare { 18 } else { 11 })
                .ok_or_else(|| invalid("wire route serializer work overflow"))?,
            route_native
                .checked_mul(if prepare { 10 } else { 8 })
                .ok_or_else(|| invalid("wire route native work overflow"))?,
            if prepare { product(routes, 4)? } else { 0 },
        ])?;
        let work = node_budget::sum(&[
            route_work,
            stage,
            wire.checked_mul(16)
                .ok_or_else(|| invalid("wire work overflow"))?,
            type_native
                .checked_mul(2 * (u64::BITS - type_native.max(1).leading_zeros()) as u64 + 2)
                .ok_or_else(|| invalid("wire type lookup work overflow"))?,
        ])?;
        Ok(WireUpper {
            bound: cell_project::ProjectDomainTypedActionUpperBound {
                work_units: work,
                staged_bytes: stage,
                resident_bytes: resident,
            },
            paths,
            removed,
            routes,
            type_comparison_native: type_native,
            route_work,
        })
    }
}

fn edge_native_upper() -> Result<u64, ProjectCommandError> {
    node_budget::sum(&[
        std::mem::size_of::<ConnectionData>() as u64 + 32,
        wire_struct_guard(),
        2 * string_upper("bpnode:".len() as u64 + 36)?,
        2 * string_upper("bppin:".len() as u64 + 36)?,
    ])
}
fn anchor_native_upper() -> Result<u64, ProjectCommandError> {
    node_budget::sum(&[
        std::mem::size_of::<OrderAnchor>() as u64 + 32,
        wire_struct_guard(),
        2 * edge_native_upper()?,
    ])
}

/// The standalone descriptor is the only caller. Generic embedded/Library
/// validation never gains this variant. Value is borrowed, never cloned here.
fn decode_persisted(
    asset: AssetId,
    value: &serde_json::Value,
) -> Result<WireDelta, ProjectCommandError> {
    validate_nested_raw(value)?;
    if value.get("wire_noop").is_some() {
        return Err(invalid("wire no-op proof cannot persist"));
    }
    if node_budget::compact_count(value)? > MAX_MOVE_DELTA_BYTES as u64 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "wire delta exceeds 4MiB",
        ));
    }
    let delta = WireDelta::deserialize(value).map_err(|e| invalid(e.to_string()))?;
    delta.validate_shape()?;
    if delta.asset != asset || delta.is_noop() {
        return Err(invalid("wire owner differs or no-op cannot persist"));
    }
    Ok(delta)
}
pub(crate) fn validate_persisted(
    asset: AssetId,
    value: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    decode_persisted(asset, value).map(|_| ())
}

struct WireValueLayout {
    dto: u64,
    parse_scratch: u64,
    path_scratch: u64,
    removed: usize,
    routes: usize,
    inserted: usize,
    route_native: u64,
    route_wire: u64,
}
fn value_array<'a>(
    value: &'a serde_json::Value,
    key: &str,
) -> Result<&'a [serde_json::Value], ProjectCommandError> {
    value
        .get(key)
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("wire fee array field missing"))
}
fn sequence_upper<T>(len: usize) -> Result<u64, ProjectCommandError> {
    if len == 0 {
        return Ok(0);
    }
    node_budget::sum(&[
        product(len, 4 * std::mem::size_of::<T>() as u64 + 128)?,
        512,
    ])
}
fn raw_string_layout(
    value: &serde_json::Value,
    depth: usize,
) -> Result<(u64, u64), ProjectCommandError> {
    if depth > 128 {
        return Err(invalid("wire fee nested input limit"));
    }
    match value {
        serde_json::Value::String(s) => Ok((string_upper(s.len() as u64)?, 0)),
        serde_json::Value::Array(items) => items.iter().try_fold((0, 0), |(strings, paths), v| {
            let (s, p) = raw_string_layout(v, depth + 1)?;
            Ok((
                node_budget::sum(&[strings, s])?,
                node_budget::sum(&[paths, p])?,
            ))
        }),
        serde_json::Value::Object(fields) => {
            fields
                .iter()
                .try_fold((0, 0), |(strings, paths), (key, v)| {
                    let (s, p) = raw_string_layout(v, depth + 1)?;
                    let path = if key == "path" {
                        v.as_str().map_or(0, |s| s.len() as u64 + 32)
                    } else {
                        0
                    };
                    Ok((
                        node_budget::sum(&[strings, string_upper(key.len() as u64)?, s])?,
                        node_budget::sum(&[paths, p, path])?,
                    ))
                })
        }
        _ => Ok((0, 0)),
    }
}
fn route_value_native(route: &serde_json::Value) -> Result<u64, ProjectCommandError> {
    let points = value_array(route, "points")?;
    let name = route
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(|s| string_upper(s.len() as u64))
        .transpose()?
        .unwrap_or(0);
    // Closed WireRoute policy: its ID, edge, name and an outer Vec of two-f32
    // arrays. Each point is 4*sizeof([f32;2])+128 plus its two scalar elements.
    node_budget::sum(&[
        std::mem::size_of::<WireRoute>() as u64 + 32,
        wire_struct_guard(),
        string_upper("bppresentation:".len() as u64 + 36)?,
        edge_native_upper()?,
        name,
        product(
            points.len(),
            4 * std::mem::size_of::<[f32; 2]>() as u64
                + 128
                + 2 * (4 * std::mem::size_of::<f32>() as u64 + 128),
        )?,
    ])
}
fn wire_value_layout(
    value: &serde_json::Value,
    patch: &serde_json::Value,
    view: WireFeeRequest<'_>,
) -> Result<WireValueLayout, ProjectCommandError> {
    // No owner DTO or Value clone is constructed. All untrusted vector lengths
    // are priced before Deserialize(&Value) can use their allocation size hints.
    let (strings, path_scratch) = raw_string_layout(value, 0)?;
    let runs = value_array(patch, "removed_runs")?;
    let routes = value_array(patch, "removed_routes")?;
    let mut removed = 0usize;
    let mut vectors = sequence_upper::<RemovedRun>(runs.len())?;
    for run in runs {
        let edges = value_array(run, "edges")?;
        removed = removed
            .checked_add(edges.len())
            .ok_or_else(|| invalid("wire fee edge count overflow"))?;
        vectors = node_budget::sum(&[vectors, sequence_upper::<ConnectionData>(edges.len())?])?;
    }
    vectors = node_budget::sum(&[vectors, sequence_upper::<WireRoute>(routes.len())?])?;
    let mut route_native = 0u64;
    let mut route_wire = 0u64;
    for route in routes {
        let points = value_array(route, "points")?;
        vectors = node_budget::sum(&[vectors, sequence_upper::<[f32; 2]>(points.len())?])?;
        route_native = node_budget::sum(&[route_native, route_value_native(route)?])?;
        // The raw number spelling may normalize to a longer f32 spelling;
        // reserve 32 bytes per coordinate, and all five canonical typed IDs.
        route_wire = node_budget::sum(&[
            route_wire,
            node_budget::compact_count(route)?,
            product(points.len(), 64)?,
            ("bppresentation:".len()
                + 36
                + 2 * ("bpnode:".len() + 36)
                + 2 * ("bppin:".len() + 36)
                + "\"name\":null,".len()) as u64,
        ])?;
    }
    let argument = if view.target.is_some() {
        node_budget::sum(&[
            btree_upper::<cell_semantics::SemanticName, SemanticValue>(1)?,
            std::mem::size_of::<SemanticRef>() as u64 + 64,
        ])?
    } else {
        0
    };
    let dto = node_budget::sum(&[
        std::mem::size_of::<WireDelta>() as u64 + 64,
        vectors,
        argument,
        strings,
    ])?;
    Ok(WireValueLayout {
        dto,
        parse_scratch: strings,
        path_scratch,
        removed,
        routes: routes.len(),
        inserted: usize::from(patch.get("inserted").is_some_and(|v| !v.is_null())),
        route_native,
        route_wire,
    })
}
impl Working {
    /// Core has already paid the encoded-input scan before invoking this hook.
    /// Success is allocation-free: borrow Value/str, read cached Pin positions,
    /// degree/type/route aggregates, and query the owner collection arithmetic.
    pub(super) fn wire_transition_upper_value(
        &self,
        value: &serde_json::Value,
        reverse: bool,
        wire: u64,
    ) -> Result<WireUpper, ProjectCommandError> {
        if self.schema != PROGRAM_SCHEMA {
            return Err(invalid("wire Value preflight requires standalone Program"));
        }
        let patch = value
            .get("wire_patch")
            .ok_or_else(|| invalid("wire fee variant missing"))?;
        let request = patch
            .get("request")
            .ok_or_else(|| invalid("wire fee request missing"))?;
        let view = WireFeeRequest::value(request)?;
        let path = value
            .get("graph")
            .and_then(|v| v.get("identity"))
            .and_then(|v| v.get("path"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| invalid("wire fee graph path missing"))?;
        let graph =
            node_budget::cost_graph(path).ok_or_else(|| invalid("wire fee graph path invalid"))?;
        let layout = wire_value_layout(value, patch, view)?;
        let actual = self
            .wire_current_shape(view, reverse)?
            .ok_or_else(|| invalid("wire fee current action unavailable"))?;
        if graph != actual.graph {
            return Err(invalid("wire fee graph differs from request"));
        }
        let (removed, routes, route_native, route_wire) = if reverse {
            (
                layout
                    .removed
                    .checked_add(actual.removed)
                    .ok_or_else(|| invalid("wire fee reverse degree overflow"))?,
                layout
                    .routes
                    .checked_add(actual.routes)
                    .ok_or_else(|| invalid("wire fee reverse routes overflow"))?,
                node_budget::sum(&[layout.route_native, actual.route_native])?,
                node_budget::sum(&[layout.route_wire, actual.route_wire])?,
            )
        } else {
            (
                layout.removed.max(actual.removed),
                layout.routes.max(actual.routes),
                layout.route_native.max(actual.route_native),
                layout.route_wire.max(actual.route_wire),
            )
        };
        let mut upper = self.wire_upper_from_shape(
            graph,
            removed,
            routes,
            layout.inserted.max(actual.inserted),
            route_native,
            route_wire,
            view.owned_upper()?,
            wire,
            actual.pin_ref_native,
            actual.type_native,
            reverse,
            false,
        )?;
        // Adapter validation and transition each borrow-Deserialize one DTO.
        // There are zero Value clones. The owned DTO and typed-ID/path parsing
        // temporaries are explicitly distinct, as are three path-serialize passes.
        let parse = node_budget::sum(&[layout.dto, layout.parse_scratch])?
            .checked_mul(2)
            .ok_or_else(|| invalid("wire two DTO parse upper overflow"))?;
        let shape_paths = layout
            .path_scratch
            .checked_mul(3)
            .ok_or_else(|| invalid("wire shape path scratch overflow"))?;
        let additional = node_budget::sum(&[parse, shape_paths])?;
        upper.bound.staged_bytes = node_budget::sum(&[upper.bound.staged_bytes, additional])?;
        upper.bound.resident_bytes = node_budget::sum(&[upper.bound.resident_bytes, additional])?;
        // In addition to the kernel's two shape passes, external validation
        // counts the raw Value once and the decoded DTO once before transition.
        let validation_work = node_budget::sum(&[
            wire,
            route_wire,
            layout.path_scratch,
            layout.parse_scratch,
            additional,
        ])?;
        upper.bound.work_units = node_budget::sum(&[upper.bound.work_units, validation_work])?;
        Ok(upper)
    }
}

pub(super) fn decode_for_transition(
    asset: AssetId,
    value: &serde_json::Value,
) -> Result<WireDelta, ProjectCommandError> {
    validate_nested_raw(value)?;
    let delta = WireDelta::deserialize(value).map_err(|e| invalid(e.to_string()))?;
    if delta.asset != asset || delta.is_noop() {
        return Err(invalid("wire transition owner/no-op differs"));
    }
    Ok(delta)
}

// Fixed punctuation of current owning serializers, calibrated against actual
// wire_noop receipts. String bounds stream no data and permit maximum JSON
// escaping; no SemanticPath serializer or Ref factory runs inside preflight.
fn quoted_upper(s: &str) -> Result<u64, ProjectCommandError> {
    (s.len() as u64)
        .checked_mul(6)
        .and_then(|n| n.checked_add(2))
        .ok_or_else(|| invalid("wire JSON string upper overflow"))
}
fn ref_json_upper(kind: &str, path: &str) -> Result<u64, ProjectCommandError> {
    node_budget::sum(&[69, quoted_upper(kind)?, 38, quoted_upper(path)?])
}
impl Working {
    fn wire_noop_proof_bytes_upper(
        &self,
        request: &SemanticActionRequest,
        view: WireFeeRequest<'_>,
        graph: GraphId,
    ) -> Result<u64, ProjectCommandError> {
        let source_key = fee_pin_path(view.source.path)
            .ok_or_else(|| invalid("no-op fee source Pin missing"))?;
        let source = self
            .fee_pin_definition(source_key)
            .ok_or_else(|| invalid("no-op fee source Pin retired"))?;
        let source_ref = ref_json_upper(view.source.kind, view.source.path)?;
        let source_witness = node_budget::sum(&[
            40,
            source_ref,
            node_budget::compact_count(&source.direction)?,
            node_budget::compact_count(&source.data_type)?,
        ])?;
        let (arguments, target_witness) = if let Some(target) = view.target {
            let key =
                fee_pin_path(target.path).ok_or_else(|| invalid("no-op fee target missing"))?;
            let pin = self
                .fee_pin_definition(key)
                .ok_or_else(|| invalid("no-op fee target retired"))?;
            let reference = ref_json_upper(target.kind, target.path)?;
            (
                node_budget::sum(&[3, quoted_upper("blueprint.target_pin")?, 29, reference])?,
                node_budget::sum(&[
                    40,
                    reference,
                    node_budget::compact_count(&pin.direction)?,
                    node_budget::compact_count(&pin.data_type)?,
                ])?,
            )
        } else {
            (2, 4)
        };
        let revision = if let Some(revision) = request.expected_revision {
            node_budget::compact_count(&revision)?
        } else {
            4
        };
        let action = node_budget::sum(&[
            83,
            ("semreq:".len() + 36 + 2) as u64,
            source_ref,
            quoted_upper(view.operation)?,
            arguments,
            revision,
            if request.dry_run { 4 } else { 5 },
        ])?;
        let wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("no-op fee wires missing"))?
            .graph(graph);
        let patch = node_budget::sum(&[
            129,
            action,
            source_witness,
            target_witness,
            node_budget::compact_count(&wires.edges.len())?,
            node_budget::compact_count(&wires.routes.len())?,
        ])?;
        let graph_path = view
            .source
            .path
            .rsplit_once("/nodes/")
            .ok_or_else(|| invalid("no-op graph prefix missing"))?
            .0;
        node_budget::sum(&[
            14,
            52,
            ("asset:".len() + 36 + 2) as u64,
            ref_json_upper("blueprint.graph", graph_path)?,
            patch,
        ])
    }
}
fn raw_keys(value: &serde_json::Value, keys: &[&str]) -> Result<(), ProjectCommandError> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid("wire nested object expected"))?;
    if object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key)) {
        return Err(invalid("wire nested fields differ"));
    }
    Ok(())
}
fn raw_ref(value: &serde_json::Value) -> Result<(), ProjectCommandError> {
    raw_keys(value, &["kind", "identity"])?;
    let identity = &value["identity"];
    raw_keys(identity, &["identity", "document", "path"])?;
    if identity["identity"].as_str() != Some("document_path") {
        return Err(invalid("wire nested identity must be DocumentPath"));
    }
    Ok(())
}
fn raw_pin_type(value: &serde_json::Value) -> Result<(), ProjectCommandError> {
    if value.is_string() {
        return Ok(());
    }
    let object = value
        .as_object()
        .filter(|o| o.len() == 1)
        .ok_or_else(|| invalid("wire PinType variant differs"))?;
    let (variant, body) = object.iter().next().unwrap();
    match variant.as_str() {
        "named_type" if body.is_string() => Ok(()),
        "imported_type" | "library_type" => raw_keys(body, &["import", "type_id"]),
        "imported_library_type" => raw_keys(body, &["import", "library", "type_id"]),
        _ => Err(invalid("wire PinType variant differs")),
    }
}
fn raw_witness(value: &serde_json::Value) -> Result<(), ProjectCommandError> {
    raw_keys(value, &["reference", "direction", "data_type"])?;
    raw_ref(&value["reference"])?;
    raw_pin_type(&value["data_type"])
}
fn validate_nested_raw(value: &serde_json::Value) -> Result<(), ProjectCommandError> {
    raw_ref(
        value
            .get("graph")
            .ok_or_else(|| invalid("wire graph Ref missing"))?,
    )?;
    let patch = value
        .get("wire_patch")
        .ok_or_else(|| invalid("wire patch missing"))?;
    let request = patch
        .get("request")
        .ok_or_else(|| invalid("wire request missing"))?;
    raw_keys(
        request,
        &[
            "request_id",
            "target",
            "operation",
            "arguments",
            "expected_revision",
            "dry_run",
        ],
    )?;
    raw_ref(&request["target"])?;
    let arguments = request["arguments"]
        .as_object()
        .ok_or_else(|| invalid("wire arguments expected"))?;
    for (key, value) in arguments {
        if key != "blueprint.target_pin" {
            return Err(invalid("wire argument key differs"));
        }
        raw_keys(value, &["kind", "value"])?;
        if value["kind"].as_str() != Some("reference") {
            return Err(invalid("wire target argument must be Reference"));
        }
        raw_ref(&value["value"])?;
    }
    raw_witness(
        patch
            .get("source")
            .ok_or_else(|| invalid("wire source witness missing"))?,
    )?;
    let target = patch
        .get("target")
        .ok_or_else(|| invalid("wire target nullable field missing"))?;
    if !target.is_null() {
        raw_witness(target)?;
    }
    Ok(())
}
