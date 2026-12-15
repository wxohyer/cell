//! Program-only current edge/route roots. B1 installs validated canonical data
//! and borrowed readers; it does not enable a new author producer or wire format.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
const ORDER_STEP: u64 = 1 << 32;
#[derive(Clone)]
pub(super) struct EdgeLink {
    // Nondecreasing acceleration hint only. Author order is the linked chain.
    order_hint: u64,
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
    nested_native: u64,
    pub edit_stats: CollectionEditStats,
    // Monotone maxima of real nested roots, reset by validated cold rebuilding.
    // Observation only: they never confer membership or author permission.
    max_adjacency_height: usize,
    max_adjacency_len: usize,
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
    #[cfg(test)]
    node_budget::record_json_output_work(count.0 as u64);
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
                        order_hint: (index as u64 + 1).saturating_mul(ORDER_STEP),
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
        state.nested_native = nested;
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
        self.max_adjacency_height = self.max_adjacency_height.max(adjacency.edges.height());
        self.max_adjacency_len = self.max_adjacency_len.max(adjacency.edges.len());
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
    pub(super) max_degree: usize,
    route_count: usize,
    point_count: usize,
    name_bytes: usize,
}
impl ProgramWires {
    pub(super) fn cold(definition: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let mut state = Self::default();
        for graph in &definition.graphs {
            let wires = GraphWireState::cold(&graph.data)?;
            state.max_degree = state.max_degree.max(wires.max_adjacency_len);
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
    pub(super) fn add_empty_graph(&mut self, id: GraphId) -> Result<(), ProjectCommandError> {
        if self.graphs.get(&id).is_some() {
            return Err(invalid("graph wire root already exists"));
        }
        let graph = GraphWireState::cold(&GraphData::default())?;
        self.retained_native = node_budget::sum(&[
            self.retained_native,
            graph.retained_native,
            node_budget::map::<GraphId, GraphWireState>(1)?,
        ])?;
        self.graphs = self.graphs.inserted(id, graph).0;
        Ok(())
    }
    pub(super) fn graph_if_present(&self, id: GraphId) -> Option<&GraphWireState> {
        self.graphs.get(&id)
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

fn put<K: Ord + Clone, V>(
    map: &mut PersistentAuthorMap<K, V>,
    key: K,
    value: V,
    stats: &mut CollectionEditStats,
) -> Result<(), ProjectCommandError> {
    let (next, work) = map.inserted(key, value);
    *map = next;
    *stats = stats
        .checked_add(work)
        .map_err(|_| invalid("wire collection work overflow"))?;
    Ok(())
}
fn remove<K: Ord + Clone, V>(
    map: &mut PersistentAuthorMap<K, V>,
    key: &K,
    stats: &mut CollectionEditStats,
) -> Result<(), ProjectCommandError> {
    let (next, work) = map.removed(key);
    *map = next;
    *stats = stats
        .checked_add(work)
        .map_err(|_| invalid("wire collection work overflow"))?;
    Ok(())
}
pub(super) fn route_exact(a: &WireRoute, b: &WireRoute) -> bool {
    a.id == b.id
        && a.name == b.name
        && a.connection == b.connection
        && a.points.len() == b.points.len()
        && a.points
            .iter()
            .zip(&b.points)
            .all(|(a, b)| a[0].to_bits() == b[0].to_bits() && a[1].to_bits() == b[1].to_bits())
}
impl GraphWireState {
    fn refresh_retained(&mut self) -> Result<(), ProjectCommandError> {
        self.retained_native = node_budget::sum(&[
            node_budget::map::<EdgeKey, EdgeLink>(self.edges.len())?,
            node_budget::map::<PinKey, PinAdjacency>(self.outgoing.len())?,
            node_budget::map::<PinKey, PinAdjacency>(self.incoming.len())?,
            self.nested_native,
            node_budget::map::<PresentationId, WireRoute>(self.routes.len())?,
            node_budget::map::<EdgeKey, PresentationId>(self.edge_route.len())?,
            self.route_native_bytes,
            std::mem::size_of::<Self>() as u64 + 64,
        ])?;
        Ok(())
    }
    pub(super) fn exact_contents(&self, other: &Self) -> bool {
        self.edges.len() == other.edges.len()
            && self.connections().eq(other.connections())
            && self.routes.len() == other.routes.len()
            && self
                .routes
                .iter()
                .zip(other.routes.iter())
                .all(|((a, x), (b, y))| a == b && route_exact(x, y))
    }
    /// Every internal wire has one pin on either side of the selection.
    /// Visit the cheaper side so selecting a hub and one leaf need not scan
    /// all consumers. The caller filters endpoints or passes them to layout.
    pub(super) fn selection_edges<'a>(
        &'a self,
        pins: impl Iterator<Item = PinKey> + Clone + 'a,
    ) -> impl Iterator<Item = &'a EdgeLink> + 'a {
        let degree = |index: &PersistentAuthorMap<PinKey, PinAdjacency>| {
            pins.clone()
                .filter_map(|pin| index.get(&pin))
                .map(|adj| adj.edges.len())
                .sum::<usize>()
        };
        let index = if degree(&self.outgoing) <= degree(&self.incoming) {
            &self.outgoing
        } else {
            &self.incoming
        };
        pins.filter_map(move |pin| index.get(&pin))
            .flat_map(|adj| adj.edges.iter())
            .map(move |(key, _)| self.edges.get(key).expect("indexed selection edge"))
    }

    pub(super) fn internal_connections(
        &self,
        nodes: &[NodeData],
        selected: &BTreeSet<NodeId>,
    ) -> Vec<ConnectionData> {
        let pins = nodes
            .iter()
            .flat_map(|n| n.pins.iter().map(move |pin| (n.id, *pin)));
        let internal =
            |e: &ConnectionData| selected.contains(&e.from_node) && selected.contains(&e.to_node);
        let mut links: Vec<_> = self
            .selection_edges(pins)
            .filter(|l| internal(&l.edge))
            .collect();
        links.sort_unstable_by_key(|link| link.order_hint);
        // Repeated restoration into one gap can exhaust its integer space.
        // Never let a hint or page key decide a tie in persisted author order.
        if links
            .windows(2)
            .any(|pair| pair[0].order_hint == pair[1].order_hint)
        {
            return self
                .connections()
                .filter(|edge| internal(edge))
                .cloned()
                .collect();
        }
        links.into_iter().map(|link| link.edge.clone()).collect()
    }

    pub(super) fn has_pin(&self, node: NodeId, pin: BlueprintPinId) -> bool {
        self.outgoing
            .get(&(node, pin))
            .is_some_and(|a| !a.edges.is_empty())
            || self
                .incoming
                .get(&(node, pin))
                .is_some_and(|a| !a.edges.is_empty())
    }
    fn pin_edge(
        &mut self,
        pin: PinKey,
        key: EdgeKey,
        out: bool,
        adding: bool,
    ) -> Result<(), ProjectCommandError> {
        let table = if out {
            &mut self.outgoing
        } else {
            &mut self.incoming
        };
        let mut adjacency = table.get(&pin).cloned().unwrap_or_default();
        if adjacency.edges.get(&key).is_some() == adding {
            return Err(invalid("wire adjacency membership differs"));
        }
        let before = node_budget::map::<EdgeKey, ()>(adjacency.edges.len())?;
        if adding {
            put(&mut adjacency.edges, key, (), &mut self.edit_stats)?;
        } else {
            remove(&mut adjacency.edges, &key, &mut self.edit_stats)?;
        }
        self.max_adjacency_height = self.max_adjacency_height.max(adjacency.edges.height());
        self.max_adjacency_len = self.max_adjacency_len.max(adjacency.edges.len());
        let after = node_budget::map::<EdgeKey, ()>(adjacency.edges.len())?;
        self.nested_native = self
            .nested_native
            .checked_sub(before)
            .and_then(|n| n.checked_add(after))
            .ok_or_else(|| invalid("wire nested native overflow"))?;
        if adjacency.edges.is_empty() {
            if adjacency.route_count != 0 {
                return Err(invalid("wire adjacency still owns routes"));
            }
            remove(table, &pin, &mut self.edit_stats)?;
        } else {
            put(table, pin, adjacency, &mut self.edit_stats)?;
        }
        Ok(())
    }
    fn route_aggregate(
        &mut self,
        pin: PinKey,
        native: u64,
        encoded: usize,
        out: bool,
        adding: bool,
    ) -> Result<(), ProjectCommandError> {
        let table = if out {
            &mut self.outgoing
        } else {
            &mut self.incoming
        };
        let mut adjacency = table
            .get(&pin)
            .cloned()
            .ok_or_else(|| invalid("route adjacency missing"))?;
        if adding {
            adjacency.route_count = adjacency
                .route_count
                .checked_add(1)
                .ok_or_else(|| invalid("route count overflow"))?;
            adjacency.route_native_bytes =
                node_budget::sum(&[adjacency.route_native_bytes, native])?;
            adjacency.route_encoded_bytes = adjacency
                .route_encoded_bytes
                .checked_add(encoded)
                .ok_or_else(|| invalid("route bytes overflow"))?;
        } else {
            adjacency.route_count = adjacency
                .route_count
                .checked_sub(1)
                .ok_or_else(|| invalid("route count underflow"))?;
            adjacency.route_native_bytes = adjacency
                .route_native_bytes
                .checked_sub(native)
                .ok_or_else(|| invalid("route native underflow"))?;
            adjacency.route_encoded_bytes = adjacency
                .route_encoded_bytes
                .checked_sub(encoded)
                .ok_or_else(|| invalid("route bytes underflow"))?;
        }
        put(table, pin, adjacency, &mut self.edit_stats)
    }
    pub(super) fn remove_route(&mut self, expected: &WireRoute) -> Result<(), ProjectCommandError> {
        let actual = self
            .routes
            .get(&expected.id)
            .ok_or_else(|| invalid("removed route missing"))?;
        if !route_exact(actual, expected) {
            return Err(invalid("removed route before image differs"));
        }
        let key = EdgeKey::from(&expected.connection);
        if self.edge_route.get(&key) != Some(&expected.id) {
            return Err(invalid("route reverse index differs"));
        }
        let native = node_budget::native(expected, true)?;
        let encoded = route_encoded_len(expected)?;
        self.route_aggregate((key.from_node, key.from_pin), native, encoded, true, false)?;
        self.route_aggregate((key.to_node, key.to_pin), native, encoded, false, false)?;
        remove(&mut self.routes, &expected.id, &mut self.edit_stats)?;
        remove(&mut self.edge_route, &key, &mut self.edit_stats)?;
        self.route_points = self
            .route_points
            .checked_sub(expected.points.len())
            .ok_or_else(|| invalid("route points underflow"))?;
        self.presentation_text_bytes = self
            .presentation_text_bytes
            .checked_sub(expected.name.as_ref().map_or(0, String::len))
            .ok_or_else(|| invalid("route text underflow"))?;
        self.route_native_bytes = self
            .route_native_bytes
            .checked_sub(native)
            .ok_or_else(|| invalid("route native underflow"))?;
        self.route_encoded_bytes = self
            .route_encoded_bytes
            .checked_sub(encoded)
            .ok_or_else(|| invalid("route bytes underflow"))?;
        self.refresh_retained()
    }
    pub(super) fn insert_route(&mut self, route: &WireRoute) -> Result<(), ProjectCommandError> {
        let key = EdgeKey::from(&route.connection);
        if self.routes.get(&route.id).is_some()
            || self.edge_route.get(&key).is_some()
            || self.edges.get(&key).is_none()
        {
            return Err(invalid("restored route membership differs"));
        }
        let native = node_budget::native(route, true)?;
        let encoded = route_encoded_len(route)?;
        self.route_aggregate((key.from_node, key.from_pin), native, encoded, true, true)?;
        self.route_aggregate((key.to_node, key.to_pin), native, encoded, false, true)?;
        put(
            &mut self.routes,
            route.id,
            route.clone(),
            &mut self.edit_stats,
        )?;
        put(&mut self.edge_route, key, route.id, &mut self.edit_stats)?;
        self.route_points = self
            .route_points
            .checked_add(route.points.len())
            .ok_or_else(|| invalid("route points overflow"))?;
        self.presentation_text_bytes = self
            .presentation_text_bytes
            .checked_add(route.name.as_ref().map_or(0, String::len))
            .ok_or_else(|| invalid("route text overflow"))?;
        self.route_native_bytes = node_budget::sum(&[self.route_native_bytes, native])?;
        self.route_encoded_bytes = self
            .route_encoded_bytes
            .checked_add(encoded)
            .ok_or_else(|| invalid("route bytes overflow"))?;
        self.refresh_retained()
    }
    pub(super) fn remove_edge(&mut self, key: EdgeKey) -> Result<(), ProjectCommandError> {
        let link = self
            .edges
            .get(&key)
            .cloned()
            .ok_or_else(|| invalid("removed edge missing"))?;
        if self.edge_route.get(&key).is_some() {
            return Err(invalid("remove route before its edge"));
        }
        if let Some(previous) = link.previous {
            let mut left = self
                .edges
                .get(&previous)
                .cloned()
                .ok_or_else(|| invalid("left edge missing"))?;
            if left.next != Some(key) {
                return Err(invalid("left edge link differs"));
            }
            left.next = link.next;
            put(&mut self.edges, previous, left, &mut self.edit_stats)?;
        } else {
            if self.head != Some(key) {
                return Err(invalid("edge head differs"));
            }
            self.head = link.next;
        }
        if let Some(next) = link.next {
            let mut right = self
                .edges
                .get(&next)
                .cloned()
                .ok_or_else(|| invalid("right edge missing"))?;
            if right.previous != Some(key) {
                return Err(invalid("right edge link differs"));
            }
            right.previous = link.previous;
            put(&mut self.edges, next, right, &mut self.edit_stats)?;
        } else {
            if self.tail != Some(key) {
                return Err(invalid("edge tail differs"));
            }
            self.tail = link.previous;
        }
        self.pin_edge((key.from_node, key.from_pin), key, true, false)?;
        self.pin_edge((key.to_node, key.to_pin), key, false, false)?;
        remove(&mut self.edges, &key, &mut self.edit_stats)?;
        self.refresh_retained()
    }
    pub(super) fn insert_between(
        &mut self,
        edge: &ConnectionData,
        previous: Option<EdgeKey>,
        next: Option<EdgeKey>,
    ) -> Result<(), ProjectCommandError> {
        let key = EdgeKey::from(edge);
        if self.edges.get(&key).is_some() {
            return Err(invalid("inserted edge already present"));
        }
        if previous.map_or(self.head != next, |p| {
            self.edges.get(&p).is_none_or(|l| l.next != next)
        }) || next.map_or(self.tail != previous, |n| {
            self.edges.get(&n).is_none_or(|l| l.previous != previous)
        }) {
            return Err(invalid("surviving wire anchors are not adjacent"));
        }
        let left = previous.map_or(0, |key| self.edges.get(&key).unwrap().order_hint);
        let order_hint = match next {
            Some(key) => left.midpoint(self.edges.get(&key).unwrap().order_hint),
            None => left.saturating_add(ORDER_STEP),
        };
        if let Some(previous) = previous {
            let mut link = self.edges.get(&previous).unwrap().clone();
            link.next = Some(key);
            put(&mut self.edges, previous, link, &mut self.edit_stats)?;
        } else {
            self.head = Some(key);
        }
        if let Some(next) = next {
            let mut link = self.edges.get(&next).unwrap().clone();
            link.previous = Some(key);
            put(&mut self.edges, next, link, &mut self.edit_stats)?;
        } else {
            self.tail = Some(key);
        }
        put(
            &mut self.edges,
            key,
            EdgeLink {
                order_hint,
                edge: edge.clone(),
                previous,
                next,
            },
            &mut self.edit_stats,
        )?;
        self.pin_edge((key.from_node, key.from_pin), key, true, true)?;
        self.pin_edge((key.to_node, key.to_pin), key, false, true)?;
        self.refresh_retained()
    }
}
impl ProgramWires {
    pub(super) fn edge_count(&self) -> usize {
        self.edge_count
    }
    pub(super) fn replacing(
        &self,
        graph: GraphId,
        wires: GraphWireState,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        let before = self.graph(graph);
        let mut next = self.clone();
        next.max_degree = next.max_degree.max(wires.max_adjacency_len);
        next.retained_native = next
            .retained_native
            .checked_sub(before.retained_native)
            .and_then(|n| n.checked_add(wires.retained_native))
            .ok_or_else(|| invalid("wire root native overflow"))?;
        next.edge_count = next
            .edge_count
            .checked_sub(before.edges.len())
            .and_then(|n| n.checked_add(wires.edges.len()))
            .ok_or_else(|| invalid("wire root edges overflow"))?;
        next.route_count = next
            .route_count
            .checked_sub(before.routes.len())
            .and_then(|n| n.checked_add(wires.routes.len()))
            .ok_or_else(|| invalid("wire root routes overflow"))?;
        next.point_count = next
            .point_count
            .checked_sub(before.route_points)
            .and_then(|n| n.checked_add(wires.route_points))
            .ok_or_else(|| invalid("wire root points overflow"))?;
        next.name_bytes = next
            .name_bytes
            .checked_sub(before.presentation_text_bytes)
            .and_then(|n| n.checked_add(wires.presentation_text_bytes))
            .ok_or_else(|| invalid("wire root names overflow"))?;
        let (graphs, work) = next.graphs.inserted(graph, wires);
        next.graphs = graphs;
        Ok((next, work))
    }
    pub(super) fn exact_contents(&self, other: &Self) -> bool {
        self.shares_root(other)
            || (self.graphs.len() == other.graphs.len()
                && self
                    .graphs
                    .iter()
                    .zip(other.graphs.iter())
                    .all(|((a, x), (b, y))| a == b && x.exact_contents(y)))
    }
}

/// Owner-supplied shallow Arc units, real cached height/cardinality, and the
/// AVL invariant bound every path without constructing a fake collection.
/// Deep K/V allocations are separately charged by the wire DTO projection.
pub(super) fn map_operations_upper<K, V>(
    map: &PersistentAuthorMap<K, V>,
    inserts: usize,
    replaces: usize,
    removes: usize,
) -> Result<blueprint_definition::author_collections::CollectionAllocationUpper, ProjectCommandError>
{
    map_operations_at::<K, V>(map.height(), map.len(), inserts, replaces, removes)
}
pub(super) fn map_operations_at<K, V>(
    height: usize,
    len: usize,
    inserts: usize,
    replaces: usize,
    removes: usize,
) -> Result<blueprint_definition::author_collections::CollectionAllocationUpper, ProjectCommandError>
{
    PersistentAuthorMap::<K, V>::operations_at_upper(height, len, inserts, replaces, removes)
        .map_err(|_| invalid("map allocation upper overflow"))
}
pub(super) fn map_edit_upper<K, V>(
    map: &PersistentAuthorMap<K, V>,
    updates: usize,
) -> Result<blueprint_definition::author_collections::CollectionAllocationUpper, ProjectCommandError>
{
    // Unknown live reference counts may insert, replace or remove the same key.
    // Sum the two alternative allocation paths conservatively, never assume
    // known-present replacement from a Pin inventory alone.
    map_operations_upper(map, updates, 0, updates)
}
impl GraphWireState {
    pub(super) fn patch_paths_upper(
        &self,
        removed: usize,
        routes: usize,
        inserted: usize,
        reverse: bool,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        use blueprint_definition::author_collections::CollectionAllocationUpper as Upper;
        let (add, drop) = if reverse {
            (removed, inserted)
        } else {
            (inserted, removed)
        };
        let edits = add
            .checked_add(drop)
            .ok_or_else(|| invalid("wire edit count overflow"))?;
        let mut total = Upper::default();
        let mut append =
            |u: Result<Upper, ProjectCommandError>| -> Result<(), ProjectCommandError> {
                total = total
                    .checked_add(u?)
                    .map_err(|_| invalid("wire path upper overflow"))?;
                Ok(())
            };
        append(map_operations_upper(
            &self.edges,
            add,
            edits
                .checked_mul(2)
                .ok_or_else(|| invalid("wire neighbor count overflow"))?,
            drop,
        ))?;
        let (route_add, route_drop) = if reverse { (routes, 0) } else { (0, routes) };
        append(map_operations_upper(&self.routes, route_add, 0, route_drop))?;
        append(map_operations_upper(
            &self.edge_route,
            route_add,
            0,
            route_drop,
        ))?;
        for outer in [&self.outgoing, &self.incoming] {
            // An affected Pin may become empty and disappear, remain present,
            // or be restored. Route aggregate replacements touch the same map.
            append(map_edit_upper(
                outer,
                edits
                    .checked_add(routes)
                    .ok_or_else(|| invalid("wire outer update overflow"))?,
            ))?;
            append(map_operations_at::<EdgeKey, ()>(
                self.max_adjacency_height,
                self.max_adjacency_len,
                add,
                0,
                drop,
            ))?;
        }
        Ok(total)
    }
}
impl ProgramWires {
    pub(super) fn graph_path_upper(
        &self,
        graph: GraphId,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        self.graphs
            .replace_value_upper(&graph)
            .map_err(|_| invalid("wire graph root replacement invalid"))
    }
}
