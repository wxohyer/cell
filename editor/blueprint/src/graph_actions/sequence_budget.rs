//! Paid symbolic preflight. A birth is described by its actual registration
//! and earlier command, not by a lookup of a nonexistent ID in the old graph.
//! Numeric reservations are checked again against the real sub-kernel on the
//! exact intermediate source before it constructs any records.
use super::*;
use crate::{BlueprintDefinitionRecordKey as Key, BlueprintDefinitionWitnessShape as Shape};
use cell_project::{
    ProjectDomainTransitionUpperBound as Transition, ProjectDomainTypedActionUpperBound as Upper,
};
type Result<T> = std::result::Result<T, ProjectCommandError>;

pub(super) fn overflow() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        "graph action funding overflow",
    )
}
pub(super) fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or_else(overflow)
}
pub(super) fn mul(a: u64, b: u64) -> Result<u64> {
    a.checked_mul(b).ok_or_else(overflow)
}
pub(super) fn plus(a: Upper, b: Upper) -> Result<Upper> {
    Ok(Upper {
        work_units: add(a.work_units, b.work_units)?,
        staged_bytes: add(a.staged_bytes, b.staged_bytes)?,
        resident_bytes: add(a.resident_bytes, b.resident_bytes)?,
    })
}
pub(super) fn scaled(a: Upper, n: u64) -> Result<Upper> {
    Ok(Upper {
        work_units: mul(a.work_units, n)?,
        staged_bytes: mul(a.staged_bytes, n)?,
        resident_bytes: mul(a.resident_bytes, n)?,
    })
}
pub(super) fn max(a: Upper, b: Upper) -> Upper {
    Upper {
        work_units: a.work_units.max(b.work_units),
        staged_bytes: a.staged_bytes.max(b.staged_bytes),
        resident_bytes: a.resident_bytes.max(b.resident_bytes),
    }
}
pub(super) fn temporary(bytes: u64) -> Upper {
    Upper {
        work_units: bytes,
        staged_bytes: bytes,
        resident_bytes: bytes,
    }
}
pub(super) fn debit(remaining: &mut Upper, cost: Upper) -> Result<()> {
    for (axis, required, available) in [
        ("Work", cost.work_units, remaining.work_units),
        ("Stage", cost.staged_bytes, remaining.staged_bytes),
        ("Resident", cost.resident_bytes, remaining.resident_bytes),
    ] {
        if required > available {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                format!(
                    "graph action intermediate {axis} exceeds its source reservation: required={required}, remaining={available}"
                ),
            ));
        }
    }
    remaining.work_units -= cost.work_units;
    remaining.staged_bytes -= cost.staged_bytes;
    remaining.resident_bytes -= cost.resident_bytes;
    Ok(())
}
/// Work and Stage are cumulative, while only a successful child's owning
/// allocation crosses the next step boundary. Unknown residency stays on
/// the aggregate path. Envelopes shared by all steps are charged separately.
pub(super) struct StepQuote {
    total: Upper,
    resident: Option<(u64, u64)>, // live children, peak while running a child
}
impl StepQuote {
    pub(super) fn new(sequential: bool) -> Self {
        Self {
            total: Upper::default(),
            resident: sequential.then_some((0, 0)),
        }
    }
    pub(super) fn push(&mut self, peak: Upper, retained: Option<u64>) -> Result<()> {
        self.total = plus(self.total, peak)?;
        self.resident = self
            .resident
            .zip(retained)
            .map(|((live, high), retained)| -> Result<_> {
                let next = add(live, retained)?;
                Ok((next, high.max(add(live, peak.resident_bytes)?).max(next)))
            })
            .transpose()?;
        Ok(())
    }
    pub(super) fn upper(self) -> (Upper, bool) {
        let mut total = self.total;
        if let Some((_, high)) = self.resident {
            total.resident_bytes = high;
        }
        (total, self.resident.is_some())
    }
}

pub(super) struct StepFunds {
    remaining: Upper,
    live: Option<u64>,
}
impl StepFunds {
    pub(super) fn new(remaining: Upper, sequential: bool) -> Self {
        Self {
            remaining,
            live: sequential.then_some(0),
        }
    }
    pub(super) fn uses_sequential_resident(&self) -> bool {
        self.live.is_some()
    }
    pub(super) fn debit(&mut self, mut cost: Upper, retained: Option<u64>) -> Result<()> {
        if let Some(live) = self.live {
            let retained =
                retained.ok_or_else(|| fail("missing sequential child retention proof"))?;
            let requested = add(live, cost.resident_bytes.max(retained))?;
            if requested > self.remaining.resident_bytes {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    format!(
                        "graph action live Resident exceeds its source reservation: required={requested}, available={}",
                        self.remaining.resident_bytes,
                    ),
                ));
            }
            cost.resident_bytes = 0;
            self.live = Some(add(live, retained)?);
        }
        debit(&mut self.remaining, cost)
    }
}

/// Only symbolic/request objects are built in a numeric quote. The byte input
/// bounds the number of tagged SemanticValue leaves, small independent BTree
/// roots, string payloads and alias expansions. No Definition or candidate is
/// serialized or cloned by this visitor.
pub fn request_decode_scratch_upper(input: u64) -> Result<u64> {
    let map = 11 * (size_of::<SemanticName>() + size_of::<SemanticValue>())
        + 18 * size_of::<usize>()
        + 128;
    // Each serialized step/argument contributes a key and a tagged value;
    // even malformed input can reach a sparse map after only a few bytes.
    // The largest allocation is a single cloned arguments map per step,
    // two live alias-summary maps and counting-serializer owned key strings.
    add(8192, mul(input, (map as u64).div_ceil(12) + 16)?)
}

pub fn quote_scratch_upper(input: u64) -> Result<u64> {
    // Even the shortest accepted action has an operation and an object of
    // arguments. Malformed short values are rejected before any map entry.
    let steps =
        usize::try_from((input / 32 + 1).min(MAX_ACTIONS as u64)).map_err(|_| overflow())?;
    add(
        request_decode_scratch_upper(input)?,
        crate::SequenceLibraryGrowth::scratch_upper(steps)?,
    )
}

/// Numeric quote scratch for the stored directional record as well as the
/// original request. Core calls this before scanning either. Every new map
/// entry needs a complete persistent node ID in the borrowed receipt (at
/// least 36 UTF-8 bytes). Independent empty/sparse roots are counted apart.
pub fn transition_quote_scratch_upper(
    request_hint: u64,
    wire: u64,
    steps: usize,
    reverse: bool,
) -> Result<u64> {
    if steps > MAX_ACTIONS || request_hint > super::request_profile::MAX_REQUEST_BYTES as u64 {
        return Err(fail("graph sequence request or step count exceeds profile"));
    }
    let proof = original_verification_scratch(request_hint, wire, steps)?;
    if reverse {
        add(proof, receipt_map_scratch(wire)?)
    } else {
        Ok(proof)
    }
}
pub(super) fn original_verification_scratch(request: u64, wire: u64, steps: usize) -> Result<u64> {
    let aliases = mul(steps as u64, 4 * size_of::<NodeId>() as u64 + 128)?;
    add(
        quote_scratch_upper(request)?,
        add(receipt_map_scratch(wire)?, aliases)?,
    )
}
pub(super) fn receipt_map_scratch(wire: u64) -> Result<u64> {
    let entries = wire / 36;
    let blocks = 1 + entries / 5;
    let block = (11 * (size_of::<NodeId>() + size_of::<NodeBound>())
        + 12 * size_of::<usize>()
        + 256) as u64;
    // Each numeric pass owns its own map. Undo first quotes a real inverse
    // reducer and then its original-intent proof; both allocations are staged.
    add(mul(blocks, block)?, 2048)
}

#[derive(Clone, Copy, Default)]
pub(super) struct NodeBound {
    pub(super) row: Shape,
    pub(super) family: u64,
    pub(super) incident: Shape,
    pub(super) pins: usize,
    pub(super) nominal: bool,
    pub(super) signature: Option<blueprint_definition::SignatureShape>,
}
pub(super) fn pin_widths<'a>(
    pins: impl Iterator<Item = &'a blueprint_definition::PinDefinition>,
) -> Result<blueprint_definition::SignatureShape> {
    let mut s = blueprint_definition::SignatureShape::default();
    for p in pins {
        s.pins = add(s.pins, 1)?;
        match p.direction {
            blueprint_definition::PinDirection::Input => s.inputs += 1,
            blueprint_definition::PinDirection::Output => s.outputs += 1,
        };
        s.id_bytes = add(s.id_bytes, p.id.len() as u64)?;
        s.label_bytes = add(s.label_bytes, p.label.len() as u64)?;
    }
    s.generated_work = add(mul(s.pins, 256)?, add(s.id_bytes, s.label_bytes)?)?;
    Ok(s)
}
fn sum_signature(
    a: blueprint_definition::SignatureShape,
    b: blueprint_definition::SignatureShape,
) -> Result<blueprint_definition::SignatureShape> {
    Ok(blueprint_definition::SignatureShape {
        pins: add(a.pins, b.pins)?,
        inputs: add(a.inputs, b.inputs)?,
        outputs: add(a.outputs, b.outputs)?,
        id_bytes: add(a.id_bytes, b.id_bytes)?,
        label_bytes: add(a.label_bytes, b.label_bytes)?,
        generated_work: add(a.generated_work, b.generated_work)?,
    })
}
impl NodeBound {
    pub(super) fn source(d: &BlueprintWorkingDefinition, g: GraphId, n: NodeId) -> Result<Self> {
        let row = d
            .record_shape(&Key::Node(g, n))
            .ok_or_else(|| fail("sequence source row is absent"))?;
        let (family, incident) = d.sequence_node_cost(g, n)?;
        let lease = d
            .graph(GraphTarget::Definition {
                definition: d.id(),
                graph: g,
            })
            .ok_or_else(|| fail("missing source graph"))?;
        let node = lease.node(n).ok_or_else(|| fail("missing live node"))?;
        let pins = node.pin_count();
        let definitions = || (0..pins).filter_map(|i| node.pin(i));
        let nominal = definitions().any(|p| {
            matches!(
                p.data_type,
                blueprint_definition::PinType::LibraryType { .. }
                    | blueprint_definition::PinType::ImportedLibraryType { .. }
            )
        });
        let signature = Some(pin_widths(definitions())?);
        Ok(Self {
            row,
            family,
            incident,
            pins,
            nominal,
            signature,
        })
    }
    pub(super) fn combined(self, peer: Self) -> Result<Self> {
        Ok(Self {
            row: self.row.checked_add(peer.row)?,
            family: add(self.family, peer.family)?,
            incident: self.incident.checked_add(peer.incident)?,
            pins: self.pins.checked_add(peer.pins).ok_or_else(overflow)?,
            nominal: self.nominal || peer.nominal,
            signature: match (self.signature, peer.signature) {
                (Some(a), Some(b)) => Some(sum_signature(a, b)?),
                (None, other) if self.pins == 0 => other,
                (other, None) if peer.pins == 0 => other,
                _ => None,
            },
        })
    }
    fn moved_groups(self) -> Result<Shape> {
        let mut shape = self.incident.scaled(2)?;
        shape.compact_bytes = add(shape.compact_bytes, mul(self.incident.records, 256)?)?;
        Ok(shape)
    }
    pub(super) fn pin_kernel(
        self,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        growth: usize,
        input: Shape,
        field: Option<&str>,
        library: &crate::SequenceLibraryGrowth,
        prepare: bool,
    ) -> Result<Transition> {
        if let Some(signature) = self.signature {
            return d.sequence_pin_kernel_upper_with_signature(
                g,
                growth,
                self.row,
                signature,
                self.family,
                self.incident,
                input,
                field,
                library,
                prepare,
            );
        }
        d.sequence_pin_kernel_upper(
            g,
            growth,
            self.row,
            self.pins,
            self.family,
            self.incident,
            input,
            field,
            library,
            prepare,
        )
    }
    pub(super) fn wire_kernel(
        self,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        growth: usize,
        input: Shape,
        library: &crate::SequenceLibraryGrowth,
        prepare: bool,
    ) -> Result<Transition> {
        d.sequence_wire_kernel_upper(
            g,
            growth,
            self.incident,
            input,
            self.nominal,
            library,
            prepare,
        )
    }
    pub(super) fn move_kernel(
        self,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        growth: usize,
        selected: usize,
        input: Shape,
        prepare: bool,
    ) -> Result<Transition> {
        d.sequence_move_kernel_upper(
            g,
            growth,
            selected,
            self.row,
            self.family,
            self.pins,
            self.incident,
            input,
            prepare,
        )
    }
    fn cost(
        self,
        d: &BlueprintWorkingDefinition,
        growth: usize,
        input: Shape,
        adjacent: bool,
    ) -> Result<Upper> {
        let mut shape = self.row.scaled(2)?.checked_add(input)?;
        if adjacent {
            shape = shape.checked_add(self.incident)?
        }
        let row = d.witness_and_refresh_upper(shape)?;
        // Before and after Node/Pin semantic families and independent paired
        // Diff/codec ownership. Price the COW mutations of these members
        // from current source heights, separately from their record bytes.
        let payload = plus(scaled(row, 2)?, temporary(mul(self.family, 8)?))?;
        plus(
            temporary(
                d.sequence_member_paths_after_growth(
                    growth,
                    0,
                    self.pins,
                    1,
                    if adjacent {
                        usize::try_from(self.incident.records).map_err(|_| overflow())?
                    } else {
                        0
                    },
                )?
                .0,
            ),
            payload,
        )
    }
}

pub(super) fn raw_arguments<'a>(
    fields: &'a BTreeMap<SemanticName, SemanticValue>,
) -> Result<&'a BTreeMap<SemanticName, SemanticValue>> {
    fields
        .get("behavior.arguments")
        .ok_or_else(|| fail("missing graph action arguments"))
        .and_then(object)
}
pub(super) fn symbol<'a>(v: &'a SemanticValue) -> Option<&'a str> {
    let SemanticValue::Object(m) = v else {
        return None;
    };
    match m.get("behavior.node_alias") {
        Some(SemanticValue::Text(s)) => Some(s),
        _ => None,
    }
}
pub(super) fn alias_references(value: &SemanticValue) -> Result<u64> {
    if symbol(value).is_some() {
        return Ok(1);
    }
    match value {
        SemanticValue::Object(fields) => fields
            .values()
            .try_fold(0, |n, v| add(n, alias_references(v)?)),
        SemanticValue::List(values) => values
            .iter()
            .try_fold(0, |n, v| add(n, alias_references(v)?)),
        _ => Ok(0),
    }
}
pub(super) fn resolved_input_upper(row: &SemanticValue) -> Result<Shape> {
    let mut shape = Shape::from_value(row)?;
    // Subrequest envelope and complete fixed-width canonical node/pin
    // locators replacing each local alias, including nested argument lists.
    shape.compact_bytes = add(
        shape.compact_bytes,
        add(512, mul(384, alias_references(row)?)?)?,
    )?;
    Ok(shape)
}
fn source_node(v: &SemanticValue, graph: GraphTarget, owner: CellId) -> Result<Option<NodeId>> {
    let SemanticValue::Reference(r) = v else {
        return Ok(None);
    };
    let result = parse_node_target(r)
        .map(|(o, g, n)| (o, g, n))
        .or_else(|| parse_pin_target(r).map(|(o, g, n, _)| (o, g, n)));
    if let Some((o, g, n)) = result {
        if o != owner || g != graph {
            return Err(fail("sequence target outside graph"));
        }
        return Ok(Some(n));
    }
    Ok(None)
}

#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
enum Subject {
    Existing(NodeId),
    Born(usize),
}
/// A symbolic node has no fabricated persistent ID. Until a property changes,
/// borrow the actual live source or use the registered template's default
/// field source. Only inline projected signature fields survive to the next
/// step of the paid quote.
struct Header {
    local: Option<crate::author_signature::LocalSignatureSummary>,
    template: NodeTemplate,
    original: Option<NodeId>,
    property: Option<NodeProperty>,
    arguments: usize,
}
impl Header {
    fn project(
        &mut self,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        key: &str,
        value: &SemanticValue,
    ) -> Result<Option<(Shape, u64, usize, blueprint_definition::SignatureShape)>> {
        // A selected portable callable can exist for the first time in this
        // batch. Its actual source already supplied the maximum capture-mode
        // signature; never look that unborn import up in the old Definition.
        if let Some(summary) = self.local {
            if crate::author_signature::signature_preserving_property(key) {
                return Ok(None);
            }
            let updated = summary.project_typed(key, value)?;
            self.local = Some(updated);
            let shape = updated.shape()?;
            let (record, family) = d.sequence_pin_fields_upper(shape)?;
            return Ok(Some((
                record,
                family,
                usize::try_from(shape.pins).map_err(|_| overflow())?,
                shape,
            )));
        }
        if self.template == NodeTemplate::LibraryCall {
            return Ok(None);
        }
        let scope = GraphTarget::Definition {
            definition: d.id(),
            graph: g,
        };
        let lease = d
            .graph(scope)
            .ok_or_else(|| fail("missing signature declaration scope"))?;
        let default;
        let source = if let Some(value) = &self.property {
            value
        } else if let Some(id) = self.original {
            &lease
                .node(id)
                .ok_or_else(|| fail("missing current signature field source"))?
                .property
        } else {
            default = NodeProperty::for_template(self.template);
            &default
        };
        let projected = crate::author_signature::project_symbolic_signature_property(
            self.template,
            source,
            self.arguments,
            key,
            value,
        )?;
        let (updated, args) = match projected {
            crate::author_signature::ProjectedSignatureProperty::OwnedInline(p) => {
                (Some(p), self.arguments)
            }
            crate::author_signature::ProjectedSignatureProperty::FormatCount {
                arguments, ..
            } => (None, arguments),
            crate::author_signature::ProjectedSignatureProperty::BorrowedUnchanged(_) => {
                return Ok(None);
            }
        };
        let shape = d.sequence_symbolic_signature(
            g,
            self.template,
            updated.as_ref().unwrap_or(source),
            args,
        )?;
        let (record, family) = d.sequence_pin_fields_upper(shape)?;
        if let Some(property) = updated {
            self.property = Some(property)
        }
        self.arguments = args;
        Ok(Some((
            record,
            family,
            usize::try_from(shape.pins).map_err(|_| overflow())?,
            shape,
        )))
    }
}
struct Forecast<'a> {
    d: &'a BlueprintWorkingDefinition,
    owner: CellId,
    graph: GraphTarget,
    graph_id: GraphId,
    symbols: BTreeMap<&'a str, Subject>,
    nodes: BTreeMap<Subject, NodeBound>,
    edited: std::collections::BTreeSet<Subject>,
    headers: BTreeMap<Subject, Header>,
    step_index: usize,
    growth: usize,
    library_scan: u64,
    library_growth: crate::SequenceLibraryGrowth,
    total: Upper,
    witness: Shape,
}
impl<'a> Forecast<'a> {
    fn subject(&self, v: &SemanticValue) -> Result<Option<Subject>> {
        if let Some(name) = symbol(v) {
            return self
                .symbols
                .get(name)
                .copied()
                .map(Some)
                .ok_or_else(|| fail("forward or unknown graph alias"));
        }
        Ok(source_node(v, self.graph, self.owner)?.map(Subject::Existing))
    }
    fn target(&mut self, v: &SemanticValue) -> Result<Option<NodeBound>> {
        let Some(subject) = self.subject(v)? else {
            return Ok(None);
        };
        if let Some(b) = self.nodes.get(&subject) {
            return Ok(Some(*b));
        }
        let Subject::Existing(id) = subject else {
            return Err(fail("missing symbolic birth"));
        };
        let bound = NodeBound::source(self.d, self.graph_id, id)?;
        self.nodes.insert(subject, bound);
        Ok(Some(bound))
    }
    fn remember(&mut self, v: &SemanticValue, b: NodeBound) -> Result<()> {
        if let Some(subject) = self.subject(v)? {
            self.nodes.insert(subject, b);
            self.edited.insert(subject);
        }
        Ok(())
    }
    fn projected_signature(
        &mut self,
        subject: Subject,
        field: &str,
        value: &SemanticValue,
    ) -> Result<Option<(Shape, u64, usize, blueprint_definition::SignatureShape)>> {
        if !self.headers.contains_key(&subject) {
            let Subject::Existing(id) = subject else {
                return Err(fail("missing symbolic signature source"));
            };
            let graph = self
                .d
                .graph(self.graph)
                .ok_or_else(|| fail("missing live signature graph"))?;
            let n = graph
                .node(id)
                .ok_or_else(|| fail("missing live signature node"))?;
            self.headers.insert(
                subject,
                Header {
                    local: crate::author_signature::LocalSignatureSummary::from_source(
                        n.template,
                        n.property.borrowed_source(),
                    ),
                    template: n.template,
                    original: Some(id),
                    arguments: n.format_text_arguments,
                    property: None,
                },
            );
        }
        self.headers.get_mut(&subject).expect("populated").project(
            self.d,
            self.graph_id,
            field,
            value,
        )
    }
    fn step(&mut self, outer: &SemanticActionRequest, row: &'a SemanticValue) -> Result<()> {
        let fields = object(row)?;
        let op = text(fields, "behavior.operation")?;
        if !allowed(op) {
            return Err(fail("unsupported graph action operation"));
        }
        let args = raw_arguments(fields)?;
        let shape = Shape::from_value(row)?;
        let target = fields.get("behavior.target");
        let mut node = target
            .map(|t| self.target(t))
            .transpose()?
            .flatten()
            .unwrap_or_default();
        let input = resolved_input_upper(row)?;
        let numeric_request = match target {
            Some(SemanticValue::Reference(r)) => Some(r.as_ref()),
            None => Some(&outer.target),
            _ => None,
        }
        .map(|target| -> Result<_> {
            Ok(SemanticActionRequest {
                request_id: outer.request_id,
                target: target.clone(),
                operation: op.parse().map_err(|_| fail("invalid graph operation"))?,
                arguments: args.clone(),
                expected_revision: outer.expected_revision,
                dry_run: false,
            })
        })
        .transpose()?;
        let mut kernel = Upper::default();
        let mut added = 0usize;
        let mut witness = Shape::default();
        let mut born = None;
        if matches!(
            op,
            "blueprint.node_create"
                | "blueprint.library_call_create"
                | "behavior.host_node_create"
                | "behavior.local_reference_create"
        ) {
            let r = numeric_request
                .as_ref()
                .ok_or_else(|| fail("node birth requires an existing graph target"))?;
            if op == "blueprint.library_call_create" {
                debit_library_scan(
                    &mut self.library_scan,
                    self.d,
                    r,
                    Some(&self.library_growth),
                    false,
                )?;
            }
            let explicit = if op.starts_with("behavior.") {
                self.d.node_host_prepare_upper(r, input.compact_bytes)?
            } else if op == "blueprint.library_call_create" {
                self.d.sequence_library_advance_request_upper(
                    r,
                    input.compact_bytes,
                    &mut self.library_growth,
                )?
            } else {
                self.d
                    .prepare_with_candidate_upper(r, input.compact_bytes)?
            };
            kernel = explicit.ok_or_else(|| fail("missing graph constructor quote"))?;
            if op == "blueprint.library_call_create" {
                kernel = plus(
                    kernel,
                    self.d.sequence_library_node_extra(&self.library_growth)?,
                )?;
            }
            if op.starts_with("behavior.") {
                // Host placement and the optional existing GetBinding search
                // walk the current graph's nodes, including this batch's births.
                kernel.work_units = add(kernel.work_units, mul(384, self.growth as u64)?)?;
            }
            let (record, family, pins) = if op == "blueprint.node_create" {
                let Some(SemanticValue::Text(kind)) = args.get("blueprint.node_kind") else {
                    return Err(fail("missing created node kind"));
                };
                let (s, f, pins) = self
                    .d
                    .sequence_create_profile(kind)
                    .ok_or_else(|| fail("unregistered graph node kind"))?;
                (s, f, pins)
            } else {
                let (record, family, pins) = self
                    .d
                    .sequence_newborn_shape(r, input.compact_bytes)?
                    .ok_or_else(|| fail("missing selected callable/Host output shape"))?;
                (record, family, pins)
            };
            // A normal create emits one true Node record and a presentation.
            // The compound constructors separately price all rows of their
            // actual install (e.g. selected LibraryImport, binding and wire).
            // A separate witness allowance never becomes step-kernel credit.
            witness = if op == "blueprint.node_create" {
                record.checked_add(presentation_shape())?
            } else {
                self.d
                    .sequence_constructor_witness_shape(r, input.compact_bytes)?
                    .ok_or_else(|| fail("missing complete graph constructor witness"))?
            };
            let template = match op {
                "blueprint.node_create" => {
                    let Some(SemanticValue::Text(kind)) = args.get("blueprint.node_kind") else {
                        return Err(fail("missing graph node kind"));
                    };
                    self.d
                        .sequence_template(kind)
                        .ok_or_else(|| fail("unknown node template"))?
                }
                "behavior.local_reference_create" => NodeTemplate::GetBinding,
                "blueprint.library_call_create" => NodeTemplate::LibraryCall,
                _ => {
                    let Some(SemanticValue::Text(kind)) = args.get("behavior.operation") else {
                        return Err(fail("missing Host operation"));
                    };
                    let spec = self
                        .d
                        .component_host_specs()?
                        .iter()
                        .find(|s| s.operation.identifier() == kind)
                        .ok_or_else(|| fail("absent Host operation"))?;
                    match spec.kind {
                        blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
                        blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
                        blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
                    }
                }
            };
            if fields.contains_key("behavior.alias") {
                self.headers.insert(
                    Subject::Born(self.step_index),
                    Header {
                        local: crate::author_signature::LocalSignatureSummary::from_source(
                            template,
                            blueprint_definition::default_property_source(template),
                        ),
                        template,
                        original: None,
                        property: None,
                        arguments: 1,
                    },
                );
            }
            let supporting = usize::from(
                op == "behavior.host_node_create"
                    && (args.contains_key("behavior.target")
                        || args.contains_key("behavior.binding")),
            );
            let slots = usize::from(matches!(
                op,
                "blueprint.library_call_create" | "behavior.local_reference_create"
            )) + supporting;
            let ports = pins.checked_add(supporting).ok_or_else(overflow)?;
            let n = 1 + supporting;
            if self.growth > 0 {
                let grown = self
                    .d
                    .sequence_member_paths_after_growth(self.growth, slots, ports, n, supporting)?
                    .0;
                let baseline = self
                    .d
                    .sequence_member_paths_after_growth(0, slots, ports, n, supporting)?
                    .0;
                kernel = plus(kernel, temporary(grown.saturating_sub(baseline)))?;
            }
            added = (n + ports + slots)
                .checked_mul(2)
                .and_then(|v| v.checked_add(supporting))
                .ok_or_else(overflow)?;
            born = Some(NodeBound {
                row: record,
                family,
                incident: Default::default(),
                pins,
                signature: if op == "blueprint.node_create"
                    && !template.has_dynamic_signature()
                    && template.pins().len() == pins
                {
                    Some(pin_widths(template.pins().iter())?)
                } else {
                    None
                },
                nominal: if op == "blueprint.node_create" {
                    false
                } else {
                    self.d.sequence_newborn_may_have_nominal_pin(r)?
                },
            });
        } else {
            // A concrete, present, unchanged source can additionally quote the
            // ordinary kernel directly. A future alias cannot take this path.
            if let Some(r) = numeric_request.as_ref().filter(|_| {
                target
                    .and_then(|v| source_node(v, self.graph, self.owner).ok().flatten())
                    .is_some_and(|n| !self.edited.contains(&Subject::Existing(n)))
            }) && !args.values().any(|v| symbol(v).is_some())
                && op != "blueprint.nodes_move"
            {
                kernel = self
                    .d
                    .prepare_with_candidate_upper(r, input.compact_bytes)?
                    .unwrap_or_default();
            }
            let wire = op.starts_with("blueprint.pin_");
            let signature = op == "blueprint.library_error_mode"
                || (op == "blueprint.property_set"
                    && matches!(args.get("blueprint.property_name"),Some(SemanticValue::Text(p)) if !crate::author_signature::signature_preserving_property(p)));
            let before_node = node;
            if wire {
                let mut endpoints = node;
                if let Some(peer) = args.get("blueprint.target_pin")
                    && let Some(mut b) = self.target(peer)?
                {
                    endpoints = endpoints.combined(b)?;
                    kernel = plus(kernel, b.cost(self.d, self.growth, input, true)?)?;
                    witness = witness.checked_add(b.incident.checked_add(edge_shape())?)?;
                    b.incident = b.incident.checked_add(edge_shape())?;
                    self.remember(peer, b)?;
                }
                kernel = max(
                    kernel,
                    endpoints
                        .wire_kernel(
                            self.d,
                            self.graph_id,
                            self.growth,
                            input,
                            &self.library_growth,
                            true,
                        )?
                        .peak,
                );
                node.incident = node.incident.checked_add(edge_shape())?;
                added = usize::from(op == "blueprint.pin_connect");
            }
            if op == "blueprint.node_move" {
                kernel = max(
                    kernel,
                    node.move_kernel(self.d, self.graph_id, self.growth, 1, input, true)?
                        .peak,
                );
            }
            if op == "blueprint.nodes_move" {
                let mut metrics = NodeBound::default();
                if let Some(SemanticValue::List(nodes)) = args.get("blueprint.nodes") {
                    for v in nodes {
                        if let Some(b) = self.target(v)? {
                            metrics = metrics.combined(b)?;
                            kernel =
                                plus(kernel, b.cost(self.d, self.growth, Shape::default(), true)?)?;
                            witness = witness.checked_add(
                                b.moved_groups()?
                                    .checked_add(presentation_shape().scaled(2)?)?,
                            )?;
                        }
                    }
                    kernel = max(
                        kernel,
                        metrics
                            .move_kernel(
                                self.d,
                                self.graph_id,
                                self.growth,
                                nodes.len(),
                                input,
                                true,
                            )?
                            .peak,
                    );
                }
            }
            kernel = max(
                kernel,
                node.cost(self.d, self.growth, input, wire || signature)?,
            );
            if signature {
                if let (Some(t), Some(SemanticValue::Text(field)), Some(value)) = (
                    target,
                    args.get("blueprint.property_name"),
                    args.get("blueprint.property_value"),
                ) {
                    if let Some(subject) = self.subject(t)?
                        && let Some((pins, pin_family, count, projected)) =
                            self.projected_signature(subject, field, value)?
                    {
                        node.row = node.row.checked_add(pins)?;
                        node.family = add(node.family, pin_family)?;
                        node.pins = count;
                        node.signature = Some(projected);
                        added = added
                            .checked_add(count.checked_mul(2).ok_or_else(overflow)?)
                            .ok_or_else(overflow)?;
                        kernel = plus(kernel, node.cost(self.d, self.growth, input, true)?)?;
                    }
                }
            }
            if op == "blueprint.library_error_mode"
                && let Some(t) = target
                && let Some(Subject::Existing(id)) = self.subject(t)?
            {
                let mode = crate::library_error_authoring::parse_error_mode(
                    args.get("blueprint.error_mode")
                        .ok_or_else(|| fail("library error mode missing"))?,
                )?;
                let updated = self
                    .d
                    .sequence_existing_mode_shape(self.graph_id, id, mode)?;
                let (pins, family) = self.d.sequence_pin_fields_upper(updated)?;
                node.row = node.row.checked_add(pins)?;
                node.family = add(node.family, family)?;
                node.pins = usize::try_from(updated.pins).map_err(|_| overflow())?;
                node.signature = Some(updated);
                added = added
                    .checked_add(node.pins.checked_mul(2).ok_or_else(overflow)?)
                    .ok_or_else(overflow)?;
            }
            let field = match args.get("blueprint.property_name") {
                Some(SemanticValue::Text(s)) => Some(s.as_str()),
                _ => None,
            };
            if op == "blueprint.library_error_mode"
                || (op == "blueprint.property_set"
                    && !matches!(field, Some("blueprint.title" | "blueprint.enabled")))
            {
                let mut pair = before_node.combined(node)?;
                if !signature {
                    pair.incident = Shape::default();
                }
                let pin = pair.pin_kernel(
                    self.d,
                    self.graph_id,
                    self.growth,
                    input,
                    field,
                    &self.library_growth,
                    true,
                )?;
                kernel = plus(kernel, pin.peak)?;
                if signature
                    && field.is_some_and(|v| {
                        !crate::author_signature::local_signature_value(v)
                            && !matches!(v, "blueprint.comparison" | "blueprint.conversion_type")
                    })
                {
                    // A selector can introduce a resolved external nominal
                    // type even if the prior exposed signature was scalar.
                    node.nominal = true;
                }
            }
            // A later action on the same symbolic node may need to encode the
            // newly assigned value; retain only numeric extent in the plan.
            if !wire && op != "blueprint.node_move" && op != "blueprint.nodes_move" {
                let mut growth = shape;
                growth.records = 0;
                node.row = node.row.checked_add(growth)?;
            }
            // All potentially changed key families are explicit. Old/new row
            // contents, memberships, group/route incident rows and actual
            // prospective value/source extents are priced independently of the
            // child kernel. Overlapping steps can overpay, never grant credit.
            let mut rows = if wire {
                node.incident.checked_add(edge_shape())?
            } else {
                node.row
                    .scaled(2)?
                    .checked_add(presentation_shape().scaled(2)?)?
                    .checked_add(input)?
            };
            if signature {
                rows = rows.checked_add(node.incident.scaled(2)?)?;
            } else if op == "blueprint.node_move" {
                rows = rows.checked_add(node.moved_groups()?)?;
            }
            witness = witness.checked_add(rows)?;
            if let Some(t) = target {
                self.remember(t, node)?
            }
        }
        if let Some(SemanticValue::Text(alias)) = fields.get("behavior.alias") {
            alias_name(alias)?;
            let bound = born.ok_or_else(|| fail("only a node creation can bind an alias"))?;
            let id = Subject::Born(self.step_index);
            if self.symbols.len() >= MAX_ALIASES || self.symbols.insert(alias, id).is_some() {
                return Err(fail("duplicate or excessive alias"));
            }
            self.nodes.insert(id, bound);
        }
        let refresh_rows = add(mul(witness.records, 2)?, 2)?;
        let refresh = difference_for_witness(self.d, self.growth, refresh_rows)?;
        kernel = plus(kernel, temporary(refresh))?;
        self.growth = self.growth.checked_add(added).ok_or_else(overflow)?;
        self.step_index += 1;
        // Count the affected source/step envelope in addition to the ordinary
        // producer's COW and projection work. No identity is minted by a quote.
        self.witness = self.witness.checked_add(witness)?;
        self.total = plus(
            self.total,
            plus(kernel, self.d.witness_and_refresh_upper(input)?)?,
        )?;
        Ok(())
    }
}

// Independent tranche inside sequence_quote_work_upper (the other input
// passes remain funded). Check only a selected noncanonical library before
// any scan of current publication metadata. A canonical hit uses its digest
// index and needs no scan of unrelated import bodies.
pub(super) fn library_scan_budget(input: u64) -> Result<u64> {
    mul(input, 128)
}
pub(super) fn debit_library_scan(
    left: &mut u64,
    d: &BlueprintWorkingDefinition,
    r: &SemanticActionRequest,
    library: Option<&crate::SequenceLibraryGrowth>,
    known_install: bool,
) -> Result<()> {
    if r.operation.as_str() != "blueprint.library_call_create" {
        return Ok(());
    }
    let canonical = matches!((r.arguments.get("blueprint.library_spec"),r.arguments.get("blueprint.callable_ref")),
        (Some(SemanticValue::Text(s)),Some(SemanticValue::Text(c))) if d.has_canonical_retained_call(s.as_bytes(),c.as_bytes()));
    if known_install || !canonical {
        let needed = match library {
            Some(epoch) => epoch.quote_source_work_upper(d)?,
            None => d.library_quote_source_work()?,
        };
        *left = left.checked_sub(needed).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                format!(
                    "graph sequence library quote requires {needed} source work, remaining {left}"
                ),
            )
        })?;
    }
    Ok(())
}
pub(super) fn difference_for_witness(
    d: &BlueprintWorkingDefinition,
    growth: usize,
    rows: u64,
) -> Result<u64> {
    d.sequence_witness_growth_extra(growth, usize::try_from(rows).map_err(|_| overflow())?)
}
pub(super) fn actual_step_upper(
    d: &BlueprintWorkingDefinition,
    r: &SemanticActionRequest,
    bytes: u64,
) -> Result<Upper> {
    if let Some(host) = d.node_host_prepare_upper(r, bytes)? {
        return Ok(host);
    }
    if r.operation.as_str() == "blueprint.library_call_create" {
        return d
            .builtin_or_insert_prepare_upper(r, bytes)?
            .ok_or_else(|| fail("missing selected library creation cost"));
    }
    d.prepare_with_candidate_upper(r, bytes)?
        .ok_or_else(|| fail("missing indexed graph action upper"))
}
fn presentation_shape() -> Shape {
    Shape {
        records: 1,
        compact_bytes: 384,
        objects: 1,
        fields: 2,
        arrays: 2,
        items: 4,
        strings: 2,
    }
}
pub(super) fn edge_shape() -> Shape {
    Shape {
        records: 1,
        compact_bytes: 256,
        objects: 1,
        fields: 4,
        arrays: 0,
        items: 0,
        strings: 8,
    }
}
pub(super) fn forecast(
    d: &BlueprintWorkingDefinition,
    r: &SemanticActionRequest,
) -> Result<(Upper, Upper)> {
    let request_bytes = super::validate_request_extent(r)?;
    let (owner, graph) = parse_graph_target(&r.target)
        .ok_or_else(|| fail("complete graph batch target required"))?;
    let GraphTarget::Definition {
        graph: graph_id,
        definition,
    } = graph;
    if owner != d.asset().into_raw() || definition != d.id() || d.graph(graph).is_none() {
        return Err(fail("graph batch source differs"));
    }
    let mut f = Forecast {
        d,
        owner,
        graph,
        graph_id,
        symbols: BTreeMap::new(),
        nodes: BTreeMap::new(),
        edited: Default::default(),
        headers: Default::default(),
        step_index: 0,
        growth: 0,
        library_scan: library_scan_budget(request_bytes)?,
        library_growth: Default::default(),
        total: Upper::default(),
        witness: Shape::default(),
    };
    if let Some(SemanticValue::List(aliases)) = r.arguments.get("behavior.aliases") {
        if aliases.len() > MAX_ALIASES {
            return Err(fail("excessive graph aliases"));
        }
        for v in aliases {
            let o = object(v)?;
            let alias = text(o, "behavior.alias")?;
            alias_name(alias)?;
            let n = source_node(
                o.get("behavior.reference")
                    .ok_or_else(|| fail("missing initial alias"))?,
                graph,
                owner,
            )?
            .ok_or_else(|| fail("invalid initial alias"))?;
            let id = Subject::Existing(n);
            if !f.nodes.contains_key(&id) {
                f.nodes.insert(id, NodeBound::source(d, graph_id, n)?);
            }
            if f.symbols.insert(alias, id).is_some() {
                return Err(fail("duplicate initial alias"));
            }
        }
    }
    for row in super::sequence::action_rows(r)? {
        f.step(r, row)?;
    }
    Ok((f.total, f.witness.upper()?))
}

/// Preparation includes one fresh forecast inside the operation and local
/// encode/alias/receipt scratch and the complete Definition record witness.
/// The enclosing host independently prices its wrapper, Slot and host callbacks.
pub fn prepare_indexed_upper(
    d: &BlueprintWorkingDefinition,
    r: &SemanticActionRequest,
    input: u64,
) -> Result<Upper> {
    let (kernels, witness) = forecast(d, r)?;
    let mut u = plus(kernels, witness)?;
    let scratch = quote_scratch_upper(input)?;
    // The execution repeats the numerical forecast, then resolves and
    // validates real requests on intermediate sources. Scratch is sequential:
    // pay both cumulative passes but do not double their temporary peak.
    let quote_work = d.sequence_quote_work_upper(super::sequence::action_rows(r)?.len(), input)?;
    u = plus(
        u,
        Upper {
            work_units: mul(quote_work, 2)?,
            staged_bytes: mul(scratch, 2)?,
            resident_bytes: scratch,
        },
    )?;
    // Actual child requests and records coexist with the accumulated receipt;
    // its Value encoding and final canonical comparisons visit those rows.
    plus(u, Shape::from_value(&r.arguments)?.upper()?)
}
