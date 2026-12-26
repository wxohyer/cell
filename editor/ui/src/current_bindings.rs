//! Declarative UI property bindings (`UiPropertyBinding`) belong to the UI
//! shell; Blueprint owns the referenced variable or zero-argument pure function
//! signature. Stable binding anchors permit restoring a removed middle row.
use super::*;
use blueprint_definition::author_collections::{MemberBudget, stable_order::OrderedMembers};
use cell_ui::binding::{
    MAX_BINDING_FORMAT_BYTES, MAX_UI_PROPERTY_BINDINGS, UI_PROPERTY_BINDING_VERSION,
    UiBindableProperty, UiBindingSource, UiPropertyBinding, UiPropertyBindingId,
};
use serde::{Deserialize, Serialize};

type Consumers<K> = Map<K, Map<UiPropertyBindingId, ()>>;

#[derive(Clone, Default)]
pub(super) struct Bindings {
    records: OrderedMembers<UiPropertyBindingId, UiPropertyBinding>,
    targets: Consumers<UiNodeId>,
    target_props: Map<(UiNodeId, UiBindableProperty), UiPropertyBindingId>,
    functions: Consumers<blueprint_definition::ExportId>,
    variables: Consumers<blueprint_definition::VariableId>,
    known_payload: u64,
    reverse_rows: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BindingEdit {
    pub id: UiPropertyBindingId,
    pub previous: Option<UiPropertyBindingId>,
    pub next: Option<UiPropertyBindingId>,
    pub before: Option<UiPropertyBinding>,
    pub after: Option<UiPropertyBinding>,
}

const LIMITS: MemberBudget = MemberBudget {
    max_live: MAX_UI_PROPERTY_BINDINGS,
    ..MemberBudget::UNRESTRICTED
};

fn validate_binding_values(b: &UiPropertyBinding) -> Result<(), String> {
    if b.version != UI_PROPERTY_BINDING_VERSION {
        return Err("unsupported UI property binding version".into());
    }
    if let Some(fmt) = &b.format {
        if fmt.len() > MAX_BINDING_FORMAT_BYTES {
            return Err("UI property binding format exceeds 64 bytes".into());
        }
        cell_ui::binding::validate_binding_format(fmt)?;
    }
    Ok(())
}

fn validate_binding_signature(
    b: &UiPropertyBinding,
    def: &blueprint_editor::BlueprintWorkingDefinition,
) -> Result<(), String> {
    if b.definition != def.id() {
        return Err("UI property binding definition identity differs".into());
    }
    match &b.source {
        UiBindingSource::Variable { variable } => {
            if def.variable(*variable).is_none() {
                return Err(format!(
                    "UI property binding variable {} is missing",
                    variable
                ));
            }
        }
        UiBindingSource::PureFunction { function, output } => {
            let iface = def.interface(*function).ok_or_else(|| {
                format!("UI property binding function {} is missing", function)
            })?;
            if iface.kind != blueprint_definition::InterfaceKind::Function
                || iface.purity != blueprint_definition::FunctionPurity::Pure
            {
                return Err("UI property binding function must be a pure function".into());
            }
            if !iface.inputs.is_empty() {
                return Err(
                    "UI property binding pure function must have zero input parameters".into(),
                );
            }
            if !iface.outputs.iter().any(|p| p.id == *output) {
                return Err(format!(
                    "UI property binding output port {} is missing from pure function {}",
                    output, function
                ));
            }
        }
    }
    Ok(())
}

impl Bindings {
    pub fn open(values: &[UiPropertyBinding]) -> Result<Self, ProjectCommandError> {
        let mut rows = Self::default();
        for value in values {
            rows.install(
                &BindingEdit {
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
    ) -> Result<Vec<BindingEdit>, ProjectCommandError> {
        if removed.is_empty() || self.records.is_empty() {
            return Ok(Vec::new());
        }
        let mut next = self.clone();
        let mut edits = Vec::new();
        for target in removed {
            let Some(group) = self.targets.get(target) else {
                continue;
            };
            for (id, _) in group.iter() {
                let edit = BindingEdit {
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
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let fail = |_| budget("UI property binding index path bound overflow");
        let groups = edits
            .checked_mul(2)
            .ok_or_else(|| budget("UI property binding record count overflow"))?;
        let n = self
            .records
            .len()
            .saturating_add(edits)
            .min(MAX_UI_PROPERTY_BINDINGS);
        let h = 2 * (usize::BITS - n.max(1).leading_zeros()) as usize;
        self.records
            .mutation_upper(edits)
            .map_err(fail)?
            .checked_add(
                self.targets
                    .operations_upper(edits, edits, edits)
                    .map_err(fail)?,
            )
            .and_then(|p| {
                p.checked_add(
                    self.target_props
                        .operations_upper(edits, edits, edits)?,
                )
            })
            .and_then(|p| p.checked_add(self.functions.operations_upper(edits, edits, edits)?))
            .and_then(|p| p.checked_add(self.variables.operations_upper(edits, edits, edits)?))
            .and_then(|p| {
                p.checked_add(Map::<UiPropertyBindingId, ()>::operations_at_upper(
                    h, n, groups, 0, groups,
                )?)
            })
            .map_err(fail)
    }

    pub fn for_target(
        &self,
        id: UiNodeId,
        mut visit: impl FnMut(&UiPropertyBinding) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        if let Some(set) = self.targets.get(&id) {
            set.try_visit_borrowed(|id, _| {
                visit(
                    self.records
                        .get(id)
                        .ok_or_else(|| invalid("missing UI property binding reverse row"))?,
                )
            })?
        }
        Ok(())
    }

    pub fn id_for_target_property(
        &self,
        target: UiNodeId,
        property: UiBindableProperty,
    ) -> Option<UiPropertyBindingId> {
        self.target_props.get(&(target, property)).copied()
    }

    pub fn get(&self, id: &UiPropertyBindingId) -> Option<&UiPropertyBinding> {
        self.records.get(id)
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &UiPropertyBinding> {
        self.records.iter().map(|(_, binding)| binding)
    }

    fn indexes(&mut self, binding: &UiPropertyBinding, insert: bool) {
        let id = binding.id;
        fn update<K: Clone + Ord>(
            index: &mut Consumers<K>,
            key: K,
            id: UiPropertyBindingId,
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
            binding.target,
            id,
            insert,
            &mut self.reverse_rows,
        );
        self.target_props = if insert {
            self.target_props
                .inserted((binding.target, binding.property), id)
                .0
        } else {
            self.target_props
                .removed(&(binding.target, binding.property))
                .0
        };
        match &binding.source {
            UiBindingSource::Variable { variable } => update(
                &mut self.variables,
                *variable,
                id,
                insert,
                &mut self.reverse_rows,
            ),
            UiBindingSource::PureFunction { function, .. } => update(
                &mut self.functions,
                *function,
                id,
                insert,
                &mut self.reverse_rows,
            ),
        }
    }

    pub fn retained_upper(&self) -> Option<u64> {
        let index_row = Map::<UiPropertyBindingId, Map<UiPropertyBindingId, ()>>::default()
            .insert_value_upper()
            .ok()?
            .retained_shallow_bytes;
        let pair_row = Map::<(UiNodeId, UiBindableProperty), UiPropertyBindingId>::default()
            .insert_value_upper()
            .ok()?
            .retained_shallow_bytes;
        self.known_payload
            .checked_add(index_row.checked_mul(
                (self.targets.len()
                    + self.functions.len()
                    + self.variables.len()
                    + self.reverse_rows) as u64,
            )?)?
            .checked_add(pair_row.checked_mul(self.target_props.len() as u64)?)?
            .checked_add(
                self.records.slot_count() as u64 * (size_of::<UiPropertyBinding>() as u64 + 512),
            )
    }

    fn install(&mut self, e: &BindingEdit, reverse: bool) -> Result<(), ProjectCommandError> {
        let (old, new) = if reverse {
            (&e.after, &e.before)
        } else {
            (&e.before, &e.after)
        };
        if !exact(self.records.get(&e.id), old.as_ref())? {
            return Err(invalid(
                "UI property binding history differs from current binding",
            ));
        }
        if old.is_some()
            && (self.records.previous(&e.id) != Some(&e.previous)
                || self.records.next(&e.id) != Some(&e.next))
        {
            return Err(invalid("UI property binding history order differs"));
        }
        if let Some(binding) = old {
            self.indexes(binding, false);
        }
        if let Some(binding) = new {
            validate_binding_values(binding).map_err(invalid)?;
            if let Some(other) = self.target_props.get(&(binding.target, binding.property))
                && *other != binding.id
            {
                return Err(invalid(format!(
                    "duplicate UI property binding for ({}, {})",
                    binding.target,
                    binding.property.as_str()
                )));
            }
            self.indexes(binding, true);
        }
        fn owned(v: &UiPropertyBinding) -> u64 {
            v.format.as_ref().map_or(0, |s| s.len() as u64) + 64
        }
        if let Some(b) = new {
            if let Some(prior) = self
                .records
                .get(&e.id)
                .or_else(|| self.records.get_retired(&e.id))
            {
                if self.records.get(&e.id).is_none() && !exact(Some(prior), Some(b))? {
                    return Err(invalid(
                        "UI property binding restore differs from the exact retired author row",
                    ));
                }
                self.known_payload = self
                    .known_payload
                    .checked_sub(owned(prior))
                    .ok_or_else(|| invalid("inconsistent UI property binding payload size"))?;
            }
            self.known_payload = self
                .known_payload
                .checked_add(owned(b))
                .ok_or_else(|| budget("UI property binding payload extent overflow"))?;
        }
        self.records = match (old, new) {
            (None, Some(b)) => {
                self.records
                    .insert_between(e.id, Arc::new(b.clone()), e.previous, e.next, LIMITS)
            }
            (Some(b), None) => self.records.retire_exact(&e.id, b, LIMITS),
            (Some(a), Some(b)) => self
                .records
                .replace_exact(&e.id, a, Arc::new(b.clone()), LIMITS),
            _ => return Err(invalid("empty UI property binding edit")),
        }
        .map_err(|err| invalid(format!("UI property binding membership: {err:?}")))?
        .0;
        Ok(())
    }
}

fn exact(
    a: Option<&UiPropertyBinding>,
    b: Option<&UiPropertyBinding>,
) -> Result<bool, ProjectCommandError> {
    Ok(serde_json::to_vec(&a).map_err(invalid)? == serde_json::to_vec(&b).map_err(invalid)?)
}

impl BindingEdit {
    pub(super) fn verify_forward_membership(
        &self,
        root: &UiOwningWorking,
    ) -> Result<(), ProjectCommandError> {
        if self.before.is_none()
            && root.bindings.records.status(&self.id)
                != blueprint_definition::author_collections::stable_order::MemberStatus::Missing
        {
            return Err(invalid(
                "original UI property binding birth identity already known",
            ));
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
                .is_none_or(|n| n.resource_instance.is_some())
        {
            return Err(invalid(
                "UI property binding requires one ui.binding argument and a live builtin widget",
            ));
        }
        let rows = &root.bindings.records;
        let (id, after) = match request.operation.as_str() {
            "ui.property_binding_set" => {
                let Some(SemanticValue::Object(mut fields)) =
                    request.arguments.get("ui.binding").cloned()
                else {
                    return Err(invalid("ui.binding requires an object"));
                };
                fields
                    .entry("ui.version".parse().unwrap())
                    .or_insert(SemanticValue::Integer(UI_PROPERTY_BINDING_VERSION.into()));
                fields
                    .entry("ui.target".parse().unwrap())
                    .or_insert_with(|| SemanticValue::Text(target.to_string()));
                if !fields.contains_key("ui.behavior_slot")
                    && let Some(attachment) = root.attachment.as_ref()
                {
                    fields.insert(
                        "ui.behavior_slot".parse().unwrap(),
                        SemanticValue::Text(attachment.slot_id().to_string()),
                    );
                }
                if !fields.contains_key("ui.definition")
                    && let Some(def) = root.definition()
                {
                    fields.insert(
                        "ui.definition".parse().unwrap(),
                        SemanticValue::Text(def.id().to_string()),
                    );
                }
                if !fields.contains_key("ui.id") {
                    let prop = fields
                        .get("ui.property")
                        .and_then(|v| match v {
                            SemanticValue::Text(s) => UiBindableProperty::parse(s),
                            _ => None,
                        })
                        .ok_or_else(|| {
                            invalid(
                                "ui.property requires one of: text, value, visible, enabled, class",
                            )
                        })?;
                    let id = if let Some(existing) =
                        root.bindings.id_for_target_property(target, prop)
                    {
                        existing
                    } else {
                        blueprint_editor::behavior::author_identity::confirmed_fresh(
                            "ui.property.binding",
                        )?
                    };
                    fields.insert(
                        "ui.id".parse().unwrap(),
                        SemanticValue::Text(id.to_string()),
                    );
                }
                let value: UiPropertyBinding = serde_json::from_value(
                    crate::UiProjectAdapter::argument_json(&SemanticValue::Object(fields))?,
                )
                .map_err(invalid)?;
                if value.target != target {
                    return Err(invalid(
                        "UI property binding target differs from the complete request target",
                    ));
                }
                validate_binding_values(&value).map_err(invalid)?;
                if let Some(other) = root
                    .bindings
                    .id_for_target_property(target, value.property)
                    && other != value.id
                {
                    return Err(invalid(format!(
                        "duplicate UI property binding for ({}, {})",
                        target,
                        value.property.as_str()
                    )));
                }
                (value.id, Some(value))
            }
            "ui.property_binding_remove" => {
                let Some(SemanticValue::Text(id_or_prop)) = request.arguments.get("ui.binding")
                else {
                    return Err(invalid(
                        "ui.binding requires a UiPropertyBindingId or property name",
                    ));
                };
                let id = if let Ok(parsed) = id_or_prop.parse::<UiPropertyBindingId>() {
                    parsed
                } else if let Some(prop) = UiBindableProperty::parse(id_or_prop) {
                    root.bindings
                        .id_for_target_property(target, prop)
                        .ok_or_else(|| {
                            invalid("UI property binding does not belong to the target")
                        })?
                } else {
                    return Err(invalid(
                        "ui.binding must be a UiPropertyBindingId (uibind:...) or bindable property name",
                    ));
                };
                (id, None)
            }
            _ => return Err(invalid("unknown UI property binding operation")),
        };
        let before = rows.get(&id).cloned();
        if before.is_none() {
            if request.operation.as_str() == "ui.property_binding_remove" {
                return Err(invalid("UI property binding does not belong to the target"));
            }
            if !replay
                && rows.status(&id)
                    != blueprint_definition::author_collections::stable_order::MemberStatus::Missing
            {
                return Err(invalid(
                    "UI property binding birth identity is already retired",
                ));
            }
        } else if before.as_ref().is_some_and(|v| v.target != target) {
            return Err(invalid(
                "UI property binding identity already belongs to another widget",
            ));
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
                ("ui.property_binding_set", false, true)
                    | ("ui.property_binding_set", true, true)
                    | ("ui.property_binding_remove", true, false)
            )
        {
            return Err(invalid(
                "UI property binding variant or identity differs",
            ));
        }
        for b in self.before.iter().chain(self.after.iter()) {
            validate_binding_values(b).map_err(invalid)?;
        }
        Ok(())
    }

    pub fn apply(
        &self,
        root: &UiOwningWorking,
        reverse: bool,
    ) -> Result<UiOwningWorking, ProjectCommandError> {
        let mut next = root.clone();
        let old_empty = next.bindings.is_empty();
        next.bindings.install(self, reverse)?;
        let (old, new) = if reverse {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        if let Some(binding) = new {
            let attachment = root
                .attachment
                .as_ref()
                .ok_or_else(|| invalid("UI property binding needs current UI attachment"))?;
            let def = root
                .definition()
                .ok_or_else(|| invalid("UI property binding needs current inline definition"))?;
            if binding.behavior_slot != attachment.slot_id()
                || root
                    .raw_node(binding.target)
                    .is_none_or(|n| n.resource_instance.is_some())
            {
                return Err(invalid("UI property binding source or target differs"));
            }
            validate_binding_signature(binding, def).map_err(invalid)?;
        }
        fn member(b: &UiPropertyBinding) -> Result<usize, ProjectCommandError> {
            let raw = serde_json::to_vec_pretty(b).map_err(invalid)?;
            Ok(raw.len() + 4 * raw.iter().filter(|&&v| v == b'\n').count() + 6)
        }
        let overhead = b"\n  \"property_bindings\": [\n  ],".len() - 1;
        let removed = old.as_ref().map(member).transpose()?.unwrap_or(0)
            + usize::from(!old_empty && next.bindings.is_empty()) * overhead;
        let added = new.as_ref().map(member).transpose()?.unwrap_or(0)
            + usize::from(old_empty && !next.bindings.is_empty()) * overhead;
        next.ui_bytes = next
            .ui_bytes
            .checked_sub(removed)
            .and_then(|v| v.checked_add(added))
            .ok_or_else(|| budget("UI property binding bytes overflow"))?;
        next.refresh_shell_metadata();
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
        let record = |v: &Option<UiPropertyBinding>| match v {
            None => Record::Missing,
            Some(v) => Record::Present {
                value: serde_json::json!({
                    "previous": self.previous,
                    "next": self.next,
                    "binding": v,
                }),
            },
        };
        record_diff(
            asset,
            &[Patch {
                path: vec![
                    Segment::Key("property_bindings".into()),
                    Segment::PropertyBinding(self.id),
                ],
                before: record(&self.before),
                after: record(&self.after),
            }],
        )
    }
}

impl UiOwningWorking {
    fn binding_users(
        &self,
        key: blueprint_editor::BlueprintDefinitionRecordKey,
        mut visit: impl FnMut(&UiPropertyBinding) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        use blueprint_editor::BlueprintDefinitionRecordKey as K;
        let consumers = match key {
            K::Variable(id) => self.bindings.variables.get(&id),
            K::Interface(id) => self.bindings.functions.get(&id),
            _ => None,
        };
        if let Some(group) = consumers {
            group.try_visit_borrowed(|id, _| {
                visit(
                    self.bindings
                        .get(id)
                        .ok_or_else(|| invalid("UI property binding reverse row missing"))?,
                )
            })?;
        }
        Ok(())
    }

    pub(super) fn validate_binding_consumers(
        &self,
        key: blueprint_editor::BlueprintDefinitionRecordKey,
    ) -> Result<(), ProjectCommandError> {
        self.binding_users(key, |binding| {
            let def = self
                .definition()
                .ok_or_else(|| invalid("missing UI property binding Definition"))?;
            validate_binding_signature(binding, def).map_err(invalid)
        })
    }

    pub(super) fn validate_affected_bindings(
        &self,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        if self.bindings.is_empty() {
            return Ok(());
        }
        let def = self
            .definition()
            .ok_or_else(|| invalid("missing UI property binding Definition"))?;
        def.visit_changed_record_keys(delta, |key| self.validate_binding_consumers(key))
    }

    fn live_binding_work(&self) -> Result<u64, ProjectCommandError> {
        let d = self
            .definition()
            .ok_or_else(|| invalid("missing UI property binding source"))?;
        let variable_levels =
            (usize::BITS - d.variable_count().max(1).leading_zeros()) as u64 * 2 + 2;
        let interface_levels =
            (usize::BITS - d.interface_count().max(1).leading_zeros()) as u64 * 2 + 2;
        Ok(16 * (interface_levels + variable_levels + 256))
    }

    pub(super) fn binding_request_work(
        &self,
        r: &SemanticActionRequest,
    ) -> Result<u64, ProjectCommandError> {
        use blueprint_editor::BlueprintDefinitionRecordKey as K;
        if self.bindings.is_empty() {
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
            "behavior.graph_delete" => {
                return self.bindings.iter().try_fold(0u64, |sum, _| {
                    sum.checked_add(self.live_binding_work()?)
                        .ok_or_else(|| budget("UI property binding request Work overflow"))
                });
            }
            _ => None,
        };
        let mut work = 0u64;
        if let Some(key) = key {
            self.binding_users(key, |_| {
                work = work
                    .checked_add(self.live_binding_work()?)
                    .ok_or_else(|| budget("UI property binding request Work overflow"))?;
                Ok(())
            })?;
        }
        Ok(work)
    }

    pub(super) fn binding_transition_work(
        &self,
        delta: &serde_json::Value,
        wire: u64,
    ) -> Result<u64, ProjectCommandError> {
        if self.bindings.is_empty() {
            return Ok(0);
        }
        let d = self
            .definition()
            .ok_or_else(|| invalid("missing UI property binding source"))?;
        let mut work = wire
            .checked_mul(8)
            .ok_or_else(|| budget("UI property binding record visit overflow"))?;
        d.visit_changed_record_keys_for_quote(delta, |key| {
            self.binding_users(key, |_| {
                work = work
                    .checked_add(self.live_binding_work()?)
                    .ok_or_else(|| budget("UI property binding ABI Work overflow"))?;
                Ok(())
            })
        })?;
        Ok(work)
    }
}
