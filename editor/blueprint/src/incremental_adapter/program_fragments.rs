//! Append a closed author fragment through the same indexed Definition rows as
//! callable construction. Project owns the candidate, page history and save.
use super::*;
#[path = "connected_create.rs"]
mod connected_create;
use crate::{
    attachment_working::AttachmentWorking,
    project_adapter::{argument, argument_number, argument_text},
};
use cell_project::ProjectDomainPrepareContext;
use cell_semantics::{SemanticSnapshot, diff_complete_snapshots};
use program_members::{append_property, record};

type ProgramAttachment = AttachmentWorking<NoLocalTarget>;

impl BlueprintWorkingDefinition {
    pub(crate) fn prepare_paged_fragment(
        &self,
        attachment: &ProgramAttachment,
        revision: u64,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
    ) -> Result<(ProjectDomainDeltaResult, ProgramAttachment), ProjectCommandError> {
        let connected = request.operation.as_str() == "blueprint.node_create";
        let schema = if connected {
            crate::document_pages::node_create_schema()
        } else {
            behavior::behavior_operation_schema_ref()
        };
        cell_project::validate_domain_request(schema, request)?;
        let mut plan = Builder {
            original: None,
            working: self.state.as_ref().clone(),
            edits: Vec::new(),
        };
        let (target, mut data) = behavior::author_identity::with_confirmed_behavior_ids(
            self.asset(),
            revision,
            request,
            context,
            || {
                if connected {
                    self.connected_candidate(request, context, &mut plan)
                } else {
                    self.fragment_candidate(request)
                }
            },
        )?;
        let GraphTarget::Definition { graph, .. } = target;
        let declarations = plan.edits.len();
        if connected {
            self.stage_variable_replacement(request, target, &mut plan)?;
        }
        let edit_count = data.nodes.len().saturating_add(data.connections.len());
        if edit_count + plan.edits.len() > MAX_DECLARATION_EDITS {
            return Err(fragment_budget());
        }
        plan.edits.reserve(edit_count);
        for node in data.nodes {
            let presentation = data.presentation.nodes.remove(&node.id);
            plan.append(
                DeclKey::Node(graph, node.id),
                DeclValue::Node { node, presentation },
            )?;
        }
        for edge in data.connections {
            plan.append(
                DeclKey::Wire(
                    graph,
                    edge.from_node,
                    edge.from_pin,
                    edge.to_node,
                    edge.to_pin,
                ),
                DeclValue::Wire(edge),
            )?;
        }
        plan.working.finish_declaration_batch(&plan.edits, false)?;
        let next = Self {
            state: Arc::new(plan.working),
        };
        next.validate_changed_members(&plan.edits, false)?;
        let payload = Payload {
            owner: self.asset(),
            definition: self.id(),
            edits: plan.edits,
        };
        payload.shape(self.asset())?;
        let envelope = Envelope {
            definition_declarations: payload,
        };
        if json_len(&envelope) > MAX_MOVE_DELTA_BYTES {
            return Err(fragment_budget());
        }
        let delta = json(&envelope)?;
        let before = attachment;
        let attachment = attachment.with_definition(next.clone())?;
        let environment = self
            .state
            .base
            .environment
            .as_ref()
            .expect("indexed Program");
        let host = crate::standalone_host::PreparedProgramHost {
            catalog: environment.catalog(),
            registry: environment.registry(),
        };
        attachment.validate_affected_host(&host, [], None, Some(&delta))?;
        let (mut diff, mut reverse_diff) = self.fragment_diffs(
            &next,
            target,
            &envelope.definition_declarations.edits[declarations..],
            revision,
        )?;
        if declarations != 0 {
            let payload = Payload {
                owner: self.asset(),
                definition: self.id(),
                edits: envelope.definition_declarations.edits[..declarations].to_vec(),
            };
            let (mut members, undo) =
                program_members::member_diffs(before, &attachment, &payload, revision)?;
            members.changes.append(&mut diff.changes);
            diff = members;
            reverse_diff.changes.extend(undo.changes);
            if json_len(&diff).saturating_add(json_len(&reverse_diff)) > MAX_MOVE_DIFF_BYTES {
                return Err(fragment_budget());
            }
        }
        Ok((
            ProjectDomainDeltaResult {
                delta,
                diff,
                reverse_diff,
            },
            attachment,
        ))
    }

    fn fragment_candidate(
        &self,
        request: &SemanticActionRequest,
    ) -> Result<(GraphTarget, GraphData), ProjectCommandError> {
        let owner = self.asset().into_raw();
        let single = request.operation.as_str() == "blueprint.node_clone";
        let (target, source) = if single {
            let (_, target, id) = parse_node_target(&request.target)
                .filter(|(document, _, _)| *document == owner)
                .ok_or_else(|| invalid("clone requires a complete current node reference"))?;
            (target, Some(id))
        } else {
            let (_, target) = parse_graph_target(&request.target)
                .filter(|(document, _)| *document == owner)
                .ok_or_else(|| invalid("fragment requires a complete current graph reference"))?;
            (target, None)
        };
        let graph = self
            .graph(target)
            .ok_or_else(|| invalid("fragment graph missing"))?;
        let number = |key| -> Result<f64, ProjectCommandError> {
            let value = argument_number(request, key)?;
            crate::fragment::validate_coordinate(value)?;
            Ok(value)
        };
        let offset = if let Some(id) = source {
            let position = graph
                .node_presentation(id)
                .ok_or_else(|| invalid("clone node absent"))?
                .position;
            [
                number("blueprint.position_x")? - f64::from(position[0]),
                number("blueprint.position_y")? - f64::from(position[1]),
            ]
        } else {
            [number("blueprint.offset_x")?, number("blueprint.offset_y")?]
        };
        let data = if request.operation.as_str() == "blueprint.fragment_paste" {
            crate::fragment::confirmed_fragment(
                argument_text(request, "blueprint.payload")?,
                self.library_imports(),
                offset,
            )?
        } else {
            let ids = if let Some(id) = source {
                vec![id]
            } else {
                let SemanticValue::List(nodes) = argument(request, "blueprint.nodes")? else {
                    return Err(invalid("duplicate requires node references"));
                };
                if nodes.is_empty() || nodes.len() > crate::fragment::MAX_FRAGMENT_NODES {
                    return Err(invalid("duplicate selection must contain 1..=4096 nodes"));
                }
                nodes
                    .iter()
                    .map(|value| {
                        let SemanticValue::Reference(reference) = value else {
                            return Err(invalid("duplicate requires node references"));
                        };
                        parse_node_target(reference)
                            .filter(|(document, graph, _)| (*document, *graph) == (owner, target))
                            .map(|(_, _, id)| id)
                            .ok_or_else(|| {
                                invalid("foreign or incomplete duplicate node reference")
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?
            };
            let mut selected = BTreeSet::new();
            let mut subset = GraphData::default();
            for &id in &ids {
                if !selected.insert(id) {
                    continue;
                }
                let node = graph
                    .node(id)
                    .filter(|node| crate::fragment::can_duplicate_record(node))
                    .ok_or_else(|| {
                        invalid("duplicate node absent or requires its owning declaration")
                    })?;
                subset.nodes.push(node.clone());
                if let Some(row) = graph.node_presentation_override(id) {
                    subset.presentation.nodes.insert(id, row.clone());
                }
            }
            let GraphTarget::Definition { graph, .. } = target;
            subset.connections = self
                .state
                .wires
                .as_ref()
                .ok_or_else(|| invalid("missing fragment wire index"))?
                .graph(graph)
                .internal_connections(&subset.nodes, &selected);
            crate::fragment::confirmed_duplicate(&subset, offset, single)?
        };
        Ok((target, data))
    }

    fn fragment_diffs(
        &self,
        next: &Self,
        target: GraphTarget,
        edits: &[DeclEdit],
        revision: u64,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let GraphTarget::Definition { graph, .. } = target;
        let owner = self.asset().into_raw();
        let old = self.state.node_tables.get(&graph).expect("fragment graph");
        let new = next.state.node_tables.get(&graph).expect("fragment graph");
        let old_wires = self
            .state
            .wires
            .as_ref()
            .expect("indexed wires")
            .graph(graph);
        let new_wires = next
            .state
            .wires
            .as_ref()
            .expect("indexed wires")
            .graph(graph);
        let empty = SemanticSnapshot::new(name("cell.blueprint"), revision);
        let mut added = SemanticSnapshot::new(
            empty.domain.clone(),
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("author revision exhausted"))?,
        );
        let mut edges = BTreeSet::new();
        let mut routes = Vec::new();
        let mut row_bytes = 0;
        for edit in edits {
            match &edit.after {
                Some(DeclValue::Node { node, .. }) => {
                    let editor = next.state.editor(new.get(&node.id).expect("inserted node"));
                    let family = BlueprintSemanticAdapter::new_for_graph(
                        owner,
                        target,
                        added.revision,
                        &editor,
                        &next.state.base.registry,
                    )
                    .author_node_family_snapshot(next.state.schema_source(), node)
                    .ok_or_else(|| invalid("fragment node projection missing"))?;
                    for mut row in family.nodes {
                        row.affordances.retain_mut(|action| {
                            crate::document_pages::describe_graph_action(action);
                            crate::document_pages::supports_operation(action.operation.as_str())
                        });
                        row_bytes += json_len(&row);
                        if row_bytes > MAX_MOVE_DIFF_BYTES {
                            return Err(fragment_budget());
                        }
                        added.nodes.push(row);
                    }
                }
                Some(DeclValue::Wire(edge)) => {
                    edges.insert(wire_state::EdgeKey::from(edge));
                }
                None => match &edit.before {
                    Some(DeclValue::Wire(edge)) => {
                        let key = wire_state::EdgeKey::from(edge);
                        let link = old_wires
                            .edges
                            .get(&key)
                            .ok_or_else(|| invalid("replaced wire absent"))?;
                        edges.insert(key);
                        edges.extend(link.previous);
                        edges.extend(link.next);
                    }
                    Some(DeclValue::Route(route)) => routes.push(route.clone()),
                    _ => return Err(invalid("unexpected fragment removal")),
                },
                _ => return Err(invalid("unexpected fragment record")),
            }
        }
        added.canonicalize();
        let mut forward =
            diff_complete_snapshots(&empty, &added).map_err(|e| invalid(e.to_string()))?;
        let mut reverse =
            diff_complete_snapshots(&added, &empty).map_err(|e| invalid(e.to_string()))?;
        let mut anchors = BTreeSet::new();
        anchors.extend(old.tail());
        for edit in edits {
            if let Some(DeclValue::Node { node, presentation }) = &edit.after {
                anchors.insert(node.id);
                let reference = node_semantic_ref(owner, target, node.id);
                for (key, value) in [
                    ("behavior.node_record", record(node)?),
                    ("behavior.node_presentation", record(presentation)?),
                ] {
                    append_property(
                        &mut forward,
                        &mut reverse,
                        reference.clone(),
                        key,
                        None,
                        Some(value),
                    );
                }
            }
        }
        for id in anchors {
            let anchor = |rows: &NodeMembers| {
                rows.get(&id).map(|_| {
                    let previous = rows.previous(&id).expect("live member");
                    let next = rows.next(&id).expect("live member");
                    SemanticValue::Text(
                        serde_json::json!({"previous": previous, "next": next}).to_string(),
                    )
                })
            };
            append_property(
                &mut forward,
                &mut reverse,
                node_semantic_ref(owner, target, id),
                "behavior.node_order_anchor",
                anchor(old),
                anchor(new),
            );
        }
        append_property(
            &mut forward,
            &mut reverse,
            graph_semantic_ref(owner, target),
            "blueprint.node_count",
            Some(SemanticValue::Integer(old.len() as i64)),
            Some(SemanticValue::Integer(new.len() as i64)),
        );
        if !edges.is_empty() {
            edges.extend(old_wires.tail);
            for (diff, back) in [(&mut forward, false), (&mut reverse, true)] {
                diff.changes.extend(
                    wire_kernel::records_diff(
                        self.asset(),
                        target,
                        &edges,
                        &routes,
                        old_wires,
                        new_wires,
                        back,
                    )?
                    .changes,
                );
            }
            reverse
                .changes
                .sort_by_key(|change| !matches!(change, SemanticChange::RelationRemoved { .. }));
        }
        if json_len(&forward).saturating_add(json_len(&reverse)) > MAX_MOVE_DIFF_BYTES {
            return Err(fragment_budget());
        }
        Ok((forward, reverse))
    }
}

fn fragment_budget() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        "Program fragment edit or semantic effect exceeds budget",
    )
}
