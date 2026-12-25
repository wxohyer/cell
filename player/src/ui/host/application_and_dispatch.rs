//! RuntimeUiHost 的 ApplicationHost 与 HostDispatcher 接口实现。

use super::*;

impl ApplicationHost<FrozenRunAsset> for RuntimeUiHost {
    fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: BindingOwner,
    ) -> std::result::Result<Vec<OwnerLocalSource>, String> {
        RuntimeUiHost::prepare_binding_asset(self, owner, asset, site)
    }
    fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        RuntimeUiHost::bind_binding_objects(self, owner, objects)
    }
    fn declare_ui_slots(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
    ) -> std::result::Result<(), String> {
        let (source, slots) = self
            .public_slot_declarations(owner)
            .map_err(|e| e.to_string())?;
        let handles = session
            .declare_public_slots(owner, source, slots)
            .map_err(|e| e.to_string())?;
        self.bind_public_slots(owner, &handles)
            .map_err(|e| e.to_string())
    }

    fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
    ) -> std::result::Result<Vec<LocalSource>, String> {
        (|| -> Result<Vec<LocalSource>> {
            if let Some(error) = &self.preparation_error {
                return Err(RuntimeUiHostError::Driver(error.clone()));
            }

            let meta = self
                .owners
                .get(&owner)
                .ok_or(RuntimeUiHostError::InvalidHandle)?;
            if meta.kind != OwnerKind::Ui
                || asset.source.is_none()
                || !matches!(&asset.kind,db::AssetKind::Custom(name)if name=="ui")
            {
                return Err(RuntimeUiHostError::Unsupported);
            }
            if self
                .staged_children
                .get(&owner)
                .is_some_and(|(_, plan)| plan.key != asset.key)
            {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            if self.ui.contains_key(&owner) {
                return Err(RuntimeUiHostError::NotReady);
            }
            let frozen = self
                .input
                .frozen
                .assets
                .get(&asset.key)
                .ok_or(RuntimeUiHostError::InvalidHandle)?;
            if frozen.fingerprint != asset.fingerprint
                || frozen.source != asset.source
                || frozen.logical_bytes != asset.logical_bytes
            {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            if self.ui.len() >= self.limits.instances
                || self
                    .ui
                    .values()
                    .map(|r| r.bytes)
                    .sum::<usize>()
                    .saturating_add(asset.logical_bytes)
                    > self.limits.source_bytes
            {
                return Err(RuntimeUiHostError::Budget);
            }
            let prepared = self.input.ui_documents.get(&asset.key).ok_or_else(|| {
                RuntimeUiHostError::Driver("prepared UI runtime document is missing".into())
            })?;
            if prepared.node_ids().len() > 4096 {
                return Err(RuntimeUiHostError::Budget);
            }
            let source = self
                .input
                .programs
                .get(&asset.key)
                .map(|p| p.owner)
                .unwrap_or_else(|| SourceOwner {
                    project: self.input.frozen.project.into_raw(),
                    resource: asset.key.asset.into_raw(),
                    definition: NamespacedIdGenerator::new(asset.key.asset.into_raw())
                        .derive("runtime/ui-static-definition"),
                });
            let root = prepared.root;
            let nodes = prepared.node_ids().len();
            if self
                .ui
                .values()
                .map(|record| record.nodes)
                .sum::<usize>()
                .saturating_add(nodes)
                > self.limits.nodes
            {
                return Err(RuntimeUiHostError::Budget);
            }
            let base_bytes = asset
                .logical_bytes
                .checked_mul(4)
                .and_then(|n| n.checked_add(nodes.saturating_mul(1024)))
                .ok_or(RuntimeUiHostError::Budget)?;
            let retained = self
                .ui
                .values()
                .map(|r| {
                    r.bytes
                        .saturating_add(r.driver.retained_value_bytes().saturating_mul(2))
                })
                .sum::<usize>();
            if retained.saturating_add(base_bytes) > self.limits.source_bytes {
                return Err(RuntimeUiHostError::Budget);
            }
            let mut driver = RuntimeUiInstance::build(
                prepared,
                &self.registry,
                self.font.clone(),
                self.images.clone(),
                self.theme,
            )
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            driver
                .set_state_budget((self.limits.source_bytes - retained - base_bytes) / 2)
                .map_err(|_| RuntimeUiHostError::Budget)?;
            let sources = prepared
                .node_ids()
                .into_iter()
                .map(|node| LocalSource {
                    owner: source,
                    kind: ObjectKind::UiWidget,
                    object: node.into_raw(),
                })
                .collect();
            let plots = Self::initialize_plots(&mut driver)?;
            self.ui.insert(
                owner,
                UiRecord {
                    plots,
                    key: asset.key,
                    root,
                    source,
                    binding_owner: None,
                    driver,
                    instance: None,
                    objects: BTreeMap::new(),
                    region: None,
                    mount_pending: false,
                    close_pending: false,
                    bytes: base_bytes,
                    nodes,
                    internal_mount: None,
                    children_prepared: false,
                    public_slots: BTreeMap::new(),
                },
            );
            Ok(sources)
        })()
        .map_err(|e| e.to_string())
    }
    fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        (|| -> Result<()> {
            let record = self.record_mut(owner)?;
            let nodes = record.driver.node_ids();
            let mut mapped = BTreeMap::new();
            for (source, object) in objects {
                let node = UiNodeId::from_raw(source.object);
                if source.owner != record.source
                    || source.kind != ObjectKind::UiWidget
                    || object.owner != owner
                    || object.kind != ObjectKind::UiWidget
                    || !nodes.contains(&node)
                    || mapped.insert(node, *object).is_some()
                {
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
            }
            if mapped.len() != nodes.len() {
                return Err(RuntimeUiHostError::InvalidHandle);
            }
            record.objects = mapped;
            Ok(())
        })()
        .map_err(|e| e.to_string())
    }
    fn bind_instance(
        &mut self,
        owner: OwnerHandle,
        instance: Option<InstanceHandle>,
    ) -> std::result::Result<(), String> {
        if !self
            .owners
            .get(&owner)
            .is_some_and(|meta| meta.kind == OwnerKind::Ui)
        {
            return Ok(());
        }
        let record = self.record_mut(owner).map_err(|e| e.to_string())?;
        if instance.is_some_and(|instance| instance.owner != owner) {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        record.instance = instance;
        Ok(())
    }
}
impl HostDispatcher for RuntimeUiHost {
    fn authorize_library_call(
        &self,
        scope: &InvocationScope,
        binding: &blueprint::CompiledLibraryCall,
    ) -> std::result::Result<(), blueprint::LibraryCallError> {
        self.caller(scope).map_err(|e| {
            blueprint::LibraryCallError::new(
                blueprint::LibraryCallErrorKind::Permission,
                "cell.library.scope",
                e.to_string(),
            )
        })?;
        crate::functions::builtin::authorize(&self.input.library_catalog, binding)
    }
    fn library_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &blueprint::CompiledLibraryCall,
        arguments: blueprint::NamedValues,
        _policy: cell_runtime::LibraryHostPolicy,
    ) -> std::result::Result<blueprint::NamedValues, blueprint::LibraryCallError> {
        self.authorize_library_call(scope, binding)?;
        if call.invocation != scope.invocation {
            return Err(blueprint::LibraryCallError::new(
                blueprint::LibraryCallErrorKind::Protocol,
                "cell.library.scope",
                "library effect identity differs from caller",
            ));
        }
        crate::functions::builtin::invoke(&self.input.library_catalog, binding, arguments)
    }

    fn debug_step_enter(&mut self, scope: &InvocationScope) -> std::result::Result<(), String> {
        if self.debug_scope.is_some()
            || scope.validate().is_err()
            || !self.owners.contains_key(&scope.owner)
            || self.host_gate == RuntimeInputGate::Closing
        {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        self.debug_scope = Some(*scope);
        Ok(())
    }
    fn debug_step_leave(&mut self, scope: &InvocationScope) {
        if self.debug_scope == Some(*scope) {
            self.debug_scope = None;
        }
    }
    fn debug_install_identity(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
    ) -> std::result::Result<Option<DebugInstallIdentity>, String> {
        Ok(self
            .pending
            .iter()
            .find(|plan| plan.scope() == *scope && plan.effect_identity().call == *call)
            .map(RuntimeUiPlan::effect_identity))
    }
    fn safe_point_required(&self) -> bool {
        self.pending
            .iter()
            .any(|p| matches!(p, Pending::Mount(_) | Pending::Close(_)))
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        if plot::supports(operation)
            || matches!(
                operation,
                HostOperation::UiCreate
                    | HostOperation::UiMount
                    | HostOperation::UiClose
                    | HostOperation::UiGetResourceInstance
                    | HostOperation::UiGetSlot
                    | HostOperation::UiGetText
                    | HostOperation::UiSetText
                    | HostOperation::UiGetValue
                    | HostOperation::UiSetValue
                    | HostOperation::UiSetVisible
                    | HostOperation::UiSetEnabled
                    | HostOperation::UiSetClass
                    | HostOperation::UiToggleClass
                    | HostOperation::UiFocus
                    | HostOperation::RuntimeLog
            )
        {
            blueprint::builtin_operation_specs()
                .into_iter()
                .find(|s| s.operation == operation)
        } else {
            None
        }
    }
    fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        kind: OwnerKind,
        parent: Option<OwnerHandle>,
    ) -> std::result::Result<(), String> {
        if let Some(error) = &self.preparation_error {
            return Err(error.clone());
        }

        if self.owners.contains_key(&owner) {
            return Err(RuntimeUiHostError::NotReady.to_string());
        }
        if let Some(parent) = parent
            && (parent.run != owner.run || !self.owners.contains_key(&parent))
        {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        self.owners.insert(owner, OwnerMeta { kind, parent });
        Ok(())
    }
    fn mount_owner(&mut self, owner: OwnerHandle) -> std::result::Result<(), String> {
        (|| -> Result<()> {
            let meta = self
                .owners
                .get(&owner)
                .ok_or(RuntimeUiHostError::InvalidHandle)?;
            if meta.kind != OwnerKind::Ui {
                return if meta.kind == OwnerKind::Application {
                    Ok(())
                } else {
                    Err(RuntimeUiHostError::Unsupported)
                };
            }
            if let Some((parent, plan)) = self.staged_children.remove(&owner) {
                return self.mount_static_child_record(owner, parent, &plan);
            }
            let region = self
                .mount_target
                .as_ref()
                .filter(|(target, _)| *target == owner)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| "main".into());
            if self.record(owner)?.region.is_some() || self.record(owner)?.close_pending {
                return Err(RuntimeUiHostError::NotReady);
            }
            let entry = self
                .regions
                .get(&region)
                .ok_or(RuntimeUiHostError::RegionUnknown)?;
            if entry.occupant.is_some() || entry.reserved.is_some_and(|reserved| reserved != owner)
            {
                return Err(RuntimeUiHostError::RegionBusy);
            }
            let size = entry.size;
            let next = entry
                .generation
                .checked_add(1)
                .ok_or(RuntimeUiHostError::Budget)?;
            self.record_mut(owner)?
                .driver
                .set_input_gate(RuntimeInputGate::Running)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            self.record_mut(owner)?
                .driver
                .arrange(size)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            let entry = self.regions.get_mut(&region).unwrap();
            entry.generation = next;
            entry.occupant = Some(owner);
            entry.reserved = None;
            let record = self.record_mut(owner)?;
            record.region = Some((region, next));
            record.mount_pending = false;
            Ok(())
        })()
        .map_err(|e| e.to_string())
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        if let Some(region) = self.world_regions.remove(&owner) {
            self.regions.remove(&region);
        }
        self.world_input.retire(owner);
        self.canonical_region_capture.remove(&owner);
        self.canonical_accessibility_actions
            .retain(|action| action.root != owner);
        self.canonical_clipboard_completions
            .retain(|(candidate, _)| *candidate != owner);
        if self.canonical_focused_region == Some(owner) {
            self.canonical_focused_region = None;
        }

        self.staged_children.remove(&owner);
        self.content_mounts.retain(|_, mount| {
            if mount.caller == owner || mount.resource_owner == owner {
                mount.view.retire();
                false
            } else {
                true
            }
        });
        self.last_pointers
            .retain(|(candidate, _), _| *candidate != owner);
        self.deferred_frames
            .retain(|(candidate, _)| *candidate != owner);
        self.focused_leaf
            .retain(|root, leaf| *root != owner && *leaf != owner);
        self.retire_internal_capture(|root, lease| root == owner || lease.owner == owner);
        self.invalidated_captures.remove(&owner);
        if let Some(mut record) = self.ui.remove(&owner) {
            if let Some(mount) = &record.internal_mount {
                mount.view.retire();
            }
            let _ = record.driver.close();
        }
        self.owners.remove(&owner);
        self.focus_intents.retain(|intent| intent.owner != owner);
        for region in self.regions.values_mut() {
            if region.occupant == Some(owner) || region.reserved == Some(owner) {
                region.occupant = None;
                region.reserved = None;
                region.generation = region.generation.saturating_add(1);
            }
        }
        self.pending.retain(|p| {
            p.scope().owner != owner
                && match p {
                    Pending::Mount(plan) => plan.owner != owner,
                    Pending::Close(plan) => plan.owner != owner,
                    Pending::Create(_) => true,
                }
        });
    }
    fn query(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostValues, String> {
        (|| -> Result<HostValues> {
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeUiHostError::Unsupported)?;
            check_args(&spec, &args)?;
            self.effect_scope(scope)?;
            if plot::supports(operation) {
                return self.plot_operation(scope, operation, &args);
            }
            if operation == HostOperation::UiGetSlot {
                let owner = self.ui_owner(
                    scope,
                    args.get("target").ok_or(RuntimeUiHostError::InvalidValue)?,
                )?;
                let Value::Str(slot) = &args["slot"] else {
                    return Err(RuntimeUiHostError::InvalidValue);
                };
                let slot: cell_ui::UiPublicSlotId =
                    slot.parse().map_err(|_| RuntimeUiHostError::InvalidValue)?;
                let record = self.record(owner)?;
                if record.close_pending
                    || (record.region.is_none() && record.internal_mount.is_none())
                {
                    return Err(RuntimeUiHostError::NotReady);
                }
                let handle = *record
                    .public_slots
                    .get(&slot)
                    .ok_or(RuntimeUiHostError::InvalidHandle)?;
                return Ok(HostValues::from([(
                    "slot_handle".into(),
                    Value::Handle(RuntimeHandle::PublicSlot(handle)),
                )]));
            }
            let (owner, node) = self.widget_target(
                scope,
                args.get("target").ok_or(RuntimeUiHostError::InvalidValue)?,
            )?;
            let record = self.record(owner)?;
            if record.region.is_none() && record.internal_mount.is_none() {
                return Err(RuntimeUiHostError::NotReady);
            }
            if operation == HostOperation::UiGetResourceInstance {
                let child = self
                    .ui
                    .iter()
                    .find_map(|(child, record)| {
                        record
                            .internal_mount
                            .as_ref()
                            .filter(|mount| {
                                mount.parent == owner && mount.node == node && !record.close_pending
                            })
                            .map(|_| *child)
                    })
                    .ok_or(RuntimeUiHostError::NotReady)?;
                return Ok(HostValues::from([(
                    "instance".into(),
                    Value::Handle(RuntimeHandle::Owner(child)),
                )]));
            }
            let value = match operation {
                HostOperation::UiGetText => Value::Text(
                    record
                        .driver
                        .get_text(node)
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
                ),
                HostOperation::UiGetValue => from_ui_value(
                    record
                        .driver
                        .get_value(node)
                        .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
                )?,
                _ => return Err(RuntimeUiHostError::Unsupported),
            };
            Ok(HostValues::from([("value".into(), value)]))
        })()
        .map_err(|e| e.to_string())
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostValues, String> {
        (|| -> Result<HostValues> {
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeUiHostError::Unsupported)?;
            if spec.kind != HostOperationKind::Command {
                return Err(RuntimeUiHostError::Unsupported);
            }
            check_args(&spec, &args)?;
            if operation == HostOperation::RuntimeLog {
                self.caller(scope)?;
            } else {
                self.effect_scope(scope)?;
            }
            if plot::supports(operation) {
                return self.plot_operation(scope, operation, &args);
            }
            match operation {
                HostOperation::UiMount => {
                    if self.pending.len() >= self.limits.pending {
                        return Err(RuntimeUiHostError::Budget);
                    }
                    let owner = self.ui_owner(scope, &args["instance"])?;
                    let Value::Name(region) = &args["region"] else {
                        return Err(RuntimeUiHostError::InvalidValue);
                    };
                    match self.reserve_mount(owner, region) {
                        Ok(generation) => self.enqueue(Pending::Mount(RuntimeUiMountPlan {
                            scope: *scope,
                            call: call.clone(),
                            owner,
                            region: region.clone(),
                            generation,
                        }))?,
                        Err(error) => {
                            if self.record(owner)?.region.is_none()
                                && !self.record(owner)?.close_pending
                            {
                                self.record_mut(owner)?.close_pending = true;
                                self.enqueue(Pending::Close(RuntimeUiClosePlan {
                                    scope: *scope,
                                    call: call.clone(),
                                    owner,
                                }))?;
                            }
                            return Err(error);
                        }
                    }
                }
                HostOperation::UiClose => {
                    if self.pending.len() >= self.limits.pending {
                        return Err(RuntimeUiHostError::Budget);
                    }
                    let owner = self.ui_owner(scope, &args["instance"])?;
                    if self.record(owner)?.close_pending {
                        return Err(RuntimeUiHostError::NotReady);
                    }
                    self.record_mut(owner)?.close_pending = true;
                    self.enqueue(Pending::Close(RuntimeUiClosePlan {
                        scope: *scope,
                        call: call.clone(),
                        owner,
                    }))?;
                }
                HostOperation::RuntimeLog => {
                    let value = &args["value"];
                    if matches!(value, Value::Handle(_) | Value::Resource(_)) {
                        return Err(RuntimeUiHostError::InvalidValue);
                    }
                    let text = value.to_string_lossy();
                    if text.len() > 1024 * 1024 {
                        return Err(RuntimeUiHostError::Budget);
                    }
                    if self.logs.len() == 64 {
                        self.logs.pop_front();
                    }
                    self.logs.push_back(text);
                }
                HostOperation::UiSetText
                | HostOperation::UiSetValue
                | HostOperation::UiSetVisible
                | HostOperation::UiSetEnabled
                | HostOperation::UiSetClass
                | HostOperation::UiToggleClass
                | HostOperation::UiFocus => {
                    let (owner, node) = self.widget_target(scope, &args["target"])?;
                    if operation == HostOperation::UiFocus
                        && self.focus_intents.len() >= 64
                        && !self.focus_intents.iter().any(|i| i.owner == owner)
                    {
                        return Err(RuntimeUiHostError::Budget);
                    }
                    if operation == HostOperation::UiFocus && self.record(owner)?.close_pending {
                        return Err(RuntimeUiHostError::NotReady);
                    }
                    self.admit_value_budget(owner)?;
                    let mut non_finite_log: Option<&'static str> = None;
                    let record = self.record_mut(owner)?;
                    if record.region.is_none() && record.internal_mount.is_none() {
                        return Err(RuntimeUiHostError::NotReady);
                    }
                    match operation {
                        HostOperation::UiSetText => {
                            let (Value::Text(text) | Value::Str(text)) = &args["value"] else {
                                return Err(RuntimeUiHostError::InvalidValue);
                            };
                            record
                                .driver
                                .set_text(node, text)
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        }
                        HostOperation::UiSetValue => {
                            let maybe_value = match &args["value"] {
                                Value::Float(v) if v.is_nan() => {
                                    non_finite_log = Some("[ui.set_value] ignored non-finite NaN value");
                                    None
                                }
                                Value::Float(v) if v.is_infinite() => {
                                    non_finite_log = Some("[ui.set_value] clamped non-finite infinite value");
                                    let clamped = if v.is_sign_positive() {
                                        f32::MAX as f64
                                    } else {
                                        f32::MIN as f64
                                    };
                                    Some(UiValue::Number(clamped))
                                }
                                other => Some(to_ui_value(other)?),
                            };
                            if let Some(ui_val) = maybe_value {
                                record
                                    .driver
                                    .set_value(node, ui_val)
                                    .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                            }
                        }
                        HostOperation::UiSetVisible => {
                            let Value::Bool(value) = args["value"] else {
                                return Err(RuntimeUiHostError::InvalidValue);
                            };
                            record
                                .driver
                                .set_visible(node, value)
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        }
                        HostOperation::UiSetEnabled => {
                            let Value::Bool(value) = args["value"] else {
                                return Err(RuntimeUiHostError::InvalidValue);
                            };
                            record
                                .driver
                                .set_enabled(node, value)
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        }
                        HostOperation::UiSetClass => {
                            let (Value::Text(class) | Value::Str(class)) = &args["class"] else {
                                return Err(RuntimeUiHostError::InvalidValue);
                            };
                            record
                                .driver
                                .set_class(node, class)
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        }
                        HostOperation::UiToggleClass => {
                            let (Value::Text(class) | Value::Str(class), Value::Bool(active)) =
                                (&args["class"], &args["active"])
                            else {
                                return Err(RuntimeUiHostError::InvalidValue);
                            };
                            record
                                .driver
                                .toggle_class(node, class, *active)
                                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
                        }
                        HostOperation::UiFocus => record
                            .driver
                            .focus(node)
                            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?,
                        _ => unreachable!(),
                    }
                    if let Some(msg) = non_finite_log {
                        if self.logs.len() == 64 {
                            self.logs.pop_front();
                        }
                        self.logs.push_back(msg.to_owned());
                    }
                    if operation == HostOperation::UiFocus {
                        let intent = self.input_lease(owner)?;
                        self.focus_intents.retain(|i| i.owner != owner);
                        self.focus_intents.push_back(intent);
                    }
                }
                _ => return Err(RuntimeUiHostError::Unsupported),
            }
            Ok(HostValues::new())
        })()
        .map_err(|e| e.to_string())
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostTaskHandle, String> {
        (|| -> Result<HostTaskHandle> {
            if operation != HostOperation::UiCreate {
                return Err(RuntimeUiHostError::Unsupported);
            }
            self.effect_scope(scope)?;
            check_args(&self.operation_spec(operation).unwrap(), &args)?;
            let Value::Resource(resource) = args["resource"] else {
                return Err(RuntimeUiHostError::InvalidValue);
            };
            self.resource_key(resource)?;
            let ticket = HostTaskHandle {
                instance: scope.instance,
                task: SystemIdGenerator.generate(),
                generation: 1,
            };
            self.enqueue(Pending::Create(RuntimeUiInstallPlan {
                scope: *scope,
                call: call.clone(),
                ticket,
                key: self.resource_key(resource)?,
                resource,
                overrides: Default::default(),
            }))?;
            Ok(ticket)
        })()
        .map_err(|e| e.to_string())
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.pending
            .retain(|p| !matches!(p,Pending::Create(p)if p.ticket==ticket && p.scope==*scope));
    }
}

