//! Shared declaration/slot composition for one confirmed owner command.
use super::*;
use crate::attachment_working::{AttachmentWorking, SlotEdit, SlotEffect};
use serde_json::Value;
impl Builder<'_> {
    fn remove(&mut self, k: DeclKey) -> Result<(), ProjectCommandError> {
        let e = self.working.replace_decl(k, None)?;
        self.push(e)
    }
    pub(super) fn replace(&mut self, k: DeclKey, v: DeclValue) -> Result<(), ProjectCommandError> {
        let e = self.working.replace_decl(k, Some(v))?;
        if super::super::exact_json_eq(&e.before, &e.after) {
            return Ok(());
        }
        self.push(e)
    }
    fn users(&self, k: DeclKey) -> Result<Vec<(GraphId, NodeId)>, ProjectCommandError> {
        let Some(set) = self
            .working
            .indexes()
            .declaration_users
            .as_ref()
            .ok_or_else(|| invalid("current declaration users missing"))?
            .refs(k)
        else {
            return Ok(vec![]);
        };
        if set.len() == 1 {
            return Ok(set.iter().map(|(k, _)| *k).collect());
        }
        // ID tree order is not authored array order. Preserve original birth
        // order for several changed users, walking keys only in affected graphs.
        let mut graphs = BTreeSet::new();
        set.try_visit_borrowed(|(g, _), _| {
            graphs.insert(*g);
            Ok::<_, ProjectCommandError>(())
        })?;
        let mut out = Vec::with_capacity(set.len());
        for (g, _) in self
            .working
            .headers
            .as_ref()
            .expect("indexed headers")
            .graphs
            .iter()
        {
            if graphs.contains(g) {
                for (n, _) in self
                    .working
                    .node_tables
                    .get(g)
                    .ok_or_else(|| invalid("current users graph absent"))?
                    .iter()
                {
                    if set.get(&(*g, *n)).is_some() {
                        out.push((*g, *n));
                    }
                }
            }
        }
        Ok(out)
    }
    fn rebind(
        &mut self,
        g: GraphId,
        n: NodeId,
        title: Option<String>,
    ) -> Result<(), ProjectCommandError> {
        let key = DeclKey::Node(g, n);
        let Some(DeclValue::Node {
            mut node,
            presentation,
        }) = self.working.declaration(&key)?
        else {
            return Err(invalid("changed declaration consumer absent"));
        };
        if let Some(title) = title {
            node.title = title;
        }
        let expected = self.requested_signature(g, &node, &node.property)?;
        let graph = self
            .working
            .wires
            .as_ref()
            .and_then(|w| w.graph_if_present(g))
            .ok_or_else(|| invalid("affected graph wires missing"))?;
        let owning = if let NodeProperty::Export(Some(id)) = node.property {
            self.working
                .interfaces
                .get(&id)
                .filter(|d| d.graph == Some(g) && d.kind == InterfaceKind::Function)
                .map(|d| d.id)
        } else {
            None
        };
        let (after, appearance) = crate::author_signature::configured_target(
            &node,
            presentation.as_ref(),
            node.property.clone(),
            expected,
            owning,
            &|n, p| graph.has_pin(n, p),
            &mut |_| crate::behavior::author_identity::confirmed_fresh("signature-pin"),
        )?;
        let mut edges = BTreeSet::new();
        let mut groups = BTreeSet::new();
        for p in node.pins.iter().filter(|p| !after.pins.contains(p)) {
            for table in [&graph.incoming, &graph.outgoing] {
                if let Some(a) = table.get(&(n, *p)) {
                    a.edges.try_visit_borrowed(|k, _| {
                        edges.insert(*k);
                        Ok::<_, ProjectCommandError>(())
                    })?;
                }
            }
            if let Some(refs) = self.working.current_members.references.pin_refs(g, n, *p) {
                groups.extend(refs.iter().map(|(group, _)| *group));
            }
        }
        for edge in edges {
            if let Some(&id) = self
                .working
                .wires
                .as_ref()
                .unwrap()
                .graph_if_present(g)
                .unwrap()
                .edge_route
                .get(&edge)
            {
                self.remove(DeclKey::Route(g, id))?;
            }
            self.remove(DeclKey::Wire(
                g,
                edge.from_node,
                edge.from_pin,
                edge.to_node,
                edge.to_pin,
            ))?;
        }
        for group in groups {
            let mut pins = self
                .working
                .current_members
                .group_pins(g)
                .get(&group)
                .ok_or_else(|| invalid("exposed pin group missing"))?
                .clone();
            crate::author_signature::retain_group_pin_row(&mut pins, n, &after.pins);
            let key = DeclKey::GroupPins(g, group);
            if pins.is_empty() {
                self.remove(key)?;
            } else {
                self.replace(key, DeclValue::GroupPins(pins))?;
            }
        }
        self.replace(
            key,
            DeclValue::Node {
                node: after,
                presentation: appearance,
            },
        )
    }
    fn remove_graph(&mut self, g: GraphId) -> Result<(), ProjectCommandError> {
        if self.working.current_members.main_event_graph() == Some(g) {
            return Err(invalid("cannot remove the main event graph"));
        }
        let root = BlueprintWorkingDefinition {
            state: Arc::new(self.working.clone()),
        };
        let graph = root
            .graph(GraphTarget::Definition {
                definition: root.id(),
                graph: g,
            })
            .ok_or_else(|| invalid("current graph missing"))?;
        let record_count = self.edits.len()
            + 1
            + graph.node_count()
            + graph.connection_count()
            + graph.local_count()
            + graph.comments().len()
            + graph.groups_iter().len()
            + graph.group_pins().len()
            + graph.routes_iter().len();
        if record_count > MAX_DECLARATION_EDITS {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "graph deletion exceeds the declaration record limit",
            ));
        }
        for (id, _) in graph.routes_iter() {
            self.remove(DeclKey::Route(g, id))?;
        }
        for w in graph.connections_iter() {
            self.remove(DeclKey::Wire(
                g,
                w.from_node,
                w.from_pin,
                w.to_node,
                w.to_pin,
            ))?;
        }
        for (id, _) in graph.group_pins() {
            self.remove(DeclKey::GroupPins(g, id))?;
        }
        for (id, _) in graph.groups_iter() {
            self.remove(DeclKey::Group(g, id))?;
        }
        for (id, _) in graph.comments() {
            self.remove(DeclKey::Comment(g, id))?;
        }
        for n in graph.nodes() {
            self.remove(DeclKey::Node(g, n.id))?;
        }
        for l in graph.locals_iter() {
            self.remove(DeclKey::Local(g, l.id))?;
        }
        self.remove(DeclKey::Graph(g))
    }

    pub(super) fn remove_function(
        &mut self,
        function: &InterfaceDeclaration,
        graph: GraphId,
    ) -> Result<(), ProjectCommandError> {
        let key = DeclKey::Interface(function.id);
        let users = self
            .working
            .indexes()
            .declaration_users
            .as_ref()
            .ok_or_else(|| invalid("current declaration users missing"))?;
        if let Some(users) = users.refs(key)
            && let Some(((caller_graph, caller_node), _)) =
                users.iter().find(|((owner, _), _)| *owner != graph)
        {
            return Err(invalid(format!(
                "函数仍被调用，图 {caller_graph} 中的节点 {caller_node} 引用了它"
            )));
        }
        self.remove(key)?;
        self.remove_graph(graph)
    }
}
fn local_target(
    document: cell_id::CellId,
    definition: DefinitionId,
    r: &SemanticRef,
) -> Result<(GraphId, LocalVariableId), ProjectCommandError> {
    let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &r.identity else {
        return Err(invalid("complete graph/local identity required"));
    };
    let (prefix, local) = path
        .as_str()
        .rsplit_once("/locals/")
        .ok_or_else(|| invalid("graph/local path missing"))?;
    let (_, graph) = prefix
        .rsplit_once("/graphs/")
        .ok_or_else(|| invalid("graph/local owner missing"))?;
    let g = graph
        .parse()
        .map_err(|_| invalid("invalid graph identity"))?;
    let id = local
        .parse()
        .map_err(|_| invalid("invalid local identity"))?;
    if crate::local_authoring::local_ref(document, definition, g, id) != *r {
        return Err(invalid("foreign graph/local"));
    }
    Ok((g, id))
}
impl BlueprintWorkingDefinition {
    fn actual_variable_type(
        &self,
        v: &VariableDeclaration,
    ) -> Result<PinType, ProjectCommandError> {
        if let AuthorValue::Binding(id) = v.default {
            return Ok(
                match self
                    .binding_kind(id)?
                    .ok_or_else(|| invalid("variable binding missing"))?
                {
                    BindingKind::LocalTarget => PinType::Handle,
                    BindingKind::Resource => PinType::Resource,
                },
            );
        }
        Ok(v.data_type)
    }
    pub fn prepare_declaration_mutation<L: Clone + PartialEq + Serialize>(
        &self,
        attachment: &AttachmentWorking<L>,
        revision: u64,
        r: &SemanticActionRequest,
        ctx: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<Option<(Value, SlotEffect<L>, Self)>, ProjectCommandError> {
        self.prepare_declaration_mutation_in(attachment, revision, r, ctx, None)
    }
    pub(super) fn prepare_declaration_mutation_in<L: Clone + PartialEq + Serialize>(
        &self,
        attachment: &AttachmentWorking<L>,
        revision: u64,
        r: &SemanticActionRequest,
        ctx: &cell_project::ProjectDomainPrepareContext,
        original: Option<&[DeclEdit]>,
    ) -> Result<Option<(Value, SlotEffect<L>, Self)>, ProjectCommandError> {
        let op = r.operation.as_str();
        if !matches!(
            op,
            "behavior.graph_delete"
                | "behavior.variable_set"
                | "behavior.variable_delete"
                | "behavior.interface_create"
                | "behavior.interface_set"
                | "behavior.interface_delete"
                | "behavior.local_create"
                | "behavior.local_set"
                | "behavior.local_delete"
                | "behavior.binding_remove"
                | "behavior.handler_remove"
                | "behavior.event_set"
                | "behavior.event_delete"
        ) {
            return Ok(None);
        }
        if attachment
            .working_definition()
            .is_none_or(|d| !Arc::ptr_eq(&d.state, &self.state))
            || r.dry_run
            || r.expected_revision != Some(revision)
            || ctx.asset() != self.asset()
            || crate::behavior::author_identity::current_context().as_ref() != Some(ctx)
        {
            return Err(invalid("Declaration/Slot owner/source differs"));
        }
        cell_project::validate_domain_request(crate::behavior::behavior_operation_schema_ref(), r)?;
        let owner = self.asset().into_raw();
        let did = self.id();
        let graph_id = || -> Result<GraphId, ProjectCommandError> {
            let Some((o, GraphTarget::Definition { definition, graph })) =
                crate::parse_graph_target(&r.target)
            else {
                return Err(invalid("complete graph required"));
            };
            if o != owner || definition != did {
                return Err(invalid("foreign graph target"));
            }
            Ok(graph)
        };
        let mut b = Builder {
            working: self.state.as_ref().clone(),
            original,
            edits: vec![],
        };
        let mut slot = vec![];
        match op {
            "behavior.graph_delete" => b.remove_graph(graph_id()?)?,
            "behavior.variable_set" | "behavior.variable_delete" => {
                let id = crate::behavior::member_id(&r.target, owner, did, "variables")?;
                let k = DeclKey::Variable(id);
                let old = self
                    .variable(id)
                    .ok_or_else(|| invalid("variable absent"))?;
                if op.ends_with("_delete") {
                    if let Some(v) = attachment.initial_value(id) {
                        slot.push(SlotEdit::Initial {
                            id,
                            before: Some(v.clone()),
                            after: None,
                        });
                    }
                    b.remove(k)?;
                } else {
                    let new = crate::behavior::variable_value(self.state.schema_source(), r, old)?;
                    let changed =
                        self.actual_variable_type(old)? != self.actual_variable_type(&new)?;
                    if new.data_type != old.data_type
                        && let Some(v) = attachment.initial_value(id)
                    {
                        let next = crate::behavior::convert_author_default(
                            v,
                            old.data_type,
                            new.data_type,
                        )?;
                        if !exact_json_eq(v, &next) {
                            slot.push(SlotEdit::Initial {
                                id,
                                before: Some(v.clone()),
                                after: Some(next),
                            });
                        }
                    }
                    if changed
                        && self
                            .state
                            .headers
                            .as_ref()
                            .and_then(|h| h.metadata.consumers(k))
                            .is_some_and(|s| {
                                s.iter().any(|(k, _)| matches!(k, DeclKey::Interface(_)))
                            })
                    {
                        return Err(invalid(
                            "NeedsRebind: variable type has exported properties",
                        ));
                    }
                    b.replace(k, DeclValue::Variable(new))?;
                    if changed {
                        for (g, n) in b.users(k)? {
                            b.rebind(g, n, None)?;
                        }
                    }
                }
            }
            "behavior.local_create" | "behavior.local_set" | "behavior.local_delete" => {
                if op.ends_with("_create") {
                    let g = graph_id()?;
                    let row =
                        crate::local_authoring::local_value(self.state.schema_source(), r, None)?;
                    b.append(DeclKey::Local(g, row.id), DeclValue::Local(row))?;
                } else {
                    let (g, id) = local_target(owner, did, &r.target)?;
                    let k = DeclKey::Local(g, id);
                    let Some(DeclValue::Local(old)) = b.working.declaration(&k)? else {
                        return Err(invalid("current local missing"));
                    };
                    if op.ends_with("_delete") {
                        b.remove(k)?;
                    } else {
                        let new = crate::local_authoring::local_value(
                            self.state.schema_source(),
                            r,
                            Some(&old),
                        )?;
                        let changed = old.data_type != new.data_type;
                        b.replace(k, DeclValue::Local(new))?;
                        if changed {
                            for (g, n) in b.users(k)? {
                                b.rebind(g, n, None)?;
                            }
                        }
                    }
                }
            }
            "behavior.binding_remove" => {
                let id = crate::behavior::member_id(&r.target, owner, did, "bindings")?;
                b.remove(DeclKey::Binding(id))?;
                if let Some(v) = attachment.target(id) {
                    slot.push(SlotEdit::Target {
                        id,
                        before: Some(v.clone()),
                        after: None,
                    });
                }
                if let Some(v) = attachment.resource(id) {
                    slot.push(SlotEdit::Resource {
                        id,
                        before: Some(v.clone()),
                        after: None,
                    });
                }
            }
            "behavior.handler_remove" => {
                let id = crate::behavior::member_id(&r.target, owner, did, "handlers")?;
                b.remove(DeclKey::Handler(id))?;
            }
            "behavior.event_delete" | "behavior.event_set" => {
                let id = crate::behavior::member_id(&r.target, owner, did, "events")?;
                let k = DeclKey::Event(id);
                if op.ends_with("_delete") {
                    b.remove(k)?;
                } else {
                    let mut e = self
                        .event(id)
                        .ok_or_else(|| invalid("current event missing"))?
                        .clone();
                    if let Some(label) = crate::behavior::optional_text(r, "behavior.name")? {
                        e.name = label.into();
                    }
                    e.parameters = crate::behavior::ports(r, "behavior.inputs", &e.parameters)?;
                    b.replace(k, DeclValue::Event(e))?;
                }
            }
            "behavior.interface_create"
            | "behavior.interface_set"
            | "behavior.interface_delete" => {
                let fresh = op.ends_with("_create");
                let current = if fresh {
                    if r.target != crate::behavior::definition_ref(owner, did) {
                        return Err(invalid("foreign interface owner"));
                    }
                    None
                } else {
                    let id = crate::behavior::member_id(&r.target, owner, did, "interfaces")?;
                    Some(
                        self.interface(id)
                            .ok_or_else(|| invalid("interface missing"))?,
                    )
                };
                if op.ends_with("_delete") {
                    b.remove(DeclKey::Interface(current.unwrap().id))?;
                } else {
                    let d = crate::behavior::interface_value(
                        owner,
                        did,
                        r,
                        |id| self.interface(id),
                        |id| {
                            self.actual_variable_type(
                                self.variable(id)
                                    .ok_or_else(|| invalid("bound variable missing"))?,
                            )
                        },
                    )?;
                    let k = DeclKey::Interface(d.id);
                    if fresh {
                        b.append(k, DeclValue::Interface(d.clone()))?;
                    } else {
                        b.replace(k, DeclValue::Interface(d.clone()))?;
                    }
                    let users = b.users(k)?;
                    for (g, n) in users {
                        let node = b
                            .working
                            .node_tables
                            .get(&g)
                            .and_then(|v| v.get(&n))
                            .ok_or_else(|| invalid("stale interface consumer"))?;
                        let title = current
                            .filter(|old| {
                                old.name != d.name
                                    && d.kind == InterfaceKind::Function
                                    && d.graph == Some(g)
                            })
                            .and_then(|old| {
                                let label = match node.node.template {
                                    NodeTemplate::FunctionEntry => "函数入口",
                                    NodeTemplate::Return => "函数返回",
                                    _ => return None,
                                };
                                (node.node.title == format!("{label}：{}", old.name))
                                    .then(|| format!("{label}：{}", d.name))
                            });
                        b.rebind(g, n, title)?;
                    }
                    if let Some(g) = d.graph {
                        let mut params = BTreeSet::new();
                        for p in d
                            .inputs
                            .iter()
                            .chain(current.into_iter().flat_map(|o| o.inputs.iter()))
                        {
                            b.working
                                .indexes()
                                .visit_parameter_consumers(g, p.id, |n| {
                                    params.insert(n);
                                    Ok(())
                                })?;
                        }
                        for n in params {
                            b.rebind(g, n, None)?;
                        }
                    }
                }
            }
            _ => unreachable!(),
        }
        b.working.finish_declaration_batch(&b.edits, false)?;
        let next = Self {
            state: Arc::new(b.working),
        };
        next.validate_changed_members(&b.edits, false)?;
        let p = Payload {
            owner: self.asset(),
            definition: did,
            edits: b.edits,
        };
        p.shape(self.asset())?;
        Ok(Some((
            serde_json::to_value(Envelope {
                definition_declarations: p,
            })
            .map_err(|e| invalid(e.to_string()))?,
            attachment.slot_effect(slot),
            next,
        )))
    }
}
