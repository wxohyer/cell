//! Current-record access for compound Definition plans. An owning producer
//! must bind its complete original request and validate the composed host.
//! A DeclValue is a single typed row and cannot replace a Definition or graph.
use super::*;
use definition_declarations::{DeclEdit, DeclKey as K, DeclValue as V};
use definition_headers::{Headers, Row};
use ordered_members::OrderedMembers;
use wire_state::EdgeKey;

fn edge(graph: GraphId, k: EdgeKey) -> K {
    K::Wire(graph, k.from_node, k.from_pin, k.to_node, k.to_pin)
}
fn edge_key(a: NodeId, b: BlueprintPinId, c: NodeId, d: BlueprintPinId) -> EdgeKey {
    EdgeKey {
        from_node: a,
        from_pin: b,
        to_node: c,
        to_pin: d,
    }
}
impl Working {
    fn headers(&self) -> Result<&Headers, ProjectCommandError> {
        self.headers
            .as_deref()
            .ok_or_else(|| invalid("current Definition headers unavailable"))
    }
    pub(super) fn declaration(&self, key: &K) -> Result<Option<V>, ProjectCommandError> {
        let base = self.base.document.definition();
        Ok(match *key {
            K::LibraryImport(id) => self.headers()?
                .library_imports
                .get(&id)
                .map(|r| V::LibraryImport(r.read(&base.library_imports).clone())),
            K::Route(g, id) => self
                .wires
                .as_ref()
                .and_then(|w| w.graph_if_present(g))
                .and_then(|w| w.routes.get(&id))
                .cloned()
                .map(V::Route),
            K::Group(g, id) => self
                .groups
                .get(&g)
                .and_then(|m| m.get(&id))
                .cloned()
                .map(V::Group),
            K::Comment(g, id) => self.headers()?
                .graphs
                .get(&g)
                .and_then(|_| self.current_members.comments(g).get(&id))
                .cloned()
                .map(V::Comment),
            K::GroupPins(g, id) => self.headers()?
                .graphs
                .get(&g)
                .and_then(|_| self.current_members.group_pins(g).get(&id))
                .cloned()
                .map(V::GroupPins),
            K::Graph(id) => self.headers()?.graphs.get(&id).map(|h| V::Graph {
                name: h
                    .name
                    .as_deref()
                    .or_else(|| h.source.map(|i| base.graphs[i].name.as_str()))
                    .expect("current graph name")
                    .to_owned(),
            }),
            K::Local(graph, id) => self.headers()?.graphs.get(&graph).and_then(|h| {
                let source = h
                    .source
                    .map_or(&[][..], |i| base.graphs[i].locals.as_slice());
                h.locals.get(&id).map(|v| V::Local(v.read(source).clone()))
            }),
            K::Binding(id) => self.headers()?
                .bindings
                .get(&id)
                .map(|v| V::Binding(v.read(&base.bindings).clone())),
            K::MainEventGraph => self
                .current_members
                .main_event_graph()
                .map(V::MainEventGraph),
            K::Interface(id) => self.interfaces.get(&id).cloned().map(V::Interface),
            K::Variable(id) => self.variables.get(&id).cloned().map(V::Variable),
            K::Event(id) => self.current_members.event(id).cloned().map(V::Event),
            K::Handler(id) => self.current_members.handler(id).cloned().map(V::Handler),
            K::Node(g, id) => self
                .node_tables
                .get(&g)
                .and_then(|m| m.get(&id))
                .map(|row| V::Node {
                    node: row.node.as_ref().clone(),
                    presentation: row.presentation.clone(),
                }),
            K::Wire(g, a, b, c, d) => self
                .wires
                .as_ref()
                .and_then(|w| w.graph_if_present(g))
                .and_then(|w| w.edges.get(&edge_key(a, b, c, d)))
                .map(|link| V::Wire(link.edge.clone())),
        })
    }
    pub(super) fn declaration_neighbors(
        &self,
        key: &K,
    ) -> Result<(Option<K>, Option<K>), ProjectCommandError> {
        fn neighbors<I: Copy + Ord, T: Clone>(
            members: &OrderedMembers<I, T>,
            id: I,
            wrap: impl Fn(I) -> K,
        ) -> Result<(Option<K>, Option<K>), ProjectCommandError> {
            if members.get(&id).is_none() {
                return Err(invalid("current declaration slot absent"));
            }
            Ok((
                members.previous(&id).copied().flatten().map(&wrap),
                members.next(&id).copied().flatten().map(wrap),
            ))
        }
        match *key {
            K::LibraryImport(id) => neighbors(&self.headers()?.library_imports, id, K::LibraryImport),
            K::Graph(id) => neighbors(&self.headers()?.graphs, id, K::Graph),
            K::Binding(id) => neighbors(&self.headers()?.bindings, id, K::Binding),
            K::Local(g, id) => neighbors(
                &self.headers()?.graphs
                    .get(&g)
                    .ok_or_else(|| invalid("local graph absent"))?
                    .locals,
                id,
                |id| K::Local(g, id),
            ),
            K::Interface(id) => neighbors(&self.interfaces.values, id, K::Interface),
            K::Variable(id) => neighbors(&self.variables.values, id, K::Variable),
            K::Event(id) => neighbors(self.current_members.event_members(), id, K::Event),
            K::Handler(id) => neighbors(self.current_members.handler_members(), id, K::Handler),
            K::Node(g, id) => neighbors(
                self.node_tables
                    .get(&g)
                    .ok_or_else(|| invalid("node graph absent"))?,
                id,
                |id| K::Node(g, id),
            ),
            K::Wire(g, a, b, c, d) => {
                let w = self
                    .wires
                    .as_ref()
                    .and_then(|w| w.graph_if_present(g))
                    .and_then(|w| w.edges.get(&edge_key(a, b, c, d)))
                    .ok_or_else(|| invalid("wire absent"))?;
                Ok((w.previous.map(|k| edge(g, k)), w.next.map(|k| edge(g, k))))
            }
            K::MainEventGraph | K::Route(..) | K::Group(..) | K::GroupPins(..) | K::Comment(..) => {
                Ok((None, None))
            }
        }
    }
    pub(super) fn declaration_tail(&self, key: &K) -> Result<Option<K>, ProjectCommandError> {
        Ok(match *key {
            K::LibraryImport(_) => self.headers()?.library_imports.tail().map(K::LibraryImport),
            K::Graph(_) => self.headers()?.graphs.tail().map(K::Graph),
            K::Binding(_) => self.headers()?.bindings.tail().map(K::Binding),
            K::Local(g, _) => self.headers()?
                .graphs
                .get(&g)
                .ok_or_else(|| invalid("local graph absent"))?
                .locals
                .tail()
                .map(|id| K::Local(g, id)),
            K::Interface(_) => self.interfaces.values.tail().map(K::Interface),
            K::Variable(_) => self.variables.values.tail().map(K::Variable),
            K::Event(_) => self.current_members.event_members().tail().map(K::Event),
            K::Handler(_) => self
                .current_members
                .handler_members()
                .tail()
                .map(K::Handler),
            K::Node(g, _) => self
                .node_tables
                .get(&g)
                .ok_or_else(|| invalid("node graph absent"))?
                .tail()
                .map(|id| K::Node(g, id)),
            K::Wire(g, ..) => self
                .wires
                .as_ref()
                .and_then(|w| w.graph_if_present(g))
                .ok_or_else(|| invalid("wire graph absent"))?
                .tail
                .map(|k| edge(g, k)),
            K::MainEventGraph | K::Route(..) | K::Group(..) | K::GroupPins(..) | K::Comment(..) => {
                None
            }
        })
    }
}

pub(super) fn anchors<I>(
    edit: &DeclEdit,
    parse: impl Fn(K) -> Option<I>,
) -> Result<(Option<I>, Option<I>), ProjectCommandError> {
    let one = |key: Option<K>| {
        key.map(|k| parse(k).ok_or_else(|| invalid("foreign declaration order anchor")))
            .transpose()
    };
    Ok((one(edit.previous)?, one(edit.next)?))
}

pub(super) fn selector<T>(
    f: impl for<'a> Fn(&'a V) -> Option<&'a T>,
) -> impl for<'a> Fn(&'a V) -> Option<&'a T> {
    f
}
pub(super) fn requested<'a, T>(
    value: Option<&'a V>,
    row: impl Fn(&'a V) -> Option<&'a T>,
) -> Result<Option<&'a T>, ProjectCommandError> {
    value
        .map(|v| row(v).ok_or_else(|| invalid("declaration payload/identity differs")))
        .transpose()
}

pub(super) fn update_row<I: Copy + Ord, T: Clone + PartialEq + Serialize>(
    rows: &OrderedMembers<I, Row<T>>,
    id: I,
    source: &[T],
    before: Option<&T>,
    after: Option<&T>,
    previous: Option<I>,
    next: Option<I>,
) -> Result<OrderedMembers<I, Row<T>>, ProjectCommandError> {
    let old = rows.get(&id);
    if old.is_none()
        && let (Some(retired), Some(after)) = (rows.known(&id), after)
        && !exact_json_eq(retired.read(source), after)
    {
        return Err(invalid(
            "restored declaration differs from its retired exact payload",
        ));
    }
    let new = after.map(|value| {
        if let Some(known) = rows
            .known(&id)
            .filter(|r| exact_json_eq(r.read(source), value))
        {
            known.clone()
        } else {
            Arc::new(Row::Authored(Arc::new(value.clone())))
        }
    });
    let budget = MemberBudget::UNRESTRICTED;
    match (old, before, new) {
        (None, None, Some(v)) => rows.insert_between(id, v, previous, next, budget),
        (Some(old), Some(_), Some(v)) => rows.replace_exact(&id, old, v, budget),
        (Some(old), Some(_), None) => rows.retire_exact(&id, old, budget),
        _ => return Err(invalid("declaration expected live slot differs")),
    }
    .map(|v| v.0)
    .map_err(|_| invalid("declaration slot/value/anchors differ"))
}

/// Change in pretty-encoded size of a record inside an always-present array.
pub(super) fn array_bytes<T: Serialize>(
    before: Option<&T>,
    after: Option<&T>,
    count: usize,
    indent: usize,
) -> i128 {
    let record = |row: &T| pretty_record_contribution(row, indent) as i128;
    match (before, after) {
        (Some(a), Some(b)) => record(b) - record(a),
        (None, Some(b)) => record(b) + if count == 0 { 2 * indent } else { indent + 2 } as i128,
        (Some(a), None) => -record(a) - if count == 1 { 2 * indent } else { indent + 2 } as i128,
        _ => 0,
    }
}
fn adjusted(value: usize, delta: i128, max: usize) -> Result<usize, ProjectCommandError> {
    usize::try_from(value as i128 + delta)
        .ok()
        .filter(|v| *v <= max)
        .ok_or_else(|| invalid("current Definition count/size exceeds limits"))
}

impl Working {
    pub(super) fn install_declaration(
        &mut self,
        edit: &DeclEdit,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        let (old, new) = if reverse {
            (&edit.after, &edit.before)
        } else {
            (&edit.before, &edit.after)
        };
        if !exact_json_eq(&self.declaration(&edit.key)?, old) || exact_json_eq(old, new) {
            return Err(invalid(
                "current declaration record differs or edit is empty",
            ));
        }
        if old.is_some() && self.declaration_neighbors(&edit.key)? != (edit.previous, edit.next) {
            return Err(invalid("current declaration order differs"));
        }
        let before = old.as_ref();
        let after = new.as_ref();
        // Name-index and declaration payloads stay resident when the ordered
        // member is retired. Restoration of the retained value adds no new
        // payload extent; a genuinely new slot acquires its own record.
        let original_known = self.known_declaration_identity(edit.key)?;
        let declaration_native = |v: Option<&V>| match v {
            Some(V::Variable(row)) => node_budget::variable_native(row),
            Some(V::Interface(row)) => node_budget::interface_native(row),
            _ => Ok(0),
        };
        let aux_change = if matches!(edit.key, K::Variable(_) | K::Interface(_)) {
            match (before, after) {
                (Some(_), Some(_)) => {
                    declaration_native(after)? as i128 - declaration_native(before)? as i128
                }
                (None, Some(_)) if !original_known => declaration_native(after)? as i128 + 1024,
                _ => 0,
            }
        } else {
            0
        };
        let bytes = match edit.key {
            K::LibraryImport(id) => self.install_library_import(id, edit, before, after)?,
            K::Route(g, id) | K::Group(g, id) | K::Comment(g, id) | K::GroupPins(g, id) => {
                self.install_presentation_record(g, id, edit, before, after)?
            }
            K::Variable(id) => {
                let get = selector(|v: &V| {
                    if let V::Variable(x) = v
                        && x.id == id
                    {
                        Some(x)
                    } else {
                        None
                    }
                });
                let (a, b) = (requested(before, &get)?, requested(after, get)?);
                let (left, right) = anchors(edit, |k| {
                    if let K::Variable(i) = k {
                        Some(i)
                    } else {
                        None
                    }
                })?;
                let delta = array_bytes(a, b, self.variables.len(), 10);
                self.variables = self.variables.change_membership(id, a, b, left, right)?;
                delta
            }
            K::Interface(id) => {
                let get = selector(|v: &V| {
                    if let V::Interface(x) = v
                        && x.id == id
                    {
                        Some(x)
                    } else {
                        None
                    }
                });
                let (a, b) = (requested(before, &get)?, requested(after, get)?);
                let (left, right) = anchors(edit, |k| {
                    if let K::Interface(i) = k {
                        Some(i)
                    } else {
                        None
                    }
                })?;
                let delta = array_bytes(a, b, self.interfaces.len(), 10);
                self.interfaces = self.interfaces.change_membership(id, a, b, left, right)?;
                delta
            }
            K::Local(g, id) => {
                let get = selector(|v: &V| {
                    if let V::Local(x) = v
                        && x.id == id
                    {
                        Some(x)
                    } else {
                        None
                    }
                });
                let (a, b) = (requested(before, &get)?, requested(after, get)?);
                let (left, right) = anchors(edit, |k| {
                    if let K::Local(scope, i) = k
                        && scope == g
                    {
                        Some(i)
                    } else {
                        None
                    }
                })?;
                let h = self.headers()?;
                let header = h
                    .graphs
                    .get(&g)
                    .ok_or_else(|| invalid("local graph absent"))?;
                let original = header.source.map_or(&[][..], |i| {
                    self.base.document.definition().graphs[i].locals.as_slice()
                });
                let count = header.locals.len();
                let mut delta = array_bytes(a, b, count, 14);
                // locals is omitted when empty. A nonempty array also brings
                // its key, separator, brackets and indentation into the graph.
                let field = 12 + 1 + 2 + 2 + 1 + "\"locals\"".len();
                if a.is_none() && count == 0 {
                    delta += field as i128;
                }
                if b.is_none() && count == 1 {
                    delta -= field as i128;
                }
                let mut next = header.clone();
                next.locals = update_row(&header.locals, id, original, a, b, left, right)?;
                if a.map(|v| v.name.as_str()) != b.map(|v| v.name.as_str()) {
                    if let Some(old) = a {
                        let (resident, current) = next
                            .local_names
                            .get_key_value_borrowed(old.name.as_str())
                            .ok_or_else(|| invalid("local name source absent"))?;
                        if *current != id {
                            return Err(invalid("local name identity differs"));
                        }
                        next.local_names = next.local_names.removed(resident).0;
                    }
                    if let Some(new) = b {
                        if next
                            .local_names
                            .get_key_value_borrowed(new.name.as_str())
                            .is_some()
                        {
                            return Err(invalid("current graph already contains this local name"));
                        }
                        next.local_names = next
                            .local_names
                            .inserted(Arc::from(new.name.as_str()), id)
                            .0;
                    }
                }
                let graphs = h
                    .graphs
                    .replace_exact(&g, header, Arc::new(next), MemberBudget::UNRESTRICTED)
                    .map_err(|_| invalid("current local owner differs"))?
                    .0;
                Arc::make_mut(self.headers.as_mut().expect("indexed headers")).graphs = graphs;
                delta
            }
            K::Binding(id) => {
                let get = selector(|v: &V| {
                    if let V::Binding(x) = v
                        && x.id == id
                    {
                        Some(x)
                    } else {
                        None
                    }
                });
                let (a, b) = (requested(before, &get)?, requested(after, get)?);
                let (left, right) =
                    anchors(edit, |k| if let K::Binding(i) = k { Some(i) } else { None })?;
                let h = self.headers()?;
                let delta = array_bytes(a, b, h.bindings.len(), 10);
                let rows = update_row(
                    &h.bindings,
                    id,
                    &self.base.document.definition().bindings,
                    a,
                    b,
                    left,
                    right,
                )?;
                Arc::make_mut(self.headers.as_mut().expect("indexed headers")).bindings = rows;
                delta
            }
            K::Graph(id) => self.install_graph_header(id, edit, before, after)?,
            K::MainEventGraph => {
                let get = selector(|v: &V| {
                    if let V::MainEventGraph(id) = v {
                        Some(id)
                    } else {
                        None
                    }
                });
                let (a, b) = (
                    requested(before, &get)?.copied(),
                    requested(after, get)?.copied(),
                );
                if edit.previous.is_some()
                    || edit.next.is_some()
                    || b.is_some_and(|id| self.current_decl_graph(id).is_err())
                {
                    return Err(invalid("main graph identity/order differs"));
                }
                self.current_members.set_main_event_graph(b);
                // Optional object field at indent 8. Both values are fixed-width IDs.
                let cost = (8
                    + 1
                    + 1
                    + 2
                    + "\"main_event_graph\"".len()
                    + json_len(&a.or(b).expect("nonempty graph edit")))
                    as i128;
                (i128::from(b.is_some()) - i128::from(a.is_some())) * cost
            }
            K::Event(id) => {
                let get = selector(|v: &V| {
                    if let V::Event(x) = v
                        && x.id == id
                    {
                        Some(x)
                    } else {
                        None
                    }
                });
                let (a, b) = (requested(before, &get)?, requested(after, get)?);
                let (left, right) =
                    anchors(edit, |k| if let K::Event(i) = k { Some(i) } else { None })?;
                let delta = array_bytes(a, b, self.current_members.events_len(), 10);
                if let Some(g) = self.current_members.main_event_graph() {
                    self.node_indexes = Some(self.indexes().attachment_references(
                        g,
                        a.and_then(|e| e.entry),
                        b.and_then(|e| e.entry),
                    )?);
                }
                self.current_members.edit_event(id, a, b, left, right)?;
                delta
            }
            K::Handler(id) => {
                let get = selector(|v: &V| {
                    if let V::Handler(x) = v
                        && x.id == id
                    {
                        Some(x)
                    } else {
                        None
                    }
                });
                let (a, b) = (requested(before, &get)?, requested(after, get)?);
                let (left, right) =
                    anchors(edit, |k| if let K::Handler(i) = k { Some(i) } else { None })?;
                let delta = array_bytes(a, b, self.current_members.handlers_len(), 10);
                for (row, adding) in [(a, false), (b, true)] {
                    if let Some(r) = row {
                        self.node_indexes = Some(self.indexes().attachment_references(
                            r.graph,
                            (!adding).then_some(r.entry),
                            adding.then_some(r.entry),
                        )?);
                    }
                }
                self.current_members.edit_handler(id, a, b, left, right)?;
                delta
            }
            K::Node(g, id) => self.install_declaration_node(g, id, edit, before, after)?,
            K::Wire(g, a, b, c, d) => {
                self.install_declaration_wire(g, edge_key(a, b, c, d), edit, before, after)?
            }
        };
        self.aux_native = u64::try_from(self.aux_native as i128 + aux_change)
            .map_err(|_| invalid("current declaration native total overflow"))?;
        if self.headers.is_some() {
            self.update_declaration_metadata(edit.key, before, after)?;
        }
        self.encoded_upper_bound = adjusted(self.encoded_upper_bound, bytes, MAX_BODY_BYTES)?;
        self.refresh_retained_native()
    }
}
impl Working {
    fn current_decl_graph(&self, g: GraphId) -> Result<(), ProjectCommandError> {
        self.node_tables
            .get(&g)
            .map(|_| ())
            .ok_or_else(|| invalid("current graph absent"))
    }
    fn install_graph_header(
        &mut self,
        id: GraphId,
        edit: &DeclEdit,
        before: Option<&V>,
        after: Option<&V>,
    ) -> Result<i128, ProjectCommandError> {
        let graph_name = |v: Option<&V>| match v {
            None => Ok(None),
            Some(V::Graph { name }) if !name.trim().is_empty() && name.len() <= 1024 => {
                Ok(Some(name.clone()))
            }
            _ => Err(invalid("invalid graph header name")),
        };
        let (old, new) = (graph_name(before)?, graph_name(after)?);
        let (left, right) = anchors(edit, |k| if let K::Graph(i) = k { Some(i) } else { None })?;
        let h = self.headers()?;
        let current = h.graphs.get(&id);
        let known = h.graphs.known(&id).cloned();
        let count = h.graphs.len();
        let shell = |name: &String| GraphDefinition {
            id,
            name: name.clone(),
            locals: Vec::new(),
            data: GraphData::default(),
        };
        let delta = array_bytes(
            old.as_ref().map(shell).as_ref(),
            new.as_ref().map(shell).as_ref(),
            count,
            10,
        );
        let budget = MemberBudget::UNRESTRICTED;
        let graphs = match (current, &new) {
            (None, Some(name)) => {
                if count == DefinitionLimits::default().graphs {
                    return Err(invalid("graph count budget exceeded"));
                }
                let value = if let Some(known) = known.as_ref() {
                    let source = known
                        .source
                        .map(|i| self.base.document.definition().graphs[i].name.as_str());
                    if known.name.as_deref().or(source) != Some(name.as_str())
                        || !known.locals.is_empty()
                    {
                        return Err(invalid("restored graph differs from retired header"));
                    }
                    known.clone()
                } else {
                    Arc::new(definition_headers::GraphHeader {
                        source: None,
                        name: Some(Arc::from(name.as_str())),
                        locals: Default::default(),
                        local_names: Default::default(),
                    })
                };
                h.graphs.insert_between(id, value, left, right, budget)
            }
            (Some(row), None) => {
                let wires = self
                    .wires
                    .as_ref()
                    .and_then(|w| w.graph_if_present(id))
                    .ok_or_else(|| invalid("graph wire roots absent"))?;
                if !row.locals.is_empty()
                    || !self.node_tables.get(&id).is_some_and(|t| t.is_empty())
                    || !self.graph_groups(id).is_empty()
                    || !self.current_members.comments(id).is_empty()
                    || !self.current_members.group_pins(id).is_empty()
                    || !wires.edges.is_empty()
                    || !wires.routes.is_empty()
                    || self.current_members.main_event_graph() == Some(id)
                {
                    return Err(invalid(
                        "cannot retire graph before its members and relations",
                    ));
                }
                h.graphs.retire_exact(&id, row, budget)
            }
            (Some(row), Some(name)) => {
                let mut header = row.clone();
                header.name = if header
                    .source
                    .is_some_and(|i| self.base.document.definition().graphs[i].name == *name)
                {
                    None
                } else {
                    Some(Arc::from(name.as_str()))
                };
                h.graphs.replace_exact(&id, row, Arc::new(header), budget)
            }
            _ => return Err(invalid("empty graph edit")),
        }
        .map_err(|_| invalid("graph identity/order differs"))?
        .0;
        let fresh = old.is_none() && known.is_none();
        let headers = Arc::make_mut(self.headers.as_mut().expect("indexed headers"));
        headers.graphs = graphs;
        if fresh {
            self.node_tables = self.node_tables.inserted(id, Default::default()).0;
            self.groups = self.groups.inserted(id, Default::default()).0;
            self.current_members.add_empty_graph(id)?;
            self.node_indexes
                .as_mut()
                .expect("indexed nodes")
                .add_empty_graph(id)?;
            self.wires
                .as_mut()
                .expect("indexed wires")
                .add_empty_graph(id)?;
        }
        self.text_bytes = adjusted(
            self.text_bytes,
            new.as_ref().map_or(0, String::len) as i128
                - old.as_ref().map_or(0, String::len) as i128,
            DefinitionLimits::default().text_bytes,
        )?;
        Ok(delta)
    }

    fn install_declaration_node(
        &mut self,
        g: GraphId,
        id: NodeId,
        e: &DeclEdit,
        before: Option<&V>,
        after: Option<&V>,
    ) -> Result<i128, ProjectCommandError> {
        self.current_decl_graph(g)?;
        let image = |v: Option<&V>| match v {
            Some(V::Node { node, presentation }) if node.id == id => Ok(Some(NodeImage {
                node: Arc::new(node.clone()),
                presentation: presentation.clone(),
            })),
            None => Ok(None),
            _ => Err(invalid("node row identity differs")),
        };
        let (old, new) = (image(before)?, image(after)?);
        let (left, right) = anchors(e, |v| {
            if let K::Node(scope, id) = v
                && scope == g
            {
                Some(id)
            } else {
                None
            }
        })?;
        let (a, b) = (
            old.as_ref().map(|v| v.node.as_ref()),
            new.as_ref().map(|v| v.node.as_ref()),
        );
        let (pa, pb) = (
            old.as_ref().and_then(|v| v.presentation.as_ref()),
            new.as_ref().and_then(|v| v.presentation.as_ref()),
        );
        if let Some(n) = b {
            self.check_node_raw_domain(n)?;
            n.validate().map_err(|e| invalid(e.to_string()))?;
        }
        if let Some(p) = pb
            && (!p
                .position
                .iter()
                .chain(&p.size)
                .all(|v| v.is_finite() && v.abs() <= 10_000_000.)
                || p.size.iter().any(|v| *v <= 0.))
        {
            return Err(invalid("invalid current node presentation"));
        }
        let key = (g, id);
        // Event+handler birth binds its entry before installing that node.
        // Inverse removes the node first. Validate the complete private batch's
        // remaining references in finish_declaration_batch after all edits.
        let source = self
            .node_tables
            .get(&g)
            .ok_or_else(|| invalid("graph node root absent"))?;
        let restore = source.status(&id) == ordered_members::MemberStatus::Retired;
        let n = source.len();
        let rows = match (&old, &new) {
            (None, Some(row)) => source.insert_between(
                id,
                Arc::new(row.clone()),
                left,
                right,
                MemberBudget::UNRESTRICTED,
            ),
            (Some(row), None) => source.retire_exact(&id, row, MemberBudget::UNRESTRICTED),
            (Some(a), Some(b)) => {
                source.replace_exact(&id, a, Arc::new(b.clone()), MemberBudget::UNRESTRICTED)
            }
            _ => return Err(invalid("empty node edit")),
        }
        .map_err(|_| invalid("node current identity/value/order differs"))?
        .0;
        let mut indexes = self.indexes().replaced(key, a, b, restore)?;
        if let Some(node) = b {
            let lookup = self
                .signature_metrics
                .as_ref()
                .ok_or_else(|| invalid("signature sources missing"))?;
            let projection = node_projection_metrics::measure_body(
                self.base.asset,
                self.schema_source(),
                g,
                node,
                &self.base.registry,
                indexes
                    .node_compact_bytes(key)
                    .ok_or_else(|| invalid("node record metric absent"))? as u64,
                self.base
                    .environment
                    .as_ref()
                    .expect("indexed environment")
                    .row_schema(),
                lookup,
                |_| Ok(()),
            )?;
            indexes.set_projection(key, projection)?;
        }
        if a.is_some_and(|n| n.template == NodeTemplate::FunctionEntry)
            != b.is_some_and(|n| n.template == NodeTemplate::FunctionEntry)
        {
            indexes.set_function_entry(
                g,
                b.is_some_and(|n| n.template == NodeTemplate::FunctionEntry),
            )?;
        }
        let count = indexes
            .presentation_count(g)
            .ok_or_else(|| invalid("graph presentation root missing"))?;
        indexes.update_presentation(g, pa.is_some(), pb.is_some())?;
        let mut bytes = array_bytes(a, b, n, 16);
        let field = json_len(&id) as i128;
        bytes += match (pa, pb) {
            (None, Some(v)) => {
                pretty_record_contribution(v, 18) as i128 + field + if count == 0 { 38 } else { 22 }
            }
            (Some(v), None) => {
                -(pretty_record_contribution(v, 18) as i128
                    + field
                    + if count == 1 { 38 } else { 22 })
            }
            (Some(a), Some(b)) => {
                pretty_record_contribution(b, 18) as i128
                    - pretty_record_contribution(a, 18) as i128
            }
            _ => 0,
        };
        self.changed_nodes = if self.base_image(key) != new.as_ref() {
            self.changed_nodes.inserted(key, ()).0
        } else {
            self.changed_nodes.removed(&key).0
        };
        self.text_bytes = adjusted(
            self.text_bytes,
            b.map_or(0, node_text) as i128 - a.map_or(0, node_text) as i128,
            DefinitionLimits::default().text_bytes,
        )?;
        self.node_indexes = Some(indexes);
        self.node_tables = self.node_tables.inserted(g, rows).0;
        Ok(bytes)
    }
    fn install_declaration_wire(
        &mut self,
        g: GraphId,
        key: EdgeKey,
        e: &DeclEdit,
        before: Option<&V>,
        after: Option<&V>,
    ) -> Result<i128, ProjectCommandError> {
        self.current_decl_graph(g)?;
        let value = ConnectionData {
            from_node: key.from_node,
            from_pin: key.from_pin,
            to_node: key.to_node,
            to_pin: key.to_pin,
        };
        if !matches!((before,after),(Some(V::Wire(v)),None)|(None,Some(V::Wire(v))) if v==&value) {
            return Err(invalid("wire key and complete edge differ"));
        }
        let (left, right) = anchors(e, |v| {
            if let K::Wire(scope, a, b, c, d) = v
                && scope == g
            {
                Some(edge_key(a, b, c, d))
            } else {
                None
            }
        })?;
        let root = self.wires.as_ref().expect("indexed wires");
        let mut graph = root.graph(g).clone();
        let count = graph.edges.len();
        let adding = after.is_some();
        if adding {
            let members = self.node_tables.get(&g).expect("current graph nodes");
            let pin = |n, p| {
                members
                    .get(&n)
                    .and_then(|v| v.node.pin_index(p).and_then(|i| v.node.pin(i)))
                    .ok_or_else(|| invalid("wire endpoint missing"))
            };
            let (from, to) = (
                pin(key.from_node, key.from_pin)?,
                pin(key.to_node, key.to_pin)?,
            );
            let ty =
                crate::wire_rules::validate_connection_shape(key.from_node, key.to_node, from, to)
                    .map_err(|err| invalid(format!("invalid wire: {err:?}")))?;
            if !self.schema_source().pin_types_compatible(to.data_type, ty)
                || (ty == PinType::Flow
                    && graph
                        .outgoing
                        .get(&(key.from_node, key.from_pin))
                        .is_some_and(|a| !a.edges.is_empty()))
                || (ty != PinType::Flow
                    && graph
                        .incoming
                        .get(&(key.to_node, key.to_pin))
                        .is_some_and(|a| !a.edges.is_empty()))
                || root.edge_count() >= DefinitionLimits::default().connections
            {
                return Err(invalid("wire type, degree or capacity differs"));
            }
            graph.insert_between(&value, left, right)?;
        } else {
            graph.remove_edge(key)?;
        }
        let (wires, _) = root.replacing(g, graph)?;
        self.node_indexes =
            Some(
                self.indexes()
                    .wire_references(g, &[], Some(&value), &[], !adding)?,
            );
        self.wires = Some(wires);
        Ok(array_bytes(
            (!adding).then_some(&value),
            adding.then_some(&value),
            count,
            16,
        ))
    }
}

impl Working {
    pub(super) fn declaration_metrics(&self, key: &K) -> Option<(u64, u64)> {
        self.headers.as_ref()?.metadata.metric(key)
    }
    pub(super) fn sync_sparse_metadata(
        &mut self,
        original: &Working,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        let mut sync = |key: K| {
            let a = original.declaration(&key)?;
            let b = self.declaration(&key)?;
            self.update_declaration_metadata(key, a.as_ref(), b.as_ref())
        };
        if delta.get("member").is_some() {
            let reference = serde::Deserialize::deserialize(&delta["target"])
                .map_err(|e: serde_json::Error| invalid(e.to_string()))?;
            let key = match declaration_target(original.base.asset, &reference)? {
                DeclarationTarget::Variable(_, id) => K::Variable(id),
                DeclarationTarget::Interface(_, id) => K::Interface(id),
            };
            sync(key)?;
        } else if let Some(p) = delta.get("node_delete") {
            for r in p["events"]
                .as_array()
                .ok_or_else(|| invalid("delete event closure missing"))?
            {
                sync(K::Event(
                    serde::Deserialize::deserialize(&r["id"])
                        .map_err(|e: serde_json::Error| invalid(e.to_string()))?,
                ))?;
            }
            for run in p["handler_runs"]
                .as_array()
                .ok_or_else(|| invalid("delete handler closure missing"))?
            {
                for row in run["handlers"]
                    .as_array()
                    .ok_or_else(|| invalid("delete handler run missing"))?
                {
                    sync(K::Handler(
                        serde::Deserialize::deserialize(&row["id"])
                            .map_err(|e: serde_json::Error| invalid(e.to_string()))?,
                    ))?;
                }
            }
        }
        self.check_library_inventory()
    }
    fn update_declaration_metadata(
        &mut self,
        key: K,
        old: Option<&V>,
        new: Option<&V>,
    ) -> Result<(), ProjectCommandError> {
        if matches!(
            key,
            K::Node(..)
                | K::Wire(..)
                | K::MainEventGraph
                | K::Route(..)
                | K::Group(..)
                | K::Comment(..)
                | K::GroupPins(..)
        ) {
            return Ok(());
        }
        let indexes = self
            .node_indexes
            .as_ref()
            .ok_or_else(|| invalid("indexed nodes missing"))?;
        let h = Arc::make_mut(
            self.headers
                .as_mut()
                .ok_or_else(|| invalid("indexed Definition absent"))?,
        );
        if let K::Local(..) = key {
            let name_cost = |v: Option<&V>| -> Result<u64, ProjectCommandError> {
                if let Some(V::Local(r)) = v {
                    Ok(Headers::local_name_cost(1, r.name.len() as u64)?.retained)
                } else {
                    Ok(0)
                }
            };
            h.retained = h
                .retained
                .checked_sub(name_cost(old)?)
                .and_then(|n| n.checked_add(name_cost(new).ok()?))
                .ok_or_else(|| invalid("local name retained overflow"))?;
        }
        let prev = node_budget::sum(&[h.metadata.retained()?, h.signatures.retained()?])?;
        h.signatures.update(
            key,
            old,
            if let K::Event(id) = key {
                self.current_members.event_members().get_arc(&id)
            } else {
                None
            },
            if let K::Interface(id) = key {
                self.interfaces.values.get_arc(&id)
            } else {
                None
            },
        )?;
        let known = h.identities.count();
        let prev_owned = h.authored_native.get(&key).copied().unwrap_or(0);
        let prev_table = node_budget::map::<K, u64>(h.authored_native.len())?;
        let owned = match key {
            K::LibraryImport(id) => match h.library_imports.known(&id).map(|v| v.as_ref()) {
                Some(Row::Authored(row)) => node_budget::sum(&[
                    node_budget::native(row.as_ref(), true)?,
                    node_budget::caller_arc_shallow::<LibraryImport>()?,
                ])?,
                _ => 0,
            },
            K::Graph(id) => h
                .graphs
                .known(&id)
                .and_then(|row| row.name.as_ref())
                .map_or(0, |name| name.len() as u64 + 96),
            K::Local(g, id) => match h
                .graphs
                .known(&g)
                .and_then(|g| g.locals.known(&id))
                .map(|r| r.as_ref())
            {
                Some(Row::Authored(value)) => node_budget::sum(&[
                    node_budget::native(value.as_ref(), true)?,
                    node_budget::caller_arc_shallow::<LocalVariableDeclaration>()?,
                ])?,
                _ => 0,
            },
            K::Binding(id) => match h.bindings.known(&id).map(|r| r.as_ref()) {
                Some(Row::Authored(value)) => node_budget::sum(&[
                    node_budget::native(value.as_ref(), true)?,
                    node_budget::caller_arc_shallow::<BindingDeclaration>()?,
                ])?,
                _ => 0,
            },
            _ => 0,
        };
        if owned != prev_owned {
            h.authored_native = if owned == 0 {
                h.authored_native.removed(&key).0
            } else {
                h.authored_native.inserted(key, owned).0
            };
        }
        h.identities.replace(key, old, new, indexes)?;
        h.metadata.replace(key, old, new)?;
        let ids_added = h.identities.count() - known;
        let fresh = old.is_none() && ids_added > 0;
        let cold_base = Headers::opening_cost(0, 0, 0)?.retained;
        let slot = if fresh && matches!(key, K::LibraryImport(_)) {
            Headers::library_cost(1)?.retained
        } else if fresh && matches!(key, K::Graph(_) | K::Local(..) | K::Binding(_)) {
            Headers::opening_cost(
                u64::from(matches!(key, K::Graph(_))),
                u64::from(matches!(key, K::Local(..))),
                u64::from(matches!(key, K::Binding(_))),
            )?
            .retained
                - cold_base
        } else {
            0
        };
        h.retained = node_budget::sum(&[
            h.retained
                .checked_sub(prev)
                .and_then(|n| n.checked_sub(prev_owned))
                .and_then(|n| n.checked_sub(prev_table))
                .ok_or_else(|| invalid("declaration metadata retained underflow"))?,
            owned,
            node_budget::map::<K, u64>(h.authored_native.len())?,
            slot,
            h.metadata.retained()?,
            h.signatures.retained()?,
            definition_identities::Identities::cost(ids_added as u64)?.retained,
        ])?;
        Ok(())
    }
    pub(super) fn check_library_inventory(&self) -> Result<(), ProjectCommandError> {
        let h = self.headers()?;
        h.identities.check(self.text_bytes)?;
        let size = self
            .library_epoch
            .as_ref()
            .map_or(h.original_metadata, |e| e.size);
        let users = self
            .indexes()
            .declaration_users
            .as_ref()
            .expect("indexed inline sources");
        if size
            .fields
            .checked_add(h.identities.port_count())
            .and_then(|n| n.checked_add(self.indexes().live_pin_count()))
            .is_none_or(|n| n > DefinitionLimits::default().ports)
            || size
                .literals
                .checked_add(users.override_nodes)
                .is_none_or(|n| n > 131072)
            || size
                .literal_bytes
                .checked_add(users.override_bytes)
                .is_none_or(|n| n > 16 * 1024 * 1024)
        {
            return Err(invalid(
                "combined library/Definition inventory exceeds limits",
            ));
        }
        let total = self.text_bytes as i128 + h.identities.text as i128
            - h.identities.event_host_names as i128
            + h.static_text() as i128
            + h.identities.import_text_growth;
        if total < 0 || total > DefinitionLimits::default().text_bytes as i128 {
            return Err(invalid("combined Definition text budget exceeded"));
        }
        Ok(())
    }
    pub(super) fn finish_declaration_batch(
        &mut self,
        edits: &[DeclEdit],
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        let h = self.headers()?;
        self.check_library_inventory()?;
        let limits = DefinitionLimits::default();
        if h.graphs.len() > limits.graphs
            || self.indexes().live_count() > limits.nodes
            || self.indexes().live_pin_count() > limits.ports
            || self.wires.as_ref().expect("indexed wires").edge_count() > limits.connections
        {
            return Err(invalid("current Definition size exceeds limits"));
        }
        if let Some(main) = self.current_members.main_event_graph() {
            self.current_decl_graph(main)?;
        } else if self.current_members.handlers_len() != 0 {
            return Err(invalid("handlers require current main event graph"));
        }
        let mut graphs = BTreeSet::new();
        for edit in edits {
            match edit.key {
                K::Graph(g) | K::Node(g, _) => {
                    graphs.insert(g);
                }
                K::Interface(_) => {
                    for v in edit.before.iter().chain(&edit.after) {
                        if let V::Interface(i) = v {
                            graphs.extend(i.graph);
                        }
                    }
                }
                K::MainEventGraph => {
                    for v in edit.before.iter().chain(&edit.after) {
                        if let V::MainEventGraph(g) = v {
                            graphs.insert(*g);
                        }
                    }
                }
                _ => {}
            }

            self.validate_presentation_edit(edit.key)?;
            let current = if reverse {
                edit.before.as_ref()
            } else {
                edit.after.as_ref()
            };
            if current.is_none() {
                self.check_removed_declaration(edit.key)?;
            } else if matches!(
                edit.key,
                K::Interface(_) | K::Variable(_) | K::Event(_) | K::Local(..) | K::LibraryImport(_)
            ) {
                self.validate_declaration_users(edit.key)?;
            }
        }
        for g in graphs {
            self.check_graph_roles(g)?;
            if self.current_members.main_event_graph()==Some(g) && self.headers()?.metadata.consumers(K::Graph(g)).is_some_and(|s|
                s.iter().any(|(k,_)|matches!(k,K::Interface(i) if self.interfaces.get(i).is_some_and(|v|matches!(v.kind,InterfaceKind::Command|InterfaceKind::Function|InterfaceKind::Task))))) {
                return Err(invalid("main event graph cannot be a callable graph"));
            }
        }
        if let Some(mut shapes) = self.witness_shapes.take() {
            Arc::make_mut(&mut shapes).refresh_declarations(self, edits)?;
            self.witness_shapes = Some(shapes);
        }
        self.refresh_retained_native()
    }
}

impl Working {
    /// Upper bound for the immutable collection updates of a declaration
    /// batch. The producer accounts for both directions separately when it
    /// performs both. Row payloads, request/diff encoding and validation are
    /// additional charges. The counts are proposed mutations, not root sizes.
    pub(super) fn declaration_paths_upper(
        &self,
        slot_ops: usize,
        ports: usize,
        nodes: usize,
        wires: usize,
    ) -> Result<(u64, u64), ProjectCommandError> {
        self.sequence_member_paths_after_growth(0, slot_ops, ports, nodes, wires)
    }
    pub(super) fn sequence_member_paths_after_growth(
        &self,
        previous_members_added: usize,
        slot_ops: usize,
        ports: usize,
        nodes: usize,
        wires: usize,
    ) -> Result<(u64, u64), ProjectCommandError> {
        let declarations = self.headers.as_ref().map_or_else(
            || self.current_members.events_len() + self.current_members.handlers_len(),
            |headers| headers.identities.count(),
        );
        let current = declarations
            .checked_add(self.indexes().known_count())
            .and_then(|n| n.checked_add(self.indexes().known_pins_len()))
            .and_then(|n| n.checked_add(self.wires.as_ref()?.edge_count()))
            .and_then(|n| n.checked_add(previous_members_added))
            .ok_or_else(|| invalid("current declaration tree width overflow"))?;
        let node_users = self
            .indexes()
            .declaration_users
            .as_ref()
            .map(|u| u.change_cost_after_growth(nodes, previous_members_added))
            .transpose()?
            .unwrap_or(0);
        Self::declaration_paths_at(current, node_users, slot_ops, ports, nodes, wires)
    }
    pub(super) fn fresh_seed_declaration_paths_upper(
        slot_ops: usize,
        ports: usize,
        nodes: usize,
        wires: usize,
    ) -> Result<(u64, u64), ProjectCommandError> {
        // The registered fresh behavior factory emits exactly a Definition
        // identity and one empty main graph, without external declarations.
        Self::declaration_paths_at(
            2,
            definition_node_users::NodeUsers::change_cost_at(nodes, 0, 0, 0)?,
            slot_ops,
            ports,
            nodes,
            wires,
        )
    }
    fn declaration_paths_at(
        current: usize,
        node_users: u64,
        slot_ops: usize,
        ports: usize,
        nodes: usize,
        wires: usize,
    ) -> Result<(u64, u64), ProjectCommandError> {
        use blueprint_definition::author_collections::CollectionAllocationUpper as Cost;
        let count = |terms: &[usize]| {
            terms.iter().try_fold(0usize, |a, b| {
                a.checked_add(*b)
                    .ok_or_else(|| invalid("declaration batch cardinality overflow"))
            })
        };
        let two = |n: usize| {
            n.checked_mul(2)
                .ok_or_else(|| invalid("declaration batch path overflow"))
        };
        let sizes = count(&[current, slot_ops, ports, nodes, wires])?;
        let height = (2 * (usize::BITS - sizes.max(1).leading_zeros()) + 2) as usize;
        fn map<K, V>(
            height: usize,
            len: usize,
            i: usize,
            r: usize,
            d: usize,
        ) -> Result<Cost, ProjectCommandError> {
            PersistentAuthorMap::<K, V>::operations_at_upper(height, len, i, r, d)
                .map_err(|_| invalid("declaration collection allocation overflow"))
        }
        let mut total = Cost::default();
        let mut add = |u: Result<Cost, ProjectCommandError>| -> Result<(), ProjectCommandError> {
            total = total
                .checked_add(u?)
                .map_err(|_| invalid("declaration path sum overflow"))?;
            Ok(())
        };
        // One stable slot and its previous/next neighbors; a local additionally
        // replaces its parent graph header. Replacing the root name index can
        // remove an old spelling and insert one new spelling.
        type Slot = ordered_members::Slot<K, definition_headers::GraphHeader>;
        add(map::<K, Slot>(
            height,
            sizes,
            slot_ops,
            count(&[two(slot_ops)?, slot_ops])?,
            0,
        ))?;
        add(map::<String, K>(height, sizes, slot_ops, 0, slot_ops))?;
        // A graph birth can install one empty table in each of node, wire,
        // grouping, comments, group-pins, empty pins and graph-metrics, plus
        // function-role and presentation counts.
        for upper in [
            map::<GraphId, NodeMembers>(height, sizes, slot_ops, 0, 0),
            map::<GraphId, wire_state::GraphWireState>(height, sizes, slot_ops, 0, 0),
            map::<GraphId, PersistentAuthorMap<PresentationId, CollapsedGroup>>(
                height, sizes, slot_ops, 0, 0,
            ),
            map::<GraphId, PersistentAuthorMap<PresentationId, CommentBox>>(
                height, sizes, slot_ops, 0, 0,
            ),
            map::<GraphId, PersistentAuthorMap<PresentationId, Vec<blueprint_definition::GroupPin>>>(
                height, sizes, slot_ops, 0, 0,
            ),
            map::<GraphId, PersistentAuthorMap<PresentationId, ()>>(height, sizes, slot_ops, 0, 0),
            map::<GraphId, (u64, usize)>(height, sizes, slot_ops, 0, 0),
            map::<GraphId, bool>(height, sizes, slot_ops, 0, 0),
            map::<GraphId, usize>(height, sizes, slot_ops, 0, 0),
        ] {
            add(upper)?;
        }
        // Each row has one identity and one metric. A handler is the largest
        // direct declaration closure (graph, entry, event and optional binding).
        // Each old/new link updates the target and its nested consumer set.
        let change_rows = two(slot_ops)?;
        let links = change_rows
            .checked_mul(4)
            .ok_or_else(|| invalid("declaration reference path count"))?;
        add(map::<cell_id::CellId, K>(
            height,
            sizes,
            count(&[slot_ops, ports])?,
            0,
            0,
        ))?;
        add(map::<K, (u64, u64)>(
            height, sizes, slot_ops, slot_ops, slot_ops,
        ))?;
        add(map::<K, PersistentAuthorMap<K, ()>>(
            height, sizes, links, links, links,
        ))?;
        add(map::<K, ()>(height, sizes, links, 0, links))?;
        // Event and handler changes have additional ordered/refcount source
        // tables. Each parameter replaces one locator and nested event set.
        let param_changes = two(ports)?;
        add(map::<(GraphId, EventId), u64>(
            height,
            sizes,
            change_rows,
            change_rows,
            change_rows,
        ))?;
        add(map::<
            NodeKey,
            PersistentAuthorMap<node_indexes::AttachmentRef, ()>,
        >(
            height, sizes, change_rows, change_rows, change_rows
        ))?;
        add(map::<node_indexes::AttachmentRef, ()>(
            height,
            sizes,
            change_rows,
            0,
            change_rows,
        ))?;
        add(map::<
            PortId,
            (
                PersistentAuthorMap<EventId, ()>,
                current_members::SourceLookupSummary,
            ),
        >(
            height, sizes, param_changes, param_changes, param_changes
        ))?;
        add(map::<EventId, ()>(
            height,
            sizes,
            param_changes,
            0,
            param_changes,
        ))?;
        add(map::<EventId, current_members::RowMetrics>(
            height, sizes, slot_ops, slot_ops, slot_ops,
        ))?;
        add(map::<K, current_members::RowMetrics>(
            height, sizes, slot_ops, slot_ops, slot_ops,
        ))?;
        add(map::<PortId, (K, usize, bool)>(
            height, sizes, ports, ports, ports,
        ))?;
        add(map::<K, Option<Arc<InterfaceDeclaration>>>(
            height, sizes, slot_ops, slot_ops, slot_ops,
        ))?;
        add(map::<
            blueprint_definition::SignatureSliceKey,
            blueprint_definition::SignatureSliceMeasure,
        >(
            height, sizes, change_rows, change_rows, change_rows
        ))?;
        // Generated endpoints occupy the same COW node/Pin and ordered tables
        // as ordinary insertions. 'ports' must include every changed Pin for a
        // planned endpoint, including ABI-derived flow/result Pins.
        add(map::<GraphId, NodeMembers>(height, sizes, 0, nodes, 0))?;
        add(map::<NodeId, ordered_members::Slot<NodeId, NodeImage>>(
            height,
            sizes,
            nodes,
            two(nodes)?,
            0,
        ))?;
        add(map::<NodeKey, node_insert::NodeRecordMetrics>(
            height, sizes, nodes, nodes, nodes,
        ))?;
        add(map::<NodeId, (GraphId, bool)>(
            height, sizes, nodes, nodes, 0,
        ))?;
        add(map::<BlueprintPinId, (NodeKey, bool, usize)>(
            height, sizes, ports, ports, 0,
        ))?;
        add(map::<NodeKey, usize>(
            height,
            sizes,
            count(&[nodes, two(wires)?, change_rows])?,
            count(&[two(wires)?, change_rows])?,
            nodes,
        ))?;
        add(map::<NodeKey, ()>(height, sizes, nodes, nodes, nodes))?;
        add(map::<GraphId, usize>(height, sizes, 0, two(nodes)?, 0))?;
        add(map::<(GraphId, PortId), PersistentAuthorMap<NodeId, ()>>(
            height, sizes, nodes, nodes, nodes,
        ))?;
        add(map::<NodeId, ()>(height, sizes, nodes, 0, nodes))?;
        // An ordered edge updates both adjacent links, both endpoint
        // adjacencies and their nested edge maps, then replaces its graph root.
        add(map::<EdgeKey, wire_state::EdgeLink>(
            height,
            sizes,
            wires,
            two(wires)?,
            wires,
        ))?;
        add(map::<(NodeId, BlueprintPinId), wire_state::PinAdjacency>(
            height,
            sizes,
            two(wires)?,
            two(wires)?,
            two(wires)?,
        ))?;
        add(map::<EdgeKey, ()>(
            height,
            sizes,
            two(wires)?,
            0,
            two(wires)?,
        ))?;
        add(map::<GraphId, wire_state::GraphWireState>(
            height, sizes, 0, wires, 0,
        ))?;
        let shells = node_budget::sum(&[
            node_budget::caller_arc_shallow::<Headers>()?,
            node_budget::caller_arc_shallow::<Working>()?,
            node_budget::caller_arc_shallow::<NodeImage>()?
                .checked_mul(nodes as u64)
                .ok_or_else(|| invalid("endpoint Arc count"))?,
            node_budget::caller_arc_shallow::<definition_headers::GraphHeader>()?
                .checked_mul(slot_ops as u64)
                .ok_or_else(|| invalid("graph header Arc count"))?,
        ])?;
        Ok((
            node_budget::sum(&[total.staged_shallow_bytes, node_users, shells])?,
            node_budget::sum(&[total.retained_shallow_bytes, node_users, shells])?,
        ))
    }
}
impl Working {
    pub(super) fn known_declaration_identity(&self, k: K) -> Result<bool, ProjectCommandError> {
        let raw = match k {
            K::LibraryImport(id) => *id.as_raw(),
            K::Graph(id) => *id.as_raw(),
            K::Local(_, id) => *id.as_raw(),
            K::Binding(id) => *id.as_raw(),
            K::Interface(id) => *id.as_raw(),
            K::Event(id) => *id.as_raw(),
            K::Handler(id) => *id.as_raw(),
            K::Variable(id) => *id.as_raw(),
            K::Node(_, id) => *id.as_raw(),
            K::MainEventGraph => return Ok(self.current_members.main_event_graph().is_some()),
            K::Wire(..) | K::Route(..) | K::Group(..) | K::Comment(..) | K::GroupPins(..) => {
                return Ok(self.declaration(&k)?.is_some());
            }
        };
        Ok(self.headers.as_ref().is_some_and(|h| h.identities.contains(&raw))
            || self.current_members.event_members().known(&EventId::from_raw(raw)).is_some()
            || self.current_members.handler_members().known(&HandlerId::from_raw(raw)).is_some()
            || self.indexes().has_known_row(raw))
    }

    fn check_graph_roles(&self, g: GraphId) -> Result<(), ProjectCommandError> {
        use super::definition_node_users::GraphRole;
        let users = self
            .indexes()
            .declaration_users
            .as_ref()
            .expect("current graph role sources");
        let Some(entries) = users.graph_role(g, GraphRole::Entry) else {
            return Ok(());
        };
        let returns = users.graph_role(g, GraphRole::Return);
        if entries.len() != 1
            || returns.is_none_or(|n| n.len() != 1)
            || users.graph_role(g, GraphRole::Begin).is_some()
            || users.graph_role(g, GraphRole::Parameter).is_some()
        {
            return Err(invalid(
                "function graph requires exactly one entry and return and no event nodes",
            ));
        }
        let owner = self
            .interfaces
            .iter()
            .find(|i| i.kind == InterfaceKind::Function && i.graph == Some(g))
            .ok_or_else(|| invalid("function entry has no owning function"))?;
        for role in [entries, returns.expect("checked return source")] {
            role.try_visit_borrowed(|(_, id), _| {
                let node = self
                    .node_tables
                    .get(&g)
                    .and_then(|t| t.get(id))
                    .ok_or_else(|| invalid("function endpoint missing"))?;
                if !node.node.enabled || node.node.property != NodeProperty::Export(Some(owner.id))
                {
                    return Err(invalid("function endpoint owner or enabled state differs"));
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    fn check_removed_declaration(&self, k: K) -> Result<(), ProjectCommandError> {
        if let K::Node(g, n) = k
            && self.indexes().reference_count((g, n)) != 0
        {
            return Err(invalid("removed node retains current references"));
        }
        let h = self.headers()?;
        let nodes = self
            .indexes()
            .declaration_users
            .as_deref()
            .ok_or_else(|| invalid("Definition reference index absent"))?;
        let mut refs_summary = Vec::new();
        if let K::LibraryImport(id) = k
            && let Some(m) = nodes.nominal_refs(id)
            && !m.is_empty()
        {
            refs_summary.push(format!("nominal_refs={}", m.len()));
        }
        if let Some(consumers) = h.metadata.consumers(k)
            && !consumers.is_empty()
        {
            let sample: Vec<String> = consumers
                .iter()
                .take(8)
                .map(|(consumer, _)| format!("{consumer:?}"))
                .collect();
            refs_summary.push(format!(
                "declarations({})=[{}]",
                consumers.len(),
                sample.join(", ")
            ));
        }
        if let Some(node_refs) = nodes.refs(k)
            && !node_refs.is_empty()
        {
            let sample: Vec<String> = node_refs
                .iter()
                .take(8)
                .map(|((graph, node), _)| format!("{graph}/{node}"))
                .collect();
            refs_summary.push(format!(
                "nodes({})=[{}]",
                node_refs.len(),
                sample.join(", ")
            ));
        }
        if let K::Binding(b) = k {
            if let Some(ctx) = nodes.contexts(b)
                && !ctx.is_empty()
            {
                refs_summary.push(format!("binding_contexts={}", ctx.len()));
            }
            let import_ids: Vec<String> = self
                .base
                .document
                .definition()
                .imports
                .iter()
                .filter(|i| i.binding == b)
                .take(8)
                .map(|i| i.id.to_string())
                .collect();
            if !import_ids.is_empty() {
                refs_summary.push(format!("imports=[{}]", import_ids.join(", ")));
            }
        }
        if !refs_summary.is_empty() {
            return Err(invalid(format!(
                "NeedsRebind: deleted declaration still has current references ({})",
                refs_summary.join("; ")
            )));
        }
        Ok(())
    }
    fn validate_declaration_users(&self, k: K) -> Result<(), ProjectCommandError> {
        let Some(users) = self
            .indexes()
            .declaration_users
            .as_ref()
            .and_then(|u| u.refs(k))
        else {
            return Ok(());
        };
        users.try_visit_borrowed(|(g, id), _| {
            let n = self
                .node_tables
                .get(g)
                .and_then(|m| m.get(id))
                .ok_or_else(|| invalid("declaration node consumer stale"))?;
            let lookup = self.current_node_signature_lookup(*g, &n.node)?;
            if !matches!(n.node.property, NodeProperty::HostCall(_)) {
                lookup
                    .validate_node_signature(*g, &n.node)
                    .map_err(|e| invalid(e.to_string()))?;
            }
            Ok(())
        })
    }
}

impl BlueprintWorkingDefinition {
    pub fn sequence_member_paths_after_growth(
        &self,
        previous_members_added: usize,
        slot_ops: usize,
        affected_ports: usize,
        nodes: usize,
        wires: usize,
    ) -> Result<(u64, u64), ProjectCommandError> {
        self.state.sequence_member_paths_after_growth(
            previous_members_added,
            slot_ops,
            affected_ports,
            nodes,
            wires,
        )
    }
}

#[path = "definition_declaration_store/retained.rs"]
mod retained;
