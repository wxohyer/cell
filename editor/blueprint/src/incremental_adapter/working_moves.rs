//! 节点与分组批量移动请求的解析、校验与增量应用实现。

use super::*;

/// Shared parser for author preparation and the original-cause check on
/// a self-contained paired move. The transition separately verifies the
/// current row image, allowed geometry, graph membership and group closure.
pub(crate) type RequestedMoves = (
    cell_id::CellId,
    GraphTarget,
    Vec<SemanticRef>,
    Vec<[f64; 2]>,
);
pub(crate) fn requested_move_rows(
    asset: AssetId,
    request: &SemanticActionRequest,
) -> Result<RequestedMoves, ProjectCommandError> {
    let (owner, graph, targets, points) = if request.operation.as_str() == "blueprint.node_move" {
        let (owner, graph, _) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("complete node target required"))?;
        let number = |key| -> Result<f64, ProjectCommandError> {
            match crate::project_adapter::argument(request, key)? {
                SemanticValue::Number(value) => Ok(*value),
                _ => Err(invalid("node position must be a number")),
            }
        };
        (
            owner,
            graph,
            vec![request.target.clone()],
            vec![[
                number("blueprint.position_x")?,
                number("blueprint.position_y")?,
            ]],
        )
    } else {
        let (owner, graph) = parse_graph_target(&request.target)
            .ok_or_else(|| invalid("complete graph target required"))?;
        let (SemanticValue::List(nodes), SemanticValue::List(positions)) = (
            crate::project_adapter::argument(request, "blueprint.nodes")?,
            crate::project_adapter::argument(request, "blueprint.positions")?,
        ) else {
            return Err(invalid("move nodes and positions must be lists"));
        };
        if nodes.is_empty()
            || nodes.len() > DefinitionLimits::default().nodes
            || nodes.len() != positions.len()
        {
            return Err(invalid(
                "move batch needs exactly one position for each node",
            ));
        }
        let targets = nodes
            .iter()
            .map(|value| match value {
                SemanticValue::Reference(reference) => Ok((**reference).clone()),
                _ => Err(invalid("paired node must be a complete reference")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let points = positions
            .iter()
            .map(|value| match value {
                SemanticValue::List(values) => match values.as_slice() {
                    [SemanticValue::Number(x), SemanticValue::Number(y)] => Ok([*x, *y]),
                    _ => Err(invalid("paired position must be [x,y]")),
                },
                _ => Err(invalid("paired position must be [x,y]")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        (owner, graph, targets, points)
    };
    if owner != asset.into_raw() {
        return Err(invalid("move graph belongs to another document"));
    }
    pub(super) fn scope(
        value: &SemanticValue,
        owner: cell_id::CellId,
        graph: GraphTarget,
        depth: usize,
        count: &mut usize,
    ) -> Result<(), ProjectCommandError> {
        *count += 1;
        if depth > 64 || *count > 32768 {
            return Err(invalid("move argument scope budget exceeded"));
        }
        match value {
            SemanticValue::Reference(reference) => {
                let target = parse_graph_target(reference)
                    .or_else(|| {
                        parse_node_target(reference).map(|(owner, graph, _)| (owner, graph))
                    })
                    .or_else(|| {
                        parse_pin_target(reference).map(|(owner, graph, _, _)| (owner, graph))
                    });
                if target != Some((owner, graph)) {
                    return Err(invalid(
                        "move argument reference belongs to another graph or document",
                    ));
                }
            }
            SemanticValue::List(values) => {
                for value in values {
                    scope(value, owner, graph, depth + 1, count)?;
                }
            }
            SemanticValue::Object(values) => {
                for value in values.values() {
                    scope(value, owner, graph, depth + 1, count)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut count = 0;
    for value in request.arguments.values() {
        scope(value, owner, graph, 0, &mut count)?;
    }
    Ok((owner, graph, targets, points))
}

impl Working {
    pub(super) fn apply_moves(
        &self,
        batch: &MoveBatch,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        let (owner, graph) = parse_graph_target(&batch.graph)
            .ok_or_else(|| invalid("complete move graph required"))?;
        let GraphTarget::Definition {
            definition,
            graph: graph_id,
        } = graph;
        if batch.schema_version != 1
            || batch.asset != self.base.asset
            || owner != self.base.asset.into_raw()
            || definition != self.base.document.definition().id
            || self.node_tables.get(&graph_id).is_none()
            || batch.moves.is_empty()
            || batch.moves.len() > DefinitionLimits::default().nodes
            || json_len(batch) > MAX_MOVE_DELTA_BYTES
        {
            return Err(invalid("move batch identity or budget differs"));
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut state = self.clone();
        let mut collection_work = CollectionEditStats::default();
        for movement in &batch.moves {
            let (target_owner, target_graph, node) = parse_node_target(&movement.target)
                .ok_or_else(|| invalid("complete paired node reference required"))?;
            if target_owner != owner || target_graph != graph || !seen.insert(node) {
                return Err(invalid("move batch contains a foreign or repeated node"));
            }
            state = state.apply_field(
                &NodeDelta {
                    schema_version: 1,
                    asset: batch.asset,
                    target: movement.target.clone(),
                    edit: FieldDelta::Presentation {
                        before: movement.before.clone(),
                        after: Some(movement.after.clone()),
                    },
                },
                reverse,
                true,
            )?;
            collection_work = collection_work
                .checked_add(state.collection_edit_stats)
                .map_err(|_| invalid("collection work count overflow"))?;
        }
        // Validate against the original forward calculation even on Undo. A
        // rounded f32 card position cannot be inverted exactly by subtraction.
        let mut original = if reverse { state.clone() } else { self.clone() };
        let mut groups_seen = std::collections::BTreeSet::new();
        for movement in &batch.groups {
            if !groups_seen.insert(movement.id) {
                return Err(invalid("move batch repeats a group"));
            }
            let mut unchanged = movement.before.clone();
            unchanged.position = movement.after.position;
            if unchanged != movement.after
                || movement
                    .after
                    .position
                    .iter()
                    .chain(&movement.before.position)
                    .any(|value| !value.is_finite() || value.abs() > 10_000_000.)
                || movement
                    .before
                    .members
                    .iter()
                    .any(|member| !seen.contains(member))
            {
                return Err(invalid("member move may only translate its complete group"));
            }
            let before = if reverse {
                &movement.after
            } else {
                &movement.before
            };
            if state.graph_groups(graph_id).get(&movement.id) != Some(before) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "group presentation changed before the move",
                ));
            }
            if reverse {
                let work =
                    original.replace_group(graph_id, movement.id, movement.before.clone())?;
                collection_work = collection_work
                    .checked_add(work)
                    .map_err(|_| invalid("collection work count overflow"))?;
            }
        }
        let expected_groups = original.planned_group_moves(graph_id, &batch.moves, false)?;
        if expected_groups.len() != batch.groups.len() {
            return Err(invalid(
                "move batch omits or adds a group presentation change",
            ));
        }
        for movement in &batch.groups {
            let expected = expected_groups
                .iter()
                .find(|expected| expected.id == movement.id)
                .ok_or_else(|| invalid("move batch contains an unrelated group change"))?;
            if movement.before != expected.before || movement.after != expected.after {
                return Err(invalid(
                    "group presentation does not match its members' translation",
                ));
            }
            let (before, after) = if reverse {
                (&movement.after, &movement.before)
            } else {
                (&movement.before, &movement.after)
            };
            state.encoded_upper_bound = state
                .encoded_upper_bound
                .checked_sub(json_len(before))
                .and_then(|bytes| bytes.checked_add(json_len(after)))
                .filter(|bytes| *bytes <= MAX_BODY_BYTES)
                .ok_or_else(|| invalid("group translation exceeds document budget"))?;
            let work = state.replace_group(graph_id, movement.id, after.clone())?;
            collection_work = collection_work
                .checked_add(work)
                .map_err(|_| invalid("collection work count overflow"))?;
        }
        state.collection_edit_stats = collection_work;
        Ok(state)
    }

    /// The same sparse official reducer determines cards during preparation and
    /// replay. Untrusted recovery payloads cannot omit or invent card movement.
    /// A presentation translation neither reads nor changes graph body, routes
    /// or Pin inventories. Visit group IDs from actual member reverse links;
    /// their first member selects each prospective group exactly once.
    pub(super) fn indexed_group_moves(
        &self,
        g: GraphId,
        moves: &[MoveDelta],
        reverse: bool,
    ) -> Result<Vec<GroupMoveDelta>, ProjectCommandError> {
        let nodes = self
            .node_tables
            .get(&g)
            .ok_or_else(|| invalid("missing move graph"))?;
        let groups = self.graph_groups(g);
        let mut deltas = BTreeMap::new();
        for movement in moves {
            let (_, _, id) = parse_node_target(&movement.target)
                .ok_or_else(|| invalid("invalid move node ref"))?;
            let image = nodes
                .get(&id)
                .ok_or_else(|| invalid("move node is not live"))?;
            let old = image
                .presentation
                .clone()
                .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
            let after = if reverse {
                movement
                    .before
                    .clone()
                    .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]))
            } else {
                movement.after.clone()
            };
            if !organization::geometry_valid(after.position, after.size)
                || deltas
                    .insert(
                        id,
                        [
                            after.position[0] - old.position[0],
                            after.position[1] - old.position[1],
                        ],
                    )
                    .is_some()
            {
                return Err(invalid("invalid node geometry or repeated move target"));
            }
        }
        let mut selected = BTreeMap::new();
        for id in deltas.keys() {
            if let Some(refs) = self.current_members.references.node_refs((g, *id)) {
                refs.try_visit_borrowed(|r, _| -> Result<(), ProjectCommandError> {
                    let node_indexes::AttachmentRef::Group(group) = r else {
                        return Ok(());
                    };
                    let row = groups
                        .get(group)
                        .ok_or_else(|| invalid("current move group ref differs"))?;
                    if row.members.first() == Some(id)
                        && row.members.iter().all(|member| deltas.contains_key(member))
                    {
                        selected.insert(*group, row);
                    }
                    Ok(())
                })?;
            }
        }
        let mut result = Vec::with_capacity(selected.len());
        for (&id, &group) in &selected {
            let new = organization::moved_group_position(group, &deltas);
            if !organization::moved_group_valid(group, new) {
                return Err(invalid("invalid translated group geometry or title"));
            }
            let mut depth = 1;
            let mut parent = group.parent;
            while let Some(ancestor) = parent.and_then(|i| selected.get(&i)) {
                depth += 1;
                if depth > 64 {
                    return Err(invalid("selected group hierarchy exceeds depth budget"));
                }
                parent = ancestor.parent;
            }
            let mut after = group.clone();
            after.position = new;
            result.push(GroupMoveDelta {
                id,
                before: group.clone(),
                after,
            });
        }
        Ok(result)
    }
    pub(super) fn planned_group_moves(
        &self,
        graph_id: GraphId,
        moves: &[MoveDelta],
        reverse: bool,
    ) -> Result<Vec<GroupMoveDelta>, ProjectCommandError> {
        if self.headers.is_some() {
            return self.indexed_group_moves(graph_id, moves, reverse);
        }
        let lease = BlueprintWorkingGraph {
            state: Arc::new(self.clone()),
            graph: graph_id,
            source_index: None, // group movement consumes node rows only
        };
        let mut sparse = BlueprintEditor::new();
        let mut positions = Vec::with_capacity(moves.len());
        let mut seen = std::collections::BTreeSet::new();
        for movement in moves {
            let (_, _, node) = parse_node_target(&movement.target)
                .ok_or_else(|| invalid("complete paired node reference required"))?;
            let view = lease
                .node_view(node)
                .ok_or_else(|| invalid("move node missing"))?;
            let current = lease
                .node_presentation(node)
                .ok_or_else(|| invalid("move presentation missing"))?
                .into_owned();
            let replacement = if reverse {
                movement.before.clone().unwrap_or_else(|| {
                    NodePresentation::for_node(lease.node(node).expect("checked node"), [0., 0.])
                })
            } else {
                movement.after.clone()
            };
            sparse.nodes.push(view);
            sparse.presentation.nodes.insert(node, current);
            positions.push((
                node,
                math::Vec2::new(replacement.position[0], replacement.position[1]),
            ));
            seen.insert(node);
        }
        for (id, group) in self.graph_groups(graph_id).iter() {
            if !group.members.is_empty() && group.members.iter().all(|member| seen.contains(member))
            {
                sparse.presentation.groups.insert(*id, group.clone());
            }
        }
        let candidate_groups: std::collections::BTreeSet<_> =
            sparse.presentation.groups.keys().copied().collect();
        // An untouched outer parent is detached only in this temporary graph.
        for group in sparse.presentation.groups.values_mut() {
            if group
                .parent
                .is_some_and(|parent| !candidate_groups.contains(&parent))
            {
                group.parent = None;
            }
        }
        organization::apply_member_move(&mut sparse, &positions).map_err(invalid)?;
        let mut changes = Vec::new();
        for (id, mut after) in sparse.presentation.groups {
            let before = self
                .graph_groups(graph_id)
                .get(&id)
                .expect("selected current group");
            after.parent = before.parent;
            // Retain unchanged whole-group images too: they prove that replay
            // did not omit a card at a floating-point rounding boundary.
            changes.push(GroupMoveDelta {
                id,
                before: before.clone(),
                after,
            });
        }
        Ok(changes)
    }

    /// Layout-only organization reuses the same reversible move delta as direct
    /// author moves. Keep metadata edits on the full adapter until their typed
    /// representation is implemented; never silently omit a presentation field.
    pub(super) fn prepare_organization(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        let Some((owner, target)) = parse_graph_target(&request.target) else {
            return Ok(None);
        };
        if owner != asset.into_raw() {
            return Err(invalid("organization graph belongs to another document"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let operation = organization::OrganizationOperation::from_semantic_value(
            crate::project_adapter::argument(request, organization::ORGANIZATION_ARGUMENT)?,
        )
        .map_err(|error| invalid(error.to_string()))?;
        let Some(selected) = organization::layout_nodes(&operation) else {
            return Ok(None);
        };
        let all = selected.is_empty()
            && matches!(
                operation,
                organization::OrganizationOperation::AutoArrange { .. }
            );
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.base.document.definition().id
            || asset != self.base.asset
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return Err(invalid("organization definition or baseline differs"));
        }
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("organization graph missing"))?;
        if !self.graph_groups(graph).is_empty() {
            return Ok(None);
        }
        if selected.len() > DefinitionLimits::default().nodes {
            return Err(invalid("organization selection exceeds budget"));
        }
        let mut layouts = GraphPresentation::default();
        let effective = |image: &NodeImage| {
            image
                .presentation
                .clone()
                .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]))
        };
        if all {
            layouts
                .nodes
                .extend(members.iter().map(|(id, row)| (*id, effective(row))));
        } else {
            for id in selected {
                let row = members
                    .get(id)
                    .ok_or_else(|| invalid("organization selection node missing"))?;
                layouts.nodes.insert(*id, effective(row));
            }
        }
        let layouts = match &self.wires {
            Some(wires) if !all => {
                // The layout reducer consumes a set of internal endpoint pairs.
                let state = wires.graph(graph);
                let pins = selected.iter().flat_map(|id| {
                    members
                        .get(id)
                        .expect("checked layout node")
                        .node
                        .pins
                        .iter()
                        .map(move |pin| (*id, *pin))
                });
                let edges = state.selection_edges(pins).map(|link| &link.edge);
                organization::reduce_presentation(layouts, edges, &operation)
            }
            Some(wires) => organization::reduce_presentation(
                layouts,
                wires.graph(graph).connections(),
                &operation,
            ),
            None => {
                let data = self
                    .base
                    .document
                    .definition()
                    .graph(graph)
                    .ok_or_else(|| invalid("organization graph absent"))?;
                organization::reduce_presentation(layouts, data.connections.iter(), &operation)
            }
        }
        .map_err(|error| invalid(error.to_string()))?;
        let mut nodes = Vec::new();
        let mut positions = Vec::new();
        for (id, after) in layouts.nodes {
            if !organization::geometry_valid(after.position, after.size) {
                return Err(invalid("invalid organization geometry"));
            }
            let before = effective(members.get(&id).expect("checked organization member"));
            if before == after {
                continue;
            }
            nodes.push(SemanticValue::Reference(Box::new(node_semantic_ref(
                asset.into_raw(),
                target,
                id,
            ))));
            positions.push(SemanticValue::List(
                after
                    .position
                    .iter()
                    .map(|value| SemanticValue::Number(f64::from(*value)))
                    .collect(),
            ));
        }
        if nodes.is_empty() {
            return Ok(candidate.is_some().then(|| ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff: SemanticDiff::default(),
                reverse_diff: SemanticDiff::default(),
            }));
        }
        let mut movement = request.clone();
        movement.operation = name("blueprint.nodes_move");
        movement.arguments = BTreeMap::from([
            (name("blueprint.nodes"), SemanticValue::List(nodes)),
            (name("blueprint.positions"), SemanticValue::List(positions)),
        ]);
        self.prepare_moves_with_noop_capture(asset, revision, &movement, candidate)
            .map(|(result, _)| Some(result))
    }

    pub(super) fn prepare_moves_with_noop(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<(ProjectDomainDeltaResult, bool), ProjectCommandError> {
        self.prepare_moves_with_noop_capture(asset, revision, request, None)
    }
    pub(super) fn prepare_moves_with_noop_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<(ProjectDomainDeltaResult, bool), ProjectCommandError> {
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "move author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("move owner or dry-run differs"));
        }
        let (owner, graph, targets, points) = requested_move_rows(asset, request)?;
        let mut moves = Vec::with_capacity(targets.len());
        let mut diff = SemanticDiff::default();
        let mut reverse_diff = SemanticDiff::default();
        let mut seen = std::collections::BTreeSet::new();
        for (target, point) in targets.into_iter().zip(points) {
            let (target_owner, target_graph, node) = parse_node_target(&target)
                .ok_or_else(|| invalid("complete paired node target required"))?;
            if target_owner != owner || target_graph != graph || !seen.insert(node) {
                return Err(invalid("move contains a foreign or repeated node"));
            }
            if point
                .iter()
                .any(|value| !value.is_finite() || value.abs() > 10_000_000.)
            {
                return Err(invalid("node position exceeds finite coordinate budget"));
            }
            let (_, image) = self.image(&target)?;
            let appearance = image
                .presentation
                .clone()
                .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
            let after = NodePresentation {
                position: [point[0] as f32, point[1] as f32],
                size: appearance.size,
            };
            for (key, before, after) in [
                (
                    "blueprint.position_x",
                    appearance.position[0],
                    after.position[0],
                ),
                (
                    "blueprint.position_y",
                    appearance.position[1],
                    after.position[1],
                ),
            ] {
                if before.to_bits() != after.to_bits() {
                    let change = |before, after| SemanticChange::PropertyChanged {
                        target: target.clone(),
                        property: name(key),
                        before: Some(SemanticValue::Number(f64::from(before))),
                        after: Some(SemanticValue::Number(f64::from(after))),
                    };
                    diff.changes.push(change(before, after));
                    reverse_diff.changes.push(change(after, before));
                }
            }
            if !exact_json_eq(&image.presentation, &Some(after.clone())) {
                let before = SemanticValue::Text(
                    serde_json::to_string(&image.presentation).expect("typed presentation"),
                );
                let after_value = SemanticValue::Text(
                    serde_json::to_string(&Some(&after)).expect("typed presentation"),
                );
                let change = |before, after| SemanticChange::PropertyChanged {
                    target: target.clone(),
                    property: name("behavior.node_presentation"),
                    before: Some(before),
                    after: Some(after),
                };
                diff.changes
                    .push(change(before.clone(), after_value.clone()));
                reverse_diff.changes.push(change(after_value, before));
            }
            moves.push(MoveDelta {
                target,
                before: image.presentation,
                after,
            });
        }
        let GraphTarget::Definition {
            graph: graph_id, ..
        } = graph;
        if self.node_tables.get(&graph_id).is_none() {
            return Err(invalid("move graph missing"));
        }
        let groups = self.planned_group_moves(graph_id, &moves, false)?;
        for movement in &groups {
            if movement.before == movement.after {
                continue;
            }
            let id = movement.id;
            let before_value = SemanticValue::Text(
                serde_json::to_string(&GroupMoveImage {
                    id,
                    group: &movement.before,
                })
                .expect("typed group presentation"),
            );
            let after_value = SemanticValue::Text(
                serde_json::to_string(&GroupMoveImage {
                    id,
                    group: &movement.after,
                })
                .expect("typed group presentation"),
            );
            let change = |before, after| SemanticChange::PropertyChanged {
                target: graph_semantic_ref(owner, graph),
                property: name("behavior.group_presentation"),
                before: Some(before),
                after: Some(after),
            };
            diff.changes
                .push(change(before_value.clone(), after_value.clone()));
            reverse_diff.changes.push(change(after_value, before_value));
        }
        let batch = MoveBatch {
            schema_version: 1,
            asset,
            graph: graph_semantic_ref(owner, graph),
            moves,
            groups,
        };
        if json_len(&batch) > MAX_MOVE_DELTA_BYTES
            || json_len(&diff) + json_len(&reverse_diff) > MAX_MOVE_DIFF_BYTES
        {
            return Err(invalid("move batch delta/diff budget exceeded"));
        }
        capture_definition_candidate(candidate, self.apply_moves(&batch, false)?);
        // Only the reviewed fixed-membership, empty-group case is a proof.
        // None -> Some is an authored presentation even at identical x/y.
        let unchanged = self.graph_groups(graph_id).is_empty()
            && batch.groups.is_empty()
            && batch.moves.iter().all(|movement| {
                movement
                    .before
                    .as_ref()
                    .is_some_and(|before| exact_json_eq(before, &movement.after))
            });
        Ok((
            ProjectDomainDeltaResult {
                delta: json(&batch)?,
                diff,
                reverse_diff,
            },
            unchanged,
        ))
    }
}
