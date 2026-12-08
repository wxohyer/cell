//! RuntimeSceneHost 的 ApplicationHost 与 HostDispatcher trait 实现。

use super::*;

impl ApplicationHost<FrozenRunAsset> for RuntimeSceneHost {
    fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
    ) -> std::result::Result<Vec<LocalSource>, String> {
        (|| -> Result<_> {
            if let Some(reason) = &self.preparation_failure {
                return Err(RuntimeSceneHostError::Preparation(reason.clone()));
            }
            let source = asset.source.ok_or(RuntimeSceneHostError::Unsupported)?;
            if !matches!(
                (&asset.kind, source.kind),
                (db::AssetKind::Scene, ResourceKind::Scene)
                    | (db::AssetKind::Prefab, ResourceKind::Prefab)
            ) {
                return Err(RuntimeSceneHostError::Unsupported);
            }
            let meta = self
                .owners
                .get(&owner)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?;
            if !matches!(meta.kind, OwnerKind::Scene | OwnerKind::Prefab)
                || !matches!(asset.kind, db::AssetKind::Scene | db::AssetKind::Prefab)
            {
                return Err(RuntimeSceneHostError::Unsupported);
            }
            if self
                .input
                .frozen
                .assets
                .get(&asset.key)
                .is_none_or(|frozen| {
                    frozen.fingerprint != asset.fingerprint || frozen.source != asset.source
                })
            {
                return Err(RuntimeSceneHostError::InvalidHandle);
            }
            let document = self.decode_scene(asset)?;
            match self.staged.remove(&owner) {
                Some(StagedOwner::Static { parent, plan }) => {
                    if plan.key != asset.key {
                        return Err(RuntimeSceneHostError::InvalidHandle);
                    }
                    let prepared = self
                        .records
                        .get(&parent)
                        .ok_or(RuntimeSceneHostError::InvalidHandle)?
                        .prepared
                        .clone();
                    let definition = prepared
                        .source
                        .resources
                        .prefabs
                        .get(&asset.key.asset)
                        .ok_or(RuntimeSceneHostError::NotReady)?;
                    if definition.document.scene != document {
                        return Err(RuntimeSceneHostError::InvalidHandle);
                    }
                    self.install_record(
                        owner,
                        asset.key,
                        prepared,
                        Some(plan.instance),
                        Some(parent),
                        &document,
                    )
                }
                Some(StagedOwner::Dynamic { key, prefix }) => {
                    if key != asset.key {
                        return Err(RuntimeSceneHostError::InvalidHandle);
                    }
                    let prepared = self
                        .prepared
                        .get(&key)
                        .cloned()
                        .ok_or(RuntimeSceneHostError::NotReady)?;
                    self.install_record(owner, key, prepared, prefix, None, &document)
                }
                None => {
                    let prepared = self
                        .prepared
                        .get(&asset.key)
                        .cloned()
                        .ok_or(RuntimeSceneHostError::NotReady)?;
                    self.install_record(owner, asset.key, prepared, None, None, &document)
                }
            }
        })()
        .map_err(|error| error.to_string())
    }
    fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: BindingOwner,
    ) -> std::result::Result<Vec<OwnerLocalSource>, String> {
        let plan = self
            .input
            .binding_plans
            .get(&asset.key)
            .ok_or("Scene正式绑定计划缺失")?;
        if plan.binding_owner != site
            || site.project != self.input.frozen.project.into_raw()
            || site.asset != asset.key.asset.into_raw()
        {
            return Err("Scene宿主绑定来源不匹配".into());
        }
        // Program/BindingPlan and domain behavior-link identity were cross-checked
        // by the trusted preparation adapter. No author attachment is decoded here.
        let sources = self.prepare_asset(owner, asset)?;
        Ok(sources
            .into_iter()
            .map(|source| OwnerLocalSource {
                owner: site,
                kind: source.kind,
                object: source.object,
            })
            .collect())
    }
    fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        let record = self.records.get(&owner).ok_or("Scene宿主记录不存在")?;
        let site = self
            .input
            .binding_plans
            .get(&record.key)
            .ok_or("Scene正式绑定计划缺失")?
            .binding_owner;
        let mut bound_objects = Vec::new();
        for (source, object) in objects {
            if source.owner != site {
                return Err("Scene局部对象位点不匹配".into());
            }
            let actual = record
                .targets
                .keys()
                .find(|actual| actual.kind == source.kind && actual.object == source.object)
                .ok_or("Scene真实目标未准备")?;
            bound_objects.push((*actual, *object));
        }
        self.bind_objects(owner, &bound_objects)
    }
    fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        (|| -> Result<()> {
            let record = self
                .records
                .get_mut(&owner)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?;
            let mut mapped = BTreeMap::new();
            for (source, object) in objects {
                let target = *record
                    .targets
                    .get(source)
                    .ok_or(RuntimeSceneHostError::InvalidHandle)?;
                if source.owner != record.source
                    || object.owner != owner
                    || object.kind != source.kind
                    || mapped.insert(object.object, (*object, target)).is_some()
                {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                }
            }
            if mapped.len() != record.targets.len() {
                return Err(RuntimeSceneHostError::InvalidHandle);
            }
            record.objects = mapped;
            Ok(())
        })()
        .map_err(|error| error.to_string())
    }
    fn bind_instance(
        &mut self,
        owner: OwnerHandle,
        instance: Option<InstanceHandle>,
    ) -> std::result::Result<(), String> {
        if instance.is_some_and(|instance| instance.owner != owner) {
            return Err(RuntimeSceneHostError::InvalidHandle.to_string());
        }
        self.records
            .get_mut(&owner)
            .ok_or_else(|| RuntimeSceneHostError::InvalidHandle.to_string())?
            .instance = instance;
        Ok(())
    }
}
impl HostDispatcher for RuntimeSceneHost {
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
        if self.debug_scope.is_some() {
            return Err("重复Scene调试步作用域".into());
        }
        self.caller(scope).map_err(|error| error.to_string())?;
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
        if let Some(pending) = self
            .pending
            .iter()
            .find(|pending| pending.scope == *scope && pending.call == *call)
        {
            return Ok(Some(DebugInstallIdentity {
                scope: *scope,
                call: call.clone(),
                ticket: Some(pending.ticket),
            }));
        }
        Ok(self
            .closing_prefabs
            .iter()
            .find(|plan| plan.scope == *scope && plan.call == *call)
            .map(RuntimePrefabClosePlan::effect_identity))
    }

    fn safe_point_required(&self) -> bool {
        !self.pending.is_empty() || !self.closing_prefabs.is_empty()
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        matches!(
            operation,
            HostOperation::SceneLoad
                | HostOperation::SceneReplace
                | HostOperation::SceneInstantiatePrefab
                | HostOperation::SceneDestroyPrefab
                | HostOperation::SceneGetTransform
                | HostOperation::SceneGetPrefabInstance
                | HostOperation::SceneSetTransform
                | HostOperation::SceneSetActive
                | HostOperation::AnimatorGetPhase
                | HostOperation::AnimatorPlay
                | HostOperation::AnimatorPause
                | HostOperation::AnimatorResume
                | HostOperation::AnimatorStop
                | HostOperation::AnimatorSeek
                | HostOperation::AnimatorSetSpeed
                | HostOperation::AnimatorSetLoop
                | HostOperation::AudioPlay
                | HostOperation::AudioPlayOneShot
                | HostOperation::AudioPause
                | HostOperation::AudioResume
                | HostOperation::AudioStop
                | HostOperation::AudioSeek
                | HostOperation::AudioGetPosition
                | HostOperation::AudioSetVolume
                | HostOperation::AudioSetPitch
                | HostOperation::AudioFade
                | HostOperation::AudioIsPlaying
                | HostOperation::RuntimeLog
        )
        .then(|| {
            builtin_operation_specs()
                .into_iter()
                .find(|spec| spec.operation == operation)
        })
        .flatten()
    }
    fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        kind: OwnerKind,
        parent: Option<OwnerHandle>,
    ) -> std::result::Result<(), String> {
        if self.owners.contains_key(&owner) || parent.is_some_and(|parent| parent.run != owner.run)
        {
            return Err(RuntimeSceneHostError::InvalidHandle.to_string());
        }
        self.owners.insert(owner, OwnerMeta { kind, parent });
        Ok(())
    }
    fn mount_owner(&mut self, owner: OwnerHandle) -> std::result::Result<(), String> {
        let meta = self
            .owners
            .get(&owner)
            .ok_or_else(|| RuntimeSceneHostError::InvalidHandle.to_string())?;
        if !matches!(meta.kind, OwnerKind::Scene | OwnerKind::Prefab) {
            return Ok(());
        }
        let record = self
            .records
            .get_mut(&owner)
            .ok_or_else(|| RuntimeSceneHostError::NotReady.to_string())?;
        if record.mounted || record.objects.len() != record.targets.len() {
            return Err(RuntimeSceneHostError::InvalidHandle.to_string());
        }
        let render_root = meta.kind == OwnerKind::Scene
            || (meta.kind == OwnerKind::Prefab
                && self.input.entry_policy == RuntimeEntryPolicy::StandalonePrefab
                && record.key == self.input.frozen.root
                && meta.parent.is_some_and(|parent| {
                    self.owners
                        .get(&parent)
                        .is_some_and(|owner| owner.kind == OwnerKind::Application)
                }));
        if render_root && self.active.is_some() && !self.candidate {
            return Err("SceneHost.SceneAlreadyMounted".into());
        }
        record.mounted = true;
        if render_root && !self.candidate {
            self.active = Some(owner)
        }
        self.refresh_projection()
            .map_err(|error| error.to_string())?;
        self.install_owner_audio(owner).map_err(|e| e.to_string())?;
        if !self.candidate {
            self.activate_owner_audio(owner);
        }
        Ok(())
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        self.retire_owner_audio(owner);
        if let Some(record) = self.records.get(&owner)
            && record.state.is_none()
            && let Some(prefix) = record.prefix
        {
            let model = record.model_owner;
            if let Err(error) = self.mutate_state(model, |state| state.retire_prefab(prefix)) {
                self.diagnose(error.to_string());
            }
        }
        self.closing_prefabs.retain(|plan| plan.target != owner);
        self.records.remove(&owner);
        self.merged.remove(&owner);
        self.effect_ids
            .retain(|(identity, _), _| *identity != owner);
        self.owners.remove(&owner);
        self.staged.remove(&owner);
        if self.active == Some(owner) {
            self.active = None;
        }
        if let Err(error) = self.refresh_projection() {
            self.diagnose(error.to_string());
        }
        self.pending.retain(|pending| {
            let remove = pending.service_owner == owner
                || matches!(pending.kind,TaskKind::Instantiate(parent) if parent==owner);
            if remove {
                pending.context.cancellation.cancel();
            }
            !remove
        });
        self.prune_prepared();
    }
    fn query(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostValues, String> {
        (|| -> Result<_> {
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeSceneHostError::Unsupported)?;
            check_args(&spec, &args)?;
            if matches!(
                operation,
                HostOperation::AudioIsPlaying | HostOperation::AudioGetPosition
            ) {
                return self.audio_query(scope, operation, &args);
            }
            if operation == HostOperation::AnimatorGetPhase {
                let (model, target) =
                    self.object_target(scope, &args["target"], ObjectKind::Animator)?;
                let Target::Animator(id) = target else {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                };
                let animator = self
                    .state(model)?
                    .animator(id)
                    .ok_or(RuntimeSceneHostError::NotReady)?;
                let sample = animator.sample();
                return Ok(BTreeMap::from([
                    ("seconds".into(), Value::Float(sample.seconds)),
                    (
                        "phase".into(),
                        Value::Float(if animator.duration() > 0. {
                            sample.seconds / animator.duration()
                        } else {
                            0.
                        }),
                    ),
                    ("cycles".into(), Value::Int(sample.cycles)),
                ]));
            }
            if operation == HostOperation::SceneGetPrefabInstance {
                let (_, target) =
                    self.object_target(scope, &args["target"], ObjectKind::Component)?;
                let Target::Component(ProjectedComponentId::Author(component)) = target else {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                };
                let record = self
                    .records
                    .get(&scope.owner)
                    .ok_or(RuntimeSceneHostError::InvalidHandle)?;
                let stored = record
                    .prepared
                    .source
                    .scene
                    .components
                    .get(&component)
                    .ok_or(RuntimeSceneHostError::InvalidHandle)?;
                let SceneComponentKind::PrefabInstance {
                    prefab, instance, ..
                } = stored.kind
                else {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                };
                let mut children = self.records.iter().filter(|(owner, child)| {
                    child.mounted
                        && child.children_prepared
                        && child.prefix == Some(instance)
                        && child.key.asset == prefab
                        && self
                            .owners
                            .get(owner)
                            .is_some_and(|meta| meta.parent == Some(scope.owner))
                });
                let child = *children.next().ok_or(RuntimeSceneHostError::NotReady)?.0;
                if children.next().is_some() {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                }
                return Ok(BTreeMap::from([(
                    "instance".into(),
                    Value::Handle(RuntimeHandle::Owner(child)),
                )]));
            }
            if operation != HostOperation::SceneGetTransform {
                return Err(RuntimeSceneHostError::Unsupported);
            }
            let (model, target) = self.object_target(scope, &args["target"], ObjectKind::Entity)?;
            let Target::Entity(entity) = target else {
                return Err(RuntimeSceneHostError::InvalidHandle);
            };
            let transform = self
                .state(model)?
                .get_transform(entity)
                .map_err(preparation)?;
            let radians = math::core::quaternion_to_euler_xyz_f64(transform.rotation)
                .ok_or(RuntimeSceneHostError::InvalidValue)?;
            Ok(BTreeMap::from([
                ("translation".into(), Value::Vector(transform.translation)),
                (
                    "rotation_euler_degrees".into(),
                    Value::Vector(radians.map(f64::to_degrees)),
                ),
                ("scale".into(), Value::Vector(transform.scale)),
            ]))
        })()
        .map_err(|error| error.to_string())
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostValues, String> {
        (|| -> Result<_> {
            if self.paused && self.debug_scope != Some(*scope) {
                return Err(RuntimeSceneHostError::Paused);
            }
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeSceneHostError::Unsupported)?;
            check_args(&spec, &args)?;
            if operation == HostOperation::RuntimeLog {
                self.caller(scope)?;
                self.diagnose(format!("{:?}", args["value"]));
                return Ok(BTreeMap::new());
            }
            if operation == HostOperation::SceneDestroyPrefab {
                self.caller(scope)?;
                let target = self.prefab_target(scope, &args["target"])?;
                if !self
                    .closing_prefabs
                    .iter()
                    .any(|plan| plan.target == target)
                {
                    self.closing_prefabs.push_back(RuntimePrefabClosePlan {
                        target,
                        scope: *scope,
                        call: call.clone(),
                    });
                }
                return Ok(BTreeMap::new());
            }
            if matches!(
                operation,
                HostOperation::AudioPlay
                    | HostOperation::AudioPlayOneShot
                    | HostOperation::AudioPause
                    | HostOperation::AudioResume
                    | HostOperation::AudioStop
                    | HostOperation::AudioSeek
                    | HostOperation::AudioSetVolume
                    | HostOperation::AudioSetPitch
                    | HostOperation::AudioFade
            ) {
                return self.audio_command(scope, operation, &args);
            }
            let kind = if matches!(
                operation,
                HostOperation::SceneSetTransform | HostOperation::SceneSetActive
            ) {
                ObjectKind::Entity
            } else {
                ObjectKind::Animator
            };
            let (model, target) = self.object_target(scope, &args["target"], kind)?;
            match (operation, target) {
                (HostOperation::SceneSetTransform, Target::Entity(entity)) => {
                    let translation = vector(&args["translation"])?;
                    let degrees = vector(&args["rotation_euler_degrees"])?;
                    let scale = vector(&args["scale"])?;
                    let rotation =
                        math::core::quaternion_from_euler_xyz_f64(degrees.map(f64::to_radians))
                            .ok_or(RuntimeSceneHostError::InvalidValue)?;
                    let transform = SceneTransform {
                        translation,
                        rotation,
                        scale,
                    };
                    transform.validate().map_err(preparation)?;
                    self.mutate_state(model, |state| state.set_transform(entity, transform))?;
                }
                (HostOperation::SceneSetActive, Target::Entity(entity)) => {
                    let Value::Bool(active) = args["value"] else {
                        return Err(RuntimeSceneHostError::InvalidValue);
                    };
                    self.mutate_state(model, |state| state.set_active(entity, active))?;
                }
                (HostOperation::AnimatorPlay, Target::Animator(animator)) => {
                    let Value::Name(ref name) = args["clip"] else {
                        return Err(RuntimeSceneHostError::InvalidValue);
                    };
                    let clip = self.resolve_clip(scope.owner, model, animator, name)?;
                    self.mutate_state(model, |state| state.animator_play(animator, clip, 0.))?;
                }
                (HostOperation::AnimatorPause, Target::Animator(animator)) => {
                    self.mutate_state(model, |state| state.animator_pause(animator))?;
                }
                (HostOperation::AnimatorResume, Target::Animator(animator)) => {
                    self.mutate_state(model, |state| state.animator_resume(animator))?;
                }
                (HostOperation::AnimatorStop, Target::Animator(animator)) => {
                    self.mutate_state(model, |state| state.animator_stop(animator))?;
                }
                (HostOperation::AnimatorSeek, Target::Animator(animator)) => {
                    let time = number(&args["time"])?;
                    self.mutate_state(model, |state| state.animator_seek(animator, time))?;
                }
                (HostOperation::AnimatorSetSpeed, Target::Animator(animator)) => {
                    let value = number(&args["value"])?;
                    self.mutate_state(model, |state| state.animator_set_speed(animator, value))?;
                }
                (HostOperation::AnimatorSetLoop, Target::Animator(animator)) => {
                    let Value::Bool(value) = args["value"] else {
                        return Err(RuntimeSceneHostError::InvalidValue);
                    };
                    self.mutate_state(model, |state| state.animator_set_loop(animator, value))?;
                }
                _ => return Err(RuntimeSceneHostError::Unsupported),
            }
            Ok(BTreeMap::new())
        })()
        .map_err(|error| error.to_string())
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostTaskHandle, String> {
        (|| -> Result<_> {
            if self.paused && self.debug_scope != Some(*scope) {
                return Err(RuntimeSceneHostError::Paused);
            }
            self.caller(scope)?;
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeSceneHostError::Unsupported)?;
            check_args(&spec, &args)?;
            let Value::Resource(resource) = args["resource"] else {
                return Err(RuntimeSceneHostError::InvalidValue);
            };
            let key = self.resource_key(resource)?;
            let kind = match operation {
                HostOperation::SceneLoad if resource.kind == ResourceKind::Scene => {
                    if self.active.is_some() {
                        return Err(RuntimeSceneHostError::InvalidValue);
                    }
                    TaskKind::Load
                }
                HostOperation::SceneReplace if resource.kind == ResourceKind::Scene => {
                    TaskKind::Replace
                }
                HostOperation::SceneInstantiatePrefab if resource.kind == ResourceKind::Prefab => {
                    let parent = owner_value(&args["scene"])?;
                    if parent.run != scope.run
                        || self
                            .records
                            .get(&parent)
                            .is_none_or(|record| !record.mounted || record.state.is_none())
                    {
                        return Err(RuntimeSceneHostError::InvalidHandle);
                    }
                    TaskKind::Instantiate(parent)
                }
                _ => return Err(RuntimeSceneHostError::Unsupported),
            };
            if self.pending.len() >= 64 {
                return Err(RuntimeSceneHostError::Budget);
            }
            self.next_sequence = self
                .next_sequence
                .checked_add(1)
                .ok_or(RuntimeSceneHostError::Budget)?;
            let ticket = HostTaskHandle {
                instance: scope.instance,
                task: SystemIdGenerator.generate(),
                generation: 1,
            };
            let service_owner = match kind {
                TaskKind::Load | TaskKind::Replace => self.application_owner(scope.owner)?,
                TaskKind::Instantiate(_) => scope.owner,
            };
            self.pending.push_back(Pending {
                sequence: self.next_sequence,
                service_owner,
                scope: *scope,
                call: call.clone(),
                ticket,
                key,
                kind,
                context: OperationContext::default(),
                requested: false,
                failed: None,
            });
            Ok(ticket)
        })()
        .map_err(|error| error.to_string())
    }
    fn task_lifetime(&self, scope: &InvocationScope, operation: HostOperation) -> HostTaskLifetime {
        if matches!(
            operation,
            HostOperation::SceneLoad | HostOperation::SceneReplace
        ) && let Ok(owner) = self.application_owner(scope.owner)
        {
            return HostTaskLifetime::Application(owner);
        }
        HostTaskLifetime::Invocation
    }
    fn cancel_task_with_disposition(
        &mut self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
        disposition: CancelDisposition,
    ) {
        if disposition == CancelDisposition::CancelWork {
            self.cancel_task(scope, ticket);
        }
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.pending.retain(|pending| {
            if pending.ticket == ticket && pending.scope == *scope {
                pending.context.cancellation.cancel();
                false
            } else {
                true
            }
        });
    }
}
