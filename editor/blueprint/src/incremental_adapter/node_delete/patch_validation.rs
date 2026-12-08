//! LocalNodeDelete 补丁校验与持久化解码实现。

use super::*;

impl LocalNodeDelete {
    pub(crate) fn target(&self) -> Result<GraphTarget, ProjectCommandError> {
        let (asset, graph) = parse_graph_target(&self.graph)
            .ok_or_else(|| invalid("delete graph Ref incomplete"))?;
        if asset != self.asset.into_raw() {
            return Err(invalid("delete graph owner differs"));
        }
        Ok(graph)
    }
    pub(super) fn validate(&self, asset: AssetId) -> Result<(), ProjectCommandError> {
        if asset != self.asset || self.schema_version != 1 {
            return Err(invalid("LocalNodeDelete1 owner/version differs"));
        }
        let p = &self.node_delete;
        let mut requested = BTreeSet::new();
        if request_target(asset, &p.request, |id| {
            requested.insert(id);
            Ok(())
        })? != self.target()?
        {
            return Err(invalid("delete original request graph differs"));
        }
        let mut deleted = BTreeSet::new();
        let mut pins = BTreeSet::new();
        if !ordered_unique(
            p.node_runs
                .iter()
                .filter_map(|r| r.nodes.first().map(|n| n.node.id)),
        ) {
            return Err(invalid("delete node runs are not canonical"));
        }
        for run in &p.node_runs {
            if run.nodes.is_empty() {
                return Err(invalid("delete run empty"));
            }
            for image in &run.nodes {
                image.node.validate().map_err(|e| invalid(e.to_string()))?;
                if matches!(
                    image.node.template,
                    NodeTemplate::FunctionEntry | NodeTemplate::Return
                ) || !deleted.insert(image.node.id)
                    || image.node.pins.iter().any(|id| !pins.insert(*id))
                {
                    return Err(invalid("delete repeats or protects a node/Pin"));
                }
            }
        }
        if deleted != requested
            || deleted.is_empty()
            || p.node_runs.iter().any(|r| {
                r.left.is_some_and(|id| deleted.contains(&id))
                    || r.right.is_some_and(|id| deleted.contains(&id))
            })
            || p.before_graph_nodes < deleted.len()
            || p.before_definition_pins < pins.len()
        {
            return Err(invalid("delete actual selection/count/anchors differ"));
        }
        if !ordered_unique(p.comments.iter().map(|r| r.id))
            || !ordered_unique(p.groups.iter().map(|r| r.id))
            || !ordered_unique(p.group_pins.iter().map(|r| r.group))
            || !ordered_unique(p.events.iter().map(|r| r.id))
            || !ordered_unique(
                p.handler_runs
                    .iter()
                    .filter_map(|r| r.handlers.first().map(|h| h.id)),
            )
        {
            return Err(invalid("delete repeats or reorders attachment rows"));
        }
        for row in &p.comments {
            let mut after = row.before.clone();
            after.members.retain(|id| !deleted.contains(id));
            if row.id != row.before.id
                || !exact_json_eq(&after, &row.after)
                || exact_json_eq(&row.before, &row.after)
            {
                return Err(invalid("delete comment change differs"));
            }
        }
        let removed_groups: BTreeSet<_> = p
            .groups
            .iter()
            .filter(|r| r.after.is_none())
            .map(|r| r.id)
            .collect();
        for row in &p.groups {
            let mut after = row.before.clone();
            after.members.retain(|id| !deleted.contains(id));
            if after.parent.is_some_and(|id| removed_groups.contains(&id)) {
                after.parent = None;
            }
            let expected = (!after.members.is_empty()).then_some(after);
            if row.id != row.before.id
                || !exact_json_eq(&expected, &row.after)
                || exact_json_eq(&Some(row.before.clone()), &row.after)
            {
                return Err(invalid("delete group change differs"));
            }
        }
        for row in &p.group_pins {
            let before = row
                .before
                .as_ref()
                .ok_or_else(|| invalid("delete group Pin before must exist"))?;
            let after: Vec<_> = before
                .iter()
                .copied()
                .filter(|pin| !deleted.contains(&pin.node))
                .collect();
            let expected = if removed_groups.contains(&row.group) || after.is_empty() {
                None
            } else {
                Some(after)
            };
            if expected != row.after || row.before == row.after {
                return Err(invalid("delete group Pin change differs"));
            }
        }
        let removed_group_pins = p.group_pins.iter().try_fold(0usize, |sum, row| {
            let before = row.before.as_ref().map_or(0, Vec::len);
            let after = row.after.as_ref().map_or(0, Vec::len);
            before
                .checked_sub(after)
                .and_then(|n| sum.checked_add(n))
                .ok_or_else(|| invalid("delete group Pin count overflow"))
        })?;
        if p.before_group_pin_entries < removed_group_pins {
            return Err(invalid("delete group Pin before count differs"));
        }
        for row in &p.events {
            let mut after = row.before.clone();
            if !after.entry.is_some_and(|id| deleted.contains(&id)) {
                return Err(invalid("delete event entry is unrelated"));
            }
            after.entry = None;
            if row.id != row.before.id || !exact_json_eq(&after, &row.after) {
                return Err(invalid("delete event changed retained declaration"));
            }
        }
        let mut handlers = BTreeSet::new();
        for run in &p.handler_runs {
            if run.handlers.is_empty()
                || run
                    .handlers
                    .iter()
                    .any(|h| !handlers.insert(h.id) || !deleted.contains(&h.entry))
            {
                return Err(invalid("delete handler run differs"));
            }
        }
        if p.before_handlers < handlers.len()
            || p.handler_runs.iter().any(|r| {
                r.left.is_some_and(|id| handlers.contains(&id))
                    || r.right.is_some_and(|id| handlers.contains(&id))
            })
        {
            return Err(invalid("delete handler anchors/count differ"));
        }
        let mut edges = BTreeSet::new();
        for run in &p.wires.runs {
            if run.edges.is_empty() {
                return Err(invalid("delete wire run empty"));
            }
            for edge in &run.edges {
                if !edges.insert(EdgeKey::from(edge))
                    || (!deleted.contains(&edge.from_node) && !deleted.contains(&edge.to_node))
                {
                    return Err(invalid("delete wire closure repeats or is unrelated"));
                }
            }
        }
        if p.wires.before_edge_count < edges.len()
            || p.wires.before_route_count < p.wires.routes.len()
            || p.wires.runs.iter().any(|r| {
                r.left.is_some_and(|k| edges.contains(&k))
                    || r.right.is_some_and(|k| edges.contains(&k))
            })
            || !ordered_unique(p.wires.runs.iter().map(|r| EdgeKey::from(&r.edges[0])))
            || !ordered_unique(p.wires.routes.iter().map(|r| r.id))
            || p.wires
                .routes
                .iter()
                .any(|r| !edges.contains(&EdgeKey::from(&r.connection)))
        {
            return Err(invalid("delete wire count/order/route source differs"));
        }
        for row in &p.comments {
            if !delete_geometry(&row.before.position, &row.before.size)
                || row.before.color.iter().any(|v| !v.is_finite())
                || row.before.members.iter().collect::<BTreeSet<_>>().len()
                    != row.before.members.len()
                || row.before.title.len() > DefinitionLimits::default().text_bytes
            {
                return Err(invalid("delete comment source malformed"));
            }
        }
        for row in &p.groups {
            if !delete_geometry(&row.before.position, &row.before.size)
                || row.before.members.is_empty()
                || row.before.members.iter().collect::<BTreeSet<_>>().len()
                    != row.before.members.len()
                || row.before.parent == Some(row.id)
                || row.before.title.len() > DefinitionLimits::default().text_bytes
            {
                return Err(invalid("delete group source malformed"));
            }
        }
        for image in p.node_runs.iter().flat_map(|r| &r.nodes) {
            if image
                .presentation
                .as_ref()
                .is_some_and(|p| !delete_geometry(&p.position, &p.size))
            {
                return Err(invalid("delete presentation malformed"));
            }
        }
        if node_budget::compact_count(self)? > MAX_MOVE_DELTA_BYTES as u64 {
            return Err(invalid("delete delta budget"));
        }
        Ok(())
    }
}
pub(crate) fn decode(
    asset: AssetId,
    raw: &serde_json::Value,
) -> Result<LocalNodeDelete, ProjectCommandError> {
    if !raw.is_object() {
        return Err(invalid("LocalNodeDelete1 must be an object"));
    }
    let delta: LocalNodeDelete =
        serde_json::from_value(raw.clone()).map_err(|e| invalid(e.to_string()))?;
    // Every nested typed record must use the unique serializer's object form;
    // this also rejects omitted nullable fields and struct-sequence alternatives.
    if serde_json::to_value(&delta).map_err(|e| invalid(e.to_string()))? != *raw {
        return Err(invalid(
            "LocalNodeDelete1 is not canonical typed object shape",
        ));
    }
    delta.validate(asset)?;
    Ok(delta)
}
pub(crate) fn validate_persisted(
    asset: AssetId,
    raw: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    decode(asset, raw).map(|_| ())
}

