//! Canonical author records addressed by stable identities. Delta producers
//! select keys; the images themselves always come from the two Working roots.
#[path = "definition_record_witness/quote_keys.rs"]
mod quote_keys;
use super::*;
#[path = "definition_record_witness/shape.rs"]
mod shape;
use BlueprintDefinitionWitnessShape as Shape;
pub use shape::BlueprintDefinitionWitnessShape;
#[path = "definition_record_witness/cache.rs"]
mod cache;
use blueprint_definition::{BindingId, EventId, HandlerId};
pub(super) use cache::WitnessRowShapes;
use definition_declarations::DeclKey;
use serde_json::Value;
use wire_state::EdgeKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum BlueprintDefinitionRecordKey {
    Graph(GraphId),
    LibraryImport(crate::LibraryImportId),
    Local(GraphId, LocalVariableId),
    Variable(VariableId),
    Interface(ExportId),
    Event(EventId),
    Binding(BindingId),
    Handler(HandlerId),
    MainEventGraph,
    Node(GraphId, NodeId),
    Presentation(GraphId, NodeId),
    Wire(GraphId, NodeId, BlueprintPinId, NodeId, BlueprintPinId),
    Comment(GraphId, PresentationId),
    Group(GraphId, PresentationId),
    GroupPins(GraphId, PresentationId),
    Route(GraphId, PresentationId),
}
use BlueprintDefinitionRecordKey as Key;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintDefinitionRecordChange {
    pub record: Key,
    pub before: Option<Value>,
    pub after: Option<Value>,
}
impl From<DeclKey> for Key {
    fn from(key: DeclKey) -> Self {
        match key {
            DeclKey::MainEventGraph => Self::MainEventGraph,
            DeclKey::Graph(g) => Self::Graph(g),
            DeclKey::LibraryImport(i) => Self::LibraryImport(i),
            DeclKey::Local(g, l) => Self::Local(g, l),
            DeclKey::Variable(v) => Self::Variable(v),
            DeclKey::Interface(i) => Self::Interface(i),
            DeclKey::Event(e) => Self::Event(e),
            DeclKey::Binding(b) => Self::Binding(b),
            DeclKey::Handler(h) => Self::Handler(h),
            DeclKey::Node(g, n) => Self::Node(g, n),
            DeclKey::Route(g, r) => Self::Route(g, r),
            DeclKey::Group(g, r) => Self::Group(g, r),
            DeclKey::Comment(g, r) => Self::Comment(g, r),
            DeclKey::GroupPins(g, r) => Self::GroupPins(g, r),
            DeclKey::Wire(g, a, b, c, d) => Self::Wire(g, a, b, c, d),
        }
    }
}
impl Key {
    fn declaration(self) -> Option<DeclKey> {
        Some(match self {
            Self::MainEventGraph => DeclKey::MainEventGraph,
            Self::Graph(g) => DeclKey::Graph(g),
            Self::LibraryImport(i) => DeclKey::LibraryImport(i),
            Self::Local(g, l) => DeclKey::Local(g, l),
            Self::Variable(v) => DeclKey::Variable(v),
            Self::Interface(i) => DeclKey::Interface(i),
            Self::Event(e) => DeclKey::Event(e),
            Self::Binding(b) => DeclKey::Binding(b),
            Self::Handler(h) => DeclKey::Handler(h),
            Self::Node(g, n) => DeclKey::Node(g, n),
            Self::Wire(g, a, b, c, d) => DeclKey::Wire(g, a, b, c, d),
            _ => return None,
        })
    }
}
type Anchors = (Option<Key>, Option<Key>);
struct Image {
    value: Value,
    order: Option<Anchors>,
}
impl Image {
    fn wire(self) -> Value {
        match self.order {
            None => self.value,
            Some((previous, next)) => {
                serde_json::json!({"value":self.value,"previous":previous,"next":next})
            }
        }
    }
}
#[derive(Serialize)]
struct GraphName<'a> {
    id: GraphId,
    name: &'a str,
}
trait RowSink: Sized {
    fn row<T: ?Sized + Serialize>(v: &T) -> Result<Self, ProjectCommandError>;
}
impl RowSink for Shape {
    fn row<T: ?Sized + Serialize>(v: &T) -> Result<Self, ProjectCommandError> {
        Self::from_value(v)
    }
}
impl RowSink for Value {
    fn row<T: ?Sized + Serialize>(v: &T) -> Result<Self, ProjectCommandError> {
        serde_json::to_value(v).map_err(|e| invalid(e.to_string()))
    }
}
fn project_row<T: RowSink>(w: &Working, key: Key) -> Result<Option<T>, ProjectCommandError> {
    let base = w.base.document.definition();
    let h = w
        .headers
        .as_deref()
        .ok_or_else(|| invalid("current Definition headers missing"))?;
    match key {
        Key::LibraryImport(id) => match w.declaration(&DeclKey::LibraryImport(id))? {
            Some(definition_declarations::DeclValue::LibraryImport(v)) => T::row(&v).map(Some),
            None => Ok(None),
            _ => Err(invalid("unexpected library import image")),
        },
        Key::Graph(g) => h
            .graphs
            .get(&g)
            .map(|r| {
                T::row(&GraphName {
                    id: g,
                    name: r
                        .name
                        .as_deref()
                        .or_else(|| r.source.map(|i| base.graphs[i].name.as_str()))
                        .expect("current name"),
                })
            })
            .transpose(),
        Key::Variable(v) => w.variables.get(&v).map(T::row).transpose(),
        Key::Interface(i) => w.interfaces.get(&i).map(T::row).transpose(),
        Key::Binding(b) => h
            .bindings
            .get(&b)
            .map(|r| T::row(r.read(&base.bindings)))
            .transpose(),
        Key::Local(g, l) => h
            .graphs
            .get(&g)
            .and_then(|r| {
                r.locals.get(&l).map(|x| {
                    x.read(
                        r.source
                            .map_or(&[][..], |i| base.graphs[i].locals.as_slice()),
                    )
                })
            })
            .map(T::row)
            .transpose(),
        Key::Event(e) => w.current_members.event(e).map(T::row).transpose(),
        Key::Handler(h) => w.current_members.handler(h).map(T::row).transpose(),
        Key::MainEventGraph => w
            .current_members
            .main_event_graph()
            .as_ref()
            .map(T::row)
            .transpose(),
        Key::Node(g, n) => w
            .node_tables
            .get(&g)
            .and_then(|m| m.get(&n))
            .map(|n| T::row(n.node.as_ref()))
            .transpose(),
        Key::Presentation(g, n) => w
            .node_tables
            .get(&g)
            .and_then(|m| m.get(&n))
            .and_then(|n| n.presentation.as_ref())
            .map(T::row)
            .transpose(),
        Key::Wire(g, a, b, c, d) => w
            .wires
            .as_ref()
            .and_then(|w| w.graph_if_present(g))
            .and_then(|w| {
                w.edges.get(&EdgeKey {
                    from_node: a,
                    from_pin: b,
                    to_node: c,
                    to_pin: d,
                })
            })
            .map(|l| T::row(&l.edge))
            .transpose(),
        Key::Comment(g, id) => w
            .node_tables
            .get(&g)
            .and_then(|_| w.current_members.comments(g).get(&id))
            .map(T::row)
            .transpose(),
        Key::Group(g, id) => w
            .groups
            .get(&g)
            .and_then(|m| m.get(&id))
            .map(T::row)
            .transpose(),
        Key::GroupPins(g, id) => w
            .node_tables
            .get(&g)
            .and_then(|_| w.current_members.group_pins(g).get(&id))
            .map(T::row)
            .transpose(),
        Key::Route(g, id) => w
            .wires
            .as_ref()
            .and_then(|w| w.graph_if_present(g))
            .and_then(|w| w.routes.get(&id))
            .map(T::row)
            .transpose(),
    }
}
impl BlueprintWorkingDefinition {
    fn image(&self, key: Key) -> Result<Option<Image>, ProjectCommandError> {
        let Some(value) = project_row::<Value>(&self.state, key)? else {
            return Ok(None);
        };
        let order = match key.declaration() {
            Some(decl) if decl != DeclKey::MainEventGraph => {
                let (p, n) = self.state.declaration_neighbors(&decl)?;
                Some((p.map(Key::from), n.map(Key::from)))
            }
            _ => None,
        };
        Ok(Some(Image { value, order }))
    }
    pub fn record_value(&self, key: &Key) -> Result<Option<Value>, ProjectCommandError> {
        Ok(self.image(*key)?.map(Image::wire))
    }
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a Value, ProjectCommandError> {
    v.get(k)
        .ok_or_else(|| invalid(format!("missing Definition record field {k}")))
}
fn list<'a>(v: &'a Value, k: &str) -> Result<&'a [Value], ProjectCommandError> {
    field(v, k)?
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("invalid Definition record list"))
}
fn read<T: serde::de::DeserializeOwned>(v: &Value) -> Result<T, ProjectCommandError> {
    T::deserialize(v).map_err(|e| invalid(e.to_string()))
}
fn edge(g: GraphId, v: &Value) -> Result<Key, ProjectCommandError> {
    let k: EdgeKey = read(v)?;
    Ok(Key::Wire(g, k.from_node, k.from_pin, k.to_node, k.to_pin))
}

struct Scope {
    asset: AssetId,
    definition: DefinitionId,
}
impl Scope {
    fn new(w: &Working) -> Self {
        Self {
            asset: w.base.asset,
            definition: w.base.document.definition().id,
        }
    }
    fn node_address(&self, target: &Value) -> Result<(GraphId, NodeId), ProjectCommandError> {
        let (owner, GraphTarget::Definition { definition, graph }, node) =
            parse_node_target(&read(target)?)
                .ok_or_else(|| invalid("invalid Definition node address"))?;
        if owner != self.asset.into_raw() || definition != self.definition {
            return Err(invalid("node witness owner differs"));
        }
        Ok((graph, node))
    }
    fn record_keys(
        &self,
        delta: &Value,
        keys: &mut BTreeSet<Key>,
        depth: usize,
    ) -> Result<(), ProjectCommandError> {
        self.visit_keys(delta, depth, false, &mut |key| {
            keys.insert(key);
            Ok(())
        })
    }
}

/// Simulate a sparse removal from the stable chain. A run may contain both
/// neighbors of another changed key. Reversing this sequence precisely inserts
/// every row between the two surviving anchors present at that time.
fn remove_images(mut rows: BTreeMap<Key, Image>) -> Vec<BlueprintDefinitionRecordChange> {
    // A graph header can be removed only after its nested collections.
    let mut order: Vec<_> = rows.keys().copied().collect();
    order.sort_by_key(|k| matches!(k, Key::Graph(_)));
    let mut changes = Vec::with_capacity(order.len());
    for key in order {
        let image = rows.remove(&key).expect("record scheduled once");
        if let Some((previous, next)) = image.order {
            if let Some(left) = previous
                .and_then(|p| rows.get_mut(&p))
                .and_then(|i| i.order.as_mut())
            {
                left.1 = next;
            }
            if let Some(right) = next
                .and_then(|p| rows.get_mut(&p))
                .and_then(|i| i.order.as_mut())
            {
                right.0 = previous;
            }
        }
        changes.push(BlueprintDefinitionRecordChange {
            record: key,
            before: Some(image.wire()),
            after: None,
        });
    }
    changes
}
impl BlueprintWorkingDefinition {
    pub fn changed_record_keys(&self, delta: &Value) -> Result<BTreeSet<Key>, ProjectCommandError> {
        let mut keys = BTreeSet::new();
        Scope::new(&self.state).record_keys(delta, &mut keys, 0)?;
        Ok(keys)
    }
    /// Compare the two roots of an authorized component transition. The owning
    /// caller binds the source, cause, direction and resulting candidate.
    /// Numeric check inside an already admitted prepare window. Reading two
    /// current shape caches adds no authorization and never enlarges that
    /// window. Duplicate visits may overpay; they cannot truncate a row.
    pub fn paired_record_upper(
        &self,
        next: &Self,
        delta: &Value,
    ) -> Result<Upper, ProjectCommandError> {
        if self.id() != next.id() || self.asset() != next.asset() {
            return Err(invalid("Definition witness owners differ"));
        }
        let mut total = Shape::default();
        self.visit_changed_record_keys_for_quote(delta, |key| {
            let old = self.record_shape(&key);
            let new = next.record_shape(&key);
            if let Some(s) = old {
                total = total.checked_add(s)?;
            }
            if let Some(s) = new {
                total = total.checked_add(s)?;
            }
            if old.is_none() && new.is_none() {
                total.records = plus(total.records, 1)?;
            }
            Ok(())
        })?;
        total.upper()
    }
    /// Executing producers call this only after prepaying the actual key-set
    /// scratch. It mirrors record_changes' deduplication: a final large row
    /// does not reappear once for every earlier sub-action on that key.
    pub fn paired_unique_record_upper(
        &self,
        next: &Self,
        delta: &Value,
    ) -> Result<Upper, ProjectCommandError> {
        if self.id() != next.id() || self.asset() != next.asset() {
            return Err(invalid("Definition witness owners differ"));
        }
        let mut shape = Shape::default();
        for key in self.changed_record_keys(delta)? {
            let before = self.record_shape(&key);
            let after = next.record_shape(&key);
            for row in [before, after].into_iter().flatten() {
                shape = shape.checked_add(row)?;
            }
            if before.is_none() && after.is_none() {
                shape.records = plus(shape.records, 1)?;
            }
        }
        shape.upper()
    }
    pub fn record_changes(
        &self,
        next: &Self,
        delta: &Value,
    ) -> Result<Vec<BlueprintDefinitionRecordChange>, ProjectCommandError> {
        if self.asset() != next.asset() || self.id() != next.id() {
            return Err(invalid("Definition witness owners differ"));
        }
        let keys = self.changed_record_keys(delta)?;
        let mut retire = BTreeMap::new();
        let mut birth = BTreeMap::new();
        let mut changes = Vec::new();
        for key in keys {
            match (self.image(key)?, next.image(key)?) {
                (None, None) => {}
                (Some(b), None) => {
                    retire.insert(key, b);
                }
                (None, Some(a)) => {
                    birth.insert(key, a);
                }
                (Some(b), Some(mut a)) => {
                    // A wire can be disconnected then reinserted by the same
                    // sequence. Its endpoints identify it even if order moved.
                    if matches!(key, Key::Wire(..)) && b.order != a.order {
                        retire.insert(key, b);
                        birth.insert(key, a);
                    } else if serde_json::to_vec(&b.value).map_err(|e| invalid(e.to_string()))?
                        != serde_json::to_vec(&a.value).map_err(|e| invalid(e.to_string()))?
                    {
                        // Value edits precede all memberships, so the previous
                        // stable record order is exact in both images.
                        a.order = b.order;
                        changes.push(BlueprintDefinitionRecordChange {
                            record: key,
                            before: Some(b.wire()),
                            after: Some(a.wire()),
                        });
                    }
                }
            }
        }
        changes.extend(remove_images(retire));
        changes.extend(remove_images(birth).into_iter().rev().map(|c| {
            BlueprintDefinitionRecordChange {
                record: c.record,
                before: None,
                after: c.before,
            }
        }));
        Ok(changes)
    }
}

type Upper = cell_project::ProjectDomainTypedActionUpperBound;
fn overflow() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        "Definition record witness arithmetic overflow",
    )
}
fn plus(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b).ok_or_else(overflow)
}
fn times(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b).ok_or_else(overflow)
}
impl BlueprintWorkingDefinition {
    fn member_key(path: &str) -> Result<Key, ProjectCommandError> {
        let (family, id) = path
            .rsplit_once('/')
            .ok_or_else(|| invalid("missing member witness path"))?;
        if family.ends_with("/variables") {
            Ok(Key::Variable(
                id.parse()
                    .map_err(|_| invalid("invalid variable witness"))?,
            ))
        } else if family.ends_with("/interfaces") {
            Ok(Key::Interface(
                id.parse()
                    .map_err(|_| invalid("invalid interface witness"))?,
            ))
        } else {
            Err(invalid("unknown member witness"))
        }
    }
    fn source_shape(&self, key: Key) -> Result<Shape, ProjectCommandError> {
        self.record_shape(&key)
            .ok_or_else(|| invalid("missing current Definition record shape"))
    }
    pub fn record_witness_prepare_upper(
        &self,
        request: &SemanticActionRequest,
        request_bytes: u64,
    ) -> Result<Upper, ProjectCommandError> {
        self.prospective_record_shape(request, request_bytes)?
            .upper()
    }
    pub fn prospective_record_shape(
        &self,
        request: &SemanticActionRequest,
        request_bytes: u64,
    ) -> Result<Shape, ProjectCommandError> {
        let state = &self.state;
        let path = match &request.target.identity {
            cell_semantics::SemanticIdentity::DocumentPath { path, .. } => path.as_str(),
            _ => return Err(invalid("missing witness target")),
        };
        let shape = match request.operation.as_str() {
            "blueprint.node_create" | "blueprint.library_call_create" => {
                node_budget::witness_created_node_shape(state, request)?
                    .checked_add(Shape::presentation_upper())?
            }
            "blueprint.node_delete" | "blueprint.nodes_delete" => {
                node_budget::delete_witness_shape(state, request, request_bytes)?
            }
            "blueprint.pin_connect" | "blueprint.pin_disconnect" => {
                let c = state
                    .wire_prepare_upper(request, request_bytes)?
                    .ok_or_else(|| invalid("missing wire witness cost"))?;
                Shape::wire_upper()
                    .scaled(c.removed as u64 + 1)?
                    .checked_add(Shape::routes_upper(c.routes as u64, c.route_wire)?)?
            }
            "blueprint.property_set"
                if crate::project_adapter::argument_text(request, "blueprint.property_name")
                    .is_ok_and(|property| {
                        crate::project_adapter::node_dimension(property).is_some()
                    }) =>
            {
                Shape::presentation_upper().scaled(2)?
            }
            "blueprint.property_set" if matches!(request.arguments.get("blueprint.property_name"),Some(SemanticValue::Text(s)) if crate::author_signature::signature_preserving_property(s)) =>
            {
                let (g, n) = node_budget::cost_key(path)
                    .ok_or_else(|| invalid("invalid node witness path"))?;
                self.source_shape(Key::Node(g, n))?
                    .scaled(2)?
                    .checked_add(Shape::presentation_upper())?
            }
            "blueprint.library_error_mode" | "blueprint.property_set" => {
                node_budget::pin_witness_shape(state, request, request_bytes)?
            }
            "blueprint.node_move" | "blueprint.nodes_move" => {
                let mut shape = Shape::default();
                let mut visit = |target: &SemanticRef| -> Result<(), ProjectCommandError> {
                    let cell_semantics::SemanticIdentity::DocumentPath { path, .. } =
                        &target.identity
                    else {
                        return Err(invalid("invalid move witness"));
                    };
                    let key = node_budget::cost_key(path.as_str())
                        .ok_or_else(|| invalid("invalid move witness address"))?;
                    shape = shape.checked_add(Shape::presentation_upper().scaled(2)?)?;
                    if let Some(refs) = state.current_members.references.node_refs(key) {
                        refs.try_visit_borrowed(|r, _| {
                            if let node_indexes::AttachmentRef::Group(g) = r {
                                shape = shape.checked_add(
                                    self.source_shape(Key::Group(key.0, *g))?.scaled(2)?,
                                )?;
                            }
                            Ok::<_, ProjectCommandError>(())
                        })?;
                    }
                    Ok(())
                };
                if request.operation.as_str() == "blueprint.nodes_move" {
                    let Some(SemanticValue::List(ids)) = request.arguments.get("blueprint.nodes")
                    else {
                        return Err(invalid("missing move selection"));
                    };
                    for v in ids {
                        let SemanticValue::Reference(r) = v else {
                            return Err(invalid("move selection requires references"));
                        };
                        visit(r)?;
                    }
                } else {
                    visit(&request.target)?;
                }
                shape
            }
            "behavior.variable_set" | "behavior.interface_set" => {
                self.source_shape(Self::member_key(path)?)?.scaled(2)?
            }
            _ => {
                return Err(invalid(
                    "compound Definition producer must supply its actual witness shape",
                ));
            }
        };
        shape.checked_add(Shape::request_values(request, request_bytes)?)
    }
    fn step_source_shape(
        &self,
        delta: &Value,
        depth: usize,
        shape: &mut Shape,
    ) -> Result<(), ProjectCommandError> {
        if depth > 1 {
            return Err(invalid("nested Definition sequence"));
        }
        if let Some(seq) = delta.get("definition_sequence") {
            for s in list(seq, "steps")? {
                self.step_source_shape(s, depth + 1, shape)?;
            }
            return Ok(());
        }
        let extra = if delta.get("member").is_some() {
            let path = delta
                .get("target")
                .and_then(|v| v.get("identity"))
                .and_then(|v| v.get("path"))
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("missing member witness path"))?;
            self.record_shape(&Self::member_key(path)?)
                .unwrap_or_default()
                .scaled(2)?
        } else if let Some(edit) = delta.get("edit") {
            let (g, n) = delta
                .get("target")
                .and_then(|v| v.get("identity"))
                .and_then(|v| v.get("path"))
                .and_then(Value::as_str)
                .and_then(node_budget::cost_key)
                .ok_or_else(|| invalid("invalid node witness address"))?;
            if edit.get("field").and_then(Value::as_str) == Some("Presentation") {
                Shape::presentation_upper().scaled(2)?
            } else {
                self.record_shape(&Key::Node(g, n))
                    .unwrap_or_default()
                    .scaled(2)?
            }
        } else {
            Shape::default()
        };
        *shape = shape.checked_add(extra)?;
        let rows = if let Some(d) = delta.get("definition_declarations") {
            2 * list(d, "edits")?.len()
        } else if delta.get("member").is_some()
            || delta.get("edit").is_some()
            || delta.get("node_insert").is_some()
        {
            2
        } else if delta.get("moves").is_some() {
            list(delta, "moves")?.len()
                + delta
                    .get("groups")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len)
        } else {
            let (mut count, w, runs, routes) = if let Some(d) = delta.get("node_delete") {
                let mut n = 0;
                for r in list(d, "node_runs")? {
                    n += 2 * list(r, "nodes")?.len();
                }
                for r in list(d, "handler_runs")? {
                    n += list(r, "handlers")?.len();
                }
                for k in ["comments", "groups", "events", "group_pins"] {
                    n += list(d, k)?.len();
                }
                (n, field(d, "wires")?, "runs", "routes")
            } else if let Some(p) = delta.get("pin_shape") {
                (
                    2 + list(p, "group_pins")?.len(),
                    field(p, "removal")?,
                    "runs",
                    "routes",
                )
            } else if let Some(w) = delta.get("wire_patch") {
                (1, w, "removed_runs", "removed_routes")
            } else {
                return Err(invalid("unknown Definition witness delta"));
            };
            for r in list(w, runs)? {
                count += 2 * list(r, "edges")?.len();
            }
            count + list(w, routes)?.len()
        };
        shape.records = plus(shape.records, rows as u64)?;
        Ok(())
    }
    pub fn record_witness_transition_upper(
        &self,
        delta: &Value,
        input_bytes: u64,
    ) -> Result<Upper, ProjectCommandError> {
        let mut shape = Shape::raw_input(delta, input_bytes)?;
        self.step_source_shape(delta, 0, &mut shape)?;
        shape.upper()
    }

    pub fn intrinsic_record_refresh_upper(
        &self,
        delta: &Value,
        input_bytes: u64,
    ) -> Result<cell_project::ProjectDomainTransitionUpperBound, ProjectCommandError> {
        let mut shape = Shape::raw_input(delta, input_bytes)?;
        self.step_source_shape(delta, 0, &mut shape)?;
        self.record_refresh_upper_for_shape(shape)
    }

    pub fn record_refresh_upper_for_shape(
        &self,
        shape: Shape,
    ) -> Result<cell_project::ProjectDomainTransitionUpperBound, ProjectCommandError> {
        let rows = usize::try_from(shape.records).map_err(|_| overflow())?;
        let cache = self
            .state
            .witness_shapes
            .as_ref()
            .ok_or_else(|| invalid("missing Definition witness shape index"))?;
        let paths = cache.refresh_upper(rows)?;
        let owner = std::mem::size_of::<WitnessRowShapes>() as u64 + 96;
        let retained = plus(owner, paths.retained_shallow_bytes)?;
        let writes = plus(owner, paths.staged_shallow_bytes)?;
        // Sparse stable-key set used by refresh; the count-only canonical codec
        // holds no DOM. Include typed identity/target parsing scratch and the
        // temporary retained root wrapper separately from actual tree paths.
        let key_scratch = times(
            shape.records,
            (12 * std::mem::size_of::<Key>() + 1024) as u64,
        )?;
        let stage = plus(writes, key_scratch)?;
        let scan = times(
            2,
            plus(shape.compact_bytes, plus(shape.fields, shape.items)?)?,
        )?;
        Ok(cell_project::ProjectDomainTransitionUpperBound {
            peak: Upper {
                work_units: plus(stage, scan)?,
                staged_bytes: stage,
                resident_bytes: stage,
            },
            retained_resident_bytes: Some(retained),
        })
    }
    pub fn witness_and_refresh_upper(&self, shape: Shape) -> Result<Upper, ProjectCommandError> {
        let a = shape.upper()?;
        let b = self.record_refresh_upper_for_shape(shape)?.peak;
        Ok(Upper {
            work_units: plus(a.work_units, b.work_units)?,
            staged_bytes: plus(a.staged_bytes, b.staged_bytes)?,
            resident_bytes: plus(a.resident_bytes, b.resident_bytes)?,
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "definition_record_witness/tests.rs"]
mod tests;

// The component measures pretty JSON at attachment.source.definition. Hosts
// nesting it deeper pay extra indentation once per line. Count only changed
// rows and the affected containers' closing lines (empty arrays/maps have none).
#[derive(Default)]
struct Lines(i64);

impl std::io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.iter().filter(|&&b| b == b'\n').count() as i64;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl RowSink for Lines {
    fn row<T: ?Sized + Serialize>(value: &T) -> Result<Self, ProjectCommandError> {
        let mut lines = Self(1); // the row's leading newline
        serde_json::to_writer_pretty(&mut lines, value).map_err(|e| invalid(e.to_string()))?;
        Ok(lines)
    }
}

impl BlueprintWorkingDefinition {
    pub(crate) fn graph_edit_lines(
        &self,
        graph: &BlueprintWorkingGraph,
        keys: &BTreeSet<Key>,
    ) -> Result<i64, ProjectCommandError> {
        let presentations = self
            .state
            .indexes()
            .presentation_count(graph.graph)
            .ok_or_else(|| invalid("missing graph presentation count"))?;
        let closing = [
            graph.node_count(),
            presentations,
            graph.connection_count(),
            graph.comments().len(),
            graph.groups_iter().len(),
            graph.group_pins().len(),
            graph.routes_iter().len(),
            self.events().len(),
            self.handlers().len(),
        ]
        .into_iter()
        .filter(|count| *count != 0)
        .count() as i64;
        keys.iter().try_fold(closing, |sum, &key| {
            Ok(sum
                + project_row::<Lines>(&self.state, key)?
                    .unwrap_or_default()
                    .0)
        })
    }
}
