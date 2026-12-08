//! SlotQuote 迁移预算报价与首个事件处理器种子构建。

use super::*;

/// Numeric original-input preflight for the component. The enclosing host
/// adds validation of the actual widget/immutable host catalog and the complete
/// UI/Definition relation cone; no node type or editor service is known here.
#[derive(Clone, Copy, Default)]
pub struct SlotQuote {
    pub values: crate::BlueprintDefinitionWitnessShape,
    pub paths_staged: u64,
    pub paths_retained: u64,
    pub values_native: u64,
}
impl SlotQuote {
    pub(super) fn paths<K, V>(&mut self, m: &Map<K, V>, count: usize) -> Result<(), ProjectCommandError> {
        let a = m
            .operations_upper(count, count, count)
            .map_err(|_| budget("Slot update path upper"))?;
        self.paths_staged = add(self.paths_staged, a.staged_shallow_bytes)?;
        self.paths_retained = add(self.paths_retained, a.retained_shallow_bytes)?;
        Ok(())
    }
    pub(super) fn source(&mut self, cost: Cost) -> Result<(), ProjectCommandError> {
        self.values = self.values.checked_add(cost.shape)?;
        self.values_native = add(self.values_native, cost.native)?;
        Ok(())
    }
    pub fn upper(
        self,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        // Witness.shape already includes both directional Semantic projection
        // and owning JSON payloads. Additional native holders here are the map
        // update, SlotEdit(before/after), the borrowed source comparison's two
        // temporary encodings, and typed decode/delta/produced slot clone.
        let shape = self.values.upper()?;
        let clones = self
            .values_native
            .checked_mul(4)
            .ok_or_else(|| budget("Slot native clone upper"))?;
        let stage = add(add(shape.staged_bytes, self.paths_staged)?, clones)?;
        Ok(cell_project::ProjectDomainTypedActionUpperBound {
            work_units: add(shape.work_units, add(self.paths_staged, clones)?)?,
            staged_bytes: stage,
            resident_bytes: add(
                add(
                    shape.resident_bytes,
                    self.paths_retained.max(self.paths_staged),
                )?,
                clones,
            )?,
        })
    }
}
impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    /// Numeric shape of the selected source row is cached, including spare
    /// capacity. Input is a borrowed semantic payload already prepaid by Core.
    pub fn slot_prepare_quote(
        &self,
        request: &cell_semantics::SemanticActionRequest,
        local_output: crate::BlueprintDefinitionWitnessShape,
    ) -> Result<Option<SlotQuote>, ProjectCommandError> {
        if !matches!(
            request.operation.as_str(),
            "behavior.slot_initial_set" | "behavior.slot_initial_remove" | "behavior.local_bind"
        ) {
            return Ok(None);
        }
        use crate::BlueprintDefinitionWitnessShape as S;
        let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &request.target.identity
        else {
            return Ok(None);
        };
        let id = path.as_str().rsplit('/').next().unwrap_or("");
        let mut q = SlotQuote::default();
        let input = S::from_value(&request.arguments)?;
        match request.operation.as_str() {
            "behavior.slot_initial_set" | "behavior.slot_initial_remove" => {
                let id = id
                    .parse::<VariableId>()
                    .map_err(|_| invalid("invalid Slot variable address"))?;
                if let Some(old) = self.initial.get(&id) {
                    q.source(old.cost)?;
                }
                q.paths(&self.initial, 1)?;
                self.initial_reverse_paths(&mut q, 1)?;
                if request.operation.as_str() == "behavior.slot_initial_set" {
                    // The typed value is parsed from SemanticValue; every
                    // nested array/struct member has explicit typed arguments.
                    // Its tagged leaf/args are bounded by the input shape plus
                    // a fixed ID/default tag and one small typed wrapper.
                    q.values = q.values.checked_add(input)?.checked_add(S {
                        records: 1,
                        compact_bytes: 128,
                        objects: 2,
                        fields: 6,
                        arrays: 0,
                        items: 0,
                        strings: 8,
                    })?;
                    let map_nodes = add(input.objects.min(input.fields), input.fields / 5)?;
                    let map_unit = (11
                        * (size_of::<blueprint_definition::FieldId>() + size_of::<AuthorValue>())
                        + 12 * size_of::<usize>()
                        + 256) as u64;
                    let slots = add(
                        input
                            .items
                            .checked_mul(4)
                            .ok_or_else(|| budget("Slot array extent"))?,
                        input
                            .arrays
                            .checked_mul(4)
                            .ok_or_else(|| budget("Slot array extent"))?,
                    )?;
                    let maps = map_nodes
                        .checked_mul(map_unit)
                        .ok_or_else(|| budget("Slot BTree extent"))?;
                    q.values_native = add(
                        q.values_native,
                        add(
                            add(
                                maps,
                                slots
                                    .checked_mul(size_of::<AuthorValue>() as u64)
                                    .ok_or_else(|| budget("Slot value extent"))?,
                            )?,
                            add(
                                input.compact_bytes,
                                input
                                    .strings
                                    .checked_mul(64)
                                    .ok_or_else(|| budget("Slot string extent"))?,
                            )?,
                        )?,
                    )?;
                }
            }
            "behavior.local_bind" => {
                let id = id
                    .parse::<BindingId>()
                    .map_err(|_| invalid("invalid Slot binding address"))?;
                if let Some(old) = self.targets.get(&id) {
                    q.source(old.cost)?;
                }
                q.paths(&self.targets, 1)?;
                q.paths(&self.by_target, 2)?;
                // Target keys and controlled L are fixed native IDs. Any old
                // reverse set is bounded by the owning target table; no ref or
                // order lookup is computed from an unvalidated user string.
                let n = self.targets.len();
                let h = 2 * (usize::BITS - n.max(1).leading_zeros()) as usize + 2;
                let rev = Map::<BindingId, ()>::operations_at_upper(h, n, 1, 1, 1)
                    .map_err(|_| budget("Slot reverse index path upper"))?;
                q.paths_staged = add(q.paths_staged, rev.staged_shallow_bytes)?;
                q.paths_retained = add(q.paths_retained, rev.retained_shallow_bytes)?;
                q.values = q.values.checked_add(input)?.checked_add(local_output)?;
                q.values_native = add(q.values_native, size_of::<L>() as u64 + 64)?;
            }
            _ => return Ok(None),
        }
        Ok(Some(q))
    }
    /// Called after the caller pays to scan precisely the supplied target IDs.
    /// Charge only keys and bindings visited by the reverse lookup, including
    /// the old row's exact JSON shape. Repeated inputs cannot reduce the quote.
    pub fn retire_targets_quote(
        &self,
        keys: impl IntoIterator<Item = CellId>,
    ) -> Result<SlotQuote, ProjectCommandError> {
        let mut q = SlotQuote::default();
        let mut rows = 0usize;
        for k in keys {
            if let Some(set) = self.by_target.get(&k) {
                rows = rows
                    .checked_add(set.len())
                    .ok_or_else(|| budget("Slot target scope overflow"))?;
                q.paths(set, set.len())?;
                set.try_visit_borrowed(|id, _| {
                    q.source(self.targets.get(id).ok_or_else(dupe)?.cost)
                })?;
            }
        }
        q.paths(&self.targets, rows)?;
        q.paths(&self.by_target, rows)?;
        Ok(q)
    }
}
impl<L: Clone + PartialEq + Serialize> AttachmentWorking<L> {
    pub fn matches_first_handler_birth(
        &self,
        expected: &BehaviorAttachment<Resource, L>,
    ) -> Result<bool, ProjectCommandError> {
        if self.slot_id() != expected.slot_id
            || self.initial.len() != 0
            || self.resources.len() != 0
            || self.targets.len() != expected.slot.targets.len()
            || !expected.slot.initial_values.is_empty()
            || !expected.slot.resources.is_empty()
            || expected.slot.targets.len() > 1
        {
            return Ok(false);
        }
        let (Some(actual), Some(new)) = (self.working_definition(), expected.inline_definition())
        else {
            return Ok(false);
        };
        for (k, v) in &expected.slot.targets {
            if !exact(&self.target(*k), &Some(v))? {
                return Ok(false);
            }
        }
        actual.matches_first_handler(new)
    }
}

impl<L: Clone + PartialEq + Serialize> AttachmentWorking<L> {
    /// Prepay both directions from the original encoded slot envelope. This
    /// bounded visitor reads no author body and creates no typed SlotEffect.
    pub fn slot_transition_quote(
        &self,
        value: &serde_json::Value,
    ) -> Result<SlotQuote, ProjectCommandError> {
        let records = value
            .get("records")
            .and_then(|a| a.as_array())
            .ok_or_else(|| invalid("Slot effect records missing"))?;
        if records.len() > blueprint_definition::DefinitionLimits::default().declarations {
            return Err(budget("Slot record count"));
        }
        let mut q = SlotQuote::default();
        let mut initial = 0;
        let mut resources = 0;
        let mut targets = 0;
        for record in records {
            let id = record
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| invalid("Slot record ID missing"))?;
            let current = match record.get("field").and_then(|v| v.as_str()) {
                Some("initial") => {
                    initial += 1;
                    let id: VariableId = id.parse().map_err(|_| invalid("Slot variable ID"))?;
                    self.initial.get(&id).map(|r| r.cost)
                }
                Some("resource") => {
                    resources += 1;
                    let id: BindingId = id.parse().map_err(|_| invalid("Slot binding ID"))?;
                    self.resources.get(&id).map(|r| r.cost)
                }
                Some("target") => {
                    targets += 1;
                    let id: BindingId = id.parse().map_err(|_| invalid("Slot binding ID"))?;
                    self.targets.get(&id).map(|r| r.cost)
                }
                _ => return Err(invalid("Slot record unknown field")),
            };
            if let Some(old) = current {
                q.source(old)?;
            }
            let raw = crate::BlueprintDefinitionWitnessShape::from_value(record)?;
            // The strict DTO decoder's strings/arrays/maps have this supplied
            // shape (including unknown fields on its rejection route). Count
            // typed AuthorValue BTree nodes with native inline K/V sizes; an
            // inlined local target/resource role cannot hide an unbounded array.
            let maps = add(raw.objects.min(raw.fields), raw.fields / 5)?;
            let unit = (11
                * (size_of::<blueprint_definition::FieldId>() + size_of::<AuthorValue>())
                + 12 * size_of::<usize>()
                + 256) as u64;
            let count = add(raw.items, raw.arrays)?
                .checked_mul(4)
                .ok_or_else(|| budget("Slot decoded arrays"))?;
            q.values_native = add(
                q.values_native,
                add(
                    add(
                        maps.checked_mul(unit)
                            .ok_or_else(|| budget("Slot decoded map bytes"))?,
                        count
                            .checked_mul(size_of::<AuthorValue>() as u64)
                            .ok_or_else(|| budget("Slot decoded array bytes"))?,
                    )?,
                    add(
                        add(
                            raw.compact_bytes,
                            raw.strings
                                .checked_mul(64)
                                .ok_or_else(|| budget("Slot decoded strings"))?,
                        )?,
                        size_of::<SlotEdit<L>>() as u64,
                    )?,
                )?,
            )?;
            q.values = q.values.checked_add(raw)?;
        }
        q.paths(&self.initial, initial)?;
        self.initial_reverse_paths(&mut q, initial)?;
        q.paths(&self.resources, resources)?;
        q.paths(&self.targets, targets)?;
        q.paths(
            &self.by_target,
            targets
                .checked_mul(2)
                .ok_or_else(|| budget("Slot reverse count"))?,
        )?;
        let n = self
            .targets
            .len()
            .checked_add(targets)
            .ok_or_else(|| budget("Slot set count"))?;
        let h = 2 * (usize::BITS - n.max(1).leading_zeros()) as usize + 2;
        // All per-binding reverse groups are bounded by total live targets.
        let rev = Map::<BindingId, ()>::operations_at_upper(h, n, targets, targets, targets)
            .map_err(|_| budget("Slot reverse paths"))?;
        q.paths_staged = add(q.paths_staged, rev.staged_shallow_bytes)?;
        q.paths_retained = add(q.paths_retained, rev.retained_shallow_bytes)?;
        Ok(q)
    }
    /// Per-source work allowance for the numeric quote visitor itself. Charging
    /// this allowance is independent of work performed by the actual producer.
    pub fn slot_quote_scan_upper(&self) -> Result<u64, ProjectCommandError> {
        let n = self.targets.len() as u64 + self.resources.len() as u64 + self.initial.len() as u64;
        mul_bound(
            add(n, 1)?,
            (size_of::<Cost>() as u64 + 64) * 2 * (usize::BITS as u64),
        )
    }
    /// Current slot numbers for the host's input/source scan. No owning clone.
    pub fn slot_counts(&self) -> (usize, usize, usize) {
        (self.initial.len(), self.resources.len(), self.targets.len())
    }
}
pub(super) fn mul_bound(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b).ok_or_else(|| budget("Slot work overflow"))
}
/// Opening descriptor of the one empty current-definition factory. Receive
/// these identities only from the source-checked original Birth, never from
/// command arguments. A first-event replay uses this same paid opener.
pub fn first_handler_seed<L: Clone>(
    expected: &BehaviorAttachment<Resource, L>,
) -> Result<BehaviorAttachment<Resource, L>, ProjectCommandError> {
    let d = expected
        .inline_definition()
        .ok_or_else(|| invalid("initial handler requires inline Definition"))?;
    let [g] = d.graphs.as_slice() else {
        return Err(invalid("initial handler requires sole graph"));
    };
    if g.name != "main" || d.main_event_graph != Some(g.id) {
        return Err(invalid(
            "initial handler graph differs from attachment factory",
        ));
    }
    let mut definition = crate::BlueprintDefinition::new(d.id);
    definition.graphs.push(crate::GraphDefinition {
        id: g.id,
        name: g.name.clone(),
        locals: Vec::new(),
        data: Default::default(),
    });
    definition.main_event_graph = d.main_event_graph;
    Ok(BehaviorAttachment {
        slot_id: expected.slot_id,
        source: BehaviorSource::Inline {
            definition: Box::new(definition),
        },
        slot: Default::default(),
    })
}
impl<L: Clone + PartialEq + Serialize> AttachmentWorking<L> {
    pub fn install_first_handler_on_seed(
        &self,
        expected: &BehaviorAttachment<Resource, L>,
        host: &impl crate::behavior::BehaviorHost<Resource, L>,
    ) -> Result<Self, ProjectCommandError> {
        let seed = first_handler_seed(expected)?;
        let current = self
            .working_definition()
            .ok_or_else(|| invalid("initial handler seed absent"))?;
        if self.slot != expected.slot_id
            || !current.matches_fresh_behavior(seed.inline_definition().unwrap())?
            || self.slot_counts() != (0, 0, 0)
        {
            return Err(invalid("initial handler seed differs"));
        }
        let (delta, next) =
            current.install_first_handler_definition(expected.inline_definition().unwrap())?;
        let records = expected
            .slot
            .targets
            .iter()
            .map(|(id, v)| SlotEdit::Target {
                id: *id,
                before: None,
                after: Some(v.clone()),
            })
            .collect();
        let slot = self.slot_effect(records);
        let next = self
            .with_definition(next)?
            .apply_slot_effect(&slot, false)?;
        if !next.matches_first_handler_birth(expected)? {
            return Err(invalid("initial handler exact original body differs"));
        }
        next.validate_affected_host(host, std::iter::empty(), Some(&slot), Some(&delta))?;
        Ok(next)
    }
}

