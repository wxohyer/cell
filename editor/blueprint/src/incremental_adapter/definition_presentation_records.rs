//! Ordered graph members are separate from keyed presentation records. A
//! compound edit validates touched relationships after every row is installed.
use super::*;
use definition_declarations::{DeclEdit, DeclKey as K, DeclValue as V};

fn map_delta<T: Serialize>(
    id: PresentationId,
    before: Option<&T>,
    after: Option<&T>,
    count: usize,
) -> i128 {
    let value = |row: &T| pretty_record_contribution(row, 18) as i128;
    let k = json_len(&id) as i128;
    match (before, after) {
        (Some(a), Some(b)) => value(b) - value(a),
        (None, Some(b)) => value(b) + k + if count == 0 { 38 } else { 22 },
        (Some(a), None) => -(value(a) + k + if count == 1 { 38 } else { 22 }),
        _ => 0,
    }
}
impl Working {
    pub(super) fn install_presentation_record(
        &mut self,
        g: GraphId,
        id: PresentationId,
        e: &DeclEdit,
        before: Option<&V>,
        after: Option<&V>,
    ) -> Result<i128, ProjectCommandError> {
        if !self
            .headers
            .as_ref()
            .is_some_and(|h| h.graphs.get(&g).is_some())
            || e.previous.is_some()
            || e.next.is_some()
        {
            return Err(invalid(
                "presentation requires current graph and unordered key",
            ));
        }
        macro_rules! sides {
            ($variant:ident) => {
                (
                    before
                        .map(|v| {
                            if let V::$variant(row) = v {
                                Ok(row)
                            } else {
                                Err(invalid("presentation record kind differs"))
                            }
                        })
                        .transpose()?,
                    after
                        .map(|v| {
                            if let V::$variant(row) = v {
                                Ok(row)
                            } else {
                                Err(invalid("presentation record kind differs"))
                            }
                        })
                        .transpose()?,
                )
            };
        }
        match e.key {
            K::Comment(..) => {
                let (a, b) = sides!(Comment);
                let delta = map_delta(id, a, b, self.current_members.comments(g).len());
                self.node_indexes = Some(self.indexes().attachment_references(
                    g,
                    a.into_iter().flat_map(|x| x.members.iter().copied()),
                    b.into_iter().flat_map(|x| x.members.iter().copied()),
                )?);
                self.current_members = self.current_members.edit_comment(g, id, a, b)?.0;
                Ok(delta)
            }
            K::Group(..) => {
                let (a, b) = sides!(Group);
                let groups = self.graph_groups(g);
                let delta = map_delta(id, a, b, groups.len());
                let next = if let Some(row) = b {
                    groups.inserted(id, row.clone()).0
                } else {
                    groups.removed(&id).0
                };
                let native = |v: Option<&CollapsedGroup>| -> Result<u64, ProjectCommandError> {
                    v.map(|r| node_budget::sum(&[node_budget::native(r, true)?, 512]))
                        .transpose()
                        .map(Option::unwrap_or_default)
                };
                self.aux_native = self
                    .aux_native
                    .checked_sub(native(a)?)
                    .and_then(|n| n.checked_add(native(b).ok()?))
                    .ok_or_else(|| invalid("group native bound overflow"))?;
                self.node_indexes = Some(self.indexes().attachment_references(
                    g,
                    a.into_iter().flat_map(|x| x.members.iter().copied()),
                    b.into_iter().flat_map(|x| x.members.iter().copied()),
                )?);
                self.current_members = self.current_members.replace_group_metadata(g, id, a, b)?.0;
                self.groups = self.groups.inserted(g, next).0;
                Ok(delta)
            }
            K::GroupPins(..) => {
                let (a, b) = sides!(GroupPins);
                let delta = map_delta(id, a, b, self.current_members.group_pins(g).len());
                let (a, b) = (a.map(Vec::as_slice), b.map(Vec::as_slice));
                self.node_indexes = Some(self.indexes().group_pin_references(g, [(a, b)])?);
                self.current_members = self
                    .current_members
                    .replace_group_pins_exact(g, id, a, b, true)?
                    .0;
                Ok(delta)
            }
            K::Route(..) => {
                let (a, b) = sides!(Route);
                let root = self.wires.as_ref().expect("indexed wires");
                let mut graph = root.graph(g).clone();
                let delta = map_delta(id, a, b, graph.routes.len());
                if let Some(v) = a {
                    graph.remove_route(v)?;
                }
                if let Some(v) = b {
                    graph.insert_route(v)?;
                }
                self.node_indexes = Some(
                    self.indexes().attachment_references(
                        g,
                        a.into_iter()
                            .flat_map(|v| [v.connection.from_node, v.connection.to_node]),
                        b.into_iter()
                            .flat_map(|v| [v.connection.from_node, v.connection.to_node]),
                    )?,
                );
                self.wires = Some(root.replacing(g, graph)?.0);
                Ok(delta)
            }
            _ => Err(invalid("expected presentation record")),
        }
    }
    pub(super) fn validate_presentation_edit(&self, key: K) -> Result<(), ProjectCommandError> {
        let (g, id) = match key {
            K::Comment(g, id) | K::Group(g, id) | K::GroupPins(g, id) | K::Route(g, id) => (g, id),
            _ => return Ok(()),
        };
        let limits = DefinitionLimits::default();
        let nodes = self
            .node_tables
            .get(&g)
            .ok_or_else(|| invalid("presentation graph absent"))?;
        let groups = self.graph_groups(g);
        let present = &self.current_members;
        let wires = self.wires.as_ref().expect("indexed wires").graph(g);
        if groups.len() > limits.nodes
            || present.comments(g).len() > limits.nodes
            || present.group_pin_count(g) > limits.ports
            || present
                .fixed_presentation_text(g)
                .checked_add(wires.presentation_text_bytes as u64)
                .is_none_or(|n| n > limits.text_bytes as u64)
            || wires.routes.len() > limits.connections
            || wires.route_points > limits.connections.saturating_mul(4)
        {
            return Err(invalid("presentation aggregate exceeds limits"));
        }
        let member = |n| nodes.get(&n).is_some();
        if let K::Comment(..) = key
            && present
                .comments(g)
                .get(&id)
                .is_some_and(|c| !GraphPresentation::validate_comment_row(id, c, limits, member))
        {
            return Err(invalid("invalid current presentation comment"));
        }
        let validate = |id, group: &CollapsedGroup| -> Result<(), ProjectCommandError> {
            if !GraphPresentation::validate_group_row(id, group, limits, member, |i| groups.get(&i))
            {
                return Err(invalid("invalid current group geometry or ancestry"));
            }
            for n in &group.members {
                if let Some(refs) = present.references.node_refs((g, *n)) {
                    refs.try_visit_borrowed(|r, _| -> Result<(), ProjectCommandError> {
                        if let node_indexes::AttachmentRef::Group(other) = r
                            && groups.get(other).is_none_or(|b| {
                                !GraphPresentation::groups_overlap_compatible(
                                    id,
                                    group,
                                    *other,
                                    b,
                                    limits.nodes,
                                    |i| groups.get(&i),
                                )
                            })
                        {
                            return Err(invalid("incompatible overlapping current groups"));
                        }
                        Ok(())
                    })?;
                }
            }
            Ok(())
        };
        if matches!(key, K::Group(..)) {
            if let Some(group) = groups.get(&id) {
                validate(id, group)?;
            }
            if let Some(children) = present.references.group_children(g, id) {
                children.try_visit_borrowed(|child, _| {
                    validate(
                        *child,
                        groups
                            .get(child)
                            .ok_or_else(|| invalid("group child absent"))?,
                    )
                })?;
            }
        }
        if matches!(key, K::Group(..) | K::GroupPins(..))
            && let Some(pins) = present.group_pins(g).get(&id)
            && !GraphPresentation::validate_group_pin_row(
                pins,
                groups.get(&id),
                limits.ports,
                |n, p| self.indexes().live_pin_position((g, n), p).is_some(),
            )
        {
            return Err(invalid("invalid current presentation group pin"));
        }
        Ok(())
    }
}
