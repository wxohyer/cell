//! Host-owned Attachment root. Inline code is the indexed Definition; Shared
//! retains only its reference. A Slot map update copies the paths for the actual
//! variable/binding and target reverse index; no second Slot DTO is retained.
use crate::BlueprintWorkingDefinition;
use blueprint_definition::author_collections::PersistentAuthorMap as Map;
use blueprint_definition::{
    AuthorValue, BehaviorAttachment, BehaviorSlot, BehaviorSlotId, BehaviorSource, BindingId,
    DefinitionId, VariableId,
};
use cell_id::CellId;
use cell_project::{
    ProjectCommandError, ProjectDomainAssetReference as Resource, ProjectErrorCode,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

fn invalid(msg: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, msg)
}
fn budget(msg: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, msg)
}
#[derive(Clone)]
enum Code {
    Inline(BlueprintWorkingDefinition),
    Shared {
        resource: Resource,
        definition: DefinitionId,
    },
}
#[derive(Clone)]
pub struct AttachmentWorking<L> {
    owner: db::AssetId,
    slot: BehaviorSlotId,
    code: Code,
    initial: Map<VariableId, Row<AuthorValue>>,
    resources: Map<BindingId, Row<Resource>>,
    targets: Map<BindingId, Row<L>>,
    by_target: Map<CellId, Map<BindingId, ()>>,
    initial_by_binding: Map<BindingId, Map<VariableId, ()>>,
    key: fn(&L) -> CellId,
    slot_bytes: u64,
    slot_native: u64,
    slot_text: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "field", deny_unknown_fields)]
pub enum SlotEdit<L> {
    Initial {
        id: VariableId,
        before: Option<AuthorValue>,
        after: Option<AuthorValue>,
    },
    Resource {
        id: BindingId,
        before: Option<Resource>,
        after: Option<Resource>,
    },
    Target {
        id: BindingId,
        before: Option<L>,
        after: Option<L>,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct SlotWitness {
    pub path: Vec<String>,
    pub before: Option<serde_json::Value>,
    pub after: Option<serde_json::Value>,
}
impl<L: Serialize> SlotEdit<L> {
    pub fn witness(&self) -> Result<SlotWitness, ProjectCommandError> {
        fn make<T: Serialize>(
            map: &str,
            id: impl std::fmt::Display,
            before: &Option<T>,
            after: &Option<T>,
        ) -> Result<SlotWitness, ProjectCommandError> {
            let value = |v: &T| serde_json::to_value(v).map_err(|e| invalid(e.to_string()));
            Ok(SlotWitness {
                path: vec![
                    "attachment".into(),
                    "slot".into(),
                    map.into(),
                    id.to_string(),
                ],
                before: before.as_ref().map(value).transpose()?,
                after: after.as_ref().map(value).transpose()?,
            })
        }
        match self {
            Self::Initial { id, before, after } => make("initial_values", id, before, after),
            Self::Resource { id, before, after } => make("resources", id, before, after),
            Self::Target { id, before, after } => make("targets", id, before, after),
        }
    }
}
fn dupe() -> ProjectCommandError {
    invalid("duplicate, stale or empty slot record")
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b).ok_or_else(|| budget("slot size overflow"))
}
fn native_value(v: &AuthorValue, depth: usize) -> Result<u64, ProjectCommandError> {
    if depth > 128 {
        return Err(budget("slot value depth"));
    }
    use AuthorValue::*;
    match v {
        String(v) | Text(v) | Name(v) => add(v.capacity() as u64, 64),
        Array { items, .. } => {
            let n = items
                .capacity()
                .checked_mul(size_of::<AuthorValue>())
                .ok_or_else(|| budget("slot array capacity"))?;
            items
                .iter()
                .try_fold(n as u64 + 64, |n, v| add(n, native_value(v, depth + 1)?))
        }
        Struct { fields, .. } => {
            // Pinned Rust BTree stores up to 11 inline entries and 12 edges per
            // node. Counting one node per field also covers a singleton root.
            let one = 11 * (size_of::<blueprint_definition::FieldId>() + size_of::<AuthorValue>())
                + 12 * size_of::<usize>()
                + 256;
            let n = fields
                .len()
                .checked_mul(one)
                .ok_or_else(|| budget("slot struct capacity"))?;
            fields
                .values()
                .try_fold(n as u64, |n, v| add(n, native_value(v, depth + 1)?))
        }
        Integer(_)
        | Number(_)
        | Boolean(_)
        | Color(_)
        | Vector(_)
        | Binding(_)
        | None
        | Enum { .. } => Ok(0),
    }
}
fn resource_native(r: &Resource) -> Result<u64, ProjectCommandError> {
    Ok(match &r.expected_kind {
        Some(db::AssetKind::Custom(s)) => add(s.capacity() as u64, 64)?,
        _ => 0,
    })
}
// The standalone pretty representation of a record value plus indentation in
// the host's attachment.slot.map. Quotes/colon/commas and empty transitions
// use a conservative per-row upper, never a body serialization.
fn pretty_at<T: Serialize>(value: &T, indent: u64) -> Result<u64, ProjectCommandError> {
    struct Measure(u64, u64);
    impl std::io::Write for Measure {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let bytes =
                buf.len() as u64 + self.1 * buf.iter().filter(|&&b| b == b'\n').count() as u64;
            self.0 = self
                .0
                .checked_add(bytes)
                .ok_or(std::io::ErrorKind::InvalidData)?;
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut n = Measure(0, indent);
    serde_json::to_writer_pretty(&mut n, value).map_err(|e| invalid(e.to_string()))?;
    Ok(n.0)
}
fn map_row<K, V>() -> Result<u64, ProjectCommandError> {
    Map::<K, V>::default()
        .insert_value_upper()
        .map(|v| v.retained_shallow_bytes)
        .map_err(|_| budget("slot map row allocation"))
}
#[derive(Clone, Copy)]
struct Cost {
    shape: crate::BlueprintDefinitionWitnessShape,
    text: u64,
    wire: u64,
    native: u64,
}
#[derive(Clone)]
struct Row<V> {
    value: V,
    cost: Cost,
}
fn cost<K: Copy + std::fmt::Display, V: Serialize>(
    key: K,
    value: &V,
    extra: u64,
) -> Result<Cost, ProjectCommandError> {
    Ok(Cost {
        shape: crate::BlueprintDefinitionWitnessShape::from_value(value)?,
        text: 0,
        wire: add(add(key.to_string().len() as u64, 14)?, pretty_at(value, 8)?)?,
        native: add(map_row::<K, Row<V>>()?, extra)?,
    })
}
impl<L: Clone + PartialEq + Serialize> AttachmentWorking<L> {
    pub fn from_inline(
        slot_id: BehaviorSlotId,
        definition: BlueprintWorkingDefinition,
        slot: BehaviorSlot<Resource, L>,
        key: fn(&L) -> CellId,
    ) -> Result<Self, ProjectCommandError> {
        Self::open(
            definition.asset(),
            slot_id,
            Code::Inline(definition),
            slot,
            key,
        )
    }
    pub fn from_shared(
        owner: db::AssetId,
        slot_id: BehaviorSlotId,
        resource: Resource,
        definition: DefinitionId,
        slot: BehaviorSlot<Resource, L>,
        key: fn(&L) -> CellId,
    ) -> Result<Self, ProjectCommandError> {
        Self::open(
            owner,
            slot_id,
            Code::Shared {
                resource,
                definition,
            },
            slot,
            key,
        )
    }
    fn open(
        owner: db::AssetId,
        id: BehaviorSlotId,
        code: Code,
        source: BehaviorSlot<Resource, L>,
        key: fn(&L) -> CellId,
    ) -> Result<Self, ProjectCommandError> {
        if std::mem::needs_drop::<L>() {
            return Err(invalid(
                "heap-owning local target lacks an allocation contract",
            ));
        }
        let mut root = Self {
            owner,
            slot: id,
            code,
            key,
            initial: Map::default(),
            resources: Map::default(),
            targets: Map::default(),
            by_target: Map::default(),
            initial_by_binding: Map::default(),
            slot_bytes: pretty_at(&BehaviorSlot::<Resource, L>::default(), 4)?,
            slot_native: 0,
            slot_text: 0,
        };
        for (id, v) in source.initial_values {
            let mut cost = cost(id, &v, native_value(&v, 0)?)?;
            cost.text = v.text_bytes() as u64;
            root.install_cost(None, Some(cost), root.initial.is_empty(), false)?;
            root.reindex_initial(id, None, initial_binding(&v))?;
            root.initial = root.initial.inserted(id, Row { value: v, cost }).0;
        }
        for (id, v) in source.resources {
            let cost = cost(id, &v, resource_native(&v)?)?;
            root.install_cost(None, Some(cost), root.resources.is_empty(), false)?;
            root.resources = root.resources.inserted(id, Row { value: v, cost }).0;
        }
        for (id, v) in source.targets {
            let cost = cost(id, &v, 0)?;
            root.install_cost(None, Some(cost), root.targets.is_empty(), false)?;
            root.reindex(id, None, Some(key(&v)))?;
            root.targets = root.targets.inserted(id, Row { value: v, cost }).0;
        }
        Ok(root)
    }
    pub fn asset(&self) -> db::AssetId {
        self.owner
    }
    pub fn slot_id(&self) -> BehaviorSlotId {
        self.slot
    }
    pub fn working_definition(&self) -> Option<&BlueprintWorkingDefinition> {
        match &self.code {
            Code::Inline(d) => Some(d),
            Code::Shared { .. } => None,
        }
    }
    /// Install the new immutable inline component in the same host candidate.
    /// IDs are only a sanity check; the enclosing transaction owns the source
    /// lease and must validate the changed declaration/slot/host closure.
    pub fn with_definition(
        &self,
        definition: BlueprintWorkingDefinition,
    ) -> Result<Self, ProjectCommandError> {
        if definition.asset() != self.owner
            || self
                .working_definition()
                .is_none_or(|old| old.id() != definition.id())
        {
            return Err(invalid("attachment component owner/definition differs"));
        }
        Ok(Self {
            code: Code::Inline(definition),
            ..self.clone()
        })
    }
    pub fn target(&self, id: BindingId) -> Option<&L> {
        self.targets.get(&id).map(|r| &r.value)
    }
    pub fn resource(&self, id: BindingId) -> Option<&Resource> {
        self.resources.get(&id).map(|r| &r.value)
    }
    pub fn initial_value(&self, id: VariableId) -> Option<&AuthorValue> {
        self.initial.get(&id).map(|r| &r.value)
    }
    /// Exact two-space-pretty value at `attachment.slot` (four spaces of outer indent).
    pub fn slot_exact_bytes(&self) -> u64 {
        self.slot_bytes
    }
    pub fn slot_encoded_upper(&self) -> u64 {
        self.slot_bytes
    }
    pub fn slot_retained_upper(&self) -> u64 {
        self.slot_native + size_of::<Self>() as u64
    }
    pub fn bindings_for_target(&self, key: CellId) -> impl Iterator<Item = BindingId> + '_ {
        self.by_target
            .get(&key)
            .into_iter()
            .flat_map(|m| m.iter().map(|(id, _)| *id))
    }
    pub fn retire_targets(
        &self,
        keys: impl IntoIterator<Item = CellId>,
    ) -> Result<Vec<SlotEdit<L>>, ProjectCommandError> {
        let mut edits = Vec::new();
        for k in keys {
            for id in self.bindings_for_target(k) {
                let v = self
                    .target(id)
                    .ok_or_else(|| invalid("slot target index is incomplete"))?;
                if (self.key)(v) != k {
                    return Err(invalid("slot target index has foreign owner"));
                }
                edits.push(SlotEdit::Target {
                    id,
                    before: Some(v.clone()),
                    after: None,
                });
            }
        }
        edits.sort_by_key(|e| match e {
            SlotEdit::Target { id, .. } => *id,
            _ => unreachable!(),
        });
        if edits.windows(2).any(|v| v[0] == v[1]) {
            return Err(dupe());
        }
        Ok(edits)
    }
    fn install_cost(
        &mut self,
        before: Option<Cost>,
        after: Option<Cost>,
        was_empty: bool,
        is_empty: bool,
    ) -> Result<(), ProjectCommandError> {
        let update = |n: u64, old: u64, new: u64| {
            n.checked_sub(old)
                .and_then(|n| n.checked_add(new))
                .ok_or_else(|| budget("slot accounting underflow/overflow"))
        };
        // Nonempty map: sum of per-row comma/newline/indent/key/colon/value
        // costs, minus final comma plus final newline and six-space indent.
        self.slot_bytes = update(
            self.slot_bytes,
            before.as_ref().map_or(0, |c| c.wire) + 6 * u64::from(!was_empty && is_empty),
            after.as_ref().map_or(0, |c| c.wire) + 6 * u64::from(was_empty && !is_empty),
        )?;
        self.slot_text = update(
            self.slot_text,
            before.map_or(0, |c| c.text),
            after.map_or(0, |c| c.text),
        )?;
        self.slot_native = update(
            self.slot_native,
            before.map_or(0, |c| c.native),
            after.map_or(0, |c| c.native),
        )?;
        Ok(())
    }
    fn reindex_initial(
        &mut self,
        id: VariableId,
        before: Option<BindingId>,
        after: Option<BindingId>,
    ) -> Result<(), ProjectCommandError> {
        if before == after {
            return Ok(());
        }
        let group = map_row::<BindingId, Map<VariableId, ()>>()?;
        let member = map_row::<VariableId, ()>()?;
        if let Some(b) = before {
            let set = self
                .initial_by_binding
                .get(&b)
                .filter(|s| s.get(&id).is_some())
                .ok_or_else(dupe)?
                .removed(&id)
                .0;
            self.slot_native = self
                .slot_native
                .checked_sub(if set.is_empty() {
                    add(group, member)?
                } else {
                    member
                })
                .ok_or_else(|| budget("initial reverse index underflow"))?;
            self.initial_by_binding = if set.is_empty() {
                self.initial_by_binding.removed(&b).0
            } else {
                self.initial_by_binding.inserted(b, set).0
            };
        }
        if let Some(b) = after {
            let set = self.initial_by_binding.get(&b).cloned().unwrap_or_default();
            if set.get(&id).is_some() {
                return Err(dupe());
            }
            self.slot_native = add(
                self.slot_native,
                if set.is_empty() {
                    add(group, member)?
                } else {
                    member
                },
            )?;
            self.initial_by_binding = self
                .initial_by_binding
                .inserted(b, set.inserted(id, ()).0)
                .0;
        }
        Ok(())
    }
    fn reindex(
        &mut self,
        id: BindingId,
        before: Option<CellId>,
        after: Option<CellId>,
    ) -> Result<(), ProjectCommandError> {
        if before == after {
            return Ok(());
        }
        let group = map_row::<CellId, Map<BindingId, ()>>()?;
        let binding = map_row::<BindingId, ()>()?;
        if let Some(k) = before {
            let set = self
                .by_target
                .get(&k)
                .filter(|s| s.get(&id).is_some())
                .ok_or_else(dupe)?
                .removed(&id)
                .0;
            self.slot_native = self
                .slot_native
                .checked_sub(if set.is_empty() {
                    add(group, binding)?
                } else {
                    binding
                })
                .ok_or_else(|| budget("slot reverse index underflow"))?;
            self.by_target = if set.is_empty() {
                self.by_target.removed(&k).0
            } else {
                self.by_target.inserted(k, set).0
            };
        }
        if let Some(k) = after {
            let set = self.by_target.get(&k).cloned().unwrap_or_default();
            if set.get(&id).is_some() {
                return Err(dupe());
            }
            self.slot_native = add(
                self.slot_native,
                if set.is_empty() {
                    add(group, binding)?
                } else {
                    binding
                },
            )?;
            self.by_target = self.by_target.inserted(k, set.inserted(id, ()).0).0;
        }
        Ok(())
    }
    pub fn apply_slot_edits(
        &self,
        edits: &[SlotEdit<L>],
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        let mut root = self.clone();
        let mut ids = BTreeSet::new();
        macro_rules! apply {
            ($map:ident,$tag:expr,$id:expr,$before:expr,$after:expr,$deep:expr,$text:expr) => {{
                let id = *$id;
                let (old, new) = if reverse {
                    ($after, $before)
                } else {
                    ($before, $after)
                };
                if !ids.insert(($tag, id.into_raw()))
                    || exact(old, new)?
                    || !exact(&root.$map.get(&id).map(|r| &r.value), &old.as_ref())?
                {
                    return Err(dupe());
                }
                // The exact value in the immutable root can have different spare
                // capacity than the equal, decoded delta. Meter the real owner.
                let prev = root.$map.get(&id).map(|r| r.cost);
                let next = new.clone();
                let change = next
                    .as_ref()
                    .map(|v| -> Result<Cost, ProjectCommandError> {
                        let mut c = cost(id, v, ($deep)(v)?)?;
                        c.text = ($text)(v);
                        Ok(c)
                    })
                    .transpose()?;
                root.install_cost(
                    prev,
                    change,
                    root.$map.is_empty(),
                    root.$map.len() == 1 && next.is_none(),
                )?;
                root.$map = match next {
                    Some(v) => {
                        root.$map
                            .inserted(
                                id,
                                Row {
                                    value: v,
                                    cost: change.expect("new row cost"),
                                },
                            )
                            .0
                    }
                    None => root.$map.removed(&id).0,
                };
            }};
        }
        for edit in edits {
            match edit {
                SlotEdit::Initial { id, before, after } => {
                    apply!(
                        initial,
                        0,
                        id,
                        before,
                        after,
                        |v| native_value(v, 0),
                        |v: &AuthorValue| v.text_bytes() as u64
                    );
                    let (old, new) = if reverse {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    root.reindex_initial(
                        *id,
                        old.as_ref().and_then(initial_binding),
                        new.as_ref().and_then(initial_binding),
                    )?;
                }
                SlotEdit::Resource { id, before, after } => {
                    apply!(resources, 1, id, before, after, resource_native, |_| 0)
                }
                SlotEdit::Target { id, before, after } => {
                    apply!(
                        targets,
                        2,
                        id,
                        before,
                        after,
                        |_| Ok::<_, ProjectCommandError>(0),
                        |_| 0
                    );
                    let (old, new) = if reverse {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    root.reindex(*id, old.as_ref().map(root.key), new.as_ref().map(root.key))?;
                }
            }
        }
        if root
            .initial
            .len()
            .saturating_add(root.resources.len())
            .saturating_add(root.targets.len())
            > blueprint_definition::DefinitionLimits::default().declarations
        {
            return Err(budget("slot member count exceeds Definition limits"));
        }
        Ok(root)
    }
    pub fn materialize(&self) -> BehaviorAttachment<Resource, L> {
        BehaviorAttachment {
            slot_id: self.slot,
            source: match &self.code {
                Code::Inline(d) => BehaviorSource::Inline {
                    definition: Box::new(d.materialize()),
                },
                Code::Shared {
                    resource,
                    definition,
                } => BehaviorSource::Shared {
                    resource: resource.clone(),
                    definition: *definition,
                },
            },
            slot: BehaviorSlot {
                initial_values: self
                    .initial
                    .iter()
                    .map(|(k, v)| (*k, v.value.clone()))
                    .collect(),
                resources: self
                    .resources
                    .iter()
                    .map(|(k, v)| (*k, v.value.clone()))
                    .collect(),
                targets: self
                    .targets
                    .iter()
                    .map(|(k, v)| (*k, v.value.clone()))
                    .collect(),
            },
        }
    }
}

/// One owner-local attachment effect; never a command, source proof or authority
/// token. Even an identical replacement attachment cannot consume an old slot's
/// edits. Dependency-bearing resource edits require the Project resource lane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotEffect<L> {
    owner: db::AssetId,
    definition: DefinitionId,
    slot: BehaviorSlotId,
    records: Vec<SlotEdit<L>>,
}
impl<L> SlotEffect<L> {
    pub fn records(&self) -> &[SlotEdit<L>] {
        &self.records
    }
}
impl<L: Clone + PartialEq + Serialize> AttachmentWorking<L> {
    pub fn definition_id(&self) -> DefinitionId {
        match &self.code {
            Code::Inline(d) => d.id(),
            Code::Shared { definition, .. } => *definition,
        }
    }
    pub fn slot_effect(&self, records: Vec<SlotEdit<L>>) -> SlotEffect<L> {
        SlotEffect {
            owner: self.owner,
            definition: self.definition_id(),
            slot: self.slot,
            records,
        }
    }
    /// Call on the actual original immutable root; final host validation (for
    /// a structural edit, after both its tree and slot operations) is separate.
    pub fn apply_slot_effect(
        &self,
        effect: &SlotEffect<L>,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if effect.owner != self.owner
            || effect.slot != self.slot
            || effect.definition != self.definition_id()
        {
            return Err(invalid("slot effect owner/definition/slot differs"));
        }
        self.apply_slot_edits(&effect.records, reverse)
    }
    /// A confirmed inline slot producer: no global body, Snapshot or candidate
    /// clone. Resource rebinding belongs to the independent Project resource
    /// action protocol. Shared code needs an authorized library descriptor.
    pub fn prepare_slot(
        &self,
        revision: u64,
        request: &cell_semantics::SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        host: &impl crate::behavior::BehaviorHost<Resource, L>,
    ) -> Result<Option<SlotEffect<L>>, ProjectCommandError> {
        use cell_semantics::SemanticValue;
        let op = request.operation.as_str();
        if !matches!(
            op,
            "behavior.slot_initial_set" | "behavior.slot_initial_remove" | "behavior.local_bind"
        ) {
            return Ok(None);
        }
        let Some(definition) = self.working_definition() else {
            return Ok(None);
        };
        if request.dry_run
            || context.asset() != self.owner
            || request.expected_revision != Some(revision)
            || crate::behavior::author_identity::current_context().as_ref() != Some(context)
        {
            return Err(invalid("slot request original context differs"));
        }
        cell_project::validate_domain_request(
            crate::behavior::behavior_operation_schema_ref(),
            request,
        )?;
        let owner = self.owner.into_raw();
        let value = if op == "behavior.local_bind" {
            let id =
                crate::behavior::member_id(&request.target, owner, definition.id(), "bindings")?;
            if definition.binding_kind(id)? != Some(blueprint_definition::BindingKind::LocalTarget)
            {
                return Err(invalid("local binding absent or wrong kind"));
            }
            let SemanticValue::Reference(r) =
                crate::behavior::argument(request, "behavior.target")?
            else {
                return Err(invalid("complete local target required"));
            };
            let target = host.local_from_reference(r)?;
            host.validate_local(&target)?;
            let before = self.target(id).cloned();
            let after = Some(target);
            (!exact(&before, &after)?).then_some(SlotEdit::Target { id, before, after })
        } else {
            let id =
                crate::behavior::member_id(&request.target, owner, definition.id(), "variables")?;
            if definition.variable(id).is_none() {
                return Err(invalid("slot variable is stale or foreign"));
            }
            let after = if op == "behavior.slot_initial_set" {
                let mut v = crate::behavior::parse_author_value(crate::behavior::argument(
                    request,
                    "behavior.value",
                )?)?;
                definition.normalize_initial_value(id, &mut v)?;
                Some(v)
            } else {
                None
            };
            let before = self.initial_value(id).cloned();
            (!exact(&before, &after)?).then_some(SlotEdit::Initial { id, before, after })
        };
        Ok(Some(self.slot_effect(value.into_iter().collect())))
    }
}
fn exact<T: Serialize + PartialEq>(left: &T, right: &T) -> Result<bool, ProjectCommandError> {
    if left != right {
        return Ok(false);
    }
    let bytes = |v: &T| serde_json::to_vec(v).map_err(|e| invalid(e.to_string()));
    Ok(bytes(left)? == bytes(right)?)
}

#[cfg(test)]
#[path = "attachment_working_tests.rs"]
mod tests;

impl<L: Clone + PartialEq + Serialize> AttachmentWorking<L> {
    /// The host must be backed by the *composed candidate*. In particular a
    /// delete removes the local from the slot and tree before calling this;
    /// reversal restores both first. Already accepted unrelated bindings and
    /// immutable imported declarations are not snapshots of a second author.
    pub fn validate_affected_host(
        &self,
        host: &impl crate::behavior::BehaviorHost<Resource, L>,
        changed_targets: impl IntoIterator<Item = CellId>,
        effect: Option<&SlotEffect<L>>,
        definition_delta: Option<&serde_json::Value>,
    ) -> Result<(), ProjectCommandError> {
        let mut bindings = BTreeSet::new();
        let mut variables = BTreeSet::new();
        for t in changed_targets {
            bindings.extend(self.bindings_for_target(t));
        }
        if let Some(e) = effect {
            if e.owner != self.owner || e.slot != self.slot || e.definition != self.definition_id()
            {
                return Err(invalid("slot validator source differs"));
            }
            for change in e.records() {
                match change {
                    SlotEdit::Initial { id, .. } => {
                        variables.insert(*id);
                    }
                    SlotEdit::Resource { id, .. } | SlotEdit::Target { id, .. } => {
                        bindings.insert(*id);
                    }
                }
            }
        }
        let Some(d) = self.working_definition() else {
            return if bindings.is_empty() && variables.is_empty() && definition_delta.is_none() {
                Ok(())
            } else {
                Err(invalid(
                    "affected Shared binding requires actual authorized library source",
                ))
            };
        };
        if self
            .slot_text
            .checked_add(d.attachment_text_bytes()? as u64)
            .is_none_or(|v| v > blueprint_definition::DefinitionLimits::default().text_bytes as u64)
        {
            return Err(budget("combined Definition and Slot text exceeds limit"));
        }
        let mut lib = BTreeSet::new();
        if let Some(delta) = definition_delta {
            use crate::BlueprintDefinitionRecordKey as K;
            for k in d.changed_record_keys(delta)? {
                match k {
                    K::Variable(id) => {
                        variables.insert(id);
                    }
                    K::Binding(id) => {
                        bindings.insert(id);
                    }
                    K::Handler(id) => {
                        if let Some(h) = d.handler_row(id) {
                            let ev = d
                                .event(h.event)
                                .ok_or_else(|| invalid("changed handler event absent"))?;
                            crate::behavior::validate_handler_target(
                                ev,
                                h,
                                h.target.and_then(|id| self.target(id)),
                                host,
                            )?;
                        }
                    }
                    K::Event(id) => {
                        d.validate_event_host_users(id, |id| self.target(id), host)?;
                    }
                    K::Node(g, id) => {
                        d.validate_host_row(g, id, host)?;
                        if let Some(graph) = d.graph(crate::GraphTarget::Definition {
                            definition: d.id(),
                            graph: g,
                        }) && let Some(node) = graph.node(id)
                        {
                            if let crate::NodeProperty::LibraryCall(call) = &node.property
                                && !call.is_unselected()
                            {
                                lib.insert((g, id));
                            }
                            if let crate::NodeProperty::Binding(Some(b)) = node.property {
                                bindings.insert(b);
                            }
                            if matches!(node.property, crate::NodeProperty::HostCall(_)) {
                                d.visit_getter_bindings(g, id, |b| {
                                    bindings.insert(b);
                                })?;
                            }
                        }
                    }
                    K::Wire(g, _, _, target, _) => {
                        d.visit_getter_bindings(g, target, |b| {
                            bindings.insert(b);
                        })?;
                    }
                    _ => {}
                }
            }
        }
        for id in variables {
            if let Some(v) = self.initial_value(id) {
                d.validate_initial_value(id, v)?;
            }
        }
        for b in bindings {
            if let Some(used) = self.initial_by_binding.get(&b) {
                used.try_visit_borrowed(|id, _| {
                    d.validate_initial_value(*id, self.initial_value(*id).ok_or_else(dupe)?)
                })?;
            }
            if let Some(resource) = self.resource(b) {
                if d.binding_kind(b)? != Some(crate::BindingKind::Resource) {
                    return Err(invalid("Slot resource declaration missing or wrong kind"));
                }
                host.validate_resource(resource)?;
            }
            if let Some(local) = self.target(b) {
                if d.binding_kind(b)? != Some(crate::BindingKind::LocalTarget) {
                    return Err(invalid("Slot local declaration missing or wrong kind"));
                }
                host.validate_local(local)?;
                d.validate_getters_for_binding(b, local, host)?;
            }
            for h in d.handlers_for_target(b) {
                let ev = d
                    .event(h.event)
                    .ok_or_else(|| invalid("affected handler event missing"))?;
                crate::behavior::validate_handler_target(ev, h, self.target(b), host)?;
            }
            lib.extend(d.bound_library_contexts(b));
        }
        for (g, id) in lib {
            d.validate_local_library_target(
                g,
                id,
                |b| self.resource(b).cloned(),
                |b| self.target(b).cloned(),
                host,
            )?;
        }
        Ok(())
    }
}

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
    fn paths<K, V>(&mut self, m: &Map<K, V>, count: usize) -> Result<(), ProjectCommandError> {
        let a = m
            .operations_upper(count, count, count)
            .map_err(|_| budget("Slot update path upper"))?;
        self.paths_staged = add(self.paths_staged, a.staged_shallow_bytes)?;
        self.paths_retained = add(self.paths_retained, a.retained_shallow_bytes)?;
        Ok(())
    }
    fn source(&mut self, cost: Cost) -> Result<(), ProjectCommandError> {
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
fn mul_bound(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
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

pub type HostUpper = cell_project::ProjectDomainTypedActionUpperBound;
#[derive(Default, Clone, Copy, Debug)]
pub struct HostCheckQuote {
    pub work_units: u64,
    pub staged_bytes: u64,
    pub resident_bytes: u64,
    /// The enclosing host must independently budget its validating callbacks
    /// on its actual widget/registry source (including an unbound event).
    pub local_checks: u64,
}
impl HostCheckQuote {
    pub fn checked_add(self, o: Self) -> Result<Self, ProjectCommandError> {
        let add = |a: u64, b: u64| {
            a.checked_add(b)
                .ok_or_else(|| budget("host validation quote overflow"))
        };
        Ok(Self {
            work_units: add(self.work_units, o.work_units)?,
            staged_bytes: add(self.staged_bytes, o.staged_bytes)?,
            resident_bytes: add(self.resident_bytes, o.resident_bytes)?,
            local_checks: add(self.local_checks, o.local_checks)?,
        })
    }
    pub fn upper(self, per_local_check: HostUpper) -> Result<HostUpper, ProjectCommandError> {
        let combine = |own: u64, each: u64| {
            each.checked_mul(self.local_checks)
                .and_then(|n| n.checked_add(own))
                .ok_or_else(|| budget("host callback quote overflow"))
        };
        Ok(HostUpper {
            work_units: combine(self.work_units, per_local_check.work_units)?,
            staged_bytes: combine(self.staged_bytes, per_local_check.staged_bytes)?,
            resident_bytes: combine(self.resident_bytes, per_local_check.resident_bytes)?,
        })
    }
    pub(crate) fn add(
        &mut self,
        work: u64,
        stage: u64,
        checks: u64,
    ) -> Result<(), ProjectCommandError> {
        *self = self.checked_add(Self {
            work_units: work,
            staged_bytes: stage,
            resident_bytes: stage,
            local_checks: checks,
        })?;
        Ok(())
    }
    // One fresh BTree set registration is allowed a full root node; keys in
    // the validator are Asset/Binding/Variable IDs or a (Graph,Node) pair.
    pub(crate) fn key(&mut self) -> Result<(), ProjectCommandError> {
        let bytes = (11 * size_of::<(crate::GraphId, crate::NodeId)>()
            + 12 * size_of::<usize>()
            + 256) as u64;
        self.add(bytes * 2, bytes, 0)
    }
}

fn sum_upper(a: HostUpper, b: HostUpper) -> Result<HostUpper, ProjectCommandError> {
    Ok(HostUpper {
        work_units: add(a.work_units, b.work_units)?,
        staged_bytes: add(a.staged_bytes, b.staged_bytes)?,
        resident_bytes: add(a.resident_bytes, b.resident_bytes)?,
    })
}
fn zero_upper() -> HostUpper {
    HostUpper {
        work_units: 0,
        staged_bytes: 0,
        resident_bytes: 0,
    }
}
impl<L: Serialize + Clone + PartialEq> AttachmentWorking<L> {
    /// Charge only the chosen widget's inverse Slot memberships and the
    /// actual Definition rows they reach. The callback prices `checks` visits
    /// to this widget's host validation on either source or candidate.
    /// The caller prepays its borrowed source scan work before invoking this
    /// visitor. No Vec/owned queue or candidate is constructed here.
    pub fn affected_widgets_quote(
        &self,
        keys: impl IntoIterator<Item = CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        let mut upper = zero_upper();
        for k in keys {
            let Some(set) = self.by_target.get(&k) else {
                continue;
            };
            let d = self.working_definition().ok_or_else(|| {
                invalid("affected Shared target requires authorized external descriptor")
            })?;
            set.try_visit_borrowed(|b, _| {
                let q = d.host_quote_for_binding(*b)?;
                upper = sum_upper(upper, self.binding_initial_check(*b)?)?;
                upper = sum_upper(
                    upper,
                    sum_upper(q.upper(zero_upper())?, callback(k, q.local_checks)?)?,
                )?;
                Ok::<_, ProjectCommandError>(())
            })?;
        }
        Ok(upper)
    }
    /// Read both actual Slot directions for a reversal. A retired target does
    /// not exist in the current tree: its key comes from the verified effect
    /// shape, not from assuming that absence costs nothing. The host supplies
    /// fallback row pricing for IDs absent from the current document.
    pub fn slot_effect_host_quote(
        &self,
        raw: &serde_json::Value,
        key: impl Fn(&serde_json::Value) -> Option<CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        let d = self
            .working_definition()
            .ok_or_else(|| invalid("Slot effect requires authorized Definition quote"))?;
        let rows = raw
            .get("records")
            .and_then(|v| v.as_array())
            .ok_or_else(|| invalid("Slot quote shape"))?;
        let mut bill = zero_upper();
        for row in rows {
            let field = row
                .get("field")
                .and_then(|v| v.as_str())
                .ok_or_else(|| invalid("Slot quote field missing"))?;
            let id = row
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| invalid("Slot quote ID missing"))?;
            if field == "initial" {
                let id = id
                    .parse::<VariableId>()
                    .map_err(|_| invalid("initial quote ID"))?;
                if let Some(v) = self.initial.get(&id) {
                    let n = v.cost.native;
                    bill = sum_upper(
                        bill,
                        HostUpper {
                            work_units: add(n, v.cost.wire)?,
                            staged_bytes: n,
                            resident_bytes: n,
                        },
                    )?;
                }
                continue;
            }
            let id = id
                .parse::<BindingId>()
                .map_err(|_| invalid("binding quote ID"))?;
            let q = d.host_quote_for_binding(id)?;
            bill = sum_upper(bill, self.binding_initial_check(id)?)?;
            bill = sum_upper(bill, q.upper(zero_upper())?)?;
            if field == "target" {
                for item in [row.get("before"), row.get("after")]
                    .into_iter()
                    .flatten()
                    .filter(|v| !v.is_null())
                {
                    let id =
                        key(item).ok_or_else(|| invalid("Slot wire local identity unavailable"))?;
                    bill = sum_upper(bill, callback(id, q.local_checks.max(1))?)?;
                }
            }
        }
        Ok(bill)
    }
    /// One original Slot producer with the host-consumer part supplied by the
    /// enclosing domain. Selection of a raw locator here is numeric only;
    /// full asset, slot, definition and argument semantics are verified later.
    pub fn slot_prepare_host_upper(
        &self,
        r: &cell_semantics::SemanticActionRequest,
        new_target: Option<CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        let Some(d) = self.working_definition() else {
            return Err(invalid("Shared slot requires registered library source"));
        };
        let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &r.target.identity else {
            return Err(invalid("slot locator required"));
        };
        if r.operation.as_str() != "behavior.local_bind" {
            return Ok(zero_upper());
        }
        let b = path
            .as_str()
            .rsplit('/')
            .next()
            .ok_or_else(dupe)?
            .parse::<BindingId>()
            .map_err(|_| invalid("binding fee locator"))?;
        let q = d.host_quote_for_binding(b)?;
        let mut bill = sum_upper(q.upper(zero_upper())?, self.binding_initial_check(b)?)?;
        if let Some(old) = self.target(b) {
            bill = sum_upper(bill, callback((self.key)(old), q.local_checks)?)?;
        }
        if let Some(k) = new_target {
            bill = sum_upper(bill, callback(k, q.local_checks.max(1))?)?;
        }
        Ok(bill)
    }
}
impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    fn initial_reverse_paths(
        &self,
        q: &mut SlotQuote,
        n: usize,
    ) -> Result<(), ProjectCommandError> {
        if n == 0 {
            return Ok(());
        }
        q.paths(
            &self.initial_by_binding,
            n.checked_mul(2)
                .ok_or_else(|| budget("initial reverse paths"))?,
        )?;
        let count = self
            .initial
            .len()
            .checked_add(n)
            .ok_or_else(|| budget("initial reverse members"))?;
        let h = 2 * (usize::BITS - count.max(1).leading_zeros()) as usize + 2;
        let d = Map::<VariableId, ()>::operations_at_upper(h, count, n, n, n)
            .map_err(|_| budget("initial reverse members path"))?;
        q.paths_staged = add(q.paths_staged, d.staged_shallow_bytes)?;
        q.paths_retained = add(q.paths_retained, d.retained_shallow_bytes)?;
        Ok(())
    }
    fn binding_initial_check(&self, b: BindingId) -> Result<HostUpper, ProjectCommandError> {
        let mut n = 0;
        if let Some(set) = self.initial_by_binding.get(&b) {
            set.try_visit_borrowed(|id, _| {
                let row = self.initial.get(id).ok_or_else(dupe)?;
                n = add(n, add(row.cost.native, row.cost.wire)?)?;
                Ok::<_, ProjectCommandError>(())
            })?;
        }
        Ok(HostUpper {
            work_units: add(n, n)?,
            staged_bytes: n,
            resident_bytes: n,
        })
    }
    fn target_edit_extra(
        &self,
        shape: crate::BlueprintDefinitionWitnessShape,
    ) -> Result<SlotQuote, ProjectCommandError> {
        let mut q = SlotQuote {
            values: shape,
            values_native: size_of::<L>() as u64 + 64,
            ..Default::default()
        };
        q.paths(&self.targets, 1)?;
        q.paths(&self.by_target, 2)?;
        let n = self.targets.len() + 1;
        let h = 2 * (usize::BITS - n.leading_zeros()) as usize + 2;
        let c = Map::<BindingId, ()>::operations_at_upper(h, n, 1, 1, 1)
            .map_err(|_| budget("target reverse scope"))?;
        q.paths_staged = add(q.paths_staged, c.staged_shallow_bytes)?;
        q.paths_retained = add(q.paths_retained, c.retained_shallow_bytes)?;
        Ok(q)
    }
    /// One combined quote for one real high-level request. `new_target` is
    /// only a fee locator extracted without granting author authority. Domain
    /// validation will still reject incomplete or wrong-owner semantic refs.
    #[allow(clippy::too_many_arguments)]
    pub fn compound_prepare_quote(
        &self,
        r: &cell_semantics::SemanticActionRequest,
        input: u64,
        event: (u64, u64, u64),
        local_shape: crate::BlueprintDefinitionWitnessShape,
        new_target: Option<CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<Option<HostUpper>, ProjectCommandError> {
        let Some(d) = self.working_definition() else {
            return Ok(None);
        };
        let op = r.operation.as_str();
        if let Some(q) = self.slot_prepare_quote(r, local_shape)? {
            return Ok(Some(sum_upper(
                q.upper()?,
                self.slot_prepare_host_upper(r, new_target, callback)?,
            )?));
        }
        let (mut u, mut target_cost) = if let Some(q) = d.handler_prepare_upper(r, input, event)? {
            (q, new_target.is_some())
        } else if let Some(q) = d.node_host_prepare_upper(r, input)? {
            (
                q,
                new_target.is_some() && !r.arguments.contains_key("behavior.binding"),
            )
        } else if let Some(q) = d.declaration_mutation_upper(r, input)? {
            (q, false)
        } else if let Some(q) = d.declaration_prepare_upper(r, input)? {
            (q, false)
        } else {
            return Ok(None);
        };
        let bound =
            |b: BindingId,
             callback: &mut dyn FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>|
             -> Result<HostUpper, ProjectCommandError> {
                let h = d.host_quote_for_binding(b)?;
                let mut upper = sum_upper(h.upper(zero_upper())?, self.binding_initial_check(b)?)?;
                if let Some(local) = self.target(b) {
                    upper = sum_upper(upper, callback((self.key)(local), h.local_checks.max(1))?)?;
                }
                Ok(upper)
            };
        if matches!(op, "behavior.variable_set" | "behavior.variable_delete") {
            if let Some(id) = fee_locator::<VariableId>(&r.target)
                && let Some(row) = self.initial.get(&id)
            {
                // A type conversion may emit a new representation of the
                // original value even though the request contains only a type.
                let mut q = SlotQuote::default();
                q.source(row.cost)?;
                q.source(row.cost)?;
                q.paths(&self.initial, 1)?;
                self.initial_reverse_paths(&mut q, 1)?;
                u = sum_upper(u, q.upper()?)?;
            }
        }
        if op == "behavior.binding_remove"
            && let Some(b) = fee_locator::<BindingId>(&r.target)
        {
            if let Some(row) = self.resources.get(&b) {
                let mut q = SlotQuote::default();
                q.source(row.cost)?;
                q.paths(&self.resources, 1)?;
                u = sum_upper(u, q.upper()?)?;
            }
            if let Some(row) = self.targets.get(&b) {
                let mut q = self.target_edit_extra(local_shape)?;
                q.source(row.cost)?;
                u = sum_upper(u, q.upper()?)?;
            }
            u = sum_upper(u, bound(b, &mut callback)?)?;
        }
        if let Some(cell_semantics::SemanticValue::Reference(br)) =
            r.arguments.get("behavior.binding")
            && let Some(id) = fee_locator::<BindingId>(br)
        {
            u = sum_upper(u, bound(id, &mut callback)?)?;
        }
        if matches!(
            op,
            "behavior.event_handler_ensure"
                | "behavior.event_handler_bind"
                | "behavior.local_reference_create"
                | "behavior.host_node_create"
        ) {
            // For a newly bound local the host can perform concrete target
            // lookup, category, getter/event eligibility, then validation of
            // the composed candidate. No guessing the selected widget's cost.
            if let Some(k) = new_target {
                u = sum_upper(u, callback(k, 6)?)?;
            }
            if op == "behavior.local_reference_create" {
                target_cost = true;
            }
            if target_cost {
                u = sum_upper(u, self.target_edit_extra(local_shape)?.upper()?)?;
            }
        }
        Ok(Some(u))
    }
}
fn fee_locator<I: cell_id::TypedCellId>(r: &cell_semantics::SemanticRef) -> Option<I> {
    let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &r.identity else {
        return None;
    };
    path.as_str().rsplit('/').next()?.parse().ok()
}

impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    /// Additional cost once the outer source has authenticated and prepaid its
    /// raw Slot scan. Pure cardinalities: no empty/mock tree is built to quote
    /// an actual tree, and no imported Definition rows are counted here.
    pub fn slot_opening_upper(
        initial: u64,
        resources: u64,
        targets: u64,
        raw: crate::BlueprintDefinitionWitnessShape,
    ) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
        if std::mem::needs_drop::<L>() {
            return Err(invalid("local target native allocation not supported"));
        }
        let n = add(add(initial, resources)?, targets)?;
        if n > blueprint_definition::DefinitionLimits::default().declarations as u64 {
            return Err(budget("Slot opening declarations exceed limit"));
        }
        fn paths<K, V>(n: u64) -> Result<u64, ProjectCommandError> {
            Map::<K, V>::operations_at_upper(
                0,
                0,
                usize::try_from(n).map_err(|_| budget("Slot count width"))?,
                0,
                0,
            )
            .map(|v| v.staged_shallow_bytes)
            .map_err(|_| budget("Slot opening map paths"))
        }
        let base_staged = add(
            add(
                paths::<VariableId, Row<AuthorValue>>(initial)?,
                paths::<BindingId, Row<Resource>>(resources)?,
            )?,
            add(
                paths::<BindingId, Row<L>>(targets)?,
                add(
                    paths::<CellId, Map<BindingId, ()>>(targets)?,
                    paths::<BindingId, ()>(targets)?,
                )?,
            )?,
        )?;
        let staged = add(
            base_staged,
            add(
                paths::<BindingId, Map<VariableId, ()>>(initial)?,
                paths::<VariableId, ()>(initial)?,
            )?,
        )?;
        // Cold DTO capacity / nested typed AuthorValue map/array/String shapes
        // (actual SDK field count, no per-string map inflation). Source rows
        // are moved; temporary validation/pretty+canonical passes visit them.
        let maps = mul_bound(
            add(raw.objects.min(raw.fields), raw.fields / 5)?,
            (11 * (size_of::<blueprint_definition::FieldId>() + size_of::<AuthorValue>())
                + 12 * size_of::<usize>()
                + 256) as u64,
        )?;
        let vecs = mul_bound(
            add(raw.items, raw.arrays)?,
            (4 * size_of::<AuthorValue>()) as u64,
        )?;
        let payload = add(
            add(maps, vecs)?,
            add(
                mul_bound(raw.compact_bytes, 2)?,
                mul_bound(raw.strings, 64)?,
            )?,
        )?;
        let native = add(add(staged, payload)?, size_of::<Self>() as u64 + 256)?;
        let work = add(
            mul_bound(native, 2)?,
            mul_bound(add(add(raw.compact_bytes, raw.items)?, raw.fields)?, 8)?,
        )?;
        Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
            work_units: work,
            staged_bytes: native,
            resident_bytes: native,
        })
    }
}

fn initial_binding(v: &AuthorValue) -> Option<BindingId> {
    if let AuthorValue::Binding(id) = v {
        Some(*id)
    } else {
        None
    }
}

/// Delta may propose previously unseen node/handler rows. Price that new
/// semantic material without constructing owned rows to find their shape.
fn visit_new_host_records(
    v: &serde_json::Value,
    depth: usize,
    found: &mut dyn FnMut(&serde_json::Value) -> Result<(), ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    if depth > 128 {
        return Err(budget("Definition quote nesting exceeds limit"));
    }
    match v {
        serde_json::Value::Object(m) => {
            // Exact author records: ignore larger objects that merely contain
            // incidental matching text. Shapes from rejected records remain
            // charged by the original strict decoder/validator.
            if m.contains_key("template") && m.contains_key("pins") && m.contains_key("property")
                || m.contains_key("host_event")
                    && m.contains_key("event")
                    && m.contains_key("entry")
                    && m.contains_key("graph")
            {
                found(v)?;
            }
            for value in m.values() {
                visit_new_host_records(value, depth + 1, found)?
            }
        }
        serde_json::Value::Array(a) => {
            for value in a {
                visit_new_host_records(value, depth + 1, found)?;
            }
        }
        _ => {}
    }
    Ok(())
}
impl<L: Clone + Serialize + PartialEq> AttachmentWorking<L> {
    fn one_binding_upper(
        &self,
        b: BindingId,
        callback: &mut impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        let d = self
            .working_definition()
            .ok_or_else(|| invalid("missing indexed binding source"))?;
        let h = d.host_quote_for_binding(b)?;
        let mut u = sum_upper(h.upper(zero_upper())?, self.binding_initial_check(b)?)?;
        if let Some(local) = self.target(b) {
            u = sum_upper(u, callback((self.key)(local), h.local_checks)?)?;
        }
        Ok(u)
    }
    /// Separate bill above the typed component's transition quote: this is
    /// for the owner calling validate_affected_host on the composed candidate.
    /// The input visitor must already have its bounded work allowance.
    pub fn definition_effect_host_quote(
        &self,
        delta: &serde_json::Value,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<HostUpper, ProjectCommandError> {
        use crate::{BlueprintDefinitionRecordKey as K, GraphTarget, NodeProperty};
        let d = self
            .working_definition()
            .ok_or_else(|| invalid("missing indexed host scope"))?;
        let mut bill = zero_upper();
        d.visit_changed_record_keys_for_quote(delta, |key| {
            let mut one = HostCheckQuote::default();
            one.key()?;
            match key {
                K::Variable(id) => {
                    if let Some(v) = self.initial.get(&id) {
                        one.add(add(v.cost.wire, v.cost.native)?, v.cost.native, 0)?;
                    }
                }
                K::Binding(b) => bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?,
                K::Event(id) => d.visit_event_handler_fee(id, |h| {
                    if let Some(b) = h.target {
                        bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                    } else {
                        one.add(1024, 1024, 1)?;
                    }
                    Ok(())
                })?,
                K::Handler(id) => {
                    if let Some(h) = d.handler_row(id) {
                        if let Some(b) = h.target {
                            bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                        } else {
                            one.add(1024, 1024, 1)?;
                        }
                    }
                }
                K::Node(g, id) => {
                    if let Some(graph) = d.graph(GraphTarget::Definition {
                        definition: d.id(),
                        graph: g,
                    }) && let Some(node) = graph.node(id)
                    {
                        if let NodeProperty::Binding(Some(b)) = node.property {
                            bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                        }
                        if let NodeProperty::HostCall(ref call) = node.property
                            && call.operation.is_some()
                        {
                            let c = d.component_host_catalog_bound()?;
                            one.add(c.work_units, c.staged_bytes.max(c.resident_bytes), 0)?;
                            let mut success = Ok(());
                            d.visit_getter_bindings(g, id, |b| {
                                if success.is_ok() {
                                    success = self.one_binding_upper(b, &mut callback).and_then(
                                        |extra| {
                                            bill = sum_upper(bill, extra)?;
                                            Ok(())
                                        },
                                    );
                                }
                            })?;
                            success?;
                        }
                        if let NodeProperty::LibraryCall(call) = &node.property
                            && let Some(blueprint_definition::LibraryContextTarget::Binding {
                                binding,
                            }) = call.context_target
                        {
                            bill =
                                sum_upper(bill, self.one_binding_upper(binding, &mut callback)?)?;
                        }
                    }
                }
                K::Wire(g, from, _, to, _) => {
                    if let Some(graph) = d.graph(GraphTarget::Definition {
                        definition: d.id(),
                        graph: g,
                    }) {
                        for n in [from, to] {
                            if let Some(node) = graph.node(n)
                                && let NodeProperty::Binding(Some(b)) = node.property
                            {
                                bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                            }
                        }
                    }
                }
                _ => {}
            }
            bill = sum_upper(bill, one.upper(zero_upper())?)?;
            Ok(())
        })?;
        visit_new_host_records(delta, 0, &mut |v| {
            if let Some(b) = v
                .get("target")
                .and_then(|b| b.as_str())
                .and_then(|s| s.parse().ok())
            {
                bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
            }
            if let Some(p) = v.get("property") {
                match p.get("kind").and_then(|s| s.as_str()) {
                    Some("host_call")
                        if p.get("value")
                            .and_then(|p| p.get("operation"))
                            .is_some_and(|op| !op.is_null()) =>
                    {
                        let c = d.component_host_catalog_bound()?;
                        bill = sum_upper(
                            bill,
                            HostUpper {
                                work_units: c.work_units,
                                staged_bytes: c.staged_bytes,
                                resident_bytes: c.resident_bytes,
                            },
                        )?;
                    }
                    Some("binding") => {
                        if let Some(b) = p
                            .get("value")
                            .and_then(|p| p.as_str())
                            .and_then(|s| s.parse().ok())
                        {
                            bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                        }
                    }
                    Some("library_call") => {
                        if let Some(b) = p
                            .get("value")
                            .and_then(|v| v.get("context_target"))
                            .and_then(|v| v.get("binding"))
                            .and_then(|b| b.as_str())
                            .and_then(|s| s.parse().ok())
                        {
                            bill = sum_upper(bill, self.one_binding_upper(b, &mut callback)?)?;
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        })?;
        Ok(bill)
    }
}

impl<L: Serialize + Clone + PartialEq> AttachmentWorking<L> {
    /// Additional price of regenerating and comparing the *original* cause.
    /// `raw_delta` is the normalized Definition effect; `raw_slot` may exist
    /// alone. The enclosing Project must reserve bounded request-decode and
    /// quote scratch before constructing `original`. A reverse caller pays
    /// its actual inverse reducer separately, then this original-cause phase.
    #[allow(clippy::too_many_arguments)]
    pub fn compound_replay_cause_upper(
        &self,
        raw_delta: Option<&serde_json::Value>,
        raw_slot: Option<&serde_json::Value>,
        original: &cell_semantics::SemanticActionRequest,
        reverse: bool,
        request_bytes: u64,
        event: (u64, u64, u64),
        local_shape: crate::BlueprintDefinitionWitnessShape,
        new_target: Option<CellId>,
        mut callback: impl FnMut(CellId, u64) -> Result<HostUpper, ProjectCommandError>,
    ) -> Result<Option<HostUpper>, ProjectCommandError> {
        let Some(d) = self.working_definition() else {
            return Ok(None);
        };
        if raw_delta.is_none() && raw_slot.is_none() {
            return Ok(None);
        }
        let mut cost = zero_upper();
        let mut from_restored_graph = false;
        if let Some(delta) = raw_delta {
            if delta.get("definition_declarations").is_none() {
                return Ok(None);
            }
            if reverse && original.operation.as_str() == "behavior.graph_delete" {
                // The actual inverse can reintroduce exactly this previously
                // removed graph. Do not ask the after-root to price its rows.
                let cell_semantics::SemanticIdentity::DocumentPath { path, .. } =
                    &original.target.identity
                else {
                    return Err(invalid("original graph target absent"));
                };
                let id = path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid("original graph locator missing"))?;
                from_restored_graph = d
                    .graph(crate::GraphTarget::Definition {
                        definition: d.id(),
                        graph: id,
                    })
                    .is_none();
                if from_restored_graph
                    && !delta
                        .get("definition_declarations")
                        .and_then(|v| v.get("edits"))
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|edits| {
                            edits.iter().any(|e| {
                                e.get("key")
                                    .and_then(|k| k.get("graph"))
                                    .and_then(serde_json::Value::as_str)
                                    .and_then(|s| s.parse().ok())
                                    == Some(id)
                                    && e.get("before").is_some_and(|v| !v.is_null())
                            })
                        })
                {
                    return Err(invalid("original removed graph has no source records"));
                }
            }
            cost = sum_upper(
                cost,
                d.restored_declaration_cause_scope(delta, request_bytes, reverse)?,
            )?;
        }
        let producer = if original.operation.as_str() == "blueprint.library_call_create" {
            // This lane is specifically the persisted metadata-changing
            // install. In the post-effect root its callable is now retained.
            // A retained-only fast quote would omit the whole original SDK
            // parse/validation, first import, callable, node and epoch build.
            d.builtin_call_prepare_upper(original, request_bytes)?
        } else if from_restored_graph {
            // All rows the original deletion visits belong to that one
            // reintroduced graph and are bounded above. Still pay its input.
            Some(crate::BlueprintDefinitionWitnessShape::from_value(&original.arguments)?.upper()?)
        } else {
            self.compound_prepare_quote(
                original,
                request_bytes,
                event,
                local_shape,
                new_target,
                &mut callback,
            )?
        };
        let producer =
            producer.ok_or_else(|| invalid("no measured producer for original compound action"))?;
        cost = sum_upper(cost, producer)?;
        if let Some(slot) = raw_slot {
            // Pay exact expected Slot comparison; on inverse the original
            // values/targets can be present only in its supplied before rows.
            let raw = crate::BlueprintDefinitionWitnessShape::from_value(slot)?.upper()?;
            cost = sum_upper(cost, raw)?;
            if reverse {
                cost = sum_upper(cost, self.slot_transition_quote(slot)?.upper()?)?;
                // A generic target has no universal raw key representation.
                // Use the original request locator supplied by the host; its
                // full slot_effect_host_quote on both concrete endpoint IDs is
                // independently required on the real inverse application.
                if let Some(k) = new_target {
                    cost = sum_upper(cost, callback(k, 1)?)?;
                }
            }
        }
        Ok(Some(cost))
    }
}

impl<L: Clone + PartialEq + Serialize> AttachmentWorking<L> {
    pub(crate) fn target_key_for_binding(&self, id: BindingId) -> Option<CellId> {
        self.target(id).map(self.key)
    }

    /// In a graph transaction Slot edits only append fresh local target rows.
    /// Every intermediate forward source, including one restored from Undo, has
    /// at most current_len + births bindings. Reverse groups cannot be larger
    /// than the complete live target table. Use the AVL population bound for
    /// all three paths because the restored source can have a different shape.
    pub(crate) fn sequence_target_births_upper(
        &self,
        count: usize,
        local: crate::BlueprintDefinitionWitnessShape,
    ) -> Result<HostUpper, ProjectCommandError> {
        if count == 0 {
            return Ok(zero_upper());
        }
        if std::mem::needs_drop::<L>() {
            return Err(invalid(
                "sequence local target requires a fixed native shape",
            ));
        }
        let n = self
            .targets
            .len()
            .checked_add(count)
            .ok_or_else(|| budget("sequence Slot cardinality"))?;
        let h = 2 * (usize::BITS - n.max(1).leading_zeros()) as usize + 2;
        fn paths<K, V>(h: usize, n: usize, count: usize) -> Result<u64, ProjectCommandError> {
            // Map::inserted may replace the outer group when another binding
            // already targets the same host. Pay for either outcome.
            Map::<K, V>::operations_at_upper(h, n, count, count, 0)
                .map(|p| p.staged_shallow_bytes.max(p.retained_shallow_bytes))
                .map_err(|_| budget("sequence Slot path cardinality"))
        }
        let paths = add(
            paths::<BindingId, Row<L>>(h, n, count)?,
            add(
                paths::<CellId, Map<BindingId, ()>>(h, n, count)?,
                paths::<BindingId, ()>(h, n, count)?,
            )?,
        )?;
        // Each produced row is also compared, applied through a one-member
        // duplicate guard, accumulated and witnessed in both directions.
        let row = crate::BlueprintDefinitionWitnessShape::from_value(&self.slot)?
            .checked_add(local)?
            .checked_add(crate::BlueprintDefinitionWitnessShape {
                records: 1,
                objects: 2,
                fields: 6,
                strings: 12,
                arrays: 1,
                items: 1,
                compact_bytes: 384,
            })?;
        // Each intermediate reducer builds one independent witness and its
        // own duplicate-ID set. Pay each fixed stage even when several births
        // share an outer map path. AVL path growth itself is paid only once in
        // the cumulative paths plan above.
        let single = SlotQuote {
            values: row,
            paths_staged: 0,
            paths_retained: 0,
            values_native: (11 * (size_of::<(usize, CellId)>() + size_of::<SlotEdit<L>>())
                + size_of::<L>()
                + 256) as u64,
        }
        .upper()?;
        Ok(HostUpper {
            work_units: add(paths, mul_bound(single.work_units, count as u64)?)?,
            staged_bytes: add(paths, mul_bound(single.staged_bytes, count as u64)?)?,
            resident_bytes: add(paths, mul_bound(single.resident_bytes, count as u64)?)?,
        })
    }
}
#[path = "attachment_working/sequence_host.rs"]
mod sequence_host;
pub use sequence_host::sequence_final_scratch_upper;
