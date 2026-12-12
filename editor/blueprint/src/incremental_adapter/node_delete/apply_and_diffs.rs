//! Working 节点删除应用、附件校验、字节统计与语义 Diff 生成实现。

use super::*;

fn record_json<T: Serialize>(value: &T) -> Result<String, ProjectCommandError> {
    serde_json::to_string(value).map_err(|e| invalid(e.to_string()))
}

fn order_anchor<K: Copy + Ord + Serialize, V: Clone>(
    members: &ordered_members::OrderedMembers<K, V>,
    id: &K,
) -> Result<Option<String>, ProjectCommandError> {
    #[derive(Serialize)]
    struct Anchor<K> {
        previous: Option<K>,
        next: Option<K>,
    }
    // Keep the same JSON object ordering as the existing semantic records.
    members
        .live_neighbors(id)
        .map(|(previous, next)| json(&Anchor { previous, next }).map(|value| value.to_string()))
        .transpose()
}

impl Working {
    pub(in super::super) fn apply_node_delete(
        &self,
        delta: &LocalNodeDelete,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        delta.validate(self.base.asset)?;
        if !self.indexed_definition() {
            return Err(invalid("local delete requires owning standalone Program"));
        }
        let target = delta.target()?;
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.base.document.definition().id {
            return Err(invalid("delete Definition differs"));
        }
        let p = &delta.node_delete;
        self.validate_delete_source_coverage(delta, reverse)?;
        if !reverse && !exact_json_eq(&self.plan_node_delete(&p.request)?, delta) {
            return Err(invalid("delete actual original closure differs"));
        }
        let removed_nodes = p.node_runs.iter().map(|r| r.nodes.len()).sum::<usize>();
        let removed_pins = p
            .node_runs
            .iter()
            .flat_map(|r| &r.nodes)
            .map(|n| n.node.pins.len())
            .sum::<usize>();
        let removed_handlers = p
            .handler_runs
            .iter()
            .map(|r| r.handlers.len())
            .sum::<usize>();
        let removed_group_pins = p
            .group_pins
            .iter()
            .map(|r| r.before.as_ref().map_or(0, Vec::len) - r.after.as_ref().map_or(0, Vec::len))
            .sum::<usize>();
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete current graph absent"))?;
        if members.len() != p.before_graph_nodes - if reverse { removed_nodes } else { 0 }
            || self.indexes().live_pin_count()
                != p.before_definition_pins - if reverse { removed_pins } else { 0 }
            || self.current_members.handlers_len()
                != p.before_handlers - if reverse { removed_handlers } else { 0 }
            || self.current_members.group_pin_count(graph)
                != p.before_group_pin_entries - if reverse { removed_group_pins } else { 0 }
        {
            return Err(invalid("delete current counts differ"));
        }
        let mut next = self.clone();
        let mut work = CollectionEditStats::default();
        macro_rules! add_work {
            ($w:expr) => {
                work = work
                    .checked_add($w)
                    .map_err(|_| invalid("delete COW work overflow"))?;
            };
        }
        let mut members = members.clone();
        let mut indexes = self.indexes().clone();
        // The original inverse inserts all endpoints before any restored relation.
        if reverse {
            for run in &p.node_runs {
                let mut left = run.left;
                for image in &run.nodes {
                    let expected = NodeImage {
                        node: Arc::new(image.node.clone()),
                        presentation: image.presentation.clone(),
                    };
                    let (root, w) = members
                        .insert_between(
                            image.node.id,
                            Arc::new(expected),
                            left,
                            run.right,
                            MemberBudget::UNRESTRICTED,
                        )
                        .map_err(|_| {
                            invalid("delete inverse live/retired value or stable anchors differ")
                        })?;
                    members = root;
                    add_work!(w);
                    self.check_node_raw_domain(&image.node)?;
                    indexes =
                        indexes.replaced((graph, image.node.id), None, Some(&image.node), true)?;
                    add_work!(indexes.edit_work());
                    indexes.update_presentation(graph, false, image.presentation.is_some())?;
                    add_work!(indexes.edit_work());
                    left = Some(image.node.id);
                }
            }
        }
        let old_wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("delete wire root absent"))?;
        let mut wires = old_wires.graph(graph).clone();
        wires.edit_stats = Default::default();
        let removed_edges = p.wires.runs.iter().map(|r| r.edges.len()).sum::<usize>();
        if wires.edges.len() != p.wires.before_edge_count - if reverse { removed_edges } else { 0 }
            || wires.routes.len()
                != p.wires.before_route_count - if reverse { p.wires.routes.len() } else { 0 }
        {
            return Err(invalid("delete current wire counts differ"));
        }
        if !reverse {
            wire_kernel::remove(&mut wires, &p.wires.runs, &p.wires.routes)?;
        }
        let edge_refs: Vec<_> = p.wires.runs.iter().flat_map(|r| r.edges.iter()).collect();
        indexes = indexes.wire_references(graph, &edge_refs, None, &p.wires.routes, reverse)?;
        add_work!(indexes.edit_work());
        indexes = indexes.group_pin_references(
            graph,
            p.group_pins.iter().map(|r| {
                if reverse {
                    (r.after.as_deref(), r.before.as_deref())
                } else {
                    (r.before.as_deref(), r.after.as_deref())
                }
            }),
        )?;
        add_work!(indexes.edit_work());
        let mut current = self.current_members.clone();
        let mut groups = self
            .groups
            .get(&graph)
            .ok_or_else(|| invalid("delete group root absent"))?
            .clone();
        for row in &p.groups {
            let (before, after) = if reverse {
                (row.after.as_ref(), Some(&row.before))
            } else {
                (Some(&row.before), row.after.as_ref())
            };
            if !exact_json_eq(&groups.get(&row.id), &before) {
                return Err(invalid("delete exact current group differs"));
            }
            if before.is_none()
                && (current.comments(graph).get(&row.id).is_some()
                    || wires.routes.get(&row.id).is_some())
            {
                return Err(invalid("restored group presentation identity collides"));
            }
            let (root, w) = match after {
                Some(value) => groups.inserted(row.id, value.clone()),
                None => groups.removed(&row.id),
            };
            groups = root;
            add_work!(w);
            let (root, w) = current.replace_group_metadata(graph, row.id, before, after)?;
            current = root;
            add_work!(w);
            indexes = indexes.attachment_references(
                graph,
                before.into_iter().flat_map(|g| g.members.iter().copied()),
                after.into_iter().flat_map(|g| g.members.iter().copied()),
            )?;
            add_work!(indexes.edit_work());
            let old = before.map_or(Ok(0), |g| {
                node_budget::native(g, true).and_then(|n| node_budget::sum(&[n, 512]))
            })?;
            let new = after.map_or(Ok(0), |g| {
                node_budget::native(g, true).and_then(|n| node_budget::sum(&[n, 512]))
            })?;
            next.aux_native = next
                .aux_native
                .checked_sub(old)
                .and_then(|n| n.checked_add(new))
                .ok_or_else(|| invalid("delete current group native overflow"))?;
        }
        let (group_tables, w) = self.groups.inserted(graph, groups);
        next.groups = group_tables;
        add_work!(w);
        for row in &p.comments {
            let (before, after) = if reverse {
                (&row.after, &row.before)
            } else {
                (&row.before, &row.after)
            };
            let (root, w) = current.replace_comment(graph, row.id, before, after)?;
            current = root;
            add_work!(w);
            indexes = indexes.attachment_references(
                graph,
                before.members.iter().copied(),
                after.members.iter().copied(),
            )?;
            add_work!(indexes.edit_work());
        }
        for row in &p.group_pins {
            let (before, after) = if reverse {
                (row.after.as_deref(), row.before.as_deref())
            } else {
                (row.before.as_deref(), row.after.as_deref())
            };
            let (root, w) =
                current.replace_group_pins_exact(graph, row.group, before, after, reverse)?;
            current = root;
            add_work!(w);
        }
        for row in &p.events {
            let (before, after) = if reverse {
                (&row.after, &row.before)
            } else {
                (&row.before, &row.after)
            };
            let (root, w) = current.replace_event(graph, row.id, before, after)?;
            current = root;
            add_work!(w);
            indexes = indexes.attachment_references(graph, before.entry, after.entry)?;
            add_work!(indexes.edit_work());
        }
        for run in &p.handler_runs {
            let mut left = run.left;
            for handler in &run.handlers {
                let (root, w) = if reverse {
                    current.restore_handler(handler.id, handler, left, run.right)
                } else {
                    current.retire_handler(handler.id, handler)
                }?;
                current = root;
                add_work!(w);
                indexes = indexes.attachment_references(
                    graph,
                    (!reverse).then_some(handler.entry),
                    reverse.then_some(handler.entry),
                )?;
                add_work!(indexes.edit_work());
                left = Some(handler.id);
            }
        }
        next.current_members = current;
        // All outgoing/incoming and auxiliary references were removed first.
        if !reverse {
            for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
                let expected = NodeImage {
                    node: Arc::new(image.node.clone()),
                    presentation: image.presentation.clone(),
                };
                if indexes.reference_count((graph, image.node.id)) != 0 {
                    return Err(invalid("delete still has live references"));
                }
                let (root, w) = members
                    .retire_exact(&image.node.id, &expected, MemberBudget::UNRESTRICTED)
                    .map_err(|_| invalid("delete current exact node differs"))?;
                members = root;
                add_work!(w);
                indexes =
                    indexes.replaced((graph, image.node.id), Some(&image.node), None, false)?;
                add_work!(indexes.edit_work());
                indexes.update_presentation(graph, image.presentation.is_some(), false)?;
                add_work!(indexes.edit_work());
            }
        }
        let (tables, w) = self.node_tables.inserted(graph, members);
        next.node_tables = tables;
        add_work!(w);
        next.node_indexes = Some(indexes);
        for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
            let key = (graph, image.node.id);
            let original = next.node_tables.get(&graph).and_then(|m| m.get(&key.1));
            let (dirty, w) = if original == next.base_image(key) {
                next.changed_nodes.removed(&key)
            } else {
                next.changed_nodes.inserted(key, ())
            };
            next.changed_nodes = dirty;
            add_work!(w);
            next.text_bytes = if reverse {
                next.text_bytes.checked_add(node_text(&image.node))
            } else {
                next.text_bytes.checked_sub(node_text(&image.node))
            }
            .filter(|n| *n <= DefinitionLimits::default().text_bytes)
            .ok_or_else(|| invalid("delete text budget"))?;
        }
        if reverse {
            for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
                let lookup = next.delete_lookup(graph, &image.node, p)?;
                lookup
                    .validate_node_signature(graph, &image.node)
                    .map_err(|e| invalid(e.to_string()))?;
                let projection = node_projection_metrics::measure_body_with_row_lookup(
                    delta.asset,
                    next.schema_source(),
                    graph,
                    &image.node,
                    &next.base.registry,
                    next.indexes()
                        .node_compact_bytes((graph, image.node.id))
                        .ok_or_else(|| invalid("delete restored record metric absent"))?
                        as u64,
                    next.base
                        .environment
                        .as_ref()
                        .ok_or_else(|| invalid("delete restore environment absent"))?
                        .row_schema(),
                    lookup.row_lookup(&image.node.property)?,
                    |_| Ok(()),
                )?;
                let mut indexes = next.indexes().clone();
                indexes.set_projection((graph, image.node.id), projection)?;
                add_work!(indexes.edit_work());
                next.node_indexes = Some(indexes);
            }
            wire_kernel::restore_edges(&mut wires, &p.wires.runs)?;
            for run in &p.wires.runs {
                for edge in &run.edges {
                    let from = next
                        .node_tables
                        .get(&graph)
                        .and_then(|m| m.get(&edge.from_node))
                        .ok_or_else(|| invalid("delete restored wire source missing"))?;
                    let to = next
                        .node_tables
                        .get(&graph)
                        .and_then(|m| m.get(&edge.to_node))
                        .ok_or_else(|| invalid("delete restored wire target missing"))?;
                    let source = from
                        .node
                        .pin_index(edge.from_pin)
                        .and_then(|i| from.node.pin(i))
                        .ok_or_else(|| invalid("delete restored source Pin missing"))?;
                    let destination = to
                        .node
                        .pin_index(edge.to_pin)
                        .and_then(|i| to.node.pin(i))
                        .ok_or_else(|| invalid("delete restored target Pin missing"))?;
                    let ty = crate::wire_rules::validate_connection_shape(
                        from.node.id,
                        to.node.id,
                        source,
                        destination,
                    )
                    .map_err(|e| invalid(format!("delete restored wire shape {e:?}")))?;
                    if !next
                        .schema_source()
                        .pin_types_compatible(destination.data_type, ty)
                    {
                        return Err(invalid("delete restored wire provenance differs"));
                    }
                }
            }
            for route in &p.wires.routes {
                if next
                    .current_members
                    .comments(graph)
                    .get(&route.id)
                    .is_some()
                    || next
                        .groups
                        .get(&graph)
                        .ok_or_else(|| invalid("delete group root absent"))?
                        .get(&route.id)
                        .is_some()
                {
                    return Err(invalid("delete restored route identity collides"));
                }
                wires.insert_route(route)?;
            }
        }
        if wires.route_points > DefinitionLimits::default().connections.saturating_mul(4)
            || next
                .current_members
                .fixed_presentation_text(graph)
                .checked_add(wires.presentation_text_bytes as u64)
                .is_none_or(|n| n > DefinitionLimits::default().text_bytes as u64)
        {
            return Err(invalid("delete restored presentation budget"));
        }
        let (roots, w) = old_wires.replacing(graph, wires.clone())?;
        next.wires = Some(roots);
        add_work!(w);
        add_work!(wires.edit_stats);
        let bytes = self.node_delete_bytes(delta, reverse)?;
        next.encoded_upper_bound = (self.encoded_upper_bound as i128)
            .checked_add(if reverse { -bytes } else { bytes })
            .filter(|n| *n >= 0 && *n <= MAX_BODY_BYTES as i128)
            .ok_or_else(|| invalid("delete canonical byte budget"))?
            as usize;
        next.collection_edit_stats = work;
        next.refresh_retained_native()?;
        next.validate_delete_attachments(delta)?;
        if reverse && !exact_json_eq(&next.plan_node_delete(&p.request)?, delta) {
            return Err(invalid(
                "delete inverse does not recover the original complete closure",
            ));
        }
        Ok(next)
    }

    /// Replanning cannot validate data that the next deletion would erase.
    /// Validate the affected output rows and their actual parent/peer closure
    /// against the same pure author rules used by the full canonical reader.
    pub(super) fn validate_delete_attachments(
        &self,
        delta: &LocalNodeDelete,
    ) -> Result<(), ProjectCommandError> {
        use blueprint_definition::GraphPresentation;
        let GraphTarget::Definition { graph, .. } = delta.target()?;
        let p = &delta.node_delete;
        for handler in p.handler_runs.iter().flat_map(|run| &run.handlers) {
            self.visit_event_parameter_consumers(graph, handler.event, |_, id| {
                let image = self
                    .node_tables
                    .get(&graph)
                    .and_then(|members| members.get(&id))
                    .ok_or_else(|| invalid("delete output parameter consumer locator stale"))?;
                self.current_node_signature_lookup(graph, &image.node)?
                    .validate_node_signature(graph, &image.node)
                    .map_err(|error| invalid(error.to_string()))
            })?;
        }
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete output node root missing"))?;
        let groups = self
            .groups
            .get(&graph)
            .ok_or_else(|| invalid("delete output group root missing"))?;
        let limits = DefinitionLimits::default();
        if groups.len() > limits.nodes
            || self.current_members.group_pin_count(graph) > limits.connections
        {
            return Err(invalid("delete output attachment count budget"));
        }
        let mut affected = BTreeSet::new();
        for row in &p.comments {
            let value = self
                .current_members
                .comments(graph)
                .get(&row.id)
                .ok_or_else(|| invalid("delete output comment missing"))?;
            if !GraphPresentation::validate_comment_row(row.id, value, limits, |id| {
                members.get(&id).is_some()
            }) {
                return Err(invalid("delete output comment is not legal author data"));
            }
        }
        for row in &p.groups {
            if groups.get(&row.id).is_some() {
                affected.insert(row.id);
            }
        }
        for row in &p.group_pins {
            if let Some(pins) = self.current_members.group_pins(graph).get(&row.group) {
                if !GraphPresentation::validate_group_pin_row(
                    pins,
                    groups.get(&row.group),
                    limits.connections,
                    |node, pin| {
                        self.indexes()
                            .live_pin_position((graph, node), pin)
                            .is_some_and(|index| {
                                members
                                    .get(&node)
                                    .is_some_and(|image| image.node.pins.get(index) == Some(&pin))
                            })
                    },
                ) {
                    return Err(invalid(
                        "delete output group Pin member/identity/uniqueness differs",
                    ));
                }
                affected.insert(row.group);
            }
        }
        for id in &affected {
            let group = groups
                .get(id)
                .ok_or_else(|| invalid("delete output group absent"))?;
            if !GraphPresentation::validate_group_row(
                *id,
                group,
                limits,
                |id| members.get(&id).is_some(),
                |id| groups.get(&id),
            ) {
                return Err(invalid(
                    "delete output group parent/member chain is invalid",
                ));
            }
        }
        for id in affected {
            let group = groups
                .get(&id)
                .ok_or_else(|| invalid("delete output group absent"))?;
            for node in &group.members {
                if let Some(refs) = self.current_members.references.node_refs((graph, *node)) {
                    refs.try_visit_borrowed(|reference, _| {
                        if let AttachmentRef::Group(peer) = reference {
                            let other = groups
                                .get(peer)
                                .ok_or_else(|| invalid("delete output group peer locator stale"))?;
                            if !GraphPresentation::groups_overlap_compatible(
                                id,
                                group,
                                *peer,
                                other,
                                groups.len().saturating_add(1),
                                |id| groups.get(&id),
                            ) {
                                return Err(invalid(
                                    "delete output groups overlap without ancestry",
                                ));
                            }
                        }
                        Ok(())
                    })?;
                }
            }
        }
        for row in &p.events {
            let event = self
                .current_members
                .event(row.id)
                .ok_or_else(|| invalid("delete output event absent"))?;
            if let Some(entry) = event.entry {
                if self.current_members.main_event_graph() != Some(graph)
                    || !members
                        .get(&entry)
                        .is_some_and(|image| image.node.template.is_event_entry())
                {
                    return Err(invalid(
                        "delete output event entry identity/template differs",
                    ));
                }
            }
        }
        for handler in p.handler_runs.iter().flat_map(|run| &run.handlers) {
            if let Some(current) = self.current_members.handler(handler.id) {
                let event = self
                    .current_members
                    .event(current.event)
                    .ok_or_else(|| invalid("delete output handler event absent"))?;
                if current.graph != graph
                    || current.host_event.trim().is_empty()
                    || !members
                        .get(&current.entry)
                        .is_some_and(|image| image.node.template.is_event_entry())
                    || event.entry.is_some_and(|entry| entry != current.entry)
                    || event
                        .host_event
                        .as_ref()
                        .is_some_and(|host| *host != current.host_event)
                    || (current.host_event == "behavior.custom" && current.target.is_some())
                    || current.target.is_some_and(|id| {
                        self.signature_metrics.as_ref().is_none_or(|cache| {
                            blueprint_definition::SignatureLookup::binding(cache.as_ref(), id)
                                .is_none_or(|binding| binding.kind != BindingKind::LocalTarget)
                        })
                    })
                {
                    return Err(invalid("delete output handler provenance/entry differs"));
                }
                if let Document::Program(document) = &self.base.document {
                    behavior::validate_handler_host(
                        event,
                        current,
                        &document.attachment.slot,
                        &crate::StandaloneBehaviorHost,
                    )?;
                }
            }
        }
        Ok(())
    }

    pub(in super::super) fn prepare_node_delete_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !self.indexed_definition() {
            return Ok(None);
        }
        if asset != self.base.asset
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return Err(invalid("delete source/revision differs"));
        }
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("delete author revision exhausted"))?;
        let delta = self.plan_node_delete(request)?;
        let next = self.apply_node_delete(&delta, false)?;
        let (diff, reverse_diff) = self.node_delete_diffs(&delta, &next, revision)?;
        if node_budget::sum(&[
            node_budget::compact_count(&diff)?,
            node_budget::compact_count(&reverse_diff)?,
        ])? > MAX_MOVE_DIFF_BYTES as u64
        {
            return Err(invalid("delete paired Diff budget"));
        }
        capture_definition_candidate(candidate, next);
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }

    pub(super) fn node_delete_bytes(
        &self,
        delta: &LocalNodeDelete,
        reverse: bool,
    ) -> Result<i128, ProjectCommandError> {
        let p = &delta.node_delete;
        let GraphTarget::Definition { graph, .. } = delta.target()?;
        let mut bytes = 0i128;
        let mut count = p.before_graph_nodes;
        let removed_presentations = p
            .node_runs
            .iter()
            .flat_map(|r| &r.nodes)
            .filter(|n| n.presentation.is_some())
            .count();
        let mut presentations = self
            .indexes()
            .presentation_count(graph)
            .ok_or_else(|| invalid("delete presentation count absent"))?
            .checked_add(if reverse { removed_presentations } else { 0 })
            .ok_or_else(|| invalid("delete presentation count overflow"))?;
        for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
            bytes -= pretty_record_contribution(&image.node, 16) as i128
                + if count == 1 { 32 } else { 18 };
            count -= 1;
            if let Some(pres) = &image.presentation {
                bytes -= pretty_record_contribution(pres, 18) as i128
                    + i128::from(node_budget::compact_count(&image.node.id)?)
                    + if presentations == 1 { 38 } else { 22 };
                presentations -= 1;
            }
        }
        for row in &p.comments {
            bytes += pretty_record_contribution(&row.after, 18) as i128
                - pretty_record_contribution(&row.before, 18) as i128;
        }
        let mut groups = self
            .groups
            .get(&graph)
            .ok_or_else(|| invalid("delete group root absent"))?
            .len()
            + if reverse {
                p.groups.iter().filter(|r| r.after.is_none()).count()
            } else {
                0
            };
        for row in &p.groups {
            bytes += delete_map_bytes(row.id, Some(&row.before), row.after.as_ref(), groups)?;
            if row.after.is_none() {
                groups -= 1;
            }
        }
        let mut pins = self.current_members.group_pins(graph).len()
            + if reverse {
                p.group_pins.iter().filter(|r| r.after.is_none()).count()
            } else {
                0
            };
        for row in &p.group_pins {
            bytes += delete_map_bytes(row.group, row.before.as_ref(), row.after.as_ref(), pins)?;
            if row.after.is_none() {
                pins -= 1;
            }
        }
        for row in &p.events {
            bytes += pretty_record_contribution(&row.after, 10) as i128
                - pretty_record_contribution(&row.before, 10) as i128;
        }
        let mut handlers = p.before_handlers;
        for handler in p.handler_runs.iter().flat_map(|r| &r.handlers) {
            bytes -= pretty_record_contribution(handler, 10) as i128
                + if handlers == 1 { 20 } else { 12 };
            handlers -= 1;
        }
        bytes += wire_kernel::removal_byte_change(
            p.wires.before_edge_count,
            p.wires.before_route_count,
            &p.wires.runs,
            &p.wires.routes,
        )?;
        Ok(bytes)
    }

    pub(super) fn node_delete_diffs(
        &self,
        delta: &LocalNodeDelete,
        next: &Working,
        revision: u64,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let target = delta.target()?;
        let GraphTarget::Definition { definition, graph } = target;
        let p = &delta.node_delete;
        let mut before = cell_semantics::SemanticSnapshot::new(name("cell.blueprint"), revision);
        for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
            let lookup = self.delete_lookup(graph, &image.node, p)?;
            let family = self.node_family_with_lookup(
                graph,
                &NodeImage {
                    node: Arc::new(image.node.clone()),
                    presentation: image.presentation.clone(),
                },
                revision,
                &lookup,
            )?;
            for mut row in family.nodes {
                // Wire relations have their one shared kernel below; added Pin rows
                // must not contain the same relation a second time on inverse.
                row.relations
                    .retain(|r| r.kind.as_str() != "blueprint.connected_to");
                before.nodes.push(row);
            }
        }
        for handler in p.handler_runs.iter().flat_map(|r| &r.handlers) {
            before.nodes.push(behavior::handler_snapshot_node(
                delta.asset.into_raw(),
                definition,
                handler,
            )?);
        }
        before.canonicalize();
        let after = cell_semantics::SemanticSnapshot::new(name("cell.blueprint"), revision + 1);
        let mut forward = cell_semantics::diff_complete_snapshots(&before, &after)
            .map_err(|e| invalid(e.to_string()))?;
        let mut backward = cell_semantics::diff_complete_snapshots(&after, &before)
            .map_err(|e| invalid(e.to_string()))?;
        let mut record =
            |reference: SemanticRef, field: &str, a: Option<String>, b: Option<String>| {
                if a == b {
                    return;
                }
                forward.changes.push(SemanticChange::PropertyChanged {
                    target: reference.clone(),
                    property: name(field),
                    before: a.clone().map(SemanticValue::Text),
                    after: b.clone().map(SemanticValue::Text),
                });
                backward.changes.push(SemanticChange::PropertyChanged {
                    target: reference,
                    property: name(field),
                    before: b.map(SemanticValue::Text),
                    after: a.map(SemanticValue::Text),
                });
            };
        let mut node_anchors = BTreeSet::new();
        for run in &p.node_runs {
            node_anchors.extend(run.left);
            node_anchors.extend(run.right);
            for image in &run.nodes {
                node_anchors.insert(image.node.id);
                let reference = node_semantic_ref(delta.asset.into_raw(), target, image.node.id);
                record(
                    reference.clone(),
                    "behavior.node_record",
                    Some(record_json(&image.node)?),
                    None,
                );
                record(
                    reference,
                    "behavior.node_presentation",
                    Some(record_json(&image.presentation)?),
                    None,
                );
            }
        }
        let nm = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete Diff node root absent"))?;
        let na = next
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("delete Diff node root absent"))?;
        for id in node_anchors {
            record(
                node_semantic_ref(delta.asset.into_raw(), target, id),
                "behavior.node_order_anchor",
                order_anchor(nm, &id)?,
                order_anchor(na, &id)?,
            );
        }
        for row in &p.comments {
            record(
                crate::graph_address::comment_record_semantic_ref(
                    delta.asset.into_raw(),
                    target,
                    row.id,
                ),
                "behavior.comment_record",
                Some(record_json(&row.before)?),
                Some(record_json(&row.after)?),
            );
        }
        for row in &p.groups {
            record(
                crate::graph_address::group_record_semantic_ref(
                    delta.asset.into_raw(),
                    target,
                    row.id,
                ),
                "behavior.group_record",
                Some(record_json(&row.before)?),
                row.after.as_ref().map(record_json).transpose()?,
            );
        }
        for row in &p.group_pins {
            record(
                crate::graph_address::group_pins_record_semantic_ref(
                    delta.asset.into_raw(),
                    target,
                    row.group,
                ),
                "behavior.group_pins_record",
                row.before.as_ref().map(record_json).transpose()?,
                row.after.as_ref().map(record_json).transpose()?,
            );
        }
        for row in &p.events {
            let reference =
                behavior::member_ref(delta.asset.into_raw(), definition, "events", row.id);
            let before = Some(record_json(&row.before)?);
            let after = Some(record_json(&row.after)?);
            record(
                reference.clone(),
                "behavior.declaration",
                before.clone(),
                after.clone(),
            );
            record(reference, "behavior.event_record", before, after);
        }
        let mut handler_anchors = BTreeSet::new();
        for run in &p.handler_runs {
            handler_anchors.extend(run.left);
            handler_anchors.extend(run.right);
            for handler in &run.handlers {
                handler_anchors.insert(handler.id);
                record(
                    behavior::member_ref(
                        delta.asset.into_raw(),
                        definition,
                        "handlers",
                        handler.id,
                    ),
                    "behavior.handler_record",
                    Some(record_json(handler)?),
                    None,
                );
            }
        }
        let hm = self.current_members.handler_members();
        let ha = next.current_members.handler_members();
        for id in handler_anchors {
            record(
                behavior::member_ref(delta.asset.into_raw(), definition, "handlers", id),
                "behavior.handler_order_anchor",
                order_anchor(hm, &id)?,
                order_anchor(ha, &id)?,
            );
        }
        drop(record);
        let keys = wire_kernel::affected_keys(&p.wires.runs);
        let bw = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("delete Diff wire root absent"))?
            .graph(graph);
        let aw = next
            .wires
            .as_ref()
            .ok_or_else(|| invalid("delete Diff wire root absent"))?
            .graph(graph);
        forward.changes.extend(
            wire_kernel::records_diff(delta.asset, target, &keys, &p.wires.routes, bw, aw, false)?
                .changes,
        );
        backward.changes.extend(
            wire_kernel::records_diff(delta.asset, target, &keys, &p.wires.routes, bw, aw, true)?
                .changes,
        );
        for (out, a, b) in [
            (&mut forward, p.before_graph_nodes, na.len()),
            (&mut backward, na.len(), p.before_graph_nodes),
        ] {
            out.changes.push(SemanticChange::PropertyChanged {
                target: delta.graph.clone(),
                property: name("blueprint.node_count"),
                before: Some(SemanticValue::Integer(a as i64)),
                after: Some(SemanticValue::Integer(b as i64)),
            });
        }
        // Remove relations before their endpoint rows; inverse creates rows first.
        forward
            .changes
            .sort_by_key(|c| !matches!(c, SemanticChange::RelationRemoved { .. }));
        Ok((forward, backward))
    }
}
