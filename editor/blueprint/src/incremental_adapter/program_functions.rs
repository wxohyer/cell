//! Callable declaration and its dedicated graph form one paged Program edit.
use super::*;
use crate::attachment_working::AttachmentWorking;
use cell_project::ProjectDomainPrepareContext;
use cell_semantics::{SemanticSnapshot, diff_complete_snapshots};

type ProgramAttachment = AttachmentWorking<NoLocalTarget>;

impl BlueprintWorkingDefinition {
    pub(crate) fn prepare_paged_function(
        &self,
        attachment: &ProgramAttachment,
        revision: u64,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
    ) -> Result<
        (
            ProjectDomainDeltaResult,
            ProgramAttachment,
            ExportId,
            GraphId,
        ),
        ProjectCommandError,
    > {
        let create = matches!(
            request.operation.as_str(),
            "behavior.function_create" | "behavior.task_create"
        );
        let (function, graph, next) = behavior::author_identity::with_confirmed_behavior_ids(
            self.asset(),
            revision,
            request,
            context,
            || {
                if create {
                    let (delta, next) = self
                        .prepare_declaration_with_candidate(revision, request, context)?
                        .ok_or_else(|| invalid("function declaration producer missing"))?;
                    let function = decode(self.asset(), &delta)?
                        .edits
                        .iter()
                        .find_map(|edit| match edit.key {
                            DeclKey::Interface(id) => next.interface(id),
                            _ => None,
                        })
                        .ok_or_else(|| invalid("new function declaration missing"))?;
                    let graph = function
                        .graph
                        .ok_or_else(|| invalid("new function graph missing"))?;
                    Ok((function.id, graph, next))
                } else {
                    self.prepare_function_removal(request)
                }
            },
        )?;
        let live = if create { &next } else { self };
        let host = crate::standalone_host::PreparedProgramHost {
            catalog: self
                .state
                .base
                .environment
                .as_ref()
                .expect("indexed Program")
                .catalog(),
            registry: &self.state.base.registry,
        };
        let (diff, reverse_diff) = live.function_diffs(function, graph, revision, create)?;
        let attachment = attachment.with_definition(next)?;
        // Birth adds only checked callable endpoints; retirement removes the
        // entire graph. Host-bound rows and the Slot are unchanged.
        attachment.validate_affected_host(&host, [], None, None)?;
        Ok((
            ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff,
                reverse_diff,
            },
            attachment,
            function,
            graph,
        ))
    }

    fn prepare_function_removal(
        &self,
        request: &SemanticActionRequest,
    ) -> Result<(ExportId, GraphId, Self), ProjectCommandError> {
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let id = behavior::member_id(
            &request.target,
            self.asset().into_raw(),
            self.id(),
            "interfaces",
        )?;
        let function = self
            .interface(id)
            .filter(|row| matches!(row.kind, InterfaceKind::Function | InterfaceKind::Task))
            .ok_or_else(|| invalid("请选择独立蓝图中的函数或任务"))?;
        if function.visibility != InterfaceVisibility::Private {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "无法核实跨文档调用，当前不能删除公开函数或任务",
            ));
        }
        let graph = function
            .graph
            .ok_or_else(|| invalid("函数或任务没有专属实现图"))?;
        if self.main_graph() == Some(graph)
            || self.main_event_graph() == Some(graph)
            || self
                .interfaces_iter()
                .any(|row| row.id != id && row.graph == Some(graph))
            || self.handlers().any(|row| row.graph == graph)
        {
            return Err(invalid("实现图仍有其他声明或处理器使用"));
        }
        let mut plan = Builder {
            original: None,
            working: self.state.as_ref().clone(),
            edits: Vec::new(),
        };
        plan.remove_function(function, graph)?;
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
        Ok((id, graph, next))
    }

    fn function_diffs(
        &self,
        function: ExportId,
        graph: GraphId,
        revision: u64,
        create: bool,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let next_revision = revision
            .checked_add(1)
            .ok_or_else(|| invalid("author revision exhausted"))?;
        let domain = name("cell.blueprint");
        let live_revision = if create { next_revision } else { revision };
        let owner = self.asset().into_raw();
        let target = GraphTarget::Definition {
            definition: self.id(),
            graph,
        };
        let lease = self
            .graph(target)
            .ok_or_else(|| invalid("function graph missing"))?;
        let mut body = GraphDefinition {
            id: graph,
            name: lease.name().into(),
            data: GraphData::default(),
            locals: lease.locals_iter().cloned().collect(),
        };
        self.state.install_current_graph(graph, &mut body.data);
        body.data.presentation.groups = lease
            .groups_iter()
            .map(|(id, row)| (id, row.clone()))
            .collect();
        let function = self
            .interface(function)
            .ok_or_else(|| invalid("function declaration missing"))?;
        let definition = self.state.schema_source();
        let mut live = SemanticSnapshot::new(domain.clone(), live_revision);
        live.nodes.extend(behavior::graph_snapshot_nodes(
            owner,
            live_revision,
            definition,
            &body,
            &self.state.base.registry,
            false,
        )?);
        live.nodes.extend(behavior::interface_snapshot_nodes(
            owner,
            self.id(),
            function,
        )?);
        let graph_reference = graph_semantic_ref(owner, target);
        let graph_properties = &mut live
            .nodes
            .iter_mut()
            .find(|node| node.reference == graph_reference)
            .ok_or_else(|| invalid("function graph projection missing"))?
            .properties;
        let graph_record = graph_properties
            .remove("behavior.graph_record")
            .ok_or_else(|| invalid("function graph record missing"))?
            .value;
        let graph_name = graph_properties
            .remove("behavior.graph_name")
            .ok_or_else(|| invalid("function graph name missing"))?
            .value;
        let interface_reference = behavior::member_ref(owner, self.id(), "interfaces", function.id);
        let interface_record = live
            .nodes
            .iter_mut()
            .find(|node| node.reference == interface_reference)
            .and_then(|node| node.properties.remove("behavior.declaration"))
            .ok_or_else(|| invalid("function declaration record missing"))?
            .value;
        let scope = BlueprintDefinition {
            graphs: vec![body],
            ..BlueprintDefinition::new(self.id())
        };
        crate::local_authoring::append_snapshot(&mut live, owner, &scope)?;
        for node in &mut live.nodes {
            self.state.scope_paged_clone(node);
            node.affordances.retain_mut(|action| {
                crate::document_pages::describe_graph_action(action);
                crate::document_pages::scope_function_edit(action, Some(function.kind));
                let operation = action.operation.as_str();
                crate::document_pages::supports_operation(operation)
                    && (operation != "behavior.interface_delete"
                        || function.visibility == InterfaceVisibility::Private)
            });
        }
        let empty = SemanticSnapshot::new(domain, if create { revision } else { next_revision });
        let mut presence =
            diff_complete_snapshots(&empty, &live).map_err(|e| invalid(e.to_string()))?;
        let mut absence =
            diff_complete_snapshots(&live, &empty).map_err(|e| invalid(e.to_string()))?;
        let mut exact = |target: SemanticRef, property: &str, value: SemanticValue| {
            presence.changes.push(SemanticChange::PropertyChanged {
                target: target.clone(),
                property: name(property),
                before: None,
                after: Some(value.clone()),
            });
            absence.changes.push(SemanticChange::PropertyChanged {
                target,
                property: name(property),
                before: Some(value),
                after: None,
            });
        };
        exact(
            graph_reference.clone(),
            "behavior.graph_record",
            graph_record,
        );
        exact(
            interface_reference.clone(),
            "behavior.declaration",
            interface_record,
        );
        exact(graph_reference.clone(), "behavior.graph_name", graph_name);
        if !scope.graphs[0].locals.is_empty() {
            exact(
                graph_reference.clone(),
                "behavior.local_declarations",
                SemanticValue::Text(
                    serde_json::to_string(&scope.graphs[0].locals)
                        .map_err(|e| invalid(e.to_string()))?,
                ),
            );
        }
        for (key, reference, property) in [
            (
                DeclKey::Graph(graph),
                graph_reference,
                "behavior.graph_order_anchor",
            ),
            (
                DeclKey::Interface(function.id),
                interface_reference,
                "behavior.interface_order_anchor",
            ),
        ] {
            let (previous, next) = self.state.declaration_neighbors(&key)?;
            let member = |key| match key {
                DeclKey::Graph(id) => Some(id.to_string()),
                DeclKey::Interface(id) => Some(id.to_string()),
                _ => None,
            };
            exact(
                reference,
                property,
                SemanticValue::Text(
                    serde_json::json!({
                        "previous": previous.and_then(member), "next": next.and_then(member)
                    })
                    .to_string(),
                ),
            );
        }
        if json_len(&presence).saturating_add(json_len(&absence)) > MAX_MOVE_DIFF_BYTES {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "函数或任务变更超过语义记录字节预算",
            ));
        }
        Ok(if create {
            (presence, absence)
        } else {
            (absence, presence)
        })
    }
}
