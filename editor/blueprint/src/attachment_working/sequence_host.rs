//! Final host validation of the closed graph-actions protocol. UI widgets do
//! not change in a graph sequence. Existing event/variable/interface contracts,
//! bindings and Slot values are protected by the allowed record families below.
use super::*;
use crate::{
    BlueprintDefinitionRecordKey as K, BlueprintPinId, GraphId, HostOperation, NodeId,
    NodeProperty, NodeTemplate,
};
use cell_project::ProjectDomainTypedActionUpperBound as U;
use cell_semantics::{SemanticActionRequest, SemanticRef, SemanticValue as V};
use serde_json::Value;
type Result<T> = std::result::Result<T, ProjectCommandError>;
type Edge = (NodeId, BlueprintPinId, NodeId, BlueprintPinId);

fn work(n: u64) -> U {
    U {
        work_units: n,
        staged_bytes: 0,
        resident_bytes: 0,
    }
}
fn mul(a: U, n: u64) -> Result<U> {
    Ok(U {
        work_units: mul_bound(a.work_units, n)?,
        staged_bytes: mul_bound(a.staged_bytes, n)?,
        resident_bytes: mul_bound(a.resident_bytes, n)?,
    })
}
fn widest(a: U, b: U) -> U {
    U {
        work_units: a.work_units.max(b.work_units),
        staged_bytes: a.staged_bytes.max(b.staged_bytes),
        resident_bytes: a.resident_bytes.max(b.resident_bytes),
    }
}
fn charge(left: &mut U, c: U) -> Result<()> {
    let sub = |a: u64, b: u64| {
        a.checked_sub(b)
            .ok_or_else(|| budget("composed host validator exceeds original phase reservation"))
    };
    *left = U {
        work_units: sub(left.work_units, c.work_units)?,
        staged_bytes: sub(left.staged_bytes, c.staged_bytes)?,
        resident_bytes: sub(left.resident_bytes, c.resident_bytes)?,
    };
    Ok(())
}
// One insert may split a BTree leaf and its ancestors; over the complete
// monotonically built set its nodes remain live until validation returns.
// Counting one complete BTree allocation per visited key covers singleton sets.
fn key_unit() -> U {
    let b = (11 * size_of::<K>() + 12 * size_of::<usize>() + 256) as u64;
    U {
        work_units: b * 4,
        staged_bytes: b,
        resident_bytes: b,
    }
}
const PROBE: u64 = 1024; // <= 16 binary-search levels for a live graph node/pin × full fixed identity width.
#[derive(Default)]
struct Bound {
    keys: u64,
    probes: u64,
    callbacks: u64,
    hosts: u64,
    libraries: u64,
    literal_work: u64,
    callback: U,
    extra_source: u64,
}
impl Bound {
    fn amount(&self, d: &BlueprintWorkingDefinition) -> Result<U> {
        let mut u = sum_upper(
            work(add(self.literal_work, mul_bound(self.probes, PROBE)?)?),
            mul(key_unit(), self.keys)?,
        )?;
        if self.hosts > 0 {
            u = sum_upper(u, mul(d.seq_host_unit(true, false)?, self.hosts)?)?;
        }
        if self.libraries > 0 {
            u = sum_upper(u, mul(d.seq_host_unit(false, true)?, self.libraries)?)?;
        }
        u = sum_upper(u, mul(self.callback, self.callbacks)?)?;
        sum_upper(
            u,
            work(mul_bound(
                self.extra_source,
                add(self.hosts, self.libraries)?,
            )?),
        )
    }
}
fn relevant(t: NodeTemplate) -> bool {
    matches!(
        t,
        NodeTemplate::GetBinding
            | NodeTemplate::HostCommand
            | NodeTemplate::HostQuery
            | NodeTemplate::HostTask
            | NodeTemplate::LibraryCall
    )
}
fn host_template(t: NodeTemplate) -> bool {
    matches!(
        t,
        NodeTemplate::HostQuery | NodeTemplate::HostCommand | NodeTemplate::HostTask
    )
}
fn bound_text(s: &str) -> Option<BindingId> {
    s.parse().ok()
}
fn raw_graph(delta: &Value) -> Result<GraphId> {
    delta
        .get("definition_sequence")
        .and_then(|s| s.get("graph"))
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| invalid("sequence graph identity missing"))
}
fn steps(delta: &Value) -> Result<&[Value]> {
    let v = delta
        .get("definition_sequence")
        .and_then(|v| v.get("steps"))
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("sequence steps missing"))?;
    if v.len() > crate::behavior::graph_actions::MAX_ACTIONS {
        return Err(budget("sequence step limit"));
    }
    Ok(v)
}

impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    fn callback_source(
        &self,
        b: BindingId,
        out: &mut Bound,
        cb: &mut impl FnMut(CellId, u64) -> Result<U>,
    ) -> Result<()> {
        if let Some(t) = self.target(b) {
            out.callback = widest(out.callback, cb((self.key)(t), 1)?);
        }
        Ok(())
    }
    fn node_scope(
        &self,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        id: NodeId,
        out: &mut Bound,
        cb: &mut impl FnMut(CellId, u64) -> Result<U>,
    ) -> Result<()> {
        let Some(n) = d.seq_host_node(g, id) else {
            return Ok(());
        };
        match &n.property {
            NodeProperty::Binding(b) if n.template == NodeTemplate::GetBinding => {
                if let Some(b) = b {
                    self.callback_source(*b, out, cb)?;
                }
                // Every surviving outgoing query of this specific source may
                // need revalidation if the GetBinding is rebound.
                d.seq_getter_edges(g, id, true, |_, _, to, _| {
                    out.probes = add(
                        out.probes,
                        d.seq_host_node(g, to)
                            .map_or(2, |n| n.pins.len() as u64 + 2),
                    )?;
                    out.keys = add(out.keys, 1)?;
                    out.callbacks = add(out.callbacks, 1)?;
                    Ok(())
                })?;
            }
            NodeProperty::HostCall(_) => {
                d.seq_getter_edges(g, id, false, |from, _, _, _| {
                    if let Some(NodeProperty::Binding(Some(b))) =
                        d.seq_host_node(g, from).map(|n| &n.property)
                    {
                        self.callback_source(*b, out, cb)?;
                    }
                    out.probes = add(out.probes, 3)?;
                    out.keys = add(out.keys, 1)?;
                    out.callbacks = add(out.callbacks, 1)?;
                    Ok(())
                })?;
            }
            NodeProperty::LibraryCall(p) => {
                if let Some(blueprint_definition::LibraryContextTarget::Binding { binding }) =
                    p.context_target
                {
                    self.callback_source(binding, out, cb)?;
                }
            }
            _ => {}
        }
        out.probes = add(out.probes, n.pins.len() as u64 + 2)?;
        Ok(())
    }
    /// Symbolic stage-A upper. Follow addresses that actually appear in the
    /// command (including initial aliases), then add only possible births and
    /// new edges of its ordinary sub-actions. The host resolves widget keys.
    pub fn sequence_final_prepare_upper(
        &self,
        r: &SemanticActionRequest,
        input: u64,
        _local: crate::BlueprintDefinitionWitnessShape,
        key: impl Fn(&SemanticRef) -> Option<CellId>,
        mut cb: impl FnMut(CellId, u64) -> Result<U>,
    ) -> Result<U> {
        let d = self
            .working_definition()
            .ok_or_else(|| invalid("missing inline sequence source"))?;
        let Some((
            owner,
            scope @ crate::GraphTarget::Definition {
                graph: g,
                definition,
            },
        )) = crate::parse_graph_target(&r.target)
        else {
            return Err(invalid("missing sequence graph"));
        };
        if owner != self.asset().into_raw() || definition != d.id() {
            return Err(invalid("sequence source differs"));
        }
        let Some(V::List(actions)) = r.arguments.get("behavior.actions") else {
            return Err(invalid("sequence arguments missing"));
        };
        if actions.len() > crate::behavior::graph_actions::MAX_ACTIONS {
            return Err(budget("sequence actions exceed limit"));
        }
        let mut out = Bound::default();
        let mut known = BTreeSet::new();
        fn refs(
            v: &V,
            depth: usize,
            w: &mut dyn FnMut(&SemanticRef) -> Result<()>,
            b: &mut dyn FnMut(BindingId),
        ) -> Result<()> {
            if depth > 32 {
                return Err(invalid("sequence arguments too deep"));
            }
            match v {
                V::Reference(r) => w(r)?,
                V::Text(s) => {
                    if let Some(i) = bound_text(s) {
                        b(i);
                    }
                }
                V::List(a) => {
                    for v in a {
                        refs(v, depth + 1, w, b)?
                    }
                }
                V::Object(a) => {
                    for v in a.values() {
                        refs(v, depth + 1, w, b)?
                    }
                }
                _ => {}
            }
            Ok(())
        }
        let mut bindings = BTreeSet::new();
        for v in r.arguments.values() {
            refs(
                v,
                0,
                &mut |r| {
                    if let Some(k) = key(r) {
                        out.callback = widest(out.callback, cb(k, 1)?);
                    }
                    if let Some(i) = fee_locator::<BindingId>(r) {
                        self.callback_source(i, &mut out, &mut cb)?;
                    }
                    let target = crate::parse_node_target(r)
                        .map(|(o, t, n)| (o, t, n))
                        .or_else(|| crate::parse_pin_target(r).map(|(o, t, n, _)| (o, t, n)));
                    if let Some((o, t, n)) = target
                        && o == owner
                        && t == scope
                    {
                        known.insert(n);
                    }
                    Ok(())
                },
                &mut |b| {
                    bindings.insert(b);
                },
            )?;
        }
        for b in bindings {
            self.callback_source(b, &mut out, &mut cb)?;
        }
        let mut templates = std::collections::BTreeMap::new();
        if let Some(V::List(aliases)) = r.arguments.get("behavior.aliases") {
            for entry in aliases {
                if let V::Object(f) = entry
                    && let (Some(V::Text(alias)), Some(V::Reference(r))) =
                        (f.get("behavior.alias"), f.get("behavior.reference"))
                    && let Some((o, t, n)) = crate::parse_node_target(r)
                    && o == owner
                    && t == scope
                    && let Some(row) = d.seq_host_node(g, n)
                {
                    templates.insert(alias.as_str(), row.template);
                }
            }
        }
        let mut adds = 0u64;
        let mut publications = BTreeSet::new();
        let mut exact_refs = BTreeSet::new();
        let mut incoming_text = 0u64;

        for action in actions {
            let V::Object(f) = action else {
                return Err(invalid("invalid graph action"));
            };
            let (Some(V::Text(op)), Some(V::Object(args))) =
                (f.get("behavior.operation"), f.get("behavior.arguments"))
            else {
                return Err(invalid("missing graph sub-action"));
            };
            let ty = match op.as_str() {
                "blueprint.node_create" => match args.get("blueprint.node_kind") {
                    Some(V::Text(k)) => d.sequence_template(k),
                    _ => None,
                },
                "blueprint.library_call_create" => {
                    let spec = args.get("blueprint.library_spec").and_then(|v| {
                        if let V::Text(s) = v {
                            Some(s.as_str())
                        } else {
                            None
                        }
                    });
                    let exact = args.get("blueprint.callable_ref").and_then(|v| {
                        if let V::Text(s) = v {
                            Some(s.as_str())
                        } else {
                            None
                        }
                    });
                    if let Some((spec, reference)) = spec.zip(exact) {
                        let (spec, reference) = (spec.as_bytes(), reference.as_bytes());
                        if !d.has_canonical_retained_call(spec, reference) {
                            let publication = d.sequence_host_publication_key(spec, reference)?;
                            if exact_refs.insert((publication, db::BlobId::for_bytes(reference))) {
                                if publications.insert(publication) {
                                    incoming_text = add(incoming_text, spec.len() as u64)?;
                                }
                                incoming_text =
                                    add(incoming_text, add(reference.len() as u64, 256)?)?;
                                // An append compares the real preexisting spec
                                // and prior callable prefix; step count alone
                                // does not determine this source traversal.
                                out.literal_work = add(
                                    out.literal_work,
                                    add(
                                        mul_bound(incoming_text, 16)?,
                                        d.library_quote_source_work()?,
                                    )?,
                                )?;
                            }
                        }
                    }
                    Some(NodeTemplate::LibraryCall)
                }
                "behavior.local_reference_create" => {
                    out.callbacks = add(out.callbacks, 1)?;
                    Some(NodeTemplate::GetBinding)
                }
                "behavior.host_node_create" => {
                    let has_target = args.contains_key("behavior.target")
                        || args.contains_key("behavior.binding");
                    if has_target {
                        adds += 1;
                        out.callbacks += 2;
                    }
                    Some(NodeTemplate::HostQuery) // all three Host node kinds use the same catalog bound
                }
                "blueprint.pin_connect" => {
                    adds += 1;
                    None
                }
                "blueprint.property_set" | "blueprint.library_error_mode" => {
                    let kind = match f.get("behavior.target") {
                        Some(V::Reference(r)) => crate::parse_node_target(r)
                            .and_then(|(_, _, n)| d.seq_host_node(g, n).map(|n| n.template)),
                        Some(V::Object(a)) => match a.get("behavior.node_alias") {
                            Some(V::Text(n)) => templates.get(n.as_str()).copied(),
                            _ => None,
                        },
                        _ => None,
                    };
                    if kind.is_none() {
                        // unresolved addresses can name earlier births, never implicitly trust them
                        out.hosts += 1;
                        out.libraries += 1;
                    }
                    kind
                }
                _ => None,
            };
            if let Some(t) = ty {
                if host_template(t) {
                    out.hosts += 1;
                }
                if t == NodeTemplate::LibraryCall {
                    out.libraries += 1;
                }
                if let Some(V::Text(alias)) = f.get("behavior.alias") {
                    templates.insert(alias, t);
                }
            }
        }
        let mut incident = 0;
        for n in known {
            // Includes exact previously present edges/routes and presentation
            // memberships that a shape change or replacement could remove.
            if d.seq_host_node(g, n).is_none() {
                continue;
            }
            let (_, s) = d.sequence_node_cost(g, n)?;
            incident = add(incident, s.records)?;
            self.node_scope(d, g, n, &mut out, &mut cb)?;
        }
        let count = actions.len() as u64;
        // A step can produce two new nodes, their presentation, a target and a
        // wire. Repeated wire removal/reinsertion requires a preceding added
        // wire, so each old incident and each insertion is visited a bounded
        // number of times. Moves contribute only borrowed input selectors.
        out.keys = add(out.keys, add(16 * count + 4, 4 * incident)?)?;
        out.probes = add(out.probes, 16 * count + 4 * incident + input / 8)?;
        out.callbacks = add(out.callbacks, 4 * adds + 4 * count)?;
        let max_host_pins = d
            .component_host_specs()?
            .iter()
            .map(|s| s.inputs.len() + s.outputs.len() + 2)
            .max()
            .unwrap_or(0) as u64;
        out.probes = add(
            out.probes,
            mul_bound(add(out.hosts, adds * 3)?, max_host_pins + 4)?,
        )?;
        out.extra_source = mul_bound(incoming_text, 32)?;
        out.literal_work = add(out.literal_work, add(mul_bound(input, 8)?, PROBE * 4)?)?;
        out.amount(d)
    }
}

/// Stable sets are built once; cap cumulative allocations even for malformed
/// input by charging one private BTree node per potential distinct locator.
pub fn sequence_final_scratch_upper(steps: usize, input: u64) -> Result<u64> {
    if steps > crate::behavior::graph_actions::MAX_ACTIONS {
        return Err(budget("sequence final scratch action count"));
    }
    let n = add(mul_bound(steps as u64, 8)?, input / 32 + 1)?;
    let tree = 11 * (size_of::<K>() + size_of::<NodeTemplate>() + size_of::<String>())
        + 12 * size_of::<usize>()
        + 256;
    add(4096, mul_bound(1 + n / 5, tree as u64 * 4)?)
}
fn node_from(v: &Value) -> Option<&Value> {
    v.get("node")
        .and_then(|n| n.get("node"))
        .or_else(|| v.get("node").filter(|v| v.get("template").is_some()))
}
fn is_host_name(t: &str) -> bool {
    matches!(
        t,
        "HostQuery" | "HostCommand" | "HostTask" | "host_query" | "host_command" | "host_task"
    )
}
fn is_lib_name(t: &str) -> bool {
    matches!(t, "LibraryCall" | "library_call")
}
fn checked_steps<'a>(
    a: db::AssetId,
    d: &BlueprintWorkingDefinition,
    v: &'a Value,
) -> Result<&'a [Value]> {
    let s = v
        .get("definition_sequence")
        .ok_or_else(|| invalid("sequence source missing"))?;
    if s.get("owner")
        .and_then(Value::as_str)
        .and_then(|v| v.parse().ok())
        != Some(a)
        || s.get("definition")
            .and_then(Value::as_str)
            .and_then(|v| v.parse().ok())
            != Some(d.id())
    {
        return Err(invalid("sequence host owner differs"));
    }
    steps(v)
}
impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    pub fn sequence_final_transition_upper(
        &self,
        delta: &Value,
        raw_slot: Option<&Value>,
        reverse: bool,
        key: impl Fn(&Value) -> Option<CellId>,
        mut cb: impl FnMut(CellId, u64) -> Result<U>,
    ) -> Result<U> {
        let d = self
            .working_definition()
            .ok_or_else(|| invalid("sequence requires an inline Definition"))?;
        let seq = checked_steps(self.asset(), d, delta)?;
        let graph = raw_graph(delta)?;
        let mut out = Bound::default();
        let mut seen_nodes = BTreeSet::new();
        let mut seen_edges = BTreeSet::new();
        let mut raw_nodes = BTreeSet::new();
        if let Some(slot) = raw_slot {
            for row in slot
                .get("records")
                .and_then(Value::as_array)
                .ok_or_else(|| invalid("sequence slots missing"))?
            {
                if row.get("field").and_then(Value::as_str) != Some("target")
                    || row.get("before") != Some(&Value::Null)
                {
                    return Err(invalid("only target births belong to a graph sequence"));
                }
                let k = key(row.get("after").ok_or_else(dupe)?)
                    .ok_or_else(|| invalid("unreadable sequence target"))?;
                out.callback = widest(out.callback, cb(k, 1)?);
                out.callbacks += 1;
                out.keys += 2;
            }
        }
        for step in seq {
            if let Some(edits) = step
                .get("definition_declarations")
                .and_then(|p| p.get("edits"))
                .and_then(Value::as_array)
            {
                for e in edits {
                    out.probes += 1;
                    for val in [e.get("before"), e.get("after")]
                        .into_iter()
                        .flatten()
                        .filter(|v| !v.is_null())
                    {
                        if let Some(lib) = val.get("library_import") {
                            let s = crate::BlueprintDefinitionWitnessShape::from_value(lib)?;
                            out.literal_work =
                                add(out.literal_work, mul_bound(s.compact_bytes, 16)?)?;
                            out.extra_source =
                                add(out.extra_source, mul_bound(s.compact_bytes, 32)?)?;
                        }
                    }
                }
            }
            // Every potentially restored host/library/binding selected in the
            // raw before/after records contributes independently of whether its
            // node currently exists in the supplied directional source.
            visit_binding_text(step, 0, &mut |b| self.callback_source(b, &mut out, &mut cb))?;
            visit_new_host_records(step, 0, &mut |v| {
                if let Some(id) = v
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<NodeId>().ok())
                {
                    let t = v.get("template").and_then(Value::as_str).unwrap_or("");
                    if raw_nodes.insert((id, is_host_name(t), is_lib_name(t))) {
                        out.hosts += u64::from(is_host_name(t));
                        out.libraries += u64::from(is_lib_name(t));
                    }
                    let pins = v.get("pins").and_then(Value::as_array).map_or(0, Vec::len) as u64;
                    out.probes += pins + 2;
                    if let Some(p) = v.get("property") {
                        let value = p.get("value");
                        if let Some(b) = value.and_then(Value::as_str).and_then(bound_text) {
                            self.callback_source(b, &mut out, &mut cb)?;
                        }
                        if let Some(b) = value
                            .and_then(|v| v.get("context_target"))
                            .and_then(|v| v.get("binding"))
                            .and_then(Value::as_str)
                            .and_then(bound_text)
                        {
                            self.callback_source(b, &mut out, &mut cb)?;
                        }
                    }
                }
                Ok(())
            })?;
            d.visit_changed_record_keys_for_quote(step, |k| {
                out.keys += 1;
                out.probes += 2;
                match k {
                    K::Node(g, n) if g == graph => {
                        if seen_nodes.insert(n) {
                            self.node_scope(d, g, n, &mut out, &mut cb)?;
                            if let Some(v) = d.seq_host_node(g, n) {
                                out.hosts += u64::from(host_template(v.template));
                                out.libraries += u64::from(v.template == NodeTemplate::LibraryCall);
                            }
                        }
                    }
                    K::Wire(g, a, p, b, q) if g == graph => {
                        if seen_edges.insert((a, p, b, q)) {
                            if let Some(NodeProperty::Binding(Some(id))) =
                                d.seq_host_node(g, a).map(|n| &n.property)
                            {
                                self.callback_source(*id, &mut out, &mut cb)?;
                            }
                            for id in [a, b] {
                                out.probes += d
                                    .seq_host_node(g, id)
                                    .map_or(1, |n| n.pins.len() as u64 + 1);
                            }
                        }
                    }
                    K::Binding(id) => self.callback_source(id, &mut out, &mut cb)?,
                    _ => {}
                }
                Ok(())
            })?;
        }
        let count = seq.len() as u64;
        // A changed query or binding can refer to a different source than it
        // did in the directional input; each newly installed edge is visited
        // from at most its two endpoint checks plus its own record.
        let edge = seen_edges.len() as u64;
        out.keys = add(out.keys, 8 * count + 4 * edge + 4)?;
        out.callbacks = add(out.callbacks, 4 * count + 4 * edge)?;
        out.probes = add(out.probes, 16 * count + 8 * edge + 4)?;
        let max_host_pins = d
            .component_host_specs()?
            .iter()
            .map(|s| s.inputs.len() + s.outputs.len() + 2)
            .max()
            .unwrap_or(0) as u64;
        out.probes = add(
            out.probes,
            mul_bound(add(out.hosts, edge * 3)?, max_host_pins + 4)?,
        )?;
        let _ = reverse; // both actual images were inspected; neither can be assumed live
        out.literal_work = add(out.literal_work, 4 * PROBE)?;
        out.amount(d)
    }
}
fn spend(left: &mut U, c: U) -> Result<()> {
    charge(left, c)
}
fn same_metadata(a: &Value, b: &Value, left: &mut U) -> Result<bool> {
    spend(left, work(8))?;
    Ok(match (a, b) {
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Ok(false);
            }
            for (x, y) in a.iter().zip(b) {
                if !same_metadata(x, y, left)? {
                    return Ok(false);
                }
            }
            true
        }
        (Value::Object(a), Value::Object(b)) => {
            if a.len() != b.len() {
                return Ok(false);
            }
            for ((k, x), (l, y)) in a.iter().zip(b) {
                spend(left, work(k.len().min(l.len()) as u64 + 1))?;
                if k != l || !same_metadata(x, y, left)? {
                    return Ok(false);
                }
            }
            true
        }
        (Value::String(a), Value::String(b)) => {
            spend(left, work(a.len().min(b.len()) as u64 + 1))?;
            a == b
        }
        (Value::Number(a), Value::Number(b)) => {
            a.is_f64() == b.is_f64()
                && if a.is_f64() {
                    a.as_f64().map(f64::to_bits) == b.as_f64().map(f64::to_bits)
                } else {
                    a == b
                }
        }
        _ => a == b,
    })
}
fn visit_binding_text(
    v: &Value,
    depth: usize,
    visit: &mut dyn FnMut(BindingId) -> Result<()>,
) -> Result<()> {
    if depth > 128 {
        return Err(budget("sequence binding locator depth"));
    }
    match v {
        Value::String(s) => {
            if let Some(b) = s.rsplit('/').next().and_then(bound_text) {
                visit(b)?;
            }
        }
        Value::Array(a) => {
            for v in a {
                visit_binding_text(v, depth + 1, visit)?;
            }
        }
        Value::Object(m) => {
            for v in m.values() {
                visit_binding_text(v, depth + 1, visit)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn optional_metadata_same(a: Option<&Value>, b: Option<&Value>, left: &mut U) -> Result<bool> {
    match (a, b) {
        (Some(x), Some(y)) => same_metadata(x, y, left),
        (None, None) => Ok(true),
        _ => Ok(false),
    }
}
/// Additional hard restriction of graph-actions' declaration subfamily. Its
/// ordinary authoritative decoder/reducer also checks complete IDs, original
/// births and anchors. A property on a *node* cannot replace its declaration.
fn refinements(
    step: &Value,
    g: GraphId,
    born: &mut BTreeSet<BindingId>,
    left: &mut U,
) -> Result<()> {
    if let Some(e) = step.get("definition_declarations") {
        let rows = e
            .get("edits")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("missing sequence compound records"))?;
        let mut library = false;
        let mut nodes = 0;
        let mut bindings = 0;
        let mut wires = 0;
        for r in rows {
            spend(left, work(PROBE))?;
            let k = r.get("key").ok_or_else(dupe)?;
            let a = r.get("after").ok_or_else(dupe)?;
            let b = r.get("before").ok_or_else(dupe)?;
            if let Some(bid) = k
                .get("binding")
                .and_then(Value::as_str)
                .and_then(bound_text)
            {
                let v = a.get("binding").ok_or_else(dupe)?;
                if !b.is_null()
                    || v.get("id").and_then(Value::as_str).and_then(bound_text) != Some(bid)
                    || v.get("kind").and_then(Value::as_str) != Some("local_target")
                {
                    return Err(invalid("sequence cannot modify an existing binding"));
                }
                spend(left, key_unit())?;
                if !born.insert(bid) {
                    return Err(dupe());
                }
                bindings += 1;
            } else if let Some(parts) = k.get("node").and_then(Value::as_array) {
                if parts
                    .first()
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
                    != Some(g)
                    || !b.is_null()
                    || node_from(a).is_none()
                {
                    return Err(invalid("sequence compound accepts only new graph nodes"));
                }
                nodes += 1;
            } else if let Some(parts) = k.get("wire").and_then(Value::as_array) {
                if parts
                    .first()
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
                    != Some(g)
                    || !b.is_null()
                    || a.get("wire").is_none()
                {
                    return Err(invalid("sequence compound accepts only a new wire"));
                }
                wires += 1;
            } else if k.get("library_import").is_some() {
                if library {
                    return Err(dupe());
                }
                library = true;
                let new = a.get("library_import").ok_or_else(dupe)?;
                let refs = new
                    .get("callables")
                    .and_then(Value::as_array)
                    .ok_or_else(dupe)?;
                if new.get("package_source").is_some_and(|v| !v.is_null())
                    || new.get("reference_owner").is_some_and(|v| !v.is_null())
                {
                    return Err(invalid(
                        "sequence cannot install an external package source",
                    ));
                }
                if b.is_null() {
                    if refs.len() != 1 {
                        return Err(invalid("new library source needs one exact callable"));
                    }
                } else {
                    let old = b.get("library_import").ok_or_else(dupe)?;
                    let old_refs = old
                        .get("callables")
                        .and_then(Value::as_array)
                        .ok_or_else(dupe)?;
                    if refs.len() != old_refs.len() + 1
                        || !optional_metadata_same(old.get("id"), new.get("id"), left)?
                        || !optional_metadata_same(old.get("library"), new.get("library"), left)?
                        || !optional_metadata_same(
                            old.get("package_source"),
                            new.get("package_source"),
                            left,
                        )?
                        || !optional_metadata_same(
                            old.get("reference_owner"),
                            new.get("reference_owner"),
                            left,
                        )?
                    {
                        return Err(invalid(
                            "sequence cannot replace published library metadata",
                        ));
                    }
                    for (x, y) in old_refs.iter().zip(refs) {
                        if !same_metadata(x, y, left)? {
                            return Err(invalid("sequence cannot replace an existing callable"));
                        }
                    }
                }
            } else {
                return Err(invalid(
                    "sequence touches declarations outside the host closure",
                ));
            }
        }
        if nodes == 0
            || nodes > 2
            || bindings > 1
            || wires > 1
            || library && (nodes != 1 || bindings != 0 || wires != 0)
        {
            return Err(invalid("invalid sequence compound membership"));
        }
    } else if !["node_insert", "pin_shape", "wire_patch", "edit", "moves"]
        .iter()
        .any(|k| step.get(*k).is_some())
    {
        return Err(invalid("unknown graph sequence subfamily"));
    }
    Ok(())
}

impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    /// The source and destination were produced by the owning sequence
    /// producer or its source-checked reducer. The additional restriction on
    /// the normalized operation family is verified here before inheriting any
    /// unchanged host predicate. All actual host invocations have a matching
    /// source-specific debit immediately before execution.
    #[allow(clippy::too_many_arguments)]
    pub fn validate_sequence_final_host(
        &self,
        source: &Self,
        delta: &Value,
        slots: Option<&SlotEffect<L>>,
        reverse: bool,
        host: &impl crate::behavior::BehaviorHost<Resource, L>,
        mut cap: U,
        mut cb: impl FnMut(CellId, u64) -> Result<U>,
    ) -> Result<()> {
        let old = source
            .working_definition()
            .ok_or_else(|| invalid("sequence source Definition missing"))?;
        let new = self
            .working_definition()
            .ok_or_else(|| invalid("sequence destination Definition missing"))?;
        let graph = raw_graph(delta)?;
        let seq = checked_steps(self.asset(), new, delta)?;
        if source.asset() != self.asset()
            || source.slot_id() != self.slot_id()
            || old.id() != new.id()
            || !source.initial.shares_root(&self.initial)
            || !source.resources.shares_root(&self.resources)
            || !source
                .initial_by_binding
                .shares_root(&self.initial_by_binding)
        {
            return Err(invalid("sequence changed unrelated attachment owners"));
        }
        spend(&mut cap, work(PROBE))?;
        let mut births = BTreeSet::new();
        for step in seq {
            refinements(step, graph, &mut births, &mut cap)?;
        }
        let (first, last) = if reverse {
            (self, source)
        } else {
            (source, self)
        };
        if first.targets.len().checked_add(births.len()) != Some(last.targets.len())
            || slots.map_or(0, |s| s.records.len()) != births.len()
        {
            return Err(invalid("sequence binding and target cardinality differ"));
        }
        if let Some(s) = slots {
            if s.owner != self.owner || s.slot != self.slot || s.definition != self.definition_id()
            {
                return Err(invalid("foreign sequence Slot"));
            }
            for r in &s.records {
                spend(&mut cap, work(PROBE))?;
                let SlotEdit::Target {
                    id,
                    before: None,
                    after: Some(target),
                } = r
                else {
                    return Err(invalid(
                        "only local target births are allowed in graph actions",
                    ));
                };
                if !births.remove(id)
                    || first.target(*id).is_some()
                    || first
                        .working_definition()
                        .unwrap()
                        .binding_kind(*id)?
                        .is_some()
                    || last.working_definition().unwrap().binding_kind(*id)?
                        != Some(crate::BindingKind::LocalTarget)
                    || last.target(*id) != Some(target)
                {
                    return Err(invalid("sequence target does not match its new binding"));
                }
                if !reverse {
                    spend(&mut cap, cb((self.key)(target), 1)?)?;
                    host.validate_local(target)?;
                }
            }
        }
        if !births.is_empty() {
            return Err(invalid("missing sequence target birth"));
        }
        let mut nodes = BTreeSet::new();
        let mut edges = BTreeSet::<Edge>::new();
        new.visit_changed_record_keys_for_quote(delta,|k|{
            spend(&mut cap,work(PROBE))?;
            match k{
                K::Node(g,n)if g==graph=>{
                    if new.seq_host_node(g,n).is_some_and(|node|relevant(node.template))&&!nodes.contains(&n){
                        spend(&mut cap,key_unit())?;nodes.insert(n);
                    }
                }
                K::Wire(g,a,p,b,q) if g==graph=>{
                    // A removed edge has no remaining host receiver. An
                    // unchanged edge is covered only if its node/target changed.
                    if new.seq_edge_exists(g,a,p,b,q)&&!old.seq_edge_exists(g,a,p,b,q)&&!edges.contains(&(a,p,b,q)){
                        spend(&mut cap,key_unit())?;edges.insert((a,p,b,q));
                    }
                }
                K::LibraryImport(_)|K::Binding(_)=>{}
                K::Presentation(g,_)|K::Comment(g,_)|K::Group(g,_)|K::GroupPins(g,_)|K::Route(g,_) if g==graph=>{}
                _=>return Err(invalid("graph action changes a different graph, variable, event, handler or interface")),
            }
            Ok(())
        })?;
        for n in nodes {
            let row = new.seq_host_node(graph, n).ok_or_else(dupe)?;
            if let NodeProperty::HostCall(call) = &row.property {
                // Preserve the actual registered spec and version check. A
                // new import also revalidated all preexisting used host
                // operations in the source-epoch builder.
                if call.operation.is_some() {
                    spend(&mut cap, new.seq_host_unit(true, false)?)?;
                } else {
                    spend(&mut cap, work(PROBE))?;
                }
                new.validate_host_row(graph, n, host)?;
            }
            if let NodeProperty::LibraryCall(call) = &row.property
                && !call.is_unselected()
            {
                spend(&mut cap, new.seq_host_unit(false, true)?)?;
                if let Some(blueprint_definition::LibraryContextTarget::Binding { binding }) =
                    call.context_target
                    && let Some(local) = self.target(binding)
                {
                    spend(&mut cap, cb((self.key)(local), 2)?)?;
                }
                new.seq_library_check(graph, n, |b| self.resource(b), |b| self.target(b), host)?;
            }
            let get = |node: Option<&crate::NodeData>| {
                node.and_then(|n| match n.property {
                    NodeProperty::Binding(b) if n.template == NodeTemplate::GetBinding => b,
                    _ => None,
                })
            };
            let old_node = old.seq_host_node(graph, n);
            // Only rebinding an existing GetBinding invalidates its previously
            // accepted outgoing getter connections. A newborn source has no
            // old edges; all its added wires were already enrolled above.
            let changed_source = old_node.is_some()
                && row.template == NodeTemplate::GetBinding
                && get(old_node) != get(Some(row));
            let changed_query = row.template == NodeTemplate::HostQuery;
            if changed_source || changed_query {
                spend(&mut cap, work((row.pins.len() as u64 + 1) * PROBE))?;
                new.seq_getter_edges(graph, n, changed_source, |a, p, b, q| {
                    spend(&mut cap, work(PROBE))?;
                    if !edges.contains(&(a, p, b, q)) {
                        spend(&mut cap, key_unit())?;
                        edges.insert((a, p, b, q));
                    }
                    Ok(())
                })?;
            }
        }
        for (a, p, b, q) in edges {
            let left = new.seq_host_node(graph, a);
            let right = new.seq_host_node(graph, b);
            if left.is_none_or(|n| n.template != NodeTemplate::GetBinding)
                || right.is_none_or(|n| n.template != NodeTemplate::HostQuery)
            {
                continue;
            }
            let visits = left.unwrap().pins.len() as u64 + right.unwrap().pins.len() as u64 + 1;
            spend(&mut cap, work(visits * PROBE))?;
            if let Some((binding, op)) = new.seq_getter_edge(graph, a, p, b, q)
                && let Some(target) = self.target(binding)
            {
                spend(&mut cap, cb((self.key)(target), 1)?)?;
                host.validate_local_query(target, op)?;
            }
        }
        Ok(())
    }
}
