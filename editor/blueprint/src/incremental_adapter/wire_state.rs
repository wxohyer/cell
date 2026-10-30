//! Program-only current edge/route roots. B1 installs validated canonical data
//! and borrowed readers; it does not enable a new author producer or wire format.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct EdgeKey {
    pub from_node: NodeId,
    pub from_pin: BlueprintPinId,
    pub to_node: NodeId,
    pub to_pin: BlueprintPinId,
}
impl From<&ConnectionData> for EdgeKey {
    fn from(e: &ConnectionData) -> Self {
        Self {
            from_node: e.from_node,
            from_pin: e.from_pin,
            to_node: e.to_node,
            to_pin: e.to_pin,
        }
    }
}
type PinKey = (NodeId, BlueprintPinId);
#[derive(Clone)]
pub(super) struct EdgeLink {
    pub edge: ConnectionData,
    pub previous: Option<EdgeKey>,
    pub next: Option<EdgeKey>,
}
#[derive(Clone, Default)]
pub(super) struct PinAdjacency {
    pub edges: PersistentAuthorMap<EdgeKey, ()>,
    pub route_count: usize,
    pub route_native_bytes: u64,
    pub route_encoded_bytes: usize,
}
#[derive(Clone, Default)]
pub(super) struct GraphWireState {
    pub edges: PersistentAuthorMap<EdgeKey, EdgeLink>,
    pub head: Option<EdgeKey>,
    pub tail: Option<EdgeKey>,
    pub outgoing: PersistentAuthorMap<PinKey, PinAdjacency>,
    pub incoming: PersistentAuthorMap<PinKey, PinAdjacency>,
    pub routes: PersistentAuthorMap<PresentationId, WireRoute>,
    pub edge_route: PersistentAuthorMap<EdgeKey, PresentationId>,
    pub route_points: usize,
    pub presentation_text_bytes: usize,
    pub route_native_bytes: u64,
    pub route_encoded_bytes: usize,
    retained_native: u64,
}
fn route_encoded_len(route: &WireRoute) -> Result<usize, ProjectCommandError> {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_add(bytes.len())
                .ok_or_else(|| std::io::Error::other("route encoded size overflow"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, route).map_err(|e| invalid(e.to_string()))?;
    Ok(count.0)
}
impl GraphWireState {
    pub(super) fn cold(data: &GraphData) -> Result<Self, ProjectCommandError> {
        let mut state = Self::default();
        for (index, edge) in data.connections.iter().enumerate() {
            let key = EdgeKey::from(edge);
            if state.edges.get(&key).is_some() {
                return Err(invalid("wire index duplicate edge"));
            }
            let previous = index
                .checked_sub(1)
                .map(|i| EdgeKey::from(&data.connections[i]));
            let next = data.connections.get(index + 1).map(EdgeKey::from);
            state.edges = state
                .edges
                .inserted(
                    key,
                    EdgeLink {
                        edge: edge.clone(),
                        previous,
                        next,
                    },
                )
                .0;
            state.add_pin((edge.from_node, edge.from_pin), key, true)?;
            state.add_pin((edge.to_node, edge.to_pin), key, false)?;
        }
        state.head = data.connections.first().map(EdgeKey::from);
        state.tail = data.connections.last().map(EdgeKey::from);
        for (id, route) in &data.presentation.routes {
            let key = EdgeKey::from(&route.connection);
            if *id != route.id
                || state.edges.get(&key).is_none()
                || state.edge_route.get(&key).is_some()
            {
                return Err(invalid("wire index route identity/edge differs"));
            }
            let native = node_budget::native(route, true)?;
            let encoded = route_encoded_len(route)?;
            state.routes = state.routes.inserted(*id, route.clone()).0;
            state.edge_route = state.edge_route.inserted(key, *id).0;
            state.add_route_aggregate((key.from_node, key.from_pin), native, encoded, true)?;
            state.add_route_aggregate((key.to_node, key.to_pin), native, encoded, false)?;
            state.route_points = state
                .route_points
                .checked_add(route.points.len())
                .ok_or_else(|| invalid("wire route points overflow"))?;
            state.presentation_text_bytes = state
                .presentation_text_bytes
                .checked_add(route.name.as_ref().map_or(0, String::len))
                .ok_or_else(|| invalid("wire route text overflow"))?;
            state.route_native_bytes = node_budget::sum(&[state.route_native_bytes, native])?;
            state.route_encoded_bytes = state
                .route_encoded_bytes
                .checked_add(encoded)
                .ok_or_else(|| invalid("wire route encoded bytes overflow"))?;
        }
        let mut nested = 0u64;
        for (_, adj) in state.outgoing.iter().chain(state.incoming.iter()) {
            nested =
                node_budget::sum(&[nested, node_budget::map::<EdgeKey, ()>(adj.edges.len())?])?;
        }
        state.retained_native = node_budget::sum(&[
            node_budget::map::<EdgeKey, EdgeLink>(state.edges.len())?,
            node_budget::map::<PinKey, PinAdjacency>(state.outgoing.len())?,
            node_budget::map::<PinKey, PinAdjacency>(state.incoming.len())?,
            nested,
            node_budget::map::<PresentationId, WireRoute>(state.routes.len())?,
            node_budget::map::<EdgeKey, PresentationId>(state.edge_route.len())?,
            state.route_native_bytes,
            std::mem::size_of::<Self>() as u64 + 64,
        ])?;
        Ok(state)
    }
    fn add_pin(&mut self, pin: PinKey, key: EdgeKey, out: bool) -> Result<(), ProjectCommandError> {
        let table = if out {
            &mut self.outgoing
        } else {
            &mut self.incoming
        };
        let mut adjacency = table.get(&pin).cloned().unwrap_or_default();
        if adjacency.edges.get(&key).is_some() {
            return Err(invalid("wire index duplicate adjacency"));
        }
        adjacency.edges = adjacency.edges.inserted(key, ()).0;
        *table = table.inserted(pin, adjacency).0;
        Ok(())
    }
    fn add_route_aggregate(
        &mut self,
        pin: PinKey,
        native: u64,
        encoded: usize,
        out: bool,
    ) -> Result<(), ProjectCommandError> {
        let table = if out {
            &mut self.outgoing
        } else {
            &mut self.incoming
        };
        let mut adjacency = table
            .get(&pin)
            .cloned()
            .ok_or_else(|| invalid("wire route adjacency missing"))?;
        adjacency.route_count = adjacency
            .route_count
            .checked_add(1)
            .ok_or_else(|| invalid("wire pin route count overflow"))?;
        adjacency.route_native_bytes = node_budget::sum(&[adjacency.route_native_bytes, native])?;
        adjacency.route_encoded_bytes = adjacency
            .route_encoded_bytes
            .checked_add(encoded)
            .ok_or_else(|| invalid("wire pin route bytes overflow"))?;
        *table = table.inserted(pin, adjacency).0;
        Ok(())
    }
    pub(super) fn connections(&self) -> LinkIter<'_> {
        LinkIter {
            state: self,
            next: self.head,
            remaining: self.edges.len(),
        }
    }
    pub(super) fn install(&self, data: &mut GraphData) {
        data.connections = self.connections().cloned().collect();
        data.presentation.routes = self
            .routes
            .iter()
            .map(|(id, route)| (*id, route.clone()))
            .collect();
    }
}
#[derive(Clone, Default)]
pub(super) struct ProgramWires {
    graphs: PersistentAuthorMap<GraphId, GraphWireState>,
    retained_native: u64,
    edge_count: usize,
    route_count: usize,
    point_count: usize,
    name_bytes: usize,
}
impl ProgramWires {
    pub(super) fn cold(definition: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let mut state = Self::default();
        for graph in &definition.graphs {
            let wires = GraphWireState::cold(&graph.data)?;
            state.edge_count = state
                .edge_count
                .checked_add(wires.edges.len())
                .ok_or_else(|| invalid("wire root edge count overflow"))?;
            state.route_count = state
                .route_count
                .checked_add(wires.routes.len())
                .ok_or_else(|| invalid("wire root route count overflow"))?;
            state.point_count = state
                .point_count
                .checked_add(wires.route_points)
                .ok_or_else(|| invalid("wire root point count overflow"))?;
            state.name_bytes = state
                .name_bytes
                .checked_add(wires.presentation_text_bytes)
                .ok_or_else(|| invalid("wire root name count overflow"))?;
            state.retained_native =
                node_budget::sum(&[state.retained_native, wires.retained_native])?;
            state.graphs = state.graphs.inserted(graph.id, wires).0;
        }
        state.retained_native = node_budget::sum(&[
            state.retained_native,
            node_budget::map::<GraphId, GraphWireState>(state.graphs.len())?,
            std::mem::size_of::<Self>() as u64,
        ])?;
        Ok(state)
    }
    pub(super) fn reconstruction_upper(
        &self,
        extra_edges: usize,
        extra_routes: usize,
        extra_points: usize,
        extra_names: usize,
    ) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
        let e = self
            .edge_count
            .checked_add(extra_edges)
            .ok_or_else(|| invalid("wire rebuilt edge count overflow"))?;
        let r = self
            .route_count
            .checked_add(extra_routes)
            .ok_or_else(|| invalid("wire rebuilt route count overflow"))?;
        let p = self
            .point_count
            .checked_add(extra_points)
            .ok_or_else(|| invalid("wire rebuilt point count overflow"))?;
        let names = self
            .name_bytes
            .checked_add(extra_names)
            .ok_or_else(|| invalid("wire rebuilt name bytes overflow"))?;
        construction_upper(
            e.checked_add(r)
                .ok_or_else(|| invalid("wire rebuilt connection count overflow"))?
                as u64,
            r as u64,
            self.graphs.len() as u64,
            p as u64,
            (names as u64)
                .checked_add(
                    (r as u64)
                        .checked_mul(5 * 64)
                        .ok_or_else(|| invalid("wire route ID bound overflow"))?,
                )
                .ok_or_else(|| invalid("wire route text bound overflow"))?,
            (r as u64) * 6,
        )
    }
    pub(super) fn graph(&self, id: GraphId) -> &GraphWireState {
        self.graphs
            .get(&id)
            .expect("validated Program graph wire root")
    }
    pub(super) fn retained_native(&self) -> u64 {
        self.retained_native
    }
    pub(super) fn shares_root(&self, other: &Self) -> bool {
        self.graphs.shares_root(&other.graphs)
    }
}

/// Conservative cold construction reservation. C counts all four-endpoint JSON
/// objects, including route.connection; false positives only add reservation.
/// Every map starts empty; the owner query supplies its private branch/V Arc
/// units without constructing a fake node or payload.
pub(super) fn construction_upper(
    connections: u64,
    routes: u64,
    graphs: u64,
    points: u64,
    strings: u64,
    string_count: u64,
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    fn writes<K, V>(count: u64, height: u64) -> Result<(u64, u64), ProjectCommandError> {
        let empty = PersistentAuthorMap::<K, V>::default();
        let arc = empty
            .insert_arc_upper()
            .map_err(|_| invalid("wire map branch query overflow"))?;
        let owned = empty
            .insert_value_upper()
            .map_err(|_| invalid("wire map value query overflow"))?;
        let value = owned
            .staged_shallow_bytes
            .checked_sub(arc.staged_shallow_bytes)
            .ok_or_else(|| invalid("wire map Arc units differ"))?;
        let one = height
            .checked_add(6)
            .and_then(|n| n.checked_mul(arc.staged_shallow_bytes))
            .and_then(|n| n.checked_add(value))
            .ok_or_else(|| invalid("wire map construction bound overflow"))?;
        Ok((
            one.checked_mul(count)
                .ok_or_else(|| invalid("wire map construction sum overflow"))?,
            one,
        ))
    }
    let maximum = connections
        .checked_mul(2)
        .and_then(|n| n.checked_add(graphs))
        .ok_or_else(|| invalid("wire constructor count overflow"))?
        .max(1);
    let height = (64 - maximum.leading_zeros() as u64)
        .checked_mul(2)
        .and_then(|n| n.checked_add(2))
        .ok_or_else(|| invalid("wire constructor height overflow"))?;
    let e = writes::<EdgeKey, EdgeLink>(connections, height)?;
    let inner = writes::<EdgeKey, ()>(
        connections
            .checked_mul(2)
            .ok_or_else(|| invalid("wire adjacency count overflow"))?,
        height,
    )?;
    let outer_count = connections
        .checked_add(routes)
        .and_then(|n| n.checked_mul(2))
        .ok_or_else(|| invalid("wire adjacency update count overflow"))?;
    let outer = writes::<PinKey, PinAdjacency>(outer_count, height)?;
    let r = writes::<PresentationId, WireRoute>(routes, height)?;
    let reverse = writes::<EdgeKey, PresentationId>(routes, height)?;
    let graph = writes::<GraphId, GraphWireState>(graphs, height)?;
    // WireRoute's borrowed native projection: fixed typed header/Vec descriptor,
    // each string allocation, and the points Vec's existing 4*inline+128 policy.
    let deep = if routes == 0 {
        0
    } else {
        node_budget::sum(&[
            strings
                .checked_mul(2)
                .ok_or_else(|| invalid("wire string bound overflow"))?,
            string_count
                .checked_mul(32)
                .ok_or_else(|| invalid("wire string headers overflow"))?,
            routes
                .checked_mul(std::mem::size_of::<WireRoute>() as u64 + 32 + 512)
                .ok_or_else(|| invalid("wire route header overflow"))?,
            points
                .checked_mul(4 * std::mem::size_of::<[f32; 2]>() as u64 + 128)
                .ok_or_else(|| invalid("wire route points overflow"))?,
        ])?
    };
    let staged = node_budget::sum(&[e.0, inner.0, outer.0, r.0, reverse.0, graph.0, deep])?;
    let edge_count =
        usize::try_from(connections).map_err(|_| invalid("wire edge count overflow"))?;
    let route_count = usize::try_from(routes).map_err(|_| invalid("wire route count overflow"))?;
    let graph_count = usize::try_from(graphs).map_err(|_| invalid("wire graph count overflow"))?;
    let final_root = node_budget::sum(&[
        node_budget::map::<EdgeKey, EdgeLink>(edge_count)?,
        node_budget::map::<EdgeKey, ()>(edge_count)?
            .checked_mul(2)
            .ok_or_else(|| invalid("wire adjacency retained overflow"))?,
        node_budget::map::<PinKey, PinAdjacency>(edge_count)?
            .checked_mul(2)
            .ok_or_else(|| invalid("wire pin retained overflow"))?,
        node_budget::map::<PresentationId, WireRoute>(route_count)?,
        node_budget::map::<EdgeKey, PresentationId>(route_count)?,
        node_budget::map::<GraphId, GraphWireState>(graph_count)?,
        deep,
        graphs
            .checked_mul(std::mem::size_of::<GraphWireState>() as u64 + 64)
            .ok_or_else(|| invalid("wire graph headers overflow"))?,
        std::mem::size_of::<ProgramWires>() as u64,
    ])?;
    // One nested adjacency update may simultaneously hold its old inner and
    // outer paths while the new root is assembled. Stage includes ALL writes;
    // resident includes only final roots plus that one bounded in-flight update.
    let path =
        e.1.max(inner.1)
            .max(outer.1)
            .max(r.1)
            .max(reverse.1)
            .max(graph.1);
    let resident = node_budget::sum(&[
        final_root,
        path.checked_mul(2)
            .ok_or_else(|| invalid("wire in-flight paths overflow"))?,
    ])?;
    Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
        work_units: staged
            .checked_mul(2)
            .ok_or_else(|| invalid("wire constructor work overflow"))?,
        staged_bytes: staged,
        resident_bytes: resident,
    })
}

#[derive(Clone)]
pub(super) struct LinkIter<'a> {
    state: &'a GraphWireState,
    next: Option<EdgeKey>,
    remaining: usize,
}
impl<'a> Iterator for LinkIter<'a> {
    type Item = &'a ConnectionData;
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let key = self.next?;
        let link = self
            .state
            .edges
            .get(&key)
            .expect("validated live edge link");
        self.next = link.next;
        self.remaining -= 1;
        Some(&link.edge)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}
impl ExactSizeIterator for LinkIter<'_> {}
impl std::iter::FusedIterator for LinkIter<'_> {}
#[derive(Clone)]
pub(super) enum ConnectionsIter<'a> {
    Program(LinkIter<'a>),
    Other(std::slice::Iter<'a, ConnectionData>),
}
impl<'a> Iterator for ConnectionsIter<'a> {
    type Item = &'a ConnectionData;
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Program(i) => i.next(),
            Self::Other(i) => i.next(),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Program(i) => i.size_hint(),
            Self::Other(i) => i.size_hint(),
        }
    }
}
impl ExactSizeIterator for ConnectionsIter<'_> {}
impl std::iter::FusedIterator for ConnectionsIter<'_> {}
#[derive(Clone)]
pub(super) enum RoutesIter<'a> {
    Program(blueprint_definition::author_collections::MapIter<'a, PresentationId, WireRoute>),
    Other(std::collections::btree_map::Iter<'a, PresentationId, WireRoute>),
}
impl<'a> Iterator for RoutesIter<'a> {
    type Item = (PresentationId, &'a WireRoute);
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Program(i) => i.next().map(|(id, r)| (*id, r)),
            Self::Other(i) => i.next().map(|(id, r)| (*id, r)),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Program(i) => i.size_hint(),
            Self::Other(i) => i.size_hint(),
        }
    }
}
impl ExactSizeIterator for RoutesIter<'_> {}
impl std::iter::FusedIterator for RoutesIter<'_> {}

#[cfg(test)]
#[path = "wire_state_tests.rs"]
mod tests;
