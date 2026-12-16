//! Topology records are keyed by graph + full author identity. A wire stores
//! the key of its predecessor, never its rank or its neighbours' page offsets.
use super::*;
use crate::{
    BlueprintDefinitionRecordKey as K, CollapsedGroup, CommentBox, ConnectionData, GroupPin,
    PresentationId, WireRoute,
};

pub(super) const ROLE: u8 = 4;
pub(super) const INLINE: usize = 32;
// Cold groups leave capacity for local insertions. Large imports pack more
// densely to leave space for node and host groups in the document index.
const TARGET_ROWS: usize = 48;
const ROWS: usize = 128;
type Key = [u8; 16];

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Header {
    Split(Inventory),
    Inline(GraphDefinition),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inventory {
    graph: GraphDefinition,
    records: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    graph: GraphId,
    value: Value,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Value {
    Wire {
        edge: ConnectionData,
        previous: Option<Key>,
    },
    Comment(CommentBox),
    Group(CollapsedGroup),
    Pins(PresentationId, Vec<GroupPin>),
    Route(WireRoute),
}

fn address(graph: GraphId, value: &Value) -> Key {
    let key = match value {
        Value::Wire { edge: e, .. } => K::Wire(graph, e.from_node, e.from_pin, e.to_node, e.to_pin),
        Value::Comment(c) => K::Comment(graph, c.id),
        Value::Group(g) => K::Group(graph, g.id),
        Value::Pins(id, _) => K::GroupPins(graph, *id),
        Value::Route(r) => K::Route(graph, r.id),
    };
    digest(key)
}

fn digest(key: K) -> Key {
    let bytes = serde_json::to_vec(&key).expect("typed graph address");
    db::BlobId::for_bytes(&bytes).as_bytes()[..16]
        .try_into()
        .unwrap()
}

impl Row {
    fn key(&self) -> Key {
        address(self.graph, &self.value)
    }

    fn read(graph: &BlueprintWorkingGraph, key: K) -> Option<Self> {
        let GraphTarget::Definition { graph: id, .. } = graph.target();
        let value = match key {
            K::Wire(_, from_node, from_pin, to_node, to_pin) => {
                let edge = ConnectionData {
                    from_node,
                    from_pin,
                    to_node,
                    to_pin,
                };
                let previous = graph
                    .wire_predecessor(&edge)?
                    .map(|e| digest(K::Wire(id, e.from_node, e.from_pin, e.to_node, e.to_pin)));
                Value::Wire { edge, previous }
            }
            K::Comment(_, c) => Value::Comment(graph.comment_row(c)?.clone()),
            K::Group(_, g) => Value::Group(graph.group(g)?.clone()),
            K::GroupPins(_, g) => Value::Pins(g, graph.group_pin_row(g)?.clone()),
            K::Route(_, r) => Value::Route(graph.route(r)?.clone()),
            _ => unreachable!("topology index only"),
        };
        Some(Self { graph: id, value })
    }
}

pub(super) fn count(data: &GraphData) -> usize {
    let p = &data.presentation;
    data.connections.len() + p.comments.len() + p.groups.len() + p.group_pins.len() + p.routes.len()
}

fn graph_rows(g: &GraphDefinition, mut visit: impl FnMut(Row) -> Result<()>) -> Result<()> {
    let graph = g.id;
    let mut previous = None;
    for edge in &g.data.connections {
        let row = Row {
            graph,
            value: Value::Wire {
                edge: edge.clone(),
                previous,
            },
        };
        previous = Some(row.key());
        visit(row)?;
    }
    let p = &g.data.presentation;
    if p.comments.iter().any(|(id, c)| *id != c.id)
        || p.groups.iter().any(|(id, g)| *id != g.id)
        || p.routes.iter().any(|(id, r)| *id != r.id)
    {
        return Err(invalid("topology row identity differs from map key"));
    }
    for value in p
        .comments
        .values()
        .cloned()
        .map(Value::Comment)
        .chain(p.groups.values().cloned().map(Value::Group))
        .chain(
            p.group_pins
                .iter()
                .map(|(&id, pins)| Value::Pins(id, pins.clone())),
        )
        .chain(p.routes.values().cloned().map(Value::Route))
    {
        visit(Row { graph, value })?;
    }
    Ok(())
}

pub(super) fn shell(g: &GraphDefinition) -> GraphDefinition {
    GraphDefinition {
        id: g.id,
        name: g.name.clone(),
        locals: g.locals.clone(),
        data: GraphData::default(),
    }
}

fn encode_header(
    asset: AssetId,
    graph: GraphDefinition,
    records: usize,
    split: bool,
) -> Result<ProjectDocumentPageGroup> {
    let key = graph.id.to_bytes();
    let header = if split {
        Header::Split(Inventory { graph, records })
    } else {
        Header::Inline(graph)
    };
    group(asset, GRAPH, key, key, &header)
}

pub(super) fn header(asset: AssetId, g: &GraphDefinition) -> Result<ProjectDocumentPageGroup> {
    header_with_layout(asset, g, large(g))
}

pub(super) fn header_with_layout(
    asset: AssetId,
    g: &GraphDefinition,
    split: bool,
) -> Result<ProjectDocumentPageGroup> {
    let records = count(&g.data);
    let mut graph = shell(g);
    if !split {
        graph.data = compact_data(g);
    }
    encode_header(asset, graph, records, split)
}

pub(super) fn compact_data(g: &GraphDefinition) -> GraphData {
    let p = &g.data.presentation;
    GraphData {
        nodes: Vec::new(),
        connections: g.data.connections.clone(),
        presentation: GraphPresentation {
            nodes: BTreeMap::new(),
            comments: p.comments.clone(),
            groups: p.groups.clone(),
            group_pins: p.group_pins.clone(),
            routes: p.routes.clone(),
        },
    }
}

pub(super) fn working_count(g: &BlueprintWorkingGraph) -> usize {
    g.connection_count()
        + g.comments().len()
        + g.groups_iter().len()
        + g.group_pins().len()
        + g.routes_iter().len()
}

pub(super) fn working_header(
    asset: AssetId,
    g: &BlueprintWorkingGraph,
    split: bool,
) -> Result<ProjectDocumentPageGroup> {
    if !split {
        return graph_group(asset, g);
    }
    let GraphTarget::Definition { graph: id, .. } = g.target();
    encode_header(
        asset,
        GraphDefinition {
            id,
            name: g.name().into(),
            locals: g.locals_iter().cloned().collect(),
            data: GraphData::default(),
        },
        working_count(g),
        true,
    )
}

fn decode_rows(asset: AssetId, page: &ProjectDocumentPageGroup) -> Result<Vec<Row>> {
    let rows: Vec<Row> = decode_group(asset, page)?;
    if rows.is_empty()
        || rows.len() > ROWS
        || rows.first().map(Row::key) != Some(page.first)
        || rows.last().map(Row::key) != Some(page.last)
        || rows.windows(2).any(|r| r[0].key() >= r[1].key())
    {
        return Err(invalid("invalid topology row range"));
    }
    Ok(rows)
}

// A split header is deliberately distinct from an empty compact graph. Reject
// missing, extra, duplicated, cyclic, or foreign rows before open installs it.
#[derive(Default)]
pub(super) struct Reader {
    graphs: BTreeMap<GraphId, Pending>,
    edges: usize,
    last: Option<Key>,
}

struct Pending {
    remaining: usize,
    successors: BTreeMap<Option<Key>, (Key, ConnectionData)>,
}

impl Reader {
    pub(super) fn header(
        &mut self,
        asset: AssetId,
        page: &ProjectDocumentPageGroup,
    ) -> Result<GraphDefinition> {
        match decode_group(asset, page)? {
            Header::Inline(graph) => Ok(graph),
            Header::Split(Inventory { graph, records }) => {
                if records == 0 || graph.data != GraphData::default() {
                    return Err(invalid("invalid split topology header"));
                }
                self.graphs.insert(
                    graph.id,
                    Pending {
                        remaining: records,
                        successors: BTreeMap::new(),
                    },
                );
                Ok(graph)
            }
        }
    }

    pub(super) fn page(
        &mut self,
        asset: AssetId,
        page: &ProjectDocumentPageGroup,
        graphs: &mut BTreeMap<GraphId, (GraphDefinition, Vec<OwnedNodeRow>)>,
    ) -> Result<()> {
        if self.last.is_some_and(|last| last >= page.first) {
            return Err(invalid("unordered topology ranges"));
        }
        self.last = Some(page.last);
        for row in decode_rows(asset, page)? {
            let key = row.key();
            let pending = self
                .graphs
                .get_mut(&row.graph)
                .ok_or_else(|| invalid("unowned topology record"))?;
            pending.remaining = pending
                .remaining
                .checked_sub(1)
                .ok_or_else(|| invalid("extra topology record"))?;
            let p = &mut graphs
                .get_mut(&row.graph)
                .ok_or_else(|| invalid("missing topology graph"))?
                .0
                .data
                .presentation;
            let duplicate = match row.value {
                Value::Wire { edge, previous } => {
                    self.edges += 1;
                    if self.edges > DefinitionLimits::default().connections {
                        return Err(budget("too many topology connections"));
                    }
                    pending.successors.insert(previous, (key, edge)).is_some()
                }
                Value::Comment(c) => p.comments.insert(c.id, c).is_some(),
                Value::Group(g) => p.groups.insert(g.id, g).is_some(),
                Value::Pins(id, pins) => p.group_pins.insert(id, pins).is_some(),
                Value::Route(r) => p.routes.insert(r.id, r).is_some(),
            };
            if duplicate {
                return Err(invalid("duplicate topology record or wire predecessor"));
            }
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, graph: &mut GraphDefinition) -> Result<()> {
        if let Some(mut pending) = self.graphs.remove(&graph.id) {
            let mut previous = None;
            while let Some((key, edge)) = pending.successors.remove(&previous) {
                graph.data.connections.push(edge);
                previous = Some(key);
            }
            if pending.remaining != 0 || !pending.successors.is_empty() {
                return Err(invalid("incomplete or cyclic topology"));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Edits(BTreeMap<Key, (Option<Row>, Option<Row>)>);

impl Edits {
    pub(super) fn collect(&mut self, graph: &GraphDefinition, before: bool) -> Result<()> {
        graph_rows(graph, |row| self.add(row, before))
    }

    fn add(&mut self, row: Row, before: bool) -> Result<()> {
        let pair = self.0.entry(row.key()).or_default();
        let slot = if before { &mut pair.0 } else { &mut pair.1 };
        if slot.replace(row).is_some() {
            return Err(invalid("duplicate topology key"));
        }
        Ok(())
    }

    pub(super) fn working(
        &mut self,
        before: Option<&BlueprintWorkingGraph>,
        after: Option<&BlueprintWorkingGraph>,
        was_split: bool,
    ) -> Result<()> {
        let split = after.is_some_and(|g| keep_split(g, was_split));
        if was_split && split {
            let a = before.unwrap();
            let b = after.unwrap();
            for key in a.changed_topology_keys(b)? {
                if self
                    .0
                    .insert(digest(key), (Row::read(a, key), Row::read(b, key)))
                    .is_some()
                {
                    return Err(invalid("conflicting topology edits"));
                }
            }
        } else if was_split || split {
            // Changing the storage boundary is the only working edit that
            // enumerates the graph's topology. Never materialize its nodes.
            let g = if was_split {
                before.unwrap()
            } else {
                after.unwrap()
            };
            let GraphTarget::Definition { graph, .. } = g.target();
            let mut previous = None;
            for edge in g.connections_iter() {
                let row = Row {
                    graph,
                    value: Value::Wire {
                        edge: edge.clone(),
                        previous,
                    },
                };
                previous = Some(row.key());
                self.add(row, was_split)?;
            }
            for value in g
                .comments()
                .map(|(_, c)| Value::Comment(c.clone()))
                .chain(
                    g.groups_iter()
                        .map(|(_, group)| Value::Group(group.clone())),
                )
                .chain(
                    g.group_pins()
                        .map(|(id, pins)| Value::Pins(id, pins.clone())),
                )
                .chain(
                    g.routes_iter()
                        .map(|(_, route)| Value::Route(route.clone())),
                )
            {
                self.add(Row { graph, value }, was_split)?;
            }
        }
        Ok(())
    }

    pub(super) fn splice(
        self,
        asset: AssetId,
        pages: &[ProjectDocumentPageGroup],
        splices: &mut Vec<ProjectDocumentPageSplice>,
    ) -> Result<()> {
        let mut ranges = BTreeMap::<usize, Vec<_>>::new();
        for (key, (before, after)) in self.0 {
            if before.is_some() && after.is_some() && same(&before, &after)? {
                continue;
            }
            let mut pos = pages.partition_point(|g| (g.role, g.last) < (ROLE, key));
            if pos > 0
                && pages[pos - 1].role == ROLE
                && pages.get(pos).is_none_or(|g| g.first > key)
            {
                pos -= 1
            }
            ranges.entry(pos).or_default().push((key, before, after));
        }
        for (start, changes) in ranges {
            let old = pages.get(start).filter(|p| p.role == ROLE);
            let mut rows = BTreeMap::new();
            if let Some(page) = old {
                for row in decode_rows(asset, page)? {
                    rows.insert(row.key(), row);
                }
            }
            for (key, before, after) in changes {
                if !same(&rows.remove(&key), &before)? {
                    return Err(invalid("topology page differs from accepted graph"));
                }
                if let Some(row) = after {
                    rows.insert(key, row);
                }
            }
            let rows: Vec<_> = rows.into_values().collect();
            let mut insert = Vec::new();
            // Balanced splits leave insertion room even after a single-row overflow.
            let target = if old.is_none() && rows.len() <= TARGET_ROWS * 256 {
                TARGET_ROWS
            } else {
                ROWS
            };
            let width = rows
                .len()
                .div_ceil(rows.len().div_ceil(target).max(1))
                .max(1);
            for chunk in rows.chunks(width) {
                insert.push(group(
                    asset,
                    ROLE,
                    chunk[0].key(),
                    chunk.last().unwrap().key(),
                    &chunk,
                )?);
            }
            splices.push(ProjectDocumentPageSplice {
                start,
                remove: usize::from(old.is_some()),
                insert,
            });
        }
        Ok(())
    }
}

pub(super) fn is_split(asset: AssetId, page: &ProjectDocumentPageGroup) -> Result<bool> {
    Ok(matches!(
        decode_group::<Header>(asset, page)?,
        Header::Split(_)
    ))
}

pub(super) fn needs_split(g: &BlueprintWorkingGraph) -> bool {
    working_count(g) > INLINE
}
pub(super) fn large(g: &GraphDefinition) -> bool {
    count(&g.data) > INLINE
}

// Keep existing ranges until the final record disappears. Shrinking across
// the cold threshold must not move all surviving rows into the graph header.
pub(super) fn keep_split(g: &BlueprintWorkingGraph, was_split: bool) -> bool {
    if was_split {
        working_count(g) != 0
    } else {
        needs_split(g)
    }
}
