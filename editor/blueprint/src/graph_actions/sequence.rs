//! A transaction uses the actual immutable successor for the next action.
//! Aliases and partially produced records are local to this call. Neither is
//! installed until the owning host has validated the entire result.
use super::*;
use crate::attachment_working::{AttachmentWorking, SlotEffect};
use cell_project::{ProjectDomainAssetReference as Resource, ProjectDomainPrepareContext};
use serde_json::Value;

type Result<T> = std::result::Result<T, ProjectCommandError>;

pub(super) fn action_rows(request: &SemanticActionRequest) -> Result<&[SemanticValue]> {
    if request
        .arguments
        .keys()
        .any(|key| !matches!(key.as_str(), "behavior.actions" | "behavior.aliases"))
    {
        return Err(fail("unknown graph actions argument"));
    }
    let Some(SemanticValue::List(rows)) = request.arguments.get("behavior.actions") else {
        return Err(fail("graph actions must be a list"));
    };
    if rows.is_empty() || rows.len() > MAX_ACTIONS {
        return Err(fail("graph actions count exceeds 1..1024"));
    }
    Ok(rows)
}

fn initial_aliases(
    request: &SemanticActionRequest,
    owner: CellId,
    target: GraphTarget,
    graph: &BlueprintWorkingGraph,
) -> Result<BTreeMap<String, NodeId>> {
    let mut aliases = BTreeMap::new();
    let Some(value) = request.arguments.get("behavior.aliases") else {
        return Ok(aliases);
    };
    let SemanticValue::List(rows) = value else {
        return Err(fail("graph aliases must be a list"));
    };
    if rows.len() > MAX_ALIASES {
        return Err(fail("graph alias count exceeds budget"));
    }
    for row in rows {
        let row = object(row)?;
        if row.len() != 2 {
            return Err(fail(
                "graph initial alias needs name and complete reference",
            ));
        }
        let name = text(row, "behavior.alias")?;
        alias_name(name)?;
        let Some(SemanticValue::Reference(reference)) = row.get("behavior.reference") else {
            return Err(fail("graph initial alias needs a node reference"));
        };
        let Some((asset, actual, node)) = parse_node_target(reference) else {
            return Err(fail("invalid graph initial node reference"));
        };
        if asset != owner || actual != target || graph.node(node).is_none() {
            return Err(fail("graph initial alias crosses graph or is absent"));
        }
        if aliases.insert(name.to_owned(), node).is_some() {
            return Err(fail("duplicate graph alias"));
        }
    }
    Ok(aliases)
}

fn scoped_target(graph: &BlueprintWorkingGraph, target: &SemanticRef) -> bool {
    let owner = graph.asset().into_raw();
    let scope = graph.target();
    parse_graph_target(target) == Some((owner, scope))
        || parse_node_target(target)
            .is_some_and(|(d, g, n)| d == owner && g == scope && graph.node(n).is_some())
        || parse_pin_target(target).is_some_and(|(d, g, n, p)| {
            d == owner && g == scope && graph.node(n).is_some_and(|n| n.pins.contains(&p))
        })
}

/// The returned Attachment is the real, disposable final candidate. The owning
/// UI quotes and validates both the definition and any affected Slot/resources.
pub fn prepare_indexed<L: Clone + PartialEq + Serialize>(
    attachment: &AttachmentWorking<L>,
    revision: u64,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
    host: &impl BehaviorHost<Resource, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    pricing: &impl super::HostPricing,
) -> Result<Option<(Value, SlotEffect<L>, AttachmentWorking<L>)>> {
    run(
        attachment,
        revision,
        request,
        context,
        host,
        descriptors,
        None,
        None,
        pricing,
    )
}

/// Original-cause verification can encounter retired members after Undo. Only
/// the exact authenticated child record may restore its identity. No fresh
/// constructor receives this allowance. Reconstruct aliases and compare the
/// whole ordered receipt (including all Slot values and omitted no-op steps).
pub fn verifies_replayed_intent<L: Clone + PartialEq + Serialize>(
    attachment: &AttachmentWorking<L>,
    revision: u64,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
    host: &impl BehaviorHost<Resource, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    expected: &Value,
    slot: Option<&SlotEffect<L>>,
    pricing: &impl super::HostPricing,
) -> Result<Option<AttachmentWorking<L>>> {
    if request.operation.as_str() != OPERATION {
        return Ok(None);
    }
    let d = attachment
        .working_definition()
        .ok_or_else(|| fail("missing sequence verification source"))?;
    let bytes = crate::BlueprintDefinitionWitnessShape::from_value(expected)?.compact_bytes;
    let window = super::verification_window(d, expected, false, bytes, request)?
        .with_host_pricing(attachment, pricing)?;
    verifies_replayed_intent_in_window(
        attachment,
        revision,
        request,
        context,
        host,
        descriptors,
        expected,
        slot,
        window,
        pricing,
    )
}

pub fn verifies_replayed_intent_in_window<L: Clone + PartialEq + Serialize>(
    attachment: &AttachmentWorking<L>,
    revision: u64,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
    host: &impl BehaviorHost<Resource, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    expected: &Value,
    slot: Option<&SlotEffect<L>>,
    window: super::VerificationWindow<'_>,
    pricing: &impl super::HostPricing,
) -> Result<Option<AttachmentWorking<L>>> {
    let d = attachment
        .working_definition()
        .ok_or_else(|| fail("missing verified graph owner"))?;
    let funds = window.consume(d, expected, request)?;
    let (actual, slots, candidate) = run(
        attachment,
        revision,
        request,
        context,
        host,
        descriptors,
        Some((expected, slot)),
        Some(funds),
        pricing,
    )?
    .ok_or_else(|| fail("missing original graph sequence"))?;
    if !exact(&actual, expected)?
        || match slot {
            Some(s) => !exact(&slots, s)?,
            None => !slots.records().is_empty(),
        }
    {
        return Err(fail(
            "sequence differs from the original owner action and complete Slot",
        ));
    }
    Ok(Some(candidate))
}
fn exact<T: Serialize>(a: &T, b: &T) -> Result<bool> {
    Ok(
        serde_json::to_vec(a).map_err(|_| fail("invalid original sequence encoding"))?
            == serde_json::to_vec(b).map_err(|_| fail("invalid expected sequence encoding"))?,
    )
}

fn run<L: Clone + PartialEq + Serialize>(
    attachment: &AttachmentWorking<L>,
    revision: u64,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
    host: &impl BehaviorHost<Resource, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    expected: Option<(&Value, Option<&SlotEffect<L>>)>,
    verify_funds: Option<(
        super::sequence_budget::StepFunds,
        cell_project::ProjectDomainTypedActionUpperBound,
    )>,
    pricing: &impl super::HostPricing,
) -> Result<Option<(Value, SlotEffect<L>, AttachmentWorking<L>)>> {
    if request.operation.as_str() != OPERATION {
        return Ok(None);
    }
    let before = attachment
        .working_definition()
        .ok_or_else(|| fail("graph sequence requires an inline Definition"))?;
    let mut indexed = IndexedSteps::new(before, revision, request, context)?;
    let scope = indexed.scope;
    let request_bytes = indexed.request_bytes;
    let mut library_scan = super::sequence_budget::library_scan_budget(request_bytes)?;
    let rows = action_rows(request)?;
    let (mut funds, mut witness_funds, mut host_funds) = match verify_funds {
        Some((cap, host)) => (cap, Default::default(), host),
        None => {
            let (kernel, witness) = super::sequence_budget::forecast(before, request)?;
            let host = super::host_steps_upper(
                attachment,
                request,
                pricing.local_shape(),
                |r| pricing.local_key(r),
                |k, n| pricing.callback_upper(k, n),
            )?;
            (
                super::sequence_budget::StepFunds::new(kernel, false),
                witness,
                host,
            )
        }
    };
    let mut candidate = attachment.clone();
    let mut slots = Vec::new();
    let verifying = expected.map(|(v, _)| sequence(v)).transpose()?;
    for (ordinal, row) in rows.iter().enumerate() {
        let current = candidate
            .working_definition()
            .ok_or_else(|| fail("missing current graph owner"))?;
        let (step, alias) = indexed.resolve(current, row)?;
        let op = step.operation.as_str();
        let expected_step = verifying.as_ref().and_then(|seq| {
            let i = indexed.steps.len();
            (seq.ordinals.get(i).and_then(Value::as_u64) == Some(ordinal as u64))
                .then(|| seq.steps.get(i))
                .flatten()
        });
        super::sequence_budget::debit_library_scan(
            &mut library_scan,
            current,
            &step,
            None,
            expected_step.is_some_and(|r| r.get("definition_declarations").is_some()),
        )?;
        let (cost, retained) = if let Some(record) =
            expected_step.filter(|d| d.get("definition_declarations").is_none())
        {
            let bytes = crate::BlueprintDefinitionWitnessShape::from_value(record)?.compact_bytes;
            let t = current
                .transition_upper(record, false, bytes)?
                .ok_or_else(|| fail("missing sequence replay cost"))?;
            let cause = current
                .record_replay_cause_upper(record, &step, false, bytes)?
                .ok_or_else(|| fail("missing original action cost"))?;
            (
                super::sequence_budget::plus(t.peak, cause)?,
                if funds.uses_sequential_resident() && record.get("node_insert").is_some() {
                    let GraphTarget::Definition { graph, .. } = scope;
                    Some(current.sequence_insert_retained_upper(graph, record, 0, 0, false)?)
                } else {
                    t.retained_resident_bytes
                },
            )
        } else {
            let bytes = crate::BlueprintDefinitionWitnessShape::from_value(&step)?.compact_bytes;
            (
                super::sequence_budget::actual_step_upper(current, &step, bytes)?,
                None,
            )
        };
        funds.debit(cost, retained).map_err(|mut e| {
            e.message = format!("graph step {ordinal} {op}: {}", e.message);
            e
        })?;
        let host_cost = super::host_price::actual_host_step(&candidate, &step, pricing)?;
        super::sequence_budget::debit(&mut host_funds, host_cost).map_err(|mut e| {
            e.message = format!("graph Host/Slot step {ordinal} {op}: {}", e.message);
            e
        })?;
        cell_project::validate_domain_request(behavior_operation_schema_ref(), &step)?;
        crate::function_library::validate_request_source(&step, descriptors)?;
        let compound = if let Some(record) =
            expected_step.filter(|r| r.get("definition_declarations").is_some())
        {
            // Graph Host/Local constructors contribute exactly one Target
            // birth or none, in original action order. Compare that one row
            // to the real producer (which checks its authenticated identity),
            // rather than rescanning all Slot rows on every compound step.
            let slot_subset = if super::host_price::births_slot(op, &step.arguments) {
                let row = expected
                    .and_then(|(_, s)| s)
                    .and_then(|s| s.records().get(slots.len()))
                    .filter(|row| {
                        matches!(
                            row,
                            crate::attachment_working::SlotEdit::Target {
                                before: None,
                                after: Some(_),
                                ..
                            }
                        )
                    })
                    .ok_or_else(|| fail("original Slot birth missing or out of order"))?;
                Some(candidate.slot_effect(vec![row.clone()]))
            } else {
                None
            };
            let Some((next, slot, primary)) = current.replay_compound_records(
                &candidate,
                revision,
                &step,
                context,
                host,
                record,
                slot_subset.as_ref(),
            )?
            else {
                return Err(fail("sequence step lacks original compound action"));
            };
            Some((record.clone(), slot, next, primary))
        } else {
            None
        };
        let (next, delta, born) = if let Some((delta, change, definition, primary)) = compound {
            let next = candidate
                .with_definition(definition)?
                .apply_slot_effect(&change, false)?;
            slots.extend_from_slice(change.records());
            (next, Some(delta), primary)
        } else if let Some(record) =
            expected_step.filter(|r| r.get("definition_declarations").is_none())
        {
            if !current.verifies_replayed_record_intent(revision, &step, context, record)? {
                return Err(fail("missing exact original sequence step intent"));
            }
            let definition = current.transition(record, false)?;
            let primary = created_node(record);
            (
                candidate.with_definition(definition)?,
                Some(record.clone()),
                primary,
            )
        } else if let Some((delta, definition, primary)) =
            current.prepare_builtin_call_install(revision, &step, context)?
        {
            (
                candidate.with_definition(definition)?,
                Some(delta),
                Some(primary),
            )
        } else if let Some((delta, change, definition, primary)) =
            current.prepare_node_host_records(&candidate, revision, &step, context, host)?
        {
            let next = candidate
                .with_definition(definition)?
                .apply_slot_effect(&change, false)?;
            slots.extend_from_slice(change.records());
            (next, Some(delta), Some(primary))
        } else {
            let prepared=current.prepare_with_candidate(revision,&step,Some(context))?.ok_or_else(||fail("sub-action requires a different authorized source or has no indexed producer"))?;
            let (result, definition) = prepared.into_parts();
            let noop = result.diff.changes.is_empty() && result.reverse_diff.changes.is_empty();
            let born = if alias.is_some() {
                created_node(&result.delta)
            } else {
                None
            };
            (
                candidate.with_definition(definition)?,
                (!noop).then_some(result.delta),
                born,
            )
        };
        indexed.push(ordinal, alias, born, next.working_definition(), delta)?;
        candidate = next;
    }
    let delta = indexed.finish();
    let next = candidate
        .working_definition()
        .ok_or_else(|| fail("missing final Definition"))?;
    if expected.is_none() {
        let witness = before.paired_unique_record_upper(next, &delta)?;
        super::sequence_budget::debit(&mut witness_funds, witness).map_err(|mut e| {
            e.message = format!("complete graph record witness: {}", e.message);
            e
        })?;
    }
    Ok(Some((delta, attachment.slot_effect(slots), candidate)))
}

/// One owner and alias namespace for a confirmed command, shared by the
/// attachment reducer and graph-only paged hosts. Always resolve against the
/// actual preceding successor so a signature change cannot leave stale pins.
struct IndexedSteps<'a> {
    request: &'a SemanticActionRequest,
    request_bytes: u64,
    scope: GraphTarget,
    owner: CellId,
    aliases: BTreeMap<String, NodeId>,
    steps: Vec<Value>,
    ordinals: Vec<usize>,
}
impl<'a> IndexedSteps<'a> {
    fn new(
        before: &BlueprintWorkingDefinition,
        revision: u64,
        request: &'a SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
    ) -> Result<Self> {
        let (owner, scope) = parse_graph_target(&request.target)
            .ok_or_else(|| fail("graph actions require one complete graph target"))?;
        if owner != before.asset().into_raw()
            || context.asset() != before.asset()
            || author_identity::current_context().as_ref() != Some(context)
            || request.dry_run
            || request.expected_revision != Some(revision)
        {
            return Err(fail(
                "graph actions source owner or original request context differs",
            ));
        }
        let graph = before
            .graph(scope)
            .ok_or_else(|| fail("graph actions target missing"))?;
        let request_bytes = super::validate_request_extent(request)?;
        let aliases = initial_aliases(request, owner, scope, &graph)?;
        let len = action_rows(request)?.len();
        Ok(Self {
            request,
            request_bytes,
            scope,
            owner,
            aliases,
            steps: Vec::with_capacity(len),
            ordinals: Vec::with_capacity(len),
        })
    }
    fn resolve<'r>(
        &self,
        current: &BlueprintWorkingDefinition,
        row: &'r SemanticValue,
    ) -> Result<(SemanticActionRequest, Option<&'r str>)> {
        let request = self.request;
        let owner = self.owner;
        let scope = self.scope;
        let aliases = &self.aliases;
        let fields = object(row)?;
        if fields.keys().any(|k| {
            !matches!(
                k.as_str(),
                "behavior.operation" | "behavior.arguments" | "behavior.target" | "behavior.alias"
            )
        }) {
            return Err(fail(
                "unknown graph action field; author records are not constructors",
            ));
        }
        let op = text(fields, "behavior.operation")?;
        if !allowed(op) {
            return Err(fail("operation is not a supported graph action"));
        }
        let alias = fields
            .get("behavior.alias")
            .map(|_| text(fields, "behavior.alias"))
            .transpose()?;
        if let Some(name) = alias {
            alias_name(name)?;
            if aliases.contains_key(name) || aliases.len() >= MAX_ALIASES {
                return Err(fail("duplicate or excessive graph alias"));
            }
        }
        let graph = current
            .graph(scope)
            .ok_or_else(|| fail("missing current graph"))?;
        let lookup = |id| {
            graph
                .node(id)
                .map(LiveNode::Author)
                .ok_or_else(|| fail("graph alias refers to a missing current node"))
        };
        let resolved = |value| resolve_from(value, owner, scope, aliases, &lookup, 0);
        let target = match fields.get("behavior.target") {
            None => request.target.clone(),
            Some(raw) => match resolved(raw)? {
                SemanticValue::Reference(reference) => *reference,
                _ => {
                    return Err(fail(
                        "graph action target must be a complete reference or alias",
                    ));
                }
            },
        };
        if !scoped_target(&graph, &target) {
            return Err(fail("graph action target crosses current graph"));
        }
        let Some(raw) = fields.get("behavior.arguments") else {
            return Err(fail("graph action arguments required"));
        };
        let SemanticValue::Object(arguments) = resolved(raw)? else {
            return Err(fail("graph arguments must be an object"));
        };
        let step = SemanticActionRequest {
            request_id: author_identity::confirmed_fresh("graph-step-request")?,
            target,
            operation: op
                .parse()
                .map_err(|_| fail("invalid graph action operation"))?,
            arguments,
            expected_revision: request.expected_revision,
            dry_run: false,
        };
        Ok((step, alias))
    }
    fn push(
        &mut self,
        ordinal: usize,
        alias: Option<&str>,
        born: Option<NodeId>,
        next: Option<&BlueprintWorkingDefinition>,
        delta: Option<Value>,
    ) -> Result<()> {
        if let Some(name) = alias {
            let id = born.ok_or_else(|| fail("graph alias requires a unique created node"))?;
            if next
                .and_then(|d| d.graph(self.scope))
                .is_none_or(|g| g.node(id).is_none())
            {
                return Err(fail(
                    "new graph alias does not resolve in the actual successor",
                ));
            }
            self.aliases.insert(name.to_owned(), id);
        }
        if let Some(delta) = delta {
            self.ordinals.push(ordinal);
            self.steps.push(delta)
        }
        Ok(())
    }
    fn finish(self) -> Value {
        let GraphTarget::Definition { definition, graph } = self.scope;
        let mut record = serde_json::Map::new();
        record.insert(
            "owner".into(),
            serde_json::json!(db::AssetId::from_raw(self.owner)),
        );
        record.insert("definition".into(), serde_json::json!(definition));
        record.insert("graph".into(), serde_json::json!(graph));
        record.insert("ordinals".into(), serde_json::json!(self.ordinals));
        record.insert("steps".into(), Value::Array(self.steps));
        let mut envelope = serde_json::Map::new();
        envelope.insert("definition_sequence".into(), Value::Object(record));
        Value::Object(envelope)
    }
}

/// Accept graph-only child records. A command that may change declarations,
/// Slot bindings or package dependencies must go to its owning host intact,
/// before any identity is allocated from the command scope.
pub(crate) fn prepare_graph_only(
    before: &BlueprintWorkingDefinition,
    revision: u64,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
    mut collect: impl FnMut(
        &Value,
        cell_semantics::SemanticDiff,
        cell_semantics::SemanticDiff,
    ) -> Result<()>,
) -> Result<Option<(Value, BlueprintWorkingDefinition)>> {
    if request.operation.as_str() != OPERATION {
        return Ok(None);
    }
    let mut indexed = IndexedSteps::new(before, revision, request, context)?;
    let rows = action_rows(request)?;
    for row in rows {
        let fields = object(row)?;
        if !matches!(
            text(fields, "behavior.operation")?,
            "blueprint.node_create"
                | "blueprint.node_move"
                | "blueprint.nodes_move"
                | "blueprint.property_set"
                | "blueprint.library_error_mode"
                | "blueprint.pin_connect"
                | "blueprint.pin_disconnect"
        ) {
            return Ok(None);
        }
    }
    let (mut kernels, mut witness) = super::sequence_budget::forecast(before, request)?;
    let mut current = before.clone();
    for (ordinal, row) in rows.iter().enumerate() {
        let (step, alias) = indexed.resolve(&current, row)?;
        cell_project::validate_domain_request(behavior_operation_schema_ref(), &step)?;
        let bytes = crate::BlueprintDefinitionWitnessShape::from_value(&step)?.compact_bytes;
        let cost = super::sequence_budget::actual_step_upper(&current, &step, bytes)?;
        super::sequence_budget::debit(&mut kernels, cost)?;
        let prepared = current
            .prepare_with_candidate(revision, &step, Some(context))?
            .ok_or_else(|| fail("missing indexed graph action producer"))?;
        let noop = prepared.is_verified_noop(&current);
        let (result, next) = prepared.into_parts();
        let born = created_node(&result.delta);
        if !noop {
            collect(&result.delta, result.diff, result.reverse_diff)?;
        }
        indexed.push(
            ordinal,
            alias,
            born,
            Some(&next),
            (!noop).then_some(result.delta),
        )?;
        current = next;
    }
    let delta = indexed.finish();
    super::sequence_budget::debit(
        &mut witness,
        before.paired_unique_record_upper(&current, &delta)?,
    )?;
    Ok(Some((delta, current)))
}

fn created_node(record: &Value) -> Option<NodeId> {
    record
        .get("node_insert")?
        .get("node")?
        .get("id")?
        .as_str()?
        .parse()
        .ok()
}
pub(super) struct Sequence<'a> {
    pub(super) ordinals: &'a [Value],
    pub(super) owner: db::AssetId,
    pub(super) definition: DefinitionId,
    pub(super) graph: GraphId,
    pub(super) steps: &'a [Value],
}
fn read<T: serde::de::DeserializeOwned>(o: &serde_json::Map<String, Value>, k: &str) -> Result<T> {
    T::deserialize(
        o.get(k)
            .ok_or_else(|| fail("missing Definition sequence field"))?,
    )
    .map_err(|_| fail("invalid Definition sequence identity"))
}
pub(super) fn sequence(value: &Value) -> Result<Sequence<'_>> {
    let envelope = value
        .as_object()
        .filter(|o| o.len() == 1)
        .ok_or_else(|| fail("invalid Definition sequence envelope"))?;
    let o = envelope
        .get("definition_sequence")
        .and_then(Value::as_object)
        .filter(|o| o.len() == 5)
        .ok_or_else(|| fail("invalid Definition sequence fields"))?;
    let steps = o
        .get("steps")
        .and_then(Value::as_array)
        .filter(|steps| steps.len() <= MAX_ACTIONS)
        .ok_or_else(|| fail("Definition sequence exceeds action limit"))?;
    let ordinals = o
        .get("ordinals")
        .and_then(Value::as_array)
        .filter(|v| v.len() == steps.len())
        .ok_or_else(|| fail("invalid sequence ordinal count"))?;
    let mut previous = None;
    for i in ordinals {
        let n = i
            .as_u64()
            .filter(|n| *n < MAX_ACTIONS as u64)
            .ok_or_else(|| fail("invalid sequence ordinal"))?;
        if previous.is_some_and(|p| n <= p) {
            return Err(fail("sequence ordinals must increase"));
        }
        previous = Some(n);
    }
    Ok(Sequence {
        ordinals,
        owner: read(o, "owner")?,
        definition: read(o, "definition")?,
        graph: read(o, "graph")?,
        steps,
    })
}

fn allowed_record(step: &Value) -> bool {
    step.get("definition_sequence").is_none()
        && [
            "node_insert",
            "pin_shape",
            "wire_patch",
            "edit",
            "moves",
            "definition_declarations",
        ]
        .iter()
        .any(|field| step.get(*field).is_some())
}
pub fn validate_sequence(asset: db::AssetId, value: &Value) -> Result<()> {
    let seq = sequence(value)?;
    if asset != seq.owner || seq.steps.is_empty() {
        return Err(fail("invalid owner or empty persisted Definition sequence"));
    }
    for step in seq.steps {
        if !allowed_record(step) {
            return Err(fail("unexpected or nested graph action record"));
        }
        crate::validate_definition_record_delta(asset, step)?;
    }
    Ok(())
}

pub fn transition_sequence(
    source: &BlueprintWorkingDefinition,
    value: &Value,
    reverse: bool,
) -> Result<BlueprintWorkingDefinition> {
    let seq = sequence(value)?;
    let graph = GraphTarget::Definition {
        definition: seq.definition,
        graph: seq.graph,
    };
    if seq.owner != source.asset() || seq.definition != source.id() || source.graph(graph).is_none()
    {
        return Err(fail("Definition sequence source differs"));
    }
    let wire = crate::BlueprintDefinitionWitnessShape::from_value(value)?.compact_bytes;
    let mut funds = super::receipt_budget::replay_funds(source, value, reverse, wire)?;
    let mut root = source.clone();
    for n in 0..seq.steps.len() {
        let step = &seq.steps[if reverse { seq.steps.len() - 1 - n } else { n }];
        if !allowed_record(step) {
            return Err(fail("unexpected or nested graph action record"));
        }
        let bytes = crate::BlueprintDefinitionWitnessShape::from_value(step)?.compact_bytes;
        let cost = root
            .transition_upper(step, reverse, bytes)?
            .ok_or_else(|| fail("missing intermediate sequence transition upper"))?;
        let retained = if funds.uses_sequential_resident() && step.get("node_insert").is_some() {
            Some(root.sequence_insert_retained_upper(seq.graph, step, 0, 0, reverse)?)
        } else {
            cost.retained_resident_bytes
        };
        funds.debit(cost.peak, retained).map_err(|mut e| {
            e.message = format!("graph record replay {n} reverse={reverse}: {}", e.message);
            e
        })?;
        for key in root.changed_record_keys(step)? {
            use crate::BlueprintDefinitionRecordKey as K;
            match key {
                K::Node(g, _)
                | K::Presentation(g, _)
                | K::Wire(g, ..)
                | K::Route(g, _)
                | K::Group(g, _)
                | K::GroupPins(g, _)
                | K::Comment(g, _)
                    if g == seq.graph => {}
                K::Binding(_) | K::LibraryImport(_)
                    if step.get("definition_declarations").is_some() => {}
                _ => {
                    return Err(fail(
                        "Definition sequence touches records outside the admitted graph",
                    ));
                }
            }
        }
        root = root.transition(step, reverse)?;
    }
    Ok(root)
}
