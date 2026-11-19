//! A directional quote for replaying the *original* intent. On Undo this is
//! prepared while the actual post-state is still available, before restoration.
//! A window is stack-local numeric capacity, not an authorization or a root.
use super::sequence_budget::{
    StepFunds, StepQuote, add, max, mul, overflow, plus, scaled, temporary,
};
use super::*;
use crate::{BlueprintDefinitionRecordKey as Key, BlueprintDefinitionWitnessShape as Shape};
use cell_project::ProjectDomainTypedActionUpperBound as Upper;
use serde_json::Value;

type Result<T> = std::result::Result<T, ProjectCommandError>;

pub struct VerificationWindow<'a> {
    source: &'a BlueprintWorkingDefinition,
    expected: &'a Value,
    request: &'a SemanticActionRequest,
    owner: db::AssetId,
    definition: DefinitionId,
    graph: GraphId,
    funds: StepFunds,
    sequential: bool,
    host_funds: Upper,
    upper: Upper,
}
impl VerificationWindow<'_> {
    pub fn upper(&self) -> Upper {
        self.upper
    }
    pub fn uses_sequential_resident(&self) -> bool {
        self.sequential
    }
    pub fn with_host_pricing<L: Clone + PartialEq + serde::Serialize>(
        mut self,
        a: &crate::attachment_working::AttachmentWorking<L>,
        p: &impl super::HostPricing,
    ) -> Result<Self> {
        if a.working_definition()
            .is_none_or(|d| !std::ptr::eq(d, self.source))
            || a.asset() != self.owner
            || a.definition_id() != self.definition
        {
            return Err(fail("foreign host pricing source"));
        }
        self.host_funds = super::host_steps_upper(
            a,
            self.request,
            p.local_shape(),
            |r| p.local_key(r),
            |k, n| p.callback_upper(k, n),
        )?;
        Ok(self)
    }
    pub(super) fn consume(
        self,
        d: &BlueprintWorkingDefinition,
        expected: &Value,
        request: &SemanticActionRequest,
    ) -> Result<(StepFunds, Upper)> {
        if !std::ptr::eq(self.expected, expected)
            || !std::ptr::eq(self.request, request)
            || d.asset() != self.owner
            || d.id() != self.definition
            || d.graph(GraphTarget::Definition {
                definition: self.definition,
                graph: self.graph,
            })
            .is_none()
        {
            return Err(fail(
                "sequence verification window belongs to a different source or intent",
            ));
        }
        Ok((self.funds, self.host_funds))
    }
}

fn record_target(record: &Value, fallback: &SemanticRef) -> Result<SemanticRef> {
    if let Some(t) = record.get("target").or_else(|| record.get("graph")) {
        // All valid graph and node references consist of fixed kind, asset,
        // definition and member IDs. Bound hostile raw strings/unknown fields
        // before constructing the typed locator for a numeric lookup.
        if Shape::from_value(t)?.compact_bytes > 1024 {
            return Err(fail("stored graph locator is oversized"));
        }
        serde::Deserialize::deserialize(t).map_err(|_| fail("invalid stored graph step target"))
    } else {
        Ok(fallback.clone())
    }
}

use super::record_profiles::Profiles;
use super::sequence_budget::NodeBound;
fn insert_alias(
    aliases: &mut BTreeMap<String, Vec<NodeId>>,
    row: &BTreeMap<SemanticName, SemanticValue>,
    rec: &Value,
    g: GraphId,
    d: &BlueprintWorkingDefinition,
) -> Result<()> {
    let Some(name) = row.get("behavior.alias") else {
        return Ok(());
    };
    let SemanticValue::Text(name) = name else {
        return Err(fail("invalid graph alias"));
    };
    let mut possible = Vec::new();
    d.visit_changed_record_keys_for_quote(rec, |k| {
        if let Key::Node(actual, n) = k
            && actual == g
            && !possible.contains(&n)
        {
            if possible.len() >= 2 {
                return Err(fail("graph constructor has too many node births"));
            }
            possible.push(n)
        }
        Ok(())
    })?;
    if possible.is_empty() || aliases.insert(name.clone(), possible).is_some() {
        return Err(fail("invalid graph sequence creation alias"));
    }
    Ok(())
}

fn noop_scope(
    d: &BlueprintWorkingDefinition,
    g: GraphId,
    head: &mut Profiles,
    aliases: &BTreeMap<String, Vec<NodeId>>,
    fields: &BTreeMap<SemanticName, SemanticValue>,
    growth: usize,
    lib: &crate::SequenceLibraryGrowth,
) -> Result<Upper> {
    fn visit(
        v: &SemanticValue,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        head: &mut Profiles,
        aliases: &BTreeMap<String, Vec<NodeId>>,
        total: &mut NodeBound,
    ) -> Result<()> {
        if let Some(alias) = super::sequence_budget::symbol(v) {
            for n in aliases
                .get(alias)
                .ok_or_else(|| fail("absent original graph alias"))?
            {
                *total = total.combined(head.node(d, g, *n)?)?
            }
        } else {
            match v {
                SemanticValue::List(l) => {
                    for v in l {
                        visit(v, d, g, head, aliases, total)?
                    }
                }
                SemanticValue::Object(o) => {
                    for v in o.values() {
                        visit(v, d, g, head, aliases, total)?
                    }
                }
                SemanticValue::Reference(r) => {
                    if let Some(n) = parse_node_target(r)
                        .map(|(_, _, n)| n)
                        .or_else(|| parse_pin_target(r).map(|(_, _, n, _)| n))
                    {
                        *total = total.combined(head.node(d, g, n)?)?
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    let mut nodes = NodeBound::default();
    for v in fields.values() {
        visit(v, d, g, head, aliases, &mut nodes)?
    }
    let mut input = Shape::from_value(fields)?;
    let count = super::sequence_budget::raw_arguments(fields)?
        .values()
        .try_fold(0u64, |n, v| {
            add(n, super::sequence_budget::alias_references(v)?)
        })?;
    input.compact_bytes = add(input.compact_bytes, add(1024, mul(count, 384)?)?)?;
    let op = text(fields, "behavior.operation")?;
    let mut bill = scaled(
        d.witness_and_refresh_upper(
            input
                .checked_add(nodes.row.scaled(2)?)?
                .checked_add(nodes.incident)?,
        )?,
        2,
    )?;
    bill = plus(bill, temporary(mul(nodes.family, 8)?))?;
    if matches!(op, "blueprint.node_move" | "blueprint.nodes_move") {
        let count = if op == "blueprint.node_move" {
            1
        } else {
            let Some(SemanticValue::List(nodes)) =
                super::sequence_budget::raw_arguments(fields)?.get("blueprint.nodes")
            else {
                return Err(fail("missing move node selection"));
            };
            nodes.len()
        };
        bill = plus(
            bill,
            nodes.move_kernel(d, g, growth, count, input, true)?.peak,
        )?;
    }
    if op.starts_with("blueprint.pin_") {
        bill = plus(
            bill,
            nodes.wire_kernel(d, g, growth, input, lib, true)?.peak,
        )?
    }
    let field = super::sequence_budget::raw_arguments(fields)?
        .get("blueprint.property_name")
        .and_then(|v| {
            if let SemanticValue::Text(s) = v {
                Some(s.as_str())
            } else {
                None
            }
        });
    if op == "blueprint.library_error_mode"
        || (op == "blueprint.property_set"
            && !matches!(field, Some("blueprint.title" | "blueprint.enabled")))
    {
        let mut pair = nodes.combined(nodes)?;
        if field.is_some_and(crate::author_signature::signature_preserving_property) {
            pair.incident = Shape::default();
        }
        bill = plus(
            bill,
            pair.pin_kernel(d, g, growth, input, field, lib, true)?.peak,
        )?;
    }
    Ok(bill)
}
pub fn verification_window<'a>(
    d: &'a BlueprintWorkingDefinition,
    delta: &'a Value,
    reverse: bool,
    wire: u64,
    r: &'a SemanticActionRequest,
) -> Result<VerificationWindow<'a>> {
    let request_bytes = super::validate_request_extent(r)?;
    let seq = super::sequence::sequence(delta)?;
    let (owner, scope) =
        parse_graph_target(&r.target).ok_or_else(|| fail("missing original graph"))?;
    let GraphTarget::Definition { definition, graph } = scope;
    if seq.owner != d.asset()
        || seq.definition != definition
        || seq.graph != graph
        || d.id() != definition
        || owner != d.asset().into_raw()
        || d.graph(scope).is_none()
    {
        return Err(fail("original sequence source/graph differs"));
    }
    let actions = super::sequence::action_rows(r)?;
    let order = seq.ordinals;
    if order
        .last()
        .and_then(Value::as_u64)
        .is_some_and(|i| i >= actions.len() as u64)
    {
        return Err(fail("graph ordinal exceeds original action list"));
    }
    let mut source = Profiles::default();
    if reverse {
        for step in seq.steps.iter().rev() {
            source.advance(d, graph, step, true)?;
        }
    }
    let mut restored_publications = reverse
        .then(|| d.sequence_library_restore_forward(seq.steps))
        .transpose()?;
    let mut publications = crate::SequenceLibraryGrowth::default();
    let mut aliases = BTreeMap::<String, Vec<NodeId>>::new();
    if let Some(SemanticValue::List(rows)) = r.arguments.get("behavior.aliases") {
        for v in rows {
            let f = object(v)?;
            let Some(SemanticValue::Reference(reference)) = f.get("behavior.reference") else {
                return Err(fail("invalid initial original graph alias"));
            };
            let (o, target, n) =
                parse_node_target(reference).ok_or_else(|| fail("invalid initial node source"))?;
            if o != owner || target != scope {
                return Err(fail("initial alias crosses owner"));
            }
            if aliases
                .insert(text(f, "behavior.alias")?.to_string(), vec![n])
                .is_some()
            {
                return Err(fail("duplicate original graph alias"));
            }
        }
    }
    let sequential = order.len() == actions.len()
        && seq.steps.iter().all(super::receipt_budget::sequential_step);
    let mut funds = StepQuote::new(sequential);
    let mut library_scan = super::sequence_budget::library_scan_budget(request_bytes)?;
    let mut next = 0;
    let mut growth = 0usize;
    let mut closed_growth = super::receipt_budget::SequencePathGrowth::default();
    for (i, action) in actions.iter().enumerate() {
        let f = object(action)?;
        let op = text(f, "behavior.operation")?;
        let step_extent = super::sequence_budget::resolved_input_upper(action)?.compact_bytes;
        let current_lib = restored_publications
            .as_ref()
            .map_or(&publications, |w| w.growth());
        if order.get(next).and_then(Value::as_u64) != Some(i as u64) {
            if f.contains_key("behavior.alias")
                || matches!(
                    op,
                    "blueprint.node_create"
                        | "blueprint.library_call_create"
                        | "behavior.host_node_create"
                        | "behavior.local_reference_create"
                )
            {
                return Err(fail(
                    "a graph creation cannot disappear from its original receipt",
                ));
            }
            funds.push(
                noop_scope(d, graph, &mut source, &aliases, f, growth, current_lib)?,
                None,
            )?;
            continue;
        }
        let rec = &seq.steps[next];
        next += 1;
        let actual = Shape::from_value(rec)?;
        let bytes = actual.compact_bytes;
        let target = record_target(rec, &r.target)?;
        let request = SemanticActionRequest {
            request_id: r.request_id,
            target,
            operation: op
                .parse()
                .map_err(|_| fail("invalid original graph operation"))?,
            arguments: super::sequence_budget::raw_arguments(f)?.clone(),
            expected_revision: r.expected_revision,
            dry_run: false,
        };
        super::sequence_budget::debit_library_scan(
            &mut library_scan,
            d,
            &request,
            Some(current_lib),
            rec.get("definition_declarations").is_some(),
        )?;
        let mut previous = Shape::default();
        d.visit_changed_record_keys_for_quote(rec, |k| {
            if let Key::Node(g, n) = k {
                previous = previous.checked_add(source.node(d, g, n)?.row)?
            } else if let Some(s) = d.record_shape(&k) {
                previous = previous.checked_add(s)?
            }
            Ok(())
        })?;
        let ordinary = source.ordinary(d, graph, rec, growth, current_lib)?;
        let mut family = d.witness_and_refresh_upper(actual.checked_add(previous.scaled(2)?)?)?;
        let paths = super::receipt_budget::RecordPaths::read(d, rec)?;
        family = plus(
            family,
            temporary(d.sequence_witness_growth_extra(growth, paths.refresh_rows()?)?),
        )?;
        family = plus(family, temporary(paths.upper(d, growth)?))?;
        let mut step_cost = plus(scaled(family, 2)?, ordinary.peak)?;
        if rec.get("definition_declarations").is_some() {
            let compound = if op == "blueprint.library_call_create" {
                // A stored import edit proves the original producer required
                // an install, even if the current post-state has a cached hit.
                d.builtin_call_prepare_upper(&request, step_extent)?
            } else {
                d.node_host_prepare_upper(&request, step_extent)?
            }
            .ok_or_else(|| fail("unpriced original graph constructor"))?;
            if op.starts_with("behavior.") {
                step_cost.work_units = add(step_cost.work_units, mul(growth as u64, 384)?)?;
            }
            step_cost = plus(step_cost, compound)?;
            step_cost = plus(
                step_cost,
                d.restored_declaration_cause_scope(rec, step_extent, reverse)?,
            )?;
            let epoch = if let Some(window) = restored_publications.as_mut() {
                window.advance_upper(rec, bytes)?
            } else {
                d.sequence_library_advance_upper(rec, false, bytes, &mut publications)?
            };
            if let Some(epoch) = epoch {
                step_cost = plus(step_cost, epoch)?;
            }
        } else {
            let cause = d
                .record_replay_cause_upper(rec, &request, reverse, step_extent)?
                .ok_or_else(|| fail("unpriced original graph action"))?;
            step_cost = plus(step_cost, cause)?;
            if (!reverse && next == 1)
                || rec.get("node_insert").is_some()
                || rec.get("edit").is_some()
            {
                let first = d
                    .transition_upper(rec, false, bytes)?
                    .ok_or_else(|| fail("missing original transition"))?;
                step_cost = max(step_cost, plus(first.peak, cause)?);
            }
        }
        let retained = if sequential {
            let refresh = d.intrinsic_record_refresh_upper(rec, bytes)?;
            let retained = closed_growth.retained(
                d,
                graph,
                &mut source,
                rec,
                false,
                refresh.retained_resident_bytes,
            )?;
            closed_growth.advance(rec)?;
            retained
        } else {
            None
        };
        funds.push(step_cost, retained)?;
        growth = growth.checked_add(paths.growth()?).ok_or_else(overflow)?;
        source.advance(d, graph, rec, false)?;
        insert_alias(&mut aliases, f, rec, graph, d)?;
    }
    let scratch = super::sequence_budget::original_verification_scratch(
        request_bytes,
        wire,
        seq.steps.len(),
    )?;
    let (funds, sequential) = funds.upper();
    let receipt = if sequential {
        super::receipt_budget::clone_receipt_upper(delta)?
    } else {
        0
    };
    let overhead = Upper {
        work_units: add(
            d.sequence_receipt_quote_work_upper(actions.len(), request_bytes, wire)?,
            mul(wire, 12)?,
        )?,
        staged_bytes: add(scratch, mul(wire, 8)?)?,
        resident_bytes: add(scratch, add(mul(wire, 4)?, receipt)?)?,
    };
    Ok(VerificationWindow {
        source: d,
        expected: delta,
        request: r,
        owner: d.asset(),
        definition,
        graph,
        funds: StepFunds::new(funds, sequential),
        sequential,
        host_funds: Upper::default(),
        upper: plus(funds, overhead)?,
    })
}
