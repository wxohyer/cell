//! Local updates for previously validated inline graph pages.
use super::*;

#[cfg(test)]
mod tests;

/// Update the topology and node groups of one inline definition. The caller owns
/// the inventory (including graph order), host role mapping and aggregate budget.
/// `pages` must be the verified native graph/node groups for `before`, and
/// `after` must have passed the same domain validation as a cold open.
pub fn update_definition_graph_pages(
    asset: AssetId,
    before: &[GraphDefinition],
    after: &[GraphDefinition],
    pages: &[ProjectDocumentPageGroup],
) -> Result<Vec<ProjectDocumentPageGroup>> {
    let old = index_graphs(before)?;
    let new = index_graphs(after)?;
    let (topology, nodes) = pages.split_at(pages.partition_point(|p| p.role == GRAPH));
    let (nodes, records) = nodes.split_at(nodes.partition_point(|p| p.role == NODE));
    let mut changes = topology::Edits::default();
    if records.iter().any(|p| p.role != topology::ROLE)
        || topology.len() != old.len()
        || topology
            .iter()
            .zip(old.keys())
            .any(|(p, id)| (p.role, p.first, p.last) != (GRAPH, id.to_bytes(), id.to_bytes()))
        || nodes.iter().any(|p| p.role != NODE || p.first > p.last)
        || nodes.windows(2).any(|pair| pair[0].last >= pair[1].first)
    {
        return Err(invalid(
            "inline graph pages differ from the author inventory",
        ));
    }
    let mut result = Vec::with_capacity(new.len() + nodes.len());
    let mut updates = NodeEdits::new(nodes);
    for (graph, page) in old.values().zip(topology) {
        let next = new.get(&graph.id).copied();
        if next.is_some_and(|next| graph.same_author_topology(next)) {
            result.push(page.clone());
        } else {
            let split = topology::is_split(asset, page)?;
            let prior = if split {
                changes.collect(graph, true)?;
                topology::header_with_layout(asset, graph, true)?
            } else {
                topology_group(asset, graph)?
            };
            if prior.chunks != page.chunks {
                return Err(invalid("inline graph topology differs from author state"));
            }
            if let Some(next) = next {
                let keep = topology::large(next) || (split && topology::count(&next.data) != 0);
                if keep {
                    changes.collect(next, false)?;
                }
                result.push(topology::header_with_layout(asset, next, keep)?);
            }
        }
        updates.compare_graph(asset, Some(graph), next)?;
    }
    for graph in new.values().filter(|g| !old.contains_key(&g.id)) {
        if topology::large(graph) {
            changes.collect(graph, false)?;
        }
        result.push(topology::header(asset, graph)?);
        updates.compare_graph(asset, None, Some(graph))?;
    }
    result.sort_unstable_by_key(|p| p.first);
    let mut splices = Vec::new();
    updates.splice(asset, &mut splices)?;
    let mut cursor = 0;
    for splice in splices {
        result.extend_from_slice(&nodes[cursor..splice.start]);
        result.extend(splice.insert);
        cursor = splice.start + splice.remove;
    }
    result.extend_from_slice(&nodes[cursor..]);
    let mut splices = Vec::new();
    changes.splice(asset, records, &mut splices)?;
    let mut cursor = 0;
    for splice in splices {
        result.extend_from_slice(&records[cursor..splice.start]);
        result.extend(splice.insert);
        cursor = splice.start + splice.remove;
    }
    result.extend_from_slice(&records[cursor..]);
    Ok(result)
}

fn index_graphs(graphs: &[GraphDefinition]) -> Result<BTreeMap<GraphId, &GraphDefinition>> {
    let limits = DefinitionLimits::default();
    if graphs.len() > limits.graphs
        || graphs.iter().map(|g| g.data.nodes.len()).sum::<usize>() > limits.nodes
    {
        return Err(budget("inline graph inventory exceeds definition limit"));
    }
    let by_id: BTreeMap<_, _> = graphs.iter().map(|g| (g.id, g)).collect();
    if by_id.len() != graphs.len() {
        return Err(invalid("duplicate inline graph identity"));
    }
    Ok(by_id)
}

fn topology_group(asset: AssetId, graph: &GraphDefinition) -> Result<ProjectDocumentPageGroup> {
    let mut topology = topology::shell(graph);
    topology.data = topology::compact_data(graph);
    let key = graph.id.to_bytes();
    group(asset, GRAPH, key, key, &topology)
}

// Find the longest prefix that is an ordered subsequence of the old graph.
// Its ordinals survive deletions. Insertions and reorders only need fresh
// ordinals for the remaining suffix.
fn insertion_order(
    asset: AssetId,
    pages: &[ProjectDocumentPageGroup],
    before: &GraphDefinition,
    after: &GraphDefinition,
) -> Result<(usize, u32)> {
    let mut retained = 0;
    for node in &before.data.nodes {
        if after
            .data
            .nodes
            .get(retained)
            .is_some_and(|next| next.id == node.id)
        {
            retained += 1;
        }
    }
    if retained == 0 || retained == after.data.nodes.len() {
        return Ok((retained, 0));
    }
    // The author vector contains no ordinals. Read only the group containing
    // its last row, even when the candidate deletes that row in this edit.
    let tail = before.data.nodes.last().expect("retained a node");
    let ordinal = tail_ordinal(asset, pages, before.id, tail.id)?;
    if ordinal
        .checked_add((after.data.nodes.len() - retained) as u32 + 1)
        .is_none()
    {
        // Cold open needs one representable ordinal beyond the last row.
        return Ok((0, 0));
    }
    Ok((retained, ordinal + 1))
}

pub(super) fn tail_ordinal(
    asset: AssetId,
    pages: &[ProjectDocumentPageGroup],
    graph: GraphId,
    tail: NodeId,
) -> Result<u32> {
    let page = pages
        .get(node_page_index(pages, tail))
        .ok_or_else(|| invalid("inline graph tail page missing"))?;
    let rows = decode_nodes(asset, page)?;
    let last = rows
        .iter()
        .find(|r| r.graph == graph && r.node.id == tail)
        .ok_or_else(|| invalid("inline graph tail missing from page"))?;
    Ok(last.ordinal)
}

#[derive(Clone, Copy)]
pub(super) struct Record<'a> {
    graph: GraphId,
    node: &'a NodeData,
    presentation: Option<&'a NodePresentation>,
}

impl<'a> Record<'a> {
    pub(super) fn from_working(
        graph: GraphId,
        source: &'a BlueprintWorkingGraph,
        id: NodeId,
    ) -> Option<Self> {
        Some(Self {
            graph,
            node: source.node(id)?,
            presentation: source.node_presentation_override(id),
        })
    }

    fn from_graph(graph: &'a GraphDefinition, node: &'a NodeData) -> Self {
        Self {
            graph: graph.id,
            node,
            presentation: graph.data.presentation.nodes.get(&node.id),
        }
    }

    fn matches(self, other: Self) -> bool {
        self.graph == other.graph
            && self.node.same_author_record(other.node)
            && match (self.presentation, other.presentation) {
                (Some(a), Some(b)) => a.same_author_record(b),
                (None, None) => true,
                _ => false,
            }
    }
}

fn node_page_index(pages: &[ProjectDocumentPageGroup], id: NodeId) -> usize {
    let key = id.to_bytes();
    let upper = pages.partition_point(|page| (page.role, page.last) < (NODE, key));
    if pages
        .get(upper)
        .is_some_and(|page| page.role == NODE && page.first <= key)
    {
        return upper;
    }
    upper
        .checked_sub(1)
        .filter(|&i| pages[i].role == NODE)
        .unwrap_or(upper)
}

#[derive(Default)]
struct Change<'a> {
    before: Option<Record<'a>>,
    after: Option<Record<'a>>,
    ordinal: Option<u32>,
}

// Standalone Program effects and inline candidates share page assignment,
// exact old-row verification and bounded splitting. A group can span graphs.
pub(super) struct NodeEdits<'a> {
    pages: &'a [ProjectDocumentPageGroup],
    changes: BTreeMap<usize, BTreeMap<NodeId, Change<'a>>>,
}

impl<'a> NodeEdits<'a> {
    pub(super) fn new(pages: &'a [ProjectDocumentPageGroup]) -> Self {
        Self {
            pages,
            changes: BTreeMap::new(),
        }
    }

    pub(super) fn add(
        &mut self,
        id: NodeId,
        before: Option<Record<'a>>,
        after: Option<Record<'a>>,
        ordinal: Option<u32>,
    ) {
        *self.change(id) = Change {
            before,
            after,
            ordinal,
        };
    }

    fn change(&mut self, id: NodeId) -> &mut Change<'a> {
        self.changes
            .entry(node_page_index(self.pages, id))
            .or_default()
            .entry(id)
            .or_default()
    }

    // Only changed rows enter the map. A transfer or reorder contributes one
    // old and one new side under the same ID, in either graph traversal order.
    fn compare_graph(
        &mut self,
        asset: AssetId,
        before: Option<&'a GraphDefinition>,
        after: Option<&'a GraphDefinition>,
    ) -> Result<()> {
        let (retained, base) = match (before, after) {
            (Some(old), Some(new)) => insertion_order(asset, self.pages, old, new)?,
            _ => (0, 0),
        };
        let mut index = 0;
        if let Some(old) = before {
            for node in &old.data.nodes {
                let prior = Record::from_graph(old, node);
                if index < retained
                    && let Some(new) = after
                    && new.data.nodes[index].id == node.id
                {
                    let candidate = Record::from_graph(new, &new.data.nodes[index]);
                    if !prior.matches(candidate) {
                        self.add(node.id, Some(prior), Some(candidate), None);
                    }
                    index += 1;
                } else {
                    self.change(node.id).before = Some(prior);
                }
            }
        }
        if let Some(new) = after {
            for (offset, node) in new.data.nodes[retained..].iter().enumerate() {
                let change = self.change(node.id);
                change.after = Some(Record::from_graph(new, node));
                change.ordinal = Some(base + offset as u32);
            }
        }
        Ok(())
    }

    pub(super) fn splice(
        self,
        asset: AssetId,
        splices: &mut Vec<ProjectDocumentPageSplice>,
    ) -> Result<()> {
        for (start, changes) in self.changes {
            let page = self.pages.get(start).filter(|p| p.role == NODE);
            let existing = page
                .map(|p| decode_nodes(asset, p))
                .transpose()?
                .unwrap_or_default();
            let mut rows: BTreeMap<_, _> =
                existing.iter().map(|r| (r.node.id, borrow(r))).collect();
            let mut dirty = false;
            for (
                id,
                Change {
                    before,
                    after,
                    ordinal,
                },
            ) in changes
            {
                let old = rows.get(&id).copied();
                match (old, before) {
                    (Some(row), Some(expected))
                        if expected.matches(Record {
                            graph: row.graph,
                            node: row.node,
                            presentation: row.presentation,
                        }) => {}
                    (None, None) if after.is_some() => {}
                    _ => return Err(invalid("Program page node differs from author state")),
                }
                if let Some(record) = after {
                    let ordinal = ordinal
                        .or_else(|| old.filter(|r| r.graph == record.graph).map(|r| r.ordinal))
                        .ok_or_else(|| invalid("Program page insertion order missing"))?;
                    if before.is_some_and(|prior| prior.matches(record))
                        && old.is_some_and(|r| r.ordinal == ordinal)
                    {
                        continue;
                    }
                    rows.insert(
                        id,
                        NodeRow {
                            graph: record.graph,
                            ordinal,
                            node: record.node,
                            presentation: record.presentation,
                        },
                    );
                } else {
                    rows.remove(&id);
                }
                dirty = true;
            }
            if dirty {
                splices.push(ProjectDocumentPageSplice {
                    start,
                    remove: usize::from(page.is_some()),
                    insert: encode_nodes(asset, rows.into_values())?,
                });
            }
        }
        Ok(())
    }
}
