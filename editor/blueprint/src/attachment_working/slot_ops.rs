//! AttachmentWorking 槽位编辑应用、回滚、效果生成与精确对比逻辑。

use super::*;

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
    pub(super) fn open(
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
    pub(super) fn install_cost(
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
    pub(super) fn reindex_initial(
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
    pub(super) fn reindex(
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
    pub(super) owner: db::AssetId,
    pub(super) definition: DefinitionId,
    pub(super) slot: BehaviorSlotId,
    pub(super) records: Vec<SlotEdit<L>>,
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
pub(super) fn exact<T: Serialize + PartialEq>(left: &T, right: &T) -> Result<bool, ProjectCommandError> {
    if left != right {
        return Ok(false);
    }
    let bytes = |v: &T| serde_json::to_vec(v).map_err(|e| invalid(e.to_string()));
    Ok(bytes(left)? == bytes(right)?)
}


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
