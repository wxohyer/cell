//! Plot membership and its consumers belong to the UI; Blueprint owns the
//! callable ABI. Stable series anchors permit restoring a removed middle row.
use super::*;
use blueprint_definition::author_collections::{MemberBudget, stable_order::OrderedMembers};
use cell_ui::plot::{PlotCurveBinding, PlotSeriesId};
use serde::{Deserialize, Serialize};

type Consumers<K> = Map<K, Map<PlotSeriesId, ()>>;
#[derive(Clone, Default)]
pub(super) struct Curves {
    records: OrderedMembers<PlotSeriesId, PlotCurveBinding>,
    targets: Consumers<UiNodeId>,
    functions: Consumers<blueprint_definition::ExportId>,
    variables: Consumers<blueprint_definition::VariableId>,
    known_payload: u64,
    reverse_rows: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CurveEdit {
    pub id: PlotSeriesId,
    pub previous: Option<PlotSeriesId>,
    pub next: Option<PlotSeriesId>,
    pub before: Option<PlotCurveBinding>,
    pub after: Option<PlotCurveBinding>,
}
const LIMITS: MemberBudget = MemberBudget {
    max_live: 128,
    ..MemberBudget::UNRESTRICTED
};
impl Curves {
    pub fn open(values: &[PlotCurveBinding]) -> Result<Self, ProjectCommandError> {
        let mut rows = Self::default();
        for value in values {
            rows.install(
                &CurveEdit {
                    id: value.id,
                    previous: rows.records.tail(),
                    next: None,
                    before: None,
                    after: Some(value.clone()),
                },
                false,
            )?;
        }
        Ok(rows)
    }
    pub fn retire_targets(
        &self,
        removed: &BTreeSet<UiNodeId>,
    ) -> Result<Vec<CurveEdit>, ProjectCommandError> {
        if removed.is_empty() {
            return Ok(Vec::new());
        }
        let mut next = self.clone();
        let mut edits = Vec::new();
        for target in removed {
            let Some(group) = self.targets.get(target) else {
                continue;
            };
            for (id, _) in group.iter() {
                let edit = CurveEdit {
                    id: *id,
                    previous: next.records.previous(id).copied().flatten(),
                    next: next.records.next(id).copied().flatten(),
                    before: next.records.get(id).cloned(),
                    after: None,
                };
                next.install(&edit, false)?;
                edits.push(edit);
            }
        }
        Ok(edits)
    }
    pub fn paths_upper(
        &self,
        edits: usize,
        old_params: usize,
        new_params: usize,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let fail = |_| budget("Plot index path bound overflow");
        let groups = edits
            .checked_mul(2)
            .ok_or_else(|| budget("Plot record count overflow"))?;
        let removes = groups
            .checked_add(old_params)
            .ok_or_else(|| budget("Plot vertex count overflow"))?;
        let ins = groups
            .checked_add(new_params)
            .ok_or_else(|| budget("Plot vertex count overflow"))?;
        let n = self.records.len().saturating_add(edits).min(128);
        let h = 2 * (usize::BITS - n.max(1).leading_zeros()) as usize;
        self.records
            .mutation_upper(edits)
            .map_err(fail)?
            .checked_add(
                self.targets
                    .operations_upper(edits, edits, edits)
                    .map_err(fail)?,
            )
            .and_then(|p| p.checked_add(self.functions.operations_upper(edits, edits, edits)?))
            .and_then(|p| {
                p.checked_add(
                    self.variables
                        .operations_upper(new_params, old_params, old_params)?,
                )
            })
            .and_then(|p| {
                p.checked_add(Map::<PlotSeriesId, ()>::operations_at_upper(
                    h, n, ins, 0, removes,
                )?)
            })
            .map_err(fail)
    }
    pub fn for_target(
        &self,
        id: UiNodeId,
        mut visit: impl FnMut(&PlotCurveBinding) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        if let Some(set) = self.targets.get(&id) {
            set.try_visit_borrowed(|id, _| {
                visit(
                    self.records
                        .get(id)
                        .ok_or_else(|| invalid("missing Plot reverse row"))?,
                )
            })?
        }
        Ok(())
    }
    pub fn get(&self, id: &PlotSeriesId) -> Option<&PlotCurveBinding> {
        self.records.get(id)
    }
    pub fn record_count(&self) -> usize {
        self.records.len()
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = &PlotCurveBinding> {
        self.records.iter().map(|(_, curve)| curve)
    }
    fn indexes(&mut self, curve: &PlotCurveBinding, insert: bool) {
        let id = curve.id;
        fn update<K: Clone + Ord>(
            index: &mut Consumers<K>,
            key: K,
            id: PlotSeriesId,
            insert: bool,
            count: &mut usize,
        ) {
            let group = index.get(&key).cloned().unwrap_or_default();
            let old_len = group.len();
            let group = if insert {
                group.inserted(id, ()).0
            } else {
                group.removed(&id).0
            };
            *count = *count - old_len + group.len();
            *index = if group.is_empty() {
                index.removed(&key).0
            } else {
                index.inserted(key, group).0
            };
        }
        update(
            &mut self.targets,
            curve.target,
            id,
            insert,
            &mut self.reverse_rows,
        );
        update(
            &mut self.functions,
            curve.function,
            id,
            insert,
            &mut self.reverse_rows,
        );
        for v in curve.parameters.values() {
            update(&mut self.variables, *v, id, insert, &mut self.reverse_rows);
        }
    }
    pub fn retained_upper(&self) -> Option<u64> {
        let index_row = Map::<PlotSeriesId, Map<PlotSeriesId, ()>>::default()
            .insert_value_upper()
            .ok()?
            .retained_shallow_bytes;
        // All reverse-index keys are fixed-width typed identifiers.
        self.known_payload
            .checked_add(index_row.checked_mul(
                (self.targets.len()
                    + self.functions.len()
                    + self.variables.len()
                    + self.reverse_rows) as u64,
            )?)?
            .checked_add(
                self.records.slot_count() as u64 * (size_of::<PlotCurveBinding>() as u64 + 512),
            )
    }
    fn install(&mut self, e: &CurveEdit, reverse: bool) -> Result<(), ProjectCommandError> {
        let (old, new) = if reverse {
            (&e.after, &e.before)
        } else {
            (&e.before, &e.after)
        };
        if !exact(self.records.get(&e.id), old.as_ref())? {
            return Err(invalid("Plot history differs from current series"));
        }
        if old.is_some()
            && (self.records.previous(&e.id) != Some(&e.previous)
                || self.records.next(&e.id) != Some(&e.next))
        {
            return Err(invalid("Plot history order differs"));
        }
        if let Some(curve) = old {
            self.indexes(curve, false);
        }
        if let Some(curve) = new {
            curve.validate_values().map_err(invalid)?;
            if self
                .targets
                .get(&curve.target)
                .is_some_and(|set| set.len() >= cell_ui::plot::MAX_PLOT_SERIES_PER_WIDGET)
            {
                return Err(invalid("Plot supports at most 12 series"));
            }
            self.indexes(curve, true);
        }
        fn owned(v: &PlotCurveBinding) -> u64 {
            // Each parameter may occupy its own BTree node. All key and value
            // IDs are fixed-width; no nested allocations are omitted.
            (v.label.len() as u64)
                + 64
                + v.parameters.len() as u64
                    * (11
                        * (size_of::<blueprint_definition::VariableId>()
                            + size_of::<blueprint_definition::PortId>())
                        + 12 * size_of::<usize>()
                        + 128) as u64
        }
        if let Some(c) = new {
            if let Some(prior) = self
                .records
                .get(&e.id)
                .or_else(|| self.records.get_retired(&e.id))
            {
                if self.records.get(&e.id).is_none() && !exact(Some(prior), Some(c))? {
                    return Err(invalid(
                        "Plot restore differs from the exact retired author row",
                    ));
                }
                self.known_payload = self
                    .known_payload
                    .checked_sub(owned(prior))
                    .ok_or_else(|| invalid("inconsistent Plot payload size"))?;
            }
            self.known_payload = self
                .known_payload
                .checked_add(owned(c))
                .ok_or_else(|| budget("Plot payload extent overflow"))?;
        }
        self.records = match (old, new) {
            (None, Some(c)) => {
                self.records
                    .insert_between(e.id, Arc::new(c.clone()), e.previous, e.next, LIMITS)
            }
            (Some(c), None) => self.records.retire_exact(&e.id, c, LIMITS),
            (Some(a), Some(b)) => self
                .records
                .replace_exact(&e.id, a, Arc::new(b.clone()), LIMITS),
            _ => return Err(invalid("empty Plot edit")),
        }
        .map_err(|e| invalid(format!("Plot membership: {e:?}")))?
        .0;
        Ok(())
    }
}
fn exact(
    a: Option<&PlotCurveBinding>,
    b: Option<&PlotCurveBinding>,
) -> Result<bool, ProjectCommandError> {
    Ok(serde_json::to_vec(&a).map_err(invalid)? == serde_json::to_vec(&b).map_err(invalid)?)
}
impl CurveEdit {
    pub(super) fn verify_forward_membership(
        &self,
        root: &UiOwningWorking,
    ) -> Result<(), ProjectCommandError> {
        if self.before.is_none()
            && root.curves.records.status(&self.id)
                != blueprint_definition::author_collections::stable_order::MemberStatus::Missing
        {
            return Err(invalid("original Plot series birth identity already known"));
        }
        Ok(())
    }
    pub fn prepare(
        root: &UiOwningWorking,
        request: &SemanticActionRequest,
        replay: bool,
    ) -> Result<Self, ProjectCommandError> {
        let target = effect::node_ref(root.asset, &request.target)?;
        if request.arguments.len() != 1
            || root
                .raw_node(target)
                .is_none_or(|n| n.tag != "Plot" || n.resource_instance.is_some())
        {
            return Err(invalid(
                "Plot series requires exactly one argument and a live Plot widget",
            ));
        }
        let (id, after) = match request.operation.as_str() {
            "ui.plot_curve_create" | "ui.plot_curve_set" => {
                let Some(SemanticValue::Object(mut fields)) =
                    request.arguments.get("ui.curve").cloned()
                else {
                    return Err(invalid("ui.curve requires object"));
                };
                if request.operation.as_str() == "ui.plot_curve_create" {
                    if fields.contains_key("ui.id") {
                        return Err(invalid(
                            "Plot series birth must allocate the original command identity",
                        ));
                    }
                    let id: PlotSeriesId =
                        blueprint_editor::behavior::author_identity::confirmed_fresh(
                            "ui.plot.series",
                        )?;
                    fields.insert(
                        "ui.id".parse().unwrap(),
                        SemanticValue::Text(id.to_string()),
                    );
                }
                if let Some(SemanticValue::List(entries)) = fields.get("ui.parameters").cloned() {
                    let mut mapped = Vec::with_capacity(entries.len());
                    for entry in entries {
                        let SemanticValue::Object(entry_fields) = entry else {
                            return Err(invalid(
                                "Plot parameter list entries must be objects with ui.port and ui.variable",
                            ));
                        };
                        let (port, variable) = match (
                            entry_fields.get("ui.port"),
                            entry_fields.get("ui.variable"),
                            entry_fields.get("ui.key"),
                            entry_fields.get("ui.value"),
                        ) {
                            (Some(SemanticValue::Text(p)), Some(SemanticValue::Text(v)), None, None)
                                if entry_fields.len() == 2 =>
                            {
                                (p.clone(), v.clone())
                            }
                            (None, None, Some(SemanticValue::Text(p)), Some(SemanticValue::Text(v)))
                                if entry_fields.len() == 2 =>
                            {
                                (p.clone(), v.clone())
                            }
                            _ => {
                                return Err(invalid(
                                    "Plot parameter list entry requires exactly ui.port and ui.variable (or ui.key and ui.value) text fields",
                                ));
                            }
                        };
                        let mut pair = BTreeMap::new();
                        pair.insert("ui.key".parse().unwrap(), SemanticValue::Text(port));
                        pair.insert("ui.value".parse().unwrap(), SemanticValue::Text(variable));
                        mapped.push(SemanticValue::Object(pair));
                    }
                    let mut map_obj = BTreeMap::new();
                    map_obj.insert("ui.map_entries".parse().unwrap(), SemanticValue::List(mapped));
                    fields.insert(
                        "ui.parameters".parse().unwrap(),
                        SemanticValue::Object(map_obj),
                    );
                }
                let value: PlotCurveBinding = serde_json::from_value(
                    crate::UiProjectAdapter::argument_json(&SemanticValue::Object(fields))?,
                )
                .map_err(invalid)?;
                if value.target != target {
                    return Err(invalid("Plot series target differs"));
                }
                (value.id, Some(value))
            }
            "ui.plot_curve_remove" => {
                let Some(SemanticValue::Text(id)) = request.arguments.get("ui.series") else {
                    return Err(invalid("ui.series requires id"));
                };
                (id.parse().map_err(invalid)?, None)
            }
            _ => return Err(invalid("unknown Plot series operation")),
        };
        let rows = &root.curves.records;
        let before = rows.get(&id).cloned();
        if request.operation.as_str() == "ui.plot_curve_create"
            && !replay
            && rows.status(&id)
                != blueprint_definition::author_collections::stable_order::MemberStatus::Missing
        {
            return Err(invalid("Plot series birth identity is already known"));
        }

        if (request.operation.as_str() == "ui.plot_curve_create") != before.is_none()
            || before.as_ref().is_some_and(|v| v.target != target)
        {
            return Err(invalid("Plot series membership or target differs"));
        }
        let previous = if before.is_none() {
            rows.tail()
        } else {
            rows.previous(&id).copied().flatten()
        };
        Ok(Self {
            id,
            previous,
            next: rows.next(&id).copied().flatten(),
            before,
            after,
        })
    }
    pub fn unchanged(&self) -> bool {
        exact(self.before.as_ref(), self.after.as_ref()).unwrap_or(false)
    }
    pub fn validate_shape(&self, operation: &str) -> Result<(), ProjectCommandError> {
        if self
            .before
            .as_ref()
            .into_iter()
            .chain(self.after.as_ref())
            .any(|v| v.id != self.id)
            || !matches!(
                (operation, self.before.is_some(), self.after.is_some()),
                ("ui.plot_curve_create", false, true)
                    | ("ui.plot_curve_set", true, true)
                    | ("ui.plot_curve_remove", true, false)
            )
        {
            return Err(invalid("Plot series variant or identity differs"));
        }
        for c in self.before.iter().chain(self.after.iter()) {
            c.validate_values().map_err(invalid)?;
        }
        Ok(())
    }
    pub fn apply(
        &self,
        root: &UiOwningWorking,
        reverse: bool,
    ) -> Result<UiOwningWorking, ProjectCommandError> {
        let mut next = root.clone();
        let old_empty = next.curves.is_empty();
        next.curves.install(self, reverse)?;
        let (old, new) = if reverse {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        if let Some(curve) = new {
            let attachment = root
                .attachment
                .as_ref()
                .ok_or_else(|| invalid("Plot needs current UI attachment"))?;
            let def = root
                .definition()
                .ok_or_else(|| invalid("Plot needs current inline definition"))?;
            if curve.behavior_slot != attachment.slot_id()
                || root
                    .raw_node(curve.target)
                    .is_none_or(|n| n.tag != "Plot" || n.resource_instance.is_some())
            {
                return Err(invalid("Plot source or target differs"));
            }
            let interface = def
                .interface(curve.function)
                .ok_or_else(|| invalid("Plot function is missing"))?;
            curve
                .validate_current_signature(def.id(), interface, |id| {
                    def.variable(id)
                        .is_some_and(|v| v.data_type == blueprint_definition::PinType::Number)
                })
                .map_err(invalid)?;
        }
        fn member(c: &PlotCurveBinding) -> Result<usize, ProjectCommandError> {
            let raw = serde_json::to_vec_pretty(c).map_err(invalid)?;
            Ok(raw.len() + 4 * raw.iter().filter(|&&v| v == b'\n').count() + 6)
        }
        // Printed first field is omitted for an empty collection.
        let overhead = b"\n  \"plot_curves\": [\n  ],".len() - 1;
        let removed = old.as_ref().map(member).transpose()?.unwrap_or(0)
            + usize::from(!old_empty && next.curves.is_empty()) * overhead;
        let added = new.as_ref().map(member).transpose()?.unwrap_or(0)
            + usize::from(old_empty && !next.curves.is_empty()) * overhead;
        next.ui_bytes = next
            .ui_bytes
            .checked_sub(removed)
            .and_then(|v| v.checked_add(added))
            .ok_or_else(|| budget("Plot bytes overflow"))?;
        next.total_bytes()?;
        Ok(next)
    }
    pub fn diff(
        &self,
        asset: AssetId,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        use authoring_effect::{Patch, Record, Segment, record_diff};
        if self.unchanged() {
            return Ok((SemanticDiff::default(), SemanticDiff::default()));
        }
        let record = |v: &Option<PlotCurveBinding>| match v {
            None => Record::Missing,
            Some(v) => Record::Present {
                value: serde_json::json!({"previous":self.previous,"next":self.next,"curve":v}),
            },
        };
        record_diff(
            asset,
            &[Patch {
                path: vec![Segment::Key("plot_curves".into()), Segment::Series(self.id)],
                before: record(&self.before),
                after: record(&self.after),
            }],
        )
    }
}

impl UiOwningWorking {
    fn curve_users(
        &self,
        key: blueprint_editor::BlueprintDefinitionRecordKey,
        mut visit: impl FnMut(&PlotCurveBinding) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        use blueprint_editor::BlueprintDefinitionRecordKey as K;
        let consumers = match key {
            K::Variable(id) => self.curves.variables.get(&id),
            K::Interface(id) => self.curves.functions.get(&id),
            _ => None,
        };
        if let Some(group) = consumers {
            group.try_visit_borrowed(|id, _| {
                visit(
                    self.curves
                        .get(id)
                        .ok_or_else(|| invalid("Plot reverse row missing"))?,
                )
            })?;
        }
        Ok(())
    }
    pub(super) fn validate_curve_consumers(
        &self,
        key: blueprint_editor::BlueprintDefinitionRecordKey,
    ) -> Result<(), ProjectCommandError> {
        self.curve_users(key, |curve| {
            let def = self
                .definition()
                .ok_or_else(|| invalid("missing Plot Definition"))?;
            let f = def
                .interface(curve.function)
                .ok_or_else(|| invalid("missing Plot function"))?;
            curve
                .validate_current_signature(def.id(), f, |id| {
                    def.variable(id)
                        .is_some_and(|v| v.data_type == blueprint_definition::PinType::Number)
                })
                .map_err(invalid)
        })
    }
    pub(super) fn validate_affected_curves(
        &self,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        if self.curves.is_empty() {
            return Ok(());
        }
        let def = self
            .definition()
            .ok_or_else(|| invalid("missing Plot Definition"))?;
        def.visit_changed_record_keys(delta, |key| self.validate_curve_consumers(key))
    }
    fn live_curve_work(&self, c: &PlotCurveBinding) -> Result<u64, ProjectCommandError> {
        let d = self
            .definition()
            .ok_or_else(|| invalid("missing Plot source"))?;
        let variable_levels =
            (usize::BITS - d.variable_count().max(1).leading_zeros()) as u64 * 2 + 2;
        let interface_levels =
            (usize::BITS - d.interface_count().max(1).leading_zeros()) as u64 * 2 + 2;
        // Includes finding the exact function and its eligible bounded port
        // list, matching every assigned input and locating each current variable.
        Ok(16 * (interface_levels + 256 + (32 + variable_levels) * c.parameters.len() as u64))
    }
    pub(super) fn curve_request_work(
        &self,
        r: &SemanticActionRequest,
    ) -> Result<u64, ProjectCommandError> {
        use blueprint_editor::BlueprintDefinitionRecordKey as K;
        if self.curves.is_empty() {
            return Ok(0);
        }
        let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &r.target.identity else {
            return Ok(0);
        };
        let id = path.as_str().rsplit('/').next().unwrap_or("");
        let key = match r.operation.as_str() {
            "behavior.variable_set" | "behavior.variable_delete" => {
                effect::canonical_id(id).map(K::Variable)
            }
            "behavior.interface_set" | "behavior.interface_delete" => {
                effect::canonical_id(id).map(K::Interface)
            }
            // A graph cancellation can retire declarations; the source owns at
            // most 128 series. No graph body is read to pay this global case.
            "behavior.graph_delete" => {
                return self.curves.iter().try_fold(0u64, |sum, c| {
                    sum.checked_add(self.live_curve_work(c)?)
                        .ok_or_else(|| budget("Plot request Work overflow"))
                });
            }
            _ => None,
        };
        let mut work = 0u64;
        if let Some(key) = key {
            self.curve_users(key, |c| {
                work = work
                    .checked_add(self.live_curve_work(c)?)
                    .ok_or_else(|| budget("Plot request Work overflow"))?;
                Ok(())
            })?;
        }
        Ok(work)
    }
    pub(super) fn curve_transition_work(
        &self,
        delta: &serde_json::Value,
        wire: u64,
    ) -> Result<u64, ProjectCommandError> {
        if self.curves.is_empty() {
            return Ok(0);
        }
        let d = self
            .definition()
            .ok_or_else(|| invalid("missing Plot source"))?;
        let mut work = wire
            .checked_mul(8)
            .ok_or_else(|| budget("Plot record visit overflow"))?;
        d.visit_changed_record_keys_for_quote(delta, |key| {
            self.curve_users(key, |c| {
                work = work
                    .checked_add(self.live_curve_work(c)?)
                    .ok_or_else(|| budget("Plot ABI Work overflow"))?;
                Ok(())
            })
        })?;
        Ok(work)
    }
}
