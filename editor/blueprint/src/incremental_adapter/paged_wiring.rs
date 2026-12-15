//! Program profile of graph_actions. Each step runs on the preceding private
//! candidate. The final page splice and the two net Diffs are published once.
use super::*;
use cell_project::ProjectDomainPrepareContext;

impl BlueprintWorkingDefinition {
    pub(crate) fn prepare_paged_wiring(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
    ) -> Result<(ProjectDomainDeltaResult, Self), ProjectCommandError> {
        let asset = self.asset();
        let (_, target) = parse_graph_target(&request.target)
            .filter(|(owner, target)| *owner == asset.into_raw() && self.graph(*target).is_some())
            .ok_or_else(|| invalid("wiring needs the current graph reference"))?;
        let GraphTarget::Definition { definition, graph } = target;
        crate::behavior::graph_actions::validate_request_extent(request)?;
        let Some(SemanticValue::List(actions)) = request.arguments.get("behavior.actions") else {
            return Err(invalid("wiring actions required"));
        };
        if request.arguments.len() != 1 || !matches!(actions.len(), 2 | 3) {
            return Err(invalid("expected a wire transfer or insertion"));
        }
        let expected = if actions.len() == 2 {
            &["blueprint.pin_disconnect", "blueprint.pin_connect"][..]
        } else {
            &[
                "blueprint.nodes_move",
                "blueprint.pin_connect",
                "blueprint.pin_connect",
            ][..]
        };
        let mut current = self.clone();
        let mut diff = SemanticDiff::default();
        let mut reverse_diff = SemanticDiff::default();
        let mut steps = Vec::new();
        let mut ordinals = Vec::new();
        let mut keys = BTreeSet::new();
        let mut routes = Vec::new();
        let mut patches = Vec::new();
        let mut moved = None;
        for (ordinal, (row, &operation)) in actions.iter().zip(expected).enumerate() {
            let SemanticValue::Object(fields) = row else {
                return Err(invalid("invalid wiring action"));
            };
            let (
                Some(SemanticValue::Text(op)),
                Some(SemanticValue::Reference(reference)),
                Some(SemanticValue::Object(arguments)),
            ) = (
                fields.get("behavior.operation"),
                fields.get("behavior.target"),
                fields.get("behavior.arguments"),
            )
            else {
                return Err(invalid("complete wiring step required"));
            };
            let movement = operation == "blueprint.nodes_move";
            let scope = if movement {
                parse_graph_target(reference)
            } else {
                parse_pin_target(reference).map(|(owner, target, _, _)| (owner, target))
            };
            if fields.len() != 3 || op != operation || scope != Some((asset.into_raw(), target)) {
                return Err(invalid("unexpected wiring operation or scope"));
            }
            if movement {
                let Some(SemanticValue::List(nodes)) = arguments.get("blueprint.nodes") else {
                    return Err(invalid("missing moved node"));
                };
                let [SemanticValue::Reference(node)] = nodes.as_slice() else {
                    return Err(invalid("expected one node reference"));
                };
                moved = Some(
                    parse_node_target(node)
                        .ok_or_else(|| invalid("moved node is missing"))?
                        .2,
                );
            }
            let child = SemanticActionRequest {
                request_id: request.request_id,
                target: reference.as_ref().clone(),
                operation: name(operation),
                arguments: arguments.clone(),
                expected_revision: request.expected_revision,
                dry_run: request.dry_run,
            };
            cell_project::validate_domain_request(
                crate::behavior::behavior_operation_schema_ref(),
                &child,
            )?;
            let (result, candidate) = current
                .prepare_paged_action(revision, &child, context)?
                .ok_or_else(|| invalid("wiring action unavailable"))?;
            if result.diff.changes.is_empty() && result.reverse_diff.changes.is_empty() {
                if movement
                    && current
                        .paged_program_state()
                        .is_noop_action(asset, revision, &child, &result)?
                {
                    continue;
                }
                return Err(invalid("wire endpoint is missing or unchanged"));
            }
            let state = candidate.ok_or_else(|| invalid("wiring action has no candidate"))?;
            current = working_definition_from_state(state.as_ref())
                .ok_or_else(|| invalid("wiring candidate missing"))?;
            if movement {
                diff = result.diff;
                reverse_diff = result.reverse_diff;
            } else {
                let mut patch = WireDelta::deserialize(&result.delta)
                    .map_err(|e| invalid(e.to_string()))?
                    .wire_patch;
                keys.extend(wire_kernel::affected_keys(&patch.removed_runs));
                if let Some(insert) = &patch.inserted {
                    keys.insert(EdgeKey::from(&insert.edge));
                    keys.extend(insert.previous);
                }
                routes.append(&mut patch.removed_routes);
                patches.push(patch);
            }
            steps.push(result.delta);
            ordinals.push(ordinal);
        }
        validate_wiring(&patches, moved)?;
        let before = self
            .state
            .wires
            .as_ref()
            .expect("indexed wires")
            .graph(graph);
        let after = current
            .state
            .wires
            .as_ref()
            .expect("indexed wires")
            .graph(graph);
        for (output, reverse) in [(&mut diff, false), (&mut reverse_diff, true)] {
            output.changes.extend(
                wire_kernel::records_diff(asset, target, &keys, &routes, before, after, reverse)?
                    .changes,
            );
        }
        let delta = serde_json::json!({
            "definition_sequence": {
                "owner": asset,
                "definition": definition,
                "graph": graph,
                "ordinals": ordinals,
                "steps": steps,
            }
        });
        if json_len(&delta) > MAX_MOVE_DELTA_BYTES
            || json_len(&diff).saturating_add(json_len(&reverse_diff)) > MAX_MOVE_DIFF_BYTES
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "wiring sequence exceeds receipt budget",
            ));
        }
        Ok((
            ProjectDomainDeltaResult {
                delta,
                diff,
                reverse_diff,
            },
            current,
        ))
    }
}

// Guard the shape of the resulting action, including headless requests. An
// unrelated deletion followed by a connection is not a transfer, and inserting
// a card cannot silently drop any second edge from the graph.
fn validate_wiring(
    patches: &[WirePatch],
    moved: Option<NodeId>,
) -> Result<(), ProjectCommandError> {
    let [first, second] = patches else {
        return Err(invalid("expected two wire edits"));
    };
    let mut removed = first.removed_runs.iter().flat_map(|r| &r.edges);
    let old = removed
        .next()
        .filter(|_| removed.next().is_none())
        .ok_or_else(|| invalid("expected one original wire"))?;
    let last = &second
        .inserted
        .as_ref()
        .ok_or_else(|| invalid("missing wire destination"))?
        .edge;
    let source = |e: &ConnectionData| (e.from_node, e.from_pin);
    let destination = |e: &ConnectionData| (e.to_node, e.to_pin);
    if let Some(node) = moved {
        let initial = &first
            .inserted
            .as_ref()
            .ok_or_else(|| invalid("missing insertion wire"))?
            .edge;
        let (left, right) = if initial.to_node == node {
            (initial, last)
        } else {
            (last, initial)
        };
        if !second.removed_runs.is_empty()
            || left.to_node != node
            || right.from_node != node
            || source(left) != source(old)
            || destination(right) != destination(old)
        {
            return Err(invalid(
                "inserted node must split exactly one existing wire",
            ));
        }
    } else {
        let fixed = match first.source.direction {
            PinDirection::Input => source(old) == source(last),
            PinDirection::Output => destination(old) == destination(last),
        };
        if !fixed || old == last {
            return Err(invalid("wire transfer must keep the opposite endpoint"));
        }
    }
    Ok(())
}
