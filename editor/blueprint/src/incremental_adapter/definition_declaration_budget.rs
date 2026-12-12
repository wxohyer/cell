//! Preflight of the normalized Definition record constructor and its inverse.
//! Input traversal must already be paid; old row shapes are cached with their
//! immutable source. The numeric API never resolves a candidate to quote it.
use super::super::definition_record_witness::BlueprintDefinitionWitnessShape as Shape;
use super::*;
use cell_project::{
    ProjectDomainTransitionUpperBound as Transition, ProjectDomainTypedActionUpperBound as Upper,
};
use serde_json::Value;
#[path = "definition_library_replacement.rs"]
mod library_replacement;
use super::cost_math::{mul, sum};
fn fail() -> ProjectCommandError {
    invalid("Definition quote overflow")
}
fn map_unit(fields: u64, arrays: u64, items: u64, strings: u64, bytes: u64) -> Shape {
    Shape {
        records: 1,
        objects: 1,
        fields,
        arrays,
        items,
        strings,
        compact_bytes: bytes,
    }
}
fn aggregate(a: Upper, b: Upper) -> Result<Upper, ProjectCommandError> {
    Ok(Upper {
        work_units: sum(&[a.work_units, b.work_units])?,
        staged_bytes: sum(&[a.staged_bytes, b.staged_bytes])?,
        resident_bytes: sum(&[a.resident_bytes, b.resident_bytes])?,
    })
}
#[derive(Default)]
struct Scope {
    shape: Shape, // sources and outputs of actual canonical rows
    rows: usize,
    ports: usize,
    nodes: usize,
    wires: usize,
    scan: u64,
}
impl Scope {
    fn row(&mut self, shape: Shape) -> Result<(), ProjectCommandError> {
        self.shape = self.shape.checked_add(shape)?;
        self.rows = self.rows.checked_add(1).ok_or_else(fail)?;
        Ok(())
    }
    fn pin_values(&mut self, n: usize, text: u64) -> Result<(), ProjectCommandError> {
        // A persisted declaration port owns an ID, spelling and PinType. An
        // endpoint can store both a Pin ID and the expanded PinDefinition. A
        // nominal type carries at most two IDs; name/label may each emit the
        // actual port name (escape expansion paid separately as input bytes).
        self.ports = self.ports.checked_add(n).ok_or_else(fail)?;
        let ports = Shape {
            objects: 3,
            fields: 12,
            arrays: 0,
            items: 3,
            strings: 17,
            compact_bytes: 768,
            records: 0,
        }
        .scaled(n as u64)?;
        self.shape = self.shape.checked_add(ports)?.checked_add(Shape {
            compact_bytes: mul(text, 4)?,
            ..Default::default()
        })?;
        Ok(())
    }
    fn node(&mut self, count: usize) -> Result<(), ProjectCommandError> {
        self.nodes = self.nodes.checked_add(count).ok_or_else(fail)?;
        // NodeData in these constructors carries ID, template, label, enabled,
        // selected property, arity, fixed and dynamic pin lists. Additional
        // dynamic port entries are charged by pin_values, not by graph size.
        self.shape = self
            .shape
            .checked_add(map_unit(10, 2, 4, 16, 768).scaled(count as u64)?)?
            .checked_add(Shape::presentation_upper().scaled(count as u64)?)?;
        Ok(())
    }
    fn charge(
        &self,
        d: &BlueprintWorkingDefinition,
        input: u64,
        staged_prepare: bool,
    ) -> Result<Upper, ProjectCommandError> {
        let (stage, retained) = d
            .state
            .declaration_paths_upper(self.rows, self.ports, self.nodes, self.wires)?;
        let witness = d.witness_and_refresh_upper(self.shape)?;
        let allocations = sum(&[stage, self.scan, input])?;
        let input_work = mul(input, 4)?;
        // Current-record decode, exact old spelling comparison, typed DTO and
        // proposed reducer in A are separate traversals from actual replay.
        // The witness DOM/byte bill bounds each touched typed/JSON payload and
        // the constructor's temporaries; count both when a producer stages a
        // private working root before emitting the delta.
        let witness = if staged_prepare {
            aggregate(witness, witness)?
        } else {
            witness
        };
        aggregate(
            witness,
            Upper {
                work_units: sum(&[mul(allocations, 2)?, input_work])?,
                staged_bytes: sum(&[stage, input])?,
                resident_bytes: sum(&[stage.max(retained), input])?,
            },
        )
    }
}
impl BlueprintWorkingDefinition {
    pub fn declaration_prepare_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        let op = r.operation.as_str();
        if !matches!(
            op,
            "behavior.graph_create"
                | "behavior.graph_rename"
                | "behavior.variable_create"
                | "behavior.binding_create"
                | "behavior.event_create"
                | "behavior.function_create"
                | "behavior.task_create"
        ) {
            return Ok(None);
        }
        let mut s = Scope::default();
        let arguments = Shape::from_value(&r.arguments)?;
        // Graph/header, declaration ID, label, tag and small fixed wrappers.
        // The supplied request arguments cover names and literal structure.
        s.row(map_unit(7, 2, 0, 10, 512))?;
        s.shape = s.shape.checked_add(arguments)?;
        if op == "behavior.graph_rename" {
            let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &r.target.identity
            else {
                return Err(invalid("graph header path missing"));
            };
            let graph = node_budget::cost_graph(path.as_str())
                .ok_or_else(|| invalid("graph header path invalid"))?;
            let actual = self
                .record_shape(&crate::BlueprintDefinitionRecordKey::Graph(graph))
                .ok_or_else(|| invalid("graph header quote absent"))?;
            s.shape = s.shape.checked_add(actual.scaled(2)?)?;
        }
        let count = |k: &str| match r.arguments.get(k) {
            Some(SemanticValue::List(v)) => v.len(),
            _ => 0,
        };
        let n = count("behavior.inputs")
            .checked_add(count("behavior.outputs"))
            .ok_or_else(fail)?;
        let callable = matches!(op, "behavior.function_create" | "behavior.task_create");
        if callable {
            // Explicit graph/interface plus entry/return and one wire. The
            // declaration owns its ports and the endpoints own their expanded
            // shapes, including one execution link.
            s.row(map_unit(11, 3, 0, 16, 768))?;
            s.node(2)?;
            s.wires = 1;
            s.shape = s.shape.checked_add(Shape::wire_upper())?;
            s.pin_values(
                n.checked_mul(2)
                    .and_then(|n| n.checked_add(4))
                    .ok_or_else(fail)?,
                input,
            )?;
        } else if op == "behavior.event_create" {
            s.pin_values(n, input)?;
        }
        Ok(Some(s.charge(self, input, true)?))
    }
    /// Borrowed effect quote for both directions, including arbitrary inputs
    /// that the strict decoder will reject. No deserialized Definition rows or
    /// fake accepted root are created to obtain this bound.
    pub fn declaration_transition_upper(
        &self,
        delta: &Value,
        reverse: bool,
        input: u64,
    ) -> Result<Option<Transition>, ProjectCommandError> {
        self.declaration_transition_upper_in(delta, reverse, input, true)
    }
    fn declaration_transition_upper_in(
        &self,
        delta: &Value,
        reverse: bool,
        input: u64,
        verified_replacement: bool,
    ) -> Result<Option<Transition>, ProjectCommandError> {
        let Some(p) = delta.get("definition_declarations") else {
            return Ok(None);
        };
        let rows = p
            .get("edits")
            .and_then(|v| v.as_array())
            .ok_or_else(|| invalid("Declaration edits absent"))?;
        if rows.len() > 16_384 {
            return Err(invalid("Declaration edits exceed limit"));
        }
        let mut s = Scope::default();
        s.shape = Shape::from_value(p)?;
        let mut epoch = None;
        for row in rows {
            let k = row
                .get("key")
                .ok_or_else(|| invalid("declaration key missing"))?;
            let key = json_key(k)?;
            if let DeclKey::Local(g, _) = key
                && let Some(h) = self.state.headers.as_ref().and_then(|h| h.graphs.get(&g))
            {
                s.scan = sum(&[s.scan, mul(h.locals.len() as u64 + 1, 1152)?])?;
            }
            if let DeclKey::Node(g, _) = key {
                if self.state.indexes().is_function_graph(g)
                    || [row.get("before"), row.get("after")]
                        .into_iter()
                        .flatten()
                        .any(|v| {
                            v.get("node")
                                .and_then(|n| n.get("node"))
                                .and_then(|n| n.get("template"))
                                .and_then(Value::as_str)
                                .is_some_and(|s| {
                                    s.eq_ignore_ascii_case("function_entry") || s == "FunctionEntry"
                                })
                        })
                {
                    s.scan = sum(&[s.scan, self.callable_graph_scan(g)?])?;
                }
            } else if matches!(key, DeclKey::Interface(_)) {
                for v in [row.get("before"), row.get("after")].into_iter().flatten() {
                    if let Some(g) = v
                        .get("interface")
                        .and_then(|i| i.get("graph"))
                        .and_then(Value::as_str)
                        .and_then(|id| id.parse().ok())
                    {
                        s.scan = sum(&[s.scan, self.callable_graph_scan(g)?])?;
                    }
                }
            }

            s.selected(self, WKey::from(key))?;
            if matches!(
                key,
                DeclKey::Variable(_)
                    | DeclKey::Interface(_)
                    | DeclKey::Local(..)
                    | DeclKey::Event(_)
            ) {
                s.user_nodes(self, key, 0)?;
            }
            if let DeclKey::LibraryImport(id) = key {
                if epoch.is_some() {
                    return Err(invalid(
                        "multiple library epochs require distinct original operations",
                    ));
                }
                // Source and selected destination both participate in proof of
                // the exact creation plan, including when reversing a first
                // import. Size the actual entire incoming row and its refs.
                let dest = row
                    .get(if reverse { "before" } else { "after" })
                    .and_then(|v| v.get("library_import"));
                let other = row
                    .get(if reverse { "after" } else { "before" })
                    .and_then(|v| v.get("library_import"));
                let mut current = self.state.current_published_metadata_size()?;
                if verified_replacement
                    && let (Some(source), Some(dest)) = (other, dest)
                    && let Some(retained) = self.current_library_import(id)
                    // Even if the outer operation tag is forged, this
                    // borrowed source scan stays within paid wire width.
                    && self
                        .record_shape(&WKey::LibraryImport(id))
                        .is_some_and(|shape| shape.compact_bytes <= input)
                    && library_replacement::transition_matches(retained, source, dest, reverse)
                {
                    current = self.publication_without_library(current, retained)?;
                }
                epoch = Some(raw_epoch_upper(
                    self,
                    current,
                    dest.or(other)
                        .ok_or_else(|| invalid("empty library epoch edit"))?,
                )?);
            }
            // Key is a bounded shallow enum of fixed ID strings. Its metadata
            // can be inspected without deserializing row payloads here.
            let node = k.get("node").is_some();
            let wire = k.get("wire").is_some();
            if node {
                s.nodes += 1;
            } else if wire {
                s.wires += 1;
            } else {
                s.rows += 1;
            }
            for v in [row.get("before"), row.get("after")].into_iter().flatten() {
                for (name, keys) in [
                    ("interface", &["inputs", "outputs"][..]),
                    ("event", &["parameters"][..]),
                ] {
                    if let Some(v) = v.get(name) {
                        for key in keys {
                            s.ports = s
                                .ports
                                .checked_add(
                                    v.get(*key).and_then(Value::as_array).map_or(0, Vec::len),
                                )
                                .ok_or_else(fail)?;
                        }
                    }
                }
                if let Some(n) = v.get("node").and_then(|v| v.get("node")) {
                    s.ports = s
                        .ports
                        .checked_add(n.get("pins").and_then(Value::as_array).map_or(0, Vec::len))
                        .ok_or_else(fail)?;
                }
            }
        }
        // Each normalized node record can also change a presentation key; the
        // externally tagged input shape contains all literal before/after rows.
        s.shape.records = (rows.len() as u64 + s.nodes as u64)
            .checked_mul(2)
            .ok_or_else(fail)?;
        let mut peak = s.charge(self, input, false)?;
        if let Some(u) = epoch {
            peak = aggregate(peak, u)?;
        }
        let retained = self.state.declaration_retained_upper(rows, reverse, 0)?;
        Ok(Some(Transition {
            peak: Upper {
                resident_bytes: peak.resident_bytes.max(retained.unwrap_or(0)),
                ..peak
            },
            retained_resident_bytes: retained,
        }))
    }
    pub(crate) fn sequence_declaration_retained_upper(
        &self,
        delta: &Value,
        reverse: bool,
        prior: usize,
    ) -> Result<Option<u64>, ProjectCommandError> {
        let edits = delta["definition_declarations"]["edits"]
            .as_array()
            .filter(|rows| rows.len() <= 16_384)
            .ok_or_else(|| invalid("Declaration edits missing or exceed limit"))?;
        self.state.declaration_retained_upper(edits, reverse, prior)
    }
}
/// Maximum shape of the records built by one handler factory invocation. UI
/// supplies the actual numeric host schema: parameter count, total UTF-8 name
/// bytes and maximum encoded PinType from that same checked widget descriptor.
/// The source owner's graph extent is deliberately absent from the output.
fn event_scope(host: (u64, u64, u64), input: u64) -> Result<Scope, ProjectCommandError> {
    let (n, names, width) = host;
    if n > 256 || names > 256 * 1024 || width > 4096 {
        return Err(invalid("handler port shape exceeds persistent bounds"));
    }
    let mut s = Scope::default();
    // Graph header, main-event selector, event, binding, and handler. An
    // already present handler may instead replace only its event's label.
    for shape in [
        map_unit(4, 1, 0, 8, 256),
        map_unit(1, 0, 0, 2, 96),
        map_unit(6, 1, 0, 12, 512),
        map_unit(3, 0, 0, 6, 256),
        map_unit(6, 0, 0, 12, 512),
    ] {
        s.row(shape)?;
    }
    // A BeginPlay row is born and can then be reconfigured with current
    // event parameters. A selected graph placement has a real presentation.
    s.node(2)?;
    s.pin_values(
        usize::try_from(2 * n + 2).map_err(|_| fail())?,
        add_text(names, input)?,
    )?;
    // PinType may refer to a compound nominal owner. The UTF-8 bytes are
    // counted per declared and emitted pin, not charged for every graph row.
    s.shape.compact_bytes = sum(&[
        s.shape.compact_bytes,
        mul(mul(n, width)?, 4)?,
        mul(input, 8)?,
    ])?;
    Ok(s)
}
fn add_text(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    sum(&[a, b])
}
impl BlueprintWorkingDefinition {
    pub fn handler_prepare_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
        host: (u64, u64, u64),
    ) -> Result<Option<Upper>, ProjectCommandError> {
        if !matches!(
            r.operation.as_str(),
            "behavior.event_handler_ensure" | "behavior.event_handler_bind"
        ) {
            return Ok(None);
        }
        let mut s = event_scope(host, input)?;
        // Existing-target match and placement visit actual rows in one graph;
        // each comparison may inspect its host name and a single slot local ID.
        s.scan = mul((self.handlers().len() + 1) as u64, 512)?;
        if let Some(g) = self.main_graph() {
            let count = self.state.node_tables.get(&g).map_or(0, |m| m.len());
            s.scan = sum(&[
                s.scan,
                mul(count as u64, (size_of::<NodePresentation>() + 64) as u64)?,
            ])?;
        }
        // A retained custom event can carry existing parameters not repeated in
        // the action. Its row shape bounds that actual input and output vector.
        for e in self.events() {
            if r.arguments.get("behavior.event").is_some()
                || r.arguments.get("behavior.handler").is_some()
                || r.operation.as_str() == "behavior.event_handler_ensure"
            {
                // Numeric partial order on dimensions, not summation of
                // unrelated owning rows. Only one existing event can be used.
                if let Some(shape) =
                    self.record_shape(&crate::BlueprintDefinitionRecordKey::Event(e.id))
                {
                    s.scan = sum(&[s.scan, shape.compact_bytes])?;
                }
            }
        }
        let max = self
            .events()
            .filter_map(|e| self.record_shape(&crate::BlueprintDefinitionRecordKey::Event(e.id)))
            .fold(Shape::default(), |a, b| Shape {
                records: a.records.max(b.records),
                compact_bytes: a.compact_bytes.max(b.compact_bytes),
                objects: a.objects.max(b.objects),
                fields: a.fields.max(b.fields),
                arrays: a.arrays.max(b.arrays),
                items: a.items.max(b.items),
                strings: a.strings.max(b.strings),
            });
        s.shape = s.shape.checked_add(max.scaled(4)?)?;
        s.ports = s
            .ports
            .checked_add(usize::try_from(max.items.min(256)).map_err(|_| fail())?)
            .ok_or_else(fail)?;
        Ok(Some(s.charge(self, input, true)?))
    }
    /// Additional cost above the original, independently paid empty factory
    /// opener. The fresh root has one graph and no nodes, relations or slots.
    pub fn first_handler_prepare_upper(
        input: u64,
        host: (u64, u64, u64),
    ) -> Result<Upper, ProjectCommandError> {
        let s = event_scope(host, input)?;
        let (stage, retained) =
            Working::fresh_seed_declaration_paths_upper(s.rows, s.ports, s.nodes, s.wires)?;
        // In addition to the actual touched rows, the absent constructor
        // materializes exactly its new tiny author DTO, validates its host and
        // original canonical record, and encodes two copies for paired diffs.
        let mut whole = s.shape;
        whole = whole.checked_add(map_unit(16, 10, 2, 22, 1600))?; // Definition root plus base graph
        whole = whole.checked_add(map_unit(6, 3, 1, 12, 512))?; // Attachment header/slot/maps
        let witness = whole.upper()?;
        aggregate(
            aggregate(witness, witness)?,
            Upper {
                work_units: mul(sum(&[stage, input])?, 4)?,
                staged_bytes: sum(&[stage, input])?,
                resident_bytes: sum(&[stage.max(retained), input])?,
            },
        )
    }
}
use crate::BlueprintDefinitionRecordKey as WKey;
fn original_path(r: &SemanticActionRequest) -> Result<&str, ProjectCommandError> {
    match &r.target.identity {
        cell_semantics::SemanticIdentity::DocumentPath { path, .. } => Ok(path.as_str()),
        _ => Err(invalid("expected complete declaration path")),
    }
}
fn typed_last<T: cell_id::TypedCellId>(path: &str) -> Result<T, ProjectCommandError> {
    let raw = path.rsplit('/').next().ok_or_else(fail)?;
    raw.parse()
        .map_err(|_| invalid("invalid typed declaration locator"))
}
impl Scope {
    fn selected(
        &mut self,
        d: &BlueprintWorkingDefinition,
        key: WKey,
    ) -> Result<(), ProjectCommandError> {
        if let Some(shape) = d.record_shape(&key) {
            self.shape = self.shape.checked_add(shape.scaled(2)?)?;
            self.scan = sum(&[self.scan, shape.compact_bytes])?;
        }
        Ok(())
    }
    fn selected_node(
        &mut self,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        n: NodeId,
        delta_pins: usize,
    ) -> Result<(), ProjectCommandError> {
        let s = d.state.as_ref();
        let Some(row) = s.node_tables.get(&g).and_then(|m| m.get(&n)) else {
            return Err(invalid("quoted consumer missing"));
        };
        self.nodes = self.nodes.checked_add(1).ok_or_else(fail)?;
        self.selected(d, WKey::Node(g, n))?;
        self.selected(d, WKey::Presentation(g, n))?;
        self.ports = self
            .ports
            .checked_add(row.node.pins.len())
            .and_then(|n| n.checked_add(delta_pins))
            .ok_or_else(fail)?;
        let w = s
            .wires
            .as_ref()
            .and_then(|v| v.graph_if_present(g))
            .ok_or_else(|| invalid("quoted graph wires missing"))?;
        for p in &row.node.pins {
            if let Some(groups) = s.current_members.references.pin_refs(g, n, *p) {
                groups.try_visit_borrowed(|group, _| {
                    self.selected(d, WKey::GroupPins(g, *group))?;
                    self.rows = self.rows.checked_add(1).ok_or_else(fail)?;
                    Ok::<_, ProjectCommandError>(())
                })?;
            }
            for index in [&w.incoming, &w.outgoing] {
                if let Some(adj) = index.get(&(n, *p)) {
                    adj.edges.try_visit_borrowed(|e, _| {
                        self.selected(
                            d,
                            WKey::Wire(g, e.from_node, e.from_pin, e.to_node, e.to_pin),
                        )?;
                        if let Some(id) = w.edge_route.get(e) {
                            self.selected(d, WKey::Route(g, *id))?;
                            self.rows = self.rows.checked_add(1).ok_or_else(fail)?;
                        }
                        self.wires = self.wires.checked_add(1).ok_or_else(fail)?;
                        Ok::<_, ProjectCommandError>(())
                    })?;
                }
            }
        }
        Ok(())
    }
    fn user_nodes(
        &mut self,
        d: &BlueprintWorkingDefinition,
        key: DeclKey,
        port_delta: usize,
    ) -> Result<(), ProjectCommandError> {
        let users = d
            .state
            .indexes()
            .declaration_users
            .as_ref()
            .ok_or_else(|| invalid("indexed Definition node users absent"))?;
        if let Some(set) = users.refs(key) {
            set.try_visit_borrowed(|(g, n), _| self.selected_node(d, *g, *n, port_delta))?;
        }
        Ok(())
    }
}
impl BlueprintWorkingDefinition {
    /// Domain portion only. The owner separately prices Slot overrides, host
    /// callbacks, and outer UI changed-row projection. All selected source
    /// values are borrowed/indexed after the outer quote-work prepayment.
    fn callable_graph_scan(&self, g: GraphId) -> Result<u64, ProjectCommandError> {
        let nodes = self.state.node_tables.get(&g).map_or(0, |m| m.len());
        mul(nodes as u64 + self.interface_count() as u64 + 1, 256)
    }
    pub fn declaration_mutation_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        let op = r.operation.as_str();
        if !matches!(
            op,
            "behavior.graph_delete"
                | "behavior.variable_set"
                | "behavior.variable_delete"
                | "behavior.interface_create"
                | "behavior.interface_set"
                | "behavior.interface_delete"
                | "behavior.local_create"
                | "behavior.local_set"
                | "behavior.local_delete"
                | "behavior.binding_remove"
                | "behavior.handler_remove"
                | "behavior.event_set"
                | "behavior.event_delete"
        ) {
            return Ok(None);
        }
        let path = original_path(r)?;
        let mut s = Scope::default();
        s.row(map_unit(11, 3, 1, 17, 768))?;
        s.shape = s.shape.checked_add(Shape::from_value(&r.arguments)?)?;
        let count = |name: &str| match r.arguments.get(name) {
            Some(SemanticValue::List(v)) => v.len(),
            _ => 0,
        };
        let ports = count("behavior.inputs") + count("behavior.outputs");
        s.pin_values(ports.checked_add(2).ok_or_else(fail)?, input)?;
        let key = match op {
            "behavior.graph_delete" => {
                let g = node_budget::cost_graph(path)
                    .ok_or_else(|| invalid("graph deletion quote address"))?;
                let t = self
                    .state
                    .node_tables
                    .get(&g)
                    .ok_or_else(|| invalid("graph deletion scope absent"))?;
                for (n, _) in t.iter() {
                    s.selected_node(self, g, *n, 0)?;
                }
                let header = self
                    .state
                    .headers
                    .as_ref()
                    .and_then(|h| h.graphs.get(&g))
                    .ok_or_else(|| invalid("graph header scope absent"))?;
                for (id, _) in header.locals.iter() {
                    s.selected(self, WKey::Local(g, *id))?;
                    s.rows += 1;
                }
                {
                    self.state.graph_groups(g).try_visit_borrowed(|id, _| {
                        s.selected(self, WKey::Group(g, *id))?;
                        s.rows += 1;
                        Ok::<_, ProjectCommandError>(())
                    })?;
                }
                self.state
                    .current_members
                    .comments(g)
                    .try_visit_borrowed(|id, _| {
                        s.selected(self, WKey::Comment(g, *id))?;
                        s.rows += 1;
                        Ok::<_, ProjectCommandError>(())
                    })?;
                self.state
                    .current_members
                    .group_pins(g)
                    .try_visit_borrowed(|id, _| {
                        s.selected(self, WKey::GroupPins(g, *id))?;
                        s.rows += 1;
                        Ok::<_, ProjectCommandError>(())
                    })?;
                Some(DeclKey::Graph(g))
            }
            "behavior.local_create" | "behavior.interface_create" => None,
            "behavior.local_set" | "behavior.local_delete" => {
                let (g, _) = path
                    .rsplit_once("/locals/")
                    .ok_or_else(|| invalid("local source absent"))?;
                Some(DeclKey::Local(
                    node_budget::cost_graph(g).ok_or_else(|| invalid("local graph absent"))?,
                    typed_last(path)?,
                ))
            }
            "behavior.variable_set" | "behavior.variable_delete" => {
                Some(DeclKey::Variable(typed_last(path)?))
            }
            "behavior.interface_set" | "behavior.interface_delete" => {
                Some(DeclKey::Interface(typed_last(path)?))
            }
            "behavior.binding_remove" => Some(DeclKey::Binding(typed_last(path)?)),
            "behavior.handler_remove" => Some(DeclKey::Handler(typed_last(path)?)),
            _ => Some(DeclKey::Event(typed_last(path)?)),
        };
        if let Some(DeclKey::Local(g, _)) = key {
            if let Some(header) = self.state.headers.as_ref().and_then(|h| h.graphs.get(&g)) {
                s.scan = sum(&[s.scan, mul(header.locals.len() as u64, 1024 + 128)?])?;
            }
        } else if op == "behavior.local_create"
            && let Some(g) = node_budget::cost_graph(path)
        {
            if let Some(header) = self.state.headers.as_ref().and_then(|h| h.graphs.get(&g)) {
                s.scan = sum(&[s.scan, mul(header.locals.len() as u64, 1152)?])?;
            }
        }
        if matches!(op, "behavior.interface_set" | "behavior.interface_create") {
            if let Some(DeclKey::Interface(id)) = key
                && let Some(g) = self.interface(id).and_then(|i| i.graph)
            {
                s.scan = sum(&[s.scan, self.callable_graph_scan(g)?])?;
            }
            if let Some(SemanticValue::Reference(r)) = r.arguments.get("behavior.graph")
                && let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &r.identity
                && let Some(g) = node_budget::cost_graph(path.as_str())
            {
                s.scan = sum(&[s.scan, self.callable_graph_scan(g)?])?;
            }
        }
        if let Some(k) = key {
            s.selected(self, WKey::from(k))?;
            s.user_nodes(self, k, ports)?;
            if let DeclKey::Interface(id) = k
                && let Some(d) = self.interface(id)
            {
                let a = d.inputs.len() + d.outputs.len();
                s.pin_values(
                    a,
                    self.record_shape(&WKey::Interface(id))
                        .map_or(0, |s| s.compact_bytes),
                )?;
                if let Some(g) = d.graph {
                    for p in d.inputs.iter().chain(&d.outputs) {
                        self.state
                            .indexes()
                            .visit_parameter_consumers(g, p.id, |n| {
                                s.selected_node(self, g, n, ports)
                            })?;
                    }
                }
            }
            if let DeclKey::Event(id) = k
                && let Some(d) = self.event(id)
            {
                s.pin_values(
                    d.parameters.len(),
                    self.record_shape(&WKey::Event(id))
                        .map_or(0, |s| s.compact_bytes),
                )?;
            }
        }
        // Every rebuilt node may acquire new ports and a copy of the new
        // declaration's label/nominal type, not present in its old row.
        if s.nodes > 0 && op != "behavior.graph_delete" {
            s.pin_values(
                ports.checked_mul(s.nodes).ok_or_else(fail)?,
                mul(input, s.nodes as u64)?,
            )?;
        }
        Ok(Some(s.charge(self, input, true)?))
    }
    /// Ordinary and bound Host nodes: use the prepared catalog's *actual*
    /// operation and port payloads. No particular operation receives cheap
    /// catalog validation. Foreign hosts must supply their own separate proof.
    pub fn node_host_prepare_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        let op = r.operation.as_str();
        if !matches!(
            op,
            "behavior.host_node_create" | "behavior.local_reference_create"
        ) {
            return Ok(None);
        }
        let mut s = Scope::default();
        s.shape = s.shape.checked_add(Shape::from_value(&r.arguments)?)?;
        let g = node_budget::cost_graph(original_path(r)?)
            .ok_or_else(|| invalid("host quote graph missing"))?;
        let table = self
            .state
            .node_tables
            .get(&g)
            .ok_or_else(|| invalid("host quote graph absent"))?;
        s.scan = mul(table.len() as u64, 192)?; // placement and existing GetBinding source search
        if op == "behavior.local_reference_create" {
            s.node(1)?;
            s.row(map_unit(3, 0, 0, 6, 256))?;
            s.pin_values(2, input)?;
            return Ok(Some(s.charge(self, input, true)?));
        }
        let Some(SemanticValue::Text(kind)) = r.arguments.get("behavior.operation") else {
            return Err(invalid("host operation missing"));
        };
        let catalog = self.component_host_specs()?;
        let spec = catalog
            .iter()
            .find(|s| s.operation.identifier() == kind)
            .ok_or_else(|| invalid("op absent from prepared catalog"))?;
        let n = spec.inputs.len() + spec.outputs.len() + 4;
        let names = spec
            .inputs
            .iter()
            .chain(&spec.outputs)
            .try_fold(0u64, |v, p| sum(&[v, p.name.len() as u64]))?;
        let target = r.arguments.contains_key("behavior.target")
            || r.arguments.contains_key("behavior.binding");
        if target {
            s.node(2)?;
            s.row(map_unit(3, 0, 0, 6, 256))?;
            s.wires = 1;
            s.shape = s.shape.checked_add(Shape::wire_upper())?;
        } else {
            s.node(1)?;
        }
        s.pin_values(n, add_text(names, input)?)?;
        let current = self.component_host_catalog_bound()?;
        let bill = s.charge(self, input, true)?;
        // Actual staged construction validates catalog + current selected row;
        // original host implementation may own its specification Vec.
        let hosts = Upper {
            work_units: current.work_units,
            staged_bytes: current.staged_bytes,
            resident_bytes: current.resident_bytes,
        };
        Ok(Some(aggregate(bill, aggregate(hosts, hosts)?)?))
    }
}

/// Pure arithmetic on already bounded UTF-8 input. Serde remains the only
/// decoder; this stack holds no strings, DTO or index. Escaped punctuation
/// never forms an object key, array element or a new contract row.
fn lexical_shape(bytes: &[u8]) -> Result<Shape, ProjectCommandError> {
    let mut s = Shape {
        records: 1,
        compact_bytes: bytes.len() as u64,
        ..Default::default()
    };
    let mut stack = [0u8; 128];
    let mut depth = 0usize;
    let mut string = false;
    let mut escape = false;
    let mut numeric = false;
    for &c in bytes {
        if string {
            if escape {
                escape = false;
            } else if c == b'\\' {
                escape = true;
            } else if c == b'"' {
                string = false;
            }
            continue;
        }
        if numeric && matches!(c, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
            continue;
        }
        numeric = false;
        if matches!(c, b'0'..=b'9' | b'-') {
            numeric = true;
            s.compact_bytes = sum(&[s.compact_bytes, 32])?;
        }
        match c {
            b'"' => {
                string = true;
                s.strings += 1;
            }
            b'{' | b'[' => {
                if depth == stack.len() {
                    return Err(invalid("library input depth exceeds limit"));
                }
                stack[depth] = c;
                depth += 1;
                if c == b'{' {
                    s.objects += 1;
                } else {
                    s.arrays += 1;
                    s.items += 1;
                }
            }
            b'}' | b']' => {
                if depth == 0
                    || (c == b'}' && stack[depth - 1] != b'{')
                    || (c == b']' && stack[depth - 1] != b'[')
                {
                    return Err(invalid("library input nesting differs"));
                }
                depth -= 1;
            }
            b':' => s.fields += 1,
            b',' if depth > 0 && stack[depth - 1] == b'[' => s.items += 1,
            _ => {}
        }
    }
    if string || depth != 0 {
        return Err(invalid("incomplete library input"));
    }
    Ok(s)
}
fn dimension_max(a: Shape, b: Shape) -> Shape {
    Shape {
        records: a.records.max(b.records),
        objects: a.objects.max(b.objects),
        fields: a.fields.max(b.fields),
        arrays: a.arrays.max(b.arrays),
        items: a.items.max(b.items),
        strings: a.strings.max(b.strings),
        compact_bytes: a.compact_bytes.max(b.compact_bytes),
    }
}
fn augmented_library_shape(import: Shape, reference: Shape) -> Result<Shape, ProjectCommandError> {
    // LibraryImport adds project-local ID/provenance + actual callable array;
    // untrusted declaration JSON can omit default fields. All required SDK
    // values still come from the strict versioned decoder and validation.
    let mut s = import
        .checked_add(reference)?
        .checked_add(map_unit(6, 1, 1, 10, 256))?;
    // Missing strict fields fail; optional defaults skip serialization. The
    // lexical scan already covers canonical rendering of numeric tokens.
    // Compact UUID spellings may gain four hyphens when the typed IDs emit.
    s.compact_bytes = sum(&[s.compact_bytes, mul(s.strings, 4)?])?;
    Ok(s)
}
impl BlueprintWorkingDefinition {
    fn library_install_inputs(
        &self,
        r: &SemanticActionRequest,
    ) -> Result<(raw_library::Inventory, Shape, Shape, u64, u64), ProjectCommandError> {
        let text = |k: &str, cap: usize| match r.arguments.get(k) {
            Some(SemanticValue::Text(v)) if v.len() <= cap => Ok(v.as_str()),
            _ => Err(invalid("library fee requires bounded specification text")),
        };
        let spec_text = text("blueprint.library_spec", 1024 * 1024)?;
        let ref_text = text("blueprint.callable_ref", 4096)?;
        let raw_spec = raw_library::Raw::new(spec_text.as_bytes());
        let inventory =
            raw_library::Inventory::from(raw_spec, raw_library::Raw::new(ref_text.as_bytes()))?;
        let source_id = raw_spec.field("id")?;
        let source_version = raw_spec.field("version")?;
        let spec = lexical_shape(spec_text.as_bytes())?;
        let reference = lexical_shape(ref_text.as_bytes())?;
        let mut incoming = augmented_library_shape(spec, reference)?;
        let mut old = Shape::default();
        let mut refs = 1u64;
        let mut scan = 0u64;
        // Before deserializing the requested library we do not know its exact
        // source. Price the widest *one* current row, plus a borrowed source
        // comparison scan. Never substitute all unrelated graphs for one row.
        for imp in self.current_library_imports() {
            let shape = self
                .record_shape(&WKey::LibraryImport(imp.id))
                .ok_or_else(|| invalid("current library cache shape missing"))?;
            if source_id.is_some_and(|s| s.may_be(&imp.library.id))
                && source_version.is_some_and(|s| s.may_be(&imp.library.version))
            {
                old = dimension_max(old, shape);
                incoming = dimension_max(incoming, shape.checked_add(reference)?);
                refs = refs.max(imp.callables.len() as u64 + 1);
            }
            scan = sum(&[scan, shape.compact_bytes])?;
        }
        Ok((inventory, incoming, old, refs, scan))
    }
    /// The plan may discover either an exact retained callable (the ordinary
    /// node insert continues), or a new import/callable+node transaction.
    /// Its original request parser and validation are paid in both cases.
    pub fn builtin_call_prepare_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        // Stored original causes can run on a reconstructed source. This
        // entry point keeps the additive quote for those independent proofs.
        self.builtin_call_prepare_upper_in(r, input, false)
    }
    fn builtin_call_prepare_upper_in(
        &self,
        r: &SemanticActionRequest,
        input: u64,
        verified_replacement: bool,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        if r.operation.as_str() != "blueprint.library_call_create"
            || !matches!(
                r.arguments.get("blueprint.package_source"),
                None | Some(SemanticValue::Null)
            )
        {
            return Ok(None);
        }
        let (inventory, incoming, old, refs, scan) = self.library_install_inputs(r)?;
        let mut s = Scope::default();
        s.row(incoming.checked_add(old)?)?;
        s.node(1)?;
        s.scan = scan;
        // A callable is one of the requested spec's declared functions. The
        // closed SDK validation caps every individual port group at 256 and
        // the generated node only consumes that one callable's shape.
        let pin_cap = inventory.maximum_pins;
        s.pin_values(
            usize::try_from(pin_cap).map_err(|_| fail())?,
            sum(&[
                inventory.selected_title,
                inventory.selected_id,
                inventory.pin_labels,
                mul(pin_cap, PortId::PREFIX.len() as u64 + 37)?,
            ])?,
        )?;
        let regular = s.charge(self, input, true)?;
        let mut current = self.state.current_published_metadata_size()?;
        if verified_replacement
            && let (Some(SemanticValue::Text(spec)), Some(SemanticValue::Text(reference))) = (
                r.arguments.get("blueprint.library_spec"),
                r.arguments.get("blueprint.callable_ref"),
            )
            && let Some(canonical) = library_replacement::CanonicalRequest::read(spec, reference)?
        {
            let mut found = None;
            for row in self.current_library_imports() {
                if canonical.matches(row) {
                    if found.replace(row).is_some() {
                        found = None;
                        break;
                    }
                }
            }
            if let Some(row) = found {
                current = self.publication_without_library(current, row)?;
            }
        }
        let epoch = self.state.library_epoch_update_upper_from(
            current,
            incoming,
            inventory.functions,
            inventory.ports,
            inventory.types,
            inventory.fields,
            inventory.variants,
            refs,
            incoming.compact_bytes,
        )?;
        Ok(Some(aggregate(regular, epoch)?))
    }
}
#[path = "definition_raw_library.rs"]
mod raw_library;

impl BlueprintWorkingDefinition {
    /// Both possible consumers of a portable request share one original A.
    /// A byte-exact trusted retained source can skip the optional install
    /// producer (which still never mints execution rights). Otherwise keep its
    /// parser cost even when it legitimately reports metadata-unchanged.
    pub fn builtin_or_insert_prepare_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        self.builtin_or_insert_prepare_upper_in(r, input, true)
    }
    fn builtin_or_insert_prepare_upper_in(
        &self,
        r: &SemanticActionRequest,
        input: u64,
        verified_replacement: bool,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        if r.operation.as_str() == "blueprint.library_call_create"
            && matches!(
                r.arguments.get("blueprint.package_source"),
                None | Some(SemanticValue::Null)
            )
            && let (Some(SemanticValue::Text(spec)), Some(SemanticValue::Text(reference))) = (
                r.arguments.get("blueprint.library_spec"),
                r.arguments.get("blueprint.callable_ref"),
            )
            && self.has_canonical_retained_call(spec.as_bytes(), reference.as_bytes())
        {
            let mut q = self.prepare_with_candidate_upper(r, input)?;
            if let Some(ref mut q) = q {
                *q = aggregate(*q, self.record_witness_prepare_upper(r, input)?)?;
                q.work_units = sum(&[q.work_units, mul(input, 2)?])?;
            }
            return Ok(q);
        }
        let Some(mut install) =
            self.builtin_call_prepare_upper_in(r, input, verified_replacement)?
        else {
            return self.prepare_with_candidate_upper(r, input);
        };
        let get = |k: &str| {
            if let Some(SemanticValue::Text(s)) = r.arguments.get(k) {
                Ok(raw_library::Raw::new(s.as_bytes()))
            } else {
                Err(invalid("library input text missing"))
            }
        };
        let sp = get("blueprint.library_spec")?;
        let ex = get("blueprint.callable_ref")?;
        let id = sp.field("id")?;
        let ver = sp.field("version")?;
        let fun = ex
            .field("identity")?
            .ok_or_else(|| invalid("missing exact callable identity"))?
            .field("function_id")?;
        let maybe_retained = self.current_library_imports().any(|i| {
            id.is_some_and(|raw| raw.may_be(&i.library.id))
                && ver.is_some_and(|raw| raw.may_be(&i.library.version))
                && i.callables
                    .iter()
                    .any(|c| fun.is_some_and(|raw| raw.may_be(&c.identity.function_id)))
        });
        if maybe_retained && let Some(ordinary) = self.prepare_with_candidate_upper(r, input)? {
            // Install's first parse/lookups happened before returning None.
            // No smaller quote is assumed merely because an old library exists.
            install = aggregate(
                install,
                aggregate(ordinary, self.record_witness_prepare_upper(r, input)?)?,
            )?;
        }
        Ok(Some(install))
    }
}

pub(super) fn json_key(v: &Value) -> Result<DeclKey, ProjectCommandError> {
    if v.as_str() == Some("main_event_graph") {
        return Ok(DeclKey::MainEventGraph);
    }
    let map = v
        .as_object()
        .filter(|m| m.len() == 1)
        .ok_or_else(|| invalid("Declaration fee key shape"))?;
    let (tag, raw) = map.iter().next().unwrap();
    fn id<T: cell_id::TypedCellId>(v: &Value) -> Result<T, ProjectCommandError> {
        v.as_str()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| invalid("invalid declaration ID for quote"))
    }
    let part = |n: usize| {
        raw.get(n)
            .ok_or_else(|| invalid("incomplete declaration address"))
    };
    Ok(match tag.as_str() {
        "graph" => DeclKey::Graph(id(raw)?),
        "variable" => DeclKey::Variable(id(raw)?),
        "binding" => DeclKey::Binding(id(raw)?),
        "event" => DeclKey::Event(id(raw)?),
        "handler" => DeclKey::Handler(id(raw)?),
        "interface" => DeclKey::Interface(id(raw)?),
        "library_import" => DeclKey::LibraryImport(id(raw)?),
        "local" => DeclKey::Local(id(part(0)?)?, id(part(1)?)?),
        "node" => DeclKey::Node(id(part(0)?)?, id(part(1)?)?),
        "route" => DeclKey::Route(id(part(0)?)?, id(part(1)?)?),
        "group" => DeclKey::Group(id(part(0)?)?, id(part(1)?)?),
        "comment" => DeclKey::Comment(id(part(0)?)?, id(part(1)?)?),
        "group_pins" => DeclKey::GroupPins(id(part(0)?)?, id(part(1)?)?),
        "wire" => DeclKey::Wire(
            id(part(0)?)?,
            id(part(1)?)?,
            id(part(2)?)?,
            id(part(3)?)?,
            id(part(4)?)?,
        ),
        _ => return Err(invalid("unknown Declaration fee key")),
    })
}
fn raw_epoch_upper(
    d: &BlueprintWorkingDefinition,
    current: super::super::definition_library_sources::PublishedMetadataSize,
    raw: &Value,
) -> Result<Upper, ProjectCommandError> {
    let spec = raw
        .get("library")
        .ok_or_else(|| invalid("missing library epoch source"))?;
    let list_len = |v: Option<&Value>| v.and_then(Value::as_array).map_or(0, Vec::len) as u64;
    let functions = spec
        .get("functions")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("library functions absent"))?;
    let mut ports = 0;
    for f in functions {
        for k in ["inputs", "outputs", "parameters", "errors"] {
            ports = sum(&[ports, list_len(f.get(k))])?;
        }
    }
    let mut fields = 0;
    let mut variants = 0;
    if let Some(types) = spec.get("types").and_then(Value::as_array) {
        for ty in types {
            if let Some(b) = ty.get("body") {
                fields = sum(&[fields, list_len(b.get("fields"))])?;
                variants = sum(&[variants, list_len(b.get("variants"))])?;
            }
        }
    }
    let shape = Shape::from_value(raw)?;
    d.state.library_epoch_update_upper_from(
        current,
        shape,
        functions.len() as u64,
        ports,
        list_len(spec.get("types")),
        fields,
        variants,
        list_len(raw.get("callables")),
        shape.compact_bytes,
    )
}
fn raw_node_shape(s: Shape) -> crate::node_row_schema_plan::RawJsonShape {
    crate::node_row_schema_plan::RawJsonShape {
        decoded_string_bytes: s.compact_bytes,
        strings: s.strings,
        scalars: s.fields + s.items + 1,
        values: s.fields + s.items + 1,
        entries: s.fields,
        items: s.items,
        containers: s.objects + s.arrays,
    }
}
impl BlueprintWorkingDefinition {
    /// Primary newborn only, excluding the optional supporting GetBinding row
    /// of a bound getter. A sequence separately pays for that supporting row,
    /// candidate copies and its actual later outgoing edges. No old-root
    /// record, whole-library byte multiplier or stage->family division.
    pub fn sequence_newborn_shape(
        &self,
        r: &SemanticActionRequest,
        _input: u64,
    ) -> Result<Option<(Shape, u64, usize)>, ProjectCommandError> {
        let (template, title, property, pins, id_bytes, label_bytes) = match r.operation.as_str() {
            "blueprint.library_call_create" => {
                if !matches!(
                    r.arguments.get("blueprint.package_source"),
                    None | Some(SemanticValue::Null)
                ) {
                    return Ok(None);
                }
                let get = |k: &str| {
                    if let Some(SemanticValue::Text(v)) = r.arguments.get(k) {
                        Ok(raw_library::Raw::new(v.as_bytes()))
                    } else {
                        Err(invalid("library newborn source missing"))
                    }
                };
                let i = raw_library::Inventory::from(
                    get("blueprint.library_spec")?,
                    get("blueprint.callable_ref")?,
                )?;
                let p = i.maximum_pins;
                // Tagged LibraryCallProperty: scalar selected IDs, two empty
                // override maps; no copied spec, graph or callable catalog.
                (
                    NodeTemplate::LibraryCall,
                    i.selected_title,
                    Shape {
                        records: 1,
                        objects: 4,
                        fields: 7,
                        strings: 11,
                        compact_bytes: sum(&[i.selected_id, 256])?,
                        ..Default::default()
                    },
                    p,
                    mul(p, PortId::PREFIX.len() as u64 + 37)?,
                    i.pin_labels,
                )
            }
            "behavior.local_reference_create" => {
                let title = match r.arguments.get("behavior.name") {
                    Some(SemanticValue::Text(v)) => v.len() as u64,
                    _ => return Err(invalid("local label source absent")),
                };
                (
                    NodeTemplate::GetBinding,
                    title,
                    map_unit(2, 0, 0, 4, 128),
                    1,
                    64,
                    64,
                )
            }
            "behavior.host_node_create" => {
                let Some(SemanticValue::Text(op)) = r.arguments.get("behavior.operation") else {
                    return Err(invalid("host name source absent"));
                };
                let spec = self
                    .component_host_specs()?
                    .iter()
                    .find(|s| s.operation.identifier() == op)
                    .ok_or_else(|| invalid("host shape source operation missing"))?;
                let template = match spec.kind {
                    blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
                    blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
                    blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
                };
                let control = if spec.kind == blueprint::HostOperationKind::Query {
                    0
                } else {
                    2
                };
                let n = spec.inputs.len() as u64 + spec.outputs.len() as u64 + control;
                let labels = spec
                    .inputs
                    .iter()
                    .chain(&spec.outputs)
                    .try_fold(control * 16, |n, p| sum(&[n, p.name.len() as u64]))?;
                // Builtin getter title or the factory's actual template label.
                let title = if r.arguments.contains_key("behavior.target")
                    || r.arguments.contains_key("behavior.binding")
                {
                    32
                } else {
                    template.title().len() as u64
                };
                (
                    template,
                    title,
                    map_unit(4, 0, 0, 6, op.len() as u64 + 128),
                    n,
                    labels,
                    labels,
                )
            }
            _ => return Ok(None),
        };
        let mut row = map_unit(8, 2, 0, 12, sum(&[256, title])?).checked_add(property)?;
        let base_row = row;
        // Each pin includes its UUID, canonical definition fields, optional
        // PortId and possibly a compound imported/library type with two IDs.
        row = row.checked_add(
            Shape {
                records: 0,
                objects: 3,
                fields: 10,
                arrays: 0,
                items: 2,
                strings: 14,
                compact_bytes: 384,
            }
            .scaled(pins)?,
        )?;
        row.compact_bytes = sum(&[row.compact_bytes, mul(sum(&[id_bytes, label_bytes])?, 6)?])?;
        row.records = 1;
        let family = self.state.newborn_family_upper(
            template,
            title,
            raw_node_shape(property),
            raw_node_shape(base_row),
            pins,
            id_bytes,
            label_bytes,
        )?;
        Ok(Some((
            row,
            family,
            usize::try_from(pins).map_err(|_| fail())?,
        )))
    }
}

impl BlueprintWorkingDefinition {
    /// Canonical patch payloads only, no admission A or entire schema epoch.
    /// Several steps may later collapse to one net edit; no such discount is
    /// required for the a-priori sequence bound.
    pub fn sequence_constructor_witness_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        self.sequence_constructor_witness_shape(r, input)?
            .map(|s| s.upper())
            .transpose()
    }
    pub fn sequence_constructor_witness_shape(
        &self,
        r: &SemanticActionRequest,
        input: u64,
    ) -> Result<Option<Shape>, ProjectCommandError> {
        let Some((mut shape, _, _)) = self.sequence_newborn_shape(r, input)? else {
            return Ok(None);
        };
        shape = shape.checked_add(Shape::presentation_upper())?;
        match r.operation.as_str() {
            "blueprint.library_call_create" => {
                let retained = match (
                    r.arguments.get("blueprint.library_spec"),
                    r.arguments.get("blueprint.callable_ref"),
                ) {
                    (Some(SemanticValue::Text(s)), Some(SemanticValue::Text(c))) => {
                        self.has_canonical_retained_call(s.as_bytes(), c.as_bytes())
                    }
                    _ => false,
                };
                if !retained {
                    let (_, next, old, _, _) = self.library_install_inputs(r)?;
                    shape = shape.checked_add(next)?.checked_add(old)?;
                }
            }
            "behavior.local_reference_create" => {
                let label = match r.arguments.get("behavior.name") {
                    Some(SemanticValue::Text(v)) => v.len() as u64,
                    _ => 0,
                };
                shape = shape.checked_add(map_unit(3, 0, 0, 6, sum(&[256, mul(6, label)?])?))?;
            }
            "behavior.host_node_create" => {
                let has_bind = r.arguments.contains_key("behavior.binding");
                if has_bind || r.arguments.contains_key("behavior.target") {
                    shape = shape.checked_add(Shape::wire_upper())?;
                    if !has_bind {
                        // The secondary GetBinding node has a fixed title, one
                        // dynamic handle Pin, one position and a new binding.
                        shape = shape
                            .checked_add(map_unit(3, 0, 0, 6, 320))?
                            .checked_add(map_unit(8, 2, 2, 14, 624))?
                            .checked_add(map_unit(6, 0, 0, 9, 320))?
                            .checked_add(Shape::presentation_upper())?;
                    }
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(shape))
    }
}
fn library_selector_work(
    input: u64,
    source: Shape,
    rows: usize,
) -> Result<u64, ProjectCommandError> {
    let k = (rows as u64).checked_add(1).ok_or_else(fail)?;
    let lookup = mul(k, mul(k.ilog2() as u64 + 2, 256)?)?;
    sum(&[
        mul(input, 128)?,
        mul(source.compact_bytes, 8)?,
        mul(lookup, 4)?,
        512,
    ])
}
impl BlueprintWorkingDefinition {
    /// O(1) work prepayment before numeric inspection of the raw portable
    /// spec/reference. Includes structural skipping for fixed SDK field names,
    /// the complete selected function/port lookup and witness/hash passes.
    /// Non-graph source is the cached publication-epoch size, never a walk
    /// over a Definition to guess the cost of pricing it.
    pub fn library_quote_work_upper(&self, input: u64) -> Result<u64, ProjectCommandError> {
        let h = self
            .state
            .headers
            .as_ref()
            .ok_or_else(|| invalid("library quote source metadata missing"))?;
        let source = self
            .state
            .library_epoch
            .as_ref()
            .map_or(h.original_metadata, |e| e.size);
        // Raw.field performs at most one complete skip over each of its
        // enclosing records. The install Plan reads <32 fixed fields per
        // concrete record; its install/retained and witness consumers can do
        // four such bounded passes. Hashing and syntax-state visits fit here.
        library_selector_work(input, source.shape, h.library_imports.len())
    }
    pub fn library_quote_source_work(&self) -> Result<u64, ProjectCommandError> {
        self.library_quote_work_upper(0)
    }
}

impl BlueprintWorkingDefinition {
    /// The effect's source rows restored by an inverse are not necessarily
    /// present in this root. Count those owned rows and the work/paths to
    /// compare/rebuild from them on a *separate* original-cause invocation.
    /// Unchanged consumers are priced using the current indexes; missing or
    /// changed users use their concrete persisted before-images here.
    pub(crate) fn restored_declaration_cause_scope(
        &self,
        delta: &Value,
        input: u64,
        reverse: bool,
    ) -> Result<Upper, ProjectCommandError> {
        let payload = delta
            .get("definition_declarations")
            .ok_or_else(|| invalid("expected original declaration record"))?;
        let edits = payload
            .get("edits")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("original declaration list missing"))?;
        if edits.len() > 16_384 {
            return Err(invalid("original declaration list limit"));
        }
        // decode/compare of the entire original durable effect is required
        // in either direction, even on branches returning a private candidate.
        let envelope = Shape::from_value(delta)?;
        let comparison = envelope.upper()?;
        if !reverse {
            return Ok(comparison);
        }
        let mut restored = Scope::default();
        for edit in edits {
            let key = json_key(
                edit.get("key")
                    .ok_or_else(|| invalid("restored declaration key absent"))?,
            )?;
            let Some(row) = edit.get("before").filter(|v| !v.is_null()) else {
                continue;
            };
            let shape = Shape::from_value(row)?;
            restored.shape = restored.shape.checked_add(shape)?;
            restored.scan = sum(&[restored.scan, mul(shape.compact_bytes, 4)?])?;
            match key {
                DeclKey::Node(g, n) => {
                    restored.node(1)?;
                    let raw = row
                        .get("node")
                        .and_then(|n| n.get("node"))
                        .ok_or_else(|| invalid("original node image absent"))?;
                    let pins = raw
                        .get("pins")
                        .and_then(Value::as_array)
                        .ok_or_else(|| invalid("original pins absent"))?
                        .len();
                    restored.pin_values(
                        pins,
                        raw.get("title")
                            .and_then(Value::as_str)
                            .map_or(0, |s| s.len() as u64),
                    )?;
                    // Surviving subscriptions/edges can also be present in
                    // the supplied after-root. The original untouched peer
                    // rows are not paid by the restored wire's four IDs.
                    if self
                        .state
                        .node_tables
                        .get(&g)
                        .and_then(|m| m.get(&n))
                        .is_some()
                    {
                        restored.selected_node(self, g, n, 0)?;
                    }
                }
                DeclKey::Wire(g, from, _, to, _) => {
                    restored.wires = restored.wires.checked_add(1).ok_or_else(fail)?;
                    for n in [from, to] {
                        restored.selected(self, WKey::Node(g, n))?;
                    }
                }
                DeclKey::Interface(id) => {
                    restored.row(shape)?;
                    restored.user_nodes(self, key, 0)?;
                    if let Some(i) = row.get("interface") {
                        let count = i
                            .get("inputs")
                            .and_then(Value::as_array)
                            .map_or(0, Vec::len)
                            + i.get("outputs")
                                .and_then(Value::as_array)
                                .map_or(0, Vec::len);
                        restored.pin_values(count, shape.compact_bytes)?;
                    }
                    restored.selected(self, WKey::Interface(id))?;
                }
                DeclKey::Event(_) => {
                    restored.row(shape)?;
                    restored.user_nodes(self, key, 0)?;
                    let n = row
                        .get("event")
                        .and_then(|v| v.get("parameters"))
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len);
                    restored.pin_values(n, shape.compact_bytes)?;
                }
                _ => {
                    restored.row(shape)?;
                }
            }
        }
        // Two passes over these structural paths bound the caller's post-Undo
        // source (current plus all additions), and the new private producer.
        // No root or receipt authority is transferred from the inverse.
        let p = restored.charge(self, input, true)?;
        aggregate(comparison, p)
    }
}
#[path = "definition_sequence_library_growth.rs"]
mod library_growth;
pub use library_growth::SequenceLibraryGrowth;
impl BlueprintWorkingDefinition {
    /// Numeric symbolic host/type classification only. A retained library can
    /// use its own declared types; the actual signature is always resolved by
    /// the working root before installing the created node.
    pub fn sequence_newborn_may_have_nominal_pin(
        &self,
        r: &SemanticActionRequest,
    ) -> Result<bool, ProjectCommandError> {
        match r.operation.as_str() {
            "blueprint.library_call_create" => {
                let get = |k: &str| {
                    if let Some(SemanticValue::Text(v)) = r.arguments.get(k) {
                        Ok(raw_library::Raw::new(v.as_bytes()))
                    } else {
                        Err(invalid("missing library creation input"))
                    }
                };
                let i = raw_library::Inventory::from(
                    get("blueprint.library_spec")?,
                    get("blueprint.callable_ref")?,
                )?;
                Ok(i.types > 0)
            }
            "behavior.host_node_create" => {
                let Some(SemanticValue::Text(op)) = r.arguments.get("behavior.operation") else {
                    return Err(invalid("missing host operation"));
                };
                let spec = self
                    .component_host_specs()?
                    .iter()
                    .find(|s| s.operation.identifier() == op)
                    .ok_or_else(|| invalid("unregistered host operation"))?;
                Ok(spec
                    .inputs
                    .iter()
                    .chain(&spec.outputs)
                    .any(|port| matches!(port.ty, blueprint::ValueType::Typed(_))))
            }
            _ => Ok(false),
        }
    }
}

impl BlueprintWorkingDefinition {
    pub(crate) fn sequence_host_publication_key(
        &self,
        spec: &[u8],
        callable: &[u8],
    ) -> Result<(db::BlobId, db::BlobId), ProjectCommandError> {
        let imp = raw_library::Raw::new(callable)
            .field("implementation")?
            .ok_or_else(|| invalid("missing portable implementation"))?;
        Ok((
            db::BlobId::for_bytes(spec),
            db::BlobId::for_bytes(imp.bytes()),
        ))
    }
}
