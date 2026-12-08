//! Working 节点删除规划、参数消费者遍历与来源覆盖校验实现。

use super::*;

impl Working {
    pub(in super::super) fn plan_node_delete(
        &self,
        request: &SemanticActionRequest,
    ) -> Result<LocalNodeDelete, ProjectCommandError> {
        let mut ids = BTreeSet::new();
        let target = request_target(self.base.asset, request, |id| {
            ids.insert(id);
            Ok(())
        })?;
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.base.document.definition().id {
            return Err(invalid("delete Definition differs"));
        }
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete graph absent"))?;
        for id in &ids {
            let image = members
                .get(id)
                .ok_or_else(|| invalid("delete target is not live"))?;
            if matches!(
                image.node.template,
                NodeTemplate::FunctionEntry | NodeTemplate::Return
            ) {
                return Err(invalid(
                    "function endpoints cannot be deleted independently",
                ));
            }
        }
        let mut node_runs = Vec::new();
        for id in &ids {
            let left = *members
                .previous(id)
                .ok_or_else(|| invalid("delete node order absent"))?;
            if left.is_some_and(|p| ids.contains(&p)) {
                continue;
            }
            let mut nodes = Vec::new();
            let mut cursor = Some(*id);
            while let Some(id) = cursor.filter(|id| ids.contains(id)) {
                let image = members
                    .get(&id)
                    .ok_or_else(|| invalid("delete node run stale"))?;
                nodes.push(DeleteNodeImage {
                    node: image.node.as_ref().clone(),
                    presentation: image.presentation.clone(),
                });
                cursor = *members
                    .next(&id)
                    .ok_or_else(|| invalid("delete node next absent"))?;
                if nodes.len() > ids.len() {
                    return Err(invalid("delete node order cycle"));
                }
            }
            node_runs.push(NodeRun {
                left,
                right: cursor,
                nodes,
            });
        }
        node_runs.sort_by_key(|r| r.nodes[0].node.id);
        let mut edges = BTreeSet::new();
        let mut comments = BTreeSet::new();
        let mut groups = BTreeSet::new();
        let mut group_pins = BTreeSet::new();
        let mut events = BTreeSet::new();
        let mut handlers = BTreeSet::new();
        let wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("delete wire source absent"))?
            .graph(graph);
        for id in &ids {
            for pin in &members.get(id).unwrap().node.pins {
                for table in [&wires.incoming, &wires.outgoing] {
                    if let Some(adj) = table.get(&(*id, *pin)) {
                        edges.extend(adj.edges.iter().map(|(key, _)| *key));
                    }
                }
            }
            if let Some(refs) = self.current_members.references.node_refs((graph, *id)) {
                for (r, _) in refs.iter() {
                    match r {
                        AttachmentRef::Comment(id) => {
                            comments.insert(*id);
                        }
                        AttachmentRef::Group(id) => {
                            groups.insert(*id);
                        }
                        AttachmentRef::GroupPin(id, _) => {
                            group_pins.insert(*id);
                        }
                        AttachmentRef::Handler(id) => {
                            handlers.insert(*id);
                        }
                        AttachmentRef::EventEntry(id) => {
                            events.insert(*id);
                        }
                    }
                }
            }
        }
        group_pins.extend(
            self.current_members
                .empty_group_pins(graph)
                .iter()
                .map(|(id, _)| *id),
        );
        let group_table = self
            .groups
            .get(&graph)
            .ok_or_else(|| invalid("delete current groups absent"))?;
        let removed_groups: BTreeSet<_> = groups
            .iter()
            .filter(|id| {
                group_table
                    .get(id)
                    .is_some_and(|g| g.members.iter().all(|id| ids.contains(id)))
            })
            .copied()
            .collect();
        for id in &removed_groups {
            if let Some(children) = self.current_members.references.group_children(graph, *id) {
                groups.extend(children.iter().map(|(id, _)| *id));
            }
            if self.current_members.group_pins(graph).get(id).is_some() {
                group_pins.insert(*id);
            }
        }
        let comments = comments
            .into_iter()
            .map(|id| {
                let before = self
                    .current_members
                    .comments(graph)
                    .get(&id)
                    .ok_or_else(|| invalid("delete comment locator stale"))?
                    .clone();
                let mut after = before.clone();
                after.members.retain(|id| !ids.contains(id));
                Ok(CommentChange { id, before, after })
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        let groups = groups
            .into_iter()
            .map(|id| {
                let before = group_table
                    .get(&id)
                    .ok_or_else(|| invalid("delete group locator stale"))?
                    .clone();
                let mut after = before.clone();
                after.members.retain(|id| !ids.contains(id));
                if after.parent.is_some_and(|id| removed_groups.contains(&id)) {
                    after.parent = None;
                }
                let after = (!after.members.is_empty()).then_some(after);
                Ok(GroupChange { id, before, after })
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        let group_pins = group_pins
            .into_iter()
            .map(|group| {
                let before = self
                    .current_members
                    .group_pins(graph)
                    .get(&group)
                    .ok_or_else(|| invalid("delete group Pin locator stale"))?
                    .clone();
                let after: Vec<_> = before
                    .iter()
                    .copied()
                    .filter(|pin| !ids.contains(&pin.node))
                    .collect();
                let after = if removed_groups.contains(&group) || after.is_empty() {
                    None
                } else {
                    Some(after)
                };
                Ok(pin_shape::GroupPinChange {
                    group,
                    before: Some(before),
                    after,
                })
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        let events = events
            .into_iter()
            .map(|id| {
                let before = self
                    .current_members
                    .event(id)
                    .ok_or_else(|| invalid("delete event locator stale"))?
                    .clone();
                let mut after = before.clone();
                after.entry = None;
                Ok(EventEntryChange { id, before, after })
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        let mut handler_runs = Vec::new();
        let hm = self.current_members.handler_members();
        for id in &handlers {
            let left = *hm
                .previous(id)
                .ok_or_else(|| invalid("delete handler order absent"))?;
            if left.is_some_and(|id| handlers.contains(&id)) {
                continue;
            }
            let mut values = Vec::new();
            let mut cursor = Some(*id);
            while let Some(id) = cursor.filter(|id| handlers.contains(id)) {
                let h = hm
                    .get(&id)
                    .ok_or_else(|| invalid("delete handler missing"))?;
                if h.graph != graph || !ids.contains(&h.entry) {
                    return Err(invalid("delete handler locator scope differs"));
                }
                values.push(h.clone());
                cursor = *hm
                    .next(&id)
                    .ok_or_else(|| invalid("delete handler next absent"))?;
                if values.len() > handlers.len() {
                    return Err(invalid("delete handler order cycle"));
                }
            }
            handler_runs.push(HandlerRun {
                left,
                right: cursor,
                handlers: values,
            });
        }
        handler_runs.sort_by_key(|r| r.handlers[0].id);
        let mut patch = DeletePatch {
            request: request.clone(),
            before_graph_nodes: members.len(),
            before_definition_pins: self.indexes().live_pin_count(),
            before_handlers: hm.len(),
            before_group_pin_entries: self.current_members.group_pin_count(graph),
            node_runs,
            wires: wire_kernel::plan_removal(wires, &edges)?,
            comments,
            groups,
            group_pins,
            events,
            handler_runs,
        };
        patch
            .comments
            .retain(|r| !exact_json_eq(&r.before, &r.after));
        patch
            .groups
            .retain(|r| !exact_json_eq(&Some(r.before.clone()), &r.after));
        patch.group_pins.retain(|r| r.before != r.after);
        let delta = LocalNodeDelete {
            schema_version: 1,
            asset: self.base.asset,
            graph: graph_semantic_ref(self.base.asset.into_raw(), target),
            node_delete: patch,
        };
        delta.validate(self.base.asset)?;
        Ok(delta)
    }

    pub(in super::super) fn visit_event_parameter_consumers(
        &self,
        graph: GraphId,
        event: EventId,
        mut visit: impl FnMut(blueprint_definition::PortId, NodeId) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        let event = self
            .current_members
            .event(event)
            .ok_or_else(|| invalid("delete parameter event declaration absent"))?;
        for parameter in &event.parameters {
            self.indexes()
                .visit_parameter_consumers(graph, parameter.id, |id| visit(parameter.id, id))?;
        }
        Ok(())
    }

    /// Query the candidate's remaining handler sources using only the original
    /// borrowed selection. Event.entry never grants a Parameter source.
    pub(super) fn delete_remaining_event_sources(
        &self,
        graph: GraphId,
        event: EventId,
        request: &SemanticActionRequest,
    ) -> Result<u64, ProjectCommandError> {
        let mut removed = 0u64;
        visit_unique_request_targets(self.base.asset, request, |id| {
            if let Some(refs) = self.current_members.references.node_refs((graph, id)) {
                refs.try_visit_borrowed(|reference, _| {
                    if let AttachmentRef::Handler(id) = reference {
                        let handler = self
                            .current_members
                            .handler(*id)
                            .ok_or_else(|| invalid("delete handler source locator stale"))?;
                        if handler.event == event {
                            removed = removed
                                .checked_add(1)
                                .ok_or_else(|| invalid("delete handler source count overflow"))?;
                        }
                    }
                    Ok(())
                })?;
            }
            Ok(())
        })?;
        self.current_members
            .graph_event_source_count(graph, event)
            .checked_sub(removed)
            .ok_or_else(|| invalid("delete handler source count differs"))
    }

    pub(in super::super) fn visit_delete_request_parameter_consumers(
        &self,
        graph: GraphId,
        request: &SemanticActionRequest,
        mut visit: impl FnMut(
            blueprint_definition::PortId,
            NodeId,
            SignatureShape,
        ) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        visit_request_targets(self.base.asset, request, |node| {
            let Some(refs) = self.current_members.references.node_refs((graph, node)) else {
                return Ok(());
            };
            refs.try_visit_borrowed(|reference, _| {
                let AttachmentRef::Handler(handler) = reference else {
                    return Ok(());
                };
                let event = self
                    .current_members
                    .handler(*handler)
                    .ok_or_else(|| invalid("delete handler locator stale"))?
                    .event;
                self.visit_event_parameter_consumers(graph, event, |port, id| {
                    if request_removes_node(self.base.asset, request, id)? {
                        return Ok(());
                    }
                    // Shape validation borrows the recipe; no emitted Pin Vec
                    // is allocated during typed upper. Actual output validation
                    // below runs the original signature comparison after A.
                    let shape =
                        self.delete_candidate_parameter_shape(graph, port, id, |event| {
                            Ok(self.delete_remaining_event_sources(graph, event, request)? != 0)
                        })?;
                    visit(port, id, shape)
                })
            })
        })?;
        Ok(())
    }

    pub(in super::super) fn delete_candidate_parameter_shape(
        &self,
        graph: GraphId,
        port: blueprint_definition::PortId,
        id: NodeId,
        mut event_remains: impl FnMut(EventId) -> Result<bool, ProjectCommandError>,
    ) -> Result<SignatureShape, ProjectCommandError> {
        let cache = self
            .signature_metrics
            .as_ref()
            .filter(|cache| cache.matches_base(&self.base))
            .ok_or_else(|| invalid("delete current signature source differs"))?;
        let image = self
            .node_tables
            .get(&graph)
            .and_then(|members| members.get(&id))
            .ok_or_else(|| invalid("delete parameter consumer locator stale"))?;
        let lookup = cache.with_current_source_visit(graph, id, Some(port), |visitor| {
            self.current_members
                .visit_parameter_event_sources(graph, port, |event| {
                    if event_remains(event.id)? {
                        visitor(event)?;
                    }
                    Ok(())
                })
        })?;
        lookup
            .shape(graph, image.node.as_ref().into())
            .map_err(|error| invalid(error.to_string()))
    }

    pub(super) fn delete_lookup<'a>(
        &'a self,
        graph: GraphId,
        node: &NodeData,
        _patch: &DeletePatch,
    ) -> Result<signature_metrics::CurrentEntryLookup<'a>, ProjectCommandError> {
        self.current_node_signature_lookup(graph, node)
    }

    /// Before a replan or any exact-comparison serializer can clone source
    /// rows, prove that the prepaid incoming layout covers that whole source.
    /// Equality here is borrowed typed equality; canonical signed-zero/exact
    /// identity checks remain in the original planner and transition below.
    pub(super) fn validate_delete_source_coverage(
        &self,
        delta: &LocalNodeDelete,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        let GraphTarget::Definition { graph, .. } = delta.target()?;
        let p = &delta.node_delete;
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete source member root absent"))?;
        let groups = self
            .groups
            .get(&graph)
            .ok_or_else(|| invalid("delete source group root absent"))?;
        let wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("delete source wire root absent"))?
            .graph(graph);
        let selected = |id: NodeId| {
            p.node_runs
                .iter()
                .flat_map(|run| &run.nodes)
                .any(|image| image.node.id == id)
        };
        let removed_group = |id: PresentationId| {
            groups
                .get(&id)
                .is_some_and(|group| group.members.iter().all(|node| selected(*node)))
        };
        let check_comment = |id: PresentationId| -> Result<(), ProjectCommandError> {
            let actual = self
                .current_members
                .comments(graph)
                .get(&id)
                .ok_or_else(|| invalid("delete source comment locator stale"))?;
            let row = p
                .comments
                .iter()
                .find(|row| row.id == id)
                .ok_or_else(|| invalid("delete source comment is not covered"))?;
            let expected = if reverse { &row.after } else { &row.before };
            if actual != expected {
                return Err(invalid("delete source comment layout differs"));
            }
            Ok(())
        };
        let check_group = |id: PresentationId| -> Result<(), ProjectCommandError> {
            let actual = groups.get(&id);
            let row = p
                .groups
                .iter()
                .find(|row| row.id == id)
                .ok_or_else(|| invalid("delete source group is not covered"))?;
            let expected = if reverse {
                row.after.as_ref()
            } else {
                Some(&row.before)
            };
            if actual != expected {
                return Err(invalid("delete source group layout differs"));
            }
            Ok(())
        };
        let check_pins = |id: PresentationId| -> Result<(), ProjectCommandError> {
            let actual = self.current_members.group_pins(graph).get(&id);
            let row = p
                .group_pins
                .iter()
                .find(|row| row.group == id)
                .ok_or_else(|| invalid("delete source group Pins are not covered"))?;
            let expected = if reverse {
                row.after.as_ref()
            } else {
                row.before.as_ref()
            };
            if actual != expected {
                return Err(invalid("delete source group Pin layout differs"));
            }
            Ok(())
        };
        // Even a current empty row omitted from incoming data would be cloned
        // by the inverse's final plan. Reject that omission without a DTO/set.
        self.current_members
            .empty_group_pins(graph)
            .try_visit_borrowed(|id, _| check_pins(*id))?;
        if reverse {
            // A valid current author cannot reference absent restored endpoints.
            // Check the actual index explicitly rather than assume an incoming
            // row list contains every current source that could join replan.
            for image in p.node_runs.iter().flat_map(|run| &run.nodes) {
                if members.get(&image.node.id).is_some()
                    || self
                        .current_members
                        .references
                        .node_refs((graph, image.node.id))
                        .is_some_and(|refs| !refs.is_empty())
                {
                    return Err(invalid(
                        "inverse source already references a restored endpoint",
                    ));
                }
            }
            // Current rows being replaced must match their paid after image.
            // Restored rows themselves are wholly represented by incoming DTOs.
            for row in &p.comments {
                check_comment(row.id)?;
            }
            for row in &p.groups {
                check_group(row.id)?;
                // The restored group's removal can also expose current child
                // rows to final replan. They must be represented by paid after
                // images, even for a zero-member source child.
                if row.before.members.iter().all(|node| selected(*node)) {
                    if let Some(children) = self
                        .current_members
                        .references
                        .group_children(graph, row.id)
                    {
                        children.try_visit_borrowed(|child, _| check_group(*child))?;
                    }
                    if self
                        .current_members
                        .group_pins(graph)
                        .get(&row.id)
                        .is_some()
                    {
                        check_pins(row.id)?;
                    }
                }
            }
            for row in &p.group_pins {
                check_pins(row.group)?;
            }
            for row in &p.events {
                if self.current_members.event(row.id) != Some(&row.after) {
                    return Err(invalid("inverse source event layout differs"));
                }
            }
            return Ok(());
        }
        visit_unique_request_targets(self.base.asset, &p.request, |id| {
            let actual = members
                .get(&id)
                .ok_or_else(|| invalid("delete source target absent"))?;
            let paid = p
                .node_runs
                .iter()
                .flat_map(|run| &run.nodes)
                .find(|image| image.node.id == id)
                .ok_or_else(|| invalid("delete source node is not covered"))?;
            if actual.node.as_ref() != &paid.node || actual.presentation != paid.presentation {
                return Err(invalid("delete source node layout differs"));
            }
            for pin in &actual.node.pins {
                for table in [&wires.incoming, &wires.outgoing] {
                    if let Some(adjacency) = table.get(&(id, *pin)) {
                        adjacency.edges.try_visit_borrowed(|key, _| {
                            let actual = wires
                                .edges
                                .get(key)
                                .ok_or_else(|| invalid("delete source edge locator stale"))?;
                            if !p
                                .wires
                                .runs
                                .iter()
                                .flat_map(|run| &run.edges)
                                .any(|edge| edge == &actual.edge)
                            {
                                return Err(invalid("delete source edge is not covered"));
                            }
                            if let Some(route) = wires.edge_route.get(key) {
                                let actual = wires
                                    .routes
                                    .get(route)
                                    .ok_or_else(|| invalid("delete source route locator stale"))?;
                                if !p.wires.routes.iter().any(|route| route == actual) {
                                    return Err(invalid("delete source route is not covered"));
                                }
                            }
                            Ok(())
                        })?;
                    }
                }
            }
            if let Some(refs) = self.current_members.references.node_refs((graph, id)) {
                refs.try_visit_borrowed(|reference, _| {
                    match reference {
                        AttachmentRef::Comment(id) => check_comment(*id)?,
                        AttachmentRef::Group(id) => {
                            check_group(*id)?;
                            if removed_group(*id) {
                                if let Some(children) =
                                    self.current_members.references.group_children(graph, *id)
                                {
                                    children.try_visit_borrowed(|child, _| check_group(*child))?;
                                }
                                if self.current_members.group_pins(graph).get(id).is_some() {
                                    check_pins(*id)?;
                                }
                            }
                        }
                        AttachmentRef::GroupPin(id, _) => check_pins(*id)?,
                        AttachmentRef::EventEntry(id) => {
                            let actual = self
                                .current_members
                                .event(*id)
                                .ok_or_else(|| invalid("delete source event locator stale"))?;
                            if !p
                                .events
                                .iter()
                                .any(|row| row.id == *id && &row.before == actual)
                            {
                                return Err(invalid("delete source event is not covered"));
                            }
                        }
                        AttachmentRef::Handler(id) => {
                            let actual = self
                                .current_members
                                .handler(*id)
                                .ok_or_else(|| invalid("delete source handler locator stale"))?;
                            if !p
                                .handler_runs
                                .iter()
                                .flat_map(|run| &run.handlers)
                                .any(|handler| handler == actual)
                            {
                                return Err(invalid("delete source handler is not covered"));
                            }
                        }
                    }
                    Ok(())
                })?;
            }
            Ok(())
        })
    }

}
