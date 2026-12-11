//! Selected Program members reuse the inline declaration reducer and Slot.
use super::*;
use crate::attachment_working::AttachmentWorking;
use cell_project::ProjectDomainPrepareContext;
use cell_semantics::{SemanticSnapshot, diff_complete_snapshots};

type ProgramAttachment = AttachmentWorking<NoLocalTarget>;

impl BlueprintWorkingDefinition {
    pub(crate) fn prepare_paged_variable(
        &self,
        attachment: &ProgramAttachment,
        revision: u64,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
    ) -> Result<(ProjectDomainDeltaResult, ProgramAttachment), ProjectCommandError> {
        let (delta, slot, next) = behavior::author_identity::with_confirmed_behavior_ids(
            self.asset(),
            revision,
            request,
            context,
            || {
                if request.operation.as_str() == "behavior.variable_create" {
                    let (delta, next) = self
                        .prepare_declaration_with_candidate(revision, request, context)?
                        .ok_or_else(|| invalid("variable declaration producer missing"))?;
                    Ok((delta, attachment.slot_effect(Vec::new()), next))
                } else {
                    self.prepare_declaration_mutation(attachment, revision, request, context)?
                        .ok_or_else(|| invalid("variable declaration mutation missing"))
                }
            },
        )?;
        let payload = decode(self.asset(), &delta)?;
        let next = attachment
            .with_definition(next)?
            .apply_slot_effect(&slot, false)?;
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
        next.validate_affected_host(&host, [], Some(&slot), Some(&delta))?;
        let (diff, reverse_diff) = variable_diffs(attachment, &next, &payload, revision)?;
        Ok((
            ProjectDomainDeltaResult {
                delta,
                diff,
                reverse_diff,
            },
            next,
        ))
    }

    pub(crate) fn paged_program_state(&self) -> &dyn ProjectDomainWorkingState {
        self.state.as_ref()
    }
}

#[derive(Default)]
struct WireChanges {
    edges: BTreeSet<wire_state::EdgeKey>,
    routes: Vec<WireRoute>,
}

fn variable_diffs(
    before: &ProgramAttachment,
    after: &ProgramAttachment,
    payload: &Payload,
    revision: u64,
) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
    if payload.edits.is_empty() {
        return Ok((SemanticDiff::default(), SemanticDiff::default()));
    }
    let next_revision = revision
        .checked_add(1)
        .ok_or_else(|| invalid("author revision exhausted"))?;
    let owner = payload.owner.into_raw();
    let snapshot = |attachment: &ProgramAttachment, revision, forward| {
        let state = &attachment
            .working_definition()
            .expect("inline Program")
            .state;
        let mut result = SemanticSnapshot::new(name("cell.blueprint"), revision);
        for edit in &payload.edits {
            let value = if forward { &edit.after } else { &edit.before };
            match value {
                Some(DeclValue::Variable(row)) => {
                    let mut node = behavior::variable_snapshot_node(
                        owner,
                        payload.definition,
                        row,
                        attachment.initial_value(row.id),
                    )?;
                    node.affordances.retain(|action| {
                        matches!(
                            action.operation.as_str(),
                            "behavior.variable_set" | "behavior.variable_delete"
                        )
                    });
                    result.nodes.push(node);
                }
                Some(DeclValue::Node { node, presentation }) => {
                    let DeclKey::Node(graph, _) = edit.key else {
                        unreachable!()
                    };
                    let target = GraphTarget::Definition {
                        definition: payload.definition,
                        graph,
                    };
                    let editor = state.editor(&NodeImage {
                        node: Arc::new(node.clone()),
                        presentation: presentation.clone(),
                    });
                    let family = BlueprintSemanticAdapter::new_for_graph(
                        owner,
                        target,
                        revision,
                        &editor,
                        &state.base.registry,
                    )
                    .author_node_family_snapshot(state.schema_source(), node)
                    .ok_or_else(|| invalid("changed variable consumer projection missing"))?;
                    result.nodes.extend(family.nodes);
                }
                _ => {}
            }
        }
        Ok::<_, ProjectCommandError>(result)
    };
    let prior = snapshot(before, revision, false)?;
    let successor = snapshot(after, next_revision, true)?;
    let mut forward =
        diff_complete_snapshots(&prior, &successor).map_err(|error| invalid(error.to_string()))?;
    let mut reverse =
        diff_complete_snapshots(&successor, &prior).map_err(|error| invalid(error.to_string()))?;
    let old = &before.working_definition().expect("inline Program").state;
    let new = &after.working_definition().expect("inline Program").state;
    let target = |graph| GraphTarget::Definition {
        definition: payload.definition,
        graph,
    };
    let mut wires = BTreeMap::<GraphId, WireChanges>::new();
    for edit in &payload.edits {
        match edit.key {
            DeclKey::Variable(id) => {
                let reference = behavior::member_ref(owner, payload.definition, "variables", id);
                if edit.before.is_none() || edit.after.is_none() {
                    let neighbor = |key| match key {
                        Some(DeclKey::Variable(id)) => Some(id),
                        _ => None,
                    };
                    let anchor = Some(SemanticValue::Text(
                        serde_json::json!({
                            "previous": neighbor(edit.previous), "next": neighbor(edit.next)
                        })
                        .to_string(),
                    ));
                    append_property(
                        &mut forward,
                        &mut reverse,
                        reference,
                        "behavior.variable_order_anchor",
                        edit.before.as_ref().and(anchor.clone()),
                        edit.after.as_ref().and(anchor),
                    );
                }
            }
            DeclKey::Node(graph, id) => {
                let project = |value: &Option<DeclValue>| match value {
                    Some(DeclValue::Node { node, presentation }) => {
                        Ok((record(node)?, record(presentation)?))
                    }
                    _ => Err(invalid("variable consumer must retain its node")),
                };
                let (old_node, old_presentation) = project(&edit.before)?;
                let (new_node, new_presentation) = project(&edit.after)?;
                let reference = node_semantic_ref(owner, target(graph), id);
                append_property(
                    &mut forward,
                    &mut reverse,
                    reference.clone(),
                    "behavior.node_record",
                    Some(old_node),
                    Some(new_node),
                );
                append_property(
                    &mut forward,
                    &mut reverse,
                    reference,
                    "behavior.node_presentation",
                    Some(old_presentation),
                    Some(new_presentation),
                );
            }
            DeclKey::Wire(graph, from_node, from_pin, to_node, to_pin) => {
                let key = wire_state::EdgeKey {
                    from_node,
                    from_pin,
                    to_node,
                    to_pin,
                };
                let edges = &mut wires.entry(graph).or_default().edges;
                edges.insert(key);
                // Removing a wire also changes its surviving neighbors' anchors.
                for state in [old, new] {
                    if let Some(link) = state
                        .wires
                        .as_ref()
                        .expect("indexed Program")
                        .graph(graph)
                        .edges
                        .get(&key)
                    {
                        edges.extend(link.previous);
                        edges.extend(link.next);
                    }
                }
            }
            DeclKey::Route(graph, _) => {
                let Some(DeclValue::Route(route)) = edit.before.as_ref() else {
                    return Err(invalid("variable consumer route record differs"));
                };
                wires.entry(graph).or_default().routes.push(route.clone());
            }
            _ => return Err(invalid("unexpected changed variable record")),
        }
    }
    for (graph, changes) in wires {
        let old = old.wires.as_ref().expect("indexed Program").graph(graph);
        let new = new.wires.as_ref().expect("indexed Program").graph(graph);
        for (diff, back) in [(&mut forward, false), (&mut reverse, true)] {
            diff.changes.extend(
                wire_kernel::records_diff(
                    payload.owner,
                    target(graph),
                    &changes.edges,
                    &changes.routes,
                    old,
                    new,
                    back,
                )?
                .changes,
            );
        }
    }
    if json_len(&forward).saturating_add(json_len(&reverse)) > MAX_MOVE_DIFF_BYTES {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "variable semantic effect exceeds byte budget",
        ));
    }
    Ok((forward, reverse))
}

fn record<T: Serialize>(row: &T) -> Result<SemanticValue, ProjectCommandError> {
    serde_json::to_string(row)
        .map(SemanticValue::Text)
        .map_err(|error| invalid(error.to_string()))
}

fn append_property(
    forward: &mut SemanticDiff,
    reverse: &mut SemanticDiff,
    target: SemanticRef,
    property: &str,
    before: Option<SemanticValue>,
    after: Option<SemanticValue>,
) {
    if before != after {
        forward.changes.push(SemanticChange::PropertyChanged {
            target: target.clone(),
            property: name(property),
            before: before.clone(),
            after: after.clone(),
        });
        reverse.changes.push(SemanticChange::PropertyChanged {
            target,
            property: name(property),
            before: after,
            after: before,
        });
    }
}
