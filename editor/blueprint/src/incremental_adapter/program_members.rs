//! Selected Program members reuse the inline declaration reducer and Slot.
use super::*;
use crate::attachment_working::AttachmentWorking;
use cell_project::ProjectDomainPrepareContext;
use cell_semantics::{SemanticSnapshot, diff_complete_snapshots};

type ProgramAttachment = AttachmentWorking<NoLocalTarget>;

impl BlueprintWorkingDefinition {
    pub(crate) fn prepare_paged_member(
        &self,
        attachment: &ProgramAttachment,
        revision: u64,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
    ) -> Result<(ProjectDomainDeltaResult, ProgramAttachment), ProjectCommandError> {
        let function = if request.operation.as_str() == "behavior.interface_set" {
            let id = behavior::member_id(
                &request.target,
                self.asset().into_raw(),
                self.id(),
                "interfaces",
            )?;
            let function = self
                .interface(id)
                .filter(|row| row.graph.is_some())
                .ok_or_else(|| invalid("请选择有实现图的函数或任务"))?;
            let kind = match function.kind {
                InterfaceKind::Function => "function",
                InterfaceKind::Task => "task",
                _ => return Err(invalid("请选择独立蓝图中的函数或任务")),
            };
            if request
                .arguments
                .keys()
                .any(|key| !crate::document_pages::function_edit_parameter(key.as_str()))
                || behavior::optional_text(request, "behavior.kind")?
                    .is_some_and(|requested| requested != kind)
            {
                return Err(invalid(
                    "只能编辑同类声明的名称、可见性、输入输出和函数纯度",
                ));
            }
            Some(function)
        } else {
            None
        };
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
                        .ok_or_else(|| invalid("Program member mutation missing"))
                }
            },
        )?;
        if let Some(before) = function {
            let after = next
                .interface(before.id)
                .ok_or_else(|| invalid("prepared function declaration missing"))?;
            if before.visibility == InterfaceVisibility::Public
                && (after.visibility != before.visibility
                    || after.inputs != before.inputs
                    || after.outputs != before.outputs)
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "无法核实跨文档调用，当前只支持修改公开函数或任务的名称及函数纯度",
                ));
            }
        }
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
        let (diff, reverse_diff) = member_diffs(attachment, &next, &payload, revision)?;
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

pub(super) fn member_diffs(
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
                Some(DeclValue::Interface(row)) => {
                    let mut nodes =
                        behavior::interface_snapshot_nodes(owner, payload.definition, row)?;
                    for node in &mut nodes {
                        node.affordances.retain_mut(|action| {
                            crate::document_pages::scope_function_edit(action, Some(row.kind));
                            action.operation.as_str() != "behavior.interface_delete"
                                || row.visibility == InterfaceVisibility::Private
                        });
                    }
                    result.nodes.extend(nodes);
                }
                Some(DeclValue::Local(row)) => {
                    let DeclKey::Local(graph, _) = edit.key else {
                        unreachable!()
                    };
                    result.nodes.push(crate::local_authoring::snapshot_node(
                        owner,
                        payload.definition,
                        graph,
                        row,
                    )?);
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
                    let mut family = BlueprintSemanticAdapter::new_for_graph(
                        owner,
                        target,
                        revision,
                        &editor,
                        &state.base.registry,
                    )
                    .author_node_family_snapshot(state.schema_source(), node)
                    .ok_or_else(|| invalid("changed member consumer projection missing"))?;
                    for row in &mut family.nodes {
                        state.scope_paged_clone(row);
                    }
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
    let mut pin_groups = BTreeSet::new();
    for edit in &payload.edits {
        match edit.key {
            DeclKey::Variable(_) | DeclKey::Local(..) => {
                if edit.before.is_some() && edit.after.is_some() {
                    continue;
                }
                let (reference, property) = match edit.key {
                    DeclKey::Variable(id) => (
                        behavior::member_ref(owner, payload.definition, "variables", id),
                        "behavior.variable_order_anchor",
                    ),
                    DeclKey::Local(graph, id) => (
                        crate::local_authoring::local_ref(owner, payload.definition, graph, id),
                        "behavior.local_order_anchor",
                    ),
                    _ => unreachable!(),
                };
                let neighbor = |key| match key {
                    Some(DeclKey::Variable(id)) => Some(id.into_raw()),
                    Some(DeclKey::Local(_, id)) => Some(id.into_raw()),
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
                    property,
                    edit.before.as_ref().and(anchor.clone()),
                    edit.after.as_ref().and(anchor),
                );
            }
            DeclKey::Interface(_) => {}
            DeclKey::Node(graph, id) => {
                let project = |value: &Option<DeclValue>| match value {
                    Some(DeclValue::Node { node, presentation }) => {
                        Ok((record(node)?, record(presentation)?))
                    }
                    _ => Err(invalid("member consumer must retain its node")),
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
                    return Err(invalid("member consumer route record differs"));
                };
                wires.entry(graph).or_default().routes.push(route.clone());
            }
            DeclKey::GroupPins(graph, group) => {
                pin_groups.insert((graph, group));
            }
            _ => return Err(invalid("unexpected changed Program member record")),
        }
    }
    for (graph, group) in pin_groups {
        let old_pins = old.current_members.group_pins(graph).get(&group);
        let new_pins = new.current_members.group_pins(graph).get(&group);
        append_property(
            &mut forward,
            &mut reverse,
            crate::graph_address::group_pins_record_semantic_ref(owner, target(graph), group),
            "behavior.group_pins_record",
            old_pins.map(record).transpose()?,
            new_pins.map(record).transpose()?,
        );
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
            "Program member semantic effect exceeds byte budget",
        ));
    }
    Ok((forward, reverse))
}

pub(super) fn record<T: Serialize>(row: &T) -> Result<SemanticValue, ProjectCommandError> {
    serde_json::to_string(row)
        .map(SemanticValue::Text)
        .map_err(|error| invalid(error.to_string()))
}

pub(super) fn append_property(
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
