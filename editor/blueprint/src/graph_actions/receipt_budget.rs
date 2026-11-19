//! Directional cost of applying normalized steps. This lane never reruns a
//! constructor or uses the original intent as authority for an inverse.
use super::sequence_budget::{
    StepFunds, StepQuote, add, max, mul, overflow, plus, scaled, temporary,
};
use super::*;
use crate::{BlueprintDefinitionRecordKey as Key, BlueprintDefinitionWitnessShape as Shape};
use cell_project::{
    ProjectDomainTransitionUpperBound as Transition, ProjectDomainTypedActionUpperBound as Upper,
};
use serde_json::Value;
type Result<T> = std::result::Result<T, ProjectCommandError>;

/// Real changed rows and both directional pin images. One enclosing JSON
/// value has Shape::from_value(...).records == 1, regardless of its arity.
#[derive(Default)]
pub(super) struct RecordPaths {
    slots: usize,
    ports: usize,
    nodes: usize,
    wires: usize,
}
impl RecordPaths {
    pub(super) fn read(d: &BlueprintWorkingDefinition, record: &Value) -> Result<Self> {
        let mut p = Self::default();
        d.visit_changed_record_keys_for_quote(record, |k| {
            let n = match k {
                Key::Node(..) | Key::Presentation(..) => &mut p.nodes,
                Key::Wire(..) | Key::Route(..) => &mut p.wires,
                _ => &mut p.slots,
            };
            *n = n.checked_add(1).ok_or_else(overflow)?;
            Ok(())
        })?;
        let mut image = |value: Option<&Value>| -> Result<()> {
            let n = value
                .and_then(|v| v.get("pins"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            p.ports = p.ports.checked_add(n).ok_or_else(overflow)?;
            Ok(())
        };
        image(record.get("node_insert").and_then(|v| v.get("node")))?;
        for side in ["before", "after"] {
            image(
                record
                    .get("pin_shape")
                    .and_then(|v| v.get(side))
                    .and_then(|v| v.get("node")),
            )?;
            image(record.get("edit").and_then(|v| v.get(side)))?;
            if let Some(edits) = record
                .get("definition_declarations")
                .and_then(|v| v.get("edits"))
                .and_then(Value::as_array)
            {
                for e in edits {
                    image(
                        e.get(side)
                            .and_then(|v| v.get("node"))
                            .and_then(|v| v.get("node")),
                    )?;
                }
            }
        }
        Ok(p)
    }
    pub(super) fn growth(&self) -> Result<usize> {
        [self.slots, self.ports, self.nodes, self.wires]
            .into_iter()
            .try_fold(0usize, |n, k| {
                n.checked_add(k.checked_mul(2).ok_or_else(overflow)?)
                    .ok_or_else(overflow)
            })
    }
    pub(super) fn refresh_rows(&self) -> Result<usize> {
        // Normalized wire removals may count two anchor rows per edge;
        // a scalar witness reads both endpoints and a preparation envelope.
        [self.nodes, self.slots, self.wires]
            .into_iter()
            .try_fold(2usize, |n, k| {
                n.checked_add(k.checked_mul(4).ok_or_else(overflow)?)
                    .ok_or_else(overflow)
            })
    }
    pub(super) fn callable_scan_growth(&self, members: usize) -> Result<u64> {
        // The ordinary declaration quote counts a graph walk per affected
        // callable-graph node, then doubles that scan's work in Scope::charge.
        mul(mul(self.nodes as u64, members as u64)?, 512)
    }
    fn paths(&self, d: &BlueprintWorkingDefinition, growth: usize) -> Result<(u64, u64)> {
        d.sequence_member_paths_after_growth(growth, self.slots, self.ports, self.nodes, self.wires)
    }
    pub(super) fn upper(&self, d: &BlueprintWorkingDefinition, growth: usize) -> Result<u64> {
        Ok(self.paths(d, growth)?.0)
    }
}

/// These two normalized record families have only per-node COW state. No
/// compound/host candidate or omitted step is eligible for sequential proof.
pub(super) fn sequential_step(step: &Value) -> bool {
    let Some(fields) = step.as_object().filter(|fields| fields.len() == 4) else {
        return false;
    };
    if !fields.contains_key("schema_version") || !fields.contains_key("asset") {
        return false;
    }
    if fields.contains_key("graph") && fields.contains_key("node_insert") {
        return true;
    }
    fields.contains_key("target")
        && matches!(step["edit"]["field"].as_str(), Some("Title" | "Enabled"))
}

pub(super) fn clone_receipt_upper(delta: &Value) -> Result<u64> {
    // Verification accumulates the cloned Value steps and its two output
    // vectors until comparison. The counted map/Vec/string layout also
    // covers these envelopes, separate from callbacks and temporary roots.
    BlueprintWorkingDefinition::sequence_installed_payload_upper(Shape::from_value(delta)?)
}

#[derive(Default)]
pub(super) struct SequencePathGrowth {
    steps: usize,
    pins: usize,
}
impl SequencePathGrowth {
    pub(super) fn advance(&mut self, step: &Value) -> Result<()> {
        self.steps = self.steps.checked_add(1).ok_or_else(overflow)?;
        if let Some(pins) = step["node_insert"]["node"]["pins"].as_array() {
            self.pins = self.pins.checked_add(pins.len()).ok_or_else(overflow)?;
        }
        Ok(())
    }
    pub(super) fn retained(
        &self,
        d: &BlueprintWorkingDefinition,
        graph: GraphId,
        profiles: &mut super::record_profiles::Profiles,
        step: &Value,
        reverse: bool,
        cache: Option<u64>,
    ) -> Result<Option<u64>> {
        if step.get("node_insert").is_some() {
            return d
                .sequence_insert_retained_upper(graph, step, self.steps, self.pins, reverse)
                .map(Some);
        }
        let grown = self.steps.checked_mul(2).ok_or_else(overflow)?;
        let refreshed = d.sequence_witness_growth_extra(grown, 1)?;
        profiles
            .scalar_retained(d, graph, step, self.steps, reverse)?
            .zip(cache)
            .map(|(child, cache)| add(child, add(cache, refreshed)?))
            .transpose()
    }
}

pub(super) fn replay_funds(
    d: &BlueprintWorkingDefinition,
    delta: &Value,
    reverse: bool,
    wire: u64,
) -> Result<StepFunds> {
    let (upper, sequential) = replay_quote(d, delta, reverse, wire, true)?;
    Ok(StepFunds::new(upper.peak, sequential))
}

fn replay_quote(
    d: &BlueprintWorkingDefinition,
    delta: &Value,
    reverse: bool,
    wire: u64,
    reuse_resident: bool,
) -> Result<(Transition, bool)> {
    let seq = super::sequence::sequence(delta)?;
    let sequential = seq.steps.iter().all(sequential_step);
    let mut peak = StepQuote::new(sequential && reuse_resident);
    let mut retained = Some(0);
    let mut rows = super::record_profiles::Profiles::default();
    let mut members = 0usize;
    let mut closed_growth = SequencePathGrowth::default();
    let mut library_growth = crate::SequenceLibraryGrowth::default();
    for index in 0..seq.steps.len() {
        let step = &seq.steps[if reverse {
            seq.steps.len() - 1 - index
        } else {
            index
        }];
        let extent = Shape::from_value(step)?;
        let mut entering = Shape::default();
        d.visit_changed_record_keys_for_quote(step, |key| {
            if let Key::Node(g, id) = key {
                let src = rows.node(d, g, id)?;
                if d.record_shape(&key).unwrap_or_default() != src.row {
                    entering = entering.checked_add(src.row)?;
                }
            }
            Ok(())
        })?;
        let ordinary = rows.ordinary(d, seq.graph, step, members, &library_growth)?;
        let witness = d.record_witness_transition_upper(step, extent.compact_bytes)?;
        let refresh = d.intrinsic_record_refresh_upper(step, extent.compact_bytes)?;
        let mut local = plus(plus(scaled(witness, 2)?, refresh.peak)?, ordinary.peak)?;
        let mut exact = None;
        if let Some(epoch) = d.sequence_library_advance_upper(
            step,
            reverse,
            extent.compact_bytes,
            &mut library_growth,
        )? {
            local = max(local, epoch);
        } else if index == 0
            || step.get("definition_declarations").is_some()
            || step.get("node_insert").is_some()
            || step.get("edit").is_some()
        {
            // For the first step the physical root is exact. Compound,
            // insertion and scalar fees also expose their numeric initial-root
            // component without requiring a future Pin/Wire to be live.
            // Add changed intermediate values and height deltas below.
            let first = d
                .transition_upper(step, reverse, extent.compact_bytes)?
                .ok_or_else(|| fail("missing first graph transition quote"))?;
            local = max(local, first.peak);
            exact = first.retained_resident_bytes;
        }
        if entering.records > 0 {
            local = plus(local, d.witness_and_refresh_upper(entering.scaled(2)?)?)?;
        }
        let paths = RecordPaths::read(d, step)?;
        if step.get("definition_declarations").is_some() {
            local.work_units = add(local.work_units, paths.callable_scan_growth(members)?)?;
        }
        let refreshed = d.sequence_witness_growth_extra(members, paths.refresh_rows()?)?;
        local = plus(local, temporary(refreshed))?;
        if members > 0 {
            local = plus(
                local,
                temporary(paths.upper(d, members)?.saturating_sub(paths.upper(d, 0)?)),
            )?;
        }
        if let Some(known) = retained {
            let child = if sequential {
                closed_growth.retained(
                    d,
                    seq.graph,
                    &mut rows,
                    step,
                    reverse,
                    refresh.retained_resident_bytes,
                )?
            } else if index == 0 {
                exact
            } else if step.get("definition_declarations").is_some() {
                d.sequence_declaration_retained_upper(step, reverse, members)?
            } else {
                let measured = if step.get("node_insert").is_some() {
                    exact
                } else if step
                    .get("edit")
                    .is_some_and(|edit| matches!(edit["field"].as_str(), Some("Title" | "Enabled")))
                {
                    rows.scalar_retained(d, seq.graph, step, members, reverse)?
                } else if let Some(edit) = step
                    .get("edit")
                    .filter(|edit| edit["field"].as_str() == Some("Property"))
                {
                    let side = if reverse { "before" } else { "after" };
                    let shape = entering.checked_add(Shape::from_value(&edit[side])?)?;
                    let image =
                        BlueprintWorkingDefinition::sequence_installed_payload_upper(shape)?;
                    exact.map(|bytes| add(bytes, image)).transpose()?
                } else {
                    ordinary.retained_resident_bytes
                };
                measured
                    .map(|bytes| -> Result<u64> {
                        // Earlier steps can expand COW paths and their numeric
                        // source tables. Count those paths plus the next escaping
                        // row's own retained quote. A child uses one witness cache.
                        add(
                            add(bytes, paths.paths(d, members)?.1)?,
                            add(
                                d.sequence_retained_step_extra(step, members)?,
                                add(refresh.retained_resident_bytes.unwrap_or(0), refreshed)?,
                            )?,
                        )
                    })
                    .transpose()?
            };
            retained = child.map(|bytes| add(known, bytes)).transpose()?;
            peak.push(local, child)?;
        } else {
            peak.push(local, None)?;
        }
        members = members.checked_add(paths.growth()?).ok_or_else(overflow)?;
        if sequential {
            closed_growth.advance(step)?;
        }
        rows.advance(d, seq.graph, step, reverse)?;
    }
    let (funds, sequential) = peak.upper();
    Ok((
        Transition {
            peak: plus(funds, temporary(wire))?,
            retained_resident_bytes: retained,
        },
        sequential,
    ))
}
pub fn transition_sequence_upper(
    d: &BlueprintWorkingDefinition,
    delta: &Value,
    reverse: bool,
    wire: u64,
) -> Result<Transition> {
    transition_sequence_quote(d, delta, reverse, wire, true)
}

pub(super) fn transition_sequence_quote(
    d: &BlueprintWorkingDefinition,
    delta: &Value,
    reverse: bool,
    wire: u64,
    reuse_resident: bool,
) -> Result<Transition> {
    let (replay, _) = replay_quote(d, delta, reverse, wire, reuse_resident)?;
    let steps = super::sequence::sequence(delta)?.steps.len();
    let quote_scratch = super::sequence_budget::receipt_map_scratch(wire)?;
    let overhead = Upper {
        work_units: d.sequence_receipt_quote_work_upper(steps, 0, wire)?,
        staged_bytes: add(quote_scratch, mul(wire, 2)?)?,
        resident_bytes: add(quote_scratch, mul(wire, 2)?)?,
    };
    let mut peak = plus(replay.peak, overhead)?;
    peak.resident_bytes = peak
        .resident_bytes
        .max(replay.retained_resident_bytes.unwrap_or(0));
    Ok(Transition {
        // Replay does not resolve or clone the original SemanticActionRequest.
        // Only the borrowed step/ordinal headers, scalar shape visitors and
        // changed-key checks run here. The owner separately prices original
        // request reconstruction/verification where it actually occurs.
        peak,
        retained_resident_bytes: replay.retained_resident_bytes,
    })
}
